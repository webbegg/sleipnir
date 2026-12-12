//! Sessions on the server (S5, D26, T7): `flows.json` and restore, runs a shutdown stopped,
//! back to running, Retry, the resync after a reconnect, role prompts and notifications.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_api.rs"]
mod fake_api;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use fake_api::FakeApi;
use serde_json::{Value, json};
use sleipnir_devflow::client::Event;
use sleipnir_devflow::config::{Notify, Role};
use sleipnir_devflow::session::control::{self, Resumes, Retried};
use sleipnir_devflow::session::notify::{self, Kind, Notifier};
use sleipnir_devflow::session::prompt::{self, CONTINUE};
use sleipnir_devflow::session::saved::{self, FlowRecord, Phase, Saved, SessionRecord, TicketRecord, TicketState};
use sleipnir_devflow::session::{RunState, Tracker, Wait};

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-sessions-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn session(id: &str, role: Role, ticket: Option<&str>, state: &str) -> SessionRecord {
    SessionRecord { id: id.into(), role, dir: PathBuf::from("/p"), ticket: ticket.map(Into::into), state: state.into() }
}

fn flow(sessions: Vec<SessionRecord>) -> FlowRecord {
    FlowRecord {
        project: "/p".into(),
        slug: "export-csv".into(),
        kind: None,
        base_branch: "main".into(),
        base_sha: "abc123".into(),
        integration_branch: Some("devflow/export-csv/integration".into()),
        phase: Phase::Build,
        fix_round: 0,
        waiting: None,
        tickets: vec![
            TicketRecord { id: "t01".into(), state: TicketState::Running, reason: None },
            TicketRecord { id: "t02".into(), state: TicketState::Done, reason: None },
        ],
        sessions,
        ..FlowRecord::default()
    }
}

#[test]
fn devflow_sessions_flows_json_round_trips() {
    let tmp = Tmp::new();
    assert_eq!(saved::load(&tmp.0).unwrap(), Saved { format: saved::FORMAT, flows: vec![] }, "no file, no flows");
    let mut f = flow(vec![session("s1", Role::CodeReview, None, "idle")]);
    f.phase = Phase::Review;
    f.fix_round = 2;
    f.waiting = Some("the base branch moved".into());
    let saved = Saved { format: saved::FORMAT, flows: vec![f] };
    saved::save(&tmp.0, &saved).unwrap();
    assert_eq!(saved::load(&tmp.0).unwrap(), saved);
    let text = std::fs::read_to_string(saved::path(&tmp.0)).unwrap();
    for key in
        ["\"baseSha\": \"abc123\"", "\"phase\": \"review\"", "\"fixRound\": 2", "\"role\": \"codeReview\"", "\"waiting\": \"the base branch moved\""]
    {
        assert!(text.contains(key), "{key} in {text}");
    }
    std::fs::write(saved::path(&tmp.0), text.replace("\"format\": 1", "\"format\": 2")).unwrap();
    assert!(saved::load(&tmp.0).is_err(), "another format is not read");
}

#[test]
fn devflow_sessions_restore_table() {
    // (saved state, has a ticket) → (interrupted?, ticket state, flow waiting)
    for (state, ticket, stopped) in [
        ("working", true, true),
        ("thinking", true, true),
        ("retrying", false, true),
        ("waitingSubagents", false, true),
        ("waitingApproval", true, true),
        ("waitingAnswer", false, true),
        ("idle", true, false),
        ("failed", false, false),
        ("interrupted", true, false),
    ] {
        let role = if ticket { Role::Implementer } else { Role::Research };
        let mut s = Saved { format: 1, flows: vec![flow(vec![session("s1", role, ticket.then_some("t01"), state)])] };
        let ids = saved::restore(&mut s);
        let f = &s.flows[0];
        assert_eq!(ids, if stopped { vec!["s1".to_owned()] } else { vec![] }, "{state}");
        if stopped {
            assert_eq!(f.sessions[0].state, "interrupted", "{state}");
            if ticket {
                assert_eq!((f.tickets[0].state, f.tickets[0].reason.as_deref()), (TicketState::Failed, Some("interrupted")), "{state}");
                assert_eq!(f.waiting, None, "{state}");
            } else {
                assert_eq!(f.waiting.as_deref(), Some("interrupted"), "{state}: the flow waits");
                assert_eq!(f.tickets[0].state, TicketState::Running, "{state}");
            }
        } else {
            assert_eq!(f.sessions[0].state, state);
            assert_eq!((f.tickets[0].state, f.waiting.as_deref()), (TicketState::Running, None), "{state}");
        }
        // The base branch and sha are kept.
        assert_eq!((f.base_branch.as_str(), f.base_sha.as_str()), ("main", "abc123"));
    }
}

