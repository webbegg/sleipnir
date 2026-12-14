//! Role prompts (S5): a role session's first prompt names, by absolute path, the `SKILL.md` it
//! follows under the skills folder (D10) and the flow's files in the project's `.scratch/<slug>/`.
//! The research and planning prompts open with the request's kind and add S7's rules; the build
//! roles' prompts (S10) and review, retro and the bug route's (S11) add their own after it.

use std::path::{Path, PathBuf};

use crate::config::Role;
use crate::flow::triage::Kind;

/// What a Retry (D26) says to a session that still exists.
pub const CONTINUE: &str = "Continue where you stopped.";

/// The git rule of the sessions that work in the user's own checkout (research and planning).
const GIT_RULE: &str =
    "Run no git command that changes refs, the index or the working tree (no commit, stash, checkout, reset, merge), and never push.";

/// The rules of the roles that work in a worktree (implementer, merger, fix, diagnose; S10).
/// The sidecar's config also asks before `git push*`.
pub const BRANCH_RULES: &str = "Branch safety: commit only on your own branch, never push, never create, move, delete or check out another branch.\n";

/// The rule the implementer's and the fix's jobs end with (one live run's agent left the
/// `Cargo.lock` its tests made untracked, so its ticket waited on uncommitted changes).
pub const CLEAN_RULE: &str = "Before you stop, leave your worktree clean (`git status` shows nothing): commit what your work needs, and add the build outputs and other generated files you made (`Cargo.lock` in a library, `target/`, `node_modules/`) to `.gitignore`, in a commit. Devflow does not merge a worktree with uncommitted or untracked files.\n";

/// How many files [`leftovers_prompt`] names; the rest are counted.
pub const NAMED_FILES: usize = 10;

/// What a Retry (D26) says, instead of [`CONTINUE`], to an implementer or fix whose ticket waits
/// on uncommitted changes: the `files` its worktree has left (as `git status` lists them, at most
/// [`NAMED_FILES`] named), and the rule of [`CLEAN_RULE`] again.
pub fn leftovers_prompt(files: &[String]) -> String {
    let mut named = files.iter().take(NAMED_FILES).map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", ");
    if files.len() > NAMED_FILES {
        named.push_str(&format!(" and {} more", files.len() - NAMED_FILES));
    }
    format!(
        "Your worktree is not clean: `git status` lists {named}. Devflow does not merge a worktree with uncommitted or untracked files.\nCommit what your work needs, add the build outputs and other generated files you made to `.gitignore` in a commit, and leave `git status` clean, then stop.\n"
    )
}

/// The skill a role follows: its folder under the skills folder. The merger follows
/// `<agentsDir>/merger.md` alone (S10): `implement-spec` orchestrates a whole build, making
/// branches and starting implementers, which its branch-safety rules forbid.
pub fn skill(role: Role) -> Option<&'static str> {
    Some(match role {
        Role::Research => "research",
        Role::Planning => "feature-flow",
        Role::Implementer | Role::Fix => "tdd",
        Role::Merger => return None,
        Role::Diagnose => "diagnosing-bugs",
        Role::CodeReview => "code-review",
        Role::Retro => "retro",
    })
}

/// `role`'s first prompt for flow `slug`, whose files are in `flow_dir` (absolute), with the
/// skills under `skills_dir` (absolute). A planning session runs feature-flow `resume <slug>` on
/// the `FLOW.md` devflow wrote, so a new one (D26) picks the flow up where it is.
pub fn role_prompt(role: Role, skills_dir: &Path, flow_dir: &Path, slug: &str) -> String {
    role_prompt_for(role, skills_dir, flow_dir, slug, None)
}

/// [`role_prompt`] for a flow of `kind`: the research and planning prompts open with "This is a
/// `<kind>` request." (feature-flow still decides the route), then follow S7's rules.
pub fn role_prompt_for(role: Role, skills_dir: &Path, flow_dir: &Path, slug: &str, kind: Option<Kind>) -> String {
    let mut text = String::new();
    if let (Some(kind), Role::Research | Role::Planning) = (kind, role) {
        text.push_str(&format!("This is a {} request.\n", kind.as_str()));
    }
    text.push_str(&format!("You are devflow's {} session for the flow `{slug}`.\n", role.key()));
    if let Some(skill) = skill(role) {
        text.push_str(&format!("Follow the skill at {} (read it first).\n", skills_dir.join(skill).join("SKILL.md").display()));
    }
    text.push_str(&format!("The flow's files are in {}: FLOW.md, research.md, the spec and issues/.\n", flow_dir.display()));
    match role {
        Role::Research => text.push_str(&research_rules(flow_dir)),
        Role::Planning => {
            text.push_str(&format!("Run feature-flow `resume {slug}` on {}.\n", flow_dir.join("FLOW.md").display()));
            text.push_str(&planning_rules(flow_dir));
        }
        Role::Implementer | Role::Merger | Role::Fix | Role::Diagnose => text.push_str(BRANCH_RULES),
        Role::CodeReview | Role::Retro => {}
    }
    text
}

