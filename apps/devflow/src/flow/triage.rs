//! Triage (S7), the pure side: the slug, what to do when a research or planning session ends or
//! a flow is resumed, and the route label. Nothing here reads a file or talks to the server: the
//! callers read `FLOW.md` and `research.md` at the moment of the hand-off (S5) and pass what
//! they found.
//!
//! The decisions are [`Next`]s. Devflow builds the research and planning hand-offs and Resume
//! from them; the board (S10) and Diagnose (S11) are wired by the tasks that build those, and
//! until then the flow view shows them as "Ready to build" and "Ready to diagnose".

use std::fmt;

use serde::{Deserialize, Serialize};

use super::doc::{FlowDoc, RouteRow, Status};
use crate::session::RunState;
use crate::session::saved::{FlowRecord, Phase};

/// The reason a flow waits when its research session ended without `research.md`.
pub const RESEARCH_MISSING: &str = "research.md missing";

/// The reason a flow waits when its planning session ended before Tickets were done.
pub const PLANNING_STOPPED: &str = "planning stopped before Tickets";

/// The reason a flow waits when its session was interrupted.
pub const INTERRUPTED: &str = "interrupted";

/// The longest a slug is.
pub const SLUG_MAX: usize = 40;

/// What the user asked for; the research and planning prompts open with it, and feature-flow
/// still decides the route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Feature,
    Bug,
    Goal,
}

impl Kind {
    /// The form's choices, in order.
    pub const ALL: [Kind; 3] = [Kind::Feature, Kind::Bug, Kind::Goal];

    /// The word the prompts and `flows.json` use.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Feature => "feature",
            Kind::Bug => "bug",
            Kind::Goal => "goal",
        }
    }

    /// The kind `text` names.
    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == text)
    }
}

/// The slug of `title`: lowercased ASCII letters and digits, every other run of characters one
/// `-`, none at either end, cut to at most [`SLUG_MAX`] characters at the last `-` within them
/// (a hard cut for one long word), and `flow` when nothing is left.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c.to_ascii_lowercase());
        } else {
            gap = true;
        }
    }
    if out.len() > SLUG_MAX {
        // Only ASCII is left, so a byte is a character.
        let head = &out[..SLUG_MAX];
        let cut = if out.as_bytes()[SLUG_MAX] == b'-' { SLUG_MAX } else { head.rfind('-').unwrap_or(SLUG_MAX) };
        out.truncate(cut);
    }
    let out = out.trim_matches('-');
    if out.is_empty() { "flow".to_owned() } else { out.to_owned() }
}

/// `slug`, or `slug-2`, `slug-3`, … : the first one `taken` does not name. Nothing is ever
/// overwritten.
pub fn unique(slug: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(slug) {
        return slug.to_owned();
    }
    (2u32..).map(|n| format!("{slug}-{n}")).find(|candidate| !taken(candidate)).unwrap_or_else(|| slug.to_owned())
}

/// What a flow does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// A planning session runs feature-flow `resume <slug>`.
    Planning,
    /// Tickets are done: the board (S10), with Start build.
    Board,
    /// The bug route is approved: the diagnose session (S11).
    Diagnose,
    /// The route needs Map or Prototype: "Paused: needs `<phase>`", to continue in a plain session.
    Paused(&'static str),
    /// Waiting on the user, for this reason, with Retry.
    Waiting(String),
    /// A flow devflow cannot go on with: continue in a plain session.
    ReadOnly,
}

impl fmt::Display for Next {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Next::Planning => f.write_str("planning"),
            Next::Board => f.write_str("board"),
            Next::Diagnose => f.write_str("diagnose"),
            Next::Paused(phase) => write!(f, "paused: needs {phase}"),
            Next::Waiting(reason) => write!(f, "waiting: {reason}"),
            Next::ReadOnly => f.write_str("read-only"),
        }
    }
}

/// How a failed run is worded as a wait.
fn failure(message: &str) -> String {
    if message.trim().is_empty() { "failed".to_owned() } else { message.to_owned() }
}

/// What the end of a role session of a flow says, when it is not a hand-off of its own: a run
/// that failed or was interrupted never moves the flow on (D23).
fn ended(state: &RunState) -> Option<Next> {
    flow_failure(state).map(Next::Waiting)
}

/// D23 for a flow's own session (research, planning, diagnose, code review, retro): the reason
/// its flow waits when the session failed (the error's message, or "failed") or was
/// interrupted ("interrupted"); `None` for any other state.
pub fn flow_failure(state: &RunState) -> Option<String> {
    match state {
        RunState::Failed(message) => Some(failure(message)),
        RunState::Interrupted => Some(INTERRUPTED.to_owned()),
        _ => None,
    }
}

/// The research session's hand-off: Idle with `research.md` goes on to planning; Idle without it
/// waits on the user; a failure or an interruption waits with its reason. `None` while the
/// session has not ended.
pub fn research_idle(state: &RunState, research_md: bool) -> Option<Next> {
    match state {
        RunState::Idle if research_md => Some(Next::Planning),
        RunState::Idle => Some(Next::Waiting(RESEARCH_MISSING.to_owned())),
        other => ended(other),
    }
}

