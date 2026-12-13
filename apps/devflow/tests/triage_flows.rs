//! Intake and triage on the UI thread (S7, T9): the flows list, the new-flow form, the flow
//! view's states, the route approval scene, and what the workers' messages do to the record.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use rune::Runtime;
use serde_json::json;
use sleipnir_devflow::client::Event;
use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::doc::{FlowDoc, Status};
use sleipnir_devflow::flow::handoff::Entry;
use sleipnir_devflow::flow::triage::{Kind, Next};
use sleipnir_devflow::flows::apply::{self, Field, How, Msg, Opened, Started};
use sleipnir_devflow::flows::{self, Action, Line, Request, Screen, scenes};
use sleipnir_devflow::session::hub::Action as SessionAction;
use sleipnir_devflow::session::saved::{FlowRecord, Phase, Saved, SessionRecord};
use sleipnir_devflow::session::{Change, RunState, SessionUi, Sessions, Wait};
use sleipnir_devflow::{DEF, STATE};
use sleipnir_shell::App;
use sleipnir_shell::testing::{click, has_text, runtime_for, shown, type_text};

const ROUTING: &str = include_str!("fixtures/flow/routing.md");
const INITIAL: &str = include_str!("fixtures/flow/initial.md");

fn key() -> flows::Key {
    (PathBuf::from("/work/app"), "export-csv".to_owned())
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

fn home() -> Runtime<App> {
    let mut rt = runtime_for(App::new(&DEF), true);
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

fn session(id: &str, role: Role, state: &str) -> SessionRecord {
    SessionRecord { id: id.into(), role, dir: "/work/app".into(), ticket: None, state: state.into() }
}

/// A record of the flow in `phase`: its research session, and its planning session once it is
/// past research.
fn record(phase: Phase, waiting: Option<&str>) -> FlowRecord {
    let mut sessions = vec![session("r1", Role::Research, "idle")];
    if phase != Phase::Research {
        sessions.push(session("p1", Role::Planning, "idle"));
    }
    FlowRecord {
        project: "/work/app".into(),
        slug: "export-csv".into(),
        kind: Some(Kind::Feature),
        base_branch: "main".into(),
        phase,
        waiting: waiting.map(Into::into),
        sessions,
        ..FlowRecord::default()
    }
}

/// Sessions with the flow `record` and a [`SessionUi`] for each of its sessions.
fn sessions_of(record: FlowRecord) -> Sessions {
    let mut sessions = Sessions::default();
    for s in &record.sessions {
        sessions.add(SessionUi::new(&s.id, s.role, &format!("export-csv · {}", s.role.key())));
    }
    sessions.saved = Saved { format: 1, flows: vec![record] };
    sessions
}

fn ev(kind: &str, data: serde_json::Value) -> Event {
    Event { kind: kind.into(), data }
}

// --- the list and the form ---

#[test]
fn devflow_triage_home_lists_flows_with_resume_and_a_new_flow_action() {
    let mut rt = home();
    assert!(shown(&rt, "devflow-new-flow") && has_text(&rt, "No flows yet"), "{:?}", sleipnir_shell::testing::texts(&rt));
    change(&mut rt, |st| {
        st.sessions.saved.flows.push(record(Phase::Planning, None));
        st.sessions.add(SessionUi::new("p1", Role::Planning, "export-csv · planning"));
        st.flows.scanned = vec![
            Entry { project: "/work/app".into(), slug: "export-csv".into(), status: Some(Status::Routing) },
            Entry { project: "/work/app".into(), slug: "old-flow".into(), status: Some(Status::InProgress) },
        ];
    });
    assert!(!has_text(&rt, "No flows yet"));
    assert!(has_text(&rt, "export-csv") && has_text(&rt, "old-flow"));
    assert!(has_text(&rt, "app · Planning"), "{:?}", sleipnir_shell::testing::texts(&rt));
    assert!(has_text(&rt, "app · Started outside Devflow · in progress"), "{:?}", sleipnir_shell::testing::texts(&rt));
    assert!(!shown(&rt, "devflow-flow-row-2"), "a flow in flows.json is listed once, though it is on disk too");
    // Resume on a flow devflow does not know asks the live side to read its FLOW.md.
    click(&mut rt, "devflow-flow-row-1-resume");
    assert_eq!(st(&rt).flows.actions, [Action::Resume(("/work/app".into(), "old-flow".into()))]);
    // On one it knows, it reopens: its view, with its newest session open.
    click(&mut rt, "devflow-flow-row-0-resume");
    assert_eq!(st(&rt).flows.screen, Screen::Flow(key()));
    assert_eq!(st(&rt).sessions.open.as_deref(), Some("p1"));
    assert!(shown(&rt, "devflow-flow") && has_text(&rt, "Planning"));
    click(&mut rt, "devflow-flow-back");
    assert_eq!(st(&rt).flows.screen, Screen::List);
}

fn unknown_flow() -> flows::Key {
    (PathBuf::from("/work/app"), "old-flow".to_owned())
}

/// A list with one flow devflow does not know (`devflow-flow-row-0`).
fn list_with_an_unknown_flow() -> Runtime<App> {
    let mut rt = home();
    change(&mut rt, |st| {
        st.flows.scanned = vec![Entry { project: "/work/app".into(), slug: "old-flow".into(), status: Some(Status::InProgress) }];
    });
    rt
}

#[test]
fn devflow_triage_resume_pressed_twice_asks_once_and_shows_it_is_busy() {
    let mut rt = list_with_an_unknown_flow();
    click(&mut rt, "devflow-flow-row-0-resume");
    click(&mut rt, "devflow-flow-row-0-resume");
    assert_eq!(st(&rt).flows.actions, [Action::Resume(unknown_flow())], "a second press while the first is in flight asks for nothing");
    assert!(has_text(&rt, "Resuming…"), "the row says it is busy: {:?}", sleipnir_shell::testing::texts(&rt));
}

#[test]
fn devflow_triage_resume_pending_clears_when_the_resume_is_applied_or_fails() {
    // A failure shows its reason and Resume can be pressed again.
    let mut rt = list_with_an_unknown_flow();
    click(&mut rt, "devflow-flow-row-0-resume");
    assert!(st(&rt).flows.resuming.contains(&unknown_flow()));
    change(&mut rt, |st| {
        st.flows.actions.clear();
        apply::apply(&mut st.sessions, &mut st.flows, Msg::ResumeFailed(unknown_flow(), "Could not read FLOW.md".into()));
    });
    assert!(st(&rt).flows.resuming.is_empty() && has_text(&rt, "Could not read FLOW.md") && !has_text(&rt, "Resuming…"));
    click(&mut rt, "devflow-flow-row-0-resume");
    assert_eq!(st(&rt).flows.actions, [Action::Resume(unknown_flow()),], "pressed again after the failure");
    // Another flow's failure leaves this one pending.
    change(&mut rt, |st| {
        let other = (PathBuf::from("/work/other"), "x".to_owned());
        apply::apply(&mut st.sessions, &mut st.flows, Msg::ResumeFailed(other, "nope".into()));
    });
    assert!(st(&rt).flows.resuming.contains(&unknown_flow()));
    // Applied: a flow opened (board, read only) or a planning session started.
    let opened = Opened { key: unknown_flow(), next: Next::ReadOnly, base_branch: "main".into(), doc: Some(INITIAL.to_owned()) };
    let started = Started {
        key: unknown_flow(),
        kind: None,
        base_branch: "main".into(),
        phase: Phase::Planning,
        session: session("p9", Role::Planning, "idle"),
        doc: None,
        focus: true,
    };
    for msg in [Msg::Opened(opened), Msg::Started(started)] {
        let mut rt = list_with_an_unknown_flow();
        click(&mut rt, "devflow-flow-row-0-resume");
        assert!(!st(&rt).flows.resuming.is_empty());
        change(&mut rt, move |st| {
            apply::apply(&mut st.sessions, &mut st.flows, msg);
        });
        assert!(st(&rt).flows.resuming.is_empty());
    }
}

#[test]
fn devflow_triage_the_new_flow_form_checks_what_is_typed_then_asks_for_the_flow() {
    let mut rt = home();
    click(&mut rt, "devflow-new-flow");
    assert!(shown(&rt, "devflow-new") && !shown(&rt, "devflow-flow-list"));
    for key in [
        "devflow-new-kind-feature",
        "devflow-new-kind-bug",
        "devflow-new-kind-goal",
        "devflow-new-title",
        "devflow-new-description",
        "devflow-new-project",
        "devflow-new-base",
    ] {
        assert!(shown(&rt, key), "{key}");
    }
    click(&mut rt, "devflow-new-start");
    assert!(st(&rt).flows.actions.is_empty(), "nothing typed, nothing asked");
    for text in ["Give the flow a title.", "Describe what you want.", "Enter the project folder."] {
        assert!(has_text(&rt, text), "{text}: {:?}", sleipnir_shell::testing::texts(&rt));
    }
    click(&mut rt, "devflow-new-title");
    type_text(&mut rt, "Fix the login bug");
    click(&mut rt, "devflow-new-description");
    type_text(&mut rt, "Logging in with SSO loops back to the login page.");
    click(&mut rt, "devflow-new-project");
    type_text(&mut rt, "work/app");
    click(&mut rt, "devflow-new-kind-bug");
    click(&mut rt, "devflow-new-start");
    assert!(st(&rt).flows.actions.is_empty());
    assert!(has_text(&rt, "Enter the folder's full path."), "a relative folder is not taken");
    change(&mut rt, |st| st.flows.form.project = rune::TextEdit::new("/work/app"));
    click(&mut rt, "devflow-new-start");
    let want = Request {
        kind: Kind::Bug,
        title: "Fix the login bug".into(),
        description: "Logging in with SSO loops back to the login page.".into(),
        project: "/work/app".into(),
        base: None,
    };
    assert_eq!(st(&rt).flows.actions, [Action::Create(want)]);
    assert!(st(&rt).flows.form.busy, "Start waits for the worker");
    click(&mut rt, "devflow-new-start");
    assert_eq!(st(&rt).flows.actions.len(), 1, "a second press asks for nothing more");
}

#[test]
fn devflow_triage_a_failed_start_shows_its_reason_under_the_field_and_a_started_flow_replaces_the_form() {
    let mut rt = home();
    click(&mut rt, "devflow-new-flow");
    change(&mut rt, |st| {
        st.flows.form.busy = true;
        apply::apply(
            &mut st.sessions,
            &mut st.flows,
            Msg::CreateFailed(Field::Base, "No default branch found, and HEAD is detached. Check out a branch there first.".into()),
        );
    });
    assert!(!st(&rt).flows.form.busy);
    assert!(has_text(&rt, "No default branch found, and HEAD is detached. Check out a branch there first."));
    change(&mut rt, |st| {
        let started = Started {
            key: key(),
            kind: Some(Kind::Feature),
            base_branch: "main".into(),
            phase: Phase::Research,
            session: session("r1", Role::Research, "idle"),
            doc: Some(INITIAL.to_owned()),
            focus: true,
        };
        assert!(apply::apply(&mut st.sessions, &mut st.flows, Msg::Started(started)), "flows.json changed");
    });
    assert!(shown(&rt, "devflow-flow") && !shown(&rt, "devflow-new"));
    assert!(has_text(&rt, "Researching the project"));
    let flow = &st(&rt).sessions.saved.flows[0];
    assert_eq!((flow.phase, flow.kind, flow.base_branch.as_str()), (Phase::Research, Some(Kind::Feature), "main"));
    assert_eq!(st(&rt).sessions.open.as_deref(), Some("r1"));
    assert!(st(&rt).sessions.list.contains_key("r1"), "its events find the session");
    assert_eq!(st(&rt).flows.form.title.text, "", "the form is empty again");
}

// --- the flow view's states ---

#[test]
fn devflow_triage_the_flow_view_says_where_the_flow_stands() {
    let paused =
        FlowDoc::parse(&ROUTING.replace("| 3 | Map | skip | well scoped | skipped | |", "| 3 | Map | run | the area is unknown | pending | |"));
    for (name, flow, doc, want, retry, hint) in [
        ("research", record(Phase::Research, None), None, "Researching the project", false, false),
        ("planning", record(Phase::Planning, None), None, "Planning", false, false),
        ("waiting", record(Phase::Research, Some("research.md missing")), None, "Waiting on you: research.md missing", true, false),
        ("failed", record(Phase::Planning, Some("Model unavailable: x")), None, "Waiting on you: Model unavailable: x", true, false),
        ("interrupted", record(Phase::Planning, Some("interrupted")), None, "Waiting on you: interrupted", true, false),
        (
            "stopped early",
            record(Phase::Planning, Some("planning stopped before Tickets")),
            None,
            "Waiting on you: planning stopped before Tickets",
            true,
            false,
        ),
        ("paused", record(Phase::Paused, None), Some(paused), "Paused: needs Map", false, true),
        ("build", record(Phase::Build, None), None, "Ready to build", false, false),
        ("diagnose", record(Phase::Diagnose, None), None, "Diagnosing the bug", false, false),
    ] {
        let mut rt = home();
        let doc = doc.clone();
        let current = if flow.phase == Phase::Research { "r1" } else { "p1" };
        change(&mut rt, move |st| {
            st.sessions = sessions_of(flow);
            if let Some(doc) = doc {
                st.flows.docs.insert(key(), doc);
            }
            let Some(session) = st.sessions.saved.flows[0].sessions.last().map(|s| s.id.clone()) else { return };
            st.sessions.open = Some(session);
            st.flows.screen = Screen::Flow(key());
        });
        assert!(has_text(&rt, want), "{name}: {:?}", sleipnir_shell::testing::texts(&rt));
        assert_eq!(shown(&rt, "devflow-flow-retry"), retry, "{name}: Retry");
        assert_eq!(has_text(&rt, "Continue in a plain session."), hint, "{name}: hint");
        if retry {
            click(&mut rt, "devflow-flow-retry");
            assert_eq!(st(&rt).sessions.actions, [SessionAction::Retry { session: current.into() }], "{name}");
        }
    }
    // A flow devflow does not know, read only.
    let mut rt = home();
    change(&mut rt, |st| {
        st.flows.docs.insert(key(), FlowDoc::parse(&INITIAL.replace("Status: routing", "Status: done")));
        st.flows.screen = Screen::Flow(key());
    });
    assert!(has_text(&rt, "Read only") && has_text(&rt, "Continue in a plain session."));
    assert!(!shown(&rt, "devflow-flow-retry"));
    assert_eq!(flows::line(None, None), Line::Loading);
}

// --- the scene ---

fn scene() -> Runtime<App> {
    let mut rt = runtime_for(App::new(&DEF), true);
    rt.update(|s, _| scenes::route_approval(s));
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

#[test]
fn devflow_triage_scene_flow_route_approval_shows_the_route_beside_the_dock() {
    let rt = scene();
    for key in ["devflow-flow", "devflow-flow-route", "devflow-flow-route-label", "devflow-flow-route-5", "devflow-session-question"] {
        assert!(shown(&rt, key), "{key}: {:?}", sleipnir_shell::testing::texts(&rt));
    }
    assert!(!shown(&rt, "devflow-session-composer"), "the dock takes the composer's place");
    assert!(has_text(&rt, "Route: gaps · grill before the spec"), "{:?}", sleipnir_shell::testing::texts(&rt));
    assert!(has_text(&rt, "Planning"));
}

#[test]
fn devflow_triage_the_route_shows_only_for_the_route_approval() {
    for (name, text, shows) in [
        ("routing with rows", ROUTING.to_owned(), true),
        ("approved: a grill round", ROUTING.replace("Status: routing", "Status: approved"), false),
        ("no row yet: a grill round", INITIAL.to_owned(), false),
    ] {
        let mut rt = scene();
        change(&mut rt, move |st| {
            st.flows.docs.insert(key_of_scene(), FlowDoc::parse(&text));
        });
        assert_eq!(shown(&rt, "devflow-flow-route"), shows, "{name}");
        assert!(shown(&rt, "devflow-session-question"), "{name}: the dock shows either way");
    }
}

fn key_of_scene() -> flows::Key {
    scenes::key()
}

// --- what the workers' messages do ---

#[test]
fn devflow_triage_handoffs_fire_only_from_running_for_the_flows_current_session() {
    let idle = RunState::Idle;
    let failed = RunState::Failed("boom".into());
    let waiting = |s: &str| Next::Waiting(s.into());
    for (name, flow, session, state, want) in [
        ("research idle", record(Phase::Research, None), "r1", idle.clone(), Some(How::Read)),
        ("planning idle", record(Phase::Planning, None), "p1", idle.clone(), Some(How::Read)),
        ("planning idle while paused", record(Phase::Paused, None), "p1", idle.clone(), Some(How::Read)),
        ("research failed", record(Phase::Research, None), "r1", failed.clone(), Some(How::Now(waiting("boom")))),
        ("planning interrupted", record(Phase::Planning, None), "p1", RunState::Interrupted, Some(How::Now(waiting("interrupted")))),
        ("already waiting", record(Phase::Research, Some("research.md missing")), "r1", idle.clone(), None),
        ("a stale research session in planning", record(Phase::Planning, None), "r1", idle.clone(), None),
        ("the build phase", record(Phase::Build, None), "p1", idle.clone(), None),
        ("still working", record(Phase::Planning, None), "p1", RunState::Working, None),
        ("waiting on the user", record(Phase::Planning, None), "p1", RunState::WaitingUser(Wait::Answer), None),
        ("a session of no flow", record(Phase::Research, None), "zz", idle.clone(), None),
    ] {
        let got = apply::handoff(&Saved { format: 1, flows: vec![flow] }, session, &state).map(|h| h.how);
        assert_eq!(got, want, "{name}");
    }
    let mut older = record(Phase::Planning, None);
    older.sessions.push(session("p2", Role::Planning, "idle"));
    let saved = Saved { format: 1, flows: vec![older] };
    assert_eq!(apply::handoff(&saved, "p1", &idle), None, "a replaced planning session is not the flow's current one");
    assert_eq!(apply::handoff(&saved, "p2", &idle).map(|h| (h.role, h.kind)), Some((Role::Planning, Some(Kind::Feature))));
}

#[test]
fn devflow_triage_events_end_a_research_run_in_a_wait_or_a_hand_off_and_a_steer_runs_it_again() {
    let mut sessions = sessions_of(record(Phase::Research, None));
    let mut flows = flows::Flows::default();
    let end = |sessions: &mut Sessions, kind: &str, data: serde_json::Value| -> Option<apply::Handoff> {
        let changes = sessions.apply(&ev(kind, data));
        changes.iter().find_map(|c| match c {
            Change::State { session, .. } => apply::handoff(&sessions.saved, session, &sessions.list[session].state),
            _ => None,
        })
    };
    assert_eq!(end(&mut sessions, "session.execution.started", json!({ "sessionID": "r1" })), None);
    // Failed: the flow waits with the failure's message, and nothing moves it on.
    let failed = end(&mut sessions, "session.execution.failed", json!({ "sessionID": "r1", "error": { "message": "overloaded" } })).unwrap();
    assert_eq!(failed.how, How::Now(Next::Waiting("overloaded".into())));
    let msg = Msg::Decided { key: key(), session: "r1".into(), next: Next::Waiting("overloaded".into()), doc: None };
    assert!(apply::apply(&mut sessions, &mut flows, msg));
    assert_eq!(sessions.saved.flows[0].waiting.as_deref(), Some("overloaded"));
    // A steer (a new run) puts it back to running; its Idle then hands off, from running only.
    assert_eq!(end(&mut sessions, "session.execution.started", json!({ "sessionID": "r1" })), None);
    assert_eq!(sessions.saved.flows[0].waiting, None, "back to running (S5)");
    let idle = end(&mut sessions, "session.execution.succeeded", json!({ "sessionID": "r1" })).unwrap();
    assert_eq!((idle.how, idle.key), (How::Read, key()));
    // The same Idle again, with the flow waiting, does nothing.
    let msg = Msg::Decided { key: key(), session: "r1".into(), next: Next::Waiting("research.md missing".into()), doc: None };
    assert!(apply::apply(&mut sessions, &mut flows, msg.clone()));
    assert!(!apply::apply(&mut sessions, &mut flows, msg), "a hand-off of a flow that waits changes nothing");
    assert_eq!(apply::handoff(&sessions.saved, "r1", &RunState::Idle), None);
}

#[test]
fn devflow_triage_decided_next_settles_the_flow_record() {
    for (next, phase, waiting) in [
        (Next::Board, Phase::Build, None),
        (Next::Diagnose, Phase::Diagnose, None),
        (Next::Paused("Prototype"), Phase::Paused, None),
        (Next::Waiting("planning stopped before Tickets".into()), Phase::Planning, Some("planning stopped before Tickets")),
    ] {
        let mut sessions = sessions_of(record(Phase::Planning, None));
        let mut flows = flows::Flows::default();
        let msg = Msg::Decided { key: key(), session: "p1".into(), next: next.clone(), doc: Some(ROUTING.to_owned()) };
        assert!(apply::apply(&mut sessions, &mut flows, msg), "{next}");
        let flow = &sessions.saved.flows[0];
        assert_eq!((flow.phase, flow.waiting.as_deref()), (phase, waiting), "{next}");
        assert!(flows.docs.contains_key(&key()), "the FLOW.md it read is kept for the view");
    }
}

#[test]
fn devflow_triage_resume_messages_open_the_board_a_planning_session_or_a_read_only_flow() {
    let mut sessions = Sessions::default();
    let mut flows = flows::Flows::default();
    // Read only: no record, the view reads FLOW.md.
    let opened = Opened { key: key(), next: Next::ReadOnly, base_branch: "main".into(), doc: Some(INITIAL.to_owned()) };
    assert!(!apply::apply(&mut sessions, &mut flows, Msg::Opened(opened)));
    assert!(sessions.saved.flows.is_empty());
    assert_eq!(flows.screen, Screen::Flow(key()));
    // The board: a record in the build phase, "Ready to build" until T12 wires the board.
    let opened = Opened { key: key(), next: Next::Board, base_branch: "main".into(), doc: None };
    assert!(apply::apply(&mut sessions, &mut flows, Msg::Opened(opened)));
    assert_eq!((sessions.saved.flows[0].phase, sessions.saved.flows[0].base_branch.as_str()), (Phase::Build, "main"));
    // Planning from the list: a new session on a flow devflow did not make (no kind).
    let mut sessions = Sessions::default();
    let started = Started {
        key: key(),
        kind: None,
        base_branch: "main".into(),
        phase: Phase::Planning,
        session: session("p9", Role::Planning, "idle"),
        doc: None,
        focus: true,
    };
    assert!(apply::apply(&mut sessions, &mut flows, Msg::Started(started)));
    assert_eq!((sessions.saved.flows[0].phase, sessions.saved.flows[0].kind), (Phase::Planning, None));
    assert_eq!(sessions.open.as_deref(), Some("p9"));
    // A hand-off's planning session shows only when the flow is on screen.
    let mut sessions = sessions_of(record(Phase::Research, None));
    let mut flows = flows::Flows::default();
    let started = Started {
        key: key(),
        kind: None,
        base_branch: "main".into(),
        phase: Phase::Planning,
        session: session("p2", Role::Planning, "idle"),
        doc: None,
        focus: false,
    };
    apply::apply(&mut sessions, &mut flows, Msg::Started(started.clone()));
    assert_eq!((flows.screen.clone(), sessions.open.clone()), (Screen::List, None), "the user is elsewhere");
    flows.screen = Screen::Flow(key());
    apply::apply(&mut sessions, &mut flows, Msg::Started(Started { session: session("p3", Role::Planning, "idle"), ..started }));
    assert_eq!(sessions.open.as_deref(), Some("p3"));
    assert_eq!(sessions.saved.flows[0].kind, Some(Kind::Feature), "the flow keeps its kind");
}
