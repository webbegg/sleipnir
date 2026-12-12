//! The build board on the UI thread (S10, T12 unit B): the Board tab and when it shows, Start
//! build's enablement on screen, the cards, the capsule and its Stop, the scene, the gate a
//! ticket session's hand-off passes, and what the build workers' messages do to the records.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use rune::Runtime;
use serde_json::json;
use sleipnir_devflow::client::Event;
use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::board::{Facts, Gate, MergeOutcome, Verdict};
use sleipnir_devflow::flow::doc::FlowDoc;
use sleipnir_devflow::flow::tickets::{self, Tickets};
use sleipnir_devflow::flow::triage::Next;
use sleipnir_devflow::flow::worktrees::{Cleanup, Kept};
use sleipnir_devflow::flows::apply::{self as flow_apply};
use sleipnir_devflow::flows::board_view::elapsed;
use sleipnir_devflow::flows::build::{self, Board, How, Idle, Msg, Outcome};
use sleipnir_devflow::flows::{Action, Flows, Screen, Tab, board_scene, scenes};
use sleipnir_devflow::session::hub::Action as SessionAction;
use sleipnir_devflow::session::saved::{FlowRecord, Phase, Saved, SessionRecord, TicketRecord, TicketState};
use sleipnir_devflow::session::{RunState, SessionUi, Sessions};
use sleipnir_devflow::{DEF, STATE};
use sleipnir_shell::App;
use sleipnir_shell::testing::{click, has_text, runtime_for, shown, texts};

const ROUTING: &str = include_str!("fixtures/flow/routing.md");

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn scene(f: fn(&mut App)) -> Runtime<App> {
    let mut rt = runtime_for(App::new(&DEF), true);
    rt.update(|s, _| f(s));
    settle(&mut rt);
    rt
}

fn change(rt: &mut Runtime<App>, f: impl FnOnce(&mut sleipnir_devflow::State) + 'static) {
    rt.update(move |s, _| f(s.kernel.slots.get_mut(&STATE)));
    settle(rt);
}

fn st(rt: &Runtime<App>) -> &sleipnir_devflow::State {
    rt.state.kernel.slots.get(&STATE)
}

fn tickets_done() -> String {
    ROUTING.replace("| 8 | Tickets | run | always | pending | |", "| 8 | Tickets | run | always | done | |")
}

// --- the scene ---

#[test]
fn devflow_board_scene_has_a_ticket_in_each_column_and_the_capsule_open() {
    let rt = scene(board_scene::board);
    assert_eq!(st(&rt).flows.tab, Tab::Board, "a building flow opens on its board");
    for key in [
        "devflow-flow-tabs-tab-board",
        "devflow-board",
        "devflow-board-capsule",
        "devflow-board-agents",
        "devflow-board-agent-0-stop",
        "devflow-board-agent-1-stop",
        "devflow-board-card-01",
        "devflow-board-card-02",
        "devflow-board-card-03-open",
        "devflow-board-card-03-step-2",
        "devflow-board-card-04-retry",
        "devflow-board-card-04-resolve",
        "devflow-board-card-05",
        "devflow-board-card-06",
    ] {
        assert!(shown(&rt, key), "{key}: {:?}", texts(&rt));
    }
    for (column, count) in [("Queue", 1), ("Running", 2), ("Waiting on you", 1), ("Review", 1), ("Done", 1)] {
        assert!(has_text(&rt, &format!("{column} · {count}")), "{column}: {:?}", texts(&rt));
    }
    for text in [
        "1 running · 1 waiting",
        "Building",
        "merge conflict",
        "12m",
        "2m",
        "devflow/export-csv/t03",
        "✓ edit src/report/export.rs",
        "… shell cargo test export",
        "Waiting on your approval",
    ] {
        assert!(has_text(&rt, text), "{text}: {:?}", texts(&rt));
    }
    assert!(!shown(&rt, "devflow-start-build"), "the build has started");
    assert!(!shown(&rt, "devflow-board-card-01-retry") && !shown(&rt, "devflow-board-card-02-resolve"));
}

