//! Review, retro and the bug route on the UI thread (S11): each flow's [`Review`] (the diff on
//! the review screen, its line comments, what its workers are doing), the gates the flow
//! sessions' hand-offs pass ([`flow_handoff`]), what "Send to fix session", "Run retro" and Retry
//! may do, and what the UI thread does with what the review workers send ([`apply`]). Nothing
//! here touches the disk or the server; [`crate::live_sessions`] runs the workers.
//!
//! The flow's own sessions after Build are one per phase ([`phase_role`]): `diagnose` in
//! Diagnose, `code-review` in Review, `retro` in Retro. Their hand-offs fire only from running
//! (the flow does not wait) and only for the newest session of that role. A fix is a board item
//! (see [`crate::flow::review`]): its hand-off and merge are T12's, and a merged fix reloads the
//! diff here ([`fix_merged`]).
//!
//! What persists is `flows.json`'s: the phase, the fix round, the fix records, the sessions, and
//! whether a wait is a hand-off's failed read of git ([`read_failed`]).
//! The diff and the comments are this state only: the diff is read again from git after a
//! restart, and comments not yet sent are lost with it.

use std::collections::{BTreeMap, BTreeSet};

use rune::TextEdit;
use sleipnir_editor::diff::comments::{Comments, ordered};
use sleipnir_editor::diff::{DiffState, LineRange, Side};
use sleipnir_ui::content::diff::parse_patch;

use super::{Flows, Key, Screen, Tab, flow_of, flow_of_mut};
use crate::config::Role;
use crate::flow::board::{self, Item};
use crate::flow::review::{self as decide, Comment, DiagnoseOutcome};
use crate::flow::worktrees::Cleanup;
use crate::session::saved::{ACTIVE, FlowRecord, Phase, Saved, SessionRecord, TicketState};
use crate::session::{RunState, SessionUi, Sessions};
use crate::t;

/// The flow's own sessions after Build, one per phase.
pub const FLOW_ROLES: [Role; 3] = [Role::Diagnose, Role::CodeReview, Role::Retro];

/// Where the review screen's diff stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Load {
    /// Not asked for yet (code review has not gone Idle).
    #[default]
    Idle,
    Loading,
    Loaded,
    /// Git's message.
    Failed(String),
}

/// One flow's review screen and workers.
#[derive(Default)]
pub struct Review {
    /// The integration branch's diff against the recorded base sha.
    pub diff: DiffState,
    pub load: Load,
    /// Another load is wanted once the one running ends (a fix merged meanwhile).
    pub reload: bool,
    /// The line comments not yet sent to a fix (not persisted).
    pub comments: Comments,
    /// The composer's text.
    pub draft: TextEdit,
    /// A worker making one of this flow's sessions (code review, retro, diagnose, a fix) runs:
    /// nothing else starts beside it.
    pub starting: bool,
    /// What went wrong last.
    pub error: Option<String>,
    /// The fixes seen merged: one more reloads the diff.
    pub merged: BTreeSet<String>,
    /// What the flow's end removed and kept (D24).
    pub cleanup: Option<Cleanup>,
    /// The flow session whose Idle was handed off: a second Idle of it (a resync) is not handed
    /// off again until it runs again ([`ran_again`]).
    pub taken: Option<String>,
    /// The ids of the comments a fix's worker is writing: they leave the screen once written.
    pub sending: Vec<String>,
}

impl Review {
    /// Hands the diff the comments' annotations, after any change to them.
    pub fn sync(&mut self) {
        self.comments.annotate(&mut self.diff);
    }
}

/// The flow session role that works in `phase`.
pub fn phase_role(phase: Phase) -> Option<Role> {
    match phase {
        Phase::Diagnose => Some(Role::Diagnose),
        Phase::Review => Some(Role::CodeReview),
        Phase::Retro => Some(Role::Retro),
        _ => None,
    }
}

/// The newest of `flow`'s own sessions of `role`.
pub fn newest(flow: &FlowRecord, role: Role) -> Option<&SessionRecord> {
    flow.sessions.iter().rev().find(|s| s.role == role && s.ticket.is_none())
}

