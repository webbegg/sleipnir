//! What devflow does with its role sessions on the server (S5, D26): tells a run the user started
//! from one the server resumed after a shutdown, puts a waiting ticket or flow back to running,
//! retries a session, and rebuilds the run state after the event stream reconnected.
//!
//! Every call on the [`Client`] blocks: run these on a worker.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use serde_json::Value;

use super::prompt::CONTINUE;
use super::run_state::{Ended, RunState, Snapshot, Tracker};
use super::saved::{FlowRecord, TicketState};
use crate::client::{Client, Error};

/// The sessions restore interrupted (S5). A `session.execution.started` on one of them is the
/// server resuming its old run, unless devflow has sent it a prompt since (a Composer steer or a
/// Retry): then it is the user's.
#[derive(Clone, Debug, Default)]
pub struct Resumes {
    restored: HashSet<String>,
}

impl Resumes {
    pub fn new() -> Resumes {
        Resumes::default()
    }

    /// Records the sessions restore interrupted.
    pub fn restored<'a>(&mut self, sessions: impl IntoIterator<Item = &'a str>) {
        self.restored.extend(sessions.into_iter().map(str::to_owned));
    }

    /// Devflow sent `session` a prompt: its next run is the user's.
    pub fn prompted(&mut self, session: &str) {
        self.restored.remove(session);
    }

    /// Whether a run that just started on `session` is the server resuming one a shutdown
    /// stopped, to interrupt again (and change no state).
    pub fn is_resume(&self, session: &str) -> bool {
        self.restored.contains(session)
    }
}

/// The Composer's steer (S5): sends `text` to `session` on its role's `model`, and marks its next
/// run as the user's.
pub fn steer(client: &Client, resumes: &mut Resumes, session: &str, model: &str, text: &str) -> Result<(), Error> {
    resumes.prompted(session);
    client.prompt(session, model, text)
}

/// The Composer's Stop (S5): interrupts `session`'s run.
pub fn stop(client: &Client, session: &str) -> Result<(), Error> {
    client.interrupt(session)
}

/// The dock's Submit (S8): sends `answer` to form `form` of `session`. A reply the server refuses
/// is the message to show (`Err`), which opens the dock on the question it names.
pub fn answer_form(client: &Client, session: &str, form: &str, answer: &Value) -> Result<(), String> {
    client.reply_form(session, form, answer).map_err(|e| super::form::refusal(&e))
}

/// The dock's (or the card's) Dismiss (S8): turns form `form` of `session` down.
pub fn dismiss_form(client: &Client, session: &str, form: &str) -> Result<(), String> {
    client.dismiss_form(session, form).map_err(|e| super::form::refusal(&e))
}

/// A user's run started on `session` (S5): its ticket, if waiting or failed, goes back to
/// running; its flow, if waiting, goes on with its phase. Returns whether anything changed.
/// A session that never got its role prompt has had one now (it runs).
pub fn back_to_running(flow: &mut FlowRecord, session: &str) -> bool {
    let Some(ticket) = flow.sessions.iter().find(|s| s.id == session).map(|s| s.ticket.clone()) else { return false };
    let before = flow.unprompted.len();
    flow.unprompted.retain(|s| s != session);
    let prompted = flow.unprompted.len() != before;
    let resumed = match ticket {
        Some(ticket) => match flow.tickets.iter_mut().find(|t| t.id == ticket) {
            Some(t) if matches!(t.state, TicketState::Waiting | TicketState::Failed) => {
                t.state = TicketState::Running;
                t.reason = None;
                true
            }
            _ => false,
        },
        None => flow.waiting.take().is_some(),
    };
    prompted || resumed
}

/// How a Retry went (D26).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Retried {
    /// The session was prompted again (after an interrupt, if it was running).
    Again { interrupted: bool },
    /// The session was gone: this new one replaces it.
    New(String),
}

/// Retry (D26) on role session `session`: if the server still has it, interrupts it if it runs,
/// then prompts it [`CONTINUE`] on `model` (the role's model from the settings now, so a changed
/// model takes effect), keeping its context; or `role_prompt` if it never got it (`unprompted`:
/// its first prompt was refused). If it is gone, starts a new session in `dir` with
/// `role_prompt` on `model`.
pub fn retry(
    client: &Client,
    session: &str,
    model: &str,
    dir: &Path,
    role_prompt: &str,
    unprompted: bool,
    on_new: impl FnOnce(&str),
) -> Result<Retried, Error> {
    retry_with(client, session, model, dir, role_prompt, if unprompted { role_prompt } else { CONTINUE }, on_new)
}

