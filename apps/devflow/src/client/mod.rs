//! The opencode client (S4): the routes devflow uses on its own `opencode serve`, over plain HTTP
//! to loopback with Basic auth, and the `/api/event` stream.
//!
//! Adapted from opencode-rune's `opencode-kit` (MIT, credited in `NOTICE`): its routes, bodies and
//! reply values, and the `/api/info` probe. Every call blocks, so call them off the UI thread (on
//! a `sleipnir_shell::Worker`).

pub mod auth;
mod events;
pub mod pty;
pub mod sse;

#[cfg(test)]
mod auth_tests;
#[cfg(test)]
mod sse_tests;
#[cfg(test)]
mod tests;

use std::fmt;
use std::io::Read;
use std::time::Duration;

use serde_json::{Value, json};

pub use events::Event;

/// How long `info` waits: the caller polls it while the server starts.
const INFO_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a write (prompt, reply, interrupt, new session) waits, as opencode-kit does.
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

/// How long a read of a session's messages waits.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The most JSON a reply may hold; a session's messages can be large.
const MAX_BODY: u64 = 32 << 20;

/// How much of an error reply is kept as its text.
const MAX_ERROR_BODY: u64 = 64 << 10;

/// Messages per page of [`Client::all_messages`]: the most opencode-rune's own export asks for.
const MESSAGE_PAGE: u32 = 200;

/// The most pages [`Client::all_messages`] reads (100,000 messages) before it gives up.
const MAX_MESSAGE_PAGES: usize = 500;

/// Why a request failed.
#[derive(Debug)]
pub enum Error {
    /// The server answered outside 2xx (a redirect is one too: nothing is followed).
    Status {
        /// The HTTP status.
        status: u16,
        /// The reply's body as text (opencode explains the failure there).
        body: String,
    },
    /// No answer: the connection failed, closed, or timed out.
    Transport(String),
    /// The answer was not the JSON expected.
    Decode(String),
    /// A model that is not `provider/model`.
    BadModel(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Status { status, body } if body.is_empty() => write!(f, "opencode answered {status}"),
            Error::Status { status, body } => write!(f, "opencode answered {status}: {body}"),
            Error::Transport(e) => write!(f, "no answer from opencode: {e}"),
            Error::Decode(e) => write!(f, "unexpected answer from opencode: {e}"),
            Error::BadModel(m) => write!(f, "model {m:?} is not provider/model"),
        }
    }
}

impl std::error::Error for Error {}

/// What `GET /api/info` says about the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// The server's version, e.g. `2.4.3`.
    pub version: String,
    /// The hostname it reports, if any.
    pub hostname: Option<String>,
}

/// How a permission request is answered: the `decision` values opencode takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionReply {
    /// Allow this request only.
    Once,
    /// Allow this and later requests like it.
    Always,
    /// Deny it.
    Reject,
}

impl PermissionReply {
    fn as_str(self) -> &'static str {
        match self {
            PermissionReply::Once => "once",
            PermissionReply::Always => "always",
            PermissionReply::Reject => "reject",
        }
    }
}

/// A connection to one opencode server. Cheap to clone and safe to share between threads.
#[derive(Clone)]
pub struct Client {
    base: String,
    /// The `Authorization` header value; never printed.
    auth: String,
    agent: ureq::Agent,
    /// The event reader's reconnect pause: first, and the most it grows to.
    backoff: (Duration, Duration),
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("base", &self.base).finish_non_exhaustive()
    }
}