fn active(state: &str) -> bool {
    ACTIVE.contains(&state)
}

/// Whether the flow shows its Review tab: from phase Review on.
pub fn has_review(saved: &Saved, key: &Key) -> bool {
    flow_of(saved, key).is_some_and(|f| matches!(f.phase, Phase::Review | Phase::Retro | Phase::Done))
}

/// Whether `flow` is a bug route at this point: its newest diagnose session is newer than its
/// newest planning session (a design change sends it back to planning, and on as a feature).
pub fn bug_route(flow: &FlowRecord) -> bool {
    let at = |role| flow.sessions.iter().rposition(|s| s.role == role && s.ticket.is_none());
    match (at(Role::Diagnose), at(Role::Planning)) {
        (Some(d), Some(p)) => d > p,
        (Some(_), None) => true,
        _ => false,
    }
}

// --- the gates ---

/// How a flow session's hand-off goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// A failure or an interruption: the flow waits with this reason (D23).
    Now(String),
    /// The session is Idle: read git and the files on a worker.
    Read,
}

/// A flow session's hand-off to carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowHandoff {
    pub key: Key,
    pub session: String,
    pub role: Role,
    pub how: How,
}

/// The hand-off `session`'s new `state` calls for, if it is a diagnose, code-review or retro
/// session (S11): only an end counts, only for the newest session of the role its flow's phase
/// runs, and only while the flow does not wait.
pub fn flow_handoff(saved: &Saved, session: &str, state: &RunState) -> Option<FlowHandoff> {
    let flow = saved.flows.iter().find(|f| f.sessions.iter().any(|s| s.id == session))?;
    let record = flow.sessions.iter().find(|s| s.id == session)?;
    if record.ticket.is_some() || !FLOW_ROLES.contains(&record.role) || phase_role(flow.phase) != Some(record.role) {
        return None;
    }
    if newest(flow, record.role).map(|s| s.id.as_str()) != Some(session) || flow.waiting.is_some() {
        return None;
    }
    let how = match state {
        RunState::Idle => How::Read,
        RunState::Failed(_) | RunState::Interrupted => How::Now(decide::flow_failure(state)?),
        _ => return None,
    };
    Some(FlowHandoff { key: (flow.project.clone(), flow.slug.clone()), session: session.to_owned(), role: record.role, how })
}

/// `session` runs again (its new state is not Idle): its next Idle is handed off again.
pub fn ran_again(flows: &mut Flows, session: &str) {
    for review in flows.reviews.values_mut().filter(|r| r.taken.as_deref() == Some(session)) {
        review.taken = None;
    }
}

/// Whether a design change may send flow `key` back to planning now: it is still in Diagnose,
/// does not wait, and no start runs (one planning session, however often diagnose's Idle is
/// read).
pub fn may_replan(saved: &Saved, flows: &Flows, key: &Key) -> bool {
    let starting = flows.reviews.get(key).is_some_and(|r| r.starting);
    flow_of(saved, key).is_some_and(|f| f.phase == Phase::Diagnose && f.waiting.is_none()) && !starting
}

/// Whether the flow's session of `role` may be started now: the flow is in that role's phase,
/// does not wait, has none yet (code review runs once), and no other start runs.
pub fn may_start(saved: &Saved, flows: &Flows, key: &Key, role: Role) -> bool {
    let starting = flows.reviews.get(key).is_some_and(|r| r.starting);
    flow_of(saved, key).is_some_and(|f| phase_role(f.phase) == Some(role) && f.waiting.is_none() && newest(f, role).is_none()) && !starting
}

