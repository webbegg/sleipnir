//! The files review, retro and the bug route write (S11): `FLOW.md`'s Diagnose (2) and Retro
//! (11) rows and `Status: done`, through S6's safe write (see
//! [`build_files`](super::build_files)), and the review round's comments file. Every edit
//! rewrites only the line it is about. These read and write the disk: call them from a worker.

use std::io;
use std::path::{Path, PathBuf};

use super::build_files::{Error, Result, edit_flow, regular};
use super::doc::Status;
use super::review::{Comment, comments_file, comments_text};

/// The bug route starts Diagnose: `Status: in progress`, and the Diagnose row (2)
/// `in progress` with `devflow/<slug>/integration` as its pointer.
pub fn diagnose_started(flow_dir: &Path, slug: &str) -> Result<()> {
    let pointer = format!("devflow/{slug}/integration");
    edit_flow(flow_dir, |doc| {
        doc.set_status(Status::InProgress);
        doc.set_state(2, "in progress", Some(&pointer));
    })
}

/// Diagnose committed its fix: the Diagnose row (2) `done`, its pointer kept.
pub fn diagnose_done(flow_dir: &Path) -> Result<()> {
    edit_flow(flow_dir, |doc| {
        doc.set_state(2, "done", None);
    })
}

/// The retro session went Idle: the Retro row (11) `done` and `Status: done`.
pub fn retro_done(flow_dir: &Path) -> Result<()> {
    edit_flow(flow_dir, |doc| {
        doc.set_state(11, "done", None);
        doc.set_status(Status::Done);
    })
}

/// "Send to fix session": writes round `round`'s comments to `<flow_dir>/review-comments.md`
/// (`review-comments-<n>.md` after round 1), one `- <file>:<line>: <text>` each, replacing a
/// file of that name. A symlink there is refused, never written through; the file is written to a
/// temp file in the same folder and renamed over. Returns its path.
pub fn write_comments(flow_dir: &Path, round: u32, comments: &[Comment]) -> Result<PathBuf> {
    let path = flow_dir.join(comments_file(round));
    match regular(&path) {
        Ok(()) | Err(Error::Missing(_)) => {}
        Err(e) => return Err(e),
    }
    if !flow_dir.is_dir() {
        return Err(Error::Io(io::Error::new(io::ErrorKind::NotFound, format!("{} is not a folder", flow_dir.display()))));
    }
    // The check above gives a clear error. A symlink swapped in after it is harmless: the write
    // does not follow it, its rename replaces the link. (A folder swapped for a link is followed:
    // the flow folder is the user's own, and whoever can swap it can write there anyway.)
    sleipnir_settings::durable::write_no_follow(&path, comments_text(comments).as_bytes())?;
    Ok(path)
}
