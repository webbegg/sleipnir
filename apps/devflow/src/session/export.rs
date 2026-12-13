//! Retro's session export (S11): before the retro session starts, each of the flow's role
//! sessions is written to `.scratch/<slug>/sessions/<NN>-<role>.md`: its messages' text and tool
//! calls, in order, as [`transcript`] reads them. The retro prompt names
//! those files as the sessions to review.
//!
//! [`export_sessions`] talks to the server and writes the disk: call it from a worker.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::run_state::Ended;
use super::saved::FlowRecord;
use super::transcript::{self, Entry, Part, Tool, ToolStatus};
use crate::client::{self, Client};
use crate::config::Role;

/// The folder the exports go in, inside the flow's folder.
pub const SESSIONS_DIR: &str = "sessions";

/// The most characters of a tool call's subject an export keeps.
const SUBJECT_MAX: usize = 200;

/// A session's export file name: `<NN>-<role>.md`, NN being `index + 1` (the session's place
/// in the flow's record, from 0) in at least two digits, and the role its key (`codeReview`).
pub fn session_file(index: usize, role: Role) -> String {
    format!("{:02}-{}.md", index + 1, role.key())
}

/// `role`'s session as Markdown: a `## User` section per prompt and a `## Assistant` section per
/// turn, with its text and its tool calls (`` - tool `name`: <subject> → <status> ``) in order,
/// and how its run ended when it did not succeed. Reasoning is left out.
pub fn export_markdown(role: Role, messages: &[Value]) -> String {
    let mut out = format!("# {} session\n", role.key());
    for entry in transcript::build(messages) {
        match entry {
            Entry::User(text) => out.push_str(&format!("\n## User\n\n{}\n", text.trim_end())),
            Entry::Turn(turn) => {
                out.push_str("\n## Assistant");
                if let Some(model) = &turn.model {
                    out.push_str(&format!(" ({model})"));
                }
                out.push('\n');
                for part in &turn.parts {
                    match part {
                        Part::Text(text) if !text.trim().is_empty() => out.push_str(&format!("\n{}\n", text.trim_end())),
                        Part::Tool(tool) => out.push_str(&format!("\n{}\n", tool_line(tool))),
                        Part::Text(_) | Part::Reasoning(_) => {}
                    }
                }
                match turn.end {
                    Some(Ended::Failed(message)) => out.push_str(&format!("\n_The run failed: {}_\n", one_line(&message))),
                    Some(Ended::Interrupted) => out.push_str("\n_The run was interrupted._\n"),
                    Some(Ended::Succeeded) | None => {}
                }
            }
        }
    }
    out
}

/// `` - tool `name`: <subject> → <status> ``, an error with its message.
fn tool_line(tool: &Tool) -> String {
    let mut subject = one_line(&tool.subject);
    if subject.chars().count() > SUBJECT_MAX {
        subject = subject.chars().take(SUBJECT_MAX).chain(['…']).collect();
    }
    let status = match tool.status {
        ToolStatus::Completed => "completed".to_owned(),
        ToolStatus::Running => "running".to_owned(),
        ToolStatus::Error => format!("error: {}", one_line(&tool.output)),
    };
    if subject.is_empty() { format!("- tool `{}` → {status}", tool.name) } else { format!("- tool `{}`: {subject} → {status}", tool.name) }
}

/// `text` on one line: its line breaks and runs of spaces made one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Why an export stopped.
#[derive(Debug)]
pub enum ExportError {
    /// The server refused or did not answer.
    Client(client::Error),
    /// Writing failed.
    Io(io::Error),
    /// The `sessions` folder is a symlink or a file: nothing is written there.
    NotDir(PathBuf),
    /// An export file's name is taken by a symlink or a folder: it is not written.
    NotRegular(PathBuf),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::Client(e) => e.fmt(f),
            ExportError::Io(e) => e.fmt(f),
            ExportError::NotDir(p) => f.write_str(&crate::t!("review.export.not_dir", path = p.display())),
            ExportError::NotRegular(p) => f.write_str(&crate::t!("board.file.not_regular", path = p.display())),
        }
    }
}

impl std::error::Error for ExportError {}

impl From<io::Error> for ExportError {
    fn from(e: io::Error) -> Self {
        ExportError::Io(e)
    }
}

/// What [`export_sessions`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exported {
    /// The files written, in record order.
    pub written: Vec<PathBuf>,
    /// The sessions the server no longer has (404), in record order: not exported.
    pub skipped: Vec<(Role, String)>,
}

/// Exports each of `flow`'s role sessions, in record order, to
/// `<flow_dir>/sessions/<NN>-<role>.md` ([`session_file`]; a file of that name is replaced),
/// reading every page of its messages. A session the server no longer has (404) is skipped and
/// named in [`Exported::skipped`]; any other failure stops the export. A `sessions` that is a
/// symlink or not a folder, or an export file name taken by a symlink, is refused.
pub fn export_sessions(client: &Client, flow_dir: &Path, flow: &FlowRecord) -> Result<Exported, ExportError> {
    let dir = flow_dir.join(SESSIONS_DIR);
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(ExportError::NotDir(dir)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::create_dir(&dir)?,
        Err(e) => return Err(e.into()),
    }
    let mut out = Exported::default();
    for (index, session) in flow.sessions.iter().enumerate() {
        let messages = match client.all_messages(&session.id) {
            Ok(messages) => messages,
            Err(client::Error::Status { status: 404, .. }) => {
                out.skipped.push((session.role, session.id.clone()));
                continue;
            }
            Err(e) => return Err(ExportError::Client(e)),
        };
        let path = dir.join(session_file(index, session.role));
        if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
            return Err(ExportError::NotRegular(path));
        }
        // The check above gives a clear error. A symlink swapped in after it is harmless: the
        // write does not follow it, its rename replaces the link. (`sessions` swapped for a link
        // after its check is followed: it is in the user's own flow folder, and whoever can swap
        // it can write there anyway.)
        sleipnir_settings::durable::write_no_follow(&path, export_markdown(session.role, &messages).as_bytes())?;
        out.written.push(path);
    }
    Ok(out)
}