/// What a build session's prompt names (S10): the pack's folders, the flow's, and the
/// integration branch.
pub struct Build<'a> {
    /// The skills folder (absolute).
    pub skills_dir: &'a Path,
    /// The pack's agents folder (absolute), see [`crate::config::agents_dir`].
    pub agents_dir: &'a Path,
    /// `<project>/.scratch/<slug>` (absolute).
    pub flow_dir: &'a Path,
    pub slug: &'a str,
    /// `devflow/<slug>/integration`.
    pub integration: &'a str,
}

/// The implementer's prompt (S10): the generic role prompt with its branch-safety rules, then
/// absolute paths to the spec, the ticket at `ticket_file`, `tdd`'s `SKILL.md` and
/// `<agentsDir>/implementer.md`, its own `branch` and the integration branch, and the job:
/// commit on your branch, merge the integration tip in, then stop, with a clean worktree
/// ([`CLEAN_RULE`]). `docs` are the planning docs
/// its worktree lacks ([`crate::flow::worktrees::planning_docs`]), see [`planning_docs`].
pub fn implementer_prompt(b: &Build, ticket_file: &Path, branch: &str, docs: &[PathBuf]) -> String {
    let mut text = role_prompt(Role::Implementer, b.skills_dir, b.flow_dir, b.slug);
    text.push_str(&format!(
        "Your ticket is {ticket}; the spec is {spec}.\nRead {tdd}, then follow it, and the instructions in {agent}.\nYou work on branch `{branch}`, in your own worktree. The integration branch is `{integration}`.\nImplement the ticket, then commit on your branch, merge the integration tip in, then stop.\n",
        ticket = ticket_file.display(),
        spec = b.flow_dir.join("spec.md").display(),
        tdd = b.skills_dir.join("tdd").join("SKILL.md").display(),
        agent = b.agents_dir.join("implementer.md").display(),
        integration = b.integration,
    ));
    text.push_str(CLEAN_RULE);
    text.push_str(&planning_docs(docs));
    text
}

/// The line naming, by absolute path in the project, the planning docs (`GLOSSARY.md`,
/// `CONTEXT.md`, ADRs) a session's worktree does not have or has otherwise
/// ([`crate::flow::worktrees::planning_docs`]), to be read only: not edited, nor copied into the
/// worktree and committed (a later merge conflict). Empty when there are none.
pub fn planning_docs(docs: &[PathBuf]) -> String {
    if docs.is_empty() {
        return String::new();
    }
    let list: Vec<String> = docs.iter().map(|d| d.display().to_string()).collect();
    format!(
        "Planning wrote docs your worktree does not have; read them in the project: {}. Read them only: do not edit, copy or commit them.\n",
        list.join(", ")
    )
}

/// The merger's prompt (S10), for a conflict in `branch`'s merge: the generic role prompt with
/// its branch-safety rules, then `<agentsDir>/merger.md` and the branch to merge into the
/// integration branch, whose worktree it works in.
pub fn merger_prompt(b: &Build, branch: &str) -> String {
    let mut text = role_prompt(Role::Merger, b.skills_dir, b.flow_dir, b.slug);
    text.push_str(&format!(
        "Follow the instructions in {agent}.\nMerge branch `{branch}` into the integration branch `{integration}`, which is checked out in your worktree, resolve its conflicts, commit the merge, and stop with a clean worktree.\n",
        agent = b.agents_dir.join("merger.md").display(),
        integration = b.integration,
    ));
    text
}

