//! Review and the bug route's git (S11, T13 unit A), on temp repos: a fix round's branch and
//! worktree handled like a ticket's, the integration branch's diff against the recorded base
//! sha, the diagnose hand-off's facts, and the bug route's start and end without tickets.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use sleipnir_devflow::flow::board::{BranchFacts, Item, MergeOutcome, MergerFacts};
use sleipnir_devflow::flow::review::DiagnoseFacts;
use sleipnir_devflow::flow::worktrees::Repo;

const SLUG: &str = "export-csv";

/// A fresh folder under the system temp folder, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-review-git-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap()
}

/// Runs git in `dir`: its trimmed stdout.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A repo on `main` with one commit and an identity, and an app data folder beside it.
struct Fx {
    _tmp: Tmp,
    project: PathBuf,
    app: PathBuf,
}

fn fixture() -> Fx {
    let tmp = Tmp::new();
    let project = tmp.0.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-q", "-b", "main"]);
    for (k, v) in [("user.name", "Tester"), ("user.email", "tester@example.com"), ("commit.gpgsign", "false")] {
        git(&project, &["config", k, v]);
    }
    std::fs::write(project.join("README.md"), "hello\n").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let app = tmp.0.join("app");
    Fx { _tmp: tmp, project, app }
}

impl Fx {
    fn repo(&self) -> Repo {
        Repo::new(&self.app, &self.project, SLUG).unwrap()
    }

    fn branch_exists(&self, branch: &str) -> bool {
        run(&self.project, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).status.success()
    }
}

fn commit(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", &format!("add {name}")]);
}

// --- a fix round, like a ticket ---

#[test]
fn devflow_review_fix_items_have_their_own_branch_and_worktree() {
    let repo = Repo::new(Path::new("/data/app"), Path::new("/work/app"), SLUG).unwrap();
    assert_eq!(repo.ticket_branch(Item::Fix(1)), "devflow/export-csv/fix");
    assert_eq!(repo.ticket_branch(Item::Fix(2)), "devflow/export-csv/fix-2");
    assert_eq!(repo.ticket_branch(Item::Ticket(3)), "devflow/export-csv/t03");
    assert_eq!(repo.ticket_dir(Item::Fix(1)), Path::new("/data/app/worktrees/app-c2ce8929/export-csv/fix"));
    assert_eq!(repo.ticket_dir(Item::Fix(2)), Path::new("/data/app/worktrees/app-c2ce8929/export-csv/fix-2"));
}

#[test]
fn devflow_review_a_fix_branches_from_the_integration_tip_merges_and_is_cleaned_up() {
    let fx = fixture();
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    commit(&repo.integration_dir(), "merged.txt", "a ticket's work\n");
    let fix = repo.ticket(Item::Fix(1)).unwrap();
    assert_eq!((fix.branch.as_str(), fix.dir.as_path()), ("devflow/export-csv/fix", repo.ticket_dir(Item::Fix(1)).as_path()));
    assert!(fix.dir.join("merged.txt").is_file(), "from the integration tip");
    assert_eq!(repo.branch_facts(Item::Fix(1)).unwrap(), BranchFacts { ahead: 0, clean: true });
    commit(&fix.dir, "fixed.txt", "the review's fix\n");
    assert_eq!(repo.branch_facts(Item::Fix(1)).unwrap(), BranchFacts { ahead: 1, clean: true });
    assert_eq!(repo.merge(Item::Fix(1)), MergeOutcome::Merged);
    assert_eq!(repo.merger_facts(Item::Fix(1)).unwrap(), MergerFacts { merged: true, clean: true });
    assert!(repo.integration_dir().join("fixed.txt").is_file());

    let round2 = repo.ticket(Item::Fix(2)).unwrap();
    assert_eq!(round2.branch, "devflow/export-csv/fix-2");
    assert!(round2.dir.join("fixed.txt").is_file(), "round 2 starts from the merged round 1");

    let cleaned = repo.cleanup(&[Item::Fix(1), Item::Fix(2)]);
    assert_eq!(cleaned.removed, ["fix", "fix-2"]);
    assert!(cleaned.kept.is_empty(), "{:?}", cleaned.kept);
    assert!(!fx.branch_exists("devflow/export-csv/fix") && !repo.ticket_dir(Item::Fix(1)).exists());
}

// --- the diff ---

