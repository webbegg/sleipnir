//! Review, retro and the bug route's engine (S11, T13 unit A), the pure side: work items (a fix
//! round is tracked like a ticket), the comments file, "Run retro"'s gate, starting a fix, the
//! diagnose hand-off and its design-change line, and a flow session's failure.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::board::{self, Facts, Gate, Handoff, Item, MergeOutcome, Verdict};
use sleipnir_devflow::flow::doc::FlowDoc;
use sleipnir_devflow::flow::review::{self, Comment, DiagnoseFacts, DiagnoseOutcome};
use sleipnir_devflow::flow::tickets::{Ticket, Tickets};
use sleipnir_devflow::session::RunState;
use sleipnir_devflow::session::saved::{FlowRecord, Phase, SessionRecord, TicketRecord, TicketState};

use TicketState::{Blocked, Done, Failed, Ready, Review, Running, Waiting};

// --- helpers ---

fn record(id: &str, state: TicketState) -> TicketRecord {
    TicketRecord { id: id.into(), state, reason: None }
}

fn flow(tickets: Vec<TicketRecord>) -> FlowRecord {
    FlowRecord {
        project: "/p".into(),
        slug: "s".into(),
        base_branch: "main".into(),
        base_sha: "aaa".into(),
        phase: Phase::Review,
        tickets,
        ..FlowRecord::default()
    }
}

fn ticket(n: u32) -> Ticket {
    Ticket {
        number: n,
        file: format!("{n:02}-ticket.md"),
        title: format!("Ticket {n}"),
        what: String::new(),
        blocked_by: "None".into(),
        status: "ready-for-agent".into(),
        criteria: Vec::new(),
    }
}

fn state_of(flow: &FlowRecord, id: &str) -> Option<TicketState> {
    flow.tickets.iter().find(|t| t.id == id).map(|t| t.state)
}

// --- work items ---

#[test]
fn devflow_review_item_ids_round_trip() {
    for (item, id) in [(Item::Ticket(1), "t01"), (Item::Ticket(12), "t12"), (Item::Fix(1), "fix"), (Item::Fix(2), "fix-2"), (Item::Fix(10), "fix-10")]
    {
        assert_eq!(item.id(), id);
        assert_eq!(Item::parse(id), Some(item), "{id}");
    }
    for bad in ["", "t", "fix-", "fix-1", "fix-0", "fix-02", "fix-+3", "fixes", "fix2", "Fix", "integration"] {
        assert_eq!(Item::parse(bad), None, "{bad:?}");
    }
    assert_eq!(Item::from(3), Item::Ticket(3), "a bare number is a ticket's");
    assert_eq!(board::ticket_id(7), "t07", "ticket ids still work");
    assert_eq!(board::ticket_number("fix"), None, "a fix is not a ticket number");
}

#[test]
fn devflow_review_fix_rounds_name_their_item_and_comments_file() {
    assert_eq!(review::fix_item(1), Item::Fix(1));
    assert_eq!(review::fix_item(1).id(), "fix");
    assert_eq!(review::fix_item(2).id(), "fix-2");
    assert_eq!(review::comments_file(1), "review-comments.md");
    assert_eq!(review::comments_file(2), "review-comments-2.md");
    assert_eq!(review::comments_file(3), "review-comments-3.md");
}

#[test]
fn devflow_review_comments_text_is_one_line_per_comment_in_order() {
    let c = |file: &str, line: u32, text: &str| Comment { file: file.into(), line, text: text.into() };
    let text = review::comments_text(&[c("src/a.rs", 12, "rename this"), c("src/b.rs", 3, "two\nlines\r\nhere"), c("README.md", 1, "typo")]);
    assert_eq!(text, "- src/a.rs:12: rename this\n- src/b.rs:3: two lines here\n- README.md:1: typo\n");
    assert_eq!(review::comments_text(&[]), "");
}

// --- the fix loop ---

