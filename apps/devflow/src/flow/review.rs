//! Review, retro and the bug route's decisions (S11), all pure: nothing here reads a file, runs
//! `git` or talks to the server. The callers gather the facts (git's from
//! [`worktrees`](super::worktrees), `FLOW.md` through [`store`](super::store)) and apply what
//! these functions say; the writes are in [`review_files`](super::review_files).
//!
//! A review round's fix is a board [`Item`]: a ticket record with id `fix` (round 1) or
//! `fix-<n>`, so it holds a slot of the cap, hands off at Idle like an implementer
//! ([`board::branch_idle`]), fails and retries like a ticket, and merges through S10's queue.

use super::board::{self, BranchFacts, Item};
use super::doc::FlowDoc;
use crate::session::saved::{ACTIVE, FlowRecord, TicketState};

pub use super::triage::flow_failure;

/// The board item of review round `round`'s fix (round 1 is `fix`, then `fix-2`, …).
pub fn fix_item(round: u32) -> Item {
    Item::Fix(round.max(1))
}

/// The comments file of round `round`, in the flow's folder: `review-comments.md`, then
/// `review-comments-<n>.md`.
pub fn comments_file(round: u32) -> String {
    if round <= 1 { "review-comments.md".to_owned() } else { format!("review-comments-{round}.md") }
}

/// A line comment from the review screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// The file's path in the repo, as the diff names it.
    pub file: String,
    pub line: u32,
    pub text: String,
}

/// The comments file's text: `- <file>:<line>: <text>` per comment, in the given order, each
/// on one line (a line break in a comment becomes a space), each ending in a newline.
pub fn comments_text(comments: &[Comment]) -> String {
    let one_line = |s: &str| s.replace("\r\n", " ").replace(['\n', '\r'], " ");
    comments.iter().map(|c| format!("- {}:{}: {}\n", one_line(&c.file), c.line, one_line(c.text.trim()))).collect()
}

/// Whether a record is a fix's.
fn is_fix(id: &str) -> bool {
    matches!(Item::parse(id), Some(Item::Fix(_)))
}

/// Whether "Run retro" is on: no fix is open, that is no fix record in any state but done
/// (running, waiting, failed, waiting to merge, or not started yet).
pub fn retro_enabled(flow: &FlowRecord) -> bool {
    !flow.tickets.iter().any(|t| is_fix(&t.id) && t.state != TicketState::Done)
}

/// "Send to fix session" on flow `at` of `flows` (every flow's record, since the cap is
/// shared): the next round's fix record, in Running so it holds its slot at once, and
/// `fix_round` bumped. Returns its item, whose session the caller starts. Refused, with why,
/// while a fix is open ([`retro_enabled`] is off), when the base branch moved, or when the cap
/// is full; nothing changes then.
pub fn start_fix(flows: &mut [FlowRecord], at: usize) -> Result<Item, String> {
    let free = board::free_slots(flows);
    let Some(flow) = flows.get_mut(at) else { return Err(crate::t!("review.fix.no_flow").to_owned()) };
    if !retro_enabled(flow) {
        return Err(crate::t!("review.fix.open").to_owned());
    }
    if flow.waiting.as_deref() == Some(board::base_moved_reason()) {
        return Err(crate::t!("board.hold.base_moved").to_owned());
    }
    if free == 0 {
        return Err(crate::t!("board.cap_full", cap = board::CAP));
    }
    flow.fix_round += 1;
    let item = fix_item(flow.fix_round);
    board::start_item(flow, item);
    Ok(item)
}

/// Why fix `id` of `flow` may not be closed with nothing to merge, or `Ok`: it is a fix, it waits
/// on "no commits" (its agent found nothing to change), and no session of it works or waits on
/// the user.
pub fn may_close_fix(flow: &FlowRecord, id: &str) -> Result<(), String> {
    let Some(fix) = flow.tickets.iter().find(|t| t.id == id && is_fix(&t.id)) else {
        return Err(crate::t!("review.close.not_fix").to_owned());
    };
    if fix.state != TicketState::Waiting || fix.reason.as_deref() != Some(crate::t!("board.reason.no_commits")) {
        return Err(crate::t!("review.close.not_empty").to_owned());
    }
    if flow.sessions.iter().any(|s| s.ticket.as_deref() == Some(id) && ACTIVE.contains(&s.state.as_str())) {
        return Err(crate::t!("review.close.active").to_owned());
    }
    Ok(())
}

