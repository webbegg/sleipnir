//! The live side of the build board (S10): Start build, the ticket sessions' hand-offs, the
//! planning loop's workers, merging, "Resolve with agent", "Use new base" and a ticket's Retry.
//! Every server call, every `git` and every file write runs on a worker; the UI thread applies
//! what they send through [`crate::flows::build::apply`], which also runs the plan.
//!
//! The worker functions ([`cycle`], [`act`]) take the [`Client`] and a `send`, so a test drives
//! them against a fake server and a temp repo. A ticket session is announced (`Session`) before
//! it is prompted, so the events of its run find it.
//!
//! The planning loop runs a cycle after Start build, after every ticket hand-off, after a merge,
//! after a ticket's Retry, after "Use new base", and for every flow in Build with an integration
//! branch when devflow starts. [`take_cycle`] keeps it to one worker per flow at a time: what is
//! asked meanwhile waits on the flow's board for the next one, so no ticket starts twice and no
//! two merges run at once.

use std::path::{Path, PathBuf};

use super::{Link, Msg as Live, now_ms};
use crate::client::Client;
use crate::config::{self, Role, Settings};
use crate::flow::board::{self, Facts, Gate, Handoff, Item, MergeOutcome, Verdict};
use crate::flow::new::flow_dir;
use crate::flow::tickets::Tickets;
use crate::flow::worktrees::{self, Repo};
use crate::flow::{build_files, store};
use crate::flows::build::{self, Act, Cycle, How, Idle, IdleOutcome, Msg, TicketHandoff, take_cycle};
use crate::flows::{Flows, Key, flow_of, flow_of_mut};
use crate::session::Sessions;
use crate::session::hub::Action as SessionAction;
use crate::session::prompt::{self, Build};
use crate::session::saved::{SessionRecord, TicketState};
use crate::t;

/// What the build workers need of the app and the settings, read when the work starts so a
/// changed model takes effect (D26).
#[derive(Clone, Debug)]
pub struct Env {
    /// Devflow's data folder: the worktrees live under it.
    pub app_dir: PathBuf,
    pub skills_dir: PathBuf,
    pub agents_dir: PathBuf,
    pub implementer_model: String,
    pub merger_model: String,
}

impl Env {
    pub fn new(app_dir: &Path, settings: &Settings, skills_dir: &Path) -> Env {
        Env {
            app_dir: app_dir.to_owned(),
            skills_dir: skills_dir.to_owned(),
            agents_dir: config::agents_dir(skills_dir),
            implementer_model: settings.models.get(Role::Implementer).to_owned(),
            merger_model: settings.models.get(Role::Merger).to_owned(),
        }
    }
}

/// What the build prompts name for flow `key` (S10).
fn names<'a>(env: &'a Env, dir: &'a Path, key: &'a Key, integration: &'a str) -> Build<'a> {
    Build { skills_dir: &env.skills_dir, agents_dir: &env.agents_dir, flow_dir: dir, slug: &key.1, integration }
}

/// A cycle (see [`crate::flows::build`]): Start build's git and `FLOW.md` if asked (and
/// [`board::can_start_build`] allows it on the files now), the ticket
/// hand-offs' git, "Resolve with agent", then the facts the plan needs (the base branch's sha now,
/// whether the integration worktree is clean, the tickets). It ends with `Gathered`, or with
/// `Finished` after an error, which leaves everything as it was: Start build's sha is recorded
/// only once its git and its write went through.
pub fn cycle(client: &Client, env: &Env, cycle: Cycle, send: &dyn Fn(Msg)) {
    let Cycle { key, base_branch, start_build, new_base, idles, resolves, clean } = cycle;
    let finish = |message: String| {
        send(Msg::Error { key: key.clone(), message });
        send(Msg::Finished { key: key.clone(), replan: false });
    };
    let repo = match Repo::new(&env.app_dir, &key.0, &key.1) {
        Ok(repo) => repo,
        Err(e) => return finish(e.to_string()),
    };
    let dir = flow_dir(&key.0, &key.1);
    let tickets = Tickets::read(&dir.join("issues"));
    if start_build {
        // The button's gate, again on what the disk holds now: a refusal starts nothing.
        let doc = match store::read(&dir.join("FLOW.md")) {
            Ok(read) => read.doc,
            Err(e) => return finish(e.to_string()),
        };
        if let Err(refusal) = board::can_start_build(&doc, &tickets) {
            return finish(refusal.to_string());
        }
        let started = match repo.start_build(&base_branch) {
            Ok(started) => started,
            Err(e) => return finish(e.to_string()),
        };
        if let Err(e) = build_files::start_build(&dir, &key.1) {
            return finish(e.to_string());
        }
        send(Msg::BuildStarted { key: key.clone(), base_sha: started.base_sha, integration: started.integration.branch });
    }
    for idle in idles {
        let outcome = idle_outcome(&repo, &dir, &tickets, &idle, &|message| send(Msg::Error { key: key.clone(), message }));
        send(Msg::Idled { key: key.clone(), idle, outcome });
    }
    for ticket in resolves {
        resolve(client, env, &repo, &key, &dir, &ticket, send);
    }
    if !clean.is_empty() {
        send(Msg::Cleaned { key: key.clone(), cleanup: repo.cleanup(&clean) });
    }
    let base_sha = match repo.base_sha(&base_branch) {
        Ok(sha) => sha,
        Err(e) => return finish(e.to_string()),
    };
    let integration_clean = repo.integration_clean().unwrap_or_else(|e| {
        send(Msg::Error { key: key.clone(), message: e.to_string() });
        false
    });
    send(Msg::Gathered { key, facts: Facts { base_sha, gate: Gate { merging: false, integration_clean } }, tickets, new_base });
}