/// Why "Run retro" is off, or `Ok`: the flow is in review and does not wait, no fix is open
/// ([`decide::retro_enabled`]), and no code-review or retro session runs or is being made.
pub fn may_run_retro(flow: &FlowRecord, review: Option<&Review>) -> Result<(), String> {
    if flow.phase != Phase::Review {
        return Err(t!("review.retro.not_review").to_owned());
    }
    if let Some(reason) = &flow.waiting {
        return Err(t!("flow.state.waiting", reason = reason));
    }
    if !decide::retro_enabled(flow) {
        return Err(t!("review.fix.open").to_owned());
    }
    let running = flow.sessions.iter().any(|s| matches!(s.role, Role::CodeReview | Role::Retro) && active(&s.state));
    if running || review.is_some_and(|r| r.starting) {
        return Err(t!("review.retro.running").to_owned());
    }
    Ok(())
}

/// Whether "Send to fix session" is on: there is a comment, "Run retro"'s fix gate is open, the
/// flow is in review and does not wait, and no start runs. (The cap and the base check are
/// [`decide::start_fix`]'s, when it is pressed.)
pub fn may_send(flow: &FlowRecord, review: Option<&Review>) -> bool {
    let Some(review) = review else { return false };
    flow.phase == Phase::Review && flow.waiting.is_none() && !review.comments.is_empty() && decide::retro_enabled(flow) && !review.starting
}

/// The open fix of `flow`: its newest fix record not done.
pub fn open_fix(flow: &FlowRecord) -> Option<&crate::session::saved::TicketRecord> {
    flow.tickets.iter().rev().find(|t| matches!(Item::parse(&t.id), Some(Item::Fix(_))) && t.state != TicketState::Done)
}

/// What the review screen's comments say, for the comments file: each on the first line of its
/// range in reading order, a range over several lines saying where it ends, a removed line
/// saying so.
pub fn comments_of(review: &Review) -> Vec<Comment> {
    let files = review.diff.files();
    review
        .comments
        .iter()
        .map(|c| {
            let range = ordered(c.range);
            let file = files.get(range.file).map(|f| f.path().to_owned()).unwrap_or_default();
            let mut text = c.text.clone();
            if range.start.side == Side::Old {
                text = t!("review.comment.old", text = text);
            }
            if range.end.line != range.start.line && range.end.side == range.start.side {
                text = t!("review.comment.to", line = range.end.line, text = text);
            }
            Comment { file, line: range.start.line, text }
        })
        .collect()
}

/// What Retry on a waiting flow does in Diagnose, Review or Retro (D26): retries the phase's
/// newest flow session, starts it when it never was (its start failed), or reads its Idle again
/// when that read is what failed ([`read_failed`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Retry {
    Session(String),
    Start(Role),
    Read(FlowHandoff),
}

/// Whether `flow` waits because a flow session's Idle could not be read from git: its wait is
/// the one [`Msg::ReadFailed`] set.
pub fn read_failed(flow: &FlowRecord) -> bool {
    flow.read_failed.is_some() && flow.read_failed == flow.waiting
}

/// Retry's target for `flow`, if it is in Diagnose, Review or Retro.
pub fn retry(flow: &FlowRecord) -> Option<Retry> {
    let role = phase_role(flow.phase)?;
    Some(match newest(flow, role) {
        Some(s) if read_failed(flow) && s.state == "idle" => {
            let key = (flow.project.clone(), flow.slug.clone());
            Retry::Read(FlowHandoff { key, session: s.id.clone(), role, how: How::Read })
        }
        Some(s) => Retry::Session(s.id.clone()),
        None => Retry::Start(role),
    })
}

/// What a flow in Diagnose, Review or Retro calls for after a restart or "Use new base": its
/// phase's session started (none yet), its Idle read once (it ended while devflow was closed or
/// the flow waited on the base), its failure made a wait, or nothing (the flow waits, or the
/// session runs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resume {
    Start(Role),
    Read(FlowHandoff),
    Wait(String),
    Nothing,
}