/// The planning session's hand-off, from `FLOW.md` read at the moment it went Idle. First match
/// wins:
///
/// - the Tickets row (8) `done`: the board;
/// - `Status: approved` with the Diagnose row (2) `run` and not started: Diagnose;
/// - the Map (3) or Prototype (6) row `run` and not done: paused;
/// - otherwise the session stopped early: waiting.
pub fn planning_idle(doc: &FlowDoc) -> Next {
    let runs = |n| doc.row(n).is_some_and(|r| r.decision.trim().eq_ignore_ascii_case("run"));
    let state = |n| doc.row(n).map(|r| r.state.trim().to_ascii_lowercase()).unwrap_or_default();
    if state(8) == "done" {
        return Next::Board;
    }
    if doc.status() == Some(Status::Approved) && runs(2) && matches!(state(2).as_str(), "" | "pending") {
        return Next::Diagnose;
    }
    for (n, phase) in [(3, "Map"), (6, "Prototype")] {
        if runs(n) && state(n) != "done" {
            return Next::Paused(phase);
        }
    }
    Next::Waiting(PLANNING_STOPPED.to_owned())
}

/// The planning session's hand-off for any end: [`planning_idle`] once it is Idle, a wait with
/// the reason when it failed or was interrupted, `None` while it has not ended.
pub fn planning_end(state: &RunState, doc: &FlowDoc) -> Option<Next> {
    match state {
        RunState::Idle => Some(planning_idle(doc)),
        other => ended(other),
    }
}

/// What to do with a flow devflow does not know (started or advanced in a plain session),
/// from its `FLOW.md`; `has_devflow_refs` says the repo has `devflow/<slug>/*` branches.
///
/// - `Status: done`: read-only;
/// - Tickets (8) not done under routing or approved: a planning session told to resume;
/// - Tickets done and Build (9) not started: the board;
/// - Build started or done: the board if devflow made the branches, else read-only;
/// - anything else (in progress without Tickets, no readable Status): read-only.
pub fn resume(doc: &FlowDoc, has_devflow_refs: bool) -> Next {
    let state = |n| doc.row(n).map(|r| r.state.trim().to_ascii_lowercase()).unwrap_or_default();
    match doc.status() {
        Some(Status::Done) | None => Next::ReadOnly,
        Some(Status::Routing | Status::Approved) if state(8) != "done" => Next::Planning,
        Some(_) if state(8) != "done" => Next::ReadOnly,
        Some(_) if matches!(state(9).as_str(), "" | "pending") => Next::Board,
        Some(_) if has_devflow_refs => Next::Board,
        Some(_) => Next::ReadOnly,
    }
}

/// Puts `next` on the flow's record: its phase and its wait. A planning start, the board and
/// Diagnose are phases, "Paused" is one too (which phase it needs is read from `FLOW.md`), and a
/// wait keeps the phase and holds its reason.
pub fn settle(flow: &mut FlowRecord, next: &Next) {
    let phase = match next {
        Next::Waiting(reason) => {
            flow.waiting = Some(reason.clone());
            return;
        }
        Next::Planning => Phase::Planning,
        Next::Board => Phase::Build,
        Next::Diagnose => Phase::Diagnose,
        Next::Paused(_) => Phase::Paused,
        Next::ReadOnly => return,
    };
    flow.phase = phase;
    flow.waiting = None;
}

/// How the route reads at a glance, so a skipped Grill is visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Bug,
    Foggy,
    Gaps,
    Clear,
}

impl Label {
    pub fn as_str(self) -> &'static str {
        match self {
            Label::Bug => "bug",
            Label::Foggy => "foggy",
            Label::Gaps => "gaps",
            Label::Clear => "clear",
        }
    }
}

/// The label of a route, from its rows whose Decision is `run`. First match wins: Diagnose (2)
/// is `bug`; Map (3) or Prototype (6) `foggy`; Grill (5) `gaps`; otherwise `clear`. Intake (1),
/// Research (4) and PR (10) leave it unchanged.
pub fn route_label(rows: &[RouteRow]) -> Label {
    let runs = |n| rows.iter().any(|r| r.number == n && r.decision.trim().eq_ignore_ascii_case("run"));
    if runs(2) {
        Label::Bug
    } else if runs(3) || runs(6) {
        Label::Foggy
    } else if runs(5) {
        Label::Gaps
    } else {
        Label::Clear
    }
}

/// Whether a form that arrives now is the route approval: `FLOW.md` says `Status: routing` and
/// its Route table has rows. (A form while `approved`, or before any row, is a grill round.)
pub fn is_route_approval(doc: &FlowDoc) -> bool {
    doc.status() == Some(Status::Routing) && !doc.route().is_empty()
}
