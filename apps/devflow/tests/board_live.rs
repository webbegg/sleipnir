//! The live build board (S10, T12 unit B), Unix only: Start build, the planning loop, the ticket
//! sessions' hand-offs, merging and "Resolve with agent", Retry and Stop, through the link,
//! against a fake server and temp repos (each with its own identity; no real repo is touched).

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_api.rs"]
mod fake_api;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use fake_api::FakeApi;
use serde_json::{Value, json};
use sleipnir_devflow::client::Event;
use sleipnir_devflow::config::{Role, Settings};
use sleipnir_devflow::flow::board::Refusal;
use sleipnir_devflow::flow::doc::{FlowDoc, Status};
use sleipnir_devflow::flow::worktrees::Repo;
use sleipnir_devflow::flows::{Action, Flows, Key};
use sleipnir_devflow::live_sessions::{self, Link};
use sleipnir_devflow::session::Sessions;
use sleipnir_devflow::session::hub::Action as SessionAction;
use sleipnir_devflow::session::prompt::CONTINUE;
use sleipnir_devflow::session::saved::{self, FlowRecord, Phase, Saved, SessionRecord, TicketState};
use sleipnir_devflow::terminal::Terminals;

const ROUTING: &str = include_str!("fixtures/flow/routing.md");
const SLUG: &str = "export-csv";

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-board-live-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

/// A project on `main` with one commit and an identity in its config (devflow's merge commits
/// need one), its flow's `FLOW.md` with Tickets done, and `tickets` (`(file, Blocked by)`).
fn project(tmp: &Tmp, tickets: &[(&str, &str)]) -> PathBuf {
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
    let done = ROUTING.replace("| 8 | Tickets | run | always | pending | |", "| 8 | Tickets | run | always | done | |");
    std::fs::write(flow.join("FLOW.md"), done).unwrap();
    for (file, blocked) in tickets {
        let n = &file[..2];
        let text = format!(
            "# {n}: Ticket {n}\n\n**What to build:** Part {n}.\n\n**Blocked by:** {blocked}\n\n**Status:** ready-for-agent\n\n- [ ] it works\n"
        );
        std::fs::write(flow.join("issues").join(file), text).unwrap();
    }
    dir
}

/// `flows.json` with the flow in Build, Start build not pressed yet.
fn saved_flow(project: &Path) -> Saved {
    let flow =
        FlowRecord { project: project.to_owned(), slug: SLUG.into(), base_branch: "main".into(), phase: Phase::Build, ..FlowRecord::default() };
    Saved { format: saved::FORMAT, flows: vec![flow] }
}

struct Rig {
    link: Link,
    sessions: Sessions,
    terminals: Terminals,
    flows: Flows,
    settings: Settings,
    data: Tmp,
    key: Key,
    /// A tick each time a worker sends the link something (the link's waker).
    wakes: Receiver<()>,
}

/// How long [`Rig::until`] waits with no worker sending anything before it gives up: a backstop
/// for a hang, not a budget for the work (a slow machine only makes the workers send later).
const STALL: Duration = Duration::from_secs(120);

/// How long [`Rig::until`] waits in all, however often the workers send: a backstop for a worker
/// that never stops sending (a kick loop), under plain `cargo test` too.
const LIMIT: Duration = Duration::from_secs(600);

impl Rig {
    /// Devflow restarted with `project`'s flow in Build, connected to `api`.
    fn new(api: &FakeApi, project: &Path) -> Rig {
        Rig::restart(api, project, Tmp::new(), &saved_flow(project))
    }

    /// Devflow restarted on the data folder `data`, with `flows.json` as `saved`.
    fn restart(api: &FakeApi, project: &Path, data: Tmp, saved: &Saved) -> Rig {
        saved::save(&data.0, saved).unwrap();
        let (wake, wakes) = mpsc::channel();
        let mut link = Link::new(
            Arc::new(move || {
                let _ = wake.send(());
            }),
            data.0.clone(),
        );
        let mut sessions = Sessions::default();
        link.connect(&api.url, "pw", &mut sessions);
        let key = (project.to_owned(), SLUG.to_owned());
        let mut rig =
            Rig { link, sessions, terminals: Terminals::default(), flows: Flows::default(), settings: Settings::default(), data, key, wakes };
        rig.drain();
        rig
    }

