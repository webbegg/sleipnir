//! The build board on the UI thread (S10): each flow's [`Board`] (what its workers are doing,
//! what the user asked, what to show), the gate a ticket session's hand-off passes, and what the
//! UI thread does with what the build workers send ([`apply`]). Nothing here touches the disk or
//! the server; [`crate::live_sessions`] runs the workers.
//!
//! One flow has at most one build worker at a time ([`Board::busy`]): a *cycle* (Start build's
//! git, the ticket hand-offs' git, "Resolve with agent", then the facts a plan needs) and then,
//! if the plan says so, an *act* (start implementers, merge one ticket, write that the build is
//! done). The plan itself ([`board::plan`]) runs here, on every flow's records, so the global cap
//! and the merge queue see every start and every merge as soon as it is decided; a ticket that is
//! to start is marked running at once, so no later plan starts it again.

use std::collections::BTreeMap;

use super::{Flows, Key, flow_of, flow_of_mut};
use crate::config::Role;
use crate::flow::board::{self, Facts, FrontierError, Item, MergeOutcome, MergerVerdict, TICKET_ROLES, Verdict};
use crate::flow::tickets::Tickets;
use crate::flow::worktrees::{Cleanup, Kept};
use crate::session::saved::{Phase, Saved, SessionRecord, TicketState};
use crate::session::{RunState, SessionUi, Sessions};

/// A ticket session that went Idle: its hand-off reads git on a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idle {
    pub session: String,
    /// `t01`.
    pub ticket: String,
    pub role: Role,
}

/// One flow's board: its worker, what waits for the next one, and what the board shows.
#[derive(Clone, Debug, Default)]
pub struct Board {
    /// A build worker of this flow runs: nothing else starts for it until it is done.
    pub busy: bool,
    /// A plan is wanted (after a hand-off, a merge, a Retry, a restore).
    pub plan_wanted: bool,
    /// Start build was pressed.
    pub start_build: bool,
    /// "Use new base" was pressed.
    pub new_base: bool,
    /// Ticket sessions whose Idle waits for git.
    pub idles: Vec<Idle>,
    /// Tickets whose conflict "Resolve with agent" hands to a merger.
    pub resolves: Vec<String>,
    /// A cycle took resolves and has not ended: their mergers may not be made yet, so no other
    /// resolve starts beside them.
    pub resolving: bool,
    /// "Clean up" was pressed (S10's cleanup: merged tickets' clean worktrees and branches).
    pub clean_up: bool,
    /// What went wrong last (a git error, a write that failed).
    pub error: Option<String>,
    /// Why the tickets cannot be planned (a cycle, a repeated number).
    pub plan_error: Option<FrontierError>,
    /// Worktrees and branches cleanup left in place, and why.
    pub kept: Vec<Kept>,
    /// The capsule's list of agents is open.
    pub capsule: bool,
    /// When each ticket session devflow started began (Unix ms), for a card's elapsed time.
    pub since: BTreeMap<String, u64>,
    /// A fixed "now" (Unix ms), for scenes; `None` reads the clock.
    pub clock: Option<u64>,
    /// The fix rounds a Retry marked running, by the retried session: the round and what it was
    /// before, to go back to if the Retry fails on the server.
    pub retried: BTreeMap<String, (String, Verdict)>,
}

impl Board {
    /// Whether anything waits for a worker.
    pub fn has_work(&self) -> bool {
        self.start_build || self.new_base || self.plan_wanted || self.clean_up || !self.idles.is_empty() || !self.resolves.is_empty()
    }

    /// Whether a resolve waits or runs: one merger at a time.
    pub fn resolve_pending(&self) -> bool {
        self.resolving || !self.resolves.is_empty()
    }
}

/// What a cycle worker takes: the flow, and what it is to do before it gathers the facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    pub key: Key,
    pub base_branch: String,
    pub start_build: bool,
    pub new_base: bool,
    pub idles: Vec<Idle>,
    pub resolves: Vec<String>,
    /// The done tickets and fixes to clean up (none of their sessions runs).
    pub clean: Vec<Item>,
}

/// The done tickets of `record` that "Clean up" may remove: none of their ticket sessions runs or
/// waits (a worktree an agent works in is never removed).
pub(super) fn cleanable(record: &crate::session::saved::FlowRecord) -> Vec<Item> {
    let active =
        |id: &str| record.sessions.iter().any(|s| s.ticket.as_deref() == Some(id) && crate::session::saved::ACTIVE.contains(&s.state.as_str()));
    record.tickets.iter().filter(|t| t.state == TicketState::Done && !active(&t.id)).filter_map(|t| Item::parse(&t.id)).collect()
}

