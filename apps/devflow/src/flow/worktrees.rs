//! Git on the build's worktrees (S10): the integration branch and one branch per ticket, each in
//! its own worktree under `<app_dir>/worktrees/<repo>/<slug>/`, the facts the hand-offs read,
//! merging, and safe cleanup.
//!
//! Devflow writes only `refs/heads/devflow/<slug>/*` (and git's own worktree bookkeeping for
//! them). It never touches the base branch or the user's checkout, never pushes, and never
//! uses `--force` or `-D`. Every name that reaches git is checked first (a slug never starts
//! with `-`, and the branches are passed as full `refs/heads/…` refs where git takes a ref).
//!
//! Everything here blocks on `git`: call it from a worker, as `flow/new.rs` is. (The shell's
//! `Supervisor` only spawns long-running children.) Merges commit as whoever git is
//! configured as: a missing identity is a failure with git's message, not one devflow invents.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::board::{BranchFacts, Item, MergeOutcome, MergerFacts};
use super::review::DiagnoseFacts;

/// What went wrong, in words the board shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitError(pub String);

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

pub type Result<T> = std::result::Result<T, GitError>;

// --- layout ---

/// A stable 64-bit FNV-1a hash.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// The repo's id in the worktrees folder: the project folder's name (anything but letters,
/// digits, `.`, `_` and `-` made `_`) and 8 hex digits of a hash of its absolute path, so two
/// folders of one name do not share worktrees. `project` is the absolute path as recorded in
/// `flows.json`.
pub fn repo_id(project: &Path) -> String {
    let name: String = project
        .file_name()
        .map(|n| n.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect())
        .unwrap_or_default();
    let name = if name.is_empty() { "repo".to_owned() } else { name };
    let hash = format!("{:016x}", fnv1a(project.as_os_str().as_encoded_bytes()));
    format!("{name}-{}", &hash[..8])
}

/// Whether `name` is safe as a slug in a branch name and a folder name: letters, digits, `.`,
/// `_` and `-`, not starting with `-` (git would read an option) or `.`, no `..`, no `.lock`
/// or `.` at the end.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && !name.contains("..")
        && !name.ends_with(".lock")
        && !name.ends_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn bad_name(name: &str) -> GitError {
    GitError(crate::t!("board.git.bad_name", name = name))
}

/// A branch or worktree: where it is and what it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    /// `devflow/<slug>/integration`, `devflow/<slug>/t<NN>`, `devflow/<slug>/fix[-<n>]`.
    pub branch: String,
    pub dir: PathBuf,
}

/// What Start build made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    /// The base branch's sha at this moment: the one to record (and the code-review fixed point).
    pub base_sha: String,
    pub integration: Worktree,
}

/// A worktree or branch cleanup left in place, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// `t01`, `fix`, `fix-2`, or `integration`.
    pub what: String,
    pub reason: String,
}

/// What cleanup did: the ids removed, and the ones kept with their reasons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleanup {
    pub removed: Vec<String>,
    pub kept: Vec<Kept>,
}

/// One flow's repo: the project folder, devflow's data folder (where the worktrees live) and
/// the flow's slug.
#[derive(Clone, Debug)]
pub struct Repo {
    app_dir: PathBuf,
    project: PathBuf,
    slug: String,
}

impl Repo {
    /// The repo of flow `slug` in `project`, with worktrees under `app_dir`. Refuses a slug that
    /// could be read as an option, or that is not one folder name.
    pub fn new(app_dir: &Path, project: &Path, slug: &str) -> Result<Repo> {
        if !safe_name(slug) {
            return Err(bad_name(slug));
        }
        Ok(Repo { app_dir: app_dir.to_owned(), project: project.to_owned(), slug: slug.to_owned() })
    }

    /// `devflow/<slug>/integration`.
    pub fn integration_branch(&self) -> String {
        format!("devflow/{}/integration", self.slug)
    }

    /// An item's branch: `devflow/<slug>/t<NN>`, `devflow/<slug>/fix`, `devflow/<slug>/fix-<n>`
    /// (a bare number is a ticket's).
    pub fn ticket_branch(&self, item: impl Into<Item>) -> String {
        format!("devflow/{}/{}", self.slug, item.into().id())
    }

    fn root(&self) -> PathBuf {
        self.app_dir.join("worktrees").join(repo_id(&self.project)).join(&self.slug)
    }