fn ev(kind: &str, data: Value) -> Event {
    Event { kind: kind.into(), data }
}

#[test]
fn devflow_sessions_restore_interrupts_and_resumes_are_interrupted_again() {
    let api = FakeApi::new(&[("POST /api/session/s1/interrupt", 200, json!(true)), ("POST /api/session/s2/interrupt", 200, json!(true))]);
    let mut s = Saved {
        format: 1,
        flows: vec![flow(vec![session("s1", Role::Implementer, Some("t01"), "working"), session("s2", Role::Research, None, "idle")])],
    };
    let ids = saved::restore(&mut s);
    let mut tracker = Tracker::new();
    let mut resumes = Resumes::new();
    for id in ["s1", "s2"] {
        tracker.track(id);
    }
    for id in &ids {
        api.client.interrupt(id).unwrap();
        tracker.mark_interrupted(id);
    }
    resumes.restored(ids.iter().map(String::as_str));
    assert_eq!(api.routes(), ["POST /api/session/s1/interrupt"], "only the busy one");
    assert_eq!(tracker.state("s1"), Some(RunState::Interrupted));
    assert_eq!(tracker.state("s2"), Some(RunState::Idle));

    // The server resumes s1's run: it is not the user's.
    assert!(resumes.is_resume("s1"));
    assert!(!resumes.is_resume("s2"));
    // A Composer steer makes the next run the user's, and it puts the ticket back to running.
    resumes.prompted("s1");
    assert!(!resumes.is_resume("s1"));
    let f = &mut s.flows[0];
    assert!(control::back_to_running(f, "s1"));
    assert_eq!((f.tickets[0].state, f.tickets[0].reason.as_deref()), (TicketState::Running, None));
    tracker.apply(&ev("session.execution.started", json!({ "sessionID": "s1" })));
    assert_eq!(tracker.state("s1"), Some(RunState::Working));
}

#[test]
fn devflow_sessions_composer_steer_prompts_and_stop_interrupts() {
    let api = FakeApi::new(&[
        ("POST /api/session/s1/model", 200, json!(null)),
        ("POST /api/session/s1/prompt", 200, json!(null)),
        ("POST /api/session/s1/interrupt", 200, json!(true)),
    ]);
    let mut resumes = Resumes::new();
    resumes.restored(["s1"]);
    control::steer(&api.client, &mut resumes, "s1", "claude-agent/sonnet", "use the v2 API").unwrap();
    assert!(!resumes.is_resume("s1"), "a steer makes the next run the user's");
    control::stop(&api.client, "s1").unwrap();
    let writes = api.writes();
    assert_eq!(
        writes.iter().map(|s| s.route.as_str()).collect::<Vec<_>>(),
        ["POST /api/session/s1/model", "POST /api/session/s1/prompt", "POST /api/session/s1/interrupt"]
    );
    assert_eq!(writes[1].body["text"], "use the v2 API");
}

#[test]
fn devflow_sessions_permission_reply_bodies() {
    use sleipnir_devflow::client::PermissionReply;
    let api = FakeApi::new(&[("POST /api/session/c1/permission/p1/reply", 200, json!(null))]);
    for reply in [PermissionReply::Once, PermissionReply::Always, PermissionReply::Reject] {
        api.client.reply_permission("c1", "p1", reply).unwrap();
    }
    let bodies: Vec<Value> = api.writes().into_iter().map(|s| s.body).collect();
    assert_eq!(bodies, [json!({ "decision": "once" }), json!({ "decision": "always" }), json!({ "decision": "reject" })]);
}

