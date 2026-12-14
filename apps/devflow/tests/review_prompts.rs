//! Review, retro and the bug route's role prompts (S11, T13 unit A): code review's fixed point,
//! spec and tracker, the fix session's comments and branch, diagnose's branch rules and its
//! design-change line, the planning session after a design change, and retro's files.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use sleipnir_devflow::config::Role;
use sleipnir_devflow::session::prompt::{self, Build};

const SKILLS: &str = "/home/u/matt/skills";
const AGENTS: &str = "/home/u/matt/agents";
const FLOW_DIR: &str = "/work/app/.scratch/export-csv";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn build() -> Build<'static> {
    Build {
        skills_dir: Path::new(SKILLS),
        agents_dir: Path::new(AGENTS),
        flow_dir: Path::new(FLOW_DIR),
        slug: "export-csv",
        integration: "devflow/export-csv/integration",
    }
}

/// Each line of the branch-safety rules, as the prompts say them (as in `board_prompts.rs`).
const RULES: [&str; 4] = ["commit only on your own branch", "never push", "never create, move, delete or check out another branch", "Branch safety"];

fn assert_holds(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "lacks {part:?}:\n{text}");
    }
}

#[test]
fn devflow_review_code_review_prompt_holds_the_base_sha_and_the_spec_on_a_feature_route() {
    let spec = format!("{FLOW_DIR}/spec.md");
    let text = prompt::code_review_prompt(&build(), SHA, Path::new(&spec));
    assert_holds(
        &text,
        &[
            "devflow's codeReview session",
            &format!("{SKILLS}/code-review/SKILL.md"),
            SHA,
            &spec,
            &format!("{FLOW_DIR}/"),
            "local files",
            "devflow/export-csv/integration",
            "Change no code",
            &format!("{FLOW_DIR}/code-review.md"),
        ],
    );
    assert!(!text.contains("bug route"), "{text}");
}

#[test]
fn devflow_review_code_review_prompt_passes_flow_md_as_the_spec_on_a_bug_route() {
    let flow_md = format!("{FLOW_DIR}/FLOW.md");
    let text = prompt::code_review_prompt(&build(), SHA, Path::new(&flow_md));
    assert_holds(&text, &[SHA, &flow_md, "bug route", "the request and the route"]);
    assert!(!text.contains(&format!("{FLOW_DIR}/spec.md")), "no spec on a bug route:\n{text}");
}

#[test]
fn devflow_review_fix_prompt_names_the_comments_file_and_its_branch() {
    let comments = format!("{FLOW_DIR}/review-comments-2.md");
    let text = prompt::fix_prompt(&build(), Path::new(&comments), "devflow/export-csv/fix-2", &[]);
    assert!(!text.contains("Planning wrote"), "no planning docs, no line:\n{text}");
    let with = prompt::fix_prompt(&build(), Path::new(&comments), "devflow/export-csv/fix-2", &[PathBuf::from("/work/app/CONTEXT.md")]);
    assert_holds(
        &with,
        &[
            "Planning wrote docs your worktree does not have; read them in the project: /work/app/CONTEXT.md. Read them only: do not edit, copy or commit them.\n",
        ],
    );
    assert_holds(
        &text,
        &[
            "devflow's fix session",
            &comments,
            &format!("{FLOW_DIR}/spec.md"),
            &format!("{SKILLS}/tdd/SKILL.md"),
            "`devflow/export-csv/fix-2`",
            "`devflow/export-csv/integration`",
            "Address each comment",
            "merge the integration tip in",
            "leave your worktree clean (`git status` shows nothing)",
            "to `.gitignore`, in a commit",
            "Devflow does not merge a worktree with uncommitted or untracked files.",
        ],
    );
    assert_holds(&text, &RULES);
}

#[test]
fn devflow_review_diagnose_prompt_has_the_branch_rules_and_the_design_change_rule() {
    let flow_md = PathBuf::from(FLOW_DIR).join("FLOW.md");
    let text = prompt::diagnose_prompt(&build(), &flow_md);
    assert_holds(&text, &RULES);
    assert_holds(
        &text,
        &[
            "devflow's diagnose session",
            &format!("{SKILLS}/diagnosing-bugs/SKILL.md"),
            &flow_md.display().to_string(),
            "`devflow/export-csv/integration`",
            "new behaviour or a design change",
            "- L<n> (diagnosis): design change: <reason>",
            "## Log",
            "stop without committing",
            "leave the worktree clean for a design change too",
        ],
    );
}

#[test]
fn devflow_review_replan_prompt_continues_at_grill_with_the_diagnosis() {
    let text = prompt::replan_prompt(Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv", "the export needs a new format");
    assert_holds(
        &text,
        &[
            "devflow's planning session",
            &format!("{SKILLS}/feature-flow/SKILL.md"),
            "resume export-csv",
            "Grill",
            "the export needs a new format",
            "devflow/export-csv/integration",
        ],
    );
}

#[test]
fn devflow_review_retro_prompt_names_every_session_file_flow_md_and_the_comments() {
    let sessions: Vec<PathBuf> = ["01-research.md", "02-planning.md", "03-implementer.md", "04-codeReview.md"]
        .iter()
        .map(|f| Path::new(FLOW_DIR).join("sessions").join(f))
        .collect();
    let comments: Vec<PathBuf> = ["review-comments.md", "review-comments-2.md"].iter().map(|f| Path::new(FLOW_DIR).join(f)).collect();
    let text = prompt::retro_prompt(Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv", &sessions, &[], &comments);
    assert_holds(&text, &["devflow's retro session", &format!("{SKILLS}/retro/SKILL.md"), &format!("{FLOW_DIR}/FLOW.md")]);
    for path in sessions.iter().chain(&comments) {
        assert_holds(&text, &[&path.display().to_string()]);
    }
    assert_holds(&text, &["if the `writing-for-agents` skill is not installed, go on without it", "present the candidates and change nothing"]);

    assert!(!text.contains("could not be exported"), "no session named as gone when none is:\n{text}");

    let none = prompt::retro_prompt(Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv", &sessions, &[], &[]);
    assert!(!none.contains("review-comments"), "no comments named when there were none:\n{none}");
}

#[test]
fn devflow_review_retro_prompt_names_the_sessions_that_could_not_be_exported() {
    let sessions = [Path::new(FLOW_DIR).join("sessions").join("02-planning.md")];
    let skipped = [(Role::Research, "r1".to_owned()), (Role::Implementer, "i1".to_owned())];
    let text = prompt::retro_prompt(Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv", &sessions, &skipped, &[]);
    assert_holds(
        &text,
        &[
            "could not be exported: the server no longer has them, so the record above is incomplete",
            "- research session r1\n",
            "- implementer session i1\n",
        ],
    );
}