    fn drain(&mut self) {
        let skills = Path::new("/skills");
        live_sessions::drain(&mut self.link, &mut self.sessions, &mut self.terminals, &mut self.flows, &self.settings, skills);
    }

    /// Drains until `done`, woken by what the workers send rather than by the clock: it fails only
    /// when no worker has sent anything for [`STALL`], or after [`LIMIT`] in all. (It also drains
    /// every 50 ms, for a condition on the fake server's requests, which wake nothing.)
    fn until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let (mut heard, began) = (Instant::now(), Instant::now());
        loop {
            self.drain();
            if done(self) {
                return;
            }
            match self.wakes.recv_timeout(Duration::from_millis(50)) {
                Ok(()) => heard = Instant::now(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => panic!("the link is gone, waiting for {what}"),
            }
            let stalled = heard.elapsed() >= STALL || began.elapsed() >= LIMIT;
            assert!(!stalled, "stalled waiting for {what}: {:#?} {:?}", self.flow(), self.flows.boards.get(&self.key));
        }
    }

    /// Drains until the flow's build worker is done and nothing waits for another.
    fn settle(&mut self, what: &str) {
        self.until(what, |r| r.flows.boards.get(&r.key).is_some_and(|b| !b.busy && !b.has_work()));
    }

    fn flow(&self) -> &FlowRecord {
        &self.sessions.saved.flows[0]
    }

    fn state(&self, ticket: &str) -> (TicketState, Option<String>) {
        let t = self.flow().tickets.iter().find(|t| t.id == ticket).unwrap_or_else(|| panic!("no {ticket}: {:#?}", self.flow()));
        (t.state, t.reason.clone())
    }

    /// The newest session of `ticket`.
    fn session(&self, ticket: &str) -> SessionRecord {
        self.flow().sessions.iter().rev().find(|s| s.ticket.as_deref() == Some(ticket)).cloned().unwrap_or_else(|| panic!("no session of {ticket}"))
    }

    fn event(&mut self, kind: &str, data: Value) {
        let event = Event { kind: kind.into(), data };
        self.link.event(&event, &mut self.sessions, &mut self.flows, &self.settings, Path::new("/skills"));
    }

    /// `session`'s run starts and ends `end` (`succeeded`, `failed`, `interrupted`).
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

    fn start_build(&mut self) {
        self.flows.actions.push(Action::StartBuild(self.key.clone()));
        self.drain();
        self.settle("the build to start");
    }
}

fn body(api: &FakeApi, route: &str) -> Value {
    api.seen().into_iter().rev().find(|s| s.route == route).unwrap_or_else(|| panic!("{route} not requested: {:?}", api.routes())).body
}

fn prompts(api: &FakeApi) -> usize {
    api.routes().iter().filter(|r| r.ends_with("/prompt")).count()
}

/// The model id of `role` in the default settings (`provider/id`).
fn model_id(role: Role) -> String {
    Settings::default().models.get(role).split_once('/').unwrap().1.to_owned()
}

/// Commits `name` with `text` in the worktree `dir`.
fn commit(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", &format!("add {name}")]);
}

