//! The board's git (S10, T12 unit A), on temp repos: the integration and ticket worktrees, the
//! facts the hand-offs read, merging and its refusals, and safe cleanup. Devflow writes only
//! `refs/heads/devflow/<slug>/*` and never touches the base branch or the user's checkout.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::board::{self, BranchFacts, Facts, Gate, MergeOutcome, MergerFacts};
use sleipnir_devflow::flow::worktrees::{self, Repo};
use sleipnir_devflow::session::saved::{FlowRecord, SessionRecord, TicketRecord, TicketState};

const SLUG: &str = "export-csv";

/// A fresh folder under the system temp folder, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-board-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs git in `dir` as the tests' own user (an identity on the command line, no global
/// config): its trimmed stdout.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        // Plain git, as an agent runs it: the index test's control relies on it.
        .env_remove("GIT_OPTIONAL_LOCKS")
        .output()
        .unwrap()
}

/// A repo on `base` with one commit and an identity in its config, which devflow's own merge
/// commits need; and an app data folder beside it.
struct Fx {
    _tmp: Tmp,
    project: PathBuf,
    app: PathBuf,
    base: String,
}

fn fixture(base: &str) -> Fx {
    let tmp = Tmp::new();
    let project = tmp.0.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-q", "-b", base]);
    for (k, v) in [("user.name", "Tester"), ("user.email", "tester@example.com"), ("commit.gpgsign", "false")] {
        git(&project, &["config", k, v]);
    }
    std::fs::write(project.join("README.md"), "hello\n").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let app = tmp.0.join("app");
    Fx { _tmp: tmp, project, app, base: base.to_owned() }
}

impl Fx {
    fn repo(&self) -> Repo {
        Repo::new(&self.app, &self.project, SLUG).unwrap()
    }

    fn sha(&self, reference: &str) -> String {
        git(&self.project, &["rev-parse", reference])
    }

    /// Commits `name` with `text` in `dir`.
    fn commit(&self, dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).unwrap();
        git(dir, &["add", name]);
        git(dir, &["commit", "-q", "-m", &format!("add {name}")]);
    }
}

fn clean(dir: &Path) -> bool {
    git(dir, &["status", "--porcelain"]).is_empty() && !run(dir, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).status.success()
}

/// Everything under `refs/heads/` that is not Devflow's.
fn other_refs(project: &Path) -> String {
    git(project, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads/", "--exclude=refs/heads/devflow/"])
}

// --- layout ---

#[test]
fn devflow_board_repo_id_is_the_folder_name_and_eight_hex_digits_of_a_hash_of_the_path() {
    assert_eq!(worktrees::repo_id(Path::new("/work/app")), "app-c2ce8929");
    assert_eq!(worktrees::repo_id(Path::new("/work/other/app")).len(), "app-".len() + 8);
    assert_ne!(worktrees::repo_id(Path::new("/work/other/app")), worktrees::repo_id(Path::new("/work/app")), "two folders of one name differ");
    assert_eq!(worktrees::repo_id(Path::new("/work/app")), worktrees::repo_id(Path::new("/work/app")), "stable");
    let odd = worktrees::repo_id(Path::new("/work/my app/../ünï"));
    assert!(odd.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)), "{odd}: safe in a path");
    assert!(worktrees::repo_id(Path::new("/")).starts_with("repo-"), "a folder without a name");
}

#[test]
fn devflow_board_the_layout_follows_the_spec() {
    let repo = Repo::new(Path::new("/data/app"), Path::new("/work/app"), SLUG).unwrap();
    assert_eq!(repo.integration_branch(), "devflow/export-csv/integration");
    assert_eq!(repo.ticket_branch(1), "devflow/export-csv/t01");
    assert_eq!(repo.ticket_branch(12), "devflow/export-csv/t12");
    assert_eq!(repo.integration_dir(), Path::new("/data/app/worktrees/app-c2ce8929/export-csv/integration"));
    assert_eq!(repo.ticket_dir(2), Path::new("/data/app/worktrees/app-c2ce8929/export-csv/t02"));
}

#[test]
fn devflow_board_names_that_could_be_read_as_options_or_escape_the_folder_are_refused() {
    let fx = fixture("main");
    for bad in ["", "-x", "--force", "a/b", "..", ".hidden", "a..b", "a b", "a\nb", "x.lock", "a~b"] {
        assert!(Repo::new(&fx.app, &fx.project, bad).is_err(), "slug {bad:?}");
    }
    for good in ["export-csv", "a", "fix-2", "v1.2", "A_b"] {
        assert!(Repo::new(&fx.app, &fx.project, good).is_ok(), "slug {good:?}");
    }
    let repo = fx.repo();
    assert!(repo.base_sha("-main").is_err());
    assert!(repo.start_build("--orphan").is_err());
    assert!(!fx.app.exists(), "nothing was made");
}

// --- start build ---

