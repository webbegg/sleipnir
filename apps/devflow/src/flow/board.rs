//! The build board's decisions (S10), all pure: nothing here reads a file, runs `git` or talks
//! to the server. The callers gather the facts (`FLOW.md`, the tickets, the sessions' states,
//! git's answers from [`worktrees`](super::worktrees)) and apply what these functions say.
//!
//! For one flow, [`plan`] is the single place that says what to do next: which tickets to start
//! (the [`frontier`]), which one to merge, or what the flow waits on. The hand-offs
//! ([`branch_idle`], [`merger_idle`], [`failure`], [`merge_verdict`]) say what a ticket becomes;
//! [`apply`] writes that on the flow's record and keeps the merge queue in step.
//!
//! The words a ticket waits with ("no commits", "uncommitted changes", "the base branch moved")
//! come from the catalog.

use std::collections::BTreeSet;
use std::fmt;

use super::doc::FlowDoc;
use super::tickets::{Ticket, Tickets};
use crate::config::Role;
use crate::session::RunState;
use crate::session::saved::{ACTIVE, FlowRecord, INTERRUPTED, SessionRecord, TicketRecord, TicketState};

/// D8: at most this many ticket agents run or wait at once, across every flow.
pub const CAP: usize = 4;

/// The roles that work on a ticket, and so count against [`CAP`]. Research, planning, diagnose,
/// code review and retro (one at a time per flow) start without it.
pub const TICKET_ROLES: [Role; 3] = [Role::Implementer, Role::Merger, Role::Fix];

/// A ticket's id in `flows.json`: `t01`, `t12`, `t100`.
pub fn ticket_id(number: u32) -> String {
    format!("t{number:02}")
}

/// The number in a ticket id (`t01` is 1).
pub fn ticket_number(id: &str) -> Option<u32> {
    let digits = id.strip_prefix('t')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// A unit of work on the board: a ticket from the files, or a review round's fix (S11), which
/// is tracked like a ticket (a [`TicketRecord`] with its [`id`](Item::id)) so it goes through
/// the same cap, hand-off, Retry and merge queue. A fix is never in the ticket files: the
/// frontier never picks it (it is started explicitly) and it never blocks [`Plan::done`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Item {
    /// Ticket `n`, from `issues/NN-*.md`.
    Ticket(u32),
    /// Review round `n`'s fix (n = 1, 2, …).
    Fix(u32),
}

impl Item {
    /// Its id in `flows.json`, also the last part of its branch and its worktree's folder:
    /// `t01`, `fix` (round 1; a round 0 is named so too), `fix-2`.
    pub fn id(self) -> String {
        match self {
            Item::Ticket(n) => ticket_id(n),
            Item::Fix(n) if n <= 1 => "fix".to_owned(),
            Item::Fix(n) => format!("fix-{n}"),
        }
    }

    /// The item `id` names: `t<digits>`, `fix`, or `fix-<n>` with n ≥ 2 written without a
    /// leading zero (so one item has one id).
    pub fn parse(id: &str) -> Option<Item> {
        if let Some(n) = ticket_number(id) {
            return Some(Item::Ticket(n));
        }
        if id == "fix" {
            return Some(Item::Fix(1));
        }
        let digits = id.strip_prefix("fix-")?;
        let n: u32 = digits.parse().ok().filter(|_| !digits.starts_with(['0', '+']))?;
        (n >= 2).then_some(Item::Fix(n))
    }
}

impl From<u32> for Item {
    /// A bare number is a ticket's.
    fn from(number: u32) -> Item {
        Item::Ticket(number)
    }
}

// --- Start build ---

/// Why Start build is off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `FLOW.md`'s Tickets row (8) is not `done`.
    TicketsNotDone,
    /// Not one ticket file parses.
    NoTickets,
    /// Tickets share a number, so their `t<NN>` branches would collide.
    Duplicates(Vec<u32>),
    /// Tickets not done with no `**Blocked by:**` line, or an empty one: what they wait on is
    /// unknown, so none may start as if it waited on nothing.
    NoBlockedBy(Vec<u32>),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TicketsNotDone => f.write_str(crate::t!("board.start.not_done")),
            Refusal::NoTickets => f.write_str(crate::t!("board.start.no_tickets")),
            Refusal::Duplicates(numbers) => {
                let numbers = numbers.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                f.write_str(&crate::t!("board.start.duplicates", numbers = numbers))
            }
            Refusal::NoBlockedBy(numbers) => {
                let numbers = numbers.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                f.write_str(&crate::t!("board.start.no_blocked_by", numbers = numbers))
            }
        }
    }
}

