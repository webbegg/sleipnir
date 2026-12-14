//! The live side of review, retro and the bug route (S11): the code-review, retro and diagnose
//! sessions' starts and hand-offs, the review screen's diff, "Send to fix session", "Run retro",
//! Retry on a waiting flow, "Use new base" after Build, the flow's end and what a restore picks
//! up. Every server call, every `git` and every file write runs on a worker; the UI thread
//! applies what they send through [`crate::flows::review::apply`].
//!
//! A fix is a board item: its worker sends the board's own messages (`Session`, `TicketFailed`),
//! and its hand-off, Retry and merge are the build board's ([`super::build`]).

use std::path::{Path, PathBuf};

use super::{Link, Msg as Live, RolePrompt};
use crate::client::Client;
use crate::config::{self, Role, Settings};
use crate::flow::board::{self, Item};
use crate::flow::new::flow_dir;
use crate::flow::review::{self as decide, Comment, DiagnoseOutcome};
use crate::flow::triage::Next;
use crate::flow::worktrees::{self, Cleanup, Kept, Repo};
use crate::flow::{review_files, store};
use crate::flows::apply::Msg as FlowMsg;
use crate::flows::build::{Msg as BuildMsg, branch_of};
use crate::flows::review::{self, FlowHandoff, How, Load, Msg, Resume, Retry};
use crate::flows::{Action, Flows, Key, flow_of, flow_of_mut};
use crate::session::Sessions;
use crate::session::export;
use crate::session::hub::Action as SessionAction;
use crate::session::prompt::{self, Build};
use crate::session::saved::{FlowRecord, Phase, SessionRecord};
use crate::t;

/// What the review workers need of the app and the settings, read when the work starts so a
/// changed model takes effect (D26).
#[derive(Clone, Debug)]
pub struct Env {
    pub app_dir: PathBuf,
    pub skills_dir: PathBuf,
    pub agents_dir: PathBuf,
    pub models: Settings,
}

impl Env {
    pub fn new(app_dir: &Path, settings: &Settings, skills_dir: &Path) -> Env {
        Env { app_dir: app_dir.to_owned(), skills_dir: skills_dir.to_owned(), agents_dir: config::agents_dir(skills_dir), models: settings.clone() }
    }

    fn model(&self, role: Role) -> String {
        self.models.models.get(role).to_owned()
    }
}

fn key_of(flow: &FlowRecord) -> Key {
    (flow.project.clone(), flow.slug.clone())
}

fn integration_of(flow: &FlowRecord) -> String {
    flow.integration_branch.clone().unwrap_or_else(|| format!("devflow/{}/integration", flow.slug))
}

/// What the S11 prompts name for `flow`.
fn names<'a>(skills: &'a Path, agents: &'a Path, dir: &'a Path, flow: &'a FlowRecord, integration: &'a str) -> Build<'a> {
    Build { skills_dir: skills, agents_dir: agents, flow_dir: dir, slug: &flow.slug, integration }
}

/// The spec code review reads: `spec.md`, or `FLOW.md` on a bug route (S11).
fn spec_of(flow: &FlowRecord, dir: &Path) -> PathBuf {
    dir.join(if review::bug_route(flow) { "FLOW.md" } else { "spec.md" })
}

/// The review comments files of `flow` that exist, by round.
fn comment_files(flow: &FlowRecord, dir: &Path) -> Vec<PathBuf> {
    (1..=flow.fix_round.max(1)).map(|n| dir.join(decide::comments_file(n))).filter(|p| p.is_file()).collect()
}

/// The exported sessions in `<dir>/sessions/`, by name.
fn exported(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join(export::SESSIONS_DIR))
        .map(|d| d.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect())
        .unwrap_or_default();
    files.sort();
    files
}

/// The role sessions of `flow` (retro's own aside) with no export in `<dir>/sessions/`: the ones
/// the export skipped, the server no longer having them.
fn unexported(flow: &FlowRecord, dir: &Path) -> Vec<(Role, String)> {
    let sessions = dir.join(export::SESSIONS_DIR);
    let missing = |(i, s): &(usize, &SessionRecord)| s.role != Role::Retro && !sessions.join(export::session_file(*i, s.role)).is_file();
    flow.sessions.iter().enumerate().filter(missing).map(|(_, s)| (s.role, s.id.clone())).collect()
}