/// Takes the work waiting on `key`'s board for a cycle, if no worker runs and there is any. Before
/// Start build there is nothing to plan (no integration branch): only Start build runs.
pub fn take_cycle(saved: &Saved, flows: &mut Flows, key: &Key) -> Option<Cycle> {
    let record = flow_of(saved, key)?;
    let board = flows.boards.get_mut(key)?;
    if board.busy || !board.has_work() {
        return None;
    }
    let started = record.integration_branch.is_some();
    // Nothing to plan out of Build and Review (where a fix is handled like a ticket, S11), or
    // before Start build (there is no integration branch).
    if !matches!(record.phase, Phase::Build | Phase::Review) || (!started && !board.start_build) {
        board.plan_wanted = false;
        board.new_base = false;
        board.start_build = false;
        board.idles.clear();
        board.resolves.clear();
        board.clean_up = false;
        return None;
    }
    board.busy = true;
    board.plan_wanted = false;
    board.resolving = !board.resolves.is_empty();
    let clean = if std::mem::take(&mut board.clean_up) { cleanable(record) } else { Vec::new() };
    Some(Cycle {
        key: key.clone(),
        base_branch: record.base_branch.clone(),
        start_build: std::mem::take(&mut board.start_build) && !started,
        new_base: std::mem::take(&mut board.new_base),
        idles: std::mem::take(&mut board.idles),
        resolves: std::mem::take(&mut board.resolves),
        clean,
    })
}

/// What an act worker does once a plan decided: start these implementers (`(number, ticket file
/// name)`), merge this ticket (`(id, number, file)`), write that the build is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    pub key: Key,
    pub starts: Vec<(u32, Option<String>)>,
    /// The id, the item, and a ticket's file name (a fix has none).
    pub merge: Option<(String, Item, Option<String>)>,
    pub done: bool,
}

/// What a ticket session's Idle came to, as git saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdleOutcome {
    /// An implementer's (or a fix's) branch check.
    Branch(Verdict),
    /// A merger's check.
    Merger(MergerVerdict),
}

/// What a build worker sends.
#[derive(Clone, Debug)]
pub enum Msg {
    /// Start build's git and its `FLOW.md` write both went through: record the base sha and the
    /// integration branch.
    BuildStarted { key: Key, base_sha: String, integration: String },
    /// A ticket session's Idle, as git saw it (`Err`: git's message).
    Idled { key: Key, idle: Idle, outcome: Result<IdleOutcome, String> },
    /// A ticket session was made (before its prompt, so its events find it).
    Session { key: Key, record: SessionRecord },
    /// A ticket's session could not be made or prompted: the ticket fails with `reason`.
    TicketFailed { key: Key, ticket: String, session: Option<String>, reason: String },
    /// What a plan needs, read now.
    Gathered { key: Key, facts: Facts, tickets: Tickets, new_base: bool },
    /// A merge attempt, and a write that failed.
    Merged { key: Key, ticket: String, outcome: MergeOutcome, note: Option<String> },
    /// What "Clean up" removed and kept.
    Cleaned { key: Key, cleanup: Cleanup },
    /// Something to show on the board.
    Error { key: Key, message: String },
    /// The worker is done; `replan` asks for another plan (after a merge).
    Finished { key: Key, replan: bool },
}

impl Msg {
    /// The flow it is about.
    pub fn key(&self) -> &Key {
        match self {
            Msg::BuildStarted { key, .. }
            | Msg::Idled { key, .. }
            | Msg::Session { key, .. }
            | Msg::TicketFailed { key, .. }
            | Msg::Gathered { key, .. }
            | Msg::Merged { key, .. }
            | Msg::Cleaned { key, .. }
            | Msg::Error { key, .. }
            | Msg::Finished { key, .. } => key,
        }
    }
}

/// What the live side does after [`apply`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// `flows.json` changed.
    pub save: bool,
    /// Run this act worker (the flow stays busy).
    pub act: Option<Act>,
    /// Every ticket is merged: the flow is in Review now, and its code-review session starts
    /// (S11).
    pub code_review: bool,
}

/// `devflow/<slug>/<ticket>`: a ticket's branch.
pub fn branch_of(slug: &str, ticket: &str) -> String {
    format!("devflow/{slug}/{ticket}")
}