/// Whether Start build is on: `FLOW.md` marks Tickets (8) done and at least one ticket parses.
/// Two tickets with one number are refused too (T11's note): their `t<NN>` branches and
/// worktrees would collide. So is a ticket not done with no `**Blocked by:**` line, or an empty
/// one (one live run's agent wrote it inside a paragraph): read as blocked by nothing, it would
/// start before its blockers. A cycle is not refused here; [`frontier`] reports it.
pub fn can_start_build(doc: &FlowDoc, tickets: &Tickets) -> Result<(), Refusal> {
    if !doc.row(8).is_some_and(|r| r.state.trim().eq_ignore_ascii_case("done")) {
        return Err(Refusal::TicketsNotDone);
    }
    if tickets.list.is_empty() {
        return Err(Refusal::NoTickets);
    }
    if !tickets.duplicates.is_empty() {
        return Err(Refusal::Duplicates(tickets.duplicates.clone()));
    }
    let unknown: Vec<u32> = tickets.list.iter().filter(|t| !t.is_done() && t.blocked_by.trim().is_empty()).map(|t| t.number).collect();
    if !unknown.is_empty() {
        return Err(Refusal::NoBlockedBy(unknown));
    }
    Ok(())
}

// --- blocked and ready ---

fn record_of(flow: &FlowRecord, number: u32) -> Option<&TicketRecord> {
    let id = ticket_id(number);
    flow.tickets.iter().find(|r| r.id == id)
}

/// Whether a record's state is one the edges decide (it has not started).
fn derived(state: TicketState) -> bool {
    matches!(state, TicketState::Blocked | TicketState::Ready)
}

/// Whether ticket `number` is done: its record says so, or it has not started and its file's
/// `**Status:**` does (a flow advanced in a plain session).
fn is_done(flow: &FlowRecord, tickets: &Tickets, number: u32) -> bool {
    match record_of(flow, number) {
        Some(r) if !derived(r.state) => r.state == TicketState::Done,
        _ => tickets.get(number).is_some_and(Ticket::is_done),
    }
}

/// Each ticket's state, by number (a number twice is listed once): a started ticket's record
/// as it is; one not started is done if its file says so, else ready when every blocker is done
/// and none is unmatched, else blocked. Nothing is changed ([`sync`] applies it).
pub fn states(flow: &FlowRecord, tickets: &Tickets) -> Vec<(u32, TicketState)> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for t in &tickets.list {
        if !seen.insert(t.number) {
            continue;
        }
        let state = match record_of(flow, t.number) {
            Some(r) if !derived(r.state) => r.state,
            _ if is_done(flow, tickets, t.number) => TicketState::Done,
            _ => {
                let blocked =
                    tickets.blockers_of(t.number).is_some_and(|b| !b.unmatched.is_empty() || b.tickets.iter().any(|n| !is_done(flow, tickets, *n)));
                if blocked { TicketState::Blocked } else { TicketState::Ready }
            }
        };
        out.push((t.number, state));
    }
    out
}

/// Gives every ticket a record and moves the ones that have not started between blocked and
/// ready (and to done, if their file says so). Returns whether anything changed.
pub fn sync(flow: &mut FlowRecord, tickets: &Tickets) -> bool {
    let mut changed = false;
    for (number, state) in states(flow, tickets) {
        let id = ticket_id(number);
        match flow.tickets.iter_mut().find(|r| r.id == id) {
            Some(r) if derived(r.state) && r.state != state => {
                r.state = state;
                changed = true;
            }
            Some(_) => {}
            None => {
                flow.tickets.push(TicketRecord { id, state, reason: None });
                changed = true;
            }
        }
    }
    changed
}

// --- the frontier ---