/// The prompt a Retry gives a new code-review, retro, diagnose or fix session (D26): the one it
/// was started with, made on the worker. `None` for any other role.
pub(super) fn retry_prompt(flow: &FlowRecord, record: &SessionRecord, skills: &Path) -> Option<RolePrompt> {
    let item = record.ticket.as_deref().and_then(Item::parse);
    let (flow, skills, role) = (flow.clone(), skills.to_owned(), record.role);
    let fix_round = match (role, item) {
        (Role::Fix, Some(Item::Fix(n))) => n,
        (Role::CodeReview | Role::Retro | Role::Diagnose, None) => 0,
        _ => return None,
    };
    Some(Box::new(move || {
        let dir = flow_dir(&flow.project, &flow.slug);
        let agents = config::agents_dir(&skills);
        let integration = integration_of(&flow);
        let b = names(&skills, &agents, &dir, &flow, &integration);
        match role {
            Role::CodeReview => prompt::code_review_prompt(&b, &flow.base_sha, &spec_of(&flow, &dir)),
            Role::Diagnose => prompt::diagnose_prompt(&b, &dir.join("FLOW.md")),
            Role::Retro => prompt::retro_prompt(&skills, &dir, &flow.slug, &exported(&dir), &unexported(&flow, &dir), &comment_files(&flow, &dir)),
            _ => {
                let item = decide::fix_item(fix_round);
                let docs = worktrees::planning_docs(&flow.project, &integration);
                prompt::fix_prompt(&b, &dir.join(decide::comments_file(fix_round)), &branch_of(&flow.slug, &item.id()), &docs)
            }
        }
    }))
}

// --- workers ---

/// A flow session to make: its role, its folder, and the phase the flow is in once it is.
struct New<'a> {
    role: Role,
    dir: &'a Path,
    phase: Phase,
}

/// Makes the flow session `new`, announced before its prompt `text` on the role's model. `Err`
/// is why it could not be made; a prompt that fails makes the flow wait, the session marked as
/// never prompted (its Retry sends `text` again, not "Continue").
fn start_session(client: &Client, env: &Env, flow: &FlowRecord, new: New, text: &str, send: &dyn Fn(Msg)) -> Result<(), String> {
    let New { role, dir, phase } = new;
    let key = key_of(flow);
    let session = client.create_session(dir).map_err(|e| e.to_string())?;
    let record = SessionRecord { id: session.clone(), role, dir: dir.to_owned(), ticket: None, state: "idle".to_owned() };
    send(Msg::Started { key: key.clone(), record, phase });
    if let Err(e) = client.prompt(&session, &env.model(role), text) {
        send(Msg::Unprompted { key: key.clone(), session });
        send(Msg::Waiting { key, reason: e.to_string() });
    }
    Ok(())
}

/// The code-review session (S11), in the integration worktree, told the base sha and the spec
/// (`FLOW.md` on a bug route).
fn code_review(client: &Client, env: &Env, flow: &FlowRecord, send: &dyn Fn(Msg)) -> Result<(), String> {
    let repo = Repo::new(&env.app_dir, &flow.project, &flow.slug).map_err(|e| e.to_string())?;
    let dir = flow_dir(&flow.project, &flow.slug);
    let integration = integration_of(flow);
    let text = prompt::code_review_prompt(&names(&env.skills_dir, &env.agents_dir, &dir, flow, &integration), &flow.base_sha, &spec_of(flow, &dir));
    start_session(client, env, flow, New { role: Role::CodeReview, dir: &repo.integration_dir(), phase: Phase::Review }, &text, send)
}

/// The bug route's start (S11): the integration branch and worktree as Start build makes them,
/// the Diagnose row in progress, the log mark, then the diagnose session there.
fn diagnose(client: &Client, env: &Env, flow: &FlowRecord, send: &dyn Fn(Msg)) -> Result<(), String> {
    let repo = Repo::new(&env.app_dir, &flow.project, &flow.slug).map_err(|e| e.to_string())?;
    let started = repo.start_build(&flow.base_branch).map_err(|e| e.to_string())?;
    let dir = flow_dir(&flow.project, &flow.slug);
    review_files::diagnose_started(&dir, &flow.slug).map_err(|e| e.to_string())?;
    let doc = store::read(&dir.join("FLOW.md")).map_err(|e| e.to_string())?.doc;
    let key = key_of(flow);
    let integration = started.integration.branch.clone();
    send(Msg::DiagnoseBegun { key, base_sha: started.base_sha, integration: integration.clone(), log: decide::log_mark(&doc) });
    let text = prompt::diagnose_prompt(&names(&env.skills_dir, &env.agents_dir, &dir, flow, &integration), &dir.join("FLOW.md"));
    start_session(client, env, flow, New { role: Role::Diagnose, dir: &started.integration.dir, phase: Phase::Diagnose }, &text, send)
}