/// [`Resume`] for flow `key`.
pub fn resume(saved: &Saved, key: &Key) -> Resume {
    let Some(flow) = flow_of(saved, key) else { return Resume::Nothing };
    let Some(role) = phase_role(flow.phase) else { return Resume::Nothing };
    if flow.waiting.is_some() {
        return Resume::Nothing;
    }
    let Some(session) = newest(flow, role) else { return Resume::Start(role) };
    let state = match session.state.as_str() {
        "idle" => RunState::Idle,
        "failed" => RunState::Failed(String::new()),
        "interrupted" => RunState::Interrupted,
        _ => return Resume::Nothing,
    };
    match flow_handoff(saved, &session.id, &state) {
        Some(FlowHandoff { how: How::Now(reason), .. }) => Resume::Wait(reason),
        Some(handoff) => Resume::Read(handoff),
        None => Resume::Nothing,
    }
}

/// The fix records a closed devflow left running with no session (S11): their sessions are made
/// again. Taken before [`board::recover`] puts them back to ready, where nothing starts a fix.
pub fn orphan_fixes(flow: &FlowRecord) -> Vec<Item> {
    flow.tickets
        .iter()
        .filter(|t| t.state == TicketState::Running && !flow.sessions.iter().any(|s| s.ticket.as_deref() == Some(&t.id)))
        .filter_map(|t| Item::parse(&t.id).filter(|i| matches!(i, Item::Fix(_))))
        .collect()
}

/// Whether a fix merged since the review screen last looked: the diff is read again (code review
/// does not run again).
pub fn fix_merged(saved: &Saved, flows: &mut Flows, key: &Key) -> bool {
    let Some(flow) = flow_of(saved, key).filter(|f| f.phase == Phase::Review) else { return false };
    let done: BTreeSet<String> = flow
        .tickets
        .iter()
        .filter(|t| t.state == TicketState::Done && matches!(Item::parse(&t.id), Some(Item::Fix(_))))
        .map(|t| t.id.clone())
        .collect();
    let review = flows.reviews.entry(key.clone()).or_default();
    let new = done.iter().any(|id| !review.merged.contains(id));
    review.merged = done;
    new
}

// --- what the workers send ---

/// What a review worker sends.
#[derive(Clone, Debug)]
pub enum Msg {
    /// A flow session devflow made (code review, retro, diagnose, a replan's planning), before its
    /// prompt: on the record, in `phase`.
    Started {
        key: Key,
        record: SessionRecord,
        phase: Phase,
    },
    /// Diagnose's git went through: the base sha, the integration branch, `FLOW.md`'s log mark.
    DiagnoseBegun {
        key: Key,
        base_sha: String,
        integration: String,
        log: u32,
    },
    /// The diagnose session's Idle, read (a `Review` already wrote the Diagnose row done).
    Diagnosed {
        key: Key,
        session: String,
        outcome: DiagnoseOutcome,
    },
    /// The flow waits, for this reason (a start that failed, the base moved).
    Waiting {
        key: Key,
        reason: String,
    },
    /// `session`'s Idle could not be read from git (git's message): the flow waits, and Retry
    /// reads again.
    ReadFailed {
        key: Key,
        session: String,
        reason: String,
    },
    /// The diff, or git's message; `select` opens the Review tab (code review went Idle).
    Diff {
        key: Key,
        diff: Result<String, String>,
        select: bool,
    },
    /// The retro session's Idle: `FLOW.md` written (else the note).
    RetroDone {
        key: Key,
        note: Option<String>,
    },
    /// What the flow's end removed and kept.
    Cleaned {
        key: Key,
        cleanup: Cleanup,
    },
    /// The base branch's sha now, for "Use new base".
    NewBase {
        key: Key,
        sha: String,
    },
    /// The server refused the first prompt of `session`, which devflow just made: a Retry gives
    /// it its role prompt.
    Unprompted {
        key: Key,
        session: String,
    },
    /// A fix's comments file is written: the comments sent leave the screen.
    CommentsSent {
        key: Key,
    },
    /// A fix whose comments file is gone (devflow quit before writing it): its round is undone.
    FixLost {
        key: Key,
        item: String,
    },
    Error {
        key: Key,
        message: String,
    },
    /// A start worker is done.
    Finished {
        key: Key,
    },
}

