//! Review, retro and the bug route live (S11, T13 unit B), Unix only: code review after the last
//! merge, the review screen's diff, the fix loop, retro and the flow's end, the bug route's
//! outcomes, failures and restarts, through the link, against a fake server and temp repos
//! (each with its own identity; no real repo is touched).

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_api.rs"]
mod fake_api;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use fake_api::FakeApi;
use serde_json::{Value, json};
use sleipnir_devflow::client::Event;
use sleipnir_devflow::config::{Role, Settings};
use sleipnir_devflow::flow::board::{self, Item, Verdict};
use sleipnir_devflow::flow::doc::{FlowDoc, Status};
use sleipnir_devflow::flow::worktrees::Repo;
use sleipnir_devflow::flows::review::{self, Load};
use sleipnir_devflow::flows::{Action, Flows, Key, Screen, Tab};
use sleipnir_devflow::live_sessions::{self, Link};
use sleipnir_devflow::session::hub::Action as SessionAction;
use sleipnir_devflow::session::saved::{self, FlowRecord, Phase, Saved, SessionRecord, TicketRecord, TicketState};
use sleipnir_devflow::session::{RunState, Sessions};
use sleipnir_devflow::terminal::Terminals;
use sleipnir_editor::diff::{LineRange, LineRef, Side};