/// "Run retro" (S11): exports the flow's sessions, then the retro session in the project folder,
/// told those files, `FLOW.md` and the comments files.
fn retro(client: &Client, env: &Env, flow: &FlowRecord, send: &dyn Fn(Msg)) -> Result<(), String> {
    let dir = flow_dir(&flow.project, &flow.slug);
    let exported = export::export_sessions(client, &dir, flow).map_err(|e| e.to_string())?;
    let text = prompt::retro_prompt(&env.skills_dir, &dir, &flow.slug, &exported.written, &exported.skipped, &comment_files(flow, &dir));
    start_session(client, env, flow, New { role: Role::Retro, dir: &flow.project, phase: Phase::Retro }, &text, send)
}

/// A review round's fix session (S11): the comments file (written now, or the one a closed
/// devflow left), the fix's branch and worktree, the session there, announced to the board, then
/// prompted. Its failures fail the fix like a ticket's (D23), the comments staying on the screen
/// until their file is written; a comments file that was never written undoes the round.
fn fix(client: &Client, env: &Env, flow: &FlowRecord, item: Item, comments: Option<&[Comment]>, out: &dyn Fn(Live)) {
    let key = key_of(flow);
    let id = item.id();
    let failed = |session: Option<String>, reason: String| {
        out(Live::Build(BuildMsg::TicketFailed { key: key.clone(), ticket: id.clone(), session, reason }));
    };
    let dir = flow_dir(&flow.project, &flow.slug);
    let Item::Fix(round) = item else { return failed(None, t!("board.git.bad_name", name = id)) };
    let path = match comments {
        Some(comments) => match review_files::write_comments(&dir, round, comments) {
            Ok(path) => {
                out(Live::Review(Msg::CommentsSent { key: key.clone() }));
                path
            }
            Err(e) => return failed(None, e.to_string()),
        },
        None => dir.join(decide::comments_file(round)),
    };
    if !path.is_file() {
        return out(Live::Review(Msg::FixLost { key, item: id }));
    }
    let repo = match Repo::new(&env.app_dir, &flow.project, &flow.slug) {
        Ok(repo) => repo,
        Err(e) => return failed(None, e.to_string()),
    };
    let worktree = match repo.ticket(item) {
        Ok(worktree) => worktree,
        Err(e) => return failed(None, e.to_string()),
    };
    let session = match client.create_session(&worktree.dir) {
        Ok(session) => session,
        Err(e) => return failed(None, e.to_string()),
    };
    let record =
        SessionRecord { id: session.clone(), role: Role::Fix, dir: worktree.dir.clone(), ticket: Some(id.clone()), state: "idle".to_owned() };
    out(Live::Build(BuildMsg::Session { key: key.clone(), record }));
    let integration = integration_of(flow);
    let docs = worktrees::planning_docs(&flow.project, &integration);
    let text = prompt::fix_prompt(&names(&env.skills_dir, &env.agents_dir, &dir, flow, &integration), &path, &worktree.branch, &docs);
    if let Err(e) = client.prompt(&session, &env.model(Role::Fix), &text) {
        out(Live::Review(Msg::Unprompted { key: key.clone(), session: session.clone() }));
        failed(Some(session), e.to_string());
    }
}

/// The flow's end (D24) on `repo`: the done items no session works in cleaned up, the others
/// kept and said so, then the integration worktree removed if clean and no active session works
/// in it (S10).
fn end_cleanup(repo: &Repo, end: review::End) -> Cleanup {
    let busy = || t!("review.keep.active").to_owned();
    let mut cleanup = repo.cleanup(&end.items);
    cleanup.kept.extend(end.busy.into_iter().map(|what| Kept { what, reason: busy() }));
    let integration = repo.integration_dir();
    let same =
        |dir: &PathBuf| *dir == integration || std::fs::canonicalize(dir).is_ok_and(|d| std::fs::canonicalize(&integration).is_ok_and(|i| d == i));
    if end.active_dirs.iter().any(same) {
        cleanup.kept.push(Kept { what: "integration".to_owned(), reason: busy() });
        return cleanup;
    }
    let finished = repo.finish();
    cleanup.removed.extend(finished.removed);
    cleanup.kept.extend(finished.kept);
    cleanup
}

