//! Devflow's role sessions in memory (S5): what each shows (its transcript, run state, last steps,
//! open permission request, composer text) and which one the session view shows. The events go
//! through [`Sessions::apply`], which keeps the [`Tracker`] and every session in step and says
//! what changed, so the live side can notify, save `flows.json` and refetch a transcript.
//!
//! Nothing here talks to the server: [`crate::live_sessions`] does, in a live run.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use rune::TextEdit;
use serde_json::Value;
use sleipnir_chat::dock::question::Answers;
use sleipnir_chat::timeline::Follow;

use super::control::{Resumes, apply_snapshots, back_to_running};
use super::form::{Answered, Form, Invalid, Round};
use super::run_state::{RunState, Snapshot, Tracker, session_of};
use super::saved::{self, Saved};
use super::steps::Steps;
use super::transcript::{self, Entry};
use crate::client::{Event, PermissionReply};
use crate::config::Role;

/// A permission request, as `permission.asked` carries it (recorded with opencode 2.4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The session that asked: the role session, or one of its sub-sessions; the reply goes there.
    pub session: String,
    pub id: String,
    /// What it asks to do: `shell`, `edit`, `read`, …
    pub action: String,
    /// What it acts on: the commands, the paths.
    pub resources: Vec<String>,
    /// The patterns Allow always saves.
    pub save: Vec<String>,
}

impl Request {
    /// The request in `permission.asked`'s data, if it is one.
    pub fn from_event(data: &Value) -> Option<Request> {
        let strings = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        Some(Request {
            session: data["sessionID"].as_str()?.to_owned(),
            id: data["id"].as_str()?.to_owned(),
            action: data["action"].as_str().unwrap_or("tool").to_owned(),
            resources: strings(&data["resources"]),
            save: strings(&data["save"]),
        })
    }
}

/// One role session as devflow shows it.
#[derive(Clone, Debug)]
pub struct SessionUi {
    pub id: String,
    pub role: Role,
    /// How it is named to a person: `t01 · implementer`.
    pub label: String,
    pub transcript: Vec<Entry>,
    pub state: RunState,
    pub steps: Steps,
    /// Its open permission requests (its own and its sub-sessions'), oldest first: the dock
    /// shows the first.
    pub requests: Vec<Request>,
    /// The dock's request was answered, and the reply is on its way: its buttons are off.
    pub claimed: bool,
    /// Its open forms (its own and its sub-sessions'), oldest first: the dock shows the first (S8).
    pub forms: Vec<Round>,
    /// The forms answered or dismissed, as the timeline keeps them, oldest first.
    pub answered: Vec<Answered>,
    pub edit: TextEdit,
    pub follow: Follow,
    /// The turns whose activity group is open, by transcript index.
    pub open_groups: BTreeSet<usize>,
}

impl SessionUi {
    pub fn new(id: &str, role: Role, label: &str) -> SessionUi {
        SessionUi {
            id: id.to_owned(),
            role,
            label: label.to_owned(),
            transcript: Vec::new(),
            state: RunState::Idle,
            steps: Steps::new(),
            requests: Vec::new(),
            claimed: false,
            forms: Vec::new(),
            answered: Vec::new(),
            edit: TextEdit::new(""),
            follow: Follow::default(),
            open_groups: BTreeSet::new(),
        }
    }

    /// Takes the server's messages as its transcript.
    pub fn set_messages(&mut self, messages: &[Value]) {
        self.transcript = transcript::build(messages);
    }
}

/// What an event changed for one role session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Its run state, from `old` to the one it has now.
    State { session: String, old: RunState },
    /// Its transcript is out of date: fetch its messages.
    Messages { session: String },
    /// The server resumed a run restore interrupted: interrupt it again (nothing else changed).
    Resumed { session: String },
    /// `flows.json` changed: save it.
    Saved,
}