/// Whether the saved run state `state` holds an agent: it runs, or waits on the user or on
/// subagents.
fn holds_slot(state: &str) -> bool {
    ACTIVE.contains(&state)
}

fn is_ticket_session(s: &SessionRecord) -> bool {
    TICKET_ROLES.contains(&s.role) && s.ticket.is_some()
}

/// The ticket agents `flow` holds: its ticket sessions (implementer, merger, fix) running or
/// waiting, and every other ticket in Running: one just started whose session is not made yet,
/// one whose merger is being made, or one whose session went Idle and whose hand-off has not
/// moved it yet. A running ticket always stands for an agent, so nothing can start in its slot.
fn held(flow: &FlowRecord) -> usize {
    let holds = |s: &SessionRecord| is_ticket_session(s) && holds_slot(&s.state);
    let sessions = flow.sessions.iter().filter(|s| holds(s)).count();
    let others = flow
        .tickets
        .iter()
        .filter(|t| t.state == TicketState::Running && !flow.sessions.iter().any(|s| holds(s) && s.ticket.as_deref() == Some(&t.id)))
        .count();
    sessions + others
}

/// The ticket agents running or waiting in every flow: D8's count, shared by flows that build
/// at once.
pub fn busy(flows: &[FlowRecord]) -> usize {
    flows.iter().map(held).sum()
}

/// The slots [`CAP`] leaves.
pub fn free_slots(flows: &[FlowRecord]) -> usize {
    CAP.saturating_sub(busy(flows))
}

/// Whether flow `flow` waits because its base branch moved: nothing starts then.
fn base_wait(flow: &FlowRecord) -> bool {
    flow.waiting.as_deref() == Some(base_moved_reason())
}

/// Whether "Resolve with agent" may start a merger on `ticket` of flow `at` now: the plan's gate
/// (the base branch has not moved, a slot is free), the ticket waits on a merge conflict, and no
/// merger or code-review session works in the integration worktree. `Err` says why not.
pub fn may_resolve(flows: &[FlowRecord], at: usize, ticket: &str) -> Result<(), String> {
    let Some(flow) = flows.get(at) else { return Err(crate::t!("board.hold.not_conflict").to_owned()) };
    if base_wait(flow) {
        return Err(crate::t!("board.hold.base_moved").to_owned());
    }
    let conflict = crate::t!("board.reason.conflict");
    if !flow.tickets.iter().any(|t| t.id == ticket && t.state == TicketState::Waiting && t.reason.as_deref() == Some(conflict)) {
        return Err(crate::t!("board.hold.not_conflict").to_owned());
    }
    if flow.sessions.iter().any(|s| matches!(s.role, Role::Merger | Role::CodeReview) && holds_slot(&s.state)) {
        return Err(crate::t!("board.hold.integration_busy").to_owned());
    }
    if free_slots(flows) == 0 {
        return Err(crate::t!("board.cap_full", cap = CAP));
    }
    Ok(())
}

/// Whether a ticket's Retry may prompt `session` of flow `at` now: the plan's gate. A session
/// that still holds its slot keeps it (Retry interrupts and prompts it again); any other needs a
/// free one. `Err` says why not.
pub fn may_retry(flows: &[FlowRecord], at: usize, session: &str) -> Result<(), String> {
    let Some(flow) = flows.get(at) else { return Ok(()) };
    if base_wait(flow) {
        return Err(crate::t!("board.hold.base_moved").to_owned());
    }
    let holding = flow.sessions.iter().any(|s| s.id == session && is_ticket_session(s) && holds_slot(&s.state));
    if !holding && free_slots(flows) == 0 {
        return Err(crate::t!("board.cap_full", cap = CAP));
    }
    Ok(())
}

/// Whether a new ticket agent may start in flow `at` now, outside the plan (a user's Retry of a
/// fix that never got a session): the base branch has not moved and a slot is free. `Err` says
/// why not.
pub fn may_start_agent(flows: &[FlowRecord], at: usize) -> Result<(), String> {
    if flows.get(at).is_some_and(base_wait) {
        return Err(crate::t!("board.hold.base_moved").to_owned());
    }
    if free_slots(flows) == 0 {
        return Err(crate::t!("board.cap_full", cap = CAP));
    }
    Ok(())
}