/// What `idle`'s session left, as git sees it now (S10): an implementer's (or fix's) branch, or a
/// merger's merge. A merger that merged also marks the ticket's file done (a write that fails is
/// `error`ed; the ticket is merged all the same). Cleanup waits for "Clean up" (S10).
fn idle_outcome(repo: &Repo, dir: &Path, tickets: &Tickets, idle: &Idle, error: &dyn Fn(String)) -> Result<IdleOutcome, String> {
    let item = Item::parse(&idle.ticket).ok_or_else(|| t!("board.git.bad_name", name = idle.ticket))?;
    match board::handoff(idle.role) {
        Some(Handoff::Branch) => {
            let facts = repo.branch_facts(item).map_err(|e| e.to_string())?;
            // A worktree that is not clean waits naming what it left.
            let leftovers = if facts.clean { Vec::new() } else { repo.leftovers(item).map_err(|e| e.to_string())? };
            Ok(IdleOutcome::Branch(board::branch_idle_named(facts, &leftovers)))
        }
        Some(Handoff::Merger) => {
            let verdict = board::merger_idle(repo.merger_facts(item).map_err(|e| e.to_string())?);
            // A fix has no ticket file to mark.
            if let (TicketState::Done, Item::Ticket(number)) = (verdict.verdict.state, item)
                && let Err(e) = mark_done(dir, tickets, number)
            {
                error(e);
            }
            Ok(IdleOutcome::Merger(verdict))
        }
        None => Err(t!("board.git.bad_name", name = idle.role.key())),
    }
}

/// `**Status:** done` in ticket `number`'s file.
fn mark_done(dir: &Path, tickets: &Tickets, number: u32) -> Result<(), String> {
    let file = tickets.get(number).map(|t| t.file.clone()).ok_or_else(|| t!("board.file.missing", path = dir.join("issues").display()))?;
    build_files::mark_ticket_done(dir, &file).map_err(|e| e.to_string())
}

/// "Resolve with agent" on `ticket`'s conflict: a merger session in the integration worktree,
/// told which branch to merge, on the merger's model. One that cannot be made puts the ticket
/// back to waiting on its conflict, with why.
fn resolve(client: &Client, env: &Env, repo: &Repo, key: &Key, dir: &Path, ticket: &str, send: &dyn Fn(Msg)) {
    let back = |note: String| send(Msg::Merged { key: key.clone(), ticket: ticket.to_owned(), outcome: MergeOutcome::Conflict, note: Some(note) });
    let Some(item) = Item::parse(ticket) else { return back(t!("board.git.bad_name", name = ticket)) };
    let integration = repo.integration_dir();
    let session = match client.create_session(&integration) {
        Ok(id) => id,
        Err(e) => return back(e.to_string()),
    };
    let record =
        SessionRecord { id: session.clone(), role: Role::Merger, dir: integration, ticket: Some(ticket.to_owned()), state: "idle".to_owned() };
    send(Msg::Session { key: key.clone(), record });
    let branch = repo.integration_branch();
    let text = prompt::merger_prompt(&names(env, dir, key, &branch), &repo.ticket_branch(item));
    if let Err(e) = client.prompt(&session, &env.merger_model, &text) {
        send(Msg::TicketFailed { key: key.clone(), ticket: ticket.to_owned(), session: Some(session), reason: e.to_string() });
    }
}