#[test]
fn devflow_board_start_build_records_the_base_sha_and_makes_integration_and_t01() {
    for base in ["main", "master"] {
        let fx = fixture(base);
        let repo = fx.repo();
        let before = fx.sha(&format!("refs/heads/{base}"));
        assert_eq!(repo.base_sha(base).unwrap(), before);
        let started = repo.start_build(base).unwrap();
        assert_eq!(started.base_sha, before);
        assert_eq!(started.integration.branch, "devflow/export-csv/integration");
        assert_eq!(started.integration.dir, repo.integration_dir());
        assert_eq!(fx.sha("refs/heads/devflow/export-csv/integration"), before, "integration starts at the base's sha");
        assert_eq!(
            git(&started.integration.dir, &["symbolic-ref", "--short", "HEAD"]),
            "devflow/export-csv/integration",
            "on the branch, not detached"
        );

        // Ticket 1: its branch from the integration tip, in its own worktree.
        fx.commit(&started.integration.dir, "seed.txt", "seed\n");
        let t1 = repo.ticket(1).unwrap();
        assert_eq!((t1.branch.as_str(), t1.dir.as_path()), ("devflow/export-csv/t01", repo.ticket_dir(1).as_path()));
        assert_eq!(fx.sha("refs/heads/devflow/export-csv/t01"), fx.sha("refs/heads/devflow/export-csv/integration"), "from integration's tip");
        assert_eq!(git(&t1.dir, &["symbolic-ref", "--short", "HEAD"]), "devflow/export-csv/t01");
        assert!(t1.dir.join("seed.txt").is_file());
        assert!(t1.dir.starts_with(fx.app.join("worktrees")));
        assert_eq!(fx.sha(&format!("refs/heads/{base}")), before, "{base} is untouched");
    }
}

#[test]
fn devflow_board_start_build_and_ticket_are_idempotent_so_retry_reuses_them() {
    let fx = fixture("main");
    let repo = fx.repo();
    let first = repo.start_build("main").unwrap();
    let t1 = repo.ticket(1).unwrap();
    fx.commit(&t1.dir, "work.txt", "done\n");
    std::fs::write(t1.dir.join("scratch.txt"), "half-done\n").unwrap();
    let tip = fx.sha("refs/heads/devflow/export-csv/t01");
    // A second call changes nothing: not the branch, not the worktree, not what is in it.
    assert_eq!(repo.start_build("main").unwrap(), first);
    assert_eq!(repo.ticket(1).unwrap(), t1);
    assert_eq!(fx.sha("refs/heads/devflow/export-csv/t01"), tip);
    assert!(t1.dir.join("scratch.txt").is_file());
    // A worktree folder lost from disk is made again on the branch's own work.
    std::fs::remove_dir_all(&t1.dir).unwrap();
    let again = repo.ticket(1).unwrap();
    assert_eq!(again, t1);
    assert!(again.dir.join("work.txt").is_file(), "the branch's commits are back");
    assert_eq!(fx.sha("refs/heads/devflow/export-csv/t01"), tip);
}

#[test]
fn devflow_board_a_ticket_needs_the_integration_branch_first() {
    let fx = fixture("main");
    let err = fx.repo().ticket(1).unwrap_err();
    assert!(err.to_string().contains("no integration"), "{err}");
    assert!(fx.sha("refs/heads/main").len() >= 40);
    assert!(git(&fx.project, &["for-each-ref", "refs/heads/devflow/"]).is_empty(), "no branch was made");
}

#[test]
fn devflow_board_a_base_branch_that_is_not_there_is_an_error() {
    let fx = fixture("main");
    let err = fx.repo().start_build("nope").unwrap_err();
    assert!(err.to_string().contains("nope"), "{err}");
    assert!(git(&fx.project, &["for-each-ref", "refs/heads/devflow/"]).is_empty());
}

// --- facts for the hand-offs ---

#[test]
fn devflow_board_branch_facts_count_commits_ahead_and_see_dirt() {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    let t1 = repo.ticket(1).unwrap();
    assert_eq!(repo.branch_facts(1).unwrap(), BranchFacts { ahead: 0, clean: true }, "no commits");
    fx.commit(&t1.dir, "a.txt", "a\n");
    fx.commit(&t1.dir, "b.txt", "b\n");
    assert_eq!(repo.branch_facts(1).unwrap(), BranchFacts { ahead: 2, clean: true });
    std::fs::write(t1.dir.join("a.txt"), "changed\n").unwrap();
    assert_eq!(repo.branch_facts(1).unwrap(), BranchFacts { ahead: 2, clean: false }, "a modified file");
    git(&t1.dir, &["checkout", "--", "a.txt"]);
    std::fs::write(t1.dir.join("new.txt"), "x\n").unwrap();
    assert!(!repo.branch_facts(1).unwrap().clean, "an untracked file");
    assert!(repo.branch_facts(7).is_err(), "no such worktree");
}