    /// `<app_dir>/worktrees/<repo>/<slug>/integration`.
    pub fn integration_dir(&self) -> PathBuf {
        self.root().join("integration")
    }

    /// An item's worktree: `<app_dir>/worktrees/<repo>/<slug>/t<NN>` (or `/fix`, `/fix-<n>`).
    pub fn ticket_dir(&self, item: impl Into<Item>) -> PathBuf {
        self.root().join(item.into().id())
    }

    // --- git ---

    fn git(&self, dir: &Path) -> Git {
        Git { dir: dir.to_owned(), args: Vec::new() }
    }

    /// The tip of local branch `branch`, if it exists.
    fn tip(&self, branch: &str) -> Result<Option<String>> {
        let out = self.git(&self.project).a("rev-parse").a("--verify").a("--quiet").a(format!("refs/heads/{branch}^{{commit}}")).run()?;
        Ok(out.ok.then_some(out.stdout))
    }

    /// The base branch's sha now: what Start build records, and what the base check compares.
    pub fn base_sha(&self, base_branch: &str) -> Result<String> {
        if base_branch.starts_with('-') || !self.git(&self.project).a("check-ref-format").a("--branch").a(base_branch).run()?.ok {
            return Err(bad_name(base_branch));
        }
        self.tip(base_branch)?.ok_or_else(|| GitError(crate::t!("board.git.no_base", base = base_branch)))
    }

    /// Makes `branch` at `sha` unless it exists (it is never moved).
    fn ensure_branch(&self, branch: &str, sha: &str) -> Result<()> {
        if self.tip(branch)?.is_some() {
            return Ok(());
        }
        // The all-zero old value says the ref must not exist yet.
        self.git(&self.project).a("update-ref").a(format!("refs/heads/{branch}")).a(sha).a("0".repeat(sha.len())).ok().map(|_| ())
    }