/// An act (see [`crate::flows::build`]): starts the implementers the plan picked, merges the
/// ticket it picked (then marks its file done; cleanup waits for "Clean up", S10), and writes
/// `FLOW.md`'s Build row `done` once every ticket is. It ends with `Finished`, asking for another
/// plan after a merge attempt (the next in the queue, or the tickets it unblocked).
pub fn act(client: &Client, env: &Env, act: Act, send: &dyn Fn(Msg)) {
    let Act { key, starts, merge, done } = act;
    let repo = match Repo::new(&env.app_dir, &key.0, &key.1) {
        Ok(repo) => repo,
        Err(e) => {
            send(Msg::Error { key: key.clone(), message: e.to_string() });
            return send(Msg::Finished { key, replan: false });
        }
    };
    let dir = flow_dir(&key.0, &key.1);
    for (number, file) in starts {
        start_implementer(client, env, &repo, &key, &dir, number, file.as_deref(), send);
    }
    let replan = merge.is_some();
    if let Some((ticket, item, file)) = merge {
        let outcome = repo.merge(item);
        let mut note = None;
        // A fix has no ticket file to mark.
        if outcome == MergeOutcome::Merged && matches!(item, Item::Ticket(_)) {
            let marked = match file {
                Some(file) => build_files::mark_ticket_done(&dir, &file).map_err(|e| e.to_string()),
                None => Err(t!("board.file.missing", path = dir.join("issues").display())),
            };
            note = marked.err();
        }
        send(Msg::Merged { key: key.clone(), ticket, outcome, note });
    }
    if done {
        if let Err(e) = build_files::build_done(&dir) {
            send(Msg::Error { key: key.clone(), message: e.to_string() });
        }
        build_finished(&key);
    }
    send(Msg::Finished { key, replan });
}

/// Every ticket is merged: the UI thread already put the flow in Review and starts its code
/// review (S11). `Repo::finish` is not run: that is the flow's end (D24), after review and retro.
fn build_finished(key: &Key) {
    sleipnir_shell::log::write(sleipnir_shell::log::Level::Info, format_args!("devflow: every ticket of {} is merged; code review starts", key.1));
}

/// Ticket `number`'s implementer: its branch and worktree (reused if there), a session there,
/// announced, then prompted with S10's implementer prompt on the implementer's model. A failure
/// fails the ticket with the reason (D23).
#[allow(clippy::too_many_arguments)]
fn start_implementer(client: &Client, env: &Env, repo: &Repo, key: &Key, dir: &Path, number: u32, file: Option<&str>, send: &dyn Fn(Msg)) {
    let ticket = board::ticket_id(number);
    let fail = |session: Option<String>, reason: String| send(Msg::TicketFailed { key: key.clone(), ticket: ticket.clone(), session, reason });
    let worktree = match repo.ticket(number) {
        Ok(worktree) => worktree,
        Err(e) => return fail(None, e.to_string()),
    };
    let session = match client.create_session(&worktree.dir) {
        Ok(id) => id,
        Err(e) => return fail(None, e.to_string()),
    };
    let record = SessionRecord {
        id: session.clone(),
        role: Role::Implementer,
        dir: worktree.dir.clone(),
        ticket: Some(ticket.clone()),
        state: "idle".to_owned(),
    };
    send(Msg::Session { key: key.clone(), record });
    let integration = repo.integration_branch();
    let ticket_file = dir.join("issues").join(file.unwrap_or_default());
    let docs = worktrees::planning_docs(&key.0, &integration);
    let text = prompt::implementer_prompt(&names(env, dir, key, &integration), &ticket_file, &worktree.branch, &docs);
    if let Err(e) = client.prompt(&session, &env.implementer_model, &text) {
        fail(Some(session), e.to_string());
    }
}

impl Link {
    /// Runs a cycle for flow `key` on a worker if its board has work and no worker runs. A cycle
    /// that cannot start is not dropped: its hand-offs make their tickets wait with why.
    pub(super) fn kick(&self, sessions: &mut Sessions, flows: &mut Flows, key: &Key, settings: &Settings, skills_dir: &Path) -> bool {
        let Some(work) = take_cycle(&sessions.saved, flows, key) else { return false };
        let env = Env::new(&self.data_dir, settings, skills_dir);
        let (idles, resolves) = (work.idles.clone(), work.resolves.clone());
        let worker_key = key.clone();
        let started = self.try_call("devflow-build-cycle", move |client, out| {
            let _guard = Unwound { out, key: worker_key };
            cycle(client, &env, work, &|m| {
                out.send(Live::Build(m));
            });
            Ok(())
        });
        let Err(why) = started else { return false };
        let board = flows.boards.entry(key.clone()).or_default();
        board.busy = false;
        board.resolving = false;
        board.error = Some(why.clone());
        let Some(flow) = flow_of_mut(&mut sessions.saved, key) else { return false };
        for idle in &idles {
            board::apply(flow, &idle.ticket, Verdict { state: TicketState::Waiting, reason: Some(why.clone()) });
        }
        // A resolve marked its ticket running: back to waiting on its conflict.
        for ticket in &resolves {
            board::apply(flow, ticket, board::merge_verdict(&MergeOutcome::Conflict));
        }
        !idles.is_empty() || !resolves.is_empty()
    }