const ROUTING: &str = include_str!("fixtures/flow/routing.md");
const SLUG: &str = "export-csv";

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-review-live-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A project on `main` with one commit and an identity, its flow's `FLOW.md` as `flow_md`, and
/// one ticket if `ticket`.
fn project(tmp: &Tmp, flow_md: &str, ticket: bool) -> PathBuf {
    let dir = tmp.0.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (k, v) in [("user.name", "Tester"), ("user.email", "tester@example.com"), ("commit.gpgsign", "false")] {
        git(&dir, &["config", k, v]);
    }
    std::fs::write(dir.join("README.md"), "hello\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "first"]);
    let flow = dir.join(".scratch").join(SLUG);
    std::fs::create_dir_all(flow.join("issues")).unwrap();
    std::fs::write(flow.join("FLOW.md"), flow_md).unwrap();
    if ticket {
        let text = "# 01: Ticket 01\n\n**What to build:** Part 01.\n\n**Blocked by:** None\n\n**Status:** ready-for-agent\n\n- [ ] it works\n";
        std::fs::write(flow.join("issues").join("01-a.md"), text).unwrap();
    }
    dir
}

fn tickets_done() -> String {
    ROUTING.replace("| 8 | Tickets | run | always | pending | |", "| 8 | Tickets | run | always | done | |")
}

/// A bug route's `FLOW.md`, approved, with Diagnose to run.
fn bug_route() -> String {
    ROUTING
        .replace("Status: routing", "Status: approved")
        .replace("| 2 | Diagnose | skip | nothing is broken | skipped | |", "| 2 | Diagnose | run | the export drops rows | pending | |")
}

struct Rig {
    link: Link,
    sessions: Sessions,
    terminals: Terminals,
    flows: Flows,
    settings: Settings,
    data: Tmp,
    key: Key,
}

impl Rig {
    /// Devflow restarted on the data folder `data`, with `flows.json` as `saved`.
    fn restart(api: &FakeApi, project: &Path, data: Tmp, saved: &Saved) -> Rig {
        saved::save(&data.0, saved).unwrap();
        let mut link = Link::new(Arc::new(|| {}), data.0.clone());
        let mut sessions = Sessions::default();
        link.connect(&api.url, "pw", &mut sessions);
        let key = (project.to_owned(), SLUG.to_owned());
        let mut rig = Rig { link, sessions, terminals: Terminals::default(), flows: Flows::default(), settings: Settings::default(), data, key };
        rig.flows.screen = Screen::Flow(rig.key.clone());
        rig.drain();
        rig
    }

    fn drain(&mut self) {
        let skills = Path::new("/skills");
        live_sessions::drain(&mut self.link, &mut self.sessions, &mut self.terminals, &mut self.flows, &self.settings, skills);
    }

    fn until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            self.drain();
            assert!(Instant::now() < until, "timed out waiting for {what}: {:#?}", self.flow());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Drains until no worker of the flow runs and nothing waits for one.
    fn settle(&mut self, what: &str) {
        self.until(what, |r| {
            let board = r.flows.boards.get(&r.key).is_none_or(|b| !b.busy && !b.has_work());
            let review = r.flows.reviews.get(&r.key).is_none_or(|v| !v.starting && v.load != Load::Loading);
            board && review
        });
    }

    fn flow(&self) -> &FlowRecord {
        &self.sessions.saved.flows[0]
    }

    fn state(&self, ticket: &str) -> TicketState {
        self.flow().tickets.iter().find(|t| t.id == ticket).map(|t| t.state).unwrap_or_else(|| panic!("no {ticket}: {:#?}", self.flow()))
    }

    /// The newest session of `role`.
    fn newest(&self, role: Role) -> Option<SessionRecord> {
        self.flow().sessions.iter().rev().find(|s| s.role == role).cloned()
    }

    fn of(&self, role: Role) -> SessionRecord {
        self.newest(role).unwrap_or_else(|| panic!("no {role:?} session: {:#?}", self.flow()))
    }

    fn event(&mut self, kind: &str, data: Value) {
        let event = Event { kind: kind.into(), data };
        self.link.event(&event, &mut self.sessions, &mut self.flows, &self.settings, Path::new("/skills"));
    }

    /// `session`'s run starts and ends `end` (`succeeded`, `failed`).
    fn run(&mut self, session: &str, end: &str, extra: Value) {
        self.event("session.execution.started", json!({ "sessionID": session }));
        let mut data = json!({ "sessionID": session });
        if let (Some(d), Some(e)) = (data.as_object_mut(), extra.as_object()) {
            d.extend(e.clone());
        }
        self.event(&format!("session.execution.{end}"), data);
    }

    fn repo(&self) -> Repo {
        Repo::new(&self.data.0, &self.key.0, SLUG).unwrap()
    }

    fn act(&mut self, action: Action, what: &str) {
        self.flows.actions.push(action);
        self.drain();
        self.settle(what);
    }

    fn files(&self) -> Vec<String> {
        self.flows.reviews.get(&self.key).map(|r| r.diff.files().iter().map(|f| f.path().to_owned()).collect()).unwrap_or_default()
    }

    /// Adds a comment on line `line` of the diff's first file.
    fn comment(&mut self, line: u32, text: &str) {
        let review = self.flows.reviews.get_mut(&self.key).unwrap();
        review.comments.add(LineRange::line(0, LineRef::new(Side::New, line)), text);
        review.sync();
    }
}

fn prompt_of(api: &FakeApi, session: &str) -> String {
    let route = format!("POST /api/session/{session}/prompt");
    let seen = api.seen().into_iter().rev().find(|s| s.route == route).unwrap_or_else(|| panic!("{route} not requested: {:?}", api.routes()));
    seen.body["text"].as_str().unwrap().to_owned()
}

fn model_of(api: &FakeApi, session: &str) -> String {
    let route = format!("POST /api/session/{session}/model");
    api.seen().into_iter().rev().find(|s| s.route == route).unwrap().body["model"]["id"].as_str().unwrap().to_owned()
}

/// The model id of `role` in the default settings.
fn model_id(role: Role) -> String {
    Settings::default().models.get(role).split_once('/').unwrap().1.to_owned()
}

fn commit(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", &format!("add {name}")]);
}

fn doc(dir: &Path) -> FlowDoc {
    FlowDoc::parse(&std::fs::read_to_string(dir.join(".scratch/export-csv/FLOW.md")).unwrap())
}

/// A feature flow built to its last merge: ticket 01 committed `a.txt`, merged, and the flow is in
/// review with its code-review session made.
fn reviewing(tmp: &Tmp, api: &FakeApi) -> (PathBuf, Rig) {
    let dir = project(tmp, &tickets_done(), true);
    let flow = FlowRecord { project: dir.clone(), slug: SLUG.into(), base_branch: "main".into(), phase: Phase::Build, ..FlowRecord::default() };
    let mut rig = Rig::restart(api, &dir, Tmp::new(), &Saved { format: saved::FORMAT, flows: vec![flow] });
    rig.act(Action::StartBuild(rig.key.clone()), "the build to start");
    let s1 = rig.of(Role::Implementer).id;
    commit(&rig.repo().ticket_dir(1), "a.txt", "one\n");
    rig.run(&s1, "succeeded", json!({}));
    rig.until("code review", |r| r.newest(Role::CodeReview).is_some());
    rig.settle("the merge and code review's start");
    (dir, rig)
}

/// [`reviewing`], then code review goes Idle: the review screen's diff is loaded.
fn reviewed(tmp: &Tmp, api: &FakeApi) -> (PathBuf, Rig) {
    let (dir, mut rig) = reviewing(tmp, api);
    let cr = rig.of(Role::CodeReview).id;
    rig.run(&cr, "succeeded", json!({}));
    rig.until("the diff", |r| r.flows.reviews.get(&r.key).is_some_and(|v| v.load == Load::Loaded));
    rig.settle("the review screen");
    (dir, rig)
}

#[test]
fn devflow_review_live_the_last_merge_starts_one_code_review_whose_idle_opens_the_review_screen_on_the_diff() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (dir, mut rig) = reviewing(&tmp, &api);
    assert_eq!((rig.flow().phase, rig.state("t01")), (Phase::Review, TicketState::Done));
    let cr = rig.of(Role::CodeReview);
    assert_eq!(cr.dir, rig.repo().integration_dir(), "in the integration worktree");
    assert_eq!(rig.flow().sessions.iter().filter(|s| s.role == Role::CodeReview).count(), 1, "one code review");
    assert_eq!(model_of(&api, &cr.id), model_id(Role::CodeReview));
    let text = prompt_of(&api, &cr.id);
    let base = git(&dir, &["rev-parse", "main"]);
    assert!(text.contains(&format!("`{base}`")), "the base sha: {text}");
    assert!(text.contains(&format!("{}/.scratch/export-csv/spec.md", dir.display())), "the spec: {text}");
    assert_eq!(doc(&dir).row(9).unwrap().state, "done", "the Build row");
    assert_eq!(rig.flows.reviews[&rig.key].load, Load::Idle, "no diff before code review is done");
    // Code review goes Idle: the Review tab, on the diff read from the temp repo.
    rig.flows.tab = Tab::Session;
    rig.run(&cr.id, "succeeded", json!({}));
    rig.until("the diff", |r| r.flows.reviews.get(&r.key).is_some_and(|v| v.load == Load::Loaded));
    assert_eq!(rig.files(), ["a.txt"]);
    assert_eq!(rig.flows.tab, Tab::Review);
    assert!(review::may_run_retro(rig.flow(), rig.flows.reviews.get(&rig.key)).is_ok());
    rig.link.close();
}