/// After a restart, the tickets a closed devflow left in Running: one with no ticket session goes
/// back to ready (the plan starts it again), one whose newest session failed or was interrupted
/// fails, and one whose newest session is idle is returned `(session, ticket, role)`, for its
/// Idle to be read again. One whose session still runs or waits is left alone.
pub fn recover(flow: &mut FlowRecord) -> Vec<(String, String, Role)> {
    let mut reads = Vec::new();
    let mut verdicts = Vec::new();
    for t in flow.tickets.iter().filter(|t| t.state == TicketState::Running) {
        let newest = flow.sessions.iter().rev().find(|s| is_ticket_session(s) && s.ticket.as_deref() == Some(&t.id));
        match newest {
            None => verdicts.push((t.id.clone(), Verdict::new(TicketState::Ready, None))),
            Some(s) if holds_slot(&s.state) => {}
            Some(s) if s.state == "idle" => reads.push((s.id.clone(), t.id.clone(), s.role)),
            Some(s) if s.state == INTERRUPTED => verdicts.extend(failure(&RunState::Interrupted).map(|v| (t.id.clone(), v))),
            Some(_) => verdicts.extend(failure(&RunState::Failed(String::new())).map(|v| (t.id.clone(), v))),
        }
    }
    for (id, verdict) in verdicts {
        apply(flow, &id, verdict);
    }
    reads
}

/// Why there is no frontier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontierError {
    /// Tickets block each other ([`Tickets::cycles`]).
    Cycle(Vec<Vec<u32>>),
    /// Two tickets have one number.
    Duplicates(Vec<u32>),
}

/// The tickets to start now: those ready and never started (no session of theirs), by number,
/// at most `free` of them (see [`free_slots`]). Failed and waiting tickets have a session, so
/// they are never picked again; the user retries them.
pub fn frontier(flow: &FlowRecord, tickets: &Tickets, free: usize) -> Result<Vec<u32>, FrontierError> {
    if !tickets.cycles.is_empty() {
        return Err(FrontierError::Cycle(tickets.cycles.clone()));
    }
    if !tickets.duplicates.is_empty() {
        return Err(FrontierError::Duplicates(tickets.duplicates.clone()));
    }
    let started = |number: u32| {
        let id = ticket_id(number);
        flow.sessions.iter().any(|s| is_ticket_session(s) && s.ticket.as_deref() == Some(&id))
    };
    Ok(states(flow, tickets).into_iter().filter(|(n, s)| *s == TicketState::Ready && !started(*n)).map(|(n, _)| n).take(free).collect())
}

// --- columns ---

/// The board's columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    /// Blocked and ready.
    Queue,
    Running,
    /// Waiting and failed: the ones that need the user.
    Waiting,
    Review,
    Done,
}

impl Column {
    /// Left to right.
    pub const ALL: [Column; 5] = [Column::Queue, Column::Running, Column::Waiting, Column::Review, Column::Done];
}

/// The column a ticket in `state` is in.
pub fn column(state: TicketState) -> Column {
    match state {
        TicketState::Blocked | TicketState::Ready => Column::Queue,
        TicketState::Running => Column::Running,
        TicketState::Waiting | TicketState::Failed => Column::Waiting,
        TicketState::Review => Column::Review,
        TicketState::Done => Column::Done,
    }
}

// --- hand-offs ---

/// What a ticket becomes, and why it waits or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub state: TicketState,
    pub reason: Option<String>,
}

impl Verdict {
    fn new(state: TicketState, reason: Option<String>) -> Verdict {
        Verdict { state, reason }
    }
}

/// What git says of a ticket's branch when its implementer (or fix) goes Idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchFacts {
    /// Commits on the branch that integration lacks.
    pub ahead: u32,
    /// Its worktree has nothing uncommitted (untracked files count).
    pub clean: bool,
}

/// The implementer's (and a fix's) Idle: ahead of integration with a clean worktree → review;
/// uncommitted changes → waiting with that reason (also when there are commits); otherwise
/// waiting, "no commits".
pub fn branch_idle(facts: BranchFacts) -> Verdict {
    branch_idle_named(facts, &[])
}

