//! Retro's session export (S11, T13 unit A): every page of a session's messages, a session as
//! Markdown (its text and tool calls in order), and the flow's role sessions written to
//! `.scratch/<slug>/sessions/<NN>-<role>.md`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_api.rs"]
mod fake_api;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use fake_api::FakeApi;
use serde_json::{Value, json};
use sleipnir_devflow::config::Role;
use sleipnir_devflow::session::export;
use sleipnir_devflow::session::saved::{FlowRecord, SessionRecord};

/// A fresh folder under the system temp folder, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-review-export-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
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

fn fixture(scenario: &str) -> Vec<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/opencode/{scenario}.messages.json"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The byte offset of each of `parts` in `text`, asserting each is there and after the last.
fn assert_in_order(text: &str, parts: &[&str]) {
    let mut at = 0;
    for part in parts {
        let found = text[at..].find(part).unwrap_or_else(|| panic!("{part:?} missing after byte {at}:\n{text}"));
        at += found + part.len();
    }
}

fn user(created: u64, text: &str) -> Value {
    json!({ "type": "user", "time": { "created": created }, "text": text })
}

fn reply(created: u64, text: &str) -> Value {
    json!({ "type": "assistant", "time": { "created": created }, "content": [{ "type": "text", "text": text }] })
}

#[test]
fn devflow_review_an_export_holds_the_sessions_text_and_tool_calls_in_order() {
    let text = export::export_markdown(Role::Implementer, &fixture("tool"));
    assert!(text.starts_with("# implementer session\n"), "{text}");
    assert_in_order(
        &text,
        &[
            "## User",
            "Read README.md and tell me its first line.",
            "## Assistant",
            "- tool `read`: <repo>/README.md → completed",
            "The first line of `README.md` is `# demo`.",
        ],
    );
    assert!(text.ends_with('\n'));
}

#[test]
fn devflow_review_an_export_shows_a_failed_run_and_a_failed_tool() {
    let messages = vec![
        user(1, "do it"),
        json!({ "type": "assistant", "time": { "created": 2 }, "content": [
            { "type": "tool", "id": "c1", "name": "shell", "state": { "status": "error", "input": { "command": "cargo\ntest" }, "error": { "message": "exit 101" } } },
        ] }),
        json!({ "type": "idle", "time": { "created": 3 }, "outcome": "failed", "error": { "message": "model refused" } }),
    ];
    let text = export::export_markdown(Role::Fix, &messages);
    assert_in_order(&text, &["do it", "- tool `shell`: cargo test → error: exit 101", "model refused"]);
}

#[test]
fn devflow_review_session_files_are_numbered_from_one_with_the_role_key() {
    assert_eq!(export::session_file(0, Role::Research), "01-research.md");
    assert_eq!(export::session_file(2, Role::CodeReview), "03-codeReview.md");
    assert_eq!(export::session_file(11, Role::Implementer), "12-implementer.md");
}

#[test]
fn devflow_review_all_messages_follows_the_cursor_through_every_page() {
    let api = FakeApi::new(&[
        ("GET /api/session/s1/message?limit=200&order=asc", 200, json!({ "data": [user(1, "one"), reply(2, "two")], "cursor": { "next": "c 2/x" } })),
        ("GET /api/session/s1/message?limit=200&cursor=c%202%2Fx", 200, json!({ "data": [user(3, "three")], "cursor": { "next": null } })),
        ("GET /api/session/s2/message?limit=200&order=asc", 200, json!({ "data": [user(1, "only")] })),
        ("GET /api/session/s3/message?limit=200&order=asc", 200, json!({ "data": [user(1, "a")], "cursor": { "next": "same" } })),
        ("GET /api/session/s3/message?limit=200&cursor=same", 200, json!({ "data": [user(2, "b")], "cursor": { "next": "same" } })),
    ]);
    let texts = |messages: Vec<Value>| {
        messages.iter().map(|m| m["text"].as_str().or(m["content"][0]["text"].as_str()).unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(texts(api.client.all_messages("s1").unwrap()), ["one", "two", "three"]);
    assert_eq!(texts(api.client.all_messages("s2").unwrap()), ["only"], "no cursor: one page");
    assert!(api.client.all_messages("s3").is_err(), "a cursor that repeats never ends: refused");
    assert!(api.client.all_messages("gone").is_err());
}

fn session(id: &str, role: Role, ticket: Option<&str>) -> SessionRecord {
    SessionRecord { id: id.into(), role, dir: "/w".into(), ticket: ticket.map(Into::into), state: "idle".into() }
}

fn flow(sessions: Vec<SessionRecord>) -> FlowRecord {
    FlowRecord { project: "/p".into(), slug: "export-csv".into(), base_branch: "main".into(), sessions, ..FlowRecord::default() }
}

fn page(messages: Vec<Value>) -> Value {
    json!({ "data": messages, "cursor": { "next": null } })
}

#[test]
fn devflow_review_export_sessions_writes_each_role_session_in_record_order() {
    let tmp = Tmp::new();
    let api = FakeApi::new(&[
        ("GET /api/session/r1/message?limit=200&order=asc", 200, page(vec![user(1, "research it"), reply(2, "found it")])),
        ("GET /api/session/p1/message?limit=200&order=asc", 200, page(vec![user(1, "plan it")])),
        ("GET /api/session/i1/message?limit=200&order=asc", 200, page(vec![user(1, "build t01")])),
    ]);
    let f = flow(vec![session("r1", Role::Research, None), session("p1", Role::Planning, None), session("i1", Role::Implementer, Some("t01"))]);
    let exported = export::export_sessions(&api.client, tmp.path(), &f).unwrap();
    assert!(exported.skipped.is_empty());
    let written = exported.written;
    let dir = tmp.path().join("sessions");
    assert_eq!(written, [dir.join("01-research.md"), dir.join("02-planning.md"), dir.join("03-implementer.md")]);
    let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap();
    assert_in_order(&read(&written[0]), &["# research session", "research it", "found it"]);
    assert!(read(&written[1]).contains("plan it") && read(&written[2]).contains("build t01"));
}

#[test]
fn devflow_review_export_sessions_skips_a_gone_session_and_stops_on_other_errors() {
    let tmp = Tmp::new();
    let api = FakeApi::new(&[
        ("GET /api/session/r1/message?limit=200&order=asc", 200, page(vec![user(1, "research it")])),
        ("GET /api/session/x1/message?limit=200&order=asc", 500, json!("boom")),
    ]);
    let gone = flow(vec![session("g1", Role::Research, None), session("r1", Role::Planning, None)]);
    let exported = export::export_sessions(&api.client, tmp.path(), &gone).unwrap();
    assert_eq!(exported.written, [tmp.path().join("sessions").join("02-planning.md")], "a session the server no longer has is skipped");
    assert_eq!(exported.skipped, [(Role::Research, "g1".to_owned())], "and named");
    let broken = flow(vec![session("x1", Role::Research, None)]);
    assert!(export::export_sessions(&api.client, tmp.path(), &broken).is_err());
}

#[test]
fn devflow_review_export_sessions_refuses_a_symlinked_sessions_folder() {
    let tmp = Tmp::new();
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, tmp.path().join("sessions")).unwrap();
    let api = FakeApi::new(&[("GET /api/session/r1/message?limit=200&order=asc", 200, page(vec![user(1, "x")]))]);
    let f = flow(vec![session("r1", Role::Research, None)]);
    assert!(export::export_sessions(&api.client, tmp.path(), &f).is_err());
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0, "nothing written through the link");
}