#[test]
fn devflow_review_run_retro_is_off_while_a_fix_is_open() {
    let cases: [(&str, Vec<TicketRecord>, bool); 10] = [
        ("no fix", vec![record("t01", Done)], true),
        ("fix running", vec![record("t01", Done), record("fix", Running)], false),
        ("fix waiting", vec![record("fix", Waiting)], false),
        ("fix failed", vec![record("fix", Failed)], false),
        ("fix unmerged", vec![record("fix", Review)], false),
        ("fix ready", vec![record("fix", Ready)], false),
        ("fix blocked", vec![record("fix", Blocked)], false),
        ("fix merged", vec![record("t01", Done), record("fix", Done)], true),
        ("second round running", vec![record("fix", Done), record("fix-2", Running)], false),
        ("second round merged", vec![record("fix", Done), record("fix-2", Done)], true),
    ];
    for (what, tickets, enabled) in cases {
        assert_eq!(review::retro_enabled(&flow(tickets)), enabled, "{what}");
    }
}

#[test]
fn devflow_review_start_fix_opens_one_round_at_a_time() {
    let mut flows = vec![flow(vec![record("t01", Done)])];
    assert_eq!(review::start_fix(&mut flows, 0), Ok(Item::Fix(1)));
    assert_eq!((flows[0].fix_round, state_of(&flows[0], "fix")), (1, Some(Running)));
    assert_eq!(board::busy(&flows), 1, "a fix holds a slot at once");
    assert!(review::start_fix(&mut flows, 0).is_err(), "a fix is still open");
    assert_eq!(flows[0].fix_round, 1, "a refusal changes nothing");

    // Through the merge queue like a ticket, then a second round.
    board::apply(&mut flows[0], "fix", board::branch_idle(board::BranchFacts { ahead: 1, clean: true }));
    assert_eq!(flows[0].merge_queue, vec!["fix".to_owned()]);
    assert_eq!(board::next_merge(&flows[0], Gate { merging: false, integration_clean: true }), Some("fix".to_owned()));
    board::apply(&mut flows[0], "fix", board::merge_verdict(&MergeOutcome::Merged));
    assert!(review::retro_enabled(&flows[0]));
    assert_eq!(review::start_fix(&mut flows, 0), Ok(Item::Fix(2)));
    assert_eq!((flows[0].fix_round, state_of(&flows[0], "fix-2")), (2, Some(Running)));
    assert!(!review::retro_enabled(&flows[0]));
}

#[test]
fn devflow_review_close_fix_closes_only_a_fix_waiting_on_no_commits_with_no_session_at_work() {
    let waiting = |id: &str, reason: Option<&str>| TicketRecord { id: id.into(), state: Waiting, reason: reason.map(Into::into) };
    let no_commits = |id: &str| waiting(id, Some("no commits"));
    let session = |ticket: &str, state: &str| SessionRecord {
        id: format!("s-{state}"),
        role: Role::Fix,
        dir: "/wt".into(),
        ticket: Some(ticket.into()),
        state: state.into(),
    };
    let cases = vec![
        ("waiting on no commits", vec![record("t01", Done), no_commits("fix")], vec![session("fix", "idle")], "fix", true),
        ("round two", vec![record("fix", Done), no_commits("fix-2")], vec![], "fix-2", true),
        ("waiting for another reason", vec![waiting("fix", Some("uncommitted changes"))], vec![], "fix", false),
        ("waiting with no reason", vec![waiting("fix", None)], vec![], "fix", false),
        ("running", vec![record("fix", Running)], vec![], "fix", false),
        ("failed", vec![record("fix", Failed)], vec![], "fix", false),
        ("done", vec![record("fix", Done)], vec![], "fix", false),
        ("a ticket", vec![no_commits("t01")], vec![], "t01", false),
        ("no such fix", vec![record("t01", Done)], vec![], "fix", false),
        ("its session works", vec![no_commits("fix")], vec![session("fix", "working")], "fix", false),
        ("its session waits on the user", vec![no_commits("fix")], vec![session("fix", "waitingAnswer")], "fix", false),
    ];
    for (what, tickets, sessions, id, ok) in cases {
        let mut f = FlowRecord { sessions, ..flow(tickets) };
        let before = f.clone();
        assert_eq!(review::may_close_fix(&f, id).is_ok(), ok, "{what}");
        let closed = review::close_fix(&mut f, id);
        assert_eq!(closed.is_ok(), ok, "{what}: {closed:?}");
        if ok {
            assert_eq!(state_of(&f, id), Some(Done), "{what}");
            assert!(!f.merge_queue.iter().any(|q| q == id), "{what}: never queued to merge");
            assert!(review::retro_enabled(&f), "{what}: Run retro's fix gate opens");
        } else {
            assert_eq!(f, before, "{what}: a refusal changes nothing");
            assert!(!closed.unwrap_err().is_empty(), "{what}: a refusal says why");
        }
    }
    // Closed, the round lets the next one start.
    let mut flows = vec![FlowRecord { fix_round: 1, ..flow(vec![record("t01", Done), no_commits("fix")]) }];
    assert!(review::start_fix(&mut flows, 0).is_err(), "the round is open");
    review::close_fix(&mut flows[0], "fix").unwrap();
    assert_eq!(review::start_fix(&mut flows, 0), Ok(Item::Fix(2)));
}