#[test]
fn devflow_review_live_the_fix_loop_writes_the_comments_and_a_merged_fix_reloads_the_diff() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (dir, mut rig) = reviewed(&tmp, &api);
    let flow_dir = dir.join(".scratch/export-csv");
    rig.comment(1, "Say two as well.");
    rig.act(Action::SendToFix(rig.key.clone()), "the fix to start");
    // Round 1: review-comments.md, a fix session on devflow/<slug>/fix in its own worktree.
    assert_eq!(std::fs::read_to_string(flow_dir.join("review-comments.md")).unwrap(), "- a.txt:1: Say two as well.\n");
    let fix = rig.of(Role::Fix);
    let repo = rig.repo();
    assert_eq!((fix.dir.clone(), fix.ticket.as_deref()), (repo.ticket_dir(Item::Fix(1)), Some("fix")));
    assert!(fix.dir.ends_with("export-csv/fix"), "{}", fix.dir.display());
    assert_eq!(git(&fix.dir, &["rev-parse", "--abbrev-ref", "HEAD"]), "devflow/export-csv/fix");
    let text = prompt_of(&api, &fix.id);
    assert!(text.contains(&flow_dir.join("review-comments.md").display().to_string()) && text.contains("`devflow/export-csv/fix`"), "{text}");
    assert_eq!(model_of(&api, &fix.id), model_id(Role::Fix));
    assert_eq!((rig.flow().fix_round, rig.state("fix")), (1, TicketState::Running));
    assert!(rig.flows.reviews[&rig.key].comments.is_empty(), "sent comments leave the screen");
    assert!(review::may_run_retro(rig.flow(), None).is_err(), "Run retro is off while the fix runs");
    // The fix commits and goes Idle: handed off, merged, and the diff read again.
    commit(&fix.dir, "b.txt", "two\n");
    rig.run(&fix.id, "succeeded", json!({}));
    rig.until("the fix merged and the diff reloaded", |r| r.state("fix") == TicketState::Done && r.files().contains(&"b.txt".to_owned()));
    rig.settle("the reload");
    assert_eq!(rig.files(), ["a.txt", "b.txt"]);
    assert_eq!(rig.flow().sessions.iter().filter(|s| s.role == Role::CodeReview).count(), 1, "code review does not run again");
    assert!(review::may_run_retro(rig.flow(), rig.flows.reviews.get(&rig.key)).is_ok(), "on once the fix merged");
    // Round 2: fix-2 and review-comments-2.md.
    rig.comment(1, "And three.");
    rig.act(Action::SendToFix(rig.key.clone()), "the second fix");
    let fix2 = rig.of(Role::Fix);
    assert_eq!((fix2.ticket.as_deref(), fix2.dir.clone()), (Some("fix-2"), repo.ticket_dir(Item::Fix(2))));
    assert_eq!(std::fs::read_to_string(flow_dir.join("review-comments-2.md")).unwrap(), "- a.txt:1: And three.\n");
    assert!(prompt_of(&api, &fix2.id).contains("review-comments-2.md"));
    assert_eq!(rig.flow().fix_round, 2);
    rig.link.close();
}

#[test]
fn devflow_review_live_close_round_on_a_fix_with_no_commits_merges_nothing_and_lets_retro_run() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig) = reviewed(&tmp, &api);
    rig.comment(1, "Say two as well.");
    rig.act(Action::SendToFix(rig.key.clone()), "the fix to start");
    let fix = rig.of(Role::Fix);
    // Closing a running round is refused, with why.
    rig.act(Action::CloseFix(rig.key.clone(), "fix".into()), "the refused close");
    assert_eq!(rig.state("fix"), TicketState::Running);
    assert!(rig.flows.reviews[&rig.key].error.is_some(), "the refusal says why");
    // The fix finds nothing to change: Idle with no commits, the round waits.
    rig.run(&fix.id, "succeeded", json!({}));
    rig.until("the fix waits", |r| r.state("fix") == TicketState::Waiting);
    rig.settle("the hand-off");
    let integration = rig.repo().integration_dir();
    let head = git(&integration, &["rev-parse", "HEAD"]);
    assert!(review::may_run_retro(rig.flow(), rig.flows.reviews.get(&rig.key)).is_err(), "the open round holds Run retro");
    rig.act(Action::CloseFix(rig.key.clone(), "fix".into()), "the close");
    assert_eq!(rig.state("fix"), TicketState::Done);
    assert!(rig.flows.reviews[&rig.key].error.is_none(), "{:?}", rig.flows.reviews[&rig.key].error);
    assert!(rig.flow().merge_queue.is_empty());
    assert_eq!(git(&integration, &["rev-parse", "HEAD"]), head, "nothing merged");
    let saved = saved::load(&rig.data.0).unwrap();
    assert_eq!(saved.flows[0].tickets.iter().find(|t| t.id == "fix").map(|t| t.state), Some(TicketState::Done), "flows.json saved");
    assert_eq!(rig.flow().sessions.iter().filter(|s| s.role == Role::Fix).count(), 1, "no session starts");
    assert_eq!(rig.files(), ["a.txt"], "the diff is still there");
    assert!(review::may_run_retro(rig.flow(), rig.flows.reviews.get(&rig.key)).is_ok(), "Run retro is back on");
    empty_pages(&api, &rig);
    rig.act(Action::RunRetro(rig.key.clone()), "retro to start");
    assert_eq!(rig.flow().phase, Phase::Retro);
    assert!(rig.newest(Role::Retro).is_some());
    rig.link.close();
}

#[test]
fn devflow_review_live_close_round_right_after_a_retry_is_refused_until_the_retried_fix_goes_idle() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig) = reviewed(&tmp, &api);
    rig.comment(1, "Say two as well.");
    rig.act(Action::SendToFix(rig.key.clone()), "the fix to start");
    let fix = rig.of(Role::Fix);
    rig.run(&fix.id, "succeeded", json!({}));
    rig.until("the fix waits", |r| r.state("fix") == TicketState::Waiting);
    rig.settle("the hand-off");
    api.set(&format!("GET /api/session/{}", fix.id), 200, json!({ "data": { "id": fix.id } }));
    api.set("GET /api/session/active", 200, json!({ "data": {} }));
    // Retry, then Close round in the same frame: the retried agent is about to run.
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "fix".into()));
    rig.act(Action::CloseFix(rig.key.clone(), "fix".into()), "the retry and the close");
    assert_eq!(rig.state("fix"), TicketState::Running, "{:#?}", rig.flow());
    assert!(rig.flows.reviews[&rig.key].error.is_some(), "the refusal says why");
    let prompt = format!("POST /api/session/{}/prompt", fix.id);
    rig.until("the retry's prompt", |_| api.routes().iter().filter(|r| **r == prompt).count() == 2);
    // The retried fix again finds nothing: it waits on no commits, and now closes.
    rig.run(&fix.id, "succeeded", json!({}));
    rig.until("the fix waits again", |r| r.state("fix") == TicketState::Waiting);
    rig.settle("the second hand-off");
    // A close clears only its own refusal, never another message of the review screen.
    rig.flows.reviews.get_mut(&rig.key).unwrap().error = Some("something else".into());
    rig.act(Action::CloseFix(rig.key.clone(), "fix".into()), "the close");
    assert_eq!(rig.state("fix"), TicketState::Done);
    assert_eq!(rig.flows.reviews[&rig.key].error.as_deref(), Some("something else"));
    rig.link.close();
}