/// [`branch_idle`], naming the files left uncommitted (untracked ones too: what
/// [`Repo::leftovers`](super::worktrees::Repo::leftovers) lists) in the reason: "uncommitted
/// changes: Cargo.lock", at most [`NAMED_FILES`](crate::session::prompt::NAMED_FILES) of them,
/// then how many more. Nothing compares this reason whole: [`waits_uncommitted`] reads its start.
pub fn branch_idle_named(facts: BranchFacts, leftovers: &[String]) -> Verdict {
    if !facts.clean {
        Verdict::new(TicketState::Waiting, Some(uncommitted_reason(leftovers)))
    } else if facts.ahead == 0 {
        Verdict::new(TicketState::Waiting, Some(crate::t!("board.reason.no_commits").to_owned()))
    } else {
        Verdict::new(TicketState::Review, None)
    }
}

/// The reason a ticket waits on uncommitted changes, naming `files` if there are any.
fn uncommitted_reason(files: &[String]) -> String {
    let max = crate::session::prompt::NAMED_FILES;
    if files.is_empty() {
        return crate::t!("board.reason.uncommitted").to_owned();
    }
    let mut named = files.iter().take(max).cloned().collect::<Vec<_>>().join(", ");
    if files.len() > max {
        named = crate::t!("board.reason.more_files", files = named, count = files.len() - max);
    }
    crate::t!("board.reason.uncommitted_files", files = named)
}

/// Whether `reason` is a ticket's wait on uncommitted changes, with its files named or not (a
/// reason saved before they were).
pub fn waits_uncommitted(reason: &str) -> bool {
    reason.starts_with(crate::t!("board.reason.uncommitted"))
}

/// Whether a Retry of `session` names the files its worktree left, instead of saying
/// "Continue": it is an implementer's or a fix's, and its ticket waits on uncommitted changes.
/// `before` is what the ticket was before this Retry marked it running (a fix's Retry does).
pub fn retry_names_leftovers(flow: &FlowRecord, session: &str, before: Option<&Verdict>) -> bool {
    let Some(record) = flow.sessions.iter().find(|s| s.id == session) else { return false };
    let Some(ticket) = record.ticket.as_deref().filter(|_| matches!(record.role, Role::Implementer | Role::Fix)) else { return false };
    let waits = |state: TicketState, reason: Option<&str>| state == TicketState::Waiting && reason.is_some_and(waits_uncommitted);
    match flow.tickets.iter().find(|t| t.id == ticket) {
        Some(t) if t.state == TicketState::Running => before.is_some_and(|v| waits(v.state, v.reason.as_deref())),
        Some(t) => waits(t.state, t.reason.as_deref()),
        None => false,
    }
}

/// What git says when a merger goes Idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MergerFacts {
    /// The ticket's branch is merged into integration.
    pub merged: bool,
    /// The integration worktree is clean, with no `MERGE_HEAD` left.
    pub clean: bool,
}

/// A merger's verdict, and whether the flow's merge queue pauses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergerVerdict {
    pub verdict: Verdict,
    pub pause: bool,
}

/// The merger's Idle: merged and clean → done; a dirty integration worktree, or a branch still
/// not merged → the ticket waits with that reason and the queue pauses (until the worktree is
/// clean, see [`plan`]).
pub fn merger_idle(facts: MergerFacts) -> MergerVerdict {
    let waiting = |key: &str| MergerVerdict { verdict: Verdict::new(TicketState::Waiting, Some(key.to_owned())), pause: true };
    if !facts.clean {
        waiting(crate::t!("board.reason.integration_dirty"))
    } else if !facts.merged {
        waiting(crate::t!("board.reason.unmerged"))
    } else {
        MergerVerdict { verdict: Verdict::new(TicketState::Done, None), pause: false }
    }
}

/// What a ticket session's Idle runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handoff {
    /// Check the branch: [`branch_idle`] (implementer, and a fix, which is handled like a ticket).
    Branch,
    /// Check the merge: [`merger_idle`].
    Merger,
}

/// The hand-off of `role`'s Idle, if it is a ticket role. A retried session's Idle uses its own
/// role's.
pub fn handoff(role: Role) -> Option<Handoff> {
    match role {
        Role::Implementer | Role::Fix => Some(Handoff::Branch),
        Role::Merger => Some(Handoff::Merger),
        _ => None,
    }
}

