//! The build board's engine (S10, T12 unit A), the pure side: Start build's enablement, the
//! frontier and its cap, the columns, the hand-offs, Retry, the base check and the merge queue,
//! and the prompts and sidecar config that carry the branch-safety rules.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::board::{self, BranchFacts, Column, Facts, FrontierError, Gate, Handoff, MergeOutcome, MergerFacts, Refusal, Verdict};
use sleipnir_devflow::flow::doc::FlowDoc;
use sleipnir_devflow::flow::tickets::{Ticket, Tickets};
use sleipnir_devflow::session::saved::{self, FlowRecord, Phase, Saved, SessionRecord, TicketRecord, TicketState};
use sleipnir_devflow::session::{RunState, Wait};

use TicketState::{Blocked, Done, Failed, Ready, Review, Running, Waiting};

// --- helpers ---

/// A ticket numbered `n`, titled `Ticket n`, blocked by `blocked_by` as written.
fn ticket(n: u32, blocked_by: &str) -> Ticket {
    Ticket {
        number: n,
        file: format!("{n:02}-ticket.md"),
        title: format!("Ticket {n}"),
        what: String::new(),
        blocked_by: blocked_by.into(),
        status: "ready-for-agent".into(),
        criteria: Vec::new(),
    }
}

fn tickets(list: &[(u32, &str)]) -> Tickets {
    Tickets::new(list.iter().map(|(n, b)| ticket(*n, b)).collect(), Vec::new())
}

fn record(id: &str, state: TicketState) -> TicketRecord {
    TicketRecord { id: id.into(), state, reason: None }
}

fn session(id: &str, role: Role, ticket: Option<&str>, state: &str) -> SessionRecord {
    SessionRecord { id: id.into(), role, dir: "/w".into(), ticket: ticket.map(Into::into), state: state.into() }
}

fn flow(slug: &str, tickets: Vec<TicketRecord>, sessions: Vec<SessionRecord>) -> FlowRecord {
    FlowRecord {
        project: "/p".into(),
        slug: slug.into(),
        base_branch: "main".into(),
        base_sha: "aaa".into(),
        phase: Phase::Build,
        tickets,
        sessions,
        ..FlowRecord::default()
    }
}

/// A `FLOW.md` whose Tickets row (8) is in `state`.
fn doc_with_tickets(state: &str) -> FlowDoc {
    FlowDoc::parse(&format!(
        "# Flow: s\n\nStatus: approved\nRequest: \"x\"\n\n## Route\n\n| # | Phase | Decision | Reason | State | Pointer |\n| --- | --- | --- | --- | --- | --- |\n| 7 | Spec | run | always | done | |\n| 8 | Tickets | run | always | {state} | |\n| 9 | Build | run | always | pending | |\n\n## Log\n\n- L1 (request): \"x\"\n"
    ))
}

fn states(flow: &FlowRecord, set: &Tickets) -> Vec<(u32, TicketState)> {
    board::states(flow, set)
}

// --- Start build ---

#[test]
fn devflow_board_start_build_enablement_as_table() {
    let one = tickets(&[(1, "None")]);
    let twice = Tickets::new(vec![ticket(1, "None"), Ticket { file: "01-other.md".into(), ..ticket(1, "None") }], Vec::new());
    let unreadable = Tickets::new(Vec::new(), vec!["notes.md".into()]);
    let empty = Tickets::default();
    let table: Vec<(&str, FlowDoc, &Tickets, Result<(), Refusal>)> = vec![
        ("tickets done, one ticket", doc_with_tickets("done"), &one, Ok(())),
        ("Done in any case", doc_with_tickets("Done"), &one, Ok(())),
        ("tickets pending", doc_with_tickets("pending"), &one, Err(Refusal::TicketsNotDone)),
        ("tickets in progress", doc_with_tickets("in progress"), &one, Err(Refusal::TicketsNotDone)),
        ("no Tickets row", FlowDoc::parse("# Flow: s\n\nStatus: approved\n"), &one, Err(Refusal::TicketsNotDone)),
        ("done, but no ticket parses", doc_with_tickets("done"), &unreadable, Err(Refusal::NoTickets)),
        ("done, but no ticket at all", doc_with_tickets("done"), &empty, Err(Refusal::NoTickets)),
        ("two tickets with one number", doc_with_tickets("done"), &twice, Err(Refusal::Duplicates(vec![1]))),
    ];
    for (name, doc, set, want) in table {
        assert_eq!(board::can_start_build(&doc, set), want, "{name}");
    }
    assert_eq!(Refusal::TicketsNotDone.to_string(), "Tickets are not done in FLOW.md");
    assert_eq!(Refusal::NoTickets.to_string(), "No ticket could be read");
    assert_eq!(Refusal::Duplicates(vec![1, 3]).to_string(), "More than one ticket is numbered 1, 3, and their branches would collide");
}