#[test]
fn devflow_review_live_a_fix_whose_retry_fails_on_the_server_waits_again_with_its_reason_and_the_error() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig) = reviewed(&tmp, &api);
    rig.comment(1, "Say two as well.");
    rig.act(Action::SendToFix(rig.key.clone()), "the fix to start");
    let fix = rig.of(Role::Fix);
    rig.run(&fix.id, "succeeded", json!({}));
    rig.until("the fix waits", |r| r.state("fix") == TicketState::Waiting);
    rig.settle("the hand-off");
    let reason = rig.flow().tickets.iter().find(|t| t.id == "fix").unwrap().reason.clone();
    assert!(reason.is_some());
    api.set(&format!("GET /api/session/{}", fix.id), 200, json!({ "data": { "id": fix.id } }));
    api.set("GET /api/session/active", 200, json!({ "data": {} }));
    api.set(&format!("POST /api/session/{}/prompt", fix.id), 500, json!("overloaded"));
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "fix".into()));
    rig.drain();
    assert_eq!(rig.state("fix"), TicketState::Running, "running from the Retry");
    // The server refuses the retry's prompt: the round waits again, as before, and says why.
    rig.until("the failed retry", |r| r.state("fix") == TicketState::Waiting);
    rig.settle("the failed retry");
    assert_eq!(rig.flow().tickets.iter().find(|t| t.id == "fix").unwrap().reason, reason);
    assert!(rig.flows.boards[&rig.key].error.is_some(), "the error is shown: {:?}", rig.flows.boards[&rig.key]);
    let saved = saved::load(&rig.data.0).unwrap();
    assert_eq!(saved.flows[0].tickets.iter().find(|t| t.id == "fix").map(|t| t.state), Some(TicketState::Waiting), "flows.json saved");
    rig.act(Action::CloseFix(rig.key.clone(), "fix".into()), "the close");
    assert_eq!(rig.state("fix"), TicketState::Done, "the round closes");
    rig.link.close();
}

/// A fix round that waits after its fix's hand-off, the server ready for a Retry: the rig, the
/// fix session and the round's reason.
fn waiting_fix(tmp: &Tmp, api: &FakeApi) -> (PathBuf, Rig, String, Option<String>) {
    let (dir, mut rig) = reviewed(tmp, api);
    rig.comment(1, "Say two as well.");
    rig.act(Action::SendToFix(rig.key.clone()), "the fix to start");
    let fix = rig.of(Role::Fix).id;
    rig.run(&fix, "succeeded", json!({}));
    rig.until("the fix waits", |r| r.state("fix") == TicketState::Waiting);
    rig.settle("the hand-off");
    let reason = rig.flow().tickets.iter().find(|t| t.id == "fix").unwrap().reason.clone();
    api.set(&format!("GET /api/session/{fix}"), 200, json!({ "data": { "id": fix } }));
    api.set("GET /api/session/active", 200, json!({ "data": {} }));
    (dir, rig, fix, reason)
}

#[test]
fn devflow_review_live_two_retries_of_a_fix_in_one_frame_keep_what_the_round_was() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig, fix, reason) = waiting_fix(&tmp, &api);
    api.set(&format!("POST /api/session/{fix}/prompt"), 500, json!("overloaded"));
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "fix".into()));
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "fix".into()));
    rig.drain();
    let kept = rig.flows.boards[&rig.key].retried.get(&fix).map(|(_, before)| before.state);
    assert_eq!(kept, Some(TicketState::Waiting), "the first Retry's state is kept");
    // Both fail on the server: the round waits again, as before.
    rig.until("the failed retries", |r| r.state("fix") == TicketState::Waiting);
    rig.settle("the failed retries");
    assert_eq!(rig.flow().tickets.iter().find(|t| t.id == "fix").unwrap().reason, reason);
    rig.link.close();
}

#[test]
fn devflow_review_live_a_fix_retry_that_never_starts_waits_again_with_its_reason() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig, fix, reason) = waiting_fix(&tmp, &api);
    // The board marked a Retry, but `flows.json` no longer holds its session: no retry inputs.
    let before = Verdict { state: TicketState::Waiting, reason: reason.clone() };
    rig.flows.boards.get_mut(&rig.key).unwrap().retried.insert(fix.clone(), ("fix".into(), before));
    let flow = &mut rig.sessions.saved.flows[0];
    board::apply(flow, "fix", Verdict { state: TicketState::Running, reason: None });
    flow.sessions.retain(|s| s.id != fix);
    rig.sessions.actions.push(SessionAction::Retry { session: fix.clone() });
    rig.drain();
    assert_eq!(rig.state("fix"), TicketState::Waiting, "{:#?}", rig.flow());
    assert_eq!(rig.flow().tickets.iter().find(|t| t.id == "fix").unwrap().reason, reason);
    let board = &rig.flows.boards[&rig.key];
    assert!(board.retried.is_empty() && board.error.is_some(), "{board:?}");
    rig.link.close();
}