#[test]
fn devflow_board_live_start_build_creates_integration_and_starts_implementers_for_the_frontier_only() {
    let tmp = Tmp::new();
    let none = "None";
    let dir = project(&tmp, &[("01-a.md", none), ("02-b.md", "01"), ("03-c.md", none), ("04-d.md", none), ("05-e.md", none), ("06-f.md", none)]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    assert!(rig.flows.boards.contains_key(&rig.key), "a restored flow in Build has its board");
    assert!(api.writes().is_empty(), "nothing starts before Start build");
    rig.start_build();
    // Integration: the branch at main's sha, recorded once git and FLOW.md went through.
    let main = git(&dir, &["rev-parse", "main"]);
    assert_eq!(git(&dir, &["rev-parse", "devflow/export-csv/integration"]), main);
    assert_eq!((rig.flow().base_sha.as_str(), rig.flow().integration_branch.as_deref()), (main.as_str(), Some("devflow/export-csv/integration")));
    let doc = FlowDoc::parse(&std::fs::read_to_string(dir.join(".scratch/export-csv/FLOW.md")).unwrap());
    assert_eq!(doc.status(), Some(Status::InProgress));
    assert_eq!((doc.row(9).unwrap().state.as_str(), doc.row(9).unwrap().pointer.as_str()), ("in progress", "devflow/export-csv/integration"));
    // The frontier only, under the cap: 01, 03, 04, 05; 02 is blocked, 06 waits for a slot.
    let repo = rig.repo();
    for n in [1, 3, 4, 5] {
        let id = format!("t{n:02}");
        let s = rig.session(&id);
        assert_eq!((s.role, &s.dir, rig.state(&id).0), (Role::Implementer, &repo.ticket_dir(n), TicketState::Running), "{id}");
        assert!(repo.ticket_dir(n).join("README.md").is_file(), "{id}'s worktree");
    }
    assert_eq!((rig.state("t02").0, rig.state("t06").0), (TicketState::Blocked, TicketState::Ready));
    assert_eq!(rig.flow().sessions.len(), 4);
    assert_eq!(prompts(&api), 4);
    let first = rig.session("t01").id;
    assert_eq!(body(&api, &format!("POST /api/session/{first}/model"))["model"]["id"], model_id(Role::Implementer), "the implementer's model");
    let text = body(&api, &format!("POST /api/session/{first}/prompt"))["text"].as_str().unwrap().to_owned();
    assert!(text.contains(&format!("{}/.scratch/export-csv/issues/01-a.md", dir.display())), "{text}");
    assert!(text.contains("`devflow/export-csv/t01`") && text.contains("`devflow/export-csv/integration`"), "{text}");
    assert!(saved::load(&rig.data.0).unwrap().flows[0].sessions.len() == 4, "flows.json holds them");
    // Another plan starts nothing more.
    rig.flows.boards.get_mut(&rig.key).unwrap().plan_wanted = true;
    rig.flows.actions.push(Action::UseNewBase(rig.key.clone()));
    rig.drain();
    rig.settle("another plan");
    assert_eq!(rig.flow().sessions.len(), 4, "no ticket starts twice");
    rig.link.close();
}

#[test]
fn devflow_board_live_start_build_refuses_a_ticket_without_blocked_by_and_starts_nothing() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("02-b.md", "")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    let before = std::fs::read_to_string(dir.join(".scratch/export-csv/FLOW.md")).unwrap();
    // The button is off, but a Start build that gets through anyway is checked again.
    rig.start_build();
    let error = rig.flows.boards.get(&rig.key).and_then(|b| b.error.clone());
    assert_eq!(error, Some(Refusal::NoBlockedBy(vec![2]).to_string()));
    assert_eq!(git(&dir, &["branch", "--list", "devflow/export-csv/integration"]), "", "no integration branch");
    assert!(rig.flow().integration_branch.is_none() && rig.flow().base_sha.is_empty(), "{:#?}", rig.flow());
    assert!(rig.flow().sessions.is_empty() && api.writes().is_empty(), "no agent starts");
    assert_eq!(std::fs::read_to_string(dir.join(".scratch/export-csv/FLOW.md")).unwrap(), before, "FLOW.md untouched");
    rig.link.close();
}