#[test]
fn devflow_sessions_back_to_running_table() {
    // A waiting implementer, a waiting planning session, and things that stay as they are.
    let mut f = flow(vec![session("impl", Role::Implementer, Some("t01"), "idle"), session("plan", Role::Planning, None, "idle")]);
    f.tickets[0].state = TicketState::Waiting;
    f.tickets[0].reason = Some("no commits".into());
    f.waiting = Some("planning stopped before Tickets".into());
    f.phase = Phase::Planning;
    assert!(control::back_to_running(&mut f, "impl"));
    assert_eq!(f.tickets[0].state, TicketState::Running);
    assert_eq!(f.waiting.as_deref(), Some("planning stopped before Tickets"), "a ticket's run leaves the flow's wait");
    assert!(control::back_to_running(&mut f, "plan"));
    assert_eq!((f.waiting.as_deref(), f.phase), (None, Phase::Planning), "back to its phase");
    assert!(!control::back_to_running(&mut f, "plan"), "nothing to change");
    assert!(!control::back_to_running(&mut f, "unknown"));
    f.tickets[0].state = TicketState::Done;
    assert!(!control::back_to_running(&mut f, "impl"), "a done ticket stays done");
}

#[test]
fn devflow_sessions_retry_table() {
    let dir = Path::new("/p/.worktrees/t01");
    let prompt_of = |api: &FakeApi, route: &str| api.seen().into_iter().find(|s| s.route == route).map(|s| s.body);
    // An existing idle session: prompted again, with the role's model.
    let api = FakeApi::new(&[
        ("GET /api/session/s1", 200, json!({ "id": "s1" })),
        ("GET /api/session/active", 200, json!({})),
        ("POST /api/session/s1/model", 200, json!(null)),
        ("POST /api/session/s1/prompt", 200, json!(null)),
    ]);
    assert_eq!(
        control::retry(&api.client, "s1", "claude-agent/opus", dir, "role prompt", false, |_| {}).unwrap(),
        Retried::Again { interrupted: false }
    );
    assert_eq!(api.writes().iter().map(|s| s.route.as_str()).collect::<Vec<_>>(), ["POST /api/session/s1/model", "POST /api/session/s1/prompt"]);
    assert_eq!(prompt_of(&api, "POST /api/session/s1/prompt").unwrap()["text"], CONTINUE);
    assert_eq!(prompt_of(&api, "POST /api/session/s1/model").unwrap()["model"], json!({ "id": "opus", "providerID": "claude-agent" }));

    // A running one: interrupted first.
    let api = FakeApi::new(&[
        ("GET /api/session/s1", 200, json!({ "id": "s1" })),
        ("GET /api/session/active", 200, json!({ "data": { "s1": { "type": "running" } } })),
        ("POST /api/session/s1/interrupt", 200, json!(true)),
        ("POST /api/session/s1/model", 200, json!(null)),
        ("POST /api/session/s1/prompt", 200, json!(null)),
    ]);
    assert_eq!(
        control::retry(&api.client, "s1", "claude-agent/sonnet", dir, "role prompt", false, |_| {}).unwrap(),
        Retried::Again { interrupted: true }
    );
    assert_eq!(api.writes()[0].route, "POST /api/session/s1/interrupt");

    // A gone one: a new session in its folder, with its role prompt; a planning one says resume.
    let api = FakeApi::new(&[
        ("POST /api/session", 200, json!({ "data": { "id": "s9" } })),
        ("POST /api/session/s9/model", 200, json!(null)),
        ("POST /api/session/s9/prompt", 200, json!(null)),
    ]);
    let planning = prompt::role_prompt(Role::Planning, Path::new("/skills"), Path::new("/p/.scratch/export-csv"), "export-csv");
    // The new id is handed over before the prompt, so the new run's events find it (B3).
    let mut writes_at_new = Vec::new();
    let on_new = |new: &str| writes_at_new = api.writes().into_iter().map(|s| format!("{new}: {}", s.route)).collect();
    assert_eq!(control::retry(&api.client, "s1", "claude-agent/opus", Path::new("/p"), &planning, false, on_new).unwrap(), Retried::New("s9".into()));
    assert_eq!(writes_at_new, ["s9: POST /api/session"]);
    assert_eq!(prompt_of(&api, "POST /api/session").unwrap()["location"]["directory"], "/p");
    let text = prompt_of(&api, "POST /api/session/s9/prompt").unwrap()["text"].as_str().unwrap().to_owned();
    assert!(text.contains("resume export-csv"), "{text}");
}

#[test]
fn devflow_sessions_role_prompts_name_absolute_paths() {
    let skills = Path::new("/home/u/marcsh-matt/skills");
    let flow_dir = Path::new("/p/.scratch/export-csv");
    for role in Role::ALL {
        let text = prompt::role_prompt(role, skills, flow_dir, "export-csv");
        match prompt::skill(role) {
            Some(skill) => assert!(text.contains(&format!("/home/u/marcsh-matt/skills/{skill}/SKILL.md")), "{role:?}: {text}"),
            None => assert!(!text.contains("SKILL.md"), "{role:?} follows its agent file: {text}"),
        }
        assert!(text.contains("/p/.scratch/export-csv"), "{role:?}");
        assert_eq!(text.contains("resume export-csv"), role == Role::Planning, "{role:?}");
    }
}