#[test]
fn devflow_board_capsule_stop_asks_for_its_sessions_interrupt() {
    let mut rt = scene(board_scene::board);
    click(&mut rt, "devflow-board-agent-0-stop");
    assert_eq!(st(&rt).sessions.actions, [SessionAction::Stop { session: "scene-t03".into() }]);
    // The capsule closes and opens.
    click(&mut rt, "devflow-board-capsule");
    assert!(!shown(&rt, "devflow-board-agents"));
    click(&mut rt, "devflow-board-capsule");
    assert!(shown(&rt, "devflow-board-agents"));
}

#[test]
fn devflow_board_card_retry_and_resolve_ask_the_live_side_and_a_card_opens_its_session() {
    let mut rt = scene(board_scene::board);
    let key = scenes::key();
    click(&mut rt, "devflow-board-card-04-retry");
    click(&mut rt, "devflow-board-card-04-resolve");
    assert_eq!(st(&rt).flows.actions, [Action::RetryTicket(key.clone(), "t04".into()), Action::Resolve(key, "t04".into())]);
    click(&mut rt, "devflow-board-card-03-open");
    assert_eq!(st(&rt).sessions.open.as_deref(), Some("scene-t03"));
    assert!(shown(&rt, "devflow-session-head") && has_text(&rt, "t03 · implementer"), "{:?}", texts(&rt));
}

