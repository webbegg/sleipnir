//! What the workers tell the UI thread about flows (S7), and what the UI thread does with it:
//! a flow started or resumed, a hand-off decided, a folder scanned. Nothing here touches the
//! disk or the server; [`crate::live_sessions`] runs the workers and calls [`apply`].
//!
//! [`handoff`] is the gate every hand-off passes: it fires only from running (S5), for a flow's
//! own research or planning session that is still its current one.

use std::path::PathBuf;

use super::{Flows, Key, Screen, current, flow_of_mut};
use crate::config::Role;
use crate::flow::doc::FlowDoc;
use crate::flow::handoff::Entry;
use crate::flow::triage::{self, Kind, Next};
use crate::session::saved::{FlowRecord, Phase, Saved, SessionRecord};
use crate::session::{RunState, SessionUi, Sessions};

/// A flow with a new role session (S7): a flow just made, a resumed one that goes on in
/// planning, or the planning session a research hand-off starts.
#[derive(Clone, Debug)]
pub struct Started {
    pub key: Key,
    /// The request's kind, for a flow devflow made.
    pub kind: Option<Kind>,
    /// The branch the flow starts from; for a flow devflow does not know yet.
    pub base_branch: String,
    /// The phase the flow is in now.
    pub phase: Phase,
    pub session: SessionRecord,
    /// `FLOW.md`'s text as read.
    pub doc: Option<String>,
    /// The user asked for it (Start, Resume): show the flow. A hand-off's session only does when
    /// the flow is already on screen.
    pub focus: bool,
}

/// A resumed flow that starts no session: the board, Diagnose, or a flow to read only.
#[derive(Clone, Debug)]
pub struct Opened {
    pub key: Key,
    pub next: Next,
    pub base_branch: String,
    pub doc: Option<String>,
}

/// The field of the new-flow form a failure belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Project,
    Base,
    /// Nothing in particular: the form says it at its foot.
    Form,
}

/// What a hand-off worker read and decided for a research or planning session that went Idle
/// (S5, S7). It is only a proposal: the link applies it (as [`Msg::Decided`], or by starting the
/// planning session) only if, back on the UI thread, the session has not run again since and the
/// flow still runs in its phase.
#[derive(Clone, Debug)]
pub struct HandedOff {
    pub key: Key,
    pub session: String,
    pub kind: Option<Kind>,
    pub next: Next,
    pub doc: Option<String>,
}

/// What a flow worker sends.
#[derive(Clone, Debug)]
pub enum Msg {
    Started(Started),
    Opened(Opened),
    /// A hand-off's reading, for the link's check ([`HandedOff`]).
    HandedOff(HandedOff),
    /// A hand-off of `session` decided `next`, from the files it read.
    Decided {
        key: Key,
        session: String,
        next: Next,
        doc: Option<String>,
    },
    /// The flows in `project`.
    Scanned {
        project: PathBuf,
        entries: Vec<Entry>,
    },
    /// Making a flow failed.
    CreateFailed(Field, String),
    /// Resuming flow `Key` failed, for this reason.
    ResumeFailed(Key, String),
}

/// A flow's session label: `export-csv · planning`.
pub fn label(slug: &str, role: Role) -> String {
    format!("{slug} · {}", role.key())
}

/// Takes `msg` in. Whether `flows.json` changed.
pub fn apply(sessions: &mut Sessions, flows: &mut Flows, msg: Msg) -> bool {
    match msg {
        Msg::Started(started) => start(sessions, flows, started),
        Msg::Opened(opened) => open(sessions, flows, opened),
        Msg::Decided { key, session, next, doc } => decide(sessions, flows, &key, &session, &next, doc),
        // The link checks it first and applies what holds ([`crate::live_sessions`]).
        Msg::HandedOff(_) => false,
        Msg::Scanned { project, entries } => {
            flows.scanned.retain(|e| e.project != project);
            flows.scanned.extend(entries);
            flows.projects.insert(project);
            false
        }
        Msg::CreateFailed(field, message) => {
            flows.form.failed(field, message);
            false
        }
        Msg::ResumeFailed(key, message) => {
            flows.resuming.remove(&key);
            flows.resume_running.remove(&key);
            flows.error = Some(message);
            false
        }
    }
}

/// Keeps `doc` as the last `FLOW.md` of `key`.
fn keep_doc(flows: &mut Flows, key: &Key, doc: Option<String>) {
    if let Some(text) = doc {
        flows.docs.insert(key.clone(), FlowDoc::parse(&text));
    }
}

/// The record of `key`, made if devflow had none.
fn record_of<'a>(saved: &'a mut Saved, key: &Key, base_branch: &str) -> &'a mut FlowRecord {
    let at = match saved.flows.iter().position(|f| f.project == key.0 && f.slug == key.1) {
        Some(at) => at,
        None => {
            saved.flows.push(FlowRecord {
                project: key.0.clone(),
                slug: key.1.clone(),
                base_branch: base_branch.to_owned(),
                ..FlowRecord::default()
            });
            saved.flows.len() - 1
        }
    };
    &mut saved.flows[at]
}