#[test]
fn devflow_review_start_fix_is_refused_when_the_cap_is_full_or_the_base_moved() {
    let busy = FlowRecord { slug: "other".into(), ..flow((1..=4).map(|n| record(&board::ticket_id(n), Running)).collect()) };
    let mut flows = vec![flow(vec![]), busy];
    let refused = review::start_fix(&mut flows, 0).unwrap_err();
    assert!(refused.contains('4'), "{refused}");
    assert_eq!((flows[0].fix_round, flows[0].tickets.len()), (0, 0));

    let mut flows = vec![FlowRecord { waiting: Some(board::base_moved_reason().into()), ..flow(vec![]) }];
    assert!(review::start_fix(&mut flows, 0).is_err(), "the base moved");
    assert!(review::start_fix(&mut flows, 3).is_err(), "no such flow");
}

#[test]
fn devflow_review_fix_records_never_block_done_and_are_never_picked() {
    let tickets = Tickets::new(vec![ticket(1), ticket(2)], Vec::new());
    let mut flows = vec![flow(vec![record("t01", Done), record("t02", Done), record("fix", Running)])];
    let facts = Facts { base_sha: "aaa".into(), gate: Gate { merging: false, integration_clean: true } };
    let plan = board::plan(&mut flows, 0, &tickets, &facts);
    assert!(plan.done, "every ticket from the files is done");
    assert!(plan.start.is_empty());
    assert_eq!(state_of(&flows[0], "fix"), Some(Running), "sync leaves a fix alone");
    assert!(board::states(&flows[0], &tickets).iter().all(|(n, _)| *n == 1 || *n == 2));

    let ready_fix = flow(vec![record("fix-2", Ready)]);
    assert_eq!(board::frontier(&ready_fix, &tickets, 4).unwrap(), [1, 2], "a ready fix is never picked");
    assert_eq!(board::frontier(&ready_fix, &tickets, 1).unwrap(), [1], "nor counted as a ticket");
    assert_eq!(board::handoff(Role::Fix), Some(Handoff::Branch), "a fix's Idle checks its branch");
}

#[test]
fn devflow_review_a_failed_fix_session_fails_its_fix() {
    let mut f = flow(vec![record("fix", Running)]);
    f.sessions.push(SessionRecord { id: "s1".into(), role: Role::Fix, dir: "/w".into(), ticket: Some("fix".into()), state: "failed".into() });
    let verdict = board::failure(&RunState::Failed("boom".into())).unwrap();
    board::apply(&mut f, "fix", verdict);
    assert_eq!((state_of(&f, "fix"), f.tickets[0].reason.as_deref()), (Some(Failed), Some("boom")));
    assert_eq!(board::retry_session(&f, "fix").map(|s| s.id.as_str()), Some("s1"));
    assert!(!review::retro_enabled(&f));
    board::apply(&mut f, "fix", Verdict { state: Done, reason: None });
    assert!(review::retro_enabled(&f));
}

