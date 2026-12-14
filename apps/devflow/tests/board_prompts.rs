//! The board's role prompts and the sidecar's config (S10): the branch-safety rules every
//! worktree role carries, the implementer's and merger's own instructions, and the `git push*`
//! rule the server asks about.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use sleipnir_devflow::config::Role;
use sleipnir_devflow::session::prompt::{self, Build};
use sleipnir_devflow::sidecar::serve;

const SKILLS: &str = "/home/u/matt/skills";
const AGENTS: &str = "/home/u/matt/agents";
const FLOW_DIR: &str = "/work/app/.scratch/export-csv";

fn build() -> Build<'static> {
    Build {
        skills_dir: Path::new(SKILLS),
        agents_dir: Path::new(AGENTS),
        flow_dir: Path::new(FLOW_DIR),
        slug: "export-csv",
        integration: "devflow/export-csv/integration",
    }
}

/// Each line of the branch-safety rules, as the prompts say them.
const RULES: [&str; 4] = ["commit only on your own branch", "never push", "never create, move, delete or check out another branch", "Branch safety"];

fn assert_rules(text: &str, what: &str) {
    for rule in RULES {
        assert!(text.contains(rule), "{what} lacks {rule:?}:\n{text}");
    }
}

#[test]
fn devflow_board_every_worktree_role_prompt_holds_the_branch_safety_rules() {
    for role in [Role::Implementer, Role::Merger, Role::Fix, Role::Diagnose] {
        let text = prompt::role_prompt(role, Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv");
        assert_rules(&text, role.key());
    }
    // The roles that work in the user's own checkout, or only read, say no such thing.
    for role in [Role::Research, Role::Planning, Role::CodeReview, Role::Retro] {
        let text = prompt::role_prompt(role, Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv");
        assert!(!text.contains("Branch safety"), "{}", role.key());
    }
}

#[test]
fn devflow_board_the_implementer_prompt_names_its_files_and_branches() {
    let ticket = Path::new("/work/app/.scratch/export-csv/issues/02-add-button.md");
    let text = prompt::implementer_prompt(&build(), ticket, "devflow/export-csv/t02", &[]);
    assert_rules(&text, "the implementer prompt");
    assert!(!text.contains("Planning wrote"), "no planning docs, no line:\n{text}");
    for want in [
        "/work/app/.scratch/export-csv/spec.md",
        "/work/app/.scratch/export-csv/issues/02-add-button.md",
        "/home/u/matt/skills/tdd/SKILL.md",
        "/home/u/matt/agents/implementer.md",
        "devflow/export-csv/integration",
        "devflow/export-csv/t02",
        "commit on your branch, merge the integration tip in, then stop",
    ] {
        assert!(text.contains(want), "missing {want:?}:\n{text}");
    }
}

/// The rule the implementer's and the fix's prompts end their job with: a clean worktree.
const CLEAN: [&str; 4] = [
    "leave your worktree clean (`git status` shows nothing)",
    "`Cargo.lock` in a library, `target/`, `node_modules/`",
    "to `.gitignore`, in a commit",
    "Devflow does not merge a worktree with uncommitted or untracked files.",
];

#[test]
fn devflow_board_the_implementer_prompt_asks_for_a_clean_worktree() {
    let ticket = Path::new("/work/app/.scratch/export-csv/issues/02-add-button.md");
    let text = prompt::implementer_prompt(&build(), ticket, "devflow/export-csv/t02", &[]);
    for want in CLEAN {
        assert!(text.contains(want), "missing {want:?}:\n{text}");
    }
}

#[test]
fn devflow_board_the_leftovers_prompt_names_the_files_and_repeats_the_rule() {
    let files = vec!["Cargo.lock".to_owned(), "my notes.txt".to_owned()];
    let text = prompt::leftovers_prompt(&files);
    for want in ["`Cargo.lock`, `my notes.txt`", "`.gitignore` in a commit", "leave `git status` clean", "uncommitted or untracked files"] {
        assert!(text.contains(want), "missing {want:?}:\n{text}");
    }
    assert_ne!(text, prompt::CONTINUE);
    let many: Vec<String> = (1..=13).map(|n| format!("f{n}.txt")).collect();
    let text = prompt::leftovers_prompt(&many);
    assert!(text.contains("`f10.txt` and 3 more") && !text.contains("f11.txt"), "{text}");
}

#[test]
fn devflow_board_the_implementer_prompt_names_the_planning_docs_its_worktree_lacks() {
    let ticket = Path::new("/work/app/.scratch/export-csv/issues/02-add-button.md");
    let docs = [PathBuf::from("/work/app/GLOSSARY.md"), PathBuf::from("/work/app/docs/adr/0001-csv.md")];
    let text = prompt::implementer_prompt(&build(), ticket, "devflow/export-csv/t02", &docs);
    let want = "Planning wrote docs your worktree does not have; read them in the project: /work/app/GLOSSARY.md, /work/app/docs/adr/0001-csv.md. Read them only: do not edit, copy or commit them.\n";
    assert!(text.contains(want), "missing {want:?}:\n{text}");
}

#[test]
fn devflow_board_the_merger_prompt_points_at_merger_md_and_names_the_branch() {
    let text = prompt::merger_prompt(&build(), "devflow/export-csv/t02");
    assert_rules(&text, "the merger prompt");
    for want in ["/home/u/matt/agents/merger.md", "devflow/export-csv/t02", "devflow/export-csv/integration"] {
        assert!(text.contains(want), "missing {want:?}:\n{text}");
    }
}

#[test]
fn devflow_board_the_sidecar_config_asks_before_git_push_and_keeps_its_other_rules() {
    let content = serve::config_content(Path::new("/s/skills"), Path::new("/s/agents"));
    let config: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert_eq!(
        config["permission"]["bash"],
        serde_json::json!({ "git push*": "ask", "git -C * push *": "ask", "git -c * push *": "ask" }),
        "`git push`, and `git -C <dir> push` or `git -c <k=v> push`"
    );
    let rules = config["permission"]["external_directory"].as_object().unwrap();
    assert_eq!(rules.len(), 3, "the external_directory rules are as before");
    assert_eq!(rules["/s/skills/**"], "allow");
    assert_eq!(rules["*/.scratch/*"], "allow");
    assert_eq!(config["permission"].as_object().unwrap().len(), 2, "external_directory and bash");
    assert_eq!(config.as_object().unwrap().len(), 1);
}

#[test]
fn devflow_board_the_merger_follows_merger_md_not_an_orchestrating_skill() {
    // implement-spec makes branches and starts implementers: against the branch-safety rules.
    let text = prompt::merger_prompt(&build(), "devflow/export-csv/t03");
    assert!(!text.contains("implement-spec") && !text.contains("SKILL.md"), "{text}");
    assert!(text.contains(&format!("{AGENTS}/merger.md")), "{text}");
    assert_eq!(prompt::skill(Role::Merger), None);
    assert_eq!(prompt::skill(Role::Implementer), Some("tdd"));
}