/// The newest ticket session of `ticket` in `saved`'s flow `key`.
pub fn session_of<'a>(saved: &'a Saved, key: &Key, ticket: &str) -> Option<&'a SessionRecord> {
    flow_of(saved, key)?.sessions.iter().rev().find(|s| TICKET_ROLES.contains(&s.role) && s.ticket.as_deref() == Some(ticket))
}

/// How a ticket session's hand-off goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// Decided from the state alone: a failure or an interruption fails the ticket (D23).
    Now(Verdict),
    /// The session is Idle: read git at this moment.
    Read,
}

/// A ticket session's hand-off to carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TicketHandoff {
    pub key: Key,
    pub idle: Idle,
    pub how: How,
}

/// The hand-off `session`'s new `state` calls for, if it is a ticket session (S10): only an end
/// counts (Idle, Failed, Interrupted), only for the newest session of a ticket that is running in
/// a flow that builds or reviews (a fix, S11). Research and planning sessions are not ticket
/// sessions, so their hand-offs are untouched.
pub fn ticket_handoff(saved: &Saved, session: &str, state: &RunState) -> Option<TicketHandoff> {
    let flow = saved.flows.iter().find(|f| f.sessions.iter().any(|s| s.id == session))?;
    let record = flow.sessions.iter().find(|s| s.id == session)?;
    let ticket = record.ticket.clone()?;
    board::handoff(record.role)?;
    let key = (flow.project.clone(), flow.slug.clone());
    if !matches!(flow.phase, Phase::Build | Phase::Review) || session_of(saved, &key, &ticket).map(|s| s.id.as_str()) != Some(session) {
        return None;
    }
    if flow.tickets.iter().find(|t| t.id == ticket)?.state != TicketState::Running {
        return None;
    }
    let how = match state {
        RunState::Idle => How::Read,
        RunState::Failed(_) | RunState::Interrupted => How::Now(board::failure(state)?),
        _ => return None,
    };
    Some(TicketHandoff { key, idle: Idle { session: session.to_owned(), ticket, role: record.role }, how })
}

/// Keeps `kept` on the board: each one replaces what was kept of the same ticket; what was
/// removed leaves the list.
fn keep(board: &mut Board, cleanup: Cleanup) {
    board.kept.retain(|k| !cleanup.removed.contains(&k.what) && !cleanup.kept.iter().any(|c| c.what == k.what));
    board.kept.extend(cleanup.kept);
}

/// A ticket session devflow just made: on the record, shown (running: it is prompted next), its
/// start time kept. A merger takes its ticket back to running.
fn add_session(sessions: &mut Sessions, flows: &mut Flows, key: &Key, mut record: SessionRecord, now_ms: u64) -> bool {
    let Some(flow) = flow_of_mut(&mut sessions.saved, key) else { return false };
    let ticket = record.ticket.clone().unwrap_or_default();
    if record.role == Role::Merger {
        board::apply(flow, &ticket, Verdict { state: TicketState::Running, reason: None });
    }
    // Counted as an agent from now on (D8's cap, the merge gate), before its first event.
    record.state = RunState::Working.key().to_owned();
    let (id, role) = (record.id.clone(), record.role);
    flow.sessions.push(record);
    let mut ui = SessionUi::new(&id, role, &format!("{ticket} · {}", role.key()));
    ui.state = RunState::Working;
    sessions.add(ui);
    flows.boards.entry(key.clone()).or_default().since.insert(id, now_ms);
    true
}

/// Takes `msg` in. `now_ms` is the clock now (a session's start).
pub fn apply(sessions: &mut Sessions, flows: &mut Flows, msg: Msg, now_ms: u64) -> Outcome {
    let mut out = Outcome::default();
    match msg {
        Msg::BuildStarted { key, base_sha, integration } => {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                flow.base_sha = base_sha;
                flow.integration_branch = Some(integration);
                out.save = true;
            }
            flows.boards.entry(key).or_default().error = None;
        }
        Msg::Idled { key, idle, outcome } => out.save = idled(sessions, &key, &idle, outcome),
        Msg::Session { key, record } => out.save = add_session(sessions, flows, &key, record, now_ms),
        Msg::TicketFailed { key, ticket, session, reason } => {
            if let Some(id) = &session
                && let Some(ui) = sessions.list.get_mut(id)
            {
                ui.state = RunState::Failed(reason.clone());
                sessions.record_state(id);
            }
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                board::apply(flow, &ticket, Verdict { state: TicketState::Failed, reason: Some(reason) });
                out.save = true;
            }
        }
        Msg::Gathered { key, facts, tickets, new_base } => out = gathered(sessions, flows, &key, &facts, &tickets, new_base),
        Msg::Merged { key, ticket, outcome, note } => {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                board::apply(flow, &ticket, board::merge_verdict(&outcome));
                out.save = true;
            }
            if note.is_some() {
                flows.boards.entry(key).or_default().error = note;
            }
        }
        Msg::Cleaned { key, cleanup } => keep(flows.boards.entry(key).or_default(), cleanup),
        Msg::Error { key, message } => flows.boards.entry(key).or_default().error = Some(message),
        Msg::Finished { key, replan } => {
            let board = flows.boards.entry(key).or_default();
            board.busy = false;
            board.resolving = false;
            board.plan_wanted |= replan;
        }
    }
    out
}