/// The live run's tickets wrote `Blocked by: 01.` inside a paragraph, not the template's own
/// `**Blocked by:**` line, so every ticket read as unblocked and all three started at once.
#[test]
fn devflow_board_start_build_refuses_tickets_without_a_blocked_by_line() {
    let mut set = tickets(&[(1, "None"), (2, ""), (3, "  "), (4, "")]);
    // A ticket already done waits on nothing: it is not counted.
    set.list[3].status = "done".into();
    assert_eq!(board::can_start_build(&doc_with_tickets("done"), &set), Err(Refusal::NoBlockedBy(vec![2, 3])));
    assert_eq!(
        Refusal::NoBlockedBy(vec![2, 3]).to_string(),
        "Tickets 2, 3 don't say what they're blocked by (a **Blocked by:** line, `None` if nothing), so the build can't order them"
    );
    set.list[1].status = "done".into();
    set.list[2].status = "Done".into();
    assert_eq!(board::can_start_build(&doc_with_tickets("done"), &set), Ok(()), "only done tickets lack the line");
}

#[test]
fn devflow_board_ticket_ids_are_t_and_two_digits() {
    for (n, id) in [(1, "t01"), (12, "t12"), (100, "t100")] {
        assert_eq!(board::ticket_id(n), id);
        assert_eq!(board::ticket_number(id), Some(n));
    }
    for bad in ["", "t", "01", "tx", "t-1", "x01"] {
        assert_eq!(board::ticket_number(bad), None, "{bad:?}");
    }
}

// --- blocked and ready ---

#[test]
fn devflow_board_blocked_and_ready_come_from_the_edges() {
    let chain = tickets(&[(1, "None"), (2, "01"), (3, "02")]);
    let diamond = tickets(&[(1, "None"), (2, "01"), (3, "01"), (4, "02, 03")]);
    let unmatched = tickets(&[(1, "None"), (2, "Streaming writer"), (3, "01, 09")]);
    type Case<'a> = (&'a str, &'a Tickets, Vec<TicketRecord>, Vec<(u32, TicketState)>);
    let table: Vec<Case> = vec![
        ("chain, nothing done", &chain, vec![], vec![(1, Ready), (2, Blocked), (3, Blocked)]),
        ("chain, first done", &chain, vec![record("t01", Done)], vec![(1, Done), (2, Ready), (3, Blocked)]),
        ("chain, first running", &chain, vec![record("t01", Running)], vec![(1, Running), (2, Blocked), (3, Blocked)]),
        ("chain, first in review is not done", &chain, vec![record("t01", Review)], vec![(1, Review), (2, Blocked), (3, Blocked)]),
        ("diamond, first done", &diamond, vec![record("t01", Done)], vec![(1, Done), (2, Ready), (3, Ready), (4, Blocked)]),
        ("diamond, one side done", &diamond, vec![record("t01", Done), record("t02", Done)], vec![(1, Done), (2, Done), (3, Ready), (4, Blocked)]),
        (
            "diamond, both sides done",
            &diamond,
            vec![record("t01", Done), record("t02", Done), record("t03", Done)],
            vec![(1, Done), (2, Done), (3, Done), (4, Ready)],
        ),
        ("an unmatched item keeps a ticket blocked", &unmatched, vec![record("t01", Done)], vec![(1, Done), (2, Blocked), (3, Blocked)]),
        ("a failed ticket stays failed", &chain, vec![record("t01", Failed)], vec![(1, Failed), (2, Blocked), (3, Blocked)]),
        ("a waiting ticket stays waiting", &chain, vec![record("t01", Waiting)], vec![(1, Waiting), (2, Blocked), (3, Blocked)]),
    ];
    for (name, set, records, want) in table {
        assert_eq!(states(&flow("s", records, vec![]), set), want, "{name}");
    }
}

#[test]
fn devflow_board_a_ticket_file_marked_done_counts_as_done() {
    let mut set = tickets(&[(1, "None"), (2, "01")]);
    set.list[0].status = "done".into();
    assert_eq!(states(&flow("s", vec![], vec![]), &set), [(1, Done), (2, Ready)]);
    // A started ticket's record wins over its file.
    assert_eq!(states(&flow("s", vec![record("t01", Running)], vec![]), &set), [(1, Running), (2, Blocked)]);
}

#[test]
fn devflow_board_sync_adds_records_and_moves_blocked_to_ready_only() {
    let chain = tickets(&[(1, "None"), (2, "01"), (3, "02")]);
    let mut f = flow("s", vec![record("t01", Done), record("t02", Blocked), record("t09", Running)], vec![]);
    assert!(board::sync(&mut f, &chain));
    let got: Vec<(&str, TicketState)> = f.tickets.iter().map(|t| (t.id.as_str(), t.state)).collect();
    assert_eq!(got, [("t01", Done), ("t02", Ready), ("t09", Running), ("t03", Blocked)], "t09 has no file and is left alone");
    assert!(!board::sync(&mut f, &chain), "a second sync changes nothing");
}

// --- the frontier ---

fn running(ticket: &str) -> SessionRecord {
    session(&format!("s-{ticket}"), Role::Implementer, Some(ticket), "working")
}

/// The frontier of flow `at` among `flows`, with the cap's free slots.
fn frontier_of(flows: &[FlowRecord], at: usize, set: &Tickets) -> Result<Vec<u32>, FrontierError> {
    board::frontier(&flows[at], set, board::free_slots(flows))
}

