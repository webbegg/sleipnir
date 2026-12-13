//! Terminals on the server (S12, T14), Unix only: "Open terminal" and "Raw view" against a fake
//! server that speaks the PTY routes and the PTY's WebSocket, driven through the live link as the
//! INGEST tick drives it. Nothing here starts a process or sets an env var.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_api.rs"]
mod fake_api;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use fake_api::FakeApi;
use serde_json::{Value, json};
use sleipnir_devflow::config::{Role, Settings};
use sleipnir_devflow::flows::Flows;
use sleipnir_devflow::live_sessions::{self, Link};
use sleipnir_devflow::session::hub::Action;
use sleipnir_devflow::session::saved::{FlowRecord, SessionRecord};
use sleipnir_devflow::session::{SessionUi, Sessions};
use sleipnir_devflow::terminal::open::{self, Registry, Request};
use sleipnir_devflow::terminal::{Kind, Pty, Terminals};

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-terminals-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `/work/t01` as the routes' query has it.
fn encoded(dir: &str) -> String {
    dir.replace('/', "%2F")
}

/// A fake server that has the PTY routes for each `(folder, pty id)`.
fn server(ptys: &[(&str, &str)]) -> FakeApi {
    let mut routes = Vec::new();
    for (dir, id) in ptys {
        let q = encoded(dir);
        routes.push((format!("POST /api/pty?location%5Bdirectory%5D={q}"), json!({ "data": { "id": id, "status": "running" } })));
        routes.push((format!("PUT /api/pty/{id}?location%5Bdirectory%5D={q}"), json!({ "data": { "id": id } })));
        routes
            .push((format!("POST /api/pty/{id}/connect-token?location%5Bdirectory%5D={q}"), json!({ "data": { "ticket": "tk", "expires_in": 60 } })));
        routes.push((format!("DELETE /api/pty/{id}?location%5Bdirectory%5D={q}"), json!(true)));
    }
    let routes: Vec<(&str, u16, Value)> = routes.iter().map(|(r, v)| (r.as_str(), 200, v.clone())).collect();
    FakeApi::new(&routes)
}

/// The live link, the sessions and terminals it drives, as the INGEST drain holds them.
struct Rig {
    link: Link,
    sessions: Sessions,
    terminals: Terminals,
    flows: Flows,
    settings: Settings,
    _data: Tmp,
}

impl Rig {
    fn new(api: &FakeApi) -> Rig {
        let data = Tmp::new();
        let mut link = Link::new(Arc::new(|| {}), data.0.clone());
        let mut sessions = Sessions::default();
        link.connect(&api.url, "pw", &mut sessions);
        Rig { link, sessions, terminals: Terminals::default(), flows: Flows::default(), settings: Settings::default(), _data: data }
    }

    /// A session `id` working in `dir`, as `flows.json` would have it.
    fn add(&mut self, id: &str, role: Role, dir: &str) {
        self.sessions.add(SessionUi::new(id, role, "t01 · implementer"));
        let record = SessionRecord { id: id.into(), role, dir: dir.into(), ticket: Some("t01".into()), state: "idle".into() };
        self.sessions.saved.flows.push(FlowRecord {
            project: "/work".into(),
            slug: "export-csv".into(),
            sessions: vec![record],
            ..FlowRecord::default()
        });
    }

    fn ask(&mut self, action: Action) {
        self.sessions.actions.push(action);
        self.drain();
    }

    fn drain(&mut self) {
        let skills = std::path::Path::new("/skills");
        live_sessions::drain(&mut self.link, &mut self.sessions, &mut self.terminals, &mut self.flows, &self.settings, skills);
    }