/// A ticket session's Idle, as git saw it: applied only if its ticket still waits on it.
fn idled(sessions: &mut Sessions, key: &Key, idle: &Idle, outcome: Result<IdleOutcome, String>) -> bool {
    let still = session_of(&sessions.saved, key, &idle.ticket).is_some_and(|s| s.id == idle.session);
    let Some(flow) = flow_of_mut(&mut sessions.saved, key).filter(|_| still) else { return false };
    if flow.tickets.iter().find(|t| t.id == idle.ticket).is_none_or(|t| t.state != TicketState::Running) {
        return false;
    }
    match outcome {
        Ok(IdleOutcome::Branch(verdict)) => board::apply(flow, &idle.ticket, verdict),
        Ok(IdleOutcome::Merger(verdict)) => board::apply_merger(flow, &idle.ticket, verdict),
        Err(message) => board::apply(flow, &idle.ticket, Verdict { state: TicketState::Waiting, reason: Some(message) }),
    }
    true
}

/// The facts are in: "Use new base" if asked, then the plan, on every flow's records. Each ticket
/// to start is marked running now; what git must do goes to an act worker.
fn gathered(sessions: &mut Sessions, flows: &mut Flows, key: &Key, facts: &Facts, tickets: &Tickets, new_base: bool) -> Outcome {
    let board = flows.boards.entry(key.clone()).or_default();
    // The cycle's resolves made their mergers (or put their tickets back) before it gathered.
    board.resolving = false;
    let Some(at) = sessions.saved.flows.iter().position(|f| f.project == key.0 && f.slug == key.1) else {
        board.busy = false;
        return Outcome::default();
    };
    if new_base {
        board::use_new_base(&mut sessions.saved.flows[at], &facts.base_sha);
    }
    let plan = board::plan(&mut sessions.saved.flows, at, tickets, facts);
    let flow = &mut sessions.saved.flows[at];
    for &number in &plan.start {
        board::start_ticket(flow, number);
    }
    let file = |n: u32| tickets.get(n).map(|t| t.file.clone());
    let item_file = |item: Item| if let Item::Ticket(n) = item { file(n) } else { None };
    let merge = plan.merge.as_ref().and_then(|id| Item::parse(id).map(|item| (id.clone(), item, item_file(item))));
    board.plan_error = plan.error.clone();
    // Every ticket merged in Build: the Build row is written done, and the flow goes on to code
    // review (S11). In Review the plan only merges fixes.
    let done = plan.done && flow.phase == Phase::Build;
    if done {
        flow.phase = Phase::Review;
    }
    if plan.start.is_empty() && merge.is_none() && !done {
        board.busy = false;
        return Outcome { save: true, act: None, code_review: false };
    }
    let starts = plan.start.iter().map(|&n| (n, file(n))).collect();
    Outcome { save: true, act: Some(Act { key: key.clone(), starts, merge, done }), code_review: done }
}

/// The agents the capsule counts: the flow's ticket sessions that run (`.0`) or wait on the user
/// (`.1`).
pub fn agents(sessions: &Sessions, key: &Key) -> (usize, usize) {
    let Some(flow) = flow_of(&sessions.saved, key) else { return (0, 0) };
    let states = flow.sessions.iter().filter(|s| TICKET_ROLES.contains(&s.role) && s.ticket.is_some()).filter_map(|s| sessions.list.get(&s.id));
    states.fold((0, 0), |(run, wait), ui| match ui.state {
        RunState::WaitingUser(_) => (run, wait + 1),
        ref s if s.is_active() => (run + 1, wait),
        _ => (run, wait),
    })
}