/// `Some(reason)` when the base branch moved since devflow recorded it (S10): nothing new starts.
fn base_moved(repo: &Repo, flow: &FlowRecord) -> Result<Option<String>, String> {
    repo.base_sha(&flow.base_branch).map(|sha| board::base_moved(flow, &sha)).map_err(|e| e.to_string())
}

/// A flow session's Idle (S11), read now: code review opens the review screen on the diff,
/// diagnose's verdict is read from git and `FLOW.md` (a design change's planning session is the
/// UI thread's to start), retro marks the flow done in `FLOW.md`. Git that cannot be read makes
/// the flow wait with `ReadFailed`: its Retry reads again, prompting no agent.
fn idle(env: &Env, flow: &FlowRecord, session: &str, role: Role, send: &dyn Fn(Msg)) {
    let key = key_of(flow);
    let dir = flow_dir(&flow.project, &flow.slug);
    if role == Role::Retro {
        let note = review_files::retro_done(&dir).err().map(|e| e.to_string());
        return send(Msg::RetroDone { key, note });
    }
    let failed = |reason: String| send(Msg::ReadFailed { key: key.clone(), session: session.to_owned(), reason });
    let repo = match Repo::new(&env.app_dir, &flow.project, &flow.slug) {
        Ok(repo) => repo,
        Err(e) => return failed(e.to_string()),
    };
    match base_moved(&repo, flow) {
        Ok(Some(reason)) => return send(Msg::Waiting { key, reason }),
        Ok(None) => {}
        Err(reason) => return failed(reason),
    }
    if role == Role::CodeReview {
        return send(Msg::Diff { key, diff: repo.diff(&flow.base_sha).map_err(|e| e.to_string()), select: true });
    }
    let mut facts = match repo.diagnose_facts(&flow.base_sha) {
        Ok(facts) => facts,
        Err(e) => return failed(e.to_string()),
    };
    facts.design_change = store::read(&dir.join("FLOW.md")).ok().and_then(|r| decide::design_change(&r.doc, flow.diagnose_log));
    let outcome = decide::diagnose_idle(&facts);
    if outcome == DiagnoseOutcome::Review
        && let Err(e) = review_files::diagnose_done(&dir)
    {
        send(Msg::Error { key: key.clone(), message: e.to_string() });
    }
    send(Msg::Diagnosed { key, session: session.to_owned(), outcome });
}

/// Ends a review worker's turn if it panics: the flow is never left starting for good, and a
/// fix it was starting (`ticket`, marked running) fails instead of staying running.
struct Unwound<'a> {
    out: &'a sleipnir_shell::Outbox<Live>,
    key: Key,
    ticket: Option<String>,
}

impl Drop for Unwound<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let message = t!("board.worker_stopped").to_owned();
            if let Some(ticket) = self.ticket.take() {
                let failed = BuildMsg::TicketFailed { key: self.key.clone(), ticket, session: None, reason: message.clone() };
                self.out.send(Live::Build(failed));
            }
            self.out.send(Live::Review(Msg::Error { key: self.key.clone(), message }));
            self.out.send(Live::Review(Msg::Finished { key: self.key.clone() }));
        }
    }
}

/// The flow `msg` sends into Diagnose (S7's planning hand-off approved a bug route), if any.
pub(super) fn diagnose_next(msg: &FlowMsg) -> Option<Key> {
    match msg {
        FlowMsg::Decided { key, next: Next::Diagnose, .. } => Some(key.clone()),
        FlowMsg::Opened(opened) if opened.next == Next::Diagnose => Some(opened.key.clone()),
        _ => None,
    }
}

impl Link {
    /// Runs `work` for flow `key` on a worker, its messages to the UI thread.
    fn review_worker(&self, name: &str, key: &Key, work: impl FnOnce(&Client, &dyn Fn(Live)) + Send + 'static) -> Result<(), String> {
        self.guarded_worker(name, key, None, work)
    }

    /// [`Self::review_worker`] starting the fix `ticket`, which fails if the worker panics.
    fn guarded_worker(
        &self,
        name: &str,
        key: &Key,
        ticket: Option<String>,
        work: impl FnOnce(&Client, &dyn Fn(Live)) + Send + 'static,
    ) -> Result<(), String> {
        let key = key.clone();
        self.try_call(name, move |client, out| {
            let _guard = Unwound { out, key, ticket };
            work(client, &|m| {
                out.send(m);
            });
            Ok(())
        })
    }