/// What the user asked of a session from its view; the live side carries it out on the server
/// (a run that is not live leaves it queued, which is what the view's tests read).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The Composer's steer: a prompt.
    Steer { session: String, text: String },
    /// The Composer's Stop: an interrupt.
    Stop { session: String },
    /// The dock's answer, sent on the session that asked (`request.session`).
    Reply { request: Request, reply: PermissionReply },
    /// "Open terminal" (S12): a shell in the session's folder.
    OpenTerminal { session: String },
    /// "Raw view" (S12): opencode's own TUI attached to the session.
    RawView { session: String },
    /// Retry (D26).
    Retry { session: String },
    /// The dock's Submit (S8): the reply to form `form`, sent on the session that asked.
    Answer { session: String, form: String, answer: Value },
    /// The dock's (or the card's) Dismiss (S8).
    Dismiss { session: String, form: String },
}

/// Every role session devflow knows, and the one the session view shows.
#[derive(Default)]
pub struct Sessions {
    pub list: BTreeMap<String, SessionUi>,
    /// The session the session view shows.
    pub open: Option<String>,
    pub tracker: Tracker,
    pub resumes: Resumes,
    /// What the view asked for, oldest first, not yet carried out.
    pub actions: Vec<Action>,
    /// The composer's field when no session is open (it shows only with one open).
    pub spare: TextEdit,
    /// The dock's answers when no form is open (the dock only shows with one).
    pub spare_answers: Answers,
    /// What `flows.json` holds: the flows and their sessions' last states.
    pub saved: Saved,
}

/// The forms the server lists, keeping the round of one already open (what the user has answered
/// in it stays).
fn merge_forms(listed: &[Value], mut have: Vec<Round>) -> Vec<Round> {
    listed
        .iter()
        .filter_map(Form::from_value)
        .map(|form| match have.iter().position(|r| r.id == form.id) {
            Some(at) => have.swap_remove(at),
            None => Round::new(&form),
        })
        .collect()
}

/// A saved state key as the run state a restored session shows.
fn restored_state(key: &str) -> RunState {
    match key {
        "interrupted" => RunState::Interrupted,
        "failed" => RunState::Failed(String::new()),
        _ => RunState::Idle,
    }
}

impl Sessions {
    /// Takes `saved` (the loaded `flows.json`) after a start: applies S5's restore rule and adds
    /// every saved session. Returns the sessions restore interrupted, to interrupt on the server.
    pub fn restore(&mut self, mut saved: Saved) -> Vec<String> {
        let stopped = saved::restore(&mut saved);
        for flow in &saved.flows {
            for record in &flow.sessions {
                let label = format!("{} · {}", record.ticket.as_deref().unwrap_or(&flow.slug), record.role.key());
                let mut ui = SessionUi::new(&record.id, record.role, &label);
                ui.state = restored_state(&record.state);
                self.add(ui);
                if record.state == saved::INTERRUPTED {
                    self.tracker.mark_interrupted(&record.id);
                }
            }
        }
        self.resumes.restored(stopped.iter().map(String::as_str));
        self.saved = saved;
        stopped
    }

    /// S4 restarted the server under a running app: the shutdown rule, as at start (S5). Every
    /// session that was busy is Interrupted, its ticket fails (or its flow waits), and a run the
    /// new server resumes on it is interrupted again. Returns the sessions to interrupt.
    pub fn server_restarted(&mut self) -> Vec<String> {
        let ids: Vec<String> = self.list.keys().cloned().collect();
        ids.iter().for_each(|id| {
            self.record_state(id);
        });
        let stopped = saved::restore(&mut self.saved);
        for id in &stopped {
            if let Some(ui) = self.list.get_mut(id) {
                ui.state = RunState::Interrupted;
                ui.requests.clear();
                ui.forms.clear();
                ui.claimed = false;
            }
            self.tracker.mark_interrupted(id);
        }
        self.resumes.restored(stopped.iter().map(String::as_str));
        stopped
    }