    /// The worktrees git knows of, as `(path, branch)`.
    fn registered(&self) -> Result<Vec<(PathBuf, Option<String>)>> {
        let text = self.git(&self.project).a("worktree").a("list").a("--porcelain").ok()?;
        let mut out: Vec<(PathBuf, Option<String>)> = Vec::new();
        for line in text.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                out.push((PathBuf::from(path), None));
            } else if let (Some(branch), Some(last)) = (line.strip_prefix("branch refs/heads/"), out.last_mut()) {
                last.1 = Some(branch.to_owned());
            }
        }
        Ok(out)
    }

    /// Makes the worktree `dir` on existing `branch`; one already there on that branch is
    /// reused (Retry needs that), and one whose folder was lost is made again.
    fn ensure_worktree(&self, dir: &Path, branch: &str) -> Result<()> {
        let want = resolve(dir);
        let known = self.registered()?.into_iter().find(|(p, _)| resolve(p) == want);
        if let Some((_, on)) = known {
            if dir.is_dir() {
                return match on.as_deref() == Some(branch) {
                    true => Ok(()),
                    false => Err(GitError(crate::t!(
                        "board.git.failed",
                        command = "worktree add",
                        message = format!("{} is not on {branch}", dir.display())
                    ))),
                };
            }
            // Registered, but the folder is gone: forget this one (only: a global `worktree prune`
            // would drop the user's own missing worktrees too) so it can be added again.
            self.git(&self.project).a("worktree").a("remove").a(dir).ok()?;
        }
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| GitError(crate::t!("board.git.not_run", error = e)))?;
        }
        self.git(&self.project).a("worktree").a("add").a(dir).a(branch).ok().map(|_| ())
    }

    /// Start build's git: records the base branch's sha, makes `devflow/<slug>/integration` at it
    /// and its worktree. Run again, it reuses what is there (the returned sha is then the base's
    /// now).
    pub fn start_build(&self, base_branch: &str) -> Result<Started> {
        let base_sha = self.base_sha(base_branch)?;
        let branch = self.integration_branch();
        self.ensure_branch(&branch, &base_sha)?;
        let dir = self.integration_dir();
        self.ensure_worktree(&dir, &branch)?;
        Ok(Started { base_sha, integration: Worktree { branch, dir } })
    }

    /// An item's branch (a ticket's or a fix's), from the integration tip, and its worktree;
    /// both reused if there (Retry keeps them).
    pub fn ticket(&self, item: impl Into<Item>) -> Result<Worktree> {
        let item = item.into();
        let tip = self.tip(&self.integration_branch())?.ok_or_else(|| GitError(crate::t!("board.git.no_integration_branch").to_owned()))?;
        let branch = self.ticket_branch(item);
        self.ensure_branch(&branch, &tip)?;
        let dir = self.ticket_dir(item);
        self.ensure_worktree(&dir, &branch)?;
        Ok(Worktree { branch, dir })
    }

    // --- facts ---

    /// Whether the worktree `dir` has nothing to commit (untracked files count) and no merge
    /// begun.
    fn worktree_clean(&self, dir: &Path) -> Result<bool> {
        if !dir.is_dir() {
            return Err(GitError(crate::t!("board.git.no_worktree", path = dir.display())));
        }
        let status = self.git(dir).a("status").a("--porcelain").ok()?;
        Ok(status.is_empty() && !self.merge_begun(dir)?)
    }

    /// `Ok` when the worktree `dir` has `branch` checked out. An agent may have checked out
    /// another branch (the user's base, say) or detached HEAD there: devflow then merges and
    /// hands off nothing in it, so its own commits never land outside `devflow/<slug>/*`.
    fn on_branch(&self, dir: &Path, branch: &str) -> Result<()> {
        let out = self.git(dir).a("symbolic-ref").a("-q").a("HEAD").run()?;
        let head = if out.ok { out.stdout.clone() } else { String::new() };
        if head == format!("refs/heads/{branch}") {
            return Ok(());
        }
        let on = head.strip_prefix("refs/heads/").map_or_else(|| crate::t!("board.git.detached").to_owned(), str::to_owned);
        Err(GitError(crate::t!("board.git.off_branch", path = dir.display(), branch = branch, on = on)))
    }

    /// Whether `MERGE_HEAD` exists in the worktree `dir`.
    fn merge_begun(&self, dir: &Path) -> Result<bool> {
        Ok(self.git(dir).a("rev-parse").a("-q").a("--verify").a("MERGE_HEAD").run()?.ok)
    }

    /// Whether `branch` is merged into the integration branch.
    fn merged(&self, branch: &str) -> Result<bool> {
        let out = self
            .git(&self.project)
            .a("merge-base")
            .a("--is-ancestor")
            .a(format!("refs/heads/{branch}"))
            .a(format!("refs/heads/{}", self.integration_branch()))
            .run()?;
        match out.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(out.error("merge-base")),
        }
    }

    /// What an implementer's (or fix's) Idle reads: the commits on the item's branch that
    /// integration lacks, and whether its worktree is clean.
    pub fn branch_facts(&self, item: impl Into<Item>) -> Result<BranchFacts> {
        let item = item.into();
        let clean = self.worktree_clean(&self.ticket_dir(item))?;
        self.on_branch(&self.ticket_dir(item), &self.ticket_branch(item))?;
        let range = format!("refs/heads/{}..refs/heads/{}", self.integration_branch(), self.ticket_branch(item));
        let count = self.git(&self.project).a("rev-list").a("--count").a(range).ok()?;
        let ahead = count.trim().parse().map_err(|_| GitError(crate::t!("board.git.failed", command = "rev-list", message = count)))?;
        Ok(BranchFacts { ahead, clean })
    }

    /// The files the item's worktree has left uncommitted (untracked ones too), as git names
    /// them: see [`leftovers`]. What an implementer's (or fix's) Idle names when it waits.
    pub fn leftovers(&self, item: impl Into<Item>) -> Result<Vec<String>> {
        leftovers(&self.ticket_dir(item.into()))
    }

    /// What a merger's Idle reads: whether the item's branch is merged into integration, and
    /// whether the integration worktree is clean, with no `MERGE_HEAD` left.
    pub fn merger_facts(&self, item: impl Into<Item>) -> Result<MergerFacts> {
        Ok(MergerFacts { merged: self.merged(&self.ticket_branch(item))?, clean: self.integration_clean()? })
    }

    /// Whether the integration worktree is clean, with no `MERGE_HEAD` left: the merge queue
    /// runs only then. `Err` when it is not on the integration branch.
    pub fn integration_clean(&self) -> Result<bool> {
        let clean = self.worktree_clean(&self.integration_dir())?;
        self.on_branch(&self.integration_dir(), &self.integration_branch())?;
        Ok(clean)
    }

    // --- review and the bug route (S11) ---

    /// `sha`, if it is a full or abbreviated hex object name (so it can never be read as an
    /// option or a range).
    fn checked_sha<'s>(&self, sha: &'s str) -> Result<&'s str> {
        let sha = sha.trim();
        let hex = (4..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit());
        if hex { Ok(sha) } else { Err(bad_name(sha)) }
    }

    /// The review screen's diff: `git diff <base_sha>...devflow/<slug>/integration`, the
    /// integration branch's committed tip against its merge base with the recorded sha (so after
    /// "Use new base", or a replan that kept the branch, the base's own new commits are not
    /// shown as removed: only the branch's changes, as the code-review prompt reads them), run in
    /// the integration worktree (what is uncommitted there is not in it). No colour, no external
    /// diff program, no text conversion, `a/` and `b/` prefixes and paths from the top, whatever
    /// the user's config says.
    pub fn diff(&self, base_sha: &str) -> Result<String> {
        let sha = self.checked_sha(base_sha)?;
        let dir = self.integration_dir();
        if !dir.is_dir() {
            return Err(GitError(crate::t!("board.git.no_worktree", path = dir.display())));
        }
        let branch = format!("refs/heads/{}", self.integration_branch());
        self.git(&dir)
            .a("diff")
            .a("--no-color")
            .a("--no-ext-diff")
            .a("--no-textconv")
            .a("--src-prefix=a/")
            .a("--dst-prefix=b/")
            .a("--no-relative")
            .a(format!("{sha}...{branch}"))
            .a("--")
            .raw()
    }

    /// What the diagnose session's Idle reads from git: whether the integration branch has
    /// commits since `base_sha`, whether its worktree is dirty, and whether that worktree is on
    /// the integration branch. The design-change line comes from `FLOW.md`: the caller sets it
    /// ([`review::design_change`](super::review::design_change)).
    pub fn diagnose_facts(&self, base_sha: &str) -> Result<DiagnoseFacts> {
        let sha = self.checked_sha(base_sha)?;
        let dir = self.integration_dir();
        let dirty = !self.worktree_clean(&dir)?;
        let on_branch = self.on_branch(&dir, &self.integration_branch()).is_ok();
        let range = format!("{sha}..refs/heads/{}", self.integration_branch());
        let count = self.git(&self.project).a("rev-list").a("--count").a(range).ok()?;
        let ahead: u32 = count.trim().parse().map_err(|_| GitError(crate::t!("board.git.failed", command = "rev-list", message = count)))?;
        Ok(DiagnoseFacts { ahead: ahead > 0, dirty, on_branch, design_change: None })
    }

    // --- merging ---

    /// `git merge --no-ff` of the item's branch (a ticket's or a fix's) in the integration worktree, never in the
    /// user's checkout. A conflict is aborted (`git merge --abort`) and reported as such; a
    /// refusal without one (a `pre-merge-commit` hook, no committer identity) is aborted too if
    /// it left a `MERGE_HEAD`, and reported with git's message. A merge the integration worktree
    /// already has begun is left alone, and refused.
    pub fn merge(&self, item: impl Into<Item>) -> MergeOutcome {
        match self.try_merge(item.into()) {
            Ok(outcome) => outcome,
            Err(e) => MergeOutcome::Failed(e.0),
        }
    }

    fn try_merge(&self, item: Item) -> Result<MergeOutcome> {
        let dir = self.integration_dir();
        if !dir.is_dir() {
            return Err(GitError(crate::t!("board.git.no_worktree", path = dir.display())));
        }
        if self.merge_begun(&dir)? {
            return Ok(MergeOutcome::Failed(crate::t!("board.git.unfinished_merge").to_owned()));
        }
        if let Err(e) = self.on_branch(&dir, &self.integration_branch()) {
            return Ok(MergeOutcome::Failed(e.0));
        }
        let branch = self.ticket_branch(item);
        let out =
            self.git(&dir).a("merge").a("--no-ff").a("--no-edit").a("-m").a(format!("Merge {branch}")).a(format!("refs/heads/{branch}")).run()?;
        if out.ok {
            return Ok(MergeOutcome::Merged);
        }
        let conflicts = !self.git(&dir).a("ls-files").a("--unmerged").ok()?.is_empty();
        if conflicts || self.merge_begun(&dir)? {
            let abort = self.git(&dir).a("merge").a("--abort").run()?;
            if !abort.ok {
                return Ok(MergeOutcome::Failed(abort.message()));
            }
        }
        Ok(if conflicts { MergeOutcome::Conflict } else { MergeOutcome::Failed(out.message()) })
    }

    // --- cleanup ---

    /// Removes each item's worktree and branch (a ticket's or a fix's) where that is safe: only
    /// when its worktree is clean and its branch merged into integration, `git worktree remove`
    /// and then `git branch -d` with the integration worktree as cwd; never `--force`, never
    /// `-D`. An item with neither worktree nor branch is skipped; the others are kept, with the
    /// reason.
    pub fn cleanup<I: Into<Item> + Copy>(&self, items: &[I]) -> Cleanup {
        let mut out = Cleanup::default();
        for &item in items {
            let item: Item = item.into();
            let id = item.id();
            let (dir, branch) = (self.ticket_dir(item), self.ticket_branch(item));
            let has_branch = matches!(self.tip(&branch), Ok(Some(_)));
            if !dir.is_dir() && !has_branch {
                continue;
            }
            match self.remove_ticket(&dir, &branch, has_branch) {
                Ok(()) => out.removed.push(id),
                Err(reason) => out.kept.push(Kept { what: id, reason }),
            }
        }
        out
    }

    fn remove_ticket(&self, dir: &Path, branch: &str, has_branch: bool) -> std::result::Result<(), String> {
        let integration = self.integration_dir();
        if !integration.is_dir() {
            return Err(crate::t!("board.git.no_integration_worktree").to_owned());
        }
        let failed = |e: GitError| crate::t!("board.keep.failed", message = e);
        if dir.is_dir() && !self.worktree_clean(dir).map_err(failed)? {
            return Err(crate::t!("board.keep.dirty").to_owned());
        }
        if !has_branch || !self.merged(branch).map_err(failed)? {
            return Err(crate::t!("board.keep.unmerged").to_owned());
        }
        // A worktree whose folder is gone is still registered, holding its branch: `remove`
        // forgets just that one (never a global `worktree prune`, which would touch the user's).
        let registered = self.registered().map_err(failed)?.into_iter().any(|(p, _)| resolve(&p) == resolve(dir));
        if dir.is_dir() || registered {
            self.git(&self.project).a("worktree").a("remove").a(dir).ok().map_err(failed)?;
        }
        self.git(&integration).a("branch").a("-d").a(branch).ok().map(|_| ()).map_err(failed)
    }

    /// At flow done: removes the integration worktree if it is clean, and keeps its branch
    /// (D24: the user's PR source). A dirty one is kept, and said so.
    pub fn finish(&self) -> Cleanup {
        let dir = self.integration_dir();
        let mut out = Cleanup::default();
        if !dir.is_dir() {
            return out;
        }
        let what = "integration".to_owned();
        if let Err(e) = self.on_branch(&dir, &self.integration_branch()) {
            out.kept.push(Kept { what, reason: e.0 });
            return out;
        }
        match self.worktree_clean(&dir) {
            Ok(true) => match self.git(&self.project).a("worktree").a("remove").a(&dir).ok() {
                Ok(_) => out.removed.push(what),
                Err(e) => out.kept.push(Kept { what, reason: crate::t!("board.keep.failed", message = e) }),
            },
            Ok(false) => out.kept.push(Kept { what, reason: crate::t!("board.keep.dirty").to_owned() }),
            Err(e) => out.kept.push(Kept { what, reason: crate::t!("board.keep.failed", message = e) }),
        }
        out
    }
}