/// "Close round" on fix `id` of `flow` ([`may_close_fix`]): the fix is done with nothing merged,
/// its reason saying so (in `flows.json`, a closed round is told from a merged one); the merge
/// queue never sees it and git is not touched, so "Run retro" and the next round open again.
/// Refused, with why, and nothing changes otherwise.
pub fn close_fix(flow: &mut FlowRecord, id: &str) -> Result<(), String> {
    may_close_fix(flow, id)?;
    board::apply(flow, id, board::Verdict { state: TicketState::Done, reason: Some(crate::t!("review.close.reason").to_owned()) });
    Ok(())
}

// --- the bug route ---

/// What the diagnose session's Idle reads: git's facts on the integration branch (see
/// [`Repo::diagnose_facts`](super::worktrees::Repo::diagnose_facts)) and `FLOW.md`'s
/// design-change line ([`design_change`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnoseFacts {
    /// The integration branch has commits since the recorded base sha.
    pub ahead: bool,
    /// The integration worktree has something uncommitted (untracked files count) or a merge
    /// begun.
    pub dirty: bool,
    /// The integration worktree has the integration branch checked out.
    pub on_branch: bool,
    /// The design change's reason, if diagnose logged one since it started.
    pub design_change: Option<String>,
}

/// What the diagnose session's Idle comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiagnoseOutcome {
    /// Commits and a clean worktree: the Diagnose row done, then code review.
    Review,
    /// The flow waits, with the reason.
    Waiting(String),
    /// A design change: a new planning session continues feature-flow at Grill with this
    /// diagnosis; the integration branch is kept.
    Replan(String),
}

/// The diagnose session's Idle. First match wins:
///
/// | facts | outcome |
/// | --- | --- |
/// | not on the integration branch | waiting (nothing is read there) |
/// | uncommitted changes | waiting, "uncommitted changes" |
/// | a design-change line | replan (it wins over "no commits", and over commits) |
/// | no commits | waiting, "no commits" |
/// | otherwise | review |
pub fn diagnose_idle(facts: &DiagnoseFacts) -> DiagnoseOutcome {
    if !facts.on_branch {
        return DiagnoseOutcome::Waiting(crate::t!("review.reason.off_branch").to_owned());
    }
    if facts.dirty {
        return DiagnoseOutcome::Waiting(crate::t!("board.reason.uncommitted").to_owned());
    }
    if let Some(reason) = &facts.design_change {
        return DiagnoseOutcome::Replan(reason.clone());
    }
    let verdict = board::branch_idle(BranchFacts { ahead: u32::from(facts.ahead), clean: true });
    match (verdict.state, verdict.reason) {
        (TicketState::Review, _) => DiagnoseOutcome::Review,
        (_, reason) => DiagnoseOutcome::Waiting(reason.unwrap_or_default()),
    }
}

/// The highest `## Log` number in `doc` (0 with none): recorded as
/// [`FlowRecord::diagnose_log`] when the diagnose session starts.
pub fn log_mark(doc: &FlowDoc) -> u32 {
    doc.log().iter().map(|e| e.number).max().unwrap_or(0)
}

/// The design change diagnose logged since it started: the first `## Log` entry numbered above
/// `since` labelled `diagnosis` whose text starts `design change:`; the text after that prefix,
/// trimmed.
pub fn design_change(doc: &FlowDoc, since: u32) -> Option<String> {
    const PREFIX: &str = "design change:";
    doc.log().into_iter().filter(|e| e.number > since && e.label.trim().eq_ignore_ascii_case("diagnosis")).find_map(|e| {
        let text = e.text.trim_start();
        let head = text.get(..PREFIX.len())?;
        head.eq_ignore_ascii_case(PREFIX).then(|| text[PREFIX.len()..].trim().to_owned())
    })
}