    /// A Retry started `new` in place of the gone `old` (D26): it takes its place everywhere,
    /// its transcript to be fetched.
    pub fn replace(&mut self, old: &str, new: &str) {
        let Some(mut ui) = self.list.remove(old) else { return };
        self.tracker.forget(old);
        self.resumes.prompted(old);
        ui.id = new.to_owned();
        ui.transcript.clear();
        ui.requests.clear();
        ui.forms.clear();
        self.add(ui);
        // Its run's `session.execution.started` comes after this (the worker hands the id over
        // before it prompts), and puts its ticket or flow back to running.
        if let Some(state) = self.tracker.state(new)
            && let Some(ui) = self.list.get_mut(new)
        {
            ui.state = state;
        }
        for record in self.saved.flows.iter_mut().flat_map(|f| f.sessions.iter_mut()).filter(|r| r.id == old) {
            record.id = new.to_owned();
        }
        // The new session gets its role prompt.
        for flow in &mut self.saved.flows {
            flow.unprompted.retain(|s| s != old);
        }
        if self.open.as_deref() == Some(old) {
            self.open = Some(new.to_owned());
        }
    }

    /// The folder `session` works in, as `flows.json` has it: the project folder, or a ticket's
    /// worktree for an implementer (S10).
    pub fn directory(&self, session: &str) -> Option<PathBuf> {
        self.saved.flows.iter().flat_map(|f| f.sessions.iter()).find(|r| r.id == session).map(|r| r.dir.clone())
    }

    /// Records `session`'s run state in [`Self::saved`]; whether it changed (and is worth saving).
    pub fn record_state(&mut self, session: &str) -> bool {
        let Some(state) = self.list.get(session).map(|ui| ui.state.key()) else { return false };
        let record = self.saved.flows.iter_mut().flat_map(|f| f.sessions.iter_mut()).find(|r| r.id == session);
        match record {
            Some(record) if record.state != state => {
                record.state = state.to_owned();
                true
            }
            _ => false,
        }
    }

    /// A run started on `session`: the server resuming one restore interrupted (`true`: interrupt
    /// it again, and change nothing), else the user's, which puts its ticket or flow back to
    /// running (S5). The second value says whether `flows.json` changed.
    pub fn run_started(&mut self, session: &str) -> (bool, bool) {
        if self.resumes.is_resume(session) {
            return (true, false);
        }
        let changed = self.saved.flows.iter_mut().any(|flow| back_to_running(flow, session));
        (false, changed)
    }
    /// Adds role session `ui` (tracked from now on).
    pub fn add(&mut self, ui: SessionUi) {
        self.tracker.track(&ui.id);
        self.list.insert(ui.id.clone(), ui);
    }

    /// The session the view shows.
    pub fn shown(&self) -> Option<&SessionUi> {
        self.open.as_deref().and_then(|id| self.list.get(id))
    }

    pub fn shown_mut(&mut self) -> Option<&mut SessionUi> {
        let id = self.open.clone()?;
        self.list.get_mut(&id)
    }

    /// The dock's answer to the shown session's first permission request: `reply` is queued and
    /// the request claimed until the server says it was replied. Whether a reply was queued.
    pub fn reply_first(&mut self, reply: PermissionReply) -> bool {
        let Some(ui) = self.shown_mut() else { return false };
        if ui.claimed {
            return false;
        }
        let Some(request) = ui.requests.first().cloned() else { return false };
        ui.claimed = true;
        self.actions.push(Action::Reply { request, reply });
        true
    }

    /// The dock's Submit on the shown session's open form (S8): a number that fails its check
    /// keeps the dock on its question with the reason as the hint; else the reply is queued, and
    /// the dock waits for the server's word. Whether a reply was queued.
    pub fn submit_form(&mut self) -> bool {
        let Some(ui) = self.shown_mut() else { return false };
        let Some(round) = ui.forms.first_mut() else { return false };
        if round.sent {
            return false;
        }
        match round.reply() {
            Ok(answer) => {
                round.sent = true;
                let (session, form) = (round.session.clone(), round.id.clone());
                self.actions.push(Action::Answer { session, form, answer });
                true
            }
            Err(Invalid { index, reason }) => {
                round.open_on(index, &reason);
                false
            }
        }
    }