/// A fake server with `s1` (and its sub-session `c1`) in the state `active`, `permissions` and
/// `jobs` give, and `messages` as its newest message.
fn resync_api(active: Value, permissions: Value, jobs: Value, messages: Value) -> FakeApi {
    FakeApi::new(&[
        ("GET /api/session/active", 200, active),
        ("GET /api/session/s1/permission", 200, json!({ "data": [] })),
        ("GET /api/session/s1/form", 200, json!({ "data": [] })),
        ("GET /api/session/c1/permission", 200, permissions),
        ("GET /api/session/c1/form", 200, json!({ "data": [] })),
        ("GET /api/experimental/job", 200, jobs),
        ("GET /api/session/s1/message?limit=20&order=desc", 200, messages),
    ])
}

fn job(status: &str) -> Value {
    json!({ "kind": "subagent", "id": "j1", "sessionID": "s1", "childSessionID": "c1", "status": status, "time": { "started": 1 } })
}

#[test]
fn devflow_sessions_resync_after_a_dropped_stream() {
    // The stream dropped while s1's run ended: the reads bring it to Idle, once.
    let api = resync_api(
        json!({ "data": {} }),
        json!({ "data": [] }),
        json!({ "data": [] }),
        json!({ "data": [{ "type": "idle", "outcome": "succeeded" }] }),
    );
    let mut tracker = Tracker::new();
    tracker.track("s1");
    tracker.apply(&ev("session.execution.started", json!({ "sessionID": "s1" })));
    assert_eq!(control::resync(&api.client, &mut tracker, 5_000).unwrap(), [("s1".to_owned(), RunState::Idle)]);
    assert_eq!(control::resync(&api.client, &mut tracker, 5_000).unwrap(), [], "a second resync changes nothing");
    // The end arrives late after all (replayed): no second Idle.
    assert_eq!(tracker.apply(&ev("session.execution.succeeded", json!({ "sessionID": "s1" }))), []);
}

/// B4: jobs the server still lists from before the gap (an earlier server, or a run devflow saw
/// end) are not this run's: a session restored idle stays Idle. A job that started in the gap
/// and ended there leaves its report-back pending.
#[test]
fn devflow_sessions_resync_ignores_jobs_from_before_the_gap() {
    let old = |id: &str, status: &str| json!({ "kind": "subagent", "id": id, "sessionID": "s1", "childSessionID": id, "status": status, "time": { "started": 1_000 } });
    let new =
        json!({ "kind": "subagent", "id": "j5", "sessionID": "s1", "childSessionID": "j5", "status": "completed", "time": { "started": 9_000 } });
    let ok = json!({ "data": [{ "type": "idle", "outcome": "succeeded" }] });
    for (name, jobs, want) in [
        ("old jobs", json!({ "data": [old("j0", "completed"), old("j9", "running")] }), RunState::Idle),
        ("a job of the gap", json!({ "data": [old("j0", "completed"), new] }), RunState::WaitingSubagents(0)),
    ] {
        let api = resync_api(json!({ "data": {} }), json!({ "data": [] }), jobs, ok.clone());
        let mut tracker = Tracker::new();
        tracker.track("s1");
        control::resync(&api.client, &mut tracker, 5_000).unwrap();
        assert_eq!(tracker.state("s1"), Some(want), "{name}");
    }
}