/// An implementer's Idle as the build worker reads it: the branch's facts, the files left.
fn idle(repo: &Repo, n: u32) -> board::Verdict {
    board::branch_idle_named(repo.branch_facts(n).unwrap(), &repo.leftovers(n).unwrap())
}

#[test]
fn devflow_board_leftovers_an_untracked_cargo_lock_waits_named_until_it_is_ignored() {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    let t1 = repo.ticket(1).unwrap();
    fx.commit(&t1.dir, "lib.rs", "pub fn f() {}\n");
    std::fs::write(t1.dir.join("Cargo.lock"), "# lock\n").unwrap();
    let want = board::Verdict { state: TicketState::Waiting, reason: Some("uncommitted changes: Cargo.lock".into()) };
    assert_eq!(idle(&repo, 1), want, "commits, and an untracked Cargo.lock");
    // Ignored, in a commit: review, then merged, done.
    fx.commit(&t1.dir, ".gitignore", "Cargo.lock\n");
    assert_eq!(repo.leftovers(1).unwrap(), Vec::<String>::new());
    assert_eq!(idle(&repo, 1), board::Verdict { state: TicketState::Review, reason: None });
    assert_eq!(board::merge_verdict(&repo.merge(1)).state, TicketState::Done);
}

#[test]
fn devflow_board_reading_a_worktree_never_rewrites_its_index_which_would_lock_out_an_agents_git() {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    let t1 = repo.ticket(1).unwrap();
    let index = PathBuf::from(git(&t1.dir, &["rev-parse", "--path-format=absolute", "--git-path", "index"]));
    // The same content with another mtime: a plain `git status` refreshes the index's stat data,
    // writing it under index.lock, and an agent's `git merge` or `git add` then fails.
    let readme = std::fs::File::options().write(true).open(t1.dir.join("README.md")).unwrap();
    readme.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000)).unwrap();
    let before = std::fs::read(&index).unwrap();
    assert!(repo.branch_facts(1).unwrap().clean);
    assert_eq!(repo.leftovers(1).unwrap(), Vec::<String>::new());
    assert_eq!(std::fs::read(&index).unwrap(), before, "devflow's git status rewrote the index");
    git(&t1.dir, &["status", "--porcelain"]);
    assert_ne!(std::fs::read(&index).unwrap(), before, "a plain git status would have");
}

#[test]
fn devflow_board_leftovers_name_paths_with_spaces_renames_and_at_most_ten() {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    let t1 = repo.ticket(1).unwrap();
    fx.commit(&t1.dir, "old name.txt", "o\n");
    std::fs::write(t1.dir.join("Cargo.lock"), "# lock\n").unwrap();
    std::fs::write(t1.dir.join("my notes.txt"), "n\n").unwrap();
    git(&t1.dir, &["mv", "old name.txt", "new name.txt"]);
    let mut files = repo.leftovers(1).unwrap();
    files.sort();
    assert_eq!(files, ["Cargo.lock", "my notes.txt", "new name.txt"], "git's names, spaces kept; a rename by its new name");
    let reason = idle(&repo, 1).reason.unwrap();
    assert!(reason.starts_with("uncommitted changes: ") && reason.contains("my notes.txt") && reason.contains("new name.txt"), "{reason}");
    // Committed: review.
    git(&t1.dir, &["add", "-A"]);
    git(&t1.dir, &["commit", "-q", "-m", "all"]);
    assert_eq!(idle(&repo, 1).state, TicketState::Review);
    // Thirteen files: ten named, then how many more.
    for n in 1..=13 {
        std::fs::write(t1.dir.join(format!("f{n:02}.txt")), "x\n").unwrap();
    }
    let reason = idle(&repo, 1).reason.unwrap();
    assert_eq!(reason, "uncommitted changes: f01.txt, f02.txt, f03.txt, f04.txt, f05.txt, f06.txt, f07.txt, f08.txt, f09.txt, f10.txt and 3 more");
}

#[test]
fn devflow_board_the_integration_tip_merged_into_a_ticket_is_not_ahead() {
    let fx = fixture("main");
    let repo = fx.repo();
    let integration = repo.start_build("main").unwrap().integration;
    let t1 = repo.ticket(1).unwrap();
    fx.commit(&integration.dir, "other.txt", "o\n");
    git(&t1.dir, &["merge", "-q", "--no-edit", "refs/heads/devflow/export-csv/integration"]);
    assert_eq!(repo.branch_facts(1).unwrap(), BranchFacts { ahead: 0, clean: true }, "merging the tip in is not work");
}

// --- merging ---

/// A build with tickets 1 and 2 each committing `file_N.txt`.
fn two_tickets(fx: &Fx) -> Repo {
    let repo = fx.repo();
    repo.start_build(&fx.base).unwrap();
    for n in 1..=2 {
        let t = repo.ticket(n).unwrap();
        fx.commit(&t.dir, &format!("file_{n}.txt"), &format!("{n}\n"));
    }
    repo
}