    /// Dismiss on the shown session's open form, from the dock or the card (S8). Whether a
    /// dismissal was queued.
    pub fn dismiss_form(&mut self) -> bool {
        let Some(ui) = self.shown_mut() else { return false };
        let Some(round) = ui.forms.first_mut() else { return false };
        if round.sent {
            return false;
        }
        round.sent = true;
        let (session, form) = (round.session.clone(), round.id.clone());
        self.actions.push(Action::Dismiss { session, form });
        true
    }

    /// Takes what a resync read (S5, after a reconnect): every session's run state and open
    /// permission requests as the server has them now. Returns what changed.
    pub fn resynced(&mut self, snapshots: Vec<(String, Snapshot)>) -> Vec<Change> {
        let mut out = Vec::new();
        // A session the shutdown rule interrupted stays so (S5): what runs on it now is the server
        // resuming the old run, to interrupt again, and an older end does not undo the restore.
        let (resumed, snapshots): (Vec<_>, Vec<_>) = snapshots.into_iter().partition(|(root, _)| self.resumes.is_resume(root));
        for (root, snapshot) in resumed {
            if snapshot.running {
                out.push(Change::Resumed { session: root });
            }
        }
        for (root, snapshot) in &snapshots {
            if let Some(ui) = self.list.get_mut(root) {
                ui.requests = snapshot.asked.iter().filter_map(Request::from_event).collect();
                ui.forms = merge_forms(&snapshot.forms, std::mem::take(&mut ui.forms));
                ui.claimed = false;
                out.push(Change::Messages { session: root.clone() });
            }
        }
        let olds: BTreeMap<String, RunState> = self.list.iter().map(|(id, ui)| (id.clone(), ui.state.clone())).collect();
        for (session, state) in apply_snapshots(&mut self.tracker, snapshots) {
            if let Some(ui) = self.list.get_mut(&session) {
                ui.state = state;
            }
        }
        self.changes_since(&olds, &mut out);
        out
    }

    /// A form event (S8): a form opens, or is answered or turned down (by anyone). A form with
    /// nothing to ask (every field hidden) is answered at once with an empty reply, so the server
    /// uses its defaults.
    fn form_event(&mut self, event: &Event) {
        let Some(session) = session_of(&event.kind, &event.data) else { return };
        let Some(root) = self.tracker.root_of(&session).map(str::to_owned) else { return };
        // A run the server resumed after a shutdown shows nothing (S5).
        if self.resumes.is_resume(&root) {
            return;
        }
        let Some(ui) = self.list.get_mut(&root) else { return };
        match event.kind.as_str() {
            "form.created" => {
                let Some(form) = Form::from_event(&event.data) else { return };
                if ui.forms.iter().any(|r| r.id == form.id) {
                    return;
                }
                let mut round = Round::new(&form);
                if round.is_empty() {
                    round.sent = true;
                    self.actions.push(Action::Answer {
                        session: round.session.clone(),
                        form: round.id.clone(),
                        answer: Value::Object(Default::default()),
                    });
                }
                ui.forms.push(round);
            }
            "form.replied" | "form.cancelled" => {
                let id = event.data["id"].as_str().unwrap_or_default();
                let Some(at) = ui.forms.iter().position(|r| r.id == id) else { return };
                let round = ui.forms.remove(at);
                let after = ui.transcript.len();
                if event.kind == "form.replied" {
                    if !round.questions.is_empty() {
                        ui.answered.push(round.answered(&event.data["answer"], after));
                    }
                } else {
                    ui.answered.push(round.dismissed(after));
                }
            }
            _ => {}
        }
    }

