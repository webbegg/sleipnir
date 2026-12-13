//! Review, retro and the bug route on the UI thread (S11, T13 unit B): the Review tab and its
//! scene, "Send to fix session" and "Run retro" and when they are on, the flow sessions'
//! hand-off gate, Retry and restore's decisions, and what the review workers' messages do.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use rune::{Runtime, TextEdit};
use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::board::FrontierError;
use sleipnir_devflow::flow::review::DiagnoseOutcome;
use sleipnir_devflow::flow::worktrees::{Cleanup, Kept};
use sleipnir_devflow::flows::review::{self, FlowHandoff, How, Load, Msg, Resume, Retry, Review};
use sleipnir_devflow::flows::{Action, Flows, Screen, Tab, review_scene, scenes};
use sleipnir_devflow::session::saved::{FlowRecord, Phase, Saved, SessionRecord, TicketRecord, TicketState};
use sleipnir_devflow::session::{RunState, SessionUi, Sessions};
use sleipnir_devflow::{DEF, STATE};
use sleipnir_editor::diff::{LineRange, LineRef, Side};
use sleipnir_shell::App;
use sleipnir_shell::testing::{click, has_text, runtime_for, shown, texts};
use sleipnir_ui::content::diff::parse_patch;

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn scene() -> Runtime<App> {
    let mut rt = runtime_for(App::new(&DEF), true);
    rt.update(|s, _| review_scene::review(s));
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

fn ticket(id: &str, state: TicketState) -> TicketRecord {
    TicketRecord { id: id.into(), state, reason: None }
}

fn session(id: &str, role: Role, ticket: Option<&str>, state: &str) -> SessionRecord {
    SessionRecord { id: id.into(), role, dir: PathBuf::from("/wt"), ticket: ticket.map(Into::into), state: state.into() }
}

fn flow(phase: Phase, tickets: Vec<TicketRecord>, sessions: Vec<SessionRecord>) -> FlowRecord {
    let key = scenes::key();
    FlowRecord {
        project: key.0.clone(),
        slug: key.1.clone(),
        base_branch: "main".into(),
        base_sha: "4f1c2ab9".into(),
        integration_branch: Some("devflow/export-csv/integration".into()),
        phase,
        tickets,
        sessions,
        ..FlowRecord::default()
    }
}

fn saved(flow: FlowRecord) -> Saved {
    Saved { format: 1, flows: vec![flow] }
}

fn rig(saved: Saved) -> (Sessions, Flows) {
    let mut sessions = Sessions { saved, ..Sessions::default() };
    for s in sessions.saved.flows[0].sessions.clone() {
        sessions.add(SessionUi::new(&s.id, s.role, &s.id));
    }
    (sessions, Flows::default())
}

// --- the scene and the tab ---

#[test]
fn devflow_review_scene_shows_the_diff_with_a_comment_and_send_to_fix() {
    let rt = scene();
    assert_eq!(st(&rt).flows.tab, Tab::Review, "a flow in review opens on its review screen");
    for key in [
        "devflow-flow-tabs-tab-review",
        "devflow-review",
        "devflow-review-state",
        "devflow-review-open-session",
        "devflow-review-send",
        "devflow-review-retro",
        "devflow-review-frame",
        "devflow-review-diff",
        "devflow-review-comment-c1",
    ] {
        assert!(shown(&rt, key), "{key}: {:?}", texts(&rt));
    }
    for text in ["Code review is done", "Quote fields that hold a comma or a quote (RFC 4180).", "Send to fix session", "Run retro", "In review"] {
        assert!(has_text(&rt, text), "{text}: {:?}", texts(&rt));
    }
    assert!(!shown(&rt, "devflow-flow-tabs-tab-board") && !shown(&rt, "devflow-review-fix"), "no board and no fix in review");
    assert!(!shown(&rt, "devflow-flow-retry"), "the flow does not wait");
}

#[test]
fn devflow_review_send_and_retro_ask_the_live_side_and_the_session_button_opens_code_review() {
    let mut rt = scene();
    let key = scenes::key();
    click(&mut rt, "devflow-review-send");
    click(&mut rt, "devflow-review-retro");
    assert_eq!(st(&rt).flows.actions, [Action::SendToFix(key.clone()), Action::RunRetro(key)]);
    click(&mut rt, "devflow-review-open-session");
    assert_eq!(st(&rt).sessions.open.as_deref(), Some("scene-review"));
}

#[test]
fn devflow_review_a_restored_flow_in_round_two_shows_fix_2_with_retry() {
    let mut rt = scene();
    change(&mut rt, |st| {
        let flow = &mut st.sessions.saved.flows[0];
        flow.fix_round = 2;
        flow.tickets.push(ticket("fix", TicketState::Done));
        flow.tickets.push(TicketRecord { id: "fix-2".into(), state: TicketState::Waiting, reason: Some("no commits".into()) });
        st.flows.reviews.get_mut(&scenes::key()).unwrap().comments = Default::default();
    });
    for text in ["fix-2 · Waiting: no commits", "devflow/export-csv/fix-2", "A fix is still open: let it finish and merge first"] {
        assert!(has_text(&rt, text), "{text}: {:?}", texts(&rt));
    }
    assert!(shown(&rt, "devflow-review-fix-retry"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-review-fix-retry");
    click(&mut rt, "devflow-review-send");
    click(&mut rt, "devflow-review-retro");
    assert_eq!(st(&rt).flows.actions, [Action::RetryTicket(scenes::key(), "fix-2".into())], "Send and Run retro are off while a fix is open");
}

#[test]
fn devflow_review_close_round_shows_only_on_a_fix_waiting_on_no_commits_and_run_retro_comes_back_after_it() {
    let mut rt = scene();
    let set = |state: TicketState, reason: Option<&'static str>, run: &'static str| {
        move |st: &mut sleipnir_devflow::State| {
            let flow = &mut st.sessions.saved.flows[0];
            flow.fix_round = 1;
            flow.tickets.retain(|t| t.id != "fix");
            flow.tickets.push(TicketRecord { id: "fix".into(), state, reason: reason.map(Into::into) });
            flow.sessions.retain(|s| s.id != "f1");
            flow.sessions.push(session("f1", Role::Fix, Some("fix"), run));
            st.flows.actions.clear();
        }
    };
    for (what, state, reason, session) in [
        ("waiting on uncommitted changes", TicketState::Waiting, Some("uncommitted changes"), "idle"),
        ("failed", TicketState::Failed, Some("overloaded"), "failed"),
        ("running", TicketState::Running, None, "working"),
    ] {
        change(&mut rt, set(state, reason, session));
        assert!(!shown(&rt, "devflow-review-fix-close"), "{what}: {:?}", texts(&rt));
    }
    change(&mut rt, set(TicketState::Waiting, Some("no commits"), "idle"));
    assert!(shown(&rt, "devflow-review-fix-close") && shown(&rt, "devflow-review-fix-retry"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "Close round"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-review-fix-close");
    click(&mut rt, "devflow-review-retro");
    assert_eq!(st(&rt).flows.actions, [Action::CloseFix(scenes::key(), "fix".into())], "Run retro is off while the round is open");
    // Closed (what the live side does), the round leaves the screen and Run retro is on.
    change(&mut rt, |st| {
        st.flows.actions.clear();
        let flow = &mut st.sessions.saved.flows[0];
        sleipnir_devflow::flow::review::close_fix(flow, "fix").unwrap();
    });
    assert!(!shown(&rt, "devflow-review-fix") && !shown(&rt, "devflow-review-fix-close"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-review-retro");
    assert_eq!(st(&rt).flows.actions, [Action::RunRetro(scenes::key())]);
}

#[test]
fn devflow_review_a_waiting_flow_after_build_retries_its_phase_and_base_moved_offers_use_new_base() {
    let mut rt = scene();
    change(&mut rt, |st| st.sessions.saved.flows[0].waiting = Some("overloaded".into()));
    click(&mut rt, "devflow-flow-retry");
    assert_eq!(st(&rt).flows.actions, [Action::RetryFlow(scenes::key())]);
    assert!(st(&rt).sessions.actions.is_empty(), "not a plain Retry on the flow's session");
    change(&mut rt, |st| {
        st.flows.actions.clear();
        st.sessions.saved.flows[0].waiting = Some("the base branch moved".into());
    });
    assert!(!shown(&rt, "devflow-flow-retry") && shown(&rt, "devflow-review-base-moved"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-review-new-base");
    assert_eq!(st(&rt).flows.actions, [Action::UseNewBase(scenes::key())]);
}

#[test]
fn devflow_review_diagnose_whose_base_moved_offers_use_new_base_in_its_status() {
    let mut rt = scene();
    change(&mut rt, |st| {
        let flow = &mut st.sessions.saved.flows[0];
        flow.phase = Phase::Diagnose;
        flow.waiting = Some("the base branch moved".into());
    });
    assert!(!shown(&rt, "devflow-flow-tabs-tab-review") && !shown(&rt, "devflow-flow-retry"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-flow-new-base");
    assert_eq!(st(&rt).flows.actions, [Action::UseNewBase(scenes::key())]);
}

#[test]
fn devflow_review_the_review_tab_shows_the_boards_error_and_plan_error() {
    let mut rt = scene();
    change(&mut rt, |st| {
        let board = st.flows.boards.entry(scenes::key()).or_default();
        board.error = Some("4 agents are already working. Try again when one of them is done.".into());
        board.plan_error = Some(FrontierError::Duplicates(vec![2]));
    });
    assert_eq!(st(&rt).flows.tab, Tab::Review);
    for key in ["devflow-review-board-error", "devflow-review-plan-error"] {
        assert!(shown(&rt, key), "{key}: {:?}", texts(&rt));
    }
    for text in ["4 agents are already working", "More than one ticket is numbered 02"] {
        assert!(has_text(&rt, text), "{text}: {:?}", texts(&rt));
    }
}

#[test]
fn devflow_review_a_blank_comment_is_not_saved() {
    let mut rt = scene();
    change(&mut rt, |st| {
        let review = st.flows.reviews.get_mut(&scenes::key()).unwrap();
        review.comments.open(LineRange::line(0, LineRef::new(Side::New, 3)));
        let mut draft = TextEdit::default();
        draft.insert("   \n ");
        review.draft = draft;
        review.sync();
    });
    let before = st(&rt).flows.reviews[&scenes::key()].comments.len();
    assert!(shown(&rt, "devflow-review-composer-save"), "{:?}", texts(&rt));
    click(&mut rt, "devflow-review-composer-save");
    settle(&mut rt);
    assert_eq!(st(&rt).flows.reviews[&scenes::key()].comments.len(), before, "nothing saved");
}

#[test]
fn devflow_review_done_shows_what_the_end_removed_and_kept() {
    let mut rt = scene();
    change(&mut rt, |st| {
        st.sessions.saved.flows[0].phase = Phase::Done;
        let cleanup = Cleanup {
            removed: vec!["t01".into(), "integration".into()],
            kept: vec![Kept { what: "fix".into(), reason: "uncommitted changes".into() }],
        };
        st.flows.reviews.get_mut(&scenes::key()).unwrap().cleanup = Some(cleanup);
    });
    for text in
        ["Done: devflow/export-csv/integration is kept as your pull request's source", "Removed t01, integration", "Kept fix: uncommitted changes"]
    {
        assert!(has_text(&rt, text), "{text}: {:?}", texts(&rt));
    }
    assert!(!shown(&rt, "devflow-review-send") && !shown(&rt, "devflow-review-retro"));
}

// --- the gates ---

#[test]
fn devflow_review_run_retro_enablement_as_table() {
    let cr = |state: &str| session("cr", Role::CodeReview, None, state);
    let open = |state: TicketState| vec![ticket("t01", TicketState::Done), ticket("fix", state)];
    for (name, record, on) in [
        ("no fix", flow(Phase::Review, vec![ticket("t01", TicketState::Done)], vec![cr("idle")]), true),
        ("the fix merged", flow(Phase::Review, open(TicketState::Done), vec![cr("idle")]), true),
        ("a fix running", flow(Phase::Review, open(TicketState::Running), vec![cr("idle")]), false),
        ("a fix waiting", flow(Phase::Review, open(TicketState::Waiting), vec![cr("idle")]), false),
        ("a fix failed", flow(Phase::Review, open(TicketState::Failed), vec![cr("idle")]), false),
        ("a fix unmerged", flow(Phase::Review, open(TicketState::Review), vec![cr("idle")]), false),
        ("code review running", flow(Phase::Review, Vec::new(), vec![cr("working")]), false),
        ("retro running", flow(Phase::Retro, Vec::new(), vec![cr("idle"), session("re", Role::Retro, None, "working")]), false),
        ("waiting", FlowRecord { waiting: Some("overloaded".into()), ..flow(Phase::Review, Vec::new(), vec![cr("idle")]) }, false),
    ] {
        assert_eq!(review::may_run_retro(&record, None).is_ok(), on, "{name}");
    }
    let record = flow(Phase::Review, Vec::new(), vec![cr("idle")]);
    assert!(review::may_run_retro(&record, Some(&Review { starting: true, ..Review::default() })).is_err(), "a start runs");
}

#[test]
fn devflow_review_send_to_fix_enablement_as_table() {
    let commented = || {
        let mut review = Review::default();
        review.diff.set_files(parse_patch(review_scene::DIFF));
        review.comments.add(LineRange::line(0, LineRef::new(Side::New, 2)), "why?");
        review
    };
    let record = flow(Phase::Review, Vec::new(), Vec::new());
    assert!(review::may_send(&record, Some(&commented())));
    assert!(!review::may_send(&record, Some(&Review::default())), "no comment");
    assert!(!review::may_send(&record, None), "no review screen");
    let open = flow(Phase::Review, vec![ticket("fix", TicketState::Running)], Vec::new());
    assert!(!review::may_send(&open, Some(&commented())), "a fix is open");
    let retro = flow(Phase::Retro, Vec::new(), Vec::new());
    assert!(!review::may_send(&retro, Some(&commented())), "out of review");
}

#[test]
fn devflow_review_comments_become_the_files_lines() {
    let mut review = Review::default();
    review.diff.set_files(parse_patch(review_scene::DIFF));
    review.comments.add(LineRange::line(0, LineRef::new(Side::New, 4)), "Name the filters.");
    review.comments.add(LineRange { file: 1, start: LineRef::new(Side::New, 3), end: LineRef::new(Side::New, 1) }, "Sort these.");
    review.comments.add(LineRange::line(1, LineRef::new(Side::Old, 2)), "Why gone?");
    let got: Vec<(String, u32, String)> = review::comments_of(&review).into_iter().map(|c| (c.file, c.line, c.text)).collect();
    assert_eq!(
        got,
        [
            ("src/report/export.rs".into(), 4, "Name the filters.".into()),
            ("src/report/mod.rs".into(), 1, "(to line 3) Sort these.".into()),
            ("src/report/mod.rs".into(), 2, "on the removed line: Why gone?".into()),
        ]
    );
}

#[test]
fn devflow_review_flow_session_handoff_gate_as_table() {
    let sessions = vec![
        session("p1", Role::Planning, None, "idle"),
        session("cr0", Role::CodeReview, None, "idle"),
        session("cr", Role::CodeReview, None, "idle"),
        session("f1", Role::Fix, Some("fix"), "idle"),
    ];
    let review = saved(flow(Phase::Review, Vec::new(), sessions));
    let key = scenes::key();
    let handoff = |session: &str, role, how| Some(FlowHandoff { key: key.clone(), session: session.into(), role, how });
    for (name, session, state, want) in [
        ("code review idle", "cr", RunState::Idle, handoff("cr", Role::CodeReview, How::Read)),
        ("code review failed", "cr", RunState::Failed("overloaded".into()), handoff("cr", Role::CodeReview, How::Now("overloaded".into()))),
        ("code review interrupted", "cr", RunState::Interrupted, handoff("cr", Role::CodeReview, How::Now("interrupted".into()))),
        ("code review working", "cr", RunState::Working, None),
        ("an older code review", "cr0", RunState::Idle, None),
        ("a fix is the board's", "f1", RunState::Idle, None),
        ("planning is triage's", "p1", RunState::Idle, None),
    ] {
        assert_eq!(review::flow_handoff(&review, session, &state), want, "{name}");
    }
    let mut waiting = review.clone();
    waiting.flows[0].waiting = Some("the base branch moved".into());
    assert_eq!(review::flow_handoff(&waiting, "cr", &RunState::Idle), None, "only from running");
    let mut retro = review.clone();
    retro.flows[0].phase = Phase::Retro;
    assert_eq!(review::flow_handoff(&retro, "cr", &RunState::Idle), None, "only the phase's role");
}

#[test]
fn devflow_review_retry_and_restore_decisions_as_table() {
    let key = scenes::key();
    let with = |phase, sessions, waiting: Option<&str>| {
        let mut f = flow(phase, Vec::new(), sessions);
        f.waiting = waiting.map(Into::into);
        saved(f)
    };
    for (name, s, retry, resume) in [
        ("review, never started", with(Phase::Review, vec![], None), Some(Retry::Start(Role::CodeReview)), Resume::Start(Role::CodeReview)),
        (
            "review, idle while closed",
            with(Phase::Review, vec![session("cr", Role::CodeReview, None, "idle")], None),
            Some(Retry::Session("cr".into())),
            Resume::Read(FlowHandoff { key: key.clone(), session: "cr".into(), role: Role::CodeReview, how: How::Read }),
        ),
        (
            "retro failed while closed",
            with(Phase::Retro, vec![session("re", Role::Retro, None, "failed")], None),
            Some(Retry::Session("re".into())),
            Resume::Wait("failed".into()),
        ),
        (
            "diagnose, the flow waits",
            with(Phase::Diagnose, vec![session("d1", Role::Diagnose, None, "interrupted")], Some("interrupted")),
            Some(Retry::Session("d1".into())),
            Resume::Nothing,
        ),
        (
            "retro start failed",
            with(Phase::Retro, vec![session("cr", Role::CodeReview, None, "idle")], Some("x")),
            Some(Retry::Start(Role::Retro)),
            Resume::Nothing,
        ),
        ("build", with(Phase::Build, vec![], None), None, Resume::Nothing),
    ] {
        assert_eq!(review::retry(&s.flows[0]), retry, "{name}: retry");
        assert_eq!(review::resume(&s, &key), resume, "{name}: resume");
    }
}

#[test]
fn devflow_review_bug_route_is_told_by_the_newest_of_diagnose_and_planning() {
    let p = || session("p", Role::Planning, None, "idle");
    let d = || session("d", Role::Diagnose, None, "idle");
    assert!(review::bug_route(&flow(Phase::Review, Vec::new(), vec![p(), d()])));
    assert!(!review::bug_route(&flow(Phase::Review, Vec::new(), vec![p(), d(), p()])), "a design change went back to planning");
    assert!(!review::bug_route(&flow(Phase::Review, Vec::new(), vec![p()])));
}

// --- what the workers' messages do ---

#[test]
fn devflow_review_diagnosed_outcomes_as_table() {
    let key = scenes::key();
    for (name, id, outcome, phase, waiting, code_review) in [
        ("commits and clean", "d1", DiagnoseOutcome::Review, Phase::Review, None, true),
        ("no commits", "d1", DiagnoseOutcome::Waiting("no commits".into()), Phase::Diagnose, Some("no commits"), false),
        ("an older session", "d0", DiagnoseOutcome::Review, Phase::Diagnose, None, false),
    ] {
        let (mut sessions, mut flows) = rig(saved(flow(
            Phase::Diagnose,
            Vec::new(),
            vec![session("d0", Role::Diagnose, None, "idle"), session("d1", Role::Diagnose, None, "idle")],
        )));
        let out = review::apply(&mut sessions, &mut flows, Msg::Diagnosed { key: key.clone(), session: id.into(), outcome });
        let f = &sessions.saved.flows[0];
        assert_eq!((f.phase, f.waiting.as_deref(), out.code_review), (phase, waiting, code_review), "{name}");
    }
}

#[test]
fn devflow_review_diff_loads_keep_comments_on_their_files_and_select_the_tab() {
    let key = scenes::key();
    let (mut sessions, mut flows) = rig(saved(flow(Phase::Review, Vec::new(), vec![session("cr", Role::CodeReview, None, "idle")])));
    flows.screen = Screen::Flow(key.clone());
    review::apply(&mut sessions, &mut flows, Msg::Diff { key: key.clone(), diff: Ok(review_scene::DIFF.into()), select: true });
    assert_eq!(flows.tab, Tab::Review);
    let r = flows.reviews.get_mut(&key).unwrap();
    assert_eq!((r.load.clone(), r.diff.files().len()), (Load::Loaded, 2));
    r.comments.add(LineRange::line(1, LineRef::new(Side::New, 1)), "on mod.rs");
    // A fix merged: export.rs's change is gone from the diff, mod.rs is now file 0.
    let only_mod =
        review_scene::DIFF.split("diff --git a/src/report/mod.rs").nth(1).map(|rest| format!("diff --git a/src/report/mod.rs{rest}")).unwrap();
    flows.tab = Tab::Session;
    review::apply(&mut sessions, &mut flows, Msg::Diff { key: key.clone(), diff: Ok(only_mod), select: false });
    assert_eq!(flows.tab, Tab::Session, "a reload does not move the tabs");
    let r = &flows.reviews[&key];
    let got: Vec<(String, u32)> = review::comments_of(r).into_iter().map(|c| (c.file, c.line)).collect();
    assert_eq!(got, [("src/report/mod.rs".to_owned(), 1)]);
    review::apply(&mut sessions, &mut flows, Msg::Diff { key: key.clone(), diff: Err("fatal: bad revision".into()), select: false });
    assert_eq!(flows.reviews[&key].load, Load::Failed("fatal: bad revision".into()), "the error is shown in place");
}

#[test]
fn devflow_review_retro_done_marks_the_flow_done_and_cleans_up_what_is_merged() {
    let key = scenes::key();
    let tickets = vec![ticket("t01", TicketState::Done), ticket("t02", TicketState::Done), ticket("fix", TicketState::Done)];
    let (mut sessions, mut flows) = rig(saved(flow(Phase::Retro, tickets, vec![session("re", Role::Retro, None, "idle")])));
    let out = review::apply(&mut sessions, &mut flows, Msg::RetroDone { key: key.clone(), note: None });
    assert_eq!(sessions.saved.flows[0].phase, Phase::Done);
    assert!(out.save);
    let ids: Vec<String> = out.cleanup.unwrap().items.iter().map(|i| i.id()).collect();
    assert_eq!(ids, ["t01", "t02", "fix"]);
    // Twice: nothing more.
    let again = review::apply(&mut sessions, &mut flows, Msg::RetroDone { key, note: None });
    assert_eq!(again.cleanup, None);
}

#[test]
fn devflow_review_a_fix_whose_comments_were_lost_undoes_its_round() {
    let key = scenes::key();
    let mut record = flow(Phase::Review, vec![ticket("fix", TicketState::Done), ticket("fix-2", TicketState::Running)], Vec::new());
    record.fix_round = 2;
    let (mut sessions, mut flows) = rig(saved(record));
    review::apply(&mut sessions, &mut flows, Msg::FixLost { key: key.clone(), item: "fix-2".into() });
    let f = &sessions.saved.flows[0];
    assert_eq!((f.fix_round, f.tickets.len()), (1, 1));
    assert!(flows.reviews[&key].error.as_deref().unwrap().contains("lost"));
}

#[test]
fn devflow_review_started_puts_the_session_on_the_record_and_moves_the_phase() {
    let key = scenes::key();
    let (mut sessions, mut flows) = rig(saved(FlowRecord { waiting: Some("x".into()), ..flow(Phase::Retro, Vec::new(), Vec::new()) }));
    flows.screen = Screen::Flow(key.clone());
    let record = session("re", Role::Retro, None, "idle");
    review::apply(&mut sessions, &mut flows, Msg::Started { key, record, phase: Phase::Retro });
    let f = &sessions.saved.flows[0];
    assert_eq!((f.waiting.as_deref(), f.sessions[0].state.as_str()), (None, "working"), "counted as running at once");
    assert_eq!(sessions.open.as_deref(), Some("re"));
    assert_eq!(sessions.list["re"].label, "export-csv · retro");
}
