//! Intake and triage (S7, T9), the pure side: the slug, the initial `FLOW.md`, the base branch,
//! the prompts, Resume, the hand-offs as decisions, and the route label.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::doc::{FlowDoc, RouteRow, Status};
use sleipnir_devflow::flow::new::{self, BaseError};
use sleipnir_devflow::flow::triage::{self, Kind, Label, Next};
use sleipnir_devflow::session::saved::{self, Saved};
use sleipnir_devflow::session::{RunState, prompt};

const INITIAL: &str = include_str!("fixtures/flow/initial.md");
const ROUTING: &str = include_str!("fixtures/flow/routing.md");
const REQUEST: &str = "Let users export the report table as CSV, with the filters they set | kept.";

/// A fresh folder under the system temp folder, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-triage-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs git in `dir`, with an identity and no global config.
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A repo on branch `branch` with one commit.
fn repo(dir: &Path, branch: &str) {
    git(dir, &["init", "-q", "-b", branch]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "first"]);
}

// --- the slug ---

#[test]
fn devflow_triage_slug_from_a_title() {
    let long = "Export the report table as CSV with the filters the user set";
    assert_eq!(long.len(), 60, "the fixture title is 60 characters");
    let word = "a".repeat(50);
    for (title, want) in [
        ("Export CSV", "export-csv"),
        ("  Export   CSV!!  ", "export-csv"),
        ("Fix: the user's login (SSO) bug", "fix-the-user-s-login-sso-bug"),
        ("Zürich café 2024", "z-rich-caf-2024"),
        ("日本語", "flow"),
        ("", "flow"),
        ("!!!", "flow"),
        (long, "export-the-report-table-as-csv-with-the"),
        (word.as_str(), &word[..40]),
    ] {
        let got = triage::slug(title);
        assert_eq!(got, want, "{title:?}");
        assert!(got.len() <= 40 && !got.starts_with('-') && !got.ends_with('-'), "{got}");
    }
}

#[test]
fn devflow_triage_slug_gets_a_suffix_when_the_folder_exists_and_nothing_is_overwritten() {
    let tmp = Tmp::new();
    let first = new::create(tmp.path(), "Export CSV", REQUEST).unwrap();
    assert_eq!(first.slug, "export-csv");
    let flow_md = tmp.path().join(".scratch/export-csv/FLOW.md");
    std::fs::write(&flow_md, "mine").unwrap();
    std::fs::write(tmp.path().join(".scratch/export-csv/research.md"), "notes").unwrap();
    let second = new::create(tmp.path(), "Export CSV", "again").unwrap();
    let third = new::create(tmp.path(), "export csv", "and again").unwrap();
    assert_eq!((second.slug.as_str(), third.slug.as_str()), ("export-csv-2", "export-csv-3"));
    assert_eq!(std::fs::read_to_string(&flow_md).unwrap(), "mine", "the existing flow is untouched");
    assert_eq!(std::fs::read_to_string(tmp.path().join(".scratch/export-csv/research.md")).unwrap(), "notes");
    assert_eq!(triage::unique("a", |s| s == "a" || s == "a-2"), "a-3");
    assert_eq!(triage::unique("a", |_| false), "a");
}

// --- the initial FLOW.md ---

#[test]
fn devflow_triage_flow_md_is_exactly_the_committed_fixture_with_the_request_verbatim() {
    assert_eq!(FlowDoc::new("export-csv", REQUEST).to_text(), INITIAL);
    let tmp = Tmp::new();
    let created = new::create(tmp.path(), "Export CSV", REQUEST).unwrap();
    assert_eq!(created.dir, tmp.path().join(".scratch/export-csv"));
    let written = std::fs::read_to_string(created.dir.join("FLOW.md")).unwrap();
    assert_eq!(written, INITIAL, "byte for byte");
    let doc = FlowDoc::parse(&written);
    assert_eq!((doc.slug(), doc.status(), doc.request().as_deref()), (Some("export-csv"), Some(Status::Routing), Some(REQUEST)));
    assert!(doc.route().is_empty(), "the route table holds its header rows only");
    let log = doc.log();
    assert_eq!((log.len(), log[0].number, log[0].label.as_str()), (1, 1, "request"));
    // A request with quotes keeps them: the Log and the Request line both read back to it.
    let quoted = new::create(tmp.path(), "Quotes", "say \"hi\" \\ twice").unwrap();
    let doc = FlowDoc::parse(&std::fs::read_to_string(quoted.dir.join("FLOW.md")).unwrap());
    assert_eq!(doc.request().as_deref(), Some("say \"hi\" \\ twice"));
}