    /// Starts flow `key`'s session of `role` (code review, retro, diagnose) on a worker, if
    /// [`review::may_start`] lets it. One that cannot start makes the flow wait with why.
    pub(super) fn start_role(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        key: &Key,
        role: Role,
        settings: &Settings,
        skills_dir: &Path,
    ) -> bool {
        if !review::may_start(&sessions.saved, flows, key, role) {
            return false;
        }
        let Some(flow) = flow_of(&sessions.saved, key).cloned() else { return false };
        let env = Env::new(&self.data_dir, settings, skills_dir);
        let worker_key = key.clone();
        let started = self.review_worker("devflow-review-start", key, move |client, out| {
            let send = |m: Msg| out(Live::Review(m));
            let made = match role {
                Role::CodeReview => code_review(client, &env, &flow, &send),
                Role::Diagnose => diagnose(client, &env, &flow, &send),
                _ => retro(client, &env, &flow, &send),
            };
            if let Err(reason) = made {
                send(Msg::Waiting { key: worker_key.clone(), reason });
            }
            send(Msg::Finished { key: worker_key });
        });
        let review = flows.reviews.entry(key.clone()).or_default();
        match started {
            Ok(()) => {
                review.starting = true;
                false
            }
            Err(why) => flow_of_mut(&mut sessions.saved, key).map(|f| f.waiting = Some(why)).is_some(),
        }
    }

    /// Diagnose found a design change (S11): the planning session, told the diagnosis, started
    /// on a worker if [`review::may_replan`] lets it (one, however often the Idle is read). One
    /// that cannot start makes the flow wait with why.
    fn replan(&self, sessions: &mut Sessions, flows: &mut Flows, key: &Key, diagnosis: String, settings: &Settings, skills_dir: &Path) -> bool {
        if !review::may_replan(&sessions.saved, flows, key) {
            return false;
        }
        let Some(flow) = flow_of(&sessions.saved, key).cloned() else { return false };
        let env = Env::new(&self.data_dir, settings, skills_dir);
        let worker_key = key.clone();
        let started = self.review_worker("devflow-review-replan", key, move |client, out| {
            let send = |m: Msg| out(Live::Review(m));
            let text = prompt::replan_prompt(&env.skills_dir, &flow_dir(&flow.project, &flow.slug), &flow.slug, &diagnosis);
            let new = New { role: Role::Planning, dir: &flow.project, phase: Phase::Planning };
            if let Err(reason) = start_session(client, &env, &flow, new, &text, &send) {
                send(Msg::Waiting { key: worker_key.clone(), reason });
            }
            send(Msg::Finished { key: worker_key });
        });
        match started {
            Ok(()) => {
                flows.reviews.entry(key.clone()).or_default().starting = true;
                false
            }
            Err(why) => flow_of_mut(&mut sessions.saved, key).map(|f| f.waiting = Some(why)).is_some(),
        }
    }

    /// Reads flow `key`'s diff on a worker; one asked while another runs follows it.
    fn load_diff(&self, sessions: &Sessions, flows: &mut Flows, key: &Key, select: bool) {
        let review = flows.reviews.entry(key.clone()).or_default();
        if review.load == Load::Loading {
            review.reload = true;
            return;
        }
        let Some(flow) = flow_of(&sessions.saved, key).cloned() else { return };
        let app_dir = self.data_dir.clone();
        let worker_key = key.clone();
        let started = self.review_worker("devflow-review-diff", key, move |_, out| {
            let diff = Repo::new(&app_dir, &flow.project, &flow.slug).and_then(|r| r.diff(&flow.base_sha)).map_err(|e| e.to_string());
            out(Live::Review(Msg::Diff { key: worker_key, diff, select }));
        });
        review.load = match started {
            Ok(()) => Load::Loading,
            Err(why) => Load::Failed(why),
        };
    }