impl Msg {
    /// The flow it is about.
    pub fn key(&self) -> &Key {
        match self {
            Msg::Started { key, .. }
            | Msg::DiagnoseBegun { key, .. }
            | Msg::Diagnosed { key, .. }
            | Msg::Waiting { key, .. }
            | Msg::ReadFailed { key, .. }
            | Msg::Diff { key, .. }
            | Msg::RetroDone { key, .. }
            | Msg::Cleaned { key, .. }
            | Msg::NewBase { key, .. }
            | Msg::Unprompted { key, .. }
            | Msg::CommentsSent { key }
            | Msg::FixLost { key, .. }
            | Msg::Error { key, .. }
            | Msg::Finished { key } => key,
        }
    }
}

/// What the live side does after [`apply`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// `flows.json` changed.
    pub save: bool,
    /// Start the code-review session (diagnose committed its fix).
    pub code_review: bool,
    /// Go on from where the flow is ([`resume`]): the base was re-recorded.
    pub resume: bool,
    /// Clean up at the flow's end ([`End`]).
    pub cleanup: Option<End>,
    /// Read the diff again.
    pub load: bool,
    /// Diagnose found this design change: start the planning session ([`may_replan`]).
    pub replan: Option<String>,
}

/// What the flow's end cleans up (D24): no worktree an agent works in is removed (S10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct End {
    /// The done items none of whose sessions runs or waits: removed where that is safe.
    pub items: Vec<Item>,
    /// The done items a session still works in: kept, and said so.
    pub busy: Vec<String>,
    /// The folders the flow's active sessions work in: the integration worktree is kept if one
    /// of them is it.
    pub active_dirs: Vec<std::path::PathBuf>,
}

fn end_of(flow: &FlowRecord) -> End {
    let items = super::build::cleanable(flow);
    let ids: BTreeSet<String> = items.iter().map(|i| i.id()).collect();
    let busy = flow.tickets.iter().filter(|t| t.state == TicketState::Done && !ids.contains(&t.id)).map(|t| t.id.clone()).collect();
    let active_dirs = flow.sessions.iter().filter(|s| active(&s.state)).map(|s| s.dir.clone()).collect();
    End { items, busy, active_dirs }
}

/// A flow session devflow just made: on the record (counted as running from now, so no merge
/// runs beside a code review), shown, the flow in `phase`.
fn started(sessions: &mut Sessions, flows: &mut Flows, key: &Key, mut record: SessionRecord, phase: Phase) -> bool {
    let Some(flow) = flow_of_mut(&mut sessions.saved, key) else { return false };
    record.state = RunState::Working.key().to_owned();
    let (id, role) = (record.id.clone(), record.role);
    flow.phase = phase;
    flow.waiting = None;
    flow.sessions.push(record);
    let mut ui = SessionUi::new(&id, role, &super::apply::label(&key.1, role));
    ui.state = RunState::Working;
    sessions.add(ui);
    if flows.screen == Screen::Flow(key.clone()) {
        sessions.open = Some(id);
    }
    true
}

/// The comments of `review` on the new `files`' diff: each moved to its file's new index, by path;
/// one whose file is gone is dropped. The draft closes.
fn remap(review: &mut Review, files: Vec<sleipnir_editor::diff::FileDiff>) {
    let old: Vec<String> = review.diff.files().iter().map(|f| f.path().to_owned()).collect();
    let index: BTreeMap<String, usize> = files.iter().enumerate().map(|(i, f)| (f.path().to_owned(), i)).collect();
    let mut kept = Comments::new();
    for c in review.comments.iter() {
        if let Some(&file) = old.get(c.range.file).and_then(|p| index.get(p)) {
            kept.add(LineRange { file, ..c.range }, &c.text);
        }
    }
    review.comments = kept;
    review.diff.set_files(files);
    review.sync();
}

