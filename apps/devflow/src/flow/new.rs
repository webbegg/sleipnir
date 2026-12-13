//! Intake (S7): the base branch a new flow starts from, and the flow's folder and first
//! `FLOW.md` under `.scratch/<slug>/` in the project folder.
//!
//! Both read or write the disk (and run `git`): call them from a worker.

use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::doc::FlowDoc;
use super::triage;

/// The folder a flow's files live in, inside the project.
pub const SCRATCH: &str = ".scratch";

/// Why a base branch could not be found; the form shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseError {
    /// The folder is not a git repository (or does not exist, or git is not installed).
    NotARepo,
    /// The repo has no origin HEAD and its HEAD points at no branch.
    Detached,
}

impl fmt::Display for BaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BaseError::NotARepo => crate::t!("new.base.not_a_repo"),
            BaseError::Detached => crate::t!("new.base.detached"),
        })
    }
}

/// Runs `git` in `dir`: its trimmed stdout when it succeeds.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()).filter(|s| !s.is_empty())
}

/// The branch a flow in `dir` starts from: the repo's default branch (`origin/HEAD` without
/// `origin/`), else the branch checked out now; with neither, the error the form shows.
pub fn base_branch(dir: &Path) -> Result<String, BaseError> {
    if !dir.is_dir() || git(dir, &["rev-parse", "--git-dir"]).is_none() {
        return Err(BaseError::NotARepo);
    }
    if let Some(head) = git(dir, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]) {
        return Ok(head.strip_prefix("origin/").unwrap_or(&head).to_owned());
    }
    git(dir, &["symbolic-ref", "--short", "HEAD"]).ok_or(BaseError::Detached)
}

/// Checks a base branch typed in the form, before anything is written: a name git accepts for a
/// branch (never one starting with `-`, which a later git call could read as an option) that is
/// a local branch of the repo in `dir`. The error is what the form shows under the field.
///
/// Local branches only: S10 records the base's sha by the branch's own name, which a
/// remote-tracking `origin/<name>` alone would not answer. Both git calls only read, and the
/// branch is one argument, or inside the full ref `refs/heads/<base>`, so it is never an option.
pub fn check_base(dir: &Path, base: &str) -> Result<(), String> {
    if base.starts_with('-') || git(dir, &["check-ref-format", "--branch", base]).is_none() {
        return Err(crate::t!("new.base.invalid", base = base));
    }
    match git(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{base}")]) {
        Some(_) => Ok(()),
        None => Err(crate::t!("new.base.missing", base = base)),
    }
}

/// Whether the repo in `dir` has branches `devflow/<slug>/*` (a flow devflow built).
///
/// The slug is a folder name found on disk, so it never reaches git as a pattern: every
/// `devflow/` branch is listed and the slug compared with its second segment, byte for byte.
pub fn has_devflow_refs(dir: &Path, slug: &str) -> bool {
    let Some(refs) = git(dir, &["for-each-ref", "--format=%(refname)", "refs/heads/devflow/"]) else { return false };
    refs.lines().filter_map(|r| r.strip_prefix("refs/heads/devflow/")?.split_once('/')).any(|(flow, rest)| flow == slug && !rest.is_empty())
}

/// A flow made on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    pub slug: String,
    /// `<project>/.scratch/<slug>`.
    pub dir: PathBuf,
    /// The `FLOW.md` written into it, as written: [`discard`] removes the folder only while it
    /// still holds just that.
    pub flow_md: String,
}

/// The folder of flow `slug` in `project`.
pub fn flow_dir(project: &Path, slug: &str) -> PathBuf {
    project.join(SCRATCH).join(slug)
}

/// Makes `.scratch/<slug>/` in `project`, the slug from `title` (suffixed `-2`, `-3`, … when the
/// folder exists: nothing is ever overwritten), and writes the first `FLOW.md` into it with
/// `request` verbatim.
pub fn create(project: &Path, title: &str, request: &str) -> io::Result<Created> {
    let scratch = project.join(SCRATCH);
    std::fs::create_dir_all(&scratch)?;
    let base = triage::slug(title);
    // Whatever is at the path counts, a link too (even a dangling one): `exists` follows links.
    let taken = |s: &str| scratch.join(s).symlink_metadata().is_ok();
    let mut slug = triage::unique(&base, taken);
    // `create_dir` fails if the path appeared meanwhile: take the next free one. It never follows
    // a link, so nothing is written through one.
    let mut tries = 0;
    let dir = loop {
        let dir = scratch.join(&slug);
        match std::fs::create_dir(&dir) {
            Ok(()) => break dir,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 100 => {
                tries += 1;
                slug = triage::unique(&base, taken);
            }
            Err(e) => return Err(e),
        }
    };
    let flow_md = FlowDoc::new(&slug, request).to_text();
    if let Err(e) = sleipnir_settings::durable::write(&dir.join("FLOW.md"), flow_md.as_bytes()) {
        // The folder just made goes again (if it is still empty), so a retry takes the slug.
        discard_dir(&dir, flow_md.as_bytes());
        return Err(e);
    }
    Ok(Created { slug, dir, flow_md })
}

/// Undoes [`create`] when what follows it fails (the server refuses the research session), so a
/// retried Start takes the same slug: removes the flow's folder, but only while it is still
/// exactly what devflow wrote. Whether it was removed; when not, the folder is left as it is.
pub fn discard(created: &Created) -> bool {
    discard_dir(&created.dir, created.flow_md.as_bytes())
}

/// Removes `dir` if it is a folder (not a link) that is empty or holds nothing but a plain
/// `FLOW.md` (not a link) of exactly `flow_md`: `FLOW.md` is removed by name, then the folder
/// with `remove_dir`, which refuses one that is not empty; never a recursive removal. Whether
/// `dir` was removed.
fn discard_dir(dir: &Path, flow_md: &[u8]) -> bool {
    if !dir.symlink_metadata().is_ok_and(|m| m.file_type().is_dir()) {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let Ok(names) = entries.map(|e| e.map(|e| e.file_name())).collect::<io::Result<Vec<_>>>() else { return false };
    let file = dir.join("FLOW.md");
    match names.as_slice() {
        [] => {}
        [name] if name == "FLOW.md" => {
            let plain = file.symlink_metadata().is_ok_and(|m| m.file_type().is_file());
            if !plain || std::fs::read(&file).ok().as_deref() != Some(flow_md) || std::fs::remove_file(&file).is_err() {
                return false;
            }
        }
        _ => return false,
    }
    if std::fs::remove_dir(dir).is_ok() {
        return true;
    }
    // Something appeared in it meanwhile: the folder stays, with its FLOW.md back (made new, so
    // nothing is written through a link put there), and the flow can be resumed.
    if !names.is_empty() {
        let restored = std::fs::OpenOptions::new().write(true).create_new(true).open(&file).and_then(|mut f| f.write_all(flow_md));
        if let Err(e) = restored {
            sleipnir_shell::log::warn(format_args!("couldn't put {} back: {e}", file.display()));
        }
    }
    false
}