#[test]
fn devflow_board_frontier_chain_and_diamond() {
    let chain = tickets(&[(1, "None"), (2, "01"), (3, "02")]);
    let diamond = tickets(&[(1, "None"), (2, "01"), (3, "01"), (4, "02, 03")]);
    let none = flow("s", vec![], vec![]);
    assert_eq!(frontier_of(std::slice::from_ref(&none), 0, &chain), Ok(vec![1]), "a chain starts at its head");
    assert_eq!(frontier_of(std::slice::from_ref(&none), 0, &diamond), Ok(vec![1]));
    let first_done = flow("s", vec![record("t01", Done)], vec![]);
    assert_eq!(frontier_of(std::slice::from_ref(&first_done), 0, &chain), Ok(vec![2]));
    assert_eq!(frontier_of(&[first_done], 0, &diamond), Ok(vec![2, 3]), "the diamond's sides start together, by number");
    let both = flow("s", vec![record("t01", Done), record("t02", Done), record("t03", Done)], vec![]);
    assert_eq!(frontier_of(&[both], 0, &diamond), Ok(vec![4]));
    let all_done = flow("s", (1..=4).map(|n| record(&board::ticket_id(n), Done)).collect(), vec![]);
    assert_eq!(frontier_of(&[all_done], 0, &diamond), Ok(vec![]));
}