#[test]
fn devflow_review_live_run_retro_exports_the_sessions_and_its_idle_ends_the_flow() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (dir, mut rig) = reviewed(&tmp, &api);
    let flow_dir = dir.join(".scratch/export-csv");
    let page = json!({ "data": [], "cursor": { "next": null } });
    for s in rig.flow().sessions.clone() {
        api.set(&format!("GET /api/session/{}/message?limit=200&order=asc", s.id), 200, page.clone());
    }
    rig.act(Action::RunRetro(rig.key.clone()), "retro to start");
    let retro = rig.of(Role::Retro);
    assert_eq!((rig.flow().phase, &retro.dir), (Phase::Retro, &dir), "retro runs in the project folder");
    let files = [flow_dir.join("sessions/01-implementer.md"), flow_dir.join("sessions/02-codeReview.md")];
    let text = prompt_of(&api, &retro.id);
    for file in &files {
        assert!(file.is_file(), "{} exported", file.display());
        assert!(text.contains(&file.display().to_string()), "{text}");
    }
    assert!(text.contains(&flow_dir.join("FLOW.md").display().to_string()), "{text}");
    assert_eq!(model_of(&api, &retro.id), model_id(Role::Retro));
    // Retro goes Idle: FLOW.md done, the flow done, its worktrees cleaned up, integration's branch kept.
    rig.run(&retro.id, "succeeded", json!({}));
    rig.until("the flow's end", |r| r.flows.reviews.get(&r.key).is_some_and(|v| v.cleanup.is_some()));
    let flow_doc = doc(&dir);
    assert_eq!((flow_doc.row(11).unwrap().state.as_str(), flow_doc.status()), ("done", Some(Status::Done)));
    assert_eq!(rig.flow().phase, Phase::Done);
    let repo = rig.repo();
    assert!(!repo.integration_dir().exists() && !repo.ticket_dir(1).exists(), "clean worktrees removed");
    let branches = git(&dir, &["for-each-ref", "--format=%(refname:short)", "refs/heads/devflow/"]);
    assert_eq!(branches, "devflow/export-csv/integration", "integration's branch is kept");
    let cleanup = rig.flows.reviews[&rig.key].cleanup.clone().unwrap();
    assert!(cleanup.removed.contains(&"integration".to_owned()) && cleanup.kept.is_empty(), "{cleanup:?}");
    rig.link.close();
}

#[test]
fn devflow_review_live_a_failed_code_review_or_retro_leaves_the_flow_waiting_and_retry_rebuilds_its_prompt() {
    for role in [Role::CodeReview, Role::Retro] {
        let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
        let (dir, mut rig) = reviewed(&tmp, &api);
        let session = match role {
            Role::CodeReview => rig.of(Role::CodeReview).id,
            _ => {
                rig.act(Action::RunRetro(rig.key.clone()), "retro to start");
                rig.of(Role::Retro).id
            }
        };
        rig.run(&session, "failed", json!({ "error": { "type": "provider", "message": "overloaded" } }));
        assert_eq!(rig.flow().waiting.as_deref(), Some("overloaded"), "{role:?}");
        // Retry on a session the server lost: a new one, with its own role's prompt (D26).
        rig.act(Action::RetryFlow(rig.key.clone()), "the retry");
        rig.until("the new session", |r| r.of(role).id != session);
        let new = rig.of(role);
        let route = format!("POST /api/session/{}/prompt", new.id);
        rig.until("its prompt", |_| api.routes().contains(&route));
        let text = prompt_of(&api, &new.id);
        let want = match role {
            Role::CodeReview => git(&dir, &["rev-parse", "main"]),
            _ => "present the candidates and change nothing".to_owned(),
        };
        assert!(text.contains(&want), "{role:?}: {text}");
        rig.link.close();
    }
}

/// A bug route approved by its planning session, which went Idle while devflow was closed: the
/// restore hands it off, and Diagnose starts.
fn diagnosing(tmp: &Tmp, api: &FakeApi) -> (PathBuf, Rig) {
    let dir = project(tmp, &bug_route(), false);
    let planning = SessionRecord { id: "p1".into(), role: Role::Planning, dir: dir.clone(), ticket: None, state: "idle".into() };
    let flow = FlowRecord {
        project: dir.clone(),
        slug: SLUG.into(),
        base_branch: "main".into(),
        phase: Phase::Planning,
        sessions: vec![planning],
        ..FlowRecord::default()
    };
    let mut rig = Rig::restart(api, &dir, Tmp::new(), &Saved { format: saved::FORMAT, flows: vec![flow] });
    rig.until("diagnose", |r| r.newest(Role::Diagnose).is_some());
    rig.settle("diagnose's start");
    (dir, rig)
}

#[test]
fn devflow_review_live_the_bug_route_starts_diagnose_in_the_integration_worktree() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (dir, rig) = diagnosing(&tmp, &api);
    let repo = rig.repo();
    let diagnose = rig.of(Role::Diagnose);
    assert_eq!((rig.flow().phase, &diagnose.dir), (Phase::Diagnose, &repo.integration_dir()));
    let main = git(&dir, &["rev-parse", "main"]);
    assert_eq!((rig.flow().base_sha.as_str(), rig.flow().integration_branch.as_deref()), (main.as_str(), Some("devflow/export-csv/integration")));
    assert_eq!(rig.flow().diagnose_log, 1, "the log mark");
    let row = doc(&dir).row(2).unwrap();
    assert_eq!((row.state.as_str(), row.pointer.as_str()), ("in progress", "devflow/export-csv/integration"));
    let text = prompt_of(&api, &diagnose.id);
    assert!(text.contains(&format!("{}/.scratch/export-csv/FLOW.md", dir.display())) && text.contains("Branch safety"), "{text}");
    assert_eq!(model_of(&api, &diagnose.id), model_id(Role::Diagnose));
    let mut rig = rig;
    rig.link.close();
}