/// D23: a ticket session that failed or was interrupted fails its ticket, with the error's
/// message or "interrupted". `None` for any other state.
pub fn failure(state: &RunState) -> Option<Verdict> {
    match state {
        RunState::Failed(message) if message.trim().is_empty() => {
            Some(Verdict::new(TicketState::Failed, Some(crate::t!("board.reason.failed").to_owned())))
        }
        RunState::Failed(message) => Some(Verdict::new(TicketState::Failed, Some(message.clone()))),
        RunState::Interrupted => Some(Verdict::new(TicketState::Failed, Some(INTERRUPTED.to_owned()))),
        _ => None,
    }
}

/// What a merge attempt did, as [`Repo::merge`](super::worktrees::Repo::merge) reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    Merged,
    /// Git stopped on conflicts; the merge was aborted.
    Conflict,
    /// Git refused without a conflict (a hook, no committer identity); the merge was aborted if
    /// one was begun. Git's message.
    Failed(String),
}

/// What a ticket becomes after a merge attempt: done, or waiting (a conflict offers "Resolve
/// with agent"; a refusal shows git's message).
pub fn merge_verdict(outcome: &MergeOutcome) -> Verdict {
    match outcome {
        MergeOutcome::Merged => Verdict::new(TicketState::Done, None),
        MergeOutcome::Conflict => Verdict::new(TicketState::Waiting, Some(crate::t!("board.reason.conflict").to_owned())),
        MergeOutcome::Failed(message) if message.trim().is_empty() => {
            Verdict::new(TicketState::Waiting, Some(crate::t!("board.reason.merge_failed").to_owned()))
        }
        MergeOutcome::Failed(message) => Verdict::new(TicketState::Waiting, Some(message.trim().to_owned())),
    }
}

/// The ticket session whose failure set the ticket's state (D26, S10): the last implementer,
/// merger or fix session of `ticket` whose saved state is `failed` or `interrupted`, else its
/// last ticket session. Retry prompts it again; its Idle then uses its own role's [`handoff`].
pub fn retry_session<'a>(flow: &'a FlowRecord, ticket: &str) -> Option<&'a SessionRecord> {
    let own = || flow.sessions.iter().filter(|s| is_ticket_session(s) && s.ticket.as_deref() == Some(ticket));
    own().rev().find(|s| matches!(s.state.as_str(), "failed" | "interrupted")).or_else(|| own().next_back())
}

// --- the record ---

/// Puts `verdict` on ticket `ticket`: its state and reason, and the merge queue in step (a
/// ticket entering review queues behind those already there; one that leaves it is taken out).
/// An unknown ticket is ignored.
pub fn apply(flow: &mut FlowRecord, ticket: &str, verdict: Verdict) {
    let Some(record) = flow.tickets.iter_mut().find(|r| r.id == ticket) else { return };
    record.state = verdict.state;
    record.reason = verdict.reason;
    if verdict.state == TicketState::Review {
        if !flow.merge_queue.iter().any(|id| id == ticket) {
            flow.merge_queue.push(ticket.to_owned());
        }
    } else {
        flow.merge_queue.retain(|id| id != ticket);
    }
}

/// [`apply`] for a merger's verdict, pausing the queue if it says so.
pub fn apply_merger(flow: &mut FlowRecord, ticket: &str, verdict: MergerVerdict) {
    if verdict.pause {
        flow.merge_paused = true;
    }
    apply(flow, ticket, verdict.verdict);
}

/// Marks ticket `number` running (its implementer was started), making its record if needed.
pub fn start_ticket(flow: &mut FlowRecord, number: u32) {
    start_item(flow, Item::Ticket(number));
}

/// Marks `item` running (its session is being started), making its record if needed: from now
/// on it holds a slot of the [`CAP`].
pub fn start_item(flow: &mut FlowRecord, item: Item) {
    let id = item.id();
    if !flow.tickets.iter().any(|r| r.id == id) {
        flow.tickets.push(TicketRecord { id: id.clone(), state: TicketState::Ready, reason: None });
    }
    apply(flow, &id, Verdict::new(TicketState::Running, None));
}