/// `path` with its existing part made canonical (macOS's `/var` is `/private/var`), the rest
/// as it is: how git reports a worktree, even one not made yet.
fn resolve(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = at.canonicalize() {
            return rest.iter().rev().fold(real, |p, part| p.join(part));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                at = parent;
            }
            _ => return path.to_owned(),
        }
    }
}

// --- planning docs ---

/// The docs planning may write at the project root beside its flow folder (S7): a glossary, a
/// context file and ADRs.
const PLANNING_DOCS: [&str; 3] = ["GLOSSARY.md", "CONTEXT.md", "docs/adr"];

/// The planning docs in `project`'s own checkout that a worktree made from branch `from` (the
/// integration branch: every ticket and fix worktree starts at its tip) lacks or has otherwise:
/// the untracked ones (not ignored), and those that differ from `from` (staged, modified, or
/// committed on the branch the user has checked out), not deleted, as absolute paths, sorted.
/// Empty when there are none, or when git cannot tell (the prompts then name none); only the
/// untracked ones when `from` cannot be read. Blocks on `git`: call it from a worker.
pub fn planning_docs(project: &Path, from: &str) -> Vec<PathBuf> {
    let git = |args: &[&str]| {
        let git = args.iter().fold(Git { dir: project.to_owned(), args: Vec::new() }, |git, arg| git.a(arg));
        PLANNING_DOCS.iter().fold(git.a("--"), |git, doc| git.a(doc))
    };
    // `-z` lists, as git wrote them: a name's spaces are kept. `--relative`: the diff's paths, like
    // `ls-files`', are from `project` (a subfolder of its repo, maybe).
    let Ok(mut out) = git(&["ls-files", "-z", "--others", "--exclude-standard"]).raw() else { return Vec::new() };
    if let Ok(differ) = git(&["diff", "-z", "--name-only", "--relative", "--diff-filter=d", &format!("refs/heads/{from}")]).raw() {
        out.push_str(&differ);
    }
    let mut docs: Vec<PathBuf> = out.split('\0').filter(|p| !p.is_empty()).map(|p| project.join(p)).filter(|p| p.is_file()).collect();
    docs.sort();
    docs.dedup();
    docs
}