#[test]
fn devflow_board_frontier_is_capped_at_four_less_the_ticket_sessions_running_or_waiting() {
    let wide = tickets(&(1..=8).map(|n| (n, "None")).collect::<Vec<_>>());
    type Case = (&'static str, Vec<SessionRecord>, Vec<TicketRecord>, Vec<u32>);
    let table: Vec<Case> = vec![
        ("nothing running", vec![], vec![], vec![1, 2, 3, 4]),
        ("one working", vec![running("t01")], vec![record("t01", Running)], vec![2, 3, 4]),
        (
            "two working, one waiting on an approval",
            vec![running("t01"), running("t02"), session("s3", Role::Implementer, Some("t03"), "waitingApproval")],
            vec![record("t01", Running), record("t02", Running), record("t03", Running)],
            vec![4],
        ),
        (
            "waiting on an answer and on subagents count",
            vec![
                session("s1", Role::Implementer, Some("t01"), "waitingAnswer"),
                session("s2", Role::Fix, Some("t02"), "waitingSubagents"),
                session("s3", Role::Merger, Some("t03"), "thinking"),
                session("s4", Role::Implementer, Some("t04"), "retrying"),
            ],
            vec![record("t01", Running), record("t02", Running), record("t03", Running), record("t04", Running)],
            vec![],
        ),
        (
            "idle, failed and interrupted sessions hold no slot",
            vec![
                session("s1", Role::Implementer, Some("t01"), "idle"),
                session("s2", Role::Implementer, Some("t02"), "failed"),
                session("s3", Role::Implementer, Some("t03"), "interrupted"),
            ],
            vec![record("t01", Review), record("t02", Failed), record("t03", Failed)],
            vec![4, 5, 6, 7],
        ),
        (
            "a running ticket whose session went idle holds its slot until its hand-off moves it",
            vec![session("s1", Role::Implementer, Some("t01"), "idle"), session("s2", Role::Implementer, Some("t02"), "failed")],
            vec![record("t01", Running), record("t02", Running)],
            vec![3, 4],
        ),
        (
            "a ticket just started, its session not made yet, holds its slot",
            vec![running("t01")],
            vec![record("t01", Running), record("t02", Running)],
            vec![3, 4],
        ),
        (
            "research, planning, diagnose, code review and retro take none",
            vec![
                session("r", Role::Research, None, "working"),
                session("p", Role::Planning, None, "working"),
                session("d", Role::Diagnose, None, "working"),
                session("c", Role::CodeReview, None, "working"),
                session("t", Role::Retro, None, "working"),
            ],
            vec![],
            vec![1, 2, 3, 4],
        ),
    ];
    for (name, sessions, records, want) in table {
        let f = flow("s", records, sessions);
        assert_eq!(frontier_of(&[f], 0, &wide), Ok(want), "{name}");
    }
}

#[test]
fn devflow_board_failed_and_waiting_tickets_are_never_picked_again() {
    let set = tickets(&[(1, "None"), (2, "None"), (3, "None"), (4, "None")]);
    let f = flow(
        "s",
        vec![record("t01", Failed), record("t02", Waiting), record("t03", Review)],
        vec![
            session("s1", Role::Implementer, Some("t01"), "failed"),
            session("s2", Role::Implementer, Some("t02"), "idle"),
            session("s3", Role::Implementer, Some("t03"), "idle"),
        ],
    );
    assert_eq!(frontier_of(&[f], 0, &set), Ok(vec![4]));
    // Even a record that was put back to ready, once a session of it exists, is never started again.
    let f = flow("s", vec![record("t01", Ready)], vec![session("s1", Role::Implementer, Some("t01"), "idle")]);
    assert_eq!(frontier_of(&[f], 0, &tickets(&[(1, "None")])), Ok(vec![]));
}

#[test]
fn devflow_board_a_cycle_is_an_error_and_no_frontier() {
    let cyclic = tickets(&[(1, "None"), (2, "03"), (3, "02")]);
    let f = flow("s", vec![], vec![]);
    assert_eq!(frontier_of(&[f], 0, &cyclic), Err(FrontierError::Cycle(vec![vec![2, 3]])), "ticket 1 could start, but there is no frontier");
    let own = tickets(&[(1, "01")]);
    assert_eq!(frontier_of(&[flow("s", vec![], vec![])], 0, &own), Err(FrontierError::Cycle(vec![vec![1]])));
}

#[test]
fn devflow_board_duplicate_numbers_are_an_error_and_no_frontier() {
    let twice = Tickets::new(vec![ticket(1, "None"), Ticket { file: "01-other.md".into(), ..ticket(1, "None") }, ticket(2, "None")], Vec::new());
    assert_eq!(frontier_of(&[flow("s", vec![], vec![])], 0, &twice), Err(FrontierError::Duplicates(vec![1])));
}

#[test]
fn devflow_board_flows_building_at_once_share_the_cap() {
    let wide = tickets(&(1..=6).map(|n| (n, "None")).collect::<Vec<_>>());
    let a = flow("a", vec![record("t01", Running), record("t02", Running)], vec![running("t01"), running("t02")]);
    let b = flow("b", vec![], vec![]);
    let flows = [a.clone(), b];
    assert_eq!(board::busy(&flows), 2);
    assert_eq!(board::free_slots(&flows), 2);
    assert_eq!(frontier_of(&flows, 1, &wide), Ok(vec![1, 2]), "flow b gets what flow a leaves");
    // Both full: the other flow's three sessions leave one.
    let c = flow("c", vec![], vec![running("t01"), running("t02"), running("t03")]);
    assert_eq!(frontier_of(&[c, flow("d", vec![], vec![])], 1, &wide), Ok(vec![1]));
    // A research session in another flow does not count.
    let research = flow("r", vec![], vec![session("r1", Role::Research, None, "working")]);
    assert_eq!(board::busy(&[research.clone(), a]), 2);
    assert_eq!(frontier_of(&[research, flow("d", vec![], vec![])], 1, &wide), Ok(vec![1, 2, 3, 4]));
    // No free slot, no frontier (and no underflow with more than four).
    let five = flow("e", vec![], (1..=5).map(|n| running(&format!("t{n:02}"))).collect());
    assert_eq!(board::free_slots(std::slice::from_ref(&five)), 0);
    assert_eq!(frontier_of(&[five, flow("d", vec![], vec![])], 1, &wide), Ok(vec![]));
}

// --- columns ---

#[test]
fn devflow_board_column_per_ticket_state() {
    for (state, want) in [
        (Blocked, Column::Queue),
        (Ready, Column::Queue),
        (Running, Column::Running),
        (Waiting, Column::Waiting),
        (Failed, Column::Waiting),
        (Review, Column::Review),
        (Done, Column::Done),
    ] {
        assert_eq!(board::column(state), want, "{state:?}");
    }
    assert_eq!(Column::ALL, [Column::Queue, Column::Running, Column::Waiting, Column::Review, Column::Done]);
}

// --- the implementer's Idle ---

fn verdict(state: TicketState, reason: Option<&str>) -> Verdict {
    Verdict { state, reason: reason.map(Into::into) }
}

#[test]
fn devflow_board_implementer_idle_hand_off_as_table() {
    for (name, facts, want) in [
        ("ahead and clean", BranchFacts { ahead: 2, clean: true }, verdict(Review, None)),
        ("one commit, clean", BranchFacts { ahead: 1, clean: true }, verdict(Review, None)),
        ("no commits, clean", BranchFacts { ahead: 0, clean: true }, verdict(Waiting, Some("no commits"))),
        ("ahead, dirty", BranchFacts { ahead: 3, clean: false }, verdict(Waiting, Some("uncommitted changes"))),
        ("no commits, dirty", BranchFacts { ahead: 0, clean: false }, verdict(Waiting, Some("uncommitted changes"))),
    ] {
        assert_eq!(board::branch_idle(facts), want, "{name}");
    }
}

#[test]
fn devflow_board_leftovers_name_only_a_retry_of_a_ticket_agent_waiting_on_uncommitted_changes() {
    let uncommitted = |id: &str, reason: &str| TicketRecord { id: id.into(), state: Waiting, reason: Some(reason.into()) };
    let named = "uncommitted changes: Cargo.lock";
    for (name, ticket, role, before, want) in [
        ("an implementer, named", uncommitted("t01", named), Role::Implementer, None, true),
        ("an implementer, as saved before names", uncommitted("t01", "uncommitted changes"), Role::Implementer, None, true),
        ("no commits", uncommitted("t01", "no commits"), Role::Implementer, None, false),
        ("failed", TicketRecord { state: Failed, ..uncommitted("t01", "interrupted") }, Role::Implementer, None, false),
        ("a merger", uncommitted("t01", named), Role::Merger, None, false),
        // A fix's Retry marks it running first, keeping what it was.
        ("a fix, from before the Retry", record("fix", Running), Role::Fix, Some(verdict(Waiting, Some(named))), true),
        ("a fix waiting on no commits", record("fix", Running), Role::Fix, Some(verdict(Waiting, Some("no commits"))), false),
        ("a running fix", record("fix", Running), Role::Fix, None, false),
    ] {
        let id = ticket.id.clone();
        let f = flow("s", vec![ticket], vec![session("s1", role, Some(&id), "idle")]);
        assert_eq!(board::retry_names_leftovers(&f, "s1", before.as_ref()), want, "{name}");
        assert!(!board::retry_names_leftovers(&f, "other", before.as_ref()), "{name}: another session");
    }
}

#[test]
fn devflow_board_each_ticket_role_goes_idle_to_its_own_hand_off() {
    assert_eq!(board::handoff(Role::Implementer), Some(Handoff::Branch));
    assert_eq!(board::handoff(Role::Fix), Some(Handoff::Branch), "a fix is handled like a ticket");
    assert_eq!(board::handoff(Role::Merger), Some(Handoff::Merger));
    for role in [Role::Research, Role::Planning, Role::Diagnose, Role::CodeReview, Role::Retro] {
        assert_eq!(board::handoff(role), None, "{role:?}");
    }
}

// --- the merger's Idle ---

#[test]
fn devflow_board_merger_idle_as_table() {
    for (name, facts, state, reason, pause) in [
        ("merged and clean", MergerFacts { merged: true, clean: true }, Done, None, false),
        ("not merged, clean", MergerFacts { merged: false, clean: true }, Waiting, Some("the branch is not merged"), true),
        ("merged, dirty", MergerFacts { merged: true, clean: false }, Waiting, Some("the integration worktree is not clean"), true),
        ("not merged, dirty", MergerFacts { merged: false, clean: false }, Waiting, Some("the integration worktree is not clean"), true),
    ] {
        let got = board::merger_idle(facts);
        assert_eq!(got.verdict, verdict(state, reason), "{name}");
        assert_eq!(got.pause, pause, "{name}: the queue pauses");
    }
}

#[test]
fn devflow_board_merge_results_become_verdicts() {
    for (outcome, want) in [
        (MergeOutcome::Merged, verdict(Done, None)),
        (MergeOutcome::Conflict, verdict(Waiting, Some("merge conflict"))),
        (MergeOutcome::Failed("hook said no".into()), verdict(Waiting, Some("hook said no"))),
        (MergeOutcome::Failed("  ".into()), verdict(Waiting, Some("the merge failed"))),
    ] {
        assert_eq!(board::merge_verdict(&outcome), want, "{outcome:?}");
    }
}

// --- failure ---

#[test]
fn devflow_board_failed_or_interrupted_ticket_sessions_fail_the_ticket() {
    for (state, want) in [
        (RunState::Failed("model refused".into()), Some(verdict(Failed, Some("model refused")))),
        (RunState::Failed(String::new()), Some(verdict(Failed, Some("failed")))),
        (RunState::Interrupted, Some(verdict(Failed, Some("interrupted")))),
        (RunState::Idle, None),
        (RunState::Working, None),
        (RunState::Retrying, None),
        (RunState::WaitingUser(Wait::Approval), None),
    ] {
        assert_eq!(board::failure(&state), want, "{state:?}");
    }
}

#[test]
fn devflow_board_applying_a_verdict_sets_the_ticket_and_keeps_the_queue() {
    let mut f = flow("s", vec![record("t01", Running), record("t02", Running), record("t03", Running)], vec![]);
    board::apply(&mut f, "t02", verdict(Review, None));
    board::apply(&mut f, "t01", verdict(Review, None));
    board::apply(&mut f, "t02", verdict(Review, None));
    assert_eq!(f.merge_queue, ["t02", "t01"], "arrival order, and a ticket queues once");
    board::apply(&mut f, "t02", verdict(Done, None));
    assert_eq!(f.merge_queue, ["t01"], "a ticket that leaves review leaves the queue");
    board::apply(&mut f, "t03", verdict(Failed, Some("interrupted")));
    let t3 = f.tickets.iter().find(|t| t.id == "t03").unwrap();
    assert_eq!((t3.state, t3.reason.as_deref()), (Failed, Some("interrupted")));
    board::apply(&mut f, "t03", verdict(Running, None));
    assert_eq!(f.tickets[2].reason, None, "a running ticket has no reason");
    board::apply(&mut f, "t77", verdict(Done, None));
    assert_eq!(f.tickets.len(), 3, "an unknown ticket is ignored");
    board::start_ticket(&mut f, 1);
    assert_eq!(f.tickets[0].state, Running);
    assert!(f.merge_queue.is_empty(), "started again, it is out of the queue");
}

#[test]
fn devflow_board_the_merger_verdict_pauses_the_queue() {
    let mut f = flow("s", vec![record("t01", Running)], vec![]);
    board::apply_merger(&mut f, "t01", board::merger_idle(MergerFacts { merged: false, clean: false }));
    assert!(f.merge_paused);
    assert_eq!(f.tickets[0].state, Waiting);
    board::apply_merger(&mut f, "t01", board::merger_idle(MergerFacts { merged: true, clean: true }));
    assert_eq!(f.tickets[0].state, Done);
    assert!(f.merge_paused, "a good merger does not lift a pause: the clean worktree does");
}

// --- Retry ---

#[test]
fn devflow_board_retry_targets_the_session_whose_failure_set_the_state() {
    let sessions = vec![
        session("imp", Role::Implementer, Some("t01"), "failed"),
        session("imp2", Role::Implementer, Some("t02"), "idle"),
        session("mrg2", Role::Merger, Some("t02"), "failed"),
        session("imp3", Role::Implementer, Some("t03"), "idle"),
        session("mrg3", Role::Merger, Some("t03"), "interrupted"),
        session("res", Role::Research, None, "failed"),
        session("fix", Role::Fix, Some("t04"), "interrupted"),
    ];
    let f = flow("s", vec![], sessions);
    for (ticket, want) in [
        ("t01", Some(("imp", Role::Implementer))),
        ("t02", Some(("mrg2", Role::Merger))),
        ("t03", Some(("mrg3", Role::Merger))),
        ("t04", Some(("fix", Role::Fix))),
        ("t09", None),
    ] {
        assert_eq!(board::retry_session(&f, ticket).map(|s| (s.id.as_str(), s.role)), want, "{ticket}");
    }
    // The implementer's retry then ends in the implementer's hand-off, the merger's in the merger's.
    assert_eq!(board::handoff(Role::Implementer), Some(Handoff::Branch));
    assert_eq!(board::handoff(Role::Merger), Some(Handoff::Merger));
}

#[test]
fn devflow_board_retry_falls_back_to_the_ticket_s_last_session() {
    let f = flow("s", vec![], vec![session("a", Role::Implementer, Some("t01"), "idle"), session("b", Role::Merger, Some("t01"), "idle")]);
    assert_eq!(board::retry_session(&f, "t01").map(|s| s.id.as_str()), Some("b"));
}

// --- the base check ---

#[test]
fn devflow_board_base_check_as_table() {
    let mut f = flow("s", vec![], vec![]);
    f.base_sha = "aaa".into();
    assert_eq!(board::base_moved(&f, "aaa"), None, "the same sha: fine");
    assert_eq!(board::base_moved(&f, "bbb").as_deref(), Some("the base branch moved"));
    f.base_sha = String::new();
    assert_eq!(board::base_moved(&f, "bbb"), None, "before Start build nothing is recorded, so nothing is checked");
}

#[test]
fn devflow_board_use_new_base_records_the_sha_and_lifts_the_wait() {
    let mut f = flow("s", vec![], vec![]);
    f.waiting = Some("the base branch moved".into());
    board::use_new_base(&mut f, "bbb");
    assert_eq!((f.base_sha.as_str(), f.waiting.as_deref()), ("bbb", None));
    f.waiting = Some("interrupted".into());
    board::use_new_base(&mut f, "ccc");
    assert_eq!((f.base_sha.as_str(), f.waiting.as_deref()), ("ccc", Some("interrupted")), "another wait stays");
}

// --- the merge queue ---

fn queued(ids: &[&str], sessions: Vec<SessionRecord>) -> FlowRecord {
    let mut f = flow("s", ids.iter().map(|id| record(id, Review)).collect(), sessions);
    f.merge_queue = ids.iter().map(|s| (*s).to_owned()).collect();
    f
}

const FREE: Gate = Gate { merging: false, integration_clean: true };

#[test]
fn devflow_board_the_merge_queue_goes_in_arrival_order_one_at_a_time() {
    let f = queued(&["t03", "t01", "t02"], vec![]);
    assert_eq!(board::next_merge(&f, FREE).as_deref(), Some("t03"), "arrival order, not ticket order");
    assert_eq!(board::next_merge(&f, Gate { merging: true, ..FREE }), None, "one merge at a time");
    let mut f = f;
    board::apply(&mut f, "t03", verdict(Done, None));
    assert_eq!(board::next_merge(&f, FREE).as_deref(), Some("t01"), "the next one follows");
    assert_eq!(board::next_merge(&queued(&[], vec![]), FREE), None);
}

#[test]
fn devflow_board_no_merge_while_a_merger_or_code_review_works_in_integration() {
    for (role, state, blocked) in [
        (Role::Merger, "working", true),
        (Role::Merger, "waitingApproval", true),
        (Role::Merger, "waitingAnswer", true),
        (Role::Merger, "thinking", true),
        (Role::CodeReview, "working", true),
        (Role::CodeReview, "waitingSubagents", true),
        (Role::Merger, "idle", false),
        (Role::Merger, "failed", false),
        (Role::CodeReview, "interrupted", false),
        (Role::Implementer, "working", false),
        (Role::Research, "working", false),
        (Role::Fix, "working", false),
    ] {
        let f = queued(&["t01"], vec![session("x", role, if role == Role::Merger { Some("t09") } else { None }, state)]);
        assert_eq!(board::next_merge(&f, FREE).is_none(), blocked, "{role:?} {state}");
    }
}

#[test]
fn devflow_board_a_paused_queue_merges_nothing_until_the_worktree_is_clean() {
    let mut f = queued(&["t01"], vec![]);
    f.merge_paused = true;
    assert_eq!(board::next_merge(&f, FREE), None, "paused");
    assert_eq!(board::next_merge(&f, Gate { integration_clean: false, ..FREE }), None);
    let mut flows = [f];
    let set = tickets(&[(1, "None")]);
    let dirty = Facts { base_sha: "aaa".into(), gate: Gate { integration_clean: false, ..FREE } };
    assert_eq!(board::plan(&mut flows, 0, &set, &dirty).merge, None);
    assert!(flows[0].merge_paused, "still paused while dirty");
    let clean = Facts { base_sha: "aaa".into(), gate: FREE };
    assert_eq!(board::plan(&mut flows, 0, &set, &clean).merge.as_deref(), Some("t01"));
    assert!(!flows[0].merge_paused, "a clean worktree lifts the pause");
}

// --- the plan: what to start, merge or wait on ---

#[test]
fn devflow_board_plan_says_what_to_start_merge_or_wait_on() {
    let set = tickets(&[(1, "None"), (2, "01"), (3, "None"), (4, "None"), (5, "None"), (6, "None")]);
    let mut f = flow("s", vec![record("t01", Done), record("t03", Review)], vec![running("t04")]);
    f.tickets.push(record("t04", Running));
    f.merge_queue = vec!["t03".into()];
    let mut flows = [f];
    let facts = Facts { base_sha: "aaa".into(), gate: FREE };
    let plan = board::plan(&mut flows, 0, &set, &facts);
    assert_eq!(plan.start, [2, 5, 6], "t02 unblocked by t01, then t05 and t06; one slot is the running t04's");
    assert_eq!(plan.merge.as_deref(), Some("t03"));
    assert_eq!((plan.waiting, plan.error, plan.done), (None, None, false));
    assert_eq!(flows[0].tickets.iter().find(|t| t.id == "t02").map(|t| t.state), Some(Ready), "the records follow the edges");
}

#[test]
fn devflow_board_plan_with_the_base_moved_starts_and_merges_nothing() {
    let set = tickets(&[(1, "None"), (2, "None")]);
    let mut f = flow("s", vec![record("t02", Review)], vec![]);
    f.merge_queue = vec!["t02".into()];
    let mut flows = [f];
    let facts = Facts { base_sha: "bbb".into(), gate: FREE };
    let plan = board::plan(&mut flows, 0, &set, &facts);
    assert_eq!((plan.start.as_slice(), plan.merge.as_deref()), (&[][..], None));
    assert_eq!(plan.waiting.as_deref(), Some("the base branch moved"));
    assert_eq!(flows[0].waiting.as_deref(), Some("the base branch moved"));
    board::use_new_base(&mut flows[0], "bbb");
    let plan = board::plan(&mut flows, 0, &set, &facts);
    assert_eq!((plan.start, plan.merge.as_deref(), plan.waiting), (vec![1], Some("t02"), None), "Use new base lets the flow go on");
}

#[test]
fn devflow_board_plan_before_start_build_does_not_check_the_base() {
    let set = tickets(&[(1, "None")]);
    let mut f = flow("s", vec![], vec![]);
    f.base_sha = String::new();
    let mut flows = [f];
    let facts = Facts { base_sha: "whatever".into(), gate: FREE };
    let plan = board::plan(&mut flows, 0, &set, &facts);
    assert_eq!((plan.start, plan.waiting), (vec![1], None));
}

#[test]
fn devflow_board_plan_reports_a_cycle_and_when_every_ticket_is_done() {
    let cyclic = tickets(&[(1, "None"), (2, "03"), (3, "02")]);
    let mut flows = [flow("s", vec![], vec![])];
    let facts = Facts { base_sha: "aaa".into(), gate: FREE };
    let plan = board::plan(&mut flows, 0, &cyclic, &facts);
    assert_eq!((plan.start.as_slice(), plan.error), (&[][..], Some(FrontierError::Cycle(vec![vec![2, 3]]))));
    assert!(!plan.done);

    let set = tickets(&[(1, "None"), (2, "01")]);
    let mut flows = [flow("s", vec![record("t01", Done), record("t02", Done)], vec![])];
    let plan = board::plan(&mut flows, 0, &set, &facts);
    assert!(plan.done, "every ticket is done: code review next (S11)");
    let mut flows = [flow("s", vec![record("t01", Done)], vec![])];
    assert!(!board::plan(&mut flows, 0, &set, &facts).done);
    let mut flows = [flow("s", vec![], vec![])];
    assert!(!board::plan(&mut flows, 0, &Tickets::default(), &facts).done, "no tickets is not done");
}

// --- flows.json ---

#[test]
fn devflow_board_an_old_flows_json_still_reads_and_empty_fields_are_not_written() {
    let old = r#"{"format":1,"flows":[{"project":"/p","slug":"s","baseBranch":"main","baseSha":"aaa","integrationBranch":null,"phase":"build","fixRound":0,"waiting":null,"tickets":[],"sessions":[]}]}"#;
    let saved: Saved = serde_json::from_str(old).unwrap();
    assert!(saved.flows[0].merge_queue.is_empty() && !saved.flows[0].merge_paused);
    let back = serde_json::to_string(&saved).unwrap();
    assert!(!back.contains("mergeQueue") && !back.contains("mergePaused"), "{back}");
    let mut with = saved.clone();
    with.flows[0].merge_queue = vec!["t02".into(), "t01".into()];
    with.flows[0].merge_paused = true;
    let json = serde_json::to_string(&with).unwrap();
    assert!(json.contains(r#""mergeQueue":["t02","t01"]"#) && json.contains(r#""mergePaused":true"#), "{json}");
    assert_eq!(serde_json::from_str::<Saved>(&json).unwrap(), with);
    assert!(saved::load(std::path::Path::new("/definitely/not/here")).unwrap().flows.is_empty());
}

/// A flow `slug` whose tickets `numbers` each run an implementer.
fn busy_flow(slug: &str, numbers: std::ops::RangeInclusive<u32>) -> FlowRecord {
    let ids: Vec<String> = numbers.map(|n| format!("t{n:02}")).collect();
    flow(slug, ids.iter().map(|id| record(id, Running)).collect(), ids.iter().map(|id| running(id)).collect())
}

#[test]
fn devflow_board_resolve_with_agent_passes_the_plans_gate() {
    let conflict = TicketRecord { id: "t01".into(), state: Waiting, reason: Some("merge conflict".into()) };
    let f = flow("s", vec![conflict], vec![session("s1", Role::Implementer, Some("t01"), "idle")]);
    assert_eq!(board::may_resolve(std::slice::from_ref(&f), 0, "t01"), Ok(()));
    let mut g = f.clone();
    g.tickets[0].reason = Some("no commits".into());
    assert!(board::may_resolve(&[g], 0, "t01").is_err(), "only a conflict");
    let mut g = f.clone();
    g.tickets[0].state = Running;
    assert!(board::may_resolve(&[g], 0, "t01").is_err(), "already resolving");
    let mut g = f.clone();
    g.waiting = Some(board::base_moved_reason().to_owned());
    assert!(board::may_resolve(&[g], 0, "t01").is_err(), "the base branch moved: nothing starts");
    assert!(board::may_resolve(&[f.clone(), busy_flow("o", 2..=5)], 0, "t01").is_err(), "the cap is full in another flow");
    let mut g = f.clone();
    g.tickets.push(record("t02", Running));
    g.sessions.push(session("m", Role::Merger, Some("t02"), "working"));
    assert!(board::may_resolve(&[g], 0, "t01").is_err(), "one merger at a time in the integration worktree");
    let mut g = f.clone();
    g.sessions.push(session("c", Role::CodeReview, None, "working"));
    assert!(board::may_resolve(&[g], 0, "t01").is_err(), "nor beside a code review");
}

#[test]
fn devflow_board_retry_passes_the_plans_gate() {
    let f = flow("s", vec![record("t01", Failed)], vec![session("s1", Role::Implementer, Some("t01"), "failed")]);
    assert_eq!(board::may_retry(std::slice::from_ref(&f), 0, "s1"), Ok(()));
    assert!(board::may_retry(&[f.clone(), busy_flow("o", 2..=5)], 0, "s1").is_err(), "the cap is full");
    let mut g = f.clone();
    g.waiting = Some(board::base_moved_reason().to_owned());
    assert!(board::may_retry(&[g], 0, "s1").is_err(), "the base branch moved");
    // A session that still holds its slot keeps it: Retry interrupts and prompts it again.
    let h = busy_flow("s", 1..=1);
    assert_eq!(board::may_retry(&[h, busy_flow("o", 2..=4)], 0, "s-t01"), Ok(()));
}

#[test]
fn devflow_board_after_a_restart_tickets_left_running_are_recovered() {
    let mut f = flow(
        "s",
        vec![record("t01", Running), record("t02", Running), record("t03", Running), record("t04", Running), record("t05", Review)],
        vec![
            session("s1", Role::Implementer, Some("t01"), "idle"),
            running("t02"),
            session("s3", Role::Merger, Some("t03"), "interrupted"),
            session("s5", Role::Implementer, Some("t05"), "idle"),
        ],
    );
    let reads = board::recover(&mut f);
    assert_eq!(reads, vec![("s1".to_owned(), "t01".to_owned(), Role::Implementer)], "an Idle never handed off is read again");
    let state = |id: &str| f.tickets.iter().find(|t| t.id == id).map(|t| (t.state, t.reason.clone())).unwrap();
    assert_eq!(state("t01"), (Running, None), "until its read");
    assert_eq!(state("t02"), (Running, None), "its session runs");
    assert_eq!(state("t03"), (Failed, Some("interrupted".into())));
    assert_eq!(state("t04"), (Ready, None), "it never got a session: the plan starts it again");
    assert_eq!(state("t05"), (Review, None));
    assert!(board::recover(&mut f.clone()).len() == 1 && f.merge_queue.is_empty());
}