    /// A flow session's hand-off (S11): a failure makes the flow wait now; an Idle is read on a
    /// worker, once (taken until the session runs again). Whether `flows.json` changed.
    pub(super) fn review_handoff(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        handoff: FlowHandoff,
        settings: &Settings,
        skills_dir: &Path,
    ) -> bool {
        let FlowHandoff { key, session, role, how } = handoff;
        if let How::Now(reason) = how {
            return flow_of_mut(&mut sessions.saved, &key).map(|f| f.waiting = Some(reason)).is_some();
        }
        let Some(flow) = flow_of(&sessions.saved, &key).cloned() else { return false };
        let review = flows.reviews.entry(key.clone()).or_default();
        if review.taken.as_deref() == Some(session.as_str()) {
            return false;
        }
        review.taken = Some(session.clone());
        if role == Role::CodeReview {
            review.load = Load::Loading;
        }
        let env = Env::new(&self.data_dir, settings, skills_dir);
        let started = self.review_worker("devflow-review-handoff", &key, move |_, out| {
            idle(&env, &flow, &session, role, &|m| out(Live::Review(m)));
        });
        // A hand-off that cannot run is not dropped: the flow waits with why, and Retry.
        match started {
            Ok(()) => false,
            Err(why) => {
                flows.reviews.entry(key.clone()).or_default().load = Load::Failed(why.clone());
                flow_of_mut(&mut sessions.saved, &key).map(|f| f.waiting = Some(why)).is_some()
            }
        }
    }

    /// Starts `item`'s fix session on a worker, with the comments to write (none: the file is
    /// there already, after a restart or a Retry).
    fn start_fix(
        &self,
        flows: &mut Flows,
        flow: FlowRecord,
        item: Item,
        comments: Option<Vec<Comment>>,
        settings: &Settings,
        skills_dir: &Path,
    ) -> Result<(), String> {
        let key = key_of(&flow);
        let env = Env::new(&self.data_dir, settings, skills_dir);
        let worker_key = key.clone();
        let started = self.guarded_worker("devflow-review-fix", &key, Some(item.id()), move |client, out| {
            fix(client, &env, &flow, item, comments.as_deref(), out);
            out(Live::Review(Msg::Finished { key: worker_key }));
        });
        if started.is_ok() {
            flows.reviews.entry(key).or_default().starting = true;
        }
        started
    }

    /// Takes what a review worker sent, then runs what comes next. Whether `flows.json` changed.
    pub(super) fn review_msg(&self, sessions: &mut Sessions, flows: &mut Flows, msg: Msg, settings: &Settings, skills_dir: &Path) -> bool {
        let key = msg.key().clone();
        let out = review::apply(sessions, flows, msg);
        let mut saved = out.save;
        if out.code_review {
            saved |= self.start_role(sessions, flows, &key, Role::CodeReview, settings, skills_dir);
        }
        if out.load {
            self.load_diff(sessions, flows, &key, false);
        }
        if let Some(diagnosis) = out.replan {
            saved |= self.replan(sessions, flows, &key, diagnosis, settings, skills_dir);
        }
        if out.resume {
            saved |= self.resume_flow(sessions, flows, &key, settings, skills_dir);
            if flow_of(&sessions.saved, &key).is_some_and(|f| f.phase == Phase::Review) {
                flows.boards.entry(key.clone()).or_default().plan_wanted = true;
                saved |= self.kick(sessions, flows, &key, settings, skills_dir);
                self.load_diff(sessions, flows, &key, false);
            }
        }
        if let Some(end) = out.cleanup
            && let Some(flow) = flow_of(&sessions.saved, &key).cloned()
        {
            let app_dir = self.data_dir.clone();
            let worker_key = key.clone();
            let started = self.review_worker("devflow-review-cleanup", &key, move |_, out| {
                let cleanup = match Repo::new(&app_dir, &flow.project, &flow.slug) {
                    Ok(repo) => end_cleanup(&repo, end),
                    Err(e) => return out(Live::Review(Msg::Error { key: worker_key, message: e.to_string() })),
                };
                out(Live::Review(Msg::Cleaned { key: worker_key, cleanup }));
            });
            if let Err(why) = started {
                flows.reviews.entry(key).or_default().error = Some(why);
            }
        }
        saved
    }

    /// After a build message (S10): every ticket merged starts code review, and a fix merged
    /// reloads the review screen's diff.
    pub(super) fn after_build(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        key: &Key,
        code_review: bool,
        settings: &Settings,
        skills_dir: &Path,
    ) -> bool {
        let saved = code_review && self.start_role(sessions, flows, key, Role::CodeReview, settings, skills_dir);
        if review::fix_merged(&sessions.saved, flows, key) {
            self.load_diff(sessions, flows, key, false);
        }
        saved
    }