    /// Runs an act on a worker. One that cannot start ends the flow's turn with why, and the
    /// tickets it was to start go back to ready (the plan marked them running), so they hold no
    /// slot and the next plan starts them.
    fn act(&self, sessions: &mut Sessions, flows: &mut Flows, act: Act, settings: &Settings, skills_dir: &Path) {
        let key = act.key.clone();
        let starts: Vec<u32> = act.starts.iter().map(|(n, _)| *n).collect();
        let env = Env::new(&self.data_dir, settings, skills_dir);
        let worker_key = key.clone();
        let started = self.try_call("devflow-build-act", move |client, out| {
            let _guard = Unwound { out, key: worker_key };
            self::act(client, &env, act, &|m| {
                out.send(Live::Build(m));
            });
            Ok(())
        });
        if let Err(why) = started {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                for n in starts {
                    board::apply(flow, &board::ticket_id(n), Verdict { state: TicketState::Ready, reason: None });
                }
            }
            let board = flows.boards.entry(key).or_default();
            board.busy = false;
            board.error = Some(why);
        }
    }

    /// Takes what a build worker sent, then runs what comes next for its flow. Whether
    /// `flows.json` changed.
    pub(super) fn build_msg(&self, sessions: &mut Sessions, flows: &mut Flows, msg: Msg, settings: &Settings, skills_dir: &Path) -> bool {
        let key = msg.key().clone();
        let out = build::apply(sessions, flows, msg, now_ms());
        if let Some(act) = out.act {
            self.act(sessions, flows, act, settings, skills_dir);
        }
        let review = self.after_build(sessions, flows, &key, out.code_review, settings, skills_dir);
        self.kick(sessions, flows, &key, settings, skills_dir) | out.save | review
    }

    /// A ticket session's hand-off (S10): a failure fails its ticket now and plans; an Idle waits
    /// for git on the flow's next cycle. Whether `flows.json` changed.
    pub(super) fn ticket_handoff(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        handoff: TicketHandoff,
        settings: &Settings,
        skills_dir: &Path,
    ) -> bool {
        let TicketHandoff { key, idle, how } = handoff;
        let board = flows.boards.entry(key.clone()).or_default();
        let saved = match how {
            How::Now(verdict) => {
                board.plan_wanted = true;
                flow_of_mut(&mut sessions.saved, &key).map(|flow| board::apply(flow, &idle.ticket, verdict)).is_some()
            }
            How::Read => {
                board.idles.push(idle);
                false
            }
        };
        self.kick(sessions, flows, &key, settings, skills_dir) | saved
    }

    /// What the board asked (S10). Whether `flows.json` changed.
    pub(super) fn board_action(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        action: BoardAction,
        settings: &Settings,
        skills_dir: &Path,
    ) -> bool {
        let (key, mut saved) = (action.key().clone(), false);
        let at = sessions.saved.flows.iter().position(|f| f.project == key.0 && f.slug == key.1).unwrap_or(usize::MAX);
        let board = flows.boards.entry(key.clone()).or_default();
        board.error = None;
        match action {
            BoardAction::StartBuild(_) => board.start_build = true,
            BoardAction::UseNewBase(_) => board.new_base = true,
            BoardAction::CleanUp(_) => board.clean_up = true,
            // The plan's gate, and one merger at a time: the ticket is marked running now, so it
            // holds its slot (D8) until its merger is made, and is not resolved twice.
            BoardAction::Resolve(_, ticket) => match board::may_resolve(&sessions.saved.flows, at, &ticket) {
                Err(why) => board.error = Some(why),
                Ok(()) if board.resolve_pending() => board.error = Some(t!("board.hold.integration_busy").to_owned()),
                Ok(()) => {
                    if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                        board::apply(flow, &ticket, Verdict { state: TicketState::Running, reason: None });
                        saved = true;
                    }
                    board.resolves.push(ticket);
                }
            },
            BoardAction::RetryTicket(_, ticket) => {
                board.plan_wanted = true;
                match flow_of(&sessions.saved, &key).and_then(|f| board::retry_session(f, &ticket)) {
                    Some(session) => match board::may_retry(&sessions.saved.flows, at, &session.id) {
                        Ok(()) => {
                            let session = session.id.clone();
                            sessions.actions.push(SessionAction::Retry { session: session.clone() });
                            // A fix round runs again from now, as when its session is started: so
                            // "Close round" is refused until the retried agent goes Idle again.
                            // What it was is kept, to go back to if the Retry fails ([`Link::retried`]);
                            // a second Retry in the same frame keeps the first's.
                            if matches!(Item::parse(&ticket), Some(Item::Fix(_)))
                                && let Some(flow) = flow_of_mut(&mut sessions.saved, &key)
                                && let Some(before) = flow.tickets.iter().find(|t| t.id == ticket)
                            {
                                let before = Verdict { state: before.state, reason: before.reason.clone() };
                                board.retried.entry(session).or_insert((ticket.clone(), before));
                                board::apply(flow, &ticket, Verdict { state: TicketState::Running, reason: None });
                                saved = true;
                            }
                        }
                        Err(why) => board.error = Some(why),
                    },
                    // It failed before it had a session (its worktree or session could not be
                    // made): it goes back to the queue, and the plan starts it again.
                    None => {
                        if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                            board::apply(flow, &ticket, Verdict { state: TicketState::Ready, reason: None });
                            saved = true;
                        }
                    }
                }
            }
        }
        self.kick(sessions, flows, &key, settings, skills_dir) | saved
    }

    /// A Retry of `session` ended, with the server's `error` if it failed (D26). A fix round the
    /// Retry marked running, and still running, goes back to what it was (waiting with its reason:
    /// nothing runs behind it), the error on its board. Whether `flows.json` changed.
    pub(super) fn retried(&self, sessions: &mut Sessions, flows: &mut Flows, session: &str, error: Option<String>) -> bool {
        if let Some(error) = &error {
            sleipnir_shell::log::warn(format_args!("opencode: retry of {session}: {error}"));
        }
        let found = flows.boards.iter_mut().find_map(|(key, board)| board.retried.remove(session).map(|r| (key.clone(), board, r)));
        let (Some(error), Some((key, board, (ticket, before)))) = (error, found) else { return false };
        board.error = Some(error);
        let Some(flow) = flow_of_mut(&mut sessions.saved, &key) else { return false };
        if !flow.tickets.iter().any(|t| t.id == ticket && t.state == TicketState::Running) {
            return false;
        }
        board::apply(flow, &ticket, before);
        true
    }

    /// The flows in Build a restore found (S10): each gets its board, and one whose build started
    /// is planned again.
    pub(super) fn restored_builds(&mut self, sessions: &mut Sessions, flows: &mut Flows, settings: &Settings, skills_dir: &Path) -> bool {
        let mut saved = false;
        for key in std::mem::take(&mut self.builds) {
            let board = flows.boards.entry(key.clone()).or_default();
            board.plan_wanted = true;
            // Tickets a closed devflow left running: back to ready, failed, or their Idle read. A
            // fix left running with no session is started again (nothing else starts one, S11).
            let mut orphans = Vec::new();
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                let before = flow.tickets.clone();
                orphans = crate::flows::review::orphan_fixes(flow);
                for (session, ticket, role) in board::recover(flow) {
                    board.idles.push(Idle { session, ticket, role });
                }
                saved |= flow.tickets != before;
            }
            saved |= self.restart_fixes(sessions, flows, &key, orphans, settings, skills_dir);
            saved |= self.kick(sessions, flows, &key, settings, skills_dir);
        }
        saved
    }
}

/// Ends a build worker's turn if it panics: the flow is never left busy for good.
struct Unwound<'a> {
    out: &'a sleipnir_shell::Outbox<Live>,
    key: Key,
}

impl Drop for Unwound<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.out.send(Live::Build(Msg::Error { key: self.key.clone(), message: t!("board.worker_stopped").to_owned() }));
            self.out.send(Live::Build(Msg::Finished { key: self.key.clone(), replan: false }));
        }
    }
}

/// The board's part of [`crate::flows::Action`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoardAction {
    StartBuild(Key),
    UseNewBase(Key),
    CleanUp(Key),
    Resolve(Key, String),
    RetryTicket(Key, String),
}

impl BoardAction {
    fn key(&self) -> &Key {
        match self {
            BoardAction::StartBuild(key)
            | BoardAction::UseNewBase(key)
            | BoardAction::CleanUp(key)
            | BoardAction::Resolve(key, _)
            | BoardAction::RetryTicket(key, _) => key,
        }
    }
}