#[test]
fn devflow_board_a_merge_is_a_no_ff_commit_in_the_integration_worktree() {
    let fx = fixture("main");
    let repo = two_tickets(&fx);
    let main_before = fx.sha("refs/heads/main");
    let checkout_head = fx.sha("HEAD");
    assert_eq!(repo.merge(1), MergeOutcome::Merged);
    let integration = repo.integration_dir();
    assert!(integration.join("file_1.txt").is_file());
    assert!(!fx.project.join("file_1.txt").exists(), "never in the user's checkout");
    let parents = git(&integration, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3, "a merge commit, not a fast-forward: {parents}");
    assert_eq!(repo.merger_facts(1).unwrap(), MergerFacts { merged: true, clean: true }, "merged, and nothing is left in the worktree");
    assert_eq!(repo.merge(1), MergeOutcome::Merged, "merging again is a no-op");
    assert_eq!((fx.sha("refs/heads/main"), fx.sha("HEAD")), (main_before, checkout_head));
}

#[test]
fn devflow_board_a_conflict_is_aborted_with_integration_clean_and_the_ticket_waiting() {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    let (t1, t2) = (repo.ticket(1).unwrap(), repo.ticket(2).unwrap());
    fx.commit(&t1.dir, "README.md", "from one\n");
    fx.commit(&t2.dir, "README.md", "from two\n");
    assert_eq!(repo.merge(1), MergeOutcome::Merged);
    let tip = git(&repo.integration_dir(), &["rev-parse", "HEAD"]);
    assert_eq!(repo.merge(2), MergeOutcome::Conflict);
    assert!(clean(&repo.integration_dir()), "aborted: no markers, no MERGE_HEAD");
    assert_eq!(git(&repo.integration_dir(), &["rev-parse", "HEAD"]), tip, "integration did not move");
    assert_eq!(repo.integration_clean(), Ok(true));
    assert_eq!(std::fs::read_to_string(repo.integration_dir().join("README.md")).unwrap(), "from one\n");
    let verdict = board::merge_verdict(&MergeOutcome::Conflict);
    assert_eq!((verdict.state, verdict.reason.as_deref()), (TicketState::Waiting, Some("merge conflict")));
    assert_eq!(repo.merger_facts(2).unwrap(), MergerFacts { merged: false, clean: true });
}