    /// The server refused the reply to form `form` of `session` (or the call failed) with
    /// `message`: the dock opens again on the question it names (S8).
    pub fn form_refused(&mut self, session: &str, form: &str, message: &str) {
        let rounds = self.list.values_mut().flat_map(|ui| ui.forms.iter_mut());
        for round in rounds.filter(|r| r.session == session && r.id == form) {
            round.refused(message);
        }
    }

    /// The run states that differ from `olds`, recorded for `flows.json`.
    fn changes_since(&mut self, olds: &BTreeMap<String, RunState>, out: &mut Vec<Change>) {
        let changed: Vec<(String, RunState)> =
            self.list.iter().filter_map(|(id, ui)| olds.get(id).filter(|old| **old != ui.state).map(|old| (id.clone(), old.clone()))).collect();
        for (session, old) in changed {
            if self.record_state(&session) && !out.contains(&Change::Saved) {
                out.push(Change::Saved);
            }
            out.push(Change::State { session, old });
        }
    }

    /// Takes one server event: the run states, the steps and the permission requests of the
    /// sessions it concerns. Returns what changed.
    pub fn apply(&mut self, event: &Event) -> Vec<Change> {
        let mut out = Vec::new();
        // A run the server resumed on a session the shutdown rule interrupted changes no state
        // (S5): its start is interrupted again, and the rest of it is not shown.
        let concerns = event.data["sessionID"].as_str().or(event.data["info"]["sessionID"].as_str());
        if let Some(root) = concerns.and_then(|s| self.tracker.root_of(s)).filter(|r| self.resumes.is_resume(r)).map(str::to_owned) {
            if event.kind == "session.execution.started" && concerns == Some(root.as_str()) {
                return vec![Change::Resumed { session: root }];
            }
            return out;
        }
        if event.kind == "session.execution.started"
            && let Some(session) = event.data["sessionID"].as_str().filter(|s| self.list.contains_key(*s)).map(str::to_owned)
        {
            let (resumed, saved) = self.run_started(&session);
            if resumed {
                return vec![Change::Resumed { session }];
            }
            if saved {
                out.push(Change::Saved);
            }
        }
        if event.kind.starts_with("form.") {
            self.form_event(event);
        }
        let olds: BTreeMap<String, RunState> = self.list.iter().map(|(id, ui)| (id.clone(), ui.state.clone())).collect();
        for (session, state) in self.tracker.apply(event) {
            if let Some(ui) = self.list.get_mut(&session) {
                ui.state = state;
            }
        }
        let of = event.data["sessionID"].as_str().map(str::to_owned);
        let root = of.as_deref().and_then(|s| self.tracker.root_of(s)).map(str::to_owned);
        if let Some(ui) = root.as_deref().and_then(|r| self.list.get_mut(r)) {
            if of.as_deref() == Some(ui.id.as_str()) {
                ui.steps.apply(event);
            }
            match event.kind.as_str() {
                "permission.asked" => {
                    if let Some(request) = Request::from_event(&event.data)
                        && !ui.requests.iter().any(|r| r.id == request.id)
                    {
                        ui.requests.push(request);
                    }
                }
                "permission.replied" => {
                    let id = event.data["requestID"].as_str().or(event.data["id"].as_str()).unwrap_or_default();
                    let before = ui.requests.len();
                    ui.requests.retain(|r| r.id != id);
                    if ui.requests.len() != before {
                        ui.claimed = false;
                    }
                }
                "session.execution.succeeded"
                | "session.execution.failed"
                | "session.execution.interrupted"
                | "session.tool.success"
                | "session.tool.failed"
                | "session.text.ended"
                    if of.as_deref() == Some(ui.id.as_str()) =>
                {
                    out.push(Change::Messages { session: ui.id.clone() });
                }
                _ => {}
            }
        }
        self.changes_since(&olds, &mut out);
        out
    }
}