/// Takes `msg` in.
pub fn apply(sessions: &mut Sessions, flows: &mut Flows, msg: Msg) -> Outcome {
    let mut out = Outcome::default();
    match msg {
        Msg::Started { key, record, phase } => out.save = started(sessions, flows, &key, record, phase),
        Msg::DiagnoseBegun { key, base_sha, integration, log } => {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                if flow.base_sha.is_empty() {
                    flow.base_sha = base_sha;
                }
                flow.integration_branch = Some(integration);
                flow.diagnose_log = log;
                flow.phase = Phase::Diagnose;
                out.save = true;
            }
        }
        Msg::Diagnosed { key, session, outcome } => {
            let Some(flow) = flow_of_mut(&mut sessions.saved, &key) else { return out };
            let current = newest(flow, Role::Diagnose).is_some_and(|s| s.id == session);
            if flow.phase != Phase::Diagnose || flow.waiting.is_some() || !current {
                return out;
            }
            match outcome {
                DiagnoseOutcome::Review => {
                    flow.phase = Phase::Review;
                    out.code_review = true;
                }
                DiagnoseOutcome::Waiting(reason) => flow.waiting = Some(reason),
                // The live side starts the planning session, behind `may_replan`.
                DiagnoseOutcome::Replan(diagnosis) => {
                    out.replan = Some(diagnosis);
                    return out;
                }
            }
            out.save = true;
        }
        Msg::Waiting { key, reason } => {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                flow.waiting = Some(reason);
                out.save = true;
            }
        }
        Msg::ReadFailed { key, session, reason } => {
            let Some(flow) = flow_of_mut(&mut sessions.saved, &key) else { return out };
            let review = flows.reviews.entry(key).or_default();
            let role = flow.sessions.iter().find(|s| s.id == session).map(|s| s.role);
            if role == Some(Role::CodeReview) && review.load == Load::Loading {
                review.load = Load::Failed(reason.clone());
                out.load = std::mem::take(&mut review.reload);
            }
            let current = phase_role(flow.phase).and_then(|r| newest(flow, r)).is_some_and(|s| s.id == session);
            if current && flow.waiting.is_none() {
                flow.waiting = Some(reason.clone());
                flow.read_failed = Some(reason);
                out.save = true;
            }
        }
        Msg::Diff { key, diff, select } => {
            let review = flows.reviews.entry(key.clone()).or_default();
            match diff {
                Ok(text) => {
                    remap(review, parse_patch(&text));
                    review.load = Load::Loaded;
                }
                Err(message) => review.load = Load::Failed(message),
            }
            out.load = std::mem::take(&mut review.reload);
            if select && flows.screen == Screen::Flow(key) {
                flows.tab = Tab::Review;
            }
        }
        Msg::RetroDone { key, note } => {
            flows.reviews.entry(key.clone()).or_default().error = note;
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key).filter(|f| f.phase == Phase::Retro) {
                flow.phase = Phase::Done;
                flow.waiting = None;
                out.cleanup = Some(end_of(flow));
                out.save = true;
            }
        }
        Msg::Cleaned { key, cleanup } => flows.reviews.entry(key).or_default().cleanup = Some(cleanup),
        Msg::NewBase { key, sha } => {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                board::use_new_base(flow, &sha);
                out.save = true;
                out.resume = true;
            }
        }
        Msg::Unprompted { key, session } => {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key)
                && !flow.unprompted.contains(&session)
            {
                flow.unprompted.push(session);
                out.save = true;
            }
        }
        Msg::CommentsSent { key } => {
            let review = flows.reviews.entry(key).or_default();
            for id in std::mem::take(&mut review.sending) {
                review.comments.remove(&id);
            }
            review.sync();
        }
        Msg::FixLost { key, item } => {
            if let Some(flow) = flow_of_mut(&mut sessions.saved, &key) {
                flow.tickets.retain(|t| t.id != item);
                if Item::parse(&item) == Some(decide::fix_item(flow.fix_round)) {
                    flow.fix_round = flow.fix_round.saturating_sub(1);
                }
                out.save = true;
            }
            flows.reviews.entry(key).or_default().error = Some(t!("review.fix.lost").to_owned());
        }
        Msg::Error { key, message } => flows.reviews.entry(key).or_default().error = Some(message),
        Msg::Finished { key } => flows.reviews.entry(key).or_default().starting = false,
    }
    out
}
