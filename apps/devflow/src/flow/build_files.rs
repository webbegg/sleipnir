//! The files Build writes (S10), all through S6's safe write: `FLOW.md` at Start build and when
//! every ticket is done, and `**Status:** done` in a merged ticket's file.
//!
//! Each edit rewrites only the line it is about and keeps every other byte; a file someone else
//! wrote to between devflow's read and its write is read again (see [`store`]). A ticket file
//! that is a symlink is never written through. These read and write the disk: call them from a
//! worker.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use super::doc::{FlowDoc, Status};
use super::store::{self, SaveError};

/// Why a write did not happen.
#[derive(Debug)]
pub enum Error {
    /// Reading or writing failed, or the file is not UTF-8.
    Io(io::Error),
    /// The file changed under devflow twice in a row.
    Changed(PathBuf),
    /// The ticket file is not a regular file (a symlink, say): never written.
    NotRegular(PathBuf),
    /// There is no such ticket file.
    Missing(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => e.fmt(f),
            Error::Changed(p) => f.write_str(&crate::t!("board.file.changed", path = p.display())),
            Error::NotRegular(p) => f.write_str(&crate::t!("board.file.not_regular", path = p.display())),
            Error::Missing(p) => f.write_str(&crate::t!("board.file.missing", path = p.display())),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Reads `<flow_dir>/FLOW.md`, applies `edit` and writes it safely.
pub(crate) fn edit_flow(flow_dir: &Path, edit: impl FnMut(&mut FlowDoc)) -> Result<()> {
    let path = flow_dir.join("FLOW.md");
    let read = store::read(&path)?;
    match store::save(&path, &read, edit) {
        Ok(_) => Ok(()),
        Err(SaveError::Io(e)) => Err(Error::Io(e)),
        Err(SaveError::Changed) => Err(Error::Changed(path)),
    }
}

/// Start build: `Status: in progress`, and the Build row (9) `in progress` with
/// `devflow/<slug>/integration` as its pointer. A `FLOW.md` with no Build row gets the status
/// alone.
pub fn start_build(flow_dir: &Path, slug: &str) -> Result<()> {
    let pointer = format!("devflow/{slug}/integration");
    edit_flow(flow_dir, |doc| {
        doc.set_status(Status::InProgress);
        doc.set_state(9, "in progress", Some(&pointer));
    })
}

/// Every ticket is done: the Build row (9) `done`, its pointer kept. (The flow's `Status` stays
/// `in progress`: review and retro follow, S11.)
pub fn build_done(flow_dir: &Path) -> Result<()> {
    edit_flow(flow_dir, |doc| {
        doc.set_state(9, "done", None);
    })
}

/// `text` with the ticket's `**Status:**` line (the first one outside a code fence, which is the
/// one [`tickets::parse`](super::tickets::parse) reads) set to `**Status:** done`, its
/// indentation and line ending kept. A ticket with none gets one before its first criterion, or
/// at the end if it has none. Every other byte is kept.
pub fn with_status_done(text: &str) -> String {
    const LINE: &str = "**Status:** done";
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let eol = lines.iter().find_map(|l| l.ends_with('\n').then(|| if l.ends_with("\r\n") { "\r\n" } else { "\n" })).unwrap_or("\n");
    let (mut fenced, mut status, mut criterion) = (false, None, None);
    for (i, line) in lines.iter().enumerate() {
        let body = line.strip_prefix('\u{feff}').filter(|_| i == 0).unwrap_or(line).trim_start();
        if body.starts_with("```") || body.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced {
            if status.is_none() && body.starts_with("**Status:**") {
                status = Some(i);
            }
            if criterion.is_none() && is_criterion(body) {
                criterion = Some(i);
            }
        }
    }
    if let Some(i) = status {
        let line = lines[i];
        let bom = if i == 0 && line.starts_with('\u{feff}') { "\u{feff}" } else { "" };
        let body = &line[bom.len()..];
        let indent = &body[..body.len() - body.trim_start().len()];
        let value = body.trim_start()["**Status:**".len()..].trim();
        if value.eq_ignore_ascii_case("done") {
            return text.to_owned();
        }
        let ending = &line[line.trim_end_matches(['\r', '\n']).len()..];
        let mut out = String::with_capacity(text.len() + 8);
        out.extend(lines[..i].iter().copied());
        out.push_str(&format!("{bom}{indent}{LINE}{ending}"));
        out.extend(lines[i + 1..].iter().copied());
        return out;
    }
    if let Some(i) = criterion {
        let mut out = String::with_capacity(text.len() + LINE.len() + 4);
        out.extend(lines[..i].iter().copied());
        out.push_str(&format!("{LINE}{eol}{eol}"));
        out.extend(lines[i..].iter().copied());
        return out;
    }
    let mut out = text.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol);
    }
    if lines.last().is_some_and(|l| !l.trim().is_empty()) {
        out.push_str(eol);
    }
    out.push_str(&format!("{LINE}{eol}"));
    out
}

/// A `- [ ]` or `- [x]` line (also `*` and `+`).
fn is_criterion(line: &str) -> bool {
    let rest = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("+ "));
    rest.is_some_and(|r| r.starts_with("[ ]") || r.starts_with("[x]") || r.starts_with("[X]"))
}

/// A merged ticket's file gets `**Status:** done` ([`with_status_done`]). `file` is the file's
/// name in `<flow_dir>/issues/`. It must be a regular file, never a symlink, and is written only
/// if its bytes are what devflow read (once more on the new bytes if not).
pub fn mark_ticket_done(flow_dir: &Path, file: &str) -> Result<()> {
    let name = Path::new(file);
    let plain = !file.is_empty() && name.file_name().is_some_and(|n| n == file) && !file.contains(['/', '\\']);
    if !plain {
        return Err(Error::Io(io::Error::new(io::ErrorKind::InvalidInput, format!("{file:?} is not a ticket file name"))));
    }
    let path = flow_dir.join("issues").join(file);
    regular(&path)?;
    let mut base = std::fs::read(&path)?;
    for _ in 0..2 {
        let text = std::str::from_utf8(&base).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let new = with_status_done(text);
        if new == text {
            return Ok(());
        }
        let now = std::fs::read(&path)?;
        if now == base {
            regular(&path)?;
            // A link swapped in after the check is replaced, never written through.
            sleipnir_settings::durable::write_no_follow(&path, new.as_bytes())?;
            return Ok(());
        }
        base = now;
    }
    Err(Error::Changed(path))
}

/// `path` is a regular file, not a symlink.
pub(crate) fn regular(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err(Error::NotRegular(path.to_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Error::Missing(path.to_owned())),
        Err(e) => Err(Error::Io(e)),
    }
}