/// The code-review session's prompt (S11): the generic role prompt, then the fixed point
/// `base_sha` and the spec at `spec` (absolute), so the skill asks for neither, and the tracker
/// as local files. On a bug route the caller passes `FLOW.md`'s path as `spec`: the prompt then
/// says it holds the request and the route, standing in for the spec. The session reviews the
/// integration branch in its worktree, changes no code, and presents the skill's report, also
/// written to `<flow_dir>/code-review.md`.
pub fn code_review_prompt(b: &Build, base_sha: &str, spec: &Path) -> String {
    let mut text = role_prompt(Role::CodeReview, b.skills_dir, b.flow_dir, b.slug);
    let integration = b.integration;
    text.push_str(&format!("The fixed point is `{base_sha}`: do not ask for it. The diff is `git diff {base_sha}...HEAD`.\n"));
    if spec.file_name().is_some_and(|n| n == "FLOW.md") {
        text.push_str(&format!(
            "This is a bug route, with no spec: {} holds the request and the route, and stands in for the spec. Do not ask where the spec is.\n",
            spec.display()
        ));
    } else {
        text.push_str(&format!("The spec is {}: do not ask where it is.\n", spec.display()));
    }
    text.push_str(&format!(
        "The tracker is local files in {folder}, not an issue tracker: do not ask for its setup, and fetch no issue.\nYou review the integration branch `{integration}`, checked out in your worktree. Change no code. {GIT_RULE}\nPresent the report as the skill says (`## Standards`, `## Spec`, then the one-line summary), write the same report to {report}, then stop.\n",
        folder = folder(b.flow_dir),
        report = b.flow_dir.join("code-review.md").display(),
    ));
    text
}

/// A review round's fix prompt (S11), as [`implementer_prompt`] is a ticket's: the generic role
/// prompt with its branch-safety rules, then the comments file at `comments` (absolute), the
/// spec, its own `branch` and the integration branch, and the job: address each comment, commit
/// on your branch, merge the integration tip in, then stop, with a clean worktree ([`CLEAN_RULE`]).
/// `docs` as [`implementer_prompt`]'s.
pub fn fix_prompt(b: &Build, comments: &Path, branch: &str, docs: &[PathBuf]) -> String {
    let mut text = role_prompt(Role::Fix, b.skills_dir, b.flow_dir, b.slug);
    text.push_str(&format!(
        "The review comments are in {comments}, one `- <file>:<line>: <text>` each; the spec is {spec} (on a bug route there is none: {flow} holds the request).\nRead {tdd}, then follow it.\nYou work on branch `{branch}`, in your own worktree. The integration branch is `{integration}`.\nAddress each comment, then commit on your branch, merge the integration tip in, then stop.\n",
        comments = comments.display(),
        spec = b.flow_dir.join("spec.md").display(),
        flow = b.flow_dir.join("FLOW.md").display(),
        tdd = b.skills_dir.join("tdd").join("SKILL.md").display(),
        integration = b.integration,
    ));
    text.push_str(CLEAN_RULE);
    text.push_str(&planning_docs(docs));
    text
}

/// The diagnose session's prompt (S11): the generic role prompt with its branch-safety rules,
/// then `bug_route_doc` (`FLOW.md`) as the bug report, the integration branch as its own (the
/// one role that commits on it), and the design-change rule devflow matches
/// ([`design_change`](crate::flow::review::design_change)).
pub fn diagnose_prompt(b: &Build, bug_route_doc: &Path) -> String {
    let mut text = role_prompt(Role::Diagnose, b.skills_dir, b.flow_dir, b.slug);
    text.push_str(&format!(
        "The bug report is {doc}: its request and its route.\nYou work on the integration branch `{integration}`, checked out in your worktree: it is your own branch, so commit the fix there.\nDiagnose the bug, fix it, commit on `{integration}`, then stop with a clean worktree.\nIf the fix is really new behaviour or a design change, do not fix it: append `- L<n> (diagnosis): design change: <reason>` to the `## Log` of {doc} (its grammar, with n one past the highest L number there), and stop without committing; leave the worktree clean for a design change too: remove any file you made there.\n",
        doc = bug_route_doc.display(),
        integration = b.integration,
    ));
    text
}

/// The planning session after diagnose found a design change (S11): the planning prompt
/// (feature-flow `resume <slug>`), then: continue at Grill with `diagnosis`, as a feature; the
/// integration branch is kept.
pub fn replan_prompt(skills_dir: &Path, flow_dir: &Path, slug: &str, diagnosis: &str) -> String {
    let mut text = role_prompt_for(Role::Planning, skills_dir, flow_dir, slug, None);
    text.push_str(&format!(
        "Diagnose found that the fix is a design change: {diagnosis}\nContinue feature-flow at Grill with this diagnosis, then Spec and Tickets, as a feature; do not run Diagnose again. The integration branch `devflow/{slug}/integration` is kept.\n",
        diagnosis = diagnosis.trim(),
    ));
    text
}