    /// Goes on from where flow `key` stands after a restart or "Use new base" ([`review::resume`]).
    pub(super) fn resume_flow(&self, sessions: &mut Sessions, flows: &mut Flows, key: &Key, settings: &Settings, skills_dir: &Path) -> bool {
        match review::resume(&sessions.saved, key) {
            Resume::Start(role) => self.start_role(sessions, flows, key, role, settings, skills_dir),
            Resume::Read(handoff) => self.review_handoff(sessions, flows, handoff, settings, skills_dir),
            Resume::Wait(reason) => flow_of_mut(&mut sessions.saved, key).map(|f| f.waiting = Some(reason)).is_some(),
            Resume::Nothing => false,
        }
    }

    /// The flows in Diagnose, Review or Retro a restore found (S11): each goes on from where it
    /// stands, and one past code review has its diff read again (at Done the integration worktree
    /// is gone: nothing is read).
    pub(super) fn restored_reviews(&mut self, sessions: &mut Sessions, flows: &mut Flows, settings: &Settings, skills_dir: &Path) -> bool {
        let mut saved = false;
        for key in std::mem::take(&mut self.reviews) {
            flows.reviews.entry(key.clone()).or_default();
            saved |= self.resume_flow(sessions, flows, &key, settings, skills_dir);
            let idle = flows.reviews.get(&key).is_some_and(|r| r.load == Load::Idle);
            let reviewed = |f: &FlowRecord| match f.phase {
                Phase::Retro => true,
                Phase::Review => review::newest(f, Role::CodeReview).is_some_and(|s| s.state == "idle"),
                _ => false,
            };
            if idle && flow_of(&sessions.saved, &key).is_some_and(reviewed) {
                self.load_diff(sessions, flows, &key, false);
            }
        }
        saved
    }

    /// The fixes a restart found left running with no session: their sessions are made again
    /// (once: each is running again at once, holding its slot). Ungated: each already held its
    /// slot; a user's Retry passes [`board::may_start_agent`] first.
    pub(super) fn restart_fixes(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        key: &Key,
        items: Vec<Item>,
        settings: &Settings,
        skills_dir: &Path,
    ) -> bool {
        let mut saved = false;
        for item in items {
            let Some(flow) = flow_of_mut(&mut sessions.saved, key) else { return saved };
            board::start_item(flow, item);
            saved = true;
            let flow = flow.clone();
            if let Err(why) = self.start_fix(flows, flow, item, None, settings, skills_dir)
                && let Some(flow) = flow_of_mut(&mut sessions.saved, key)
            {
                board::apply(flow, &item.id(), board::Verdict { state: crate::session::saved::TicketState::Failed, reason: Some(why) });
            }
        }
        saved
    }

    /// What the review screen and a waiting flow after Build asked (S11), and "Use new base" in
    /// Diagnose, Review or Retro. Whether `flows.json` changed.
    pub(super) fn review_action(&self, sessions: &mut Sessions, flows: &mut Flows, action: Action, settings: &Settings, skills_dir: &Path) -> bool {
        let key = match &action {
            Action::SendToFix(key) | Action::RunRetro(key) | Action::RetryFlow(key) | Action::UseNewBase(key) => key.clone(),
            _ => return false,
        };
        let Some(at) = sessions.saved.flows.iter().position(|f| f.project == key.0 && f.slug == key.1) else { return false };
        flows.reviews.entry(key.clone()).or_default().error = None;
        match action {
            Action::SendToFix(_) => self.send_to_fix(sessions, flows, &key, at, settings, skills_dir),
            Action::RunRetro(_) => {
                let review = flows.reviews.get(&key);
                if let Err(why) = review::may_run_retro(&sessions.saved.flows[at], review) {
                    flows.reviews.entry(key).or_default().error = Some(why);
                    return false;
                }
                sessions.saved.flows[at].phase = Phase::Retro;
                self.start_role(sessions, flows, &key, Role::Retro, settings, skills_dir);
                true
            }
            Action::RetryFlow(_) => match review::retry(&sessions.saved.flows[at]) {
                Some(Retry::Session(session)) => {
                    sessions.actions.push(SessionAction::Retry { session });
                    false
                }
                Some(Retry::Start(role)) => {
                    sessions.saved.flows[at].waiting = None;
                    self.start_role(sessions, flows, &key, role, settings, skills_dir);
                    true
                }
                // The hand-off's read of git failed: read it again, no prompt to the agent.
                Some(Retry::Read(handoff)) => {
                    let flow = &mut sessions.saved.flows[at];
                    (flow.waiting, flow.read_failed) = (None, None);
                    flows.reviews.entry(key.clone()).or_default().taken = None;
                    self.review_handoff(sessions, flows, handoff, settings, skills_dir);
                    true
                }
                None => false,
            },
            _ => {
                let Some(flow) = flow_of(&sessions.saved, &key).cloned() else { return false };
                let app_dir = self.data_dir.clone();
                let worker_key = key.clone();
                let started = self.review_worker("devflow-review-new-base", &key, move |_, out| {
                    let msg = match Repo::new(&app_dir, &flow.project, &flow.slug).and_then(|r| r.base_sha(&flow.base_branch)) {
                        Ok(sha) => Msg::NewBase { key: worker_key, sha },
                        Err(e) => Msg::Error { key: worker_key, message: e.to_string() },
                    };
                    out(Live::Review(msg));
                });
                if let Err(why) = started {
                    flows.reviews.entry(key).or_default().error = Some(why);
                }
                false
            }
        }
    }