/// [`retry`], prompting a session the server still has with `again` (its role prompt if it never
/// got it, [`CONTINUE`], or what its worktree left: [`super::prompt::leftovers_prompt`]).
pub fn retry_with(
    client: &Client,
    session: &str,
    model: &str,
    dir: &Path,
    role_prompt: &str,
    again: &str,
    on_new: impl FnOnce(&str),
) -> Result<Retried, Error> {
    if client.session_exists(session)? {
        let interrupted = client.active()?.iter().any(|s| s == session);
        if interrupted {
            client.interrupt(session)?;
        }
        client.prompt(session, model, again)?;
        return Ok(Retried::Again { interrupted });
    }
    let new = client.create_session(dir)?;
    // Before the prompt: the new run's events must find the session in its old one's place.
    on_new(&new);
    client.prompt(&new, model, role_prompt)?;
    Ok(Retried::New(new))
}

/// After the event stream reconnects (S5): rebuilds every tracked session's state from the
/// server instead of trusting what the events left: which sessions run, their open permission
/// requests and forms (and their sub-sessions'), and the subagent jobs. A session that stopped
/// in the gap gets its end from its newest message. Returns the sessions whose state changed.
pub fn resync(client: &Client, tracker: &mut Tracker, since_ms: u64) -> Result<Vec<(String, RunState)>, Error> {
    let snapshots = snapshots(client, &roots(tracker), since_ms)?;
    Ok(apply_snapshots(tracker, snapshots))
}

/// Every tracked root session with its known sub-sessions: what [`snapshots`] reads.
pub fn roots(tracker: &Tracker) -> Vec<(String, Vec<String>)> {
    tracker.sessions().map(|root| (root.to_owned(), tracker.children(root))).collect()
}

/// Takes what [`snapshots`] read into `tracker`. Returns the sessions whose state changed.
pub fn apply_snapshots(tracker: &mut Tracker, snapshots: Vec<(String, Snapshot)>) -> Vec<(String, RunState)> {
    let mut changed = Vec::new();
    for (root, snapshot) in snapshots {
        let old = tracker.state(&root);
        tracker.restore_snapshot(&root, snapshot);
        if let Some(new) = tracker.state(&root).filter(|n| Some(n) != old.as_ref()) {
            changed.push((root, new));
        }
    }
    changed
}

/// The server's reads after a reconnect, for each of `roots` (a root and its sub-sessions):
/// blocking, for a worker; [`apply_snapshots`] takes them in on the UI thread.
///
/// A subagent job counts only if its child session is known to the tracker, or it started at
/// `since_ms` or later (Unix ms: when devflow last heard from a server): the server still lists
/// jobs of earlier runs and earlier servers, some as `running`, which are not this run's.
pub fn snapshots(client: &Client, roots: &[(String, Vec<String>)], since_ms: u64) -> Result<Vec<(String, Snapshot)>, Error> {
    let active: BTreeSet<String> = client.active()?.into_iter().collect();
    let jobs = client.jobs()?;
    let mut out = Vec::new();
    for (root, children) in roots {
        let root = root.clone();
        let mut snapshot = Snapshot { running: active.contains(&root), ..Snapshot::default() };
        for session in std::iter::once(root.clone()).chain(children.iter().cloned()) {
            for request in client.permissions(&session)? {
                if let Some(id) = request["id"].as_str() {
                    snapshot.approvals.push((session.clone(), id.to_owned()));
                    snapshot.asked.push(request.clone());
                }
            }
            for form in client.forms(&session)? {
                if let Some(id) = form["id"].as_str() {
                    snapshot.answers.push((session.clone(), id.to_owned()));
                    snapshot.forms.push(form.clone());
                }
            }
        }
        let ours = |j: &&Value| {
            let known = j["childSessionID"].as_str().is_some_and(|c| children.iter().any(|k| k == c));
            known || j["time"]["started"].as_u64().is_some_and(|t| t >= since_ms)
        };
        for job in jobs.iter().filter(|j| j["kind"] == "subagent" && j["sessionID"] == root.as_str()).filter(ours) {
            if let (Some(id), Some(status)) = (job["id"].as_str(), job["status"].as_str()) {
                snapshot.jobs.push((id.to_owned(), status.to_owned(), job["childSessionID"].as_str().map(str::to_owned)));
            }
        }
        if !snapshot.running {
            snapshot.ended = client.recent_messages(&root, RECENT)?.iter().find_map(run_end);
        }
        out.push((root, snapshot));
    }
    Ok(out)
}

/// How many of the newest messages a resync reads (S5).
const RECENT: u32 = 20;

/// How a run ended, if `message` is the `idle` message that closes it (as recorded with opencode
/// 2.4.3: `{"type": "idle", "outcome": "succeeded" | "failed" | "interrupted", "error"?}`).
pub fn run_end(message: &Value) -> Option<Ended> {
    if message["type"] != "idle" {
        return None;
    }
    Some(match message["outcome"].as_str() {
        Some("failed") => {
            let error = &message["error"];
            Ended::Failed(error["message"].as_str().or(error["type"].as_str()).unwrap_or("the run failed").to_owned())
        }
        Some("interrupted") => Ended::Interrupted,
        _ => Ended::Succeeded,
    })
}