// --- the bug route ---

#[test]
fn devflow_review_diagnose_idle_outcomes() {
    let facts = |ahead, dirty, on_branch, change: Option<&str>| DiagnoseFacts { ahead, dirty, on_branch, design_change: change.map(Into::into) };
    let waiting = |key: &str| DiagnoseOutcome::Waiting(key.to_owned());
    let cases = [
        ("commits, clean", facts(true, false, true, None), DiagnoseOutcome::Review),
        ("no commits", facts(false, false, true, None), waiting("no commits")),
        ("dirty", facts(true, true, true, None), waiting("uncommitted changes")),
        ("dirty, no commits", facts(false, true, true, None), waiting("uncommitted changes")),
        ("design change", facts(false, false, true, Some("needs a new setting")), DiagnoseOutcome::Replan("needs a new setting".into())),
        ("design change wins over commits", facts(true, false, true, Some("x")), DiagnoseOutcome::Replan("x".into())),
    ];
    for (what, facts, outcome) in cases {
        assert_eq!(review::diagnose_idle(&facts), outcome, "{what}");
    }
    let off = review::diagnose_idle(&facts(true, false, false, Some("x")));
    assert!(matches!(off, DiagnoseOutcome::Waiting(_)), "off its branch nothing goes on: {off:?}");
}

fn doc_with_log(lines: &[&str]) -> FlowDoc {
    FlowDoc::parse(&format!("# Flow: s\n\nStatus: in progress\nRequest: \"x\"\n\n## Log\n\n{}\n", lines.join("\n")))
}

#[test]
fn devflow_review_design_change_is_a_diagnosis_line_added_since_the_start() {
    let doc = doc_with_log(&[
        "- L1 (request): \"x\"",
        "- L2 (diagnosis): design change: an old one",
        "- L3 (note): design change: not a diagnosis",
        "- L4 (diagnosis): the cause is the parser",
        "- L5 (diagnosis): design change:  the export needs a new format ",
        "- L6 (diagnosis): design change: a later one",
    ]);
    assert_eq!(review::design_change(&doc, 2).as_deref(), Some("the export needs a new format"), "the first since L2, trimmed");
    assert_eq!(review::design_change(&doc, 1).as_deref(), Some("an old one"));
    assert_eq!(review::design_change(&doc, 6), None, "nothing added since");
    assert_eq!(review::design_change(&doc_with_log(&["- L1 (request): \"x\""]), 0), None);
    assert_eq!(review::log_mark(&doc), 6);
    assert_eq!(review::log_mark(&doc_with_log(&[])), 0);
}

#[test]
fn devflow_review_a_failed_flow_session_leaves_the_flow_waiting() {
    for role in [Role::CodeReview, Role::Retro, Role::Diagnose] {
        let cases = [
            (RunState::Failed("model refused".into()), Some("model refused")),
            (RunState::Failed("  ".into()), Some("failed")),
            (RunState::Interrupted, Some("interrupted")),
            (RunState::Idle, None),
            (RunState::Working, None),
        ];
        for (state, reason) in cases {
            assert_eq!(review::flow_failure(&state).as_deref(), reason, "{} {state:?}", role.key());
        }
    }
}

#[test]
fn devflow_review_flows_json_keeps_the_diagnose_mark_and_reads_old_files() {
    let old = r#"{"project":"/p","slug":"s","baseBranch":"main","baseSha":"","integrationBranch":null,"phase":"diagnose","fixRound":0,"waiting":null,"tickets":[],"sessions":[]}"#;
    let read: FlowRecord = serde_json::from_str(old).unwrap();
    assert_eq!(read.diagnose_log, 0);
    assert!(!serde_json::to_string(&read).unwrap().contains("diagnoseLog"), "not written when 0");
    let marked = FlowRecord { diagnose_log: 4, ..read };
    let json = serde_json::to_string(&marked).unwrap();
    assert!(json.contains("\"diagnoseLog\":4"), "{json}");
    assert_eq!(serde_json::from_str::<FlowRecord>(&json).unwrap(), marked);
}