#[test]
fn devflow_triage_a_multi_line_request_stays_on_its_line_and_reads_back_verbatim() {
    // The description field takes several lines; FLOW.md's Request and L1 are one line each.
    let request = "Export the table.\r\nKeep the filters.\n\nAnd a literal \\n stays.";
    let tmp = Tmp::new();
    let created = new::create(tmp.path(), "Lines", request).unwrap();
    let text = std::fs::read_to_string(created.dir.join("FLOW.md")).unwrap();
    let doc = FlowDoc::parse(&text);
    assert_eq!(doc.request().as_deref(), Some(request), "the request reads back verbatim");
    let request_lines: Vec<&str> = text.lines().filter(|l| l.starts_with("Request:")).collect();
    assert_eq!(request_lines.len(), 1);
    assert!(request_lines[0].ends_with('"'), "the Request line is whole: {}", request_lines[0]);
    let log = doc.log();
    assert_eq!(log.len(), 1, "the Log holds L1 only");
    assert_eq!(text.lines().count(), FlowDoc::new("lines", "x").to_text().lines().count(), "no extra lines");
}

// --- the base branch ---

#[test]
fn devflow_triage_base_branch_detection() {
    // origin HEAD set → its branch, whatever is checked out.
    let tmp = Tmp::new();
    repo(tmp.path(), "main");
    git(tmp.path(), &["remote", "add", "origin", "/nowhere"]);
    git(tmp.path(), &["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    git(tmp.path(), &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"]);
    assert_eq!(new::base_branch(tmp.path()), Ok("trunk".to_owned()), "origin HEAD");
    // A branch with a slash keeps it.
    git(tmp.path(), &["update-ref", "refs/remotes/origin/release/1", "HEAD"]);
    git(tmp.path(), &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/release/1"]);
    assert_eq!(new::base_branch(tmp.path()), Ok("release/1".to_owned()));
    for branch in ["main", "master"] {
        let tmp = Tmp::new();
        repo(tmp.path(), branch);
        assert_eq!(new::base_branch(tmp.path()), Ok(branch.to_owned()), "no origin, on {branch}");
    }
    let tmp = Tmp::new();
    repo(tmp.path(), "main");
    git(tmp.path(), &["checkout", "-q", "--detach"]);
    assert_eq!(new::base_branch(tmp.path()), Err(BaseError::Detached), "no origin and a detached HEAD");
    assert!(BaseError::Detached.to_string().contains("detached"), "the form shows it: {}", BaseError::Detached);
    let plain = Tmp::new();
    assert_eq!(new::base_branch(plain.path()), Err(BaseError::NotARepo));
    assert_eq!(new::base_branch(&plain.path().join("missing")), Err(BaseError::NotARepo));
}

#[cfg(unix)]
#[test]
fn devflow_triage_discard_removes_only_the_folder_create_made_as_it_made_it() {
    use std::os::unix::fs::symlink;
    let tmp = Tmp::new();
    let make = |title: &str| new::create(tmp.path(), title, REQUEST).unwrap();
    // As written: removed, and its slug is free again.
    let created = make("Export CSV");
    assert!(new::discard(&created));
    assert!(created.dir.symlink_metadata().is_err());
    // A file added into it meanwhile: kept, its FLOW.md too.
    let created = make("Export CSV");
    assert_eq!(created.slug, "export-csv", "not export-csv-2");
    std::fs::write(created.dir.join("notes.md"), "mine").unwrap();
    assert!(!new::discard(&created));
    assert!(created.dir.join("notes.md").is_file() && created.dir.join("FLOW.md").is_file());
    // Its FLOW.md changed: kept.
    let edited = make("Edited");
    std::fs::write(edited.dir.join("FLOW.md"), "edited").unwrap();
    assert!(!new::discard(&edited));
    assert_eq!(std::fs::read_to_string(edited.dir.join("FLOW.md")).unwrap(), "edited");
    // Its FLOW.md a link to a file just like it: kept, link and file.
    let linked = make("Linked");
    let copy = tmp.path().join("copy.md");
    std::fs::rename(linked.dir.join("FLOW.md"), &copy).unwrap();
    symlink(&copy, linked.dir.join("FLOW.md")).unwrap();
    assert!(!new::discard(&linked));
    assert!(linked.dir.join("FLOW.md").symlink_metadata().is_ok() && copy.is_file());
    // The folder itself a link to one just like it: kept, nothing removed through the link.
    let moved = make("Moved");
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::rename(&moved.dir, &elsewhere).unwrap();
    symlink(&elsewhere, &moved.dir).unwrap();
    assert!(!new::discard(&moved));
    assert!(moved.dir.symlink_metadata().is_ok() && elsewhere.join("FLOW.md").is_file());
}

#[test]
fn devflow_triage_has_devflow_refs_takes_the_slug_literally() {
    // A slug comes from a folder name on disk: glob characters in it match nothing but themselves.
    let tmp = Tmp::new();
    repo(tmp.path(), "main");
    git(tmp.path(), &["branch", "devflow/abc/integration"]);
    git(tmp.path(), &["branch", "devflow/abcd/t01"]);
    for (slug, want) in [
        ("abc", true),
        ("abcd", true),
        ("ab", false),
        ("a*", false),
        ("*", false),
        ("**", false),
        ("a**", false),
        ("[a]bc", false),
        ("[a-z]bc", false),
        ("ab?", false),
        ("abc/*", false),
        ("*/*", false),
    ] {
        assert_eq!(new::has_devflow_refs(tmp.path(), slug), want, "{slug}");
    }
    let plain = Tmp::new();
    assert!(!new::has_devflow_refs(plain.path(), "abc"), "not a repo");
}

// --- the prompts ---

const SKILLS: &str = "/home/u/marcsh-matt/skills";
const FLOW_DIR: &str = "/p/.scratch/export-csv";

fn prompt_for(role: Role, kind: Option<Kind>) -> String {
    prompt::role_prompt_for(role, Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv", kind)
}

#[test]
fn devflow_triage_the_kind_reaches_the_research_and_planning_prompts() {
    for kind in [Kind::Feature, Kind::Bug, Kind::Goal] {
        for role in [Role::Research, Role::Planning] {
            let text = prompt_for(role, Some(kind));
            assert!(text.starts_with(&format!("This is a {} request", kind.as_str())), "{role:?}: {text}");
        }
        assert!(!prompt_for(Role::Implementer, Some(kind)).contains("request."), "only research and planning say it");
    }
    assert!(!prompt_for(Role::Research, None).contains("This is a"), "a flow with no kind says none");
    assert_eq!(prompt::role_prompt(Role::Research, Path::new(SKILLS), Path::new(FLOW_DIR), "export-csv"), prompt_for(Role::Research, None));
    assert_eq!(Kind::parse("bug"), Some(Kind::Bug));
    assert_eq!(Kind::parse("nope"), None);
}

#[test]
fn devflow_triage_the_planning_prompt_holds_each_rule_with_absolute_paths() {
    let text = prompt_for(Role::Planning, Some(Kind::Feature));
    for rule in [
        "The tracker is local files, whatever docs/agents/issue-tracker.md says",
        "/p/.scratch/export-csv/spec.md",
        "/p/.scratch/export-csv/issues/NN-<slug>.md",
        "Phase 0 (Setup) is skipped",
        "Write every ticket in to-tickets' local template exactly: a `# NN: <title>` heading and the bold `**What to build:**`, `**Blocked by:**` and `**Status:** ready-for-agent` lines, each starting its own line; devflow reads them to order the build",
        "The `**Blocked by:**` value is the blocking tickets' two-digit numbers separated by commas (`01, 02`), or `None`; nothing else: no titles, no notes in parentheses, no prose",
        "A blocker outside the flow's tickets may be written in its own words: devflow shows it as a warning and keeps the ticket blocked",
        "Every question to the user goes through the question tool, one round per form",
        "grill rounds, route approval, ticket quiz",
        "Never ask the user to run /new or /compact",
        "Run no git command that changes refs, the index or the working tree (no commit, stash, checkout, reset, merge), and never push",
        "set `Status: approved` in FLOW.md as well as logging it",
        "On a bug route, stop after the route is approved (devflow runs Diagnose)",
        "If the route needs Map or Prototype, write that in FLOW.md and stop",
        "Stop when Tickets is done, and never start Build",
        "Write only /p/.scratch/export-csv/ and what the skills write (GLOSSARY.md, ADRs), never code",
        "Run feature-flow `resume export-csv` on /p/.scratch/export-csv/FLOW.md",
        "/p/.scratch/export-csv/research.md",
        "one unbroken context",
    ] {
        assert!(text.contains(rule), "missing {rule:?} in:\n{text}");
    }
}

#[test]
fn devflow_triage_the_research_prompt_holds_the_git_rule_and_its_job() {
    let text = prompt_for(Role::Research, Some(Kind::Feature));
    for rule in [
        "Explore the project for the request in /p/.scratch/export-csv/FLOW.md",
        "write /p/.scratch/export-csv/research.md",
        "change no code",
        "Run no git command that changes refs, the index or the working tree (no commit, stash, checkout, reset, merge), and never push",
    ] {
        assert!(text.contains(rule), "missing {rule:?} in:\n{text}");
    }
    assert!(!prompt_for(Role::Retro, None).contains("never push"), "the worktree roles' rules are S10's (tests/board_prompts.rs)");
}

// --- Resume ---

/// A FLOW.md with `status` and the Tickets (8) and Build (9) states; the rest of the route is
/// fixed.
fn flow_with(status: &str, tickets: &str, build: &str) -> FlowDoc {
    let text = ROUTING.replace("Status: routing", &format!("Status: {status}"));
    let text = text.replace("| 8 | Tickets | run | always | pending | |", &format!("| 8 | Tickets | run | always | {tickets} | |"));
    let text = text.replace("| 9 | Build | run | always | pending | |", &format!("| 9 | Build | run | always | {build} | |"));
    FlowDoc::parse(&text)
}

#[test]
fn devflow_triage_resume_table() {
    for (status, tickets, build, refs, want) in [
        ("routing", "pending", "pending", false, Next::Planning),
        ("approved", "pending", "pending", false, Next::Planning),
        ("approved", "in progress", "pending", false, Next::Planning),
        ("routing", "done", "pending", false, Next::Board),
        ("approved", "done", "pending", false, Next::Board),
        ("in progress", "done", "pending", false, Next::Board),
        ("in progress", "pending", "pending", false, Next::ReadOnly),
        ("in progress", "done", "in progress", false, Next::ReadOnly),
        ("in progress", "done", "done", false, Next::ReadOnly),
        ("in progress", "done", "in progress", true, Next::Board),
        ("done", "done", "done", false, Next::ReadOnly),
        ("done", "pending", "pending", false, Next::ReadOnly),
        ("done", "done", "done", true, Next::ReadOnly),
    ] {
        let doc = flow_with(status, tickets, build);
        assert_eq!(triage::resume(&doc, refs), want, "Status {status}, Tickets {tickets}, Build {build}, refs {refs}");
    }
    assert_eq!(triage::resume(&FlowDoc::parse("# Flow: x\n"), false), Next::ReadOnly, "a FLOW.md devflow cannot read is not touched");
}

// --- the hand-offs ---

#[test]
fn devflow_triage_research_handoff_table() {
    let waiting = |s: &str| Some(Next::Waiting(s.to_owned()));
    for (state, has_file, want) in [
        (RunState::Idle, true, Some(Next::Planning)),
        (RunState::Idle, false, waiting("research.md missing")),
        (RunState::Failed("Model unavailable: x".into()), true, waiting("Model unavailable: x")),
        (RunState::Failed("Model unavailable: x".into()), false, waiting("Model unavailable: x")),
        (RunState::Failed(String::new()), false, waiting("failed")),
        (RunState::Interrupted, true, waiting("interrupted")),
        (RunState::Working, true, None),
        (RunState::Thinking, true, None),
        (RunState::WaitingSubagents(0), true, None),
        (RunState::WaitingUser(sleipnir_devflow::session::Wait::Answer), true, None),
    ] {
        assert_eq!(triage::research_idle(&state, has_file), want, "{state:?}, research.md {has_file}");
    }
}

/// A planning FLOW.md: `status`, and `rows` as `(number, decision, state)` changes to ROUTING's.
fn planning_doc(status: &str, rows: &[(u32, &str, &str)]) -> FlowDoc {
    let original = FlowDoc::parse(ROUTING);
    let mut out = String::new();
    for line in ROUTING.lines() {
        let line = if line.starts_with("Status:") { format!("Status: {status}") } else { line.to_owned() };
        let line = match rows.iter().find(|(n, _, _)| line.starts_with(&format!("| {n} |"))) {
            Some((n, decision, state)) => {
                let r = original.row(*n).unwrap();
                format!("| {n} | {} | {decision} | {} | {state} | {} |", r.phase, r.reason, r.pointer).replace("|  |", "| |")
            }
            None => line,
        };
        out.push_str(&line);
        out.push('\n');
    }
    let doc = FlowDoc::parse(&out);
    for (n, decision, _) in rows {
        assert_eq!(doc.row(*n).unwrap().decision, *decision, "row {n} was changed");
    }
    doc
}

#[test]
fn devflow_triage_planning_handoff_table() {
    let waiting = Next::Waiting("planning stopped before Tickets".to_owned());
    for (name, status, rows, want) in [
        ("tickets done", "approved", vec![(8, "run", "done")], Next::Board),
        ("tickets done wins over a bug route", "approved", vec![(8, "run", "done"), (2, "run", "pending")], Next::Board),
        ("tickets done while Status is still routing", "routing", vec![(8, "run", "done")], Next::Board),
        ("bug route approved", "approved", vec![(2, "run", "pending")], Next::Diagnose),
        ("bug route approved, diagnose empty state", "approved", vec![(2, "run", "")], Next::Diagnose),
        ("bug route approved wins over Map", "approved", vec![(2, "run", "pending"), (3, "run", "pending")], Next::Diagnose),
        ("bug route, diagnose already started", "approved", vec![(2, "run", "in progress")], waiting.clone()),
        ("bug route not approved", "routing", vec![(2, "run", "pending")], waiting.clone()),
        ("map needed", "approved", vec![(3, "run", "pending")], Next::Paused("Map")),
        ("prototype needed", "approved", vec![(6, "run", "pending")], Next::Paused("Prototype")),
        ("map wins over prototype", "approved", vec![(3, "run", "pending"), (6, "run", "pending")], Next::Paused("Map")),
        ("map done, prototype needed", "approved", vec![(3, "run", "done"), (6, "run", "pending")], Next::Paused("Prototype")),
        ("map done", "approved", vec![(3, "run", "done")], waiting.clone()),
        ("map skipped", "approved", vec![(3, "skip", "skipped")], waiting.clone()),
        // The model approved the route in the Log but left Status at routing (F95): safe, it waits.
        ("approved only in the Log", "routing", vec![(5, "run", "done")], waiting.clone()),
    ] {
        let mut doc = planning_doc(status, &rows);
        if name == "approved only in the Log" {
            doc.append_log("route approval", "\"looks good, go\"");
        }
        assert_eq!(triage::planning_idle(&doc), want, "{name}");
    }
    assert_eq!(triage::planning_idle(&FlowDoc::parse(INITIAL)), waiting, "nothing written yet");
    // A run that failed or was interrupted never moves the flow on (D23).
    let doc = planning_doc("approved", &[(8, "run", "done")]);
    assert_eq!(triage::planning_end(&RunState::Idle, &doc), Some(Next::Board));
    assert_eq!(triage::planning_end(&RunState::Failed("boom".into()), &doc), Some(Next::Waiting("boom".into())));
    assert_eq!(triage::planning_end(&RunState::Interrupted, &doc), Some(Next::Waiting("interrupted".into())));
    assert_eq!(triage::planning_end(&RunState::Working, &doc), None);
}

#[test]
fn devflow_triage_a_form_while_routing_with_a_route_is_the_route_approval() {
    let routing = FlowDoc::parse(ROUTING);
    assert!(triage::is_route_approval(&routing), "Status routing and rows");
    assert!(!triage::is_route_approval(&FlowDoc::parse(INITIAL)), "routing, but no row yet: a grill round, not the approval");
    assert!(!triage::is_route_approval(&planning_doc("approved", &[])), "a form during approved is not");
    assert!(!triage::is_route_approval(&planning_doc("in progress", &[])));
    assert!(!triage::is_route_approval(&FlowDoc::parse("")));
}

// --- the route label ---

#[test]
fn devflow_triage_route_label_table() {
    let rows = |runs: &[u32]| -> Vec<RouteRow> {
        (0..=11)
            .map(|n| RouteRow {
                number: n,
                phase: format!("Phase {n}"),
                decision: if runs.contains(&n) { "run" } else { "skip" }.into(),
                reason: String::new(),
                state: String::new(),
                pointer: String::new(),
            })
            .collect()
    };
    for (runs, want) in [
        (vec![2], Label::Bug),
        (vec![2, 3, 5], Label::Bug),
        (vec![3], Label::Foggy),
        (vec![6], Label::Foggy),
        (vec![3, 5], Label::Foggy),
        (vec![5], Label::Gaps),
        (vec![5, 7, 8], Label::Gaps),
        (vec![7, 8, 9], Label::Clear),
        (vec![1, 4, 10], Label::Clear),
        (vec![1, 4, 10, 5], Label::Gaps),
        (vec![], Label::Clear),
    ] {
        assert_eq!(triage::route_label(&rows(&runs)), want, "{runs:?}");
    }
    let mut skipped_grill = rows(&[5]);
    skipped_grill[5].decision = "SKIP".into();
    assert_eq!(triage::route_label(&skipped_grill), Label::Clear);
    let mut shouted = rows(&[]);
    shouted[3].decision = " Run ".into();
    assert_eq!(triage::route_label(&shouted), Label::Foggy, "the decision is read without case or padding");
    assert_eq!(triage::route_label(&FlowDoc::parse(ROUTING).route()), Label::Gaps, "the fixture's route skips nothing it needs: Grill runs");
    assert_eq!(Label::Bug.as_str(), "bug");
}

// --- flows.json's `kind` (R3-001) ---

/// A `flows.json` as `main` writes it: a flow record with no `kind` key.
const MAIN_FLOWS: &str = r#"{
  "format": 1,
  "flows": [
    {
      "project": "/p",
      "slug": "export-csv",
      "baseBranch": "main",
      "baseSha": "",
      "integrationBranch": null,
      "phase": "planning",
      "fixRound": 0,
      "waiting": null,
      "tickets": [],
      "sessions": []
    }
  ]
}
"#;

fn flows_json(text: &str) -> Saved {
    let tmp = Tmp::new();
    std::fs::write(saved::path(tmp.path()), text).unwrap();
    saved::load(tmp.path()).unwrap()
}

#[test]
fn devflow_triage_flows_json_without_a_kind_loads_and_writes_none() {
    // A file in main's format loads, with no kind.
    let loaded = flows_json(MAIN_FLOWS);
    assert_eq!(loaded.flows[0].kind, None);
    // A record with no kind writes no `kind` key, so a build that refuses unknown fields reads it.
    let json = serde_json::to_string_pretty(&loaded).unwrap();
    assert!(!json.contains("\"kind\""), "no kind key for a flow without a kind: {json}");
    let tmp = Tmp::new();
    saved::save(tmp.path(), &loaded).unwrap();
    let text = std::fs::read_to_string(saved::path(tmp.path())).unwrap();
    assert!(!text.contains("kind"), "flows.json: {text}");
    assert_eq!(saved::load(tmp.path()).unwrap(), loaded);
}

#[test]
fn devflow_triage_flows_json_keeps_a_kind_across_a_round_trip() {
    let with_kind = MAIN_FLOWS.replace("\"slug\": \"export-csv\",", "\"slug\": \"export-csv\",\n      \"kind\": \"bug\",");
    let loaded = flows_json(&with_kind);
    assert_eq!(loaded.flows[0].kind, Some(Kind::Bug));
    let tmp = Tmp::new();
    saved::save(tmp.path(), &loaded).unwrap();
    let text = std::fs::read_to_string(saved::path(tmp.path())).unwrap();
    assert!(text.contains("\"kind\": \"bug\""), "{text}");
    assert_eq!(saved::load(tmp.path()).unwrap(), loaded);
}

// --- the slug's cut and what `.scratch/<slug>` may already be (R3-002) ---

#[test]
fn devflow_triage_slug_keeps_forty_characters_when_the_forty_first_is_a_dash() {
    let letters = "a".repeat(40);
    let spaced = format!("{}-{}", "x".repeat(10), "y".repeat(29));
    assert_eq!(spaced.len(), 40);
    for (title, want) in [
        (format!("{letters}-b"), letters.clone()),
        (format!("{letters} b"), letters.clone()),
        (format!("{spaced}-b"), spaced.clone()),
        // One letter more and the cut falls back to the last dash inside the forty.
        (format!("{spaced}z-b"), "x".repeat(10)),
    ] {
        let got = triage::slug(&title);
        assert_eq!(got, want, "{title:?}");
        assert!(got.len() <= 40 && !got.ends_with('-'));
    }
}

/// Makes `.scratch/export-csv` with `make`, then a flow of the same title.
#[cfg(unix)]
fn create_over(make: impl FnOnce(&Path, &Path)) -> (Tmp, new::Created) {
    let tmp = Tmp::new();
    let scratch = tmp.path().join(".scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    make(&scratch.join("export-csv"), tmp.path());
    let created = new::create(tmp.path(), "Export CSV", REQUEST).unwrap();
    (tmp, created)
}

#[cfg(unix)]
#[test]
fn devflow_triage_create_never_follows_or_overwrites_what_is_at_the_slugs_path() {
    use std::os::unix::fs::symlink;
    // A plain file.
    let (tmp, created) = create_over(|at, _| std::fs::write(at, "mine").unwrap());
    assert_eq!(created.slug, "export-csv-2");
    assert_eq!(std::fs::read_to_string(tmp.path().join(".scratch/export-csv")).unwrap(), "mine");
    // A symlink to a folder: nothing is written through it.
    let (tmp, created) = create_over(|at, root| {
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        symlink(&elsewhere, at).unwrap();
    });
    assert_eq!(created.slug, "export-csv-2");
    assert_eq!(std::fs::read_dir(tmp.path().join("elsewhere")).unwrap().count(), 0, "nothing written through the link");
    assert!(std::fs::symlink_metadata(tmp.path().join(".scratch/export-csv")).unwrap().file_type().is_symlink());
    // A dangling symlink: not created through either.
    let (tmp, created) = create_over(|at, root| symlink(root.join("gone"), at).unwrap());
    assert_eq!(created.slug, "export-csv-2");
    assert!(!tmp.path().join("gone").exists(), "the link's target was not made");
    assert!(std::fs::symlink_metadata(tmp.path().join(".scratch/export-csv")).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(created.dir.join("FLOW.md")).unwrap(), FlowDoc::new("export-csv-2", REQUEST).to_text());
}

#[test]
fn devflow_triage_create_called_at_once_gives_each_flow_its_own_folder() {
    let tmp = Tmp::new();
    let barrier = std::sync::Barrier::new(8);
    let made: Vec<(String, String)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|i| {
                let (barrier, root) = (&barrier, tmp.path());
                scope.spawn(move || {
                    barrier.wait();
                    let request = format!("request {i}");
                    let created = new::create(root, "Export CSV", &request).unwrap();
                    (created.slug, request)
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let mut slugs: Vec<&str> = made.iter().map(|(slug, _)| slug.as_str()).collect();
    slugs.sort_unstable();
    slugs.dedup();
    assert_eq!(slugs.len(), 8, "eight different folders: {made:?}");
    for (slug, request) in &made {
        let text = std::fs::read_to_string(tmp.path().join(".scratch").join(slug).join("FLOW.md")).unwrap();
        assert_eq!(FlowDoc::parse(&text).request().as_deref(), Some(request.as_str()), "{slug} keeps its own request");
    }
}