#[test]
fn devflow_board_live_an_implementer_idle_with_a_commit_is_merged_and_its_ticket_done() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("02-b.md", "01")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    let repo = rig.repo();
    let s1 = rig.session("t01").id;
    // Idle with no commit: waiting, "no commits".
    rig.run(&s1, "succeeded", json!({}));
    rig.settle("the hand-off");
    assert_eq!(rig.state("t01"), (TicketState::Waiting, Some("no commits".into())));
    // A steer, then a commit: review, merged, done.
    commit(&repo.ticket_dir(1), "a.txt", "one\n");
    rig.run(&s1, "succeeded", json!({}));
    rig.settle("the merge");
    assert_eq!(rig.state("t01").0, TicketState::Done);
    assert!(git(&dir, &["log", "--format=%s", "devflow/export-csv/integration"]).contains("Merge devflow/export-csv/t01"));
    let file = std::fs::read_to_string(dir.join(".scratch/export-csv/issues/01-a.md")).unwrap();
    assert!(file.contains("**Status:** done"), "{file}");
    assert!(repo.ticket_dir(1).is_dir(), "cleanup waits for Clean up (S10): an agent may still be there");
    // 01 merged unblocks 02, which starts.
    assert_eq!(rig.state("t02").0, TicketState::Running);
    assert_eq!(rig.session("t02").dir, repo.ticket_dir(2));
    // 02 merged: every ticket is done, the Build row too, and the flow goes on to code review
    // (S11, tested in review_live.rs).
    commit(&repo.ticket_dir(2), "b.txt", "two\n");
    let s2 = rig.session("t02").id;
    rig.run(&s2, "succeeded", json!({}));
    rig.settle("the second merge");
    assert_eq!(rig.state("t02").0, TicketState::Done);
    assert_eq!(rig.flow().phase, Phase::Review);
    let doc = FlowDoc::parse(&std::fs::read_to_string(dir.join(".scratch/export-csv/FLOW.md")).unwrap());
    assert_eq!(doc.row(9).unwrap().state, "done");
    assert!(repo.integration_dir().is_dir(), "the integration worktree stays until the flow is done");
    // Clean up: the merged tickets' clean worktrees and branches go; integration stays.
    rig.flows.actions.push(Action::CleanUp(rig.key.clone()));
    rig.drain();
    rig.settle("the cleanup");
    assert!(!repo.ticket_dir(1).exists() && !repo.ticket_dir(2).exists());
    let branches = git(&dir, &["for-each-ref", "--format=%(refname:short)", "refs/heads/devflow/"]);
    assert_eq!(branches, "devflow/export-csv/integration");
    assert!(rig.flows.boards[&rig.key].kept.is_empty(), "{:?}", rig.flows.boards[&rig.key].kept);
    rig.link.close();
}

#[test]
fn devflow_board_live_leftovers_an_untracked_cargo_lock_waits_named_and_retry_names_it() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    let repo = rig.repo();
    let s1 = rig.session("t01").id;
    // The ticket's work is committed, but `cargo test` left an untracked Cargo.lock.
    commit(&repo.ticket_dir(1), "a.txt", "one\n");
    std::fs::write(repo.ticket_dir(1).join("Cargo.lock"), "# lock\n").unwrap();
    rig.run(&s1, "succeeded", json!({}));
    rig.settle("the hand-off");
    assert_eq!(rig.state("t01"), (TicketState::Waiting, Some("uncommitted changes: Cargo.lock".into())));
    // Retry names the file, read again now, and repeats the rule instead of "Continue".
    std::fs::write(repo.ticket_dir(1).join("my notes.txt"), "n\n").unwrap();
    api.set(&format!("GET /api/session/{s1}"), 200, json!({ "data": { "id": s1 } }));
    api.set("GET /api/session/active", 200, json!({ "data": {} }));
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "t01".into()));
    rig.drain();
    let route = format!("POST /api/session/{s1}/prompt");
    rig.until("the retry's prompt", |_| api.routes().iter().filter(|r| **r == route).count() == 2);
    let text = body(&api, &route)["text"].as_str().unwrap().to_owned();
    assert!(text.contains("`Cargo.lock`, `my notes.txt`") && text.contains("`.gitignore`") && text.contains("`git status` clean"), "{text}");
    // The agent ignores it in a commit: its next Idle reviews and merges.
    commit(&repo.ticket_dir(1), ".gitignore", "Cargo.lock\nmy notes.txt\n");
    rig.run(&s1, "succeeded", json!({}));
    rig.settle("the merge");
    assert_eq!(rig.state("t01").0, TicketState::Done);
    rig.link.close();
}