/// The paths `git status` lists in the worktree `dir`: modified, staged, deleted and untracked
/// (an untracked folder as one `dir/`), in git's order, from the worktree's top. Read with `-z`
/// as git wrote them, so a name's spaces are kept and nothing is quoted; a rename or copy is
/// named by its new path. Blocks on `git`: call it from a worker.
pub fn leftovers(dir: &Path) -> Result<Vec<String>> {
    if !dir.is_dir() {
        return Err(GitError(crate::t!("board.git.no_worktree", path = dir.display())));
    }
    let out = Git { dir: dir.to_owned(), args: Vec::new() }.a("status").a("--porcelain").a("-z").a("--untracked-files=normal").raw()?;
    let mut files = Vec::new();
    let mut entries = out.split('\0');
    while let Some(entry) = entries.next() {
        // `XY <path>`; a rename or copy (`R`, `C` in X) is followed by its old path.
        let (Some(status), Some(path)) = (entry.get(..2), entry.get(3..)) else { continue };
        if status.starts_with(['R', 'C']) {
            entries.next();
        }
        if !path.is_empty() {
            files.push(path.to_owned());
        }
    }
    Ok(files)
}

// --- running git ---

/// What a `git` call said.
struct Out {
    ok: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
    /// The first words of the call, for messages.
    command: String,
}

