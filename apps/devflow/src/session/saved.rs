//! `<app_dir>/flows.json` (S5): what devflow knows of its flows and their sessions, so it can
//! pick them up after a restart. The sessions themselves live on the server; this file holds
//! their roles, folders and last run state, and each flow's phase and tickets.
//!
//! [`restore`] applies S5's rule for runs a shutdown stopped: a session saved busy (Working,
//! Thinking, Retrying, WaitingSubagents, WaitingUser) becomes Interrupted, with D23's outcome on
//! its ticket or flow, and its id is returned so devflow interrupts it on the server.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Role;
use crate::flow::triage::Kind;

/// The file's name in the app's data folder.
pub const FILE: &str = "flows.json";

/// The file's format; another one is not read.
pub const FORMAT: u32 = 1;

/// The reason a restored busy session gives its ticket or flow.
pub const INTERRUPTED: &str = "interrupted";

/// The whole file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Saved {
    pub format: u32,
    pub flows: Vec<FlowRecord>,
}

/// A flow's phase (S5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    #[default]
    Research,
    Planning,
    Paused,
    Build,
    Diagnose,
    Review,
    Retro,
    Done,
}

/// A ticket's state (S10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TicketState {
    #[default]
    Blocked,
    Ready,
    Running,
    Review,
    Waiting,
    Failed,
    Done,
}

/// One flow.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlowRecord {
    /// The target repo's folder.
    pub project: PathBuf,
    pub slug: String,
    /// What the request was (S7), for the prompts a Retry rebuilds; `None` for a flow devflow
    /// did not start. Not written when `None`, so a build without the field still reads the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    pub base_branch: String,
    /// The base branch's sha devflow recorded (Start build or Diagnose; empty before).
    pub base_sha: String,
    /// `devflow/<slug>/integration`, once made.
    pub integration_branch: Option<String>,
    pub phase: Phase,
    /// The review round's fix number (S11): 0 before the first fix.
    pub fix_round: u32,
    /// Why the flow waits, if it does.
    pub waiting: Option<String>,
    pub tickets: Vec<TicketRecord>,
    pub sessions: Vec<SessionRecord>,
    /// The ticket ids in review, in the order they arrived: the merge queue (S10). Not written
    /// when empty, so a build without the field still reads the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merge_queue: Vec<String>,
    /// Set when a merger left the integration worktree unmerged or dirty: the queue merges
    /// nothing until that worktree is clean (S10). Not written when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub merge_paused: bool,
    /// The highest `## Log` number in `FLOW.md` when the diagnose session started (S11): only a
    /// design-change line numbered above it counts. Not written when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub diagnose_log: u32,
    /// The sessions devflow made whose first role prompt the server refused (S11, D26): a Retry
    /// gives them their role prompt, not "Continue". Not written when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unprompted: Vec<String>,
    /// The wait a flow session's Idle hand-off set when it could not read git (S11): while
    /// `waiting` is this same reason, Retry reads again and prompts no agent. Not written when
    /// `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_failed: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// One ticket.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TicketRecord {
    /// `t01`, from `issues/01-*.md`.
    pub id: String,
    pub state: TicketState,
    /// Why it waits or failed.
    pub reason: Option<String>,
}

/// One role session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionRecord {
    /// The server's session id.
    pub id: String,
    #[serde(with = "role_key")]
    pub role: Role,
    /// The folder it works in: the project, or a worktree.
    pub dir: PathBuf,
    /// The ticket it works for (implementer, merger, fix); `None` for a flow's own session.
    pub ticket: Option<String>,
    /// Its last run state, as [`RunState::key`](super::RunState::key) names it.
    pub state: String,
}

/// The saved states that mean a run was going (S5's list).
pub const ACTIVE: [&str; 6] = ["working", "thinking", "retrying", "waitingSubagents", "waitingApproval", "waitingAnswer"];

/// The file in `dir`.
pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Reads `<dir>/flows.json`; a missing file is no flows. A broken file or another format is an
/// error, and the caller keeps it untouched.
pub fn load(dir: &Path) -> io::Result<Saved> {
    let bytes = match std::fs::read(path(dir)) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Saved { format: FORMAT, flows: Vec::new() }),
        Err(e) => return Err(e),
    };
    let saved: Saved = serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if saved.format != FORMAT {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("flows.json has format {}, not {FORMAT}", saved.format)));
    }
    Ok(saved)
}

/// Writes `<dir>/flows.json` durably, creating `dir` if needed.
pub fn save(dir: &Path, saved: &Saved) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut json = serde_json::to_vec_pretty(saved).map_err(io::Error::other)?;
    json.push(b'\n');
    sleipnir_settings::durable::write(&path(dir), &json)
}

/// S5's restore rule: each session saved busy becomes `interrupted`; its ticket fails, or its
/// flow waits, with the reason "interrupted". Returns those sessions' ids, to interrupt on the
/// server.
pub fn restore(saved: &mut Saved) -> Vec<String> {
    let mut stopped = Vec::new();
    for flow in &mut saved.flows {
        for session in &mut flow.sessions {
            if !ACTIVE.contains(&session.state.as_str()) {
                continue;
            }
            session.state = INTERRUPTED.to_owned();
            stopped.push(session.id.clone());
            match session.ticket.as_deref().and_then(|t| flow.tickets.iter_mut().find(|r| r.id == t)) {
                Some(ticket) => {
                    ticket.state = TicketState::Failed;
                    ticket.reason = Some(INTERRUPTED.to_owned());
                }
                None => flow.waiting = Some(INTERRUPTED.to_owned()),
            }
        }
    }
    stopped
}

/// A [`Role`] as its settings key (`codeReview`).
mod role_key {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::config::Role;

    pub fn serialize<S: Serializer>(role: &Role, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(role.key())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Role, D::Error> {
        let key = String::deserialize(d)?;
        Role::ALL.into_iter().find(|r| r.key() == key).ok_or_else(|| serde::de::Error::custom(format!("unknown role {key:?}")))
    }
}