#[test]
fn devflow_review_the_diff_is_the_integration_branch_against_the_base_sha() {
    let fx = fixture();
    let repo = fx.repo();
    let started = repo.start_build("main").unwrap();
    assert_eq!(repo.diff(&started.base_sha).unwrap(), "", "nothing yet");
    commit(&repo.integration_dir(), "a.txt", "one\n\n");
    std::fs::write(repo.integration_dir().join("README.md"), "uncommitted\n").unwrap();
    // A user's config that colours output or runs a program to diff is not used.
    git(&fx.project, &["config", "color.ui", "always"]);
    git(&fx.project, &["config", "diff.external", "/no/such/program"]);
    // The base branch moving on does not change the fixed point.
    commit(&fx.project, "later.txt", "on main\n");

    let diff = repo.diff(&started.base_sha).unwrap();
    assert!(diff.starts_with("diff --git a/a.txt b/a.txt\n"), "{diff}");
    assert!(diff.contains("\n+one\n+\n"), "the committed tip, its blank line kept: {diff:?}");
    assert!(diff.ends_with('\n'));
    assert!(!diff.contains("uncommitted") && !diff.contains("later.txt"), "{diff}");
    assert!(!diff.contains('\u{1b}'), "no colour");

    for bad in ["", "-p", "main", "HEAD~1", "abc def"] {
        assert!(repo.diff(bad).is_err(), "{bad:?} is not a sha");
    }
}

#[test]
fn devflow_review_the_diff_after_a_new_base_holds_only_the_integration_branchs_own_changes() {
    let fx = fixture();
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    commit(&repo.integration_dir(), "a.txt", "one\n");
    // The user commits on main during review, then "Use new base" re-records the sha.
    commit(&fx.project, "later.txt", "on main\n");
    let new_base = repo.base_sha("main").unwrap();
    // A user's config that drops or renames the a/ b/ prefixes is not used.
    git(&fx.project, &["config", "diff.noprefix", "true"]);
    git(&fx.project, &["config", "diff.mnemonicPrefix", "true"]);
    let diff = repo.diff(&new_base).unwrap();
    assert!(!diff.contains("later.txt"), "the new base's own commits are not shown as removed: {diff}");
    assert!(diff.starts_with("diff --git a/a.txt b/a.txt\n"), "{diff}");
    // Diagnose's count is still the integration branch's own commits after a new base.
    assert!(repo.diagnose_facts(&new_base).unwrap().ahead);
}

// --- the bug route ---

#[test]
fn devflow_review_diagnose_facts_see_commits_dirt_and_the_branch() {
    let fx = fixture();
    let repo = fx.repo();
    let started = repo.start_build("main").unwrap();
    let integration = repo.integration_dir();
    let facts = |ahead, dirty, on_branch| DiagnoseFacts { ahead, dirty, on_branch, design_change: None };
    assert_eq!(repo.diagnose_facts(&started.base_sha).unwrap(), facts(false, false, true), "no commits");
    commit(&integration, "fix.txt", "fixed\n");
    assert_eq!(repo.diagnose_facts(&started.base_sha).unwrap(), facts(true, false, true));
    std::fs::write(integration.join("stray.txt"), "x\n").unwrap();
    assert_eq!(repo.diagnose_facts(&started.base_sha).unwrap(), facts(true, true, true), "an untracked file");
    std::fs::remove_file(integration.join("stray.txt")).unwrap();
    git(&integration, &["checkout", "-q", "--detach"]);
    assert!(!repo.diagnose_facts(&started.base_sha).unwrap().on_branch, "detached");
    assert!(repo.diagnose_facts("-x").is_err());
}

#[test]
fn devflow_review_the_bug_route_starts_and_ends_without_tickets() {
    let fx = fixture();
    let repo = fx.repo();
    let base = git(&fx.project, &["rev-parse", "main"]);
    let started = repo.start_build("main").unwrap();
    assert_eq!(started.base_sha, base);
    assert_eq!(started.integration.branch, "devflow/export-csv/integration");
    assert!(repo.integration_dir().join("README.md").is_file());
    commit(&repo.integration_dir(), "fix.txt", "fixed\n");
    let tip = git(&fx.project, &["rev-parse", "devflow/export-csv/integration"]);

    // D24: at done a clean integration worktree is removed and its branch kept.
    let done = repo.finish();
    assert_eq!(done.removed, ["integration"]);
    assert!(!repo.integration_dir().exists());
    assert_eq!(git(&fx.project, &["rev-parse", "devflow/export-csv/integration"]), tip, "the PR source is kept");
    assert_eq!(git(&fx.project, &["rev-parse", "main"]), base, "main untouched");
}