#[test]
fn devflow_review_live_the_bug_routes_outcomes_as_table() {
    for case in ["commits and clean", "no commits", "dirty", "failed", "design change"] {
        let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
        let (dir, mut rig) = diagnosing(&tmp, &api);
        let integration = rig.repo().integration_dir();
        let diagnose = rig.of(Role::Diagnose).id;
        match case {
            "commits and clean" => commit(&integration, "fix.txt", "fixed\n"),
            "dirty" => std::fs::write(integration.join("wip.txt"), "half\n").unwrap(),
            "design change" => {
                let path = dir.join(".scratch/export-csv/FLOW.md");
                let text = std::fs::read_to_string(&path).unwrap() + "- L2 (diagnosis): design change: exports need a new setting\n";
                std::fs::write(path, text).unwrap();
            }
            _ => {}
        }
        if case == "failed" {
            rig.run(&diagnose, "failed", json!({ "error": { "type": "provider", "message": "overloaded" } }));
        } else {
            rig.run(&diagnose, "succeeded", json!({}));
        }
        rig.until(case, |r| r.flow().waiting.is_some() || r.flow().phase != Phase::Diagnose);
        rig.settle(case);
        let f = rig.flow();
        match case {
            "commits and clean" => {
                assert_eq!((f.phase, f.waiting.as_deref()), (Phase::Review, None), "{case}");
                assert_eq!(doc(&dir).row(2).unwrap().state, "done", "{case}: the Diagnose row");
                let cr = rig.of(Role::CodeReview);
                assert_eq!(cr.dir, integration, "{case}");
                let text = prompt_of(&api, &cr.id);
                assert!(text.contains(&format!("{}/.scratch/export-csv/FLOW.md", dir.display())) && text.contains("bug route"), "{case}: {text}");
            }
            "no commits" => assert_eq!(f.waiting.as_deref(), Some("no commits"), "{case}"),
            "dirty" => assert_eq!(f.waiting.as_deref(), Some("uncommitted changes"), "{case}"),
            "failed" => assert_eq!(f.waiting.as_deref(), Some("overloaded"), "{case}"),
            _ => {
                assert_eq!((f.phase, f.waiting.as_deref()), (Phase::Planning, None), "{case}");
                let planning = rig.of(Role::Planning);
                assert_ne!(planning.id, "p1", "{case}: a new planning session");
                let text = prompt_of(&api, &planning.id);
                assert!(text.contains("exports need a new setting") && text.contains("Continue feature-flow at Grill"), "{case}: {text}");
                assert_eq!(git(&dir, &["rev-parse", "--verify", "devflow/export-csv/integration"]).len(), 40, "{case}: the branch is kept");
            }
        }
        if case != "commits and clean" {
            assert!(rig.newest(Role::CodeReview).is_none(), "{case}: no code review");
        }
        rig.link.close();
    }
}

/// `flows.json` of a flow in review whose build and code review ran: the integration branch has
/// `a.txt`, and the fixes are `tickets` with `sessions`.
fn in_review(data: &Tmp, dir: &Path, fix_round: u32, tickets: Vec<TicketRecord>, sessions: Vec<SessionRecord>) -> Saved {
    let repo = Repo::new(&data.0, dir, SLUG).unwrap();
    let started = repo.start_build("main").unwrap();
    commit(&repo.integration_dir(), "a.txt", "one\n");
    let mut all = vec![SessionRecord { id: "cr".into(), role: Role::CodeReview, dir: repo.integration_dir(), ticket: None, state: "idle".into() }];
    all.extend(sessions);
    let flow = FlowRecord {
        project: dir.to_owned(),
        slug: SLUG.into(),
        base_branch: "main".into(),
        base_sha: started.base_sha,
        integration_branch: Some(started.integration.branch),
        phase: Phase::Review,
        fix_round,
        tickets,
        sessions: all,
        ..FlowRecord::default()
    };
    Saved { format: saved::FORMAT, flows: vec![flow] }
}

#[test]
fn devflow_review_live_a_restore_in_review_with_fix_round_two_reopens_the_review_screen_with_fix_2() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let dir = project(&tmp, &tickets_done(), false);
    let data = Tmp::new();
    let repo = Repo::new(&data.0, &dir, SLUG).unwrap();
    let tickets = vec![
        TicketRecord { id: "fix".into(), state: TicketState::Done, reason: None },
        TicketRecord { id: "fix-2".into(), state: TicketState::Waiting, reason: Some("no commits".into()) },
    ];
    let saved = in_review(&data, &dir, 2, tickets, Vec::new());
    let fix2 = repo.ticket(Item::Fix(2)).unwrap();
    let sessions =
        vec![SessionRecord { id: "f2".into(), role: Role::Fix, dir: fix2.dir.clone(), ticket: Some("fix-2".into()), state: "idle".into() }];
    let mut saved = saved;
    saved.flows[0].sessions.extend(sessions);
    let mut rig = Rig::restart(&api, &dir, data, &saved);
    rig.until("the diff", |r| r.flows.reviews.get(&r.key).is_some_and(|v| v.load == Load::Loaded));
    rig.settle("the restore");
    assert_eq!(rig.files(), ["a.txt"]);
    rig.flows.screen = Screen::List;
    let key = rig.key.clone();
    rig.flows.open(&mut rig.sessions, key);
    assert_eq!(rig.flows.tab, Tab::Review, "it reopens on its review screen");
    let open = review::open_fix(rig.flow()).unwrap();
    assert_eq!((open.id.as_str(), open.state), ("fix-2", TicketState::Waiting));
    assert_eq!((fix2.branch.as_str(), rig.flow().fix_round), ("devflow/export-csv/fix-2", 2));
    assert!(rig.newest(Role::CodeReview).is_some_and(|s| s.id == "cr"), "code review does not run again");
    assert_eq!(api.routes().iter().filter(|r| *r == "POST /api/session").count(), 0, "nothing new starts");
    rig.link.close();
}