#[test]
fn devflow_board_live_a_conflict_waits_with_resolve_which_starts_a_merger_in_integration() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("03-c.md", "None")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    let repo = rig.repo();
    commit(&repo.ticket_dir(1), "same.txt", "one\n");
    commit(&repo.ticket_dir(3), "same.txt", "three\n");
    let (s1, s3) = (rig.session("t01").id, rig.session("t03").id);
    rig.run(&s1, "succeeded", json!({}));
    rig.settle("the first merge");
    rig.run(&s3, "succeeded", json!({}));
    rig.settle("the conflict");
    assert_eq!(rig.state("t03"), (TicketState::Waiting, Some("merge conflict".into())));
    assert!(git(&repo.integration_dir(), &["status", "--porcelain"]).is_empty(), "aborted: integration is clean");
    // Resolve with agent: a merger in the integration worktree, told the branch, on its model.
    rig.flows.actions.push(Action::Resolve(rig.key.clone(), "t03".into()));
    rig.drain();
    rig.settle("the merger");
    let merger = rig.session("t03");
    assert_eq!((merger.role, &merger.dir), (Role::Merger, &repo.integration_dir()));
    assert_eq!(rig.state("t03").0, TicketState::Running);
    assert_eq!(body(&api, &format!("POST /api/session/{}/model", merger.id))["model"]["id"], model_id(Role::Merger));
    let text = body(&api, &format!("POST /api/session/{}/prompt", merger.id))["text"].as_str().unwrap().to_owned();
    assert!(text.contains("Merge branch `devflow/export-csv/t03`") && text.contains("/agents/merger.md"), "{text}");
    // The merger fails: the ticket fails with its message, and Retry targets the merger.
    rig.run(&merger.id, "failed", json!({ "error": { "type": "provider", "message": "overloaded" } }));
    assert_eq!(rig.state("t03"), (TicketState::Failed, Some("overloaded".into())));
    api.set(&format!("GET /api/session/{}", merger.id), 200, json!({ "data": { "id": merger.id } }));
    api.set("GET /api/session/active", 200, json!({ "data": {} }));
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "t03".into()));
    rig.drain();
    let route = format!("POST /api/session/{}/prompt", merger.id);
    rig.until("the retry's prompt", |_| api.routes().iter().filter(|r| **r == route).count() == 2);
    assert_eq!(body(&api, &route)["text"], CONTINUE);
    assert_eq!(body(&api, &format!("POST /api/session/{}/model", merger.id))["model"]["id"], model_id(Role::Merger));
    // The merger's own Idle: merged and clean → done. The retry's cycle is over first: the test
    // stands in for the merger, and nothing of devflow's should run in its worktree meanwhile.
    rig.settle("the retry's cycle");
    let integration = repo.integration_dir();
    let merge = Command::new("git").arg("-C").arg(&integration).args(["merge", "--no-edit", "devflow/export-csv/t03"]).output().unwrap();
    // It conflicts (exit 1), but it must have begun: else the commit below has no message.
    let begun = Command::new("git").arg("-C").arg(&integration).args(["rev-parse", "-q", "--verify", "MERGE_HEAD"]).output().unwrap();
    assert!(begun.status.success(), "the merger's merge never began: {}", String::from_utf8_lossy(&merge.stderr));
    std::fs::write(integration.join("same.txt"), "one\nthree\n").unwrap();
    git(&integration, &["add", "same.txt"]);
    git(&integration, &["commit", "-q", "--no-edit"]);
    rig.run(&merger.id, "succeeded", json!({}));
    rig.settle("the merger's hand-off");
    assert_eq!(rig.state("t03").0, TicketState::Done);
    assert!(std::fs::read_to_string(dir.join(".scratch/export-csv/issues/03-c.md")).unwrap().contains("**Status:** done"));
    rig.link.close();
}