impl Out {
    /// Git's own words for a failure: what it wrote to stderr, else to stdout.
    fn message(&self) -> String {
        let text = if self.stderr.trim().is_empty() { &self.stdout } else { &self.stderr };
        text.trim().to_owned()
    }

    fn error(&self, command: &str) -> GitError {
        GitError(crate::t!("board.git.failed", command = command, message = self.message()))
    }
}

/// A `git -C <dir> <args>` call. The environment keeps git to `dir` (no `GIT_DIR` and the
/// like), never asks for a password, never opens an editor, and takes no optional lock: a
/// `git status` that refreshed the index would hold `index.lock` while the agent working in that
/// worktree runs its own `git merge` or `git add`, which then fails.
struct Git {
    dir: PathBuf,
    args: Vec<OsString>,
}

impl Git {
    fn a(mut self, arg: impl AsRef<OsStr>) -> Git {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    /// The command, with the environment described above.
    fn command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&self.dir)
            .args(&self.args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .env("GIT_EDITOR", "true")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(Stdio::null());
        command
    }

    /// Runs it; `Err` only when git could not be run.
    fn run(&self) -> Result<Out> {
        let out = self.command().output().map_err(|e| GitError(crate::t!("board.git.not_run", error = e)))?;
        Ok(Out {
            ok: out.status.success(),
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).trim().to_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            command: self.args.iter().take(2).map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "),
        })
    }

    /// Runs it; its trimmed stdout, or git's message as the error.
    fn ok(&self) -> Result<String> {
        let out = self.run()?;
        if out.ok { Ok(out.stdout) } else { Err(out.error(&out.command)) }
    }

    /// [`Self::ok`] with stdout as git wrote it (a diff's spaces and last newline kept).
    fn raw(&self) -> Result<String> {
        let out = self.command().output().map_err(|e| GitError(crate::t!("board.git.not_run", error = e)))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let message = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
        let command = self.args.first().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
        Err(GitError(crate::t!("board.git.failed", command = command, message = message)))
    }
}