#[test]
fn devflow_sessions_resync_table() {
    // Newest first, as recorded: the run's `idle` end, then its messages.
    let failed =
        json!({ "data": [{ "type": "idle", "outcome": "failed", "error": { "type": "provider", "message": "overloaded" } }, { "type": "user" }] });
    let interrupted = json!({ "data": [{ "type": "idle", "outcome": "interrupted" }, { "type": "assistant" }] });
    let ok = json!({ "data": [{ "type": "idle", "outcome": "succeeded" }, { "type": "assistant" }] });
    let none = json!({ "data": [] });
    let running = json!({ "data": { "s1": { "type": "running" } } });
    let asked = json!({ "data": [{ "id": "p1", "sessionID": "c1", "action": "shell" }] });
    for (name, active, permissions, jobs, messages, want) in [
        ("ended in the gap", json!({}), none.clone(), none.clone(), ok.clone(), RunState::Idle),
        ("failed in the gap", json!({}), none.clone(), none.clone(), failed, RunState::Failed("overloaded".into())),
        ("interrupted in the gap", json!({}), none.clone(), none.clone(), interrupted, RunState::Interrupted),
        ("still running", running.clone(), none.clone(), none.clone(), ok.clone(), RunState::Working),
        ("its subagent asks", running.clone(), asked, json!({ "data": [job("running")] }), ok.clone(), RunState::WaitingUser(Wait::Approval)),
        ("its subagent runs", json!({}), none.clone(), json!({ "data": [job("running")] }), ok.clone(), RunState::WaitingSubagents(1)),
        ("its subagent ended in the gap", json!({}), none.clone(), json!({ "data": [job("completed")] }), ok.clone(), RunState::WaitingSubagents(0)),
        ("cancelled in the gap", json!({}), none.clone(), json!({ "data": [job("cancelled")] }), ok, RunState::Idle),
    ] {
        let api = resync_api(active, permissions, jobs, messages);
        let mut tracker = Tracker::new();
        tracker.track("s1");
        tracker.apply(&ev("session.execution.started", json!({ "sessionID": "s1" })));
        tracker.apply(&ev("session.created", json!({ "sessionID": "c1", "parentID": "s1" })));
        tracker.apply(&ev("experimental.job.updated", json!({ "info": job("running") })));
        control::resync(&api.client, &mut tracker, 5_000).unwrap();
        assert_eq!(tracker.state("s1"), Some(want), "{name}");
    }
}

/// A notification case: its name, whether the app is focused, the toggles, the old and new
/// states, and what the notifier is told.
type Case = (&'static str, bool, Notify, RunState, RunState, Vec<&'static str>);

#[derive(Default)]
struct FakeNotifier {
    focused: bool,
    log: RefCell<Vec<String>>,
}

impl Notifier for FakeNotifier {
    fn focused(&self) -> bool {
        self.focused
    }
    fn post(&self, id: &str, title: &str, body: &str) {
        self.log.borrow_mut().push(format!("post {id} {title}: {body}"));
    }
    fn remove(&self, id: &str) {
        self.log.borrow_mut().push(format!("remove {id}"));
    }
}

#[test]
fn devflow_sessions_notification_policy() {
    use RunState::{Failed, Idle, Working};
    let waiting = RunState::WaitingUser(Wait::Approval);
    let answer = RunState::WaitingUser(Wait::Answer);
    let all = Notify { waiting_user: true, done: true, failed: true };
    let defaults = Notify::default();
    let cases: Vec<Case> = vec![
        ("waiting, by default", false, defaults.clone(), Working, waiting.clone(), vec!["post devflow-s1-waiting t01: asks for a permission"]),
        ("a question", false, defaults.clone(), Working, answer.clone(), vec!["post devflow-s1-waiting t01: asks you a question"]),
        ("focused: nothing", true, defaults.clone(), Working, waiting.clone(), vec![]),
        ("leaving the wait takes it back", false, defaults.clone(), waiting.clone(), Working, vec!["remove devflow-s1-waiting"]),
        ("even when focused", true, defaults.clone(), waiting.clone(), Working, vec!["remove devflow-s1-waiting"]),
        ("done is off by default", false, defaults.clone(), Working, Idle, vec![]),
        ("done when on", false, all.clone(), Working, Idle, vec!["post devflow-s1-done t01: is done"]),
        ("idle from idle is not done", false, all.clone(), RunState::Interrupted, Idle, vec![]),
        ("failed is off by default", false, defaults, Working, Failed("boom".into()), vec![]),
        ("failed when on", false, all.clone(), Working, Failed("boom".into()), vec!["post devflow-s1-failed t01: failed: boom"]),
        ("waiting off", false, Notify { waiting_user: false, ..all }, Working, waiting, vec![]),
    ];
    for (name, focused, toggles, old, new, want) in cases {
        let n = FakeNotifier { focused, ..FakeNotifier::default() };
        notify::on_change(&n, &toggles, "s1", "t01", &old, &new);
        assert_eq!(*n.log.borrow(), want, "{name}");
    }
    assert_eq!(notify::id("s1", Kind::Failed), "devflow-s1-failed");
}