// --- the base check ---

/// The reason the flow waits when the base branch moved.
pub fn base_moved_reason() -> &'static str {
    crate::t!("board.reason.base_moved")
}

/// After every hand-off, once a base sha is recorded (Start build, or the start of Diagnose):
/// `Some(reason)` when the base branch's sha now is not the recorded one. Before that nothing
/// is recorded, so nothing is checked.
pub fn base_moved(flow: &FlowRecord, current: &str) -> Option<String> {
    (!flow.base_sha.is_empty() && flow.base_sha != current.trim()).then(|| base_moved_reason().to_owned())
}

/// "Use new base": records `current` as the base sha (also S11's code-review fixed point) and
/// lifts the wait that said the base moved.
pub fn use_new_base(flow: &mut FlowRecord, current: &str) {
    flow.base_sha = current.trim().to_owned();
    if flow.waiting.as_deref() == Some(base_moved_reason()) {
        flow.waiting = None;
    }
}

// --- the merge queue ---

/// What gates a merge, from the worker and git.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    /// A merge of this flow is running now: one at a time.
    pub merging: bool,
    /// The integration worktree is clean, with no `MERGE_HEAD`.
    pub integration_clean: bool,
}

/// The next ticket to merge, if any: the first in the queue still in review, unless a merge
/// runs, the queue is paused, the integration worktree is not clean, or a merger or code-review
/// session (running or waiting) works in it.
pub fn next_merge(flow: &FlowRecord, gate: Gate) -> Option<String> {
    let in_integration = flow.sessions.iter().any(|s| matches!(s.role, Role::Merger | Role::CodeReview) && holds_slot(&s.state));
    if gate.merging || !gate.integration_clean || flow.merge_paused || in_integration {
        return None;
    }
    flow.merge_queue.iter().find(|id| flow.tickets.iter().any(|t| &t.id == *id && t.state == TicketState::Review)).cloned()
}

// --- the plan ---

/// What the callers know when they plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The base branch's sha now.
    pub base_sha: String,
    pub gate: Gate,
}

/// What to do for one flow, now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Tickets to start an implementer for, by number (then [`start_ticket`]).
    pub start: Vec<u32>,
    /// The ticket to merge now (then [`apply`] its [`merge_verdict`]).
    pub merge: Option<String>,
    /// The flow waits for this reason, and starts and merges nothing ("the base branch moved").
    pub waiting: Option<String>,
    /// Why there is no frontier (a cycle, a repeated number).
    pub error: Option<FrontierError>,
    /// Every ticket is done: the code-review session starts (S11).
    pub done: bool,
}

/// The one place that says what to start, merge or wait on for flow `at` of `flows` (every
/// flow's record, since the cap is shared): brings its ticket records in step with the edges,
/// lifts a pause once the integration worktree is clean, queues tickets found in review, then
/// decides. A base branch that moved ([`base_moved`]) starts and merges nothing and makes the
/// flow wait; "Use new base" ([`use_new_base`]) lets it go on.
pub fn plan(flows: &mut [FlowRecord], at: usize, tickets: &Tickets, facts: &Facts) -> Plan {
    let free = free_slots(flows);
    let Some(flow) = flows.get_mut(at) else { return Plan::default() };
    sync(flow, tickets);
    if facts.gate.integration_clean {
        flow.merge_paused = false;
    }
    let arrived: Vec<String> =
        flow.tickets.iter().filter(|t| t.state == TicketState::Review && !flow.merge_queue.contains(&t.id)).map(|t| t.id.clone()).collect();
    flow.merge_queue.extend(arrived);
    if let Some(reason) = base_moved(flow, &facts.base_sha) {
        flow.waiting = Some(reason.clone());
        return Plan { waiting: Some(reason), ..Plan::default() };
    }
    if flow.waiting.as_deref() == Some(base_moved_reason()) {
        flow.waiting = None;
    }
    let (start, error) = match frontier(flow, tickets, free) {
        Ok(start) => (start, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let done = !tickets.list.is_empty() && states(flow, tickets).iter().all(|(_, s)| *s == TicketState::Done);
    Plan { start, merge: next_merge(flow, facts.gate), waiting: None, error, done }
}