#[test]
fn devflow_board_live_a_base_branch_that_moved_waits_until_use_new_base() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("02-b.md", "01")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    let repo = rig.repo();
    // The user commits on main; 01 is then ready to merge, but nothing merges or starts.
    commit(&dir, "user.txt", "mine\n");
    commit(&repo.ticket_dir(1), "a.txt", "one\n");
    let s1 = rig.session("t01").id;
    rig.run(&s1, "succeeded", json!({}));
    rig.settle("the plan");
    assert_eq!(rig.flow().waiting.as_deref(), Some("the base branch moved"));
    assert_eq!(rig.state("t01").0, TicketState::Review, "not merged while the flow waits");
    // Use new base: the sha is recorded again, and the build goes on (01 merges, 02 starts).
    rig.flows.actions.push(Action::UseNewBase(rig.key.clone()));
    rig.drain();
    rig.settle("the new base");
    assert_eq!(rig.flow().base_sha, git(&dir, &["rev-parse", "main"]));
    assert_eq!(rig.flow().waiting, None);
    rig.until("the merge and the next start", |r| r.state("t01").0 == TicketState::Done && r.state("t02").0 == TicketState::Running);
    rig.link.close();
}

#[test]
fn devflow_board_live_stopping_an_agent_interrupts_it_and_fails_its_ticket_and_retry_reuses_its_worktree() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("02-b.md", "None")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    let (s1, s2) = (rig.session("t01").id, rig.session("t02").id);
    // The capsule's Stop asks for the session's interrupt; the interrupted run fails its ticket.
    rig.event("session.execution.started", json!({ "sessionID": s1 }));
    rig.sessions.actions.push(SessionAction::Stop { session: s1.clone() });
    rig.drain();
    let route = format!("POST /api/session/{s1}/interrupt");
    rig.until("the interrupt", |_| api.routes().contains(&route));
    rig.event("session.execution.interrupted", json!({ "sessionID": s1, "reason": "user" }));
    assert_eq!(rig.state("t01"), (TicketState::Failed, Some("interrupted".into())));
    // A failed implementer's ticket fails with the error's message.
    rig.run(&s2, "failed", json!({ "error": { "type": "provider", "message": "model not found" } }));
    assert_eq!(rig.state("t02"), (TicketState::Failed, Some("model not found".into())));
    rig.settle("the plans after the failures");
    assert_eq!(rig.flow().sessions.len(), 2, "a failed ticket is never picked again");
    // Retry on a gone implementer: a new session in the same worktree, with the implementer's
    // prompt on the same branch.
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "t02".into()));
    rig.drain();
    rig.until("the new session", |r| r.session("t02").id != s2);
    let new = rig.session("t02");
    assert_eq!((new.role, &new.dir), (Role::Implementer, &rig.repo().ticket_dir(2)));
    let route = format!("POST /api/session/{}/prompt", new.id);
    rig.until("its prompt", |_| api.routes().contains(&route));
    let text = body(&api, &route)["text"].as_str().unwrap().to_owned();
    assert!(text.contains("issues/02-b.md") && text.contains("`devflow/export-csv/t02`"), "{text}");
    rig.link.close();
}

#[test]
fn devflow_board_live_resolve_and_retry_wait_behind_the_plans_gate() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("03-c.md", "None")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    let repo = rig.repo();
    commit(&repo.ticket_dir(1), "same.txt", "one\n");
    commit(&repo.ticket_dir(3), "same.txt", "three\n");
    let (s1, s3) = (rig.session("t01").id, rig.session("t03").id);
    rig.run(&s1, "succeeded", json!({}));
    rig.settle("the first merge");
    rig.run(&s3, "succeeded", json!({}));
    rig.settle("the conflict");
    // Resolve pressed twice: the ticket holds its slot at once, and one merger is made.
    rig.flows.actions.push(Action::Resolve(rig.key.clone(), "t03".into()));
    rig.flows.actions.push(Action::Resolve(rig.key.clone(), "t03".into()));
    rig.drain();
    assert_eq!(rig.state("t03").0, TicketState::Running, "held before its merger exists");
    rig.settle("the merger");
    assert_eq!(rig.flow().sessions.iter().filter(|s| s.role == Role::Merger).count(), 1, "one merger");
    // The user commits on main, and the merger fails: Retry starts nothing until Use new base.
    let merger = rig.session("t03").id;
    commit(&dir, "user.txt", "mine\n");
    rig.run(&merger, "failed", json!({ "error": { "type": "provider", "message": "overloaded" } }));
    rig.settle("the plan after the failure");
    assert_eq!(rig.flow().waiting.as_deref(), Some("the base branch moved"));
    let before = prompts(&api);
    rig.flows.actions.push(Action::RetryTicket(rig.key.clone(), "t03".into()));
    rig.drain();
    rig.settle("the refused retry");
    assert_eq!(prompts(&api), before, "no prompt while the base branch moved");
    let error = rig.flows.boards[&rig.key].error.clone().unwrap_or_default();
    assert!(error.contains("base branch moved"), "{error}");
    assert_eq!(rig.state("t03").0, TicketState::Failed);
    rig.link.close();
}