#[test]
fn devflow_review_live_a_restart_with_a_fix_left_running_and_no_session_starts_it_once() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let dir = project(&tmp, &tickets_done(), false);
    let data = Tmp::new();
    let tickets = vec![TicketRecord { id: "fix".into(), state: TicketState::Running, reason: None }];
    let saved = in_review(&data, &dir, 1, tickets, Vec::new());
    std::fs::write(dir.join(".scratch/export-csv/review-comments.md"), "- a.txt:1: Say two.\n").unwrap();
    let mut rig = Rig::restart(&api, &dir, data, &saved);
    rig.until("the fix session", |r| r.newest(Role::Fix).is_some());
    rig.settle("the restart");
    for _ in 0..20 {
        rig.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
    let fix = rig.of(Role::Fix);
    assert_eq!(rig.flow().sessions.iter().filter(|s| s.role == Role::Fix).count(), 1, "started once");
    assert_eq!((fix.dir.clone(), rig.state("fix")), (rig.repo().ticket_dir(Item::Fix(1)), TicketState::Running));
    assert!(prompt_of(&api, &fix.id).contains("review-comments.md"));
    // The fix fails; Retry on its lost session starts a new one with the fix's own prompt (D26).
    rig.run(&fix.id, "failed", json!({ "error": { "type": "provider", "message": "overloaded" } }));
    assert_eq!(rig.state("fix"), TicketState::Failed);
    rig.act(Action::RetryTicket(rig.key.clone(), "fix".into()), "the retry");
    rig.until("the new fix session", |r| r.of(Role::Fix).id != fix.id);
    let new = rig.of(Role::Fix);
    let route = format!("POST /api/session/{}/prompt", new.id);
    rig.until("its prompt", |_| api.routes().contains(&route));
    let text = prompt_of(&api, &new.id);
    assert!(text.contains("review-comments.md") && text.contains("`devflow/export-csv/fix`"), "{text}");
    assert_eq!(new.dir, rig.repo().ticket_dir(Item::Fix(1)), "the same worktree");
    rig.link.close();
}

/// Every session of the rig's flow exports as an empty transcript.
fn empty_pages(api: &FakeApi, rig: &Rig) {
    let page = json!({ "data": [], "cursor": { "next": null } });
    for s in rig.flow().sessions.clone() {
        api.set(&format!("GET /api/session/{}/message?limit=200&order=asc", s.id), 200, page.clone());
    }
}

fn drain_a_while(rig: &mut Rig) {
    for _ in 0..20 {
        rig.drain();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn devflow_review_live_retry_after_a_refused_first_prompt_sends_the_role_prompt_not_continue() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig) = reviewed(&tmp, &api);
    empty_pages(&api, &rig);
    let made = api.routes().iter().filter(|r| *r == "POST /api/session").count();
    let retro = format!("s{}", made + 1);
    let prompt = format!("POST /api/session/{retro}/prompt");
    api.set(&prompt, 500, json!("overloaded"));
    rig.act(Action::RunRetro(rig.key.clone()), "retro to start");
    assert_eq!(rig.of(Role::Retro).id, retro);
    assert!(rig.flow().waiting.is_some() && rig.flow().phase == Phase::Retro, "the refused prompt makes the flow wait: {:#?}", rig.flow());
    // The server still has the session: Retry gives it its role prompt, not "Continue".
    api.set(&prompt, 200, Value::Null);
    api.set(&format!("GET /api/session/{retro}"), 200, json!({ "data": { "id": retro } }));
    api.set("GET /api/session/active", 200, json!({ "data": {} }));
    rig.flows.actions.push(Action::RetryFlow(rig.key.clone()));
    rig.until("the retry's prompt", |_| api.routes().iter().filter(|r| **r == prompt).count() == 2);
    let text = prompt_of(&api, &retro);
    assert!(text.contains("present the candidates and change nothing"), "{text}");
    assert_eq!(rig.flow().phase, Phase::Retro, "not done before retro ran");
    // Its run's Idle only now ends the flow.
    rig.run(&retro, "succeeded", json!({}));
    rig.until("the flow's end", |r| r.flow().phase == Phase::Done);
    assert!(rig.flow().unprompted.is_empty(), "{:#?}", rig.flow());
    rig.link.close();
}

#[test]
fn devflow_review_live_a_second_idle_on_a_diagnose_that_logged_a_design_change_starts_one_planning_session() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (dir, mut rig) = diagnosing(&tmp, &api);
    let diagnose = rig.of(Role::Diagnose).id;
    let path = dir.join(".scratch/export-csv/FLOW.md");
    let text = std::fs::read_to_string(&path).unwrap() + "- L2 (diagnosis): design change: exports need a new setting\n";
    std::fs::write(path, text).unwrap();
    rig.run(&diagnose, "succeeded", json!({}));
    // The same Idle again (a resync), before the first reading lands.
    rig.link.handoffs(&mut rig.sessions, &mut rig.flows, vec![(diagnose.clone(), RunState::Idle)], &rig.settings, Path::new("/skills"));
    rig.until("planning", |r| r.flow().phase == Phase::Planning);
    rig.settle("the replan");
    drain_a_while(&mut rig);
    let planning: Vec<&str> = rig.flow().sessions.iter().filter(|s| s.role == Role::Planning && s.id != "p1").map(|s| s.id.as_str()).collect();
    assert_eq!(planning.len(), 1, "one planning session: {:#?}", rig.flow());
    assert_eq!(api.routes().iter().filter(|r| *r == "POST /api/session").count(), 2, "diagnose and one planning");
    rig.link.close();
}