    /// "Send to fix session": the gate, then the next round's fix record (running, holding its
    /// slot) and its session on a worker, with the comments; they leave the screen once their
    /// file is written.
    fn send_to_fix(&self, sessions: &mut Sessions, flows: &mut Flows, key: &Key, at: usize, settings: &Settings, skills_dir: &Path) -> bool {
        let review = flows.reviews.entry(key.clone()).or_default();
        if !review::may_send(&sessions.saved.flows[at], Some(review)) {
            return false;
        }
        let comments = review::comments_of(review);
        let item = match decide::start_fix(&mut sessions.saved.flows, at) {
            Ok(item) => item,
            Err(why) => {
                review.error = Some(why);
                return false;
            }
        };
        review.sending = review.comments.iter().map(|c| c.id.clone()).collect();
        let flow = sessions.saved.flows[at].clone();
        if let Err(why) = self.start_fix(flows, flow, item, Some(comments), settings, skills_dir) {
            board::apply(
                &mut sessions.saved.flows[at],
                &item.id(),
                board::Verdict { state: crate::session::saved::TicketState::Failed, reason: Some(why) },
            );
        }
        true
    }

    /// "Close round" on fix `ticket` of flow `key` ([`decide::close_fix`]): done with nothing
    /// merged, or the review screen says why not. The diff is read again, as after a merge (git
    /// did not change, so it shows the same). A close clears an earlier close's refusal and no
    /// other message. Whether `flows.json` changed.
    pub(super) fn close_fix(&self, sessions: &mut Sessions, flows: &mut Flows, key: &Key, ticket: &str) -> bool {
        let Some(flow) = flow_of_mut(&mut sessions.saved, key) else { return false };
        let review = flows.reviews.entry(key.clone()).or_default();
        if let Err(why) = decide::close_fix(flow, ticket) {
            review.error = Some(why);
            return false;
        }
        let refusals = [t!("review.close.not_fix"), t!("review.close.not_empty"), t!("review.close.active")];
        if review.error.as_deref().is_some_and(|e| refusals.contains(&e)) {
            review.error = None;
        }
        if review::fix_merged(&sessions.saved, flows, key) {
            self.load_diff(sessions, flows, key, false);
        }
        true
    }

    /// A fix's Retry when it has no session (its comments file, worktree or session could not be
    /// made): its session is started again, since nothing else starts a fix, if the base branch
    /// has not moved and a slot is free (else the board says why). `None` when the Retry is not
    /// such a one (the board takes it).
    pub(super) fn retry_fix_without_session(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        key: &Key,
        ticket: &str,
        settings: &Settings,
        skills_dir: &Path,
    ) -> Option<bool> {
        let item = Item::parse(ticket).filter(|i| matches!(i, Item::Fix(_)))?;
        let flow = flow_of(&sessions.saved, key)?;
        if board::retry_session(flow, ticket).is_some() {
            return None;
        }
        let at = sessions.saved.flows.iter().position(|f| f.project == key.0 && f.slug == key.1)?;
        let board = flows.boards.entry(key.clone()).or_default();
        board.error = board::may_start_agent(&sessions.saved.flows, at).err();
        if board.error.is_some() {
            return Some(false);
        }
        Some(self.restart_fixes(sessions, flows, key, vec![item], settings, skills_dir))
    }
}