#[test]
fn devflow_board_live_a_restart_puts_a_ticket_left_starting_back_and_starts_it() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("02-b.md", "None")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    rig.link.close();
    // As if devflow quit between the plan and t02's session: t02 running, with no session.
    let mut saved = rig.sessions.saved.clone();
    saved.flows[0].sessions.retain(|s| s.ticket.as_deref() != Some("t02"));
    assert_eq!(saved.flows[0].tickets.iter().find(|t| t.id == "t02").unwrap().state, TicketState::Running);
    let data = std::mem::replace(&mut rig.data, Tmp::new());
    let mut rig = Rig::restart(&api, &dir, data, &saved);
    rig.until("t02's new session", |r| r.flow().sessions.iter().any(|s| s.ticket.as_deref() == Some("t02")));
    rig.settle("the restart's plan");
    let s = rig.session("t02");
    assert_eq!((s.role, &s.dir, rig.state("t02").0), (Role::Implementer, &rig.repo().ticket_dir(2), TicketState::Running));
    assert_eq!(rig.flow().sessions.iter().filter(|s| s.ticket.as_deref() == Some("t02")).count(), 1, "started once");
    rig.link.close();
}

#[test]
fn devflow_board_live_a_merge_removes_nothing_and_clean_up_removes_only_what_is_safe() {
    let tmp = Tmp::new();
    let dir = project(&tmp, &[("01-a.md", "None"), ("03-c.md", "None")]);
    let api = FakeApi::new(&[]).with_sessions();
    let mut rig = Rig::new(&api, &dir);
    rig.start_build();
    let repo = rig.repo();
    let has_branch = |n: u32| !git(&dir, &["branch", "--list", &format!("devflow/export-csv/t{n:02}")]).is_empty();
    for (n, file) in [(1, "a.txt"), (3, "c.txt")] {
        let id = format!("t{n:02}");
        commit(&repo.ticket_dir(n), file, "x\n");
        let s = rig.session(&id).id;
        rig.run(&s, "succeeded", json!({}));
        rig.settle("the merge");
        assert_eq!(rig.state(&id).0, TicketState::Done, "{id}");
        // No cleanup after a merge (S10): an agent may still be there.
        assert!(repo.ticket_dir(n).is_dir() && has_branch(n), "{id}'s worktree and branch stay after its merge");
    }
    // t03's worktree has work left in it: Clean up keeps it, and says why.
    std::fs::write(repo.ticket_dir(3).join("wip.txt"), "half\n").unwrap();
    rig.flows.actions.push(Action::CleanUp(rig.key.clone()));
    rig.drain();
    rig.settle("the cleanup");
    assert!(!repo.ticket_dir(1).exists() && !has_branch(1), "t01 removed");
    assert!(repo.ticket_dir(3).is_dir() && has_branch(3), "t03 kept");
    let kept: Vec<(&str, &str)> = rig.flows.boards[&rig.key].kept.iter().map(|k| (k.what.as_str(), k.reason.as_str())).collect();
    assert_eq!(kept, [("t03", "it has uncommitted changes")]);
    rig.link.close();
}