#[test]
fn devflow_review_live_at_done_a_worktree_an_active_session_works_in_is_kept() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig) = reviewed(&tmp, &api);
    empty_pages(&api, &rig);
    rig.act(Action::RunRetro(rig.key.clone()), "retro to start");
    let retro = rig.of(Role::Retro).id;
    // The user steered merged t01's implementer and the code-review session: both work.
    let (s1, cr) = (rig.of(Role::Implementer).id, rig.of(Role::CodeReview).id);
    rig.event("session.execution.started", json!({ "sessionID": s1 }));
    rig.event("session.execution.started", json!({ "sessionID": cr }));
    rig.run(&retro, "succeeded", json!({}));
    rig.until("the flow's end", |r| r.flows.reviews.get(&r.key).is_some_and(|v| v.cleanup.is_some()));
    let repo = rig.repo();
    assert!(repo.ticket_dir(1).is_dir(), "t01's worktree survives");
    assert!(repo.integration_dir().is_dir(), "the integration worktree survives");
    let cleanup = rig.flows.reviews[&rig.key].cleanup.clone().unwrap();
    let kept: Vec<&str> = cleanup.kept.iter().map(|k| k.what.as_str()).collect();
    assert_eq!((kept, cleanup.removed.is_empty()), (vec!["t01", "integration"], true), "{cleanup:?}");
    rig.link.close();
}

#[test]
fn devflow_review_live_retry_on_a_sessionless_failed_fix_is_refused_while_the_cap_is_full() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let dir = project(&tmp, &tickets_done(), false);
    let data = Tmp::new();
    let tickets = vec![TicketRecord { id: "fix".into(), state: TicketState::Failed, reason: Some("no worktree".into()) }];
    let saved = in_review(&data, &dir, 1, tickets, Vec::new());
    std::fs::write(dir.join(".scratch/export-csv/review-comments.md"), "- a.txt:1: Say two.\n").unwrap();
    let mut rig = Rig::restart(&api, &dir, data, &saved);
    rig.settle("the restore");
    // Another flow's four agents hold every slot.
    let busy = (1..=4).map(|n| TicketRecord { id: format!("t0{n}"), state: TicketState::Running, reason: None }).collect();
    let other = FlowRecord {
        project: dir.join("other"),
        slug: "other".into(),
        base_branch: "main".into(),
        phase: Phase::Build,
        tickets: busy,
        ..FlowRecord::default()
    };
    rig.sessions.saved.flows.push(other);
    rig.act(Action::RetryTicket(rig.key.clone(), "fix".into()), "the retry");
    drain_a_while(&mut rig);
    assert_eq!(rig.state("fix"), TicketState::Failed);
    assert!(rig.newest(Role::Fix).is_none(), "no fix session: {:#?}", rig.flow());
    let error = rig.flows.boards.get(&rig.key).and_then(|b| b.error.clone());
    assert_eq!(error.as_deref(), Some("4 agents are already working. Try again when one of them is done."));
    rig.link.close();
}

#[test]
fn devflow_review_live_comments_stay_when_their_file_cannot_be_written() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (dir, mut rig) = reviewed(&tmp, &api);
    std::fs::create_dir_all(dir.join(".scratch/export-csv/review-comments.md")).unwrap();
    rig.comment(1, "Say two as well.");
    rig.act(Action::SendToFix(rig.key.clone()), "the fix");
    rig.until("the fix fails", |r| r.state("fix") == TicketState::Failed);
    assert_eq!(rig.flows.reviews[&rig.key].comments.len(), 1, "the comments are kept");
    assert!(rig.newest(Role::Fix).is_none());
    rig.link.close();
}

#[test]
fn devflow_review_live_retros_prompt_names_a_session_the_server_no_longer_has() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (_dir, mut rig) = reviewed(&tmp, &api);
    let (implementer, cr) = (rig.of(Role::Implementer).id, rig.of(Role::CodeReview).id);
    // The server still has code review's session; the implementer's is gone (a 404).
    api.set(&format!("GET /api/session/{cr}/message?limit=200&order=asc"), 200, json!({ "data": [], "cursor": { "next": null } }));
    rig.act(Action::RunRetro(rig.key.clone()), "retro to start");
    let text = prompt_of(&api, &rig.of(Role::Retro).id);
    assert!(text.contains("could not be exported") && text.contains(&format!("- implementer session {implementer}\n")), "{text}");
    assert!(!text.contains(&format!("codeReview session {cr}")), "{text}");
    rig.link.close();
}

#[test]
fn devflow_review_live_retry_after_a_failed_handoff_read_reads_again_and_prompts_nobody() {
    let (tmp, api) = (Tmp::new(), FakeApi::new(&[]).with_sessions());
    let (dir, mut rig) = diagnosing(&tmp, &api);
    let integration = rig.repo().integration_dir();
    let diagnose = rig.of(Role::Diagnose).id;
    commit(&integration, "fix.txt", "fixed\n");
    // The integration worktree is not there when diagnose goes Idle: git cannot be read.
    let away = integration.with_extension("away");
    std::fs::rename(&integration, &away).unwrap();
    rig.run(&diagnose, "succeeded", json!({}));
    rig.until("the wait", |r| r.flow().waiting.is_some());
    rig.settle("the read");
    assert_eq!(rig.flow().phase, Phase::Diagnose);
    // The wait survives a restart.
    rig.link.close();
    let saved = rig.sessions.saved.clone();
    let data = std::mem::replace(&mut rig.data, Tmp::new());
    let mut rig = Rig::restart(&api, &dir, data, &saved);
    rig.settle("the restore");
    assert!(rig.flow().waiting.is_some(), "{:#?}", rig.flow());
    // The cause fixed, Retry reads git again; the agent is told nothing.
    std::fs::rename(&away, &integration).unwrap();
    let told = |api: &FakeApi| api.routes().iter().filter(|r| r.starts_with(&format!("POST /api/session/{diagnose}/"))).count();
    let before = told(&api);
    rig.act(Action::RetryFlow(rig.key.clone()), "the retry");
    rig.until("the read", |r| r.flow().phase != Phase::Diagnose || r.of(Role::Diagnose).id != diagnose);
    rig.settle("code review's start");
    assert_eq!((rig.flow().phase, rig.flow().waiting.as_deref()), (Phase::Review, None), "{:#?}", rig.flow());
    assert_eq!(rig.of(Role::Diagnose).id, diagnose, "no new diagnose session");
    assert_eq!(told(&api), before, "no prompt to the diagnose session: {:?}", api.routes());
    rig.link.close();
}