    /// Drains until `done` holds, or fails after 10 s.
    fn until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            self.drain();
            if done(self) {
                return;
            }
            assert!(Instant::now() < until, "timed out waiting for {what}; error {:?}", self.terminals.error);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The PTY requests so far (the event reader's own are left out).
fn pty_routes(api: &FakeApi) -> Vec<String> {
    api.routes().into_iter().filter(|r| r.contains("/api/pty")).collect()
}

fn body_of(api: &FakeApi, route: &str) -> Value {
    api.seen().into_iter().find(|s| s.route == route).unwrap().body
}

/// Waits until `done` holds, or fails after 10 s.
fn wait(what: &str, done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn screen(rig: &Rig) -> String {
    let snap = rig.terminals.list[0].pane.snapshot();
    (0..usize::from(snap.rows)).map(|r| snap.row_text(r)).collect::<Vec<_>>().join("\n")
}

#[test]
fn devflow_terminals_open_terminal_makes_the_pty_sizes_it_gets_a_ticket_and_connects() {
    let api = server(&[("/work/t01", "pty_1")]).with_ws(&["hello\r\n"]);
    let mut rig = Rig::new(&api);
    // An implementer's folder is its ticket worktree.
    rig.add("s1", Role::Implementer, "/work/t01");
    rig.ask(Action::OpenTerminal { session: "s1".into() });
    assert_eq!(rig.terminals.pending, 1, "opening, until the worker answers");
    rig.until("the terminal to open", |r| !r.terminals.list.is_empty());
    let q = encoded("/work/t01");
    assert_eq!(
        pty_routes(&api),
        [
            format!("POST /api/pty?location%5Bdirectory%5D={q}"),
            format!("PUT /api/pty/pty_1?location%5Bdirectory%5D={q}"),
            format!("POST /api/pty/pty_1/connect-token?location%5Bdirectory%5D={q}"),
            format!("GET /api/pty/pty_1/connect?location%5Bdirectory%5D={q}&ticket=tk"),
        ]
    );
    // A shell names no program (the server starts the user's own), and the size is the start size.
    assert_eq!(body_of(&api, &format!("POST /api/pty?location%5Bdirectory%5D={q}")), json!({}));
    assert_eq!(body_of(&api, &format!("PUT /api/pty/pty_1?location%5Bdirectory%5D={q}")), json!({ "size": { "cols": 80, "rows": 24 } }));
    let term = &rig.terminals.list[0];
    assert_eq!((term.kind, term.session.as_str()), (Kind::Shell, "s1"));
    assert_eq!(term.pty, Some(Pty { dir: "/work/t01".into(), id: "pty_1".into() }));
    assert_eq!((rig.terminals.pending, rig.terminals.shown, rig.terminals.error.as_deref()), (0, Some(0), None));
    // The program's output reaches the screen.
    rig.until("the output to show", |r| screen(r).contains("hello"));
    rig.link.close();
}

#[test]
fn devflow_terminals_input_and_the_size_reach_the_server() {
    let q = encoded("/work/t01");
    let api = server(&[("/work/t01", "pty_1")]).with_ws(&[]);
    let mut rig = Rig::new(&api);
    rig.add("s1", Role::Implementer, "/work/t01");
    rig.ask(Action::OpenTerminal { session: "s1".into() });
    rig.until("the terminal to open", |r| !r.terminals.list.is_empty());
    let terminal = rig.terminals.list[0].pane.terminal();
    terminal.write(b"ls\r").unwrap();
    wait("the input", || api.ws_received() == [b"ls\r".to_vec()]);
    // The client owns the size: a resize is a PUT.
    terminal.resize(100, 30).unwrap();
    let put = format!("PUT /api/pty/pty_1?location%5Bdirectory%5D={q}");
    wait("the resize", || api.seen().iter().any(|s| s.route == put && s.body == json!({ "size": { "cols": 100, "rows": 30 } })));
    rig.link.close();
}

#[test]
fn devflow_terminals_raw_view_runs_opencode_on_the_session_with_the_password_in_its_env() {
    let api = server(&[("/work/p", "pty_9")]).with_ws(&[]);
    let mut rig = Rig::new(&api);
    rig.link.set_binary("/opt/oc/bin/opencode".into());
    // A flow's own session works in the project folder.
    rig.add("ses_7", Role::Planning, "/work/p");
    rig.ask(Action::RawView { session: "ses_7".into() });
    rig.until("the raw view to open", |r| !r.terminals.list.is_empty());
    let body = body_of(&api, &format!("POST /api/pty?location%5Bdirectory%5D={}", encoded("/work/p")));
    assert_eq!(
        body,
        json!({
            "command": "/opt/oc/bin/opencode",
            "args": ["--server", api.url, "-s", "ses_7"],
            "env": { "OPENCODE_PASSWORD": "pw" },
        })
    );
    assert_eq!(rig.terminals.list[0].kind, Kind::Raw);
    rig.link.close();
}

#[test]
fn devflow_terminals_closing_removes_every_open_pty() {
    let api = server(&[("/work/t01", "pty_1"), ("/work/t02", "pty_2")]).with_ws(&[]);
    let mut rig = Rig::new(&api);
    rig.link.set_binary("/opt/oc/bin/opencode".into());
    rig.add("s1", Role::Implementer, "/work/t01");
    rig.add("s2", Role::Implementer, "/work/t02");
    rig.ask(Action::OpenTerminal { session: "s1".into() });
    rig.ask(Action::RawView { session: "s2".into() });
    rig.until("both terminals to open", |r| r.terminals.list.len() == 2);
    assert!(!api.writes().iter().any(|w| w.route.starts_with("DELETE")), "nothing is removed while they are open");
    // The app closes: when it returns, both are gone from the server.
    rig.link.close();
    let mut removed: Vec<String> = api.writes().into_iter().filter(|w| w.route.starts_with("DELETE")).map(|w| w.route).collect();
    removed.sort();
    assert_eq!(
        removed,
        [
            format!("DELETE /api/pty/pty_1?location%5Bdirectory%5D={}", encoded("/work/t01")),
            format!("DELETE /api/pty/pty_2?location%5Bdirectory%5D={}", encoded("/work/t02"))
        ]
    );
}

#[test]
fn devflow_terminals_a_pty_the_user_closed_is_removed_and_not_again_at_close() {
    let api = server(&[("/work/t01", "pty_1")]).with_ws(&[]);
    let mut rig = Rig::new(&api);
    rig.add("s1", Role::Implementer, "/work/t01");
    rig.ask(Action::OpenTerminal { session: "s1".into() });
    rig.until("the terminal to open", |r| !r.terminals.list.is_empty());
    rig.terminals.close(0);
    assert!(rig.terminals.list.is_empty() && rig.terminals.shown.is_none());
    let delete = format!("DELETE /api/pty/pty_1?location%5Bdirectory%5D={}", encoded("/work/t01"));
    rig.until("the removal", |_| api.routes().contains(&delete));
    rig.link.close();
    assert_eq!(api.routes().iter().filter(|r| **r == delete).count(), 1);
}

#[test]
fn devflow_terminals_a_connect_that_fails_removes_the_pty_it_made() {
    // No WebSocket on the fake: the upgrade answers 404.
    let api = server(&[("/work/t01", "pty_1")]);
    let mut rig = Rig::new(&api);
    rig.add("s1", Role::Implementer, "/work/t01");
    rig.ask(Action::OpenTerminal { session: "s1".into() });
    rig.until("the failure", |r| r.terminals.error.is_some());
    assert!(rig.terminals.list.is_empty() && rig.terminals.pending == 0);
    let delete = format!("DELETE /api/pty/pty_1?location%5Bdirectory%5D={}", encoded("/work/t01"));
    wait("the removal", || api.routes().contains(&delete));
    rig.link.close();
    assert_eq!(api.routes().iter().filter(|r| **r == delete).count(), 1, "removed once, and not again at close");
}

#[test]
fn devflow_terminals_a_refused_create_says_why() {
    let api = FakeApi::new(&[("POST /api/pty?location%5Bdirectory%5D=%2Fwork%2Ft01", 500, json!("no shell"))]);
    let mut rig = Rig::new(&api);
    rig.add("s1", Role::Implementer, "/work/t01");
    rig.ask(Action::OpenTerminal { session: "s1".into() });
    rig.until("the failure", |r| r.terminals.error.is_some());
    assert!(rig.terminals.error.as_deref().unwrap().contains("500"), "{:?}", rig.terminals.error);
    assert_eq!(rig.terminals.pending, 0);
    rig.link.close();
}

#[test]
fn devflow_terminals_without_a_folder_or_a_program_nothing_is_asked_of_the_server() {
    let api = server(&[]);
    let mut rig = Rig::new(&api);
    // No folder is known for this session.
    rig.sessions.add(SessionUi::new("s0", Role::Research, "export-csv · research"));
    rig.ask(Action::OpenTerminal { session: "s0".into() });
    assert_eq!(rig.terminals.error.as_deref(), Some("Devflow knows no folder for this session."));
    // The raw view needs the opencode program, which the startup checks hand over.
    rig.add("s1", Role::Implementer, "/work/t01");
    rig.ask(Action::RawView { session: "s1".into() });
    assert_eq!(rig.terminals.error.as_deref(), Some("Devflow has not found the opencode program."));
    assert_eq!((rig.terminals.pending, rig.terminals.list.len()), (0, 0));
    assert_eq!(pty_routes(&api), Vec::<String>::new());
    rig.link.close();
}

#[test]
fn devflow_terminals_a_pty_made_while_the_app_closes_is_removed_by_its_own_worker() {
    let api = server(&[("/work/t01", "pty_1")]).with_ws(&[]);
    let registry = Registry::default();
    assert!(registry.close().is_empty());
    let request =
        Request { session: "s1".into(), kind: Kind::Shell, dir: "/work/t01".into(), create: sleipnir_devflow::client::pty::PtyCreate::shell() };
    let err = open::open(&api.client, &registry, request).err().unwrap();
    assert!(err.contains("closing"), "{err}");
    let q = encoded("/work/t01");
    assert_eq!(
        pty_routes(&api),
        [format!("POST /api/pty?location%5Bdirectory%5D={q}"), format!("DELETE /api/pty/pty_1?location%5Bdirectory%5D={q}")]
    );
    assert!(registry.open().is_empty());
}

#[test]
fn devflow_terminals_close_removes_the_ptys_at_once_within_one_timeout() {
    // A server that takes each connection and never answers: every removal waits its whole
    // timeout. One after another, four would take four of them.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let held = Arc::new(std::sync::Mutex::new(Vec::new()));
    let keep = held.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            keep.lock().unwrap().push(stream);
        }
    });
    let client = sleipnir_devflow::client::Client::new(&url, "pw");
    let open: Vec<Pty> = (1..=4).map(|i| Pty { dir: format!("/work/t0{i}").into(), id: format!("pty_{i}") }).collect();
    let started = Instant::now();
    sleipnir_devflow::live_terminals::remove_all(&client, open);
    let took = started.elapsed();
    let timeout = sleipnir_devflow::client::pty::REMOVE_TIMEOUT;
    assert!(took < timeout * 2, "took {took:?}: the removals ran one after another");
    assert_eq!(held.lock().unwrap().len(), 4, "each PTY was asked to go");
}