fn start(sessions: &mut Sessions, flows: &mut Flows, started: Started) -> bool {
    let Started { key, kind, base_branch, phase, session, doc, focus } = started;
    flows.resuming.remove(&key);
    flows.resume_running.remove(&key);
    let (id, role) = (session.id.clone(), session.role);
    let record = record_of(&mut sessions.saved, &key, &base_branch);
    if kind.is_some() {
        record.kind = kind;
    }
    if record.base_branch.is_empty() {
        record.base_branch = base_branch;
    }
    record.phase = phase;
    record.waiting = None;
    record.sessions.push(session);
    sessions.add(SessionUi::new(&id, role, &label(&key.1, role)));
    keep_doc(flows, &key, doc);
    flows.projects.insert(key.0.clone());
    // The form that made it, and the list that resumed it, give way to its view.
    if focus || flows.screen == Screen::Flow(key.clone()) {
        if focus {
            flows.form.reset();
        }
        sessions.open = Some(id);
        flows.screen = Screen::Flow(key);
    }
    true
}

fn open(sessions: &mut Sessions, flows: &mut Flows, opened: Opened) -> bool {
    let Opened { key, next, base_branch, doc } = opened;
    flows.resuming.remove(&key);
    flows.resume_running.remove(&key);
    keep_doc(flows, &key, doc);
    let saves = !matches!(next, Next::ReadOnly | Next::Planning | Next::Waiting(_));
    if saves {
        triage::settle(record_of(&mut sessions.saved, &key, &base_branch), &next);
    }
    // The board (S10): the flow opens on it.
    if next == Next::Board {
        flows.boards.entry(key.clone()).or_default();
    }
    flows.open(sessions, key);
    saves
}

fn decide(sessions: &mut Sessions, flows: &mut Flows, key: &Key, session: &str, next: &Next, doc: Option<String>) -> bool {
    keep_doc(flows, key, doc);
    let Some(record) = flow_of_mut(&mut sessions.saved, key) else { return false };
    // Only what the flow still waits on counts: the user may have steered the session since.
    if !is_running(record, session) {
        return false;
    }
    triage::settle(record, next);
    if flows.screen == Screen::Flow(key.clone()) {
        sessions.open = Some(session.to_owned());
    }
    if *next == Next::Board {
        flows.board_for(key);
    }
    true
}

/// Whether `session` is the flow's current research or planning session and the flow is running
/// (not waiting) in the phase that session works in.
fn is_running(record: &FlowRecord, session: &str) -> bool {
    let Some(current) = current(record).filter(|c| c.id == session) else { return false };
    let phase_ok = match current.role {
        Role::Research => record.phase == Phase::Research,
        // A paused flow whose planning session was steered runs again.
        Role::Planning => matches!(record.phase, Phase::Planning | Phase::Paused),
        _ => false,
    };
    phase_ok && record.waiting.is_none()
}

/// How a hand-off goes about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// Decided from the state alone: a failure or an interruption waits with its reason.
    Now(Next),
    /// The session is Idle: read the files at this moment and decide ([`crate::flow::handoff::decide`]).
    Read,
}

/// A hand-off to carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    pub key: Key,
    pub role: Role,
    pub kind: Option<Kind>,
    pub how: How,
}

/// The sessions whose hand-off a restart may have lost (S5, S7): a flow in research or planning
/// that does not wait, whose current session ended (saved Idle, Failed or Interrupted) while
/// nothing recorded what came of it, because the app quit before the hand-off was applied. Each
/// is handed off again, from its files read now, through [`handoff`]'s gate; once it is decided
/// the flow waits or moves on, so it does not fire a second time.
///
/// A session saved busy is not one: the restore rule interrupted it and made its flow wait.
pub fn unfired(saved: &Saved) -> Vec<(String, RunState)> {
    saved
        .flows
        .iter()
        .filter(|f| matches!(f.phase, Phase::Research | Phase::Planning) && f.waiting.is_none())
        .filter_map(|f| current(f))
        .filter_map(|s| match s.state.as_str() {
            "idle" => Some((s.id.clone(), RunState::Idle)),
            "failed" => Some((s.id.clone(), RunState::Failed(String::new()))),
            "interrupted" => Some((s.id.clone(), RunState::Interrupted)),
            _ => None,
        })
        .collect()
}

/// The hand-off `session`'s new `state` calls for, if any (S5, S7): only an end counts (Idle,
/// Failed, Interrupted), only for a flow's own research or planning session that is still its
/// current one, and only while the flow is running, so a flow that already waits on you is not
/// moved on by a stray end.
pub fn handoff(saved: &Saved, session: &str, state: &RunState) -> Option<Handoff> {
    let flow = saved.flows.iter().find(|f| f.sessions.iter().any(|s| s.id == session))?;
    if !is_running(flow, session) {
        return None;
    }
    let role = current(flow)?.role;
    let how = match state {
        RunState::Idle => How::Read,
        RunState::Failed(_) | RunState::Interrupted => How::Now(triage::research_idle(state, false)?),
        _ => return None,
    };
    Some(Handoff { key: (flow.project.clone(), flow.slug.clone()), role, kind: flow.kind, how })
}