#[cfg(unix)]
fn hook(fx: &Fx, name: &str, body: &str) {
    let dir = fx.project.join(".git").join("hooks");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn devflow_board_a_merge_a_hook_refuses_is_aborted_and_reports_gits_message() {
    let fx = fixture("main");
    let repo = two_tickets(&fx);
    hook(&fx, "pre-merge-commit", "echo 'merging is closed today' >&2\nexit 1");
    let tip = git(&repo.integration_dir(), &["rev-parse", "HEAD"]);
    let outcome = repo.merge(1);
    let MergeOutcome::Failed(message) = &outcome else { panic!("{outcome:?}") };
    assert!(message.contains("merging is closed today"), "git's message: {message:?}");
    assert!(clean(&repo.integration_dir()), "no MERGE_HEAD left");
    assert_eq!(git(&repo.integration_dir(), &["rev-parse", "HEAD"]), tip);
    let verdict = board::merge_verdict(&outcome);
    assert_eq!((verdict.state, verdict.reason.as_deref()), (TicketState::Waiting, Some(message.as_str())));
    assert!(!repo.integration_dir().join("file_1.txt").exists());
}

#[test]
fn devflow_board_no_committer_identity_is_a_failure_with_gits_message_and_no_invented_identity() {
    let fx = fixture("main");
    let repo = two_tickets(&fx);
    // An empty name in the repo's own config wins over any global one, and git refuses it.
    git(&fx.project, &["config", "user.name", ""]);
    let tip = git(&repo.integration_dir(), &["rev-parse", "HEAD"]);
    let outcome = repo.merge(1);
    let MergeOutcome::Failed(message) = &outcome else { panic!("{outcome:?}") };
    assert!(message.to_lowercase().contains("ident"), "git's message: {message:?}");
    assert!(clean(&repo.integration_dir()));
    assert_eq!(git(&repo.integration_dir(), &["rev-parse", "HEAD"]), tip);
}

#[test]
fn devflow_board_a_merge_never_starts_over_an_unfinished_merge_nor_aborts_it() {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    let (t1, t2) = (repo.ticket(1).unwrap(), repo.ticket(2).unwrap());
    fx.commit(&t1.dir, "README.md", "from one\n");
    fx.commit(&t2.dir, "README.md", "from two\n");
    assert_eq!(repo.merge(1), MergeOutcome::Merged);
    // A merger's conflict, left in the worktree.
    assert!(!run(&repo.integration_dir(), &["merge", "--no-ff", "refs/heads/devflow/export-csv/t02"]).status.success());
    let outcome = repo.merge(2);
    assert!(matches!(outcome, MergeOutcome::Failed(_)), "{outcome:?}");
    assert!(run(&repo.integration_dir(), &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).status.success(), "the merger's work is left alone");
    assert_eq!(repo.integration_clean(), Ok(false));
}

#[test]
fn devflow_board_two_tickets_in_review_merge_one_after_the_other_and_none_while_a_merger_works() {
    let fx = fixture("main");
    let repo = two_tickets(&fx);
    let ticket = |n: u32| TicketRecord { id: board::ticket_id(n), state: TicketState::Running, reason: None };
    let mut flows = [FlowRecord { slug: SLUG.into(), tickets: vec![ticket(1), ticket(2)], ..FlowRecord::default() }];
    // t02's implementer goes Idle first, then t01's.
    for n in [2, 1] {
        let verdict = board::branch_idle(repo.branch_facts(n).unwrap());
        board::apply(&mut flows[0], &board::ticket_id(n), verdict);
    }
    assert_eq!(flows[0].merge_queue, ["t02", "t01"]);
    let facts = |flow: &FlowRecord| Facts {
        base_sha: flow.base_sha.clone(),
        gate: Gate { merging: false, integration_clean: repo.integration_clean().unwrap() },
    };
    let set = sleipnir_devflow::flow::tickets::Tickets::default();

    // A merger works in integration: nothing merges.
    flows[0].sessions.push(SessionRecord {
        id: "m".into(),
        role: Role::Merger,
        dir: repo.integration_dir(),
        ticket: Some("t09".into()),
        state: "working".into(),
    });
    let f = facts(&flows[0]);
    assert_eq!(board::plan(&mut flows, 0, &set, &f).merge, None);
    flows[0].sessions[0].state = "idle".into();

    // Then one at a time, in arrival order.
    for (n, want_next) in [(2, Some("t01")), (1, None)] {
        let f = facts(&flows[0]);
        let id = board::plan(&mut flows, 0, &set, &f).merge.unwrap();
        assert_eq!(id, board::ticket_id(n), "arrival order");
        let outcome = repo.merge(n);
        assert_eq!(outcome, MergeOutcome::Merged);
        board::apply(&mut flows[0], &id, board::merge_verdict(&outcome));
        let f = facts(&flows[0]);
        assert_eq!(board::plan(&mut flows, 0, &set, &f).merge.as_deref(), want_next);
    }
    assert!(repo.integration_dir().join("file_1.txt").is_file() && repo.integration_dir().join("file_2.txt").is_file());
    let log = git(&repo.integration_dir(), &["log", "--merges", "--format=%s"]);
    assert_eq!(log.lines().collect::<Vec<_>>(), ["Merge devflow/export-csv/t01", "Merge devflow/export-csv/t02"], "newest first: t02 then t01");
}

// --- the merger's Idle ---

#[test]
fn devflow_board_merger_facts_merged_unmerged_and_dirty() {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    let (t1, t2) = (repo.ticket(1).unwrap(), repo.ticket(2).unwrap());
    fx.commit(&t1.dir, "README.md", "from one\n");
    fx.commit(&t2.dir, "README.md", "from two\n");
    assert_eq!(repo.merger_facts(1).unwrap(), MergerFacts { merged: false, clean: true }, "not merged yet");
    assert_eq!(repo.merge(1), MergeOutcome::Merged);
    let good = repo.merger_facts(1).unwrap();
    assert_eq!(good, MergerFacts { merged: true, clean: true });
    assert_eq!(board::merger_idle(good).verdict.state, TicketState::Done);

    // The merger stopped in the middle of t02's conflict: not merged, MERGE_HEAD left.
    assert!(!run(&repo.integration_dir(), &["merge", "--no-ff", "refs/heads/devflow/export-csv/t02"]).status.success());
    let stuck = repo.merger_facts(2).unwrap();
    assert_eq!(stuck, MergerFacts { merged: false, clean: false });
    let verdict = board::merger_idle(stuck);
    assert_eq!((verdict.verdict.state, verdict.pause), (TicketState::Waiting, true));

    // Resolved and committed: merged and clean again. A stray file makes it dirty.
    std::fs::write(repo.integration_dir().join("README.md"), "both\n").unwrap();
    git(&repo.integration_dir(), &["add", "README.md"]);
    git(&repo.integration_dir(), &["commit", "-q", "--no-edit"]);
    assert_eq!(repo.merger_facts(2).unwrap(), MergerFacts { merged: true, clean: true });
    std::fs::write(repo.integration_dir().join("stray.txt"), "x\n").unwrap();
    assert_eq!(repo.merger_facts(2).unwrap(), MergerFacts { merged: true, clean: false });
    assert_eq!(repo.integration_clean(), Ok(false));
}

// --- the base branch ---

#[test]
fn devflow_board_a_base_that_moved_during_the_build_is_seen_and_use_new_base_goes_on() {
    let fx = fixture("main");
    let repo = fx.repo();
    let started = repo.start_build("main").unwrap();
    let mut flow = FlowRecord { slug: SLUG.into(), base_branch: "main".into(), base_sha: started.base_sha, ..FlowRecord::default() };
    assert_eq!(board::base_moved(&flow, &repo.base_sha("main").unwrap()), None);
    // The user commits on the base branch, in their own checkout: normal.
    fx.commit(&fx.project, "mine.txt", "mine\n");
    let now = repo.base_sha("main").unwrap();
    assert_eq!(board::base_moved(&flow, &now).as_deref(), Some("the base branch moved"));
    flow.waiting = board::base_moved(&flow, &now);
    board::use_new_base(&mut flow, &now);
    assert_eq!((flow.base_sha.as_str(), flow.waiting.as_deref()), (now.as_str(), None));
    assert_eq!(board::base_moved(&flow, &now), None, "and the flow goes on");
}

#[test]
fn devflow_board_a_base_that_moved_before_start_build_is_not_checked() {
    let fx = fixture("main");
    let repo = fx.repo();
    let flow = FlowRecord { slug: SLUG.into(), base_branch: "main".into(), ..FlowRecord::default() };
    fx.commit(&fx.project, "mine.txt", "mine\n");
    assert_eq!(board::base_moved(&flow, &repo.base_sha("main").unwrap()), None, "nothing is recorded yet");
    // Start build records whatever the base is then.
    let started = repo.start_build("main").unwrap();
    assert_eq!(started.base_sha, fx.sha("refs/heads/main"));
}

// --- cleanup ---

/// A build with tickets 1 (merged, clean), 2 (merged, dirty), 3 (not merged), 4 (merged, its
/// worktree folder gone) and 5 (never given a worktree).
fn cleanup_fixture() -> (Fx, Repo) {
    let fx = fixture("main");
    let repo = fx.repo();
    repo.start_build("main").unwrap();
    for n in 1..=4 {
        let t = repo.ticket(n).unwrap();
        fx.commit(&t.dir, &format!("file_{n}.txt"), "x\n");
    }
    for n in [1, 2, 4] {
        assert_eq!(repo.merge(n), MergeOutcome::Merged);
    }
    std::fs::write(repo.ticket_dir(2).join("scratch.txt"), "unsaved\n").unwrap();
    std::fs::remove_dir_all(repo.ticket_dir(4)).unwrap();
    (fx, repo)
}

fn branch_exists(fx: &Fx, branch: &str) -> bool {
    run(&fx.project, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).status.success()
}

#[test]
fn devflow_board_cleanup_removes_a_clean_merged_worktree_and_its_branch_and_keeps_the_rest() {
    let (fx, repo) = cleanup_fixture();
    let result = repo.cleanup(&[1, 2, 3, 4, 5]);
    assert_eq!(result.removed, ["t01", "t04"]);
    let kept: Vec<(&str, &str)> = result.kept.iter().map(|k| (k.what.as_str(), k.reason.as_str())).collect();
    assert_eq!(kept, [("t02", "it has uncommitted changes"), ("t03", "its branch is not merged into the integration branch"),]);
    // t01: folder and branch gone. t04: no folder, its merged branch deleted.
    assert!(!repo.ticket_dir(1).exists() && !branch_exists(&fx, "devflow/export-csv/t01"));
    assert!(!branch_exists(&fx, "devflow/export-csv/t04"));
    // t02 (dirty, though merged) and t03 (clean, unmerged): untouched.
    assert!(repo.ticket_dir(2).join("scratch.txt").is_file() && branch_exists(&fx, "devflow/export-csv/t02"));
    assert!(repo.ticket_dir(3).is_dir() && branch_exists(&fx, "devflow/export-csv/t03"));
    // Never the integration branch, never the base.
    assert!(branch_exists(&fx, "devflow/export-csv/integration") && branch_exists(&fx, "main"));
    assert!(repo.integration_dir().is_dir());
    // Running it again changes nothing more.
    let again = repo.cleanup(&[1, 2, 3, 4, 5]);
    assert!(again.removed.is_empty() && again.kept.len() == 2, "{again:?}");
}

#[test]
fn devflow_board_cleanup_keeps_a_merged_worktree_with_a_tracked_change_and_never_forces() {
    let (fx, repo) = cleanup_fixture();
    // A tracked change in a merged worktree is dirty too.
    std::fs::write(repo.ticket_dir(1).join("file_1.txt"), "edited\n").unwrap();
    let result = repo.cleanup(&[1]);
    assert!(result.removed.is_empty());
    assert_eq!(result.kept.len(), 1);
    assert!(branch_exists(&fx, "devflow/export-csv/t01"));
    assert_eq!(std::fs::read_to_string(repo.ticket_dir(1).join("file_1.txt")).unwrap(), "edited\n", "never forced");
}

#[test]
fn devflow_board_at_flow_done_a_clean_integration_worktree_is_removed_and_its_branch_kept() {
    let (fx, repo) = cleanup_fixture();
    let result = repo.finish();
    assert_eq!(result.removed, ["integration"]);
    assert!(result.kept.is_empty());
    assert!(!repo.integration_dir().exists(), "the worktree is gone");
    assert!(branch_exists(&fx, "devflow/export-csv/integration"), "its branch is the user's PR source");
    assert_eq!(git(&fx.project, &["worktree", "list", "--porcelain"]).matches("integration").count(), 0, "and unregistered");
}

#[test]
fn devflow_board_at_flow_done_a_dirty_integration_worktree_is_kept() {
    let (fx, repo) = cleanup_fixture();
    std::fs::write(repo.integration_dir().join("stray.txt"), "x\n").unwrap();
    let result = repo.finish();
    assert!(result.removed.is_empty());
    let kept: Vec<(&str, &str)> = result.kept.iter().map(|k| (k.what.as_str(), k.reason.as_str())).collect();
    assert_eq!(kept, [("integration", "it has uncommitted changes")]);
    assert!(repo.integration_dir().join("stray.txt").is_file());
    assert!(branch_exists(&fx, "devflow/export-csv/integration"));
}

#[test]
fn devflow_board_cleanup_without_an_integration_worktree_keeps_everything() {
    let (fx, repo) = cleanup_fixture();
    assert_eq!(repo.finish().removed, ["integration"]);
    let result = repo.cleanup(&[1, 3]);
    assert!(result.removed.is_empty(), "branch -d runs with the integration worktree as cwd, and there is none");
    assert_eq!(result.kept.len(), 2);
    assert!(branch_exists(&fx, "devflow/export-csv/t01") && repo.ticket_dir(1).is_dir());
}

// --- the base branch's sha, through all of it ---

#[test]
fn devflow_board_the_base_branch_and_the_users_checkout_are_untouched_with_main_and_with_master() {
    for base in ["main", "master"] {
        let fx = fixture(base);
        fx.commit(&fx.project, "second.txt", "2\n");
        std::fs::write(fx.project.join("wip.txt"), "uncommitted work\n").unwrap();
        let (base_before, head_before, refs_before) = (fx.sha(&format!("refs/heads/{base}")), fx.sha("HEAD"), other_refs(&fx.project));
        let status_before = git(&fx.project, &["status", "--porcelain"]);

        let repo = fx.repo();
        repo.start_build(base).unwrap();
        let (t1, t2) = (repo.ticket(1).unwrap(), repo.ticket(2).unwrap());
        fx.commit(&t1.dir, "a.txt", "a\n");
        fx.commit(&t2.dir, "README.md", "from two\n");
        fx.commit(&t1.dir, "README.md", "from one\n");
        assert_eq!(repo.merge(1), MergeOutcome::Merged);
        assert_eq!(repo.merge(2), MergeOutcome::Conflict);
        repo.branch_facts(1).unwrap();
        repo.merger_facts(2).unwrap();
        repo.cleanup(&[1, 2]);
        repo.finish();

        assert_eq!(fx.sha(&format!("refs/heads/{base}")), base_before, "{base}'s sha");
        assert_eq!(fx.sha("HEAD"), head_before, "the checkout's HEAD");
        assert_eq!(git(&fx.project, &["symbolic-ref", "--short", "HEAD"]), base);
        assert_eq!(git(&fx.project, &["status", "--porcelain"]), status_before, "the checkout's files and index");
        assert_eq!(other_refs(&fx.project), refs_before, "no ref outside devflow/<slug>/*");
        assert_eq!(std::fs::read_to_string(fx.project.join("wip.txt")).unwrap(), "uncommitted work\n");
        assert!(!fx.project.join("a.txt").exists());
        let devflow: Vec<String> =
            git(&fx.project, &["for-each-ref", "--format=%(refname)", "refs/heads/devflow/"]).lines().map(str::to_owned).collect();
        assert!(devflow.iter().all(|r| r.starts_with("refs/heads/devflow/export-csv/")), "{devflow:?}");
    }
}

#[test]
fn devflow_board_a_worktree_not_on_its_own_branch_is_never_merged_into_nor_handed_off() {
    let fx = fixture("main");
    let repo = two_tickets(&fx);
    let integration = repo.integration_dir();
    // An agent checks the user's main out in the integration worktree (git allows it once the
    // user's own checkout is on another branch): devflow's merge must not land on main.
    git(&fx.project, &["checkout", "-q", "-b", "side"]);
    git(&integration, &["checkout", "-q", "main"]);
    let main = fx.sha("refs/heads/main");
    assert!(matches!(repo.merge(1), MergeOutcome::Failed(_)), "refused on main");
    assert_eq!(fx.sha("refs/heads/main"), main, "main did not move");
    assert!(repo.integration_clean().is_err(), "the queue merges nothing");
    assert!(repo.merger_facts(1).is_err(), "a merger's Idle there is not done");
    let finish = repo.finish();
    assert!(finish.removed.is_empty() && finish.kept.len() == 1 && integration.is_dir(), "kept: {finish:?}");
    // A detached HEAD: a merge would move no branch, yet say merged.
    git(&integration, &["checkout", "-q", "--detach", "refs/heads/devflow/export-csv/integration"]);
    let tip = fx.sha("refs/heads/devflow/export-csv/integration");
    assert!(matches!(repo.merge(1), MergeOutcome::Failed(_)), "refused detached");
    assert_eq!(fx.sha("refs/heads/devflow/export-csv/integration"), tip);
    // A ticket worktree switched away from its branch: its Idle reads no facts.
    git(&repo.ticket_dir(2), &["checkout", "-q", "--detach"]);
    assert!(repo.branch_facts(2).is_err(), "not on devflow/export-csv/t02");
    // Back on their branches, all goes on.
    git(&integration, &["checkout", "-q", "devflow/export-csv/integration"]);
    git(&repo.ticket_dir(2), &["checkout", "-q", "devflow/export-csv/t02"]);
    assert_eq!(repo.merge(1), MergeOutcome::Merged);
    assert_eq!(repo.branch_facts(2), Ok(BranchFacts { ahead: 1, clean: true }));
}

#[test]
fn devflow_board_planning_docs_are_the_untracked_or_modified_ones_in_the_project() {
    let fx = fixture("main");
    // A committed CONTEXT.md is in every worktree: named only once it is changed.
    fx.commit(&fx.project, "CONTEXT.md", "ctx\n");
    let integration = fx.repo().start_build("main").unwrap().integration.branch;
    let planning_docs = |project: &Path| worktrees::planning_docs(project, &integration);
    assert!(planning_docs(&fx.project).is_empty(), "none written");
    std::fs::create_dir_all(fx.project.join("docs/adr")).unwrap();
    std::fs::write(fx.project.join("docs/adr/0001-csv.md"), "adr\n").unwrap();
    std::fs::write(fx.project.join("GLOSSARY.md"), "words\n").unwrap();
    std::fs::write(fx.project.join("NOTES.md"), "not a planning doc\n").unwrap();
    assert_eq!(planning_docs(&fx.project), vec![fx.project.join("GLOSSARY.md"), fx.project.join("docs/adr/0001-csv.md")]);
    std::fs::write(fx.project.join("CONTEXT.md"), "ctx, changed\n").unwrap();
    assert_eq!(
        planning_docs(&fx.project),
        vec![fx.project.join("CONTEXT.md"), fx.project.join("GLOSSARY.md"), fx.project.join("docs/adr/0001-csv.md")]
    );
    // A deleted one is in no folder to read.
    std::fs::remove_file(fx.project.join("CONTEXT.md")).unwrap();
    assert_eq!(planning_docs(&fx.project), vec![fx.project.join("GLOSSARY.md"), fx.project.join("docs/adr/0001-csv.md")]);
    let plain = Tmp::new();
    assert!(planning_docs(&plain.0).is_empty(), "not a repo");
}

#[test]
fn devflow_board_planning_docs_are_those_the_integration_branch_lacks_staged_or_committed_elsewhere() {
    let fx = fixture("main");
    fx.commit(&fx.project, "CONTEXT.md", "ctx\n");
    let integration = fx.repo().start_build("main").unwrap().integration.branch;
    let docs = || worktrees::planning_docs(&fx.project, &integration);
    assert!(docs().is_empty(), "CONTEXT.md is the same on the branch the worktrees are made from");
    // Staged, not committed: neither untracked nor modified in the user's checkout.
    std::fs::write(fx.project.join("GLOSSARY.md"), "words\n").unwrap();
    git(&fx.project, &["add", "GLOSSARY.md"]);
    assert_eq!(docs(), vec![fx.project.join("GLOSSARY.md")], "a staged doc");
    // Committed on the branch the user has checked out, which is not the base.
    git(&fx.project, &["checkout", "-q", "-b", "planning"]);
    git(&fx.project, &["commit", "-q", "-m", "glossary"]);
    std::fs::create_dir_all(fx.project.join("docs/adr")).unwrap();
    fx.commit(&fx.project, "docs/adr/ x.md", "adr\n");
    std::fs::write(fx.project.join("docs/adr/x .md"), "adr\n").unwrap();
    let want = ["GLOSSARY.md", "docs/adr/ x.md", "docs/adr/x .md"].map(|p| fx.project.join(p));
    assert_eq!(docs(), want, "committed off base, and names with spaces at either end");
}