impl Client {
    /// A client for the server at `base_url` (e.g. `http://127.0.0.1:4096`); every request sends
    /// `Authorization: Basic base64("opencode:<password>")`.
    pub fn new(base_url: &str, password: &str) -> Client {
        // Loopback only: no proxy from the environment, and an error status is read, not thrown,
        // because opencode explains it in the body.
        let config = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).proxy(None).build();
        Client {
            base: base_url.trim_end_matches('/').to_owned(),
            auth: auth::basic_header(password),
            agent: ureq::Agent::new_with_config(config),
            backoff: (Duration::from_millis(250), Duration::from_secs(5)),
        }
    }

    /// Changes the event reader's reconnect pause (first wait, and the most it doubles to).
    pub fn with_reconnect(mut self, first: Duration, most: Duration) -> Client {
        self.backoff = (first, most);
        self
    }

    /// `GET /api/info`: the server's version. Waits at most 2 s, so a caller can poll it while the
    /// server starts.
    pub fn info(&self) -> Result<Info, Error> {
        let v = self.send("GET", "/api/info", None, INFO_TIMEOUT)?;
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let version = text(&v["version"]).ok_or_else(|| Error::Decode("no version in /api/info".into()))?;
        Ok(Info { version, hostname: text(&v["hostname"]) })
    }

    /// `POST /api/session` with the directory the session works in; returns the new session's id.
    pub fn create_session(&self, directory: &std::path::Path) -> Result<String, Error> {
        let body = json!({ "location": { "directory": directory.to_string_lossy() } });
        let v = self.send("POST", "/api/session", Some(body), WRITE_TIMEOUT)?;
        v.get("data").unwrap_or(&v)["id"].as_str().map(str::to_owned).ok_or_else(|| Error::Decode("no session id in the reply".into()))
    }

    /// Sends `text` to `session` on `model` (`provider/model`, e.g. `claude-agent/sonnet`). As
    /// opencode-kit does, it first switches the session's model (`POST …/model`), then posts the
    /// prompt (`POST …/prompt`), which records the model in its metadata.
    pub fn prompt(&self, session: &str, model: &str, text: &str) -> Result<(), Error> {
        let (provider, id) =
            model.split_once('/').filter(|(p, m)| !p.is_empty() && !m.is_empty()).ok_or_else(|| Error::BadModel(model.to_owned()))?;
        let session = segment(session);
        let switch = json!({ "model": { "id": id, "providerID": provider } });
        self.send("POST", &format!("/api/session/{session}/model"), Some(switch), WRITE_TIMEOUT)?;
        let body = json!({ "text": text, "metadata": { "model": { "providerID": provider, "modelID": id } } });
        self.send("POST", &format!("/api/session/{session}/prompt"), Some(body), WRITE_TIMEOUT).map(|_| ())
    }

    /// `POST /api/session/{s}/interrupt`: stops the session's current run.
    pub fn interrupt(&self, session: &str) -> Result<(), Error> {
        self.send("POST", &format!("/api/session/{}/interrupt", segment(session)), None, WRITE_TIMEOUT).map(|_| ())
    }

    /// `POST /api/session/{s}/permission/{r}/reply`: answers permission request `request`.
    pub fn reply_permission(&self, session: &str, request: &str, reply: PermissionReply) -> Result<(), Error> {
        let path = format!("/api/session/{}/permission/{}/reply", segment(session), segment(request));
        self.send("POST", &path, Some(json!({ "decision": reply.as_str() })), WRITE_TIMEOUT).map(|_| ())
    }

    /// `POST /api/session/{s}/form/{f}/reply`: answers form `form`. `answers` maps each field key
    /// to a string, number, bool or list of strings.
    pub fn reply_form(&self, session: &str, form: &str, answers: &Value) -> Result<(), Error> {
        let path = format!("/api/session/{}/form/{}/reply", segment(session), segment(form));
        self.send("POST", &path, Some(json!({ "answer": answers })), WRITE_TIMEOUT).map(|_| ())
    }

    /// `DELETE /api/session/{s}/form/{f}`: dismisses form `form` without answering it.
    pub fn dismiss_form(&self, session: &str, form: &str) -> Result<(), Error> {
        self.send("DELETE", &format!("/api/session/{}/form/{}", segment(session), segment(form)), None, WRITE_TIMEOUT).map(|_| ())
    }

    /// `GET /api/session/{s}/message`: the session's messages as the server sends them.
    pub fn messages(&self, session: &str) -> Result<Vec<Value>, Error> {
        let v = self.send("GET", &format!("/api/session/{}/message", segment(session)), None, READ_TIMEOUT)?;
        Ok(v["data"].as_array().or_else(|| v.as_array()).cloned().unwrap_or_default())
    }

    /// `GET /api/session/{s}`: whether the server still has the session (a 404 says it is gone).
    pub fn session_exists(&self, session: &str) -> Result<bool, Error> {
        match self.send("GET", &format!("/api/session/{}", segment(session)), None, READ_TIMEOUT) {
            Ok(_) => Ok(true),
            Err(Error::Status { status: 404, .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `GET /api/session/active`: the ids of the sessions with a run going.
    pub fn active(&self) -> Result<Vec<String>, Error> {
        let v = self.send("GET", "/api/session/active", None, READ_TIMEOUT)?;
        let map = v.get("data").unwrap_or(&v);
        Ok(map.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default())
    }

    /// `GET /api/session/{s}/permission`: the session's open permission requests, each as the
    /// `permission.asked` event carries it.
    pub fn permissions(&self, session: &str) -> Result<Vec<Value>, Error> {
        self.get_list(&format!("/api/session/{}/permission", segment(session)))
    }

    /// `GET /api/session/{s}/form`: the session's open forms, each as `form.created` carries it.
    pub fn forms(&self, session: &str) -> Result<Vec<Value>, Error> {
        self.get_list(&format!("/api/session/{}/form", segment(session)))
    }

    /// `GET /api/experimental/job`: the server's jobs, each as `experimental.job.updated` carries
    /// its `info`.
    pub fn jobs(&self) -> Result<Vec<Value>, Error> {
        self.get_list("/api/experimental/job")
    }

    /// `GET /api/session/{s}/message?limit=<n>&order=desc`: the session's newest `n` messages,
    /// newest first.
    pub fn recent_messages(&self, session: &str, n: u32) -> Result<Vec<Value>, Error> {
        self.get_list(&format!("/api/session/{}/message?limit={n}&order=desc", segment(session)))
    }

    /// Every message of `session`, page by page, oldest first (retro's export, S11).
    ///
    /// The paging contract of opencode 2.4's `GET /api/session/{s}/message` (defined upstream in
    /// `packages/protocol/src/groups/message.ts`; read from how opencode-rune's client pages it,
    /// `crates/opencode-kit/src/session_ops.rs`, `export_session`): the first page is
    /// `?limit=<n>&order=asc`; each reply is `{ "data": [...], "cursor": { "next": <string|null> } }`;
    /// the next page is `?limit=<n>&cursor=<next>`, without `order` (a cursor carries its order
    /// and the server refuses both together); a reply with no `cursor.next` is the last page. A
    /// cursor that comes back a second time, or more than 500 pages, is an
    /// error rather than an endless loop.
    pub fn all_messages(&self, session: &str) -> Result<Vec<Value>, Error> {
        let first = format!("/api/session/{}/message?limit={MESSAGE_PAGE}", segment(session));
        let (mut out, mut seen, mut cursor) = (Vec::new(), std::collections::HashSet::new(), None::<String>);
        for _ in 0..MAX_MESSAGE_PAGES {
            let path = match &cursor {
                Some(c) => format!("{first}&cursor={}", segment(c)),
                None => format!("{first}&order=asc"),
            };
            let mut page = self.send("GET", &path, None, READ_TIMEOUT)?;
            if let Some(rows) = page.get_mut("data").and_then(Value::as_array_mut) {
                out.append(rows);
            } else if let Some(rows) = page.as_array_mut() {
                out.append(rows);
            }
            let Some(next) = page["cursor"]["next"].as_str().filter(|c| !c.is_empty()) else { return Ok(out) };
            if !seen.insert(next.to_owned()) {
                return Err(Error::Decode(format!("the message pages of session {session} repeat the cursor {next:?}")));
            }
            cursor = Some(next.to_owned());
        }
        Err(Error::Decode(format!("session {session} has more than {MAX_MESSAGE_PAGES} pages of messages")))
    }

    /// A `GET` whose reply is a list: `data` when it is one, else the reply itself.
    fn get_list(&self, path: &str) -> Result<Vec<Value>, Error> {
        let v = self.send("GET", path, None, READ_TIMEOUT)?;
        Ok(v["data"].as_array().or_else(|| v.as_array()).cloned().unwrap_or_default())
    }

    /// One request; the reply's JSON (`Null` for an empty body). `body` is sent as JSON on a
    /// POST or PUT, which send `{}` when there is none, as opencode-kit does.
    fn send(&self, method: &str, path: &str, body: Option<Value>, timeout: Duration) -> Result<Value, Error> {
        self.send_with(method, path, body, timeout, &[])
    }

    /// [`Self::send`] with more request headers.
    fn send_with(&self, method: &str, path: &str, body: Option<Value>, timeout: Duration, headers: &[(&str, &str)]) -> Result<Value, Error> {
        let url = format!("{}{path}", self.base);
        let transport = |e: ureq::Error| Error::Transport(e.to_string());
        let mut response = match method {
            "GET" => {
                let request = self.agent.get(&url).header("Authorization", self.auth.as_str());
                let request = headers.iter().fold(request, |r, (k, v)| r.header(*k, *v));
                request.config().timeout_global(Some(timeout)).build().call()
            }
            "DELETE" => {
                let request = self.agent.delete(&url).header("Authorization", self.auth.as_str());
                let request = headers.iter().fold(request, |r, (k, v)| r.header(*k, *v));
                request.config().timeout_global(Some(timeout)).build().call()
            }
            _ => {
                let bytes = body.unwrap_or_else(|| json!({})).to_string();
                let request = if method == "PUT" { self.agent.put(&url) } else { self.agent.post(&url) };
                let request = request.header("Authorization", self.auth.as_str()).header("Content-Type", "application/json");
                let request = headers.iter().fold(request, |r, (k, v)| r.header(*k, *v));
                request.config().timeout_global(Some(timeout)).build().send(bytes.as_bytes())
            }
        }
        .map_err(transport)?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let mut bytes = Vec::new();
            // The status is what matters: a body cut short is still the failure's text.
            response.body_mut().as_reader().take(MAX_ERROR_BODY).read_to_end(&mut bytes).ok();
            return Err(Error::Status { status, body: String::from_utf8_lossy(&bytes).trim().to_owned() });
        }
        let bytes = response.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(transport)?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|e| Error::Decode(e.to_string()))
    }
}

/// `s` as one path segment: anything but unreserved characters is percent-encoded, so an id can
/// never add a segment or a query.
fn segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(char::from(byte)),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