#[test]
fn devflow_board_base_moved_offers_use_new_base_and_stop() {
    let mut rt = scene(board_scene::board);
    change(&mut rt, |st| st.sessions.saved.flows[0].waiting = Some("the base branch moved".into()));
    assert!(has_text(&rt, "The base branch moved"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-board-new-base");
    assert_eq!(st(&rt).flows.actions, [Action::UseNewBase(scenes::key())]);
    click(&mut rt, "devflow-board-stop");
    assert_eq!(
        st(&rt).sessions.actions,
        [SessionAction::Stop { session: "scene-t03".into() }, SessionAction::Stop { session: "scene-t06".into() }],
        "Stop interrupts every agent of the flow that works"
    );
}

// --- where the board shows ---

#[test]
fn devflow_board_tab_appears_only_in_build() {
    // Ready to build, but the live side brought no board in: the tabs are as before (the
    // flow-tickets scene and its goldens).
    let mut rt = scene(scenes::tickets);
    assert!(shown(&rt, "devflow-flow-tabs") && !shown(&rt, "devflow-flow-tabs-tab-board"));
    // A board, in Build: the tab shows.
    change(&mut rt, |st| {
        st.flows.board_for(&scenes::key());
    });
    assert!(shown(&rt, "devflow-flow-tabs-tab-board") && shown(&rt, "devflow-board"), "{:?}", texts(&rt));
    assert_eq!(st(&rt).flows.tab, Tab::Board, "the flow is on screen: its board is selected");
    // Out of Build: no Board tab, and the session shows instead.
    change(&mut rt, |st| st.sessions.saved.flows[0].phase = Phase::Planning);
    assert!(!shown(&rt, "devflow-flow-tabs-tab-board") && !shown(&rt, "devflow-board"), "{:?}", texts(&rt));
    assert!(shown(&rt, "devflow-flow-tabs"));
}

fn planning_flow() -> (Sessions, Flows) {
    let key = scenes::key();
    let record = FlowRecord {
        project: key.0.clone(),
        slug: key.1.clone(),
        base_branch: "main".into(),
        phase: Phase::Planning,
        sessions: vec![SessionRecord { id: "p1".into(), role: Role::Planning, dir: key.0.clone(), ticket: None, state: "idle".into() }],
        ..FlowRecord::default()
    };
    let mut sessions = Sessions { saved: Saved { format: 1, flows: vec![record] }, ..Sessions::default() };
    sessions.add(SessionUi::new("p1", Role::Planning, "export-csv · planning"));
    let mut flows = Flows::default();
    flows.open(&mut sessions, key);
    (sessions, flows)
}

#[test]
fn devflow_board_next_board_opens_the_flow_on_its_board() {
    // The planning hand-off.
    let (mut sessions, mut flows) = planning_flow();
    assert_eq!(flows.tab, Tab::Session);
    let msg = flow_apply::Msg::Decided { key: scenes::key(), session: "p1".into(), next: Next::Board, doc: None };
    assert!(flow_apply::apply(&mut sessions, &mut flows, msg));
    assert_eq!(sessions.saved.flows[0].phase, Phase::Build);
    assert!(flows.has_board(&sessions.saved, &scenes::key()));
    assert_eq!(flows.tab, Tab::Board);
    // Resume of a flow devflow did not know.
    let mut sessions = Sessions::default();
    let mut flows = Flows::default();
    let opened = flow_apply::Opened { key: scenes::key(), next: Next::Board, base_branch: "main".into(), doc: Some(tickets_done()) };
    flow_apply::apply(&mut sessions, &mut flows, flow_apply::Msg::Opened(opened));
    assert_eq!((flows.screen.clone(), flows.tab), (Screen::Flow(scenes::key()), Tab::Board));
}

#[test]
fn devflow_board_start_build_is_off_with_the_refusal_reason_until_tickets_are_done() {
    let mut rt = scene(scenes::tickets);
    change(&mut rt, |st| st.flows.board_for(&scenes::key()));
    assert!(shown(&rt, "devflow-start-build"));
    assert!(has_text(&rt, "Tickets are not done in FLOW.md"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-start-build");
    assert!(st(&rt).flows.actions.is_empty(), "off: pressing it asks nothing");
    // Before the build: the tickets in the queue, and the one whose file says done in Done.
    assert!(has_text(&rt, "Queue · 3") && has_text(&rt, "Done · 1"), "{:?}", texts(&rt));
    assert!(!has_text(&rt, "devflow/export-csv/t01"), "no branch for a ticket devflow did not work on");
    change(&mut rt, |st| {
        st.flows.docs.insert(scenes::key(), FlowDoc::parse(&tickets_done()));
    });
    assert!(!has_text(&rt, "Tickets are not done in FLOW.md"));
    click(&mut rt, "devflow-start-build");
    assert_eq!(st(&rt).flows.actions, [Action::StartBuild(scenes::key())]);
    // While it starts, it is off and says so.
    change(&mut rt, |st| {
        st.flows.actions.clear();
        st.flows.boards.get_mut(&scenes::key()).unwrap().busy = true;
    });
    assert!(has_text(&rt, "Starting the build…"));
    click(&mut rt, "devflow-start-build");
    assert!(st(&rt).flows.actions.is_empty());
}

#[test]
fn devflow_board_elapsed_as_table() {
    for (ms, text) in [(0, "0s"), (59_999, "59s"), (60_000, "1m"), (754_000, "12m"), (3_600_000, "1h 00m"), (3_900_000, "1h 05m")] {
        assert_eq!(elapsed(ms), text, "{ms}");
    }
}

// --- the hand-off gate ---

fn build_flow(tickets: Vec<TicketRecord>, sessions: Vec<SessionRecord>) -> Saved {
    let key = scenes::key();
    let flow = FlowRecord {
        project: key.0.clone(),
        slug: key.1.clone(),
        base_branch: "main".into(),
        base_sha: "abc".into(),
        integration_branch: Some("devflow/export-csv/integration".into()),
        phase: Phase::Build,
        tickets,
        sessions,
        ..FlowRecord::default()
    };
    Saved { format: 1, flows: vec![flow] }
}

fn ticket(id: &str, state: TicketState) -> TicketRecord {
    TicketRecord { id: id.into(), state, reason: None }
}

fn session(id: &str, role: Role, ticket: Option<&str>, state: &str) -> SessionRecord {
    SessionRecord { id: id.into(), role, dir: PathBuf::from("/wt"), ticket: ticket.map(Into::into), state: state.into() }
}

#[test]
fn devflow_board_ticket_handoff_gate_as_table() {
    let sessions = vec![
        session("r1", Role::Research, None, "idle"),
        session("i1", Role::Implementer, Some("t01"), "idle"),
        session("i2", Role::Implementer, Some("t02"), "idle"),
        session("m2", Role::Merger, Some("t02"), "idle"),
        session("i3", Role::Implementer, Some("t03"), "idle"),
    ];
    let saved =
        build_flow(vec![ticket("t01", TicketState::Running), ticket("t02", TicketState::Running), ticket("t03", TicketState::Waiting)], sessions);
    let idle = |session: &str, ticket: &str, role| Idle { session: session.into(), ticket: ticket.into(), role };
    let failed = |reason: &str| How::Now(Verdict { state: TicketState::Failed, reason: Some(reason.into()) });
    for (name, session, state, want) in [
        ("implementer idle", "i1", RunState::Idle, Some((idle("i1", "t01", Role::Implementer), How::Read))),
        (
            "implementer failed",
            "i1",
            RunState::Failed("model not found".into()),
            Some((idle("i1", "t01", Role::Implementer), failed("model not found"))),
        ),
        ("implementer interrupted", "i1", RunState::Interrupted, Some((idle("i1", "t01", Role::Implementer), failed("interrupted")))),
        ("implementer working", "i1", RunState::Working, None),
        ("a merger, the ticket's newest session", "m2", RunState::Idle, Some((idle("m2", "t02", Role::Merger), How::Read))),
        ("an older session of the ticket", "i2", RunState::Idle, None),
        ("a ticket that is not running", "i3", RunState::Idle, None),
        ("research is not a ticket session", "r1", RunState::Idle, None),
    ] {
        let got = build::ticket_handoff(&saved, session, &state).map(|h| (h.idle, h.how));
        assert_eq!(got, want, "{name}");
    }
    let mut planning = saved.clone();
    planning.flows[0].phase = Phase::Retro;
    assert_eq!(build::ticket_handoff(&planning, "i1", &RunState::Idle), None, "only while the flow builds or reviews");
    planning.flows[0].phase = Phase::Review;
    assert!(build::ticket_handoff(&planning, "i1", &RunState::Idle).is_some(), "a fix hands off in review (S11)");
}

// --- what the workers' messages do ---

fn rig(saved: Saved) -> (Sessions, Flows) {
    let mut sessions = Sessions { saved, ..Sessions::default() };
    for s in sessions.saved.flows[0].sessions.clone() {
        sessions.add(SessionUi::new(&s.id, s.role, &s.id));
    }
    let mut flows = Flows::default();
    flows.boards.insert(scenes::key(), Board { busy: true, ..Board::default() });
    (sessions, flows)
}

fn parse_tickets(list: &[(&str, &str)]) -> Tickets {
    Tickets::new(list.iter().filter_map(|(f, t)| tickets::parse(f, t)).collect(), Vec::new())
}

fn facts(clean: bool) -> Facts {
    Facts { base_sha: "abc".into(), gate: Gate { merging: false, integration_clean: clean } }
}

#[test]
fn devflow_board_gathered_starts_the_frontier_under_the_cap_and_marks_it_running() {
    let set = parse_tickets(&[
        ("01-a.md", "# 01: A\n\n**Blocked by:** None\n"),
        ("02-b.md", "# 02: B\n\n**Blocked by:** 01\n"),
        ("03-c.md", "# 03: C\n\n**Blocked by:** None\n"),
        ("04-d.md", "# 04: D\n\n**Blocked by:** None\n"),
        ("05-e.md", "# 05: E\n\n**Blocked by:** None\n"),
        ("06-f.md", "# 06: F\n\n**Blocked by:** None\n"),
    ]);
    let (mut sessions, mut flows) = rig(build_flow(Vec::new(), Vec::new()));
    let key = scenes::key();
    let msg = Msg::Gathered { key: key.clone(), facts: facts(true), tickets: set.clone(), new_base: false };
    let Outcome { save, act, .. } = build::apply(&mut sessions, &mut flows, msg, 0);
    let act = act.expect("an act");
    assert!(save);
    let starts: Vec<u32> = act.starts.iter().map(|(n, _)| *n).collect();
    assert_eq!(starts, [1, 3, 4, 5], "the ready ones by number, at most 4");
    assert_eq!(act.starts[0].1.as_deref(), Some("01-a.md"));
    assert!(flows.boards[&key].busy, "the act runs next: still busy");
    let state = |id: &str| sessions.saved.flows[0].tickets.iter().find(|t| t.id == id).map(|t| t.state);
    assert_eq!((state("t01"), state("t02"), state("t06")), (Some(TicketState::Running), Some(TicketState::Blocked), Some(TicketState::Ready)));
    // A second plan before any session is made starts nothing more: the four are counted.
    flows.boards.get_mut(&key).unwrap().busy = false;
    let msg = Msg::Gathered { key: key.clone(), facts: facts(true), tickets: set, new_base: false };
    let out = build::apply(&mut sessions, &mut flows, msg, 0);
    assert_eq!(out.act, None);
    assert!(!flows.boards[&key].busy, "nothing to do: the flow's turn ends");
}

#[test]
fn devflow_board_worker_messages_update_the_records() {
    let saved = build_flow(vec![ticket("t01", TicketState::Running), ticket("t02", TicketState::Review)], Vec::new());
    let (mut sessions, mut flows) = rig(saved);
    let key = scenes::key();
    // A session made: on the record and shown, counted as working before its first event.
    let record = session("s1", Role::Implementer, Some("t01"), "idle");
    build::apply(&mut sessions, &mut flows, Msg::Session { key: key.clone(), record }, 42);
    let flow = &sessions.saved.flows[0];
    assert_eq!(flow.sessions[0].state, "working");
    assert_eq!((sessions.list["s1"].label.as_str(), &sessions.list["s1"].state), ("t01 · implementer", &RunState::Working));
    assert_eq!(flows.boards[&key].since["s1"], 42);
    // Its prompt failed: the ticket fails with the reason, and so does the session.
    let failed = Msg::TicketFailed { key: key.clone(), ticket: "t01".into(), session: Some("s1".into()), reason: "refused".into() };
    build::apply(&mut sessions, &mut flows, failed, 0);
    let flow = &sessions.saved.flows[0];
    assert_eq!(
        (flow.tickets[0].state, flow.tickets[0].reason.as_deref(), flow.sessions[0].state.as_str()),
        (TicketState::Failed, Some("refused"), "failed")
    );
    // A merge: done. Then "Clean up": the kept worktrees listed.
    let merged = Msg::Merged { key: key.clone(), ticket: "t02".into(), outcome: MergeOutcome::Merged, note: None };
    build::apply(&mut sessions, &mut flows, merged, 0);
    assert_eq!(sessions.saved.flows[0].tickets[1].state, TicketState::Done);
    let cleanup = Cleanup { removed: Vec::new(), kept: vec![Kept { what: "t02".into(), reason: "it has uncommitted changes".into() }] };
    build::apply(&mut sessions, &mut flows, Msg::Cleaned { key: key.clone(), cleanup }, 0);
    assert_eq!(flows.boards[&key].kept.len(), 1);
    // A worker that ends asks for another plan after a merge.
    build::apply(&mut sessions, &mut flows, Msg::Finished { key: key.clone(), replan: true }, 0);
    assert!(!flows.boards[&key].busy && flows.boards[&key].plan_wanted);
    // Start build went through: the sha and the branch are recorded, only now.
    build::apply(
        &mut sessions,
        &mut flows,
        Msg::BuildStarted { key: key.clone(), base_sha: "def".into(), integration: "devflow/x/integration".into() },
        0,
    );
    assert_eq!(sessions.saved.flows[0].base_sha, "def");
}

#[test]
fn devflow_board_a_failed_implementers_ticket_fails_with_the_errors_message() {
    let saved = build_flow(vec![ticket("t01", TicketState::Running)], vec![session("s1", Role::Implementer, Some("t01"), "working")]);
    let (mut sessions, _flows) = rig(saved);
    let ev = |kind: &str, data| Event { kind: kind.into(), data };
    sessions.apply(&ev("session.execution.started", json!({ "sessionID": "s1" })));
    sessions.apply(&ev("session.execution.failed", json!({ "sessionID": "s1", "error": { "type": "provider", "message": "model not found" } })));
    let handoff = build::ticket_handoff(&sessions.saved, "s1", &sessions.list["s1"].state).expect("a hand-off");
    assert_eq!(handoff.how, How::Now(Verdict { state: TicketState::Failed, reason: Some("model not found".into()) }));
}