/// The retro session's prompt (S11): the generic role prompt, then the exported role sessions
/// at `sessions` (absolute) as the sessions to review, the role sessions in `skipped` (role, id)
/// as ones that could not be exported (the server no longer has them: the record is incomplete),
/// `FLOW.md` and each review comments file at `comments`, the missing-skill rule, and: present
/// the candidates and change nothing.
pub fn retro_prompt(
    skills_dir: &Path,
    flow_dir: &Path,
    slug: &str,
    sessions: &[PathBuf],
    skipped: &[(Role, String)],
    comments: &[PathBuf],
) -> String {
    let mut text = role_prompt(Role::Retro, skills_dir, flow_dir, slug);
    text.push_str("The sessions to review are devflow's exports of this flow's role sessions, in order:\n");
    for path in sessions {
        text.push_str(&format!("- {}\n", path.display()));
    }
    if !skipped.is_empty() {
        text.push_str("These sessions could not be exported: the server no longer has them, so the record above is incomplete:\n");
        for (role, id) in skipped {
            text.push_str(&format!("- {} session {id}\n", role.key()));
        }
    }
    text.push_str(&format!("The flow's request, route and log are in {}.\n", flow_dir.join("FLOW.md").display()));
    if !comments.is_empty() {
        text.push_str("The review comments, by round:\n");
        for path in comments {
            text.push_str(&format!("- {}\n", path.display()));
        }
    }
    text.push_str(&format!(
        "Skills: if the `writing-for-agents` skill is not installed, go on without it.\nWhen you are done, present the candidates and change nothing: edit no file. {GIT_RULE}\n"
    ));
    text
}

/// `flow_dir`'s path with a trailing slash, as the rules name the folder.
fn folder(flow_dir: &Path) -> String {
    format!("{}/", flow_dir.display())
}

/// The research session's job (S7): explore, write `research.md`, change nothing.
fn research_rules(flow_dir: &Path) -> String {
    format!(
        "Explore the project for the request in {flow}, write {research}, and change no code.\n{GIT_RULE}\n",
        flow = flow_dir.join("FLOW.md").display(),
        research = flow_dir.join("research.md").display(),
    )
}

/// The planning session's rules (S7), with the absolute spec and issues paths.
fn planning_rules(flow_dir: &Path) -> String {
    let research = flow_dir.join("research.md");
    let spec = flow_dir.join("spec.md");
    let issues = flow_dir.join("issues").join("NN-<slug>.md");
    let folder = folder(flow_dir);
    format!(
        "Use {research} as evidence. In one unbroken context, as the skill requires, do the route, Grill, Spec and Tickets.\n\
         Rules:\n\
         - The tracker is local files, whatever docs/agents/issue-tracker.md says: the spec is {spec} and each ticket is {issues}. Phase 0 (Setup) is skipped.\n\
         - Write every ticket in to-tickets' local template exactly: a `# NN: <title>` heading and the bold `**What to build:**`, `**Blocked by:**` and `**Status:** ready-for-agent` lines, each starting its own line; devflow reads them to order the build. \
           The `**Blocked by:**` value is the blocking tickets' two-digit numbers separated by commas (`01, 02`), or `None`; nothing else: no titles, no notes in parentheses, no prose. \
           A blocker outside the flow's tickets may be written in its own words: devflow shows it as a warning and keeps the ticket blocked.\n\
         - Every question to the user goes through the question tool, one round per form (grill rounds, route approval, ticket quiz).\n\
         - Never ask the user to run /new or /compact.\n\
         - {GIT_RULE}\n\
         - When the user approves the route, set `Status: approved` in FLOW.md as well as logging it.\n\
         - On a bug route, stop after the route is approved (devflow runs Diagnose).\n\
         - If the route needs Map or Prototype, write that in FLOW.md and stop: devflow shows \"Paused: needs <phase>\", and the user continues in a plain session.\n\
         - Stop when Tickets is done, and never start Build.\n\
         - Write only {folder} and what the skills write (GLOSSARY.md, ADRs), never code.\n",
        spec = spec.display(),
        issues = issues.display(),
        research = research.display(),
    )
}
