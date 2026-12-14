//! The live side of the role sessions (S5), Unix only (D13): once the server answers, a worker
//! reads its event stream into [`Sessions`]; `flows.json` is restored (the sessions a shutdown
//! stopped are interrupted) and saved on every change; each change of state notifies; a
//! transcript out of date is fetched; every `server.connected` after the first resyncs; and the
//! view's actions are carried out. Every server call runs on a worker.
//!
//! [`crate::live`] owns the [`Link`] and calls [`Link::connect`] when a server answers and
//! [`drain`] from its INGEST drain.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;
use sleipnir_shell::{Inbox, Outbox, Worker};

use crate::client::{Client, Event};
use crate::config::{Role, Settings};
use crate::flows::Flows;
use crate::flows::apply::{self as flow_apply};
use crate::live_terminals::{self, Ptys};
use crate::session::RunState;
use crate::session::control;
use crate::session::hub::{Action, Change, Sessions};
use crate::session::notify::{self, System};
use crate::session::run_state::Snapshot;
use crate::session::{prompt, saved};
use crate::terminal::open::{Opened, START};
use crate::terminal::{Kind, Term, Terminals};

pub mod build;
pub mod review;
pub mod triage;

/// What the session workers send to the UI thread.
pub enum Msg {
    Event(Event),
    Messages {
        session: String,
        messages: Vec<Value>,
    },
    Resynced(Vec<(String, Snapshot)>),
    /// A Retry that had to start a new session (D26): it replaces `old`.
    Replaced {
        old: String,
        new: String,
    },
    /// A Retry of `session` (its id before any replacement) ended: why it failed, if it did.
    Retried {
        session: String,
        error: Option<String>,
    },
    /// The server refused a form's reply, or the reply failed (S8): the dock opens again on the
    /// question the message names.
    Refused {
        session: String,
        form: String,
        message: String,
    },
    /// A terminal opened (S12).
    Terminal(Opened),
    /// A terminal could not be opened (S12): the reason.
    TerminalFailed(String),
    /// What a flow worker found or did (S7).
    Flow(flow_apply::Msg),
    /// What a build worker found or did (S10).
    Build(crate::flows::build::Msg),
    /// What a review worker found or did (S11).
    Review(crate::flows::review::Msg),
    /// A server call failed: logged.
    Failed(String),
}

/// The link between the sessions and the current server.
pub struct Link {
    inbox: Inbox<Msg>,
    client: Option<Client>,
    /// Stops the current event reader.
    stop: Arc<AtomicBool>,
    /// A `server.connected` was seen: the next one is a reconnect.
    connected_once: bool,
    /// `flows.json` was read (once, at the first connection).
    restored: bool,
    data_dir: PathBuf,
    /// When devflow last heard from a server (Unix ms): a resync counts only the subagent jobs
    /// that started since, or that it knows.
    last_heard_ms: u64,
    /// What the terminals need of the server, and the PTYs open on it (S12).
    ptys: Ptys,
    /// The window's waker, for the terminals' workers.
    waker: rune::Waker,
    /// What the watch on the open flow's files saw (S6, S7).
    files: Inbox<Vec<PathBuf>>,
    /// The open flow's watch.
    watching: Option<triage::Watch>,
    /// The sessions a restore found ended with their hand-off not applied, to hand off once the
    /// next drain has the settings ([`flow_apply::unfired`]).
    unfired: Vec<(String, RunState)>,
    /// The flows in Build a restore found, to give a board and plan once the next drain has the
    /// settings (S10).
    builds: Vec<crate::flows::Key>,
    /// The flows in Diagnose, Review or Retro a restore found, to go on with once the next drain
    /// has the settings (S11).
    reviews: Vec<crate::flows::Key>,
}

/// Now, in Unix ms.
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// How far back a resync looks before the last thing heard, for a clock read a little late.
const SLACK_MS: u64 = 2_000;

impl Link {
    pub fn new(waker: rune::Waker, data_dir: PathBuf) -> Link {
        Link {
            inbox: Inbox::new(waker.clone()),
            files: Inbox::new(waker.clone()),
            watching: None,
            unfired: Vec::new(),
            builds: Vec::new(),
            reviews: Vec::new(),
            waker,
            ptys: Ptys::default(),
            client: None,
            stop: Arc::new(AtomicBool::new(false)),
            connected_once: false,
            restored: false,
            data_dir,
            last_heard_ms: 0,
        }
    }

    /// A server answered on `base_url`: reads its events from now on (ending the reader of an
    /// earlier server). On the first one it restores `flows.json` into `sessions`; on a later one
    /// (S4 restarted the server) it applies the shutdown rule to what ran (S5).
    pub fn connect(&mut self, base_url: &str, password: &str, sessions: &mut Sessions) {
        if self.client.is_none() {
            self.last_heard_ms = now_ms();
        }
        self.stop.store(true, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = stop.clone();
        let client = Client::new(base_url, password);
        self.client = Some(client.clone());
        self.ptys.connect(base_url, password);
        let reader = Worker::spawn("devflow-events", self.inbox.outbox(), move |out: Outbox<Msg>| {
            client.events(&stop, |event| out.send(Msg::Event(event)) && !stop.load(Ordering::SeqCst));
        });
        if let Err(e) = reader {
            sleipnir_shell::log::warn(format_args!("couldn't read opencode's events: {e}"));
        }
        if !self.restored {
            self.restored = true;
            self.restore(sessions);
        } else {
            for session in sessions.server_restarted() {
                self.call("devflow-interrupt", move |client, _| client.interrupt(&session).map(|_| ()));
            }
            self.save(sessions);
        }
    }

    /// The opencode program the raw view runs (S12): what the startup checks resolved.
    pub fn set_binary(&mut self, binary: std::path::PathBuf) {
        self.ptys.set_binary(binary);
    }

    /// Stops reading events and removes every open PTY (the app closes, S12). It waits for the
    /// removals, so the server is still there to take them: the caller stops it afterwards.
    pub fn close(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.unwatch();
        let open = self.ptys.registry.close();
        if let Some(client) = self.client.take() {
            live_terminals::remove_all(&client, open);
        }
    }

    fn restore(&mut self, sessions: &mut Sessions) {
        let loaded = match saved::load(&self.data_dir) {
            Ok(loaded) => loaded,
            Err(e) => {
                // A broken file is kept as it is, and nothing is written over it.
                sleipnir_shell::log::warn(format_args!("couldn't read {}: {e}", saved::path(&self.data_dir).display()));
                self.restored = false;
                return;
            }
        };
        let stopped = sessions.restore(loaded);
        // A flow whose research or planning ended but whose hand-off was never applied (the app
        // quit between) is decided again from its files, once: this runs once per start.
        self.unfired = flow_apply::unfired(&sessions.saved);
        // A flow in Review has a board too: its fixes are handled like tickets (S11).
        let keys = |phases: &[saved::Phase]| -> Vec<crate::flows::Key> {
            sessions.saved.flows.iter().filter(|f| phases.contains(&f.phase)).map(|f| (f.project.clone(), f.slug.clone())).collect()
        };
        self.builds = keys(&[saved::Phase::Build, saved::Phase::Review]);
        self.reviews = keys(&[saved::Phase::Diagnose, saved::Phase::Review, saved::Phase::Retro]);
        for session in stopped {
            self.call("devflow-interrupt", move |client, _| client.interrupt(&session).map(|_| ()));
        }
        let ids: Vec<String> = sessions.list.keys().cloned().collect();
        ids.into_iter().for_each(|id| self.fetch(id));
        // The flows each project folder holds besides those devflow knows (S7).
        let projects: std::collections::BTreeSet<PathBuf> = sessions.saved.flows.iter().map(|f| f.project.clone()).collect();
        self.scan(projects.into_iter().collect());
        self.save(sessions);
    }

    /// Runs `f` with the current client on a worker; an error is logged.
    fn call(&self, name: &str, f: impl FnOnce(&Client, &Outbox<Msg>) -> Result<(), crate::client::Error> + Send + 'static) {
        if let Err(why) = self.try_call(name, f) {
            sleipnir_shell::log::warn(format_args!("couldn't start {name}: {why}"));
        }
    }

    /// [`Self::call`] for work that must not be dropped silently (a hand-off, a flow's start):
    /// `Err` is why it did not start, no server or no worker, for the caller to show.
    fn try_call(&self, name: &str, f: impl FnOnce(&Client, &Outbox<Msg>) -> Result<(), crate::client::Error> + Send + 'static) -> Result<(), String> {
        let Some(client) = self.client.clone() else { return Err(crate::t!("new.error.no_server").to_owned()) };
        Worker::spawn(name, self.inbox.outbox(), move |out: Outbox<Msg>| {
            if let Err(e) = f(&client, &out) {
                out.send(Msg::Failed(e.to_string()));
            }
        })
        .map(|_| ())
        .map_err(|e| crate::t!("flows.error.worker", error = e))
    }

    fn fetch(&self, session: String) {
        self.call("devflow-messages", move |client, out| {
            let messages = client.messages(&session)?;
            out.send(Msg::Messages { session, messages });
            Ok(())
        });
    }

    fn save(&self, sessions: &Sessions) {
        if !self.restored {
            return;
        }
        if let Err(e) = saved::save(&self.data_dir, &sessions.saved) {
            sleipnir_shell::log::warn(format_args!("couldn't save {}: {e}", saved::path(&self.data_dir).display()));
        }
    }

    /// Takes one server event: the sessions' states, then what their changes call for (a
    /// notification, a transcript to fetch, a hand-off, a save).
    pub fn event(&mut self, event: &Event, sessions: &mut Sessions, flows: &mut Flows, settings: &Settings, skills_dir: &Path) {
        self.last_heard_ms = now_ms();
        let changes = sessions.apply(event);
        self.changes(changes, sessions, flows, settings, skills_dir);
    }

    fn changes(&self, changes: Vec<Change>, sessions: &mut Sessions, flows: &mut Flows, settings: &Settings, skills_dir: &Path) {
        let mut save = false;
        // The sessions whose run state changed, with the state they are in now: the hand-offs.
        let mut states = Vec::new();
        for change in changes {
            match change {
                Change::State { session, old } => {
                    if let Some(ui) = sessions.list.get(&session) {
                        notify::on_change(&System, &settings.notify, &session, &ui.label, &old, &ui.state);
                        states.push((session, ui.state.clone()));
                    }
                }
                Change::Messages { session } => self.fetch(session),
                Change::Resumed { session } => self.call("devflow-interrupt", move |client, _| client.interrupt(&session)),
                Change::Saved => save = true,
            }
        }
        save |= self.handoffs(sessions, flows, states, settings, skills_dir);
        if save {
            self.save(sessions);
        }
    }

    /// Opens a `kind` terminal for `session` on a worker (S12), or says in `terminals` why not.
    fn open_terminal(&self, sessions: &Sessions, terminals: &mut Terminals, kind: Kind, session: &str) {
        terminals.error = None;
        let Some(dir) = sessions.directory(session) else {
            terminals.error = Some(crate::t!("terminal.no_folder").to_owned());
            return;
        };
        if self.client.is_none() {
            terminals.error = Some(crate::t!("terminal.no_server").to_owned());
            return;
        }
        match self.ptys.request(kind, session, dir) {
            Ok(request) => {
                terminals.pending += 1;
                let registry = self.ptys.registry.clone();
                self.call("devflow-terminal", move |client, out| {
                    out.send(live_terminals::work(client, &registry, request));
                    Ok(())
                });
            }
            Err(why) => terminals.error = Some(why),
        }
    }

    /// Removes the PTYs of the terminals the user closed (S12).
    fn remove_ptys(&self, terminals: &mut Terminals) {
        for pty in std::mem::take(&mut terminals.removals) {
            self.ptys.registry.forget(&pty.id);
            self.call("devflow-terminal-remove", move |client, _| client.pty_remove(&pty.dir, &pty.id));
        }
    }

    /// A Retry of `session` that never started: as one that failed ([`Link::retried`]).
    fn not_retried(&self, sessions: &mut Sessions, flows: &mut Flows, session: &str, why: String) {
        if self.retried(sessions, flows, session, Some(why)) {
            self.save(sessions);
        }
    }

    /// Carries out the view's actions.
    fn actions(&self, sessions: &mut Sessions, terminals: &mut Terminals, flows: &mut Flows, settings: &Settings, skills_dir: &Path) {
        for action in std::mem::take(&mut sessions.actions) {
            match action {
                Action::OpenTerminal { session } => self.open_terminal(sessions, terminals, Kind::Shell, &session),
                Action::RawView { session } => self.open_terminal(sessions, terminals, Kind::Raw, &session),
                Action::Steer { session, text } => {
                    let Some(model) = model_of(sessions, settings, &session) else { continue };
                    sessions.resumes.prompted(&session);
                    self.call("devflow-steer", move |client, _| client.prompt(&session, &model, &text));
                }
                Action::Stop { session } => self.call("devflow-stop", move |client, _| control::stop(client, &session)),
                Action::Reply { request, reply } => {
                    self.call("devflow-reply", move |client, _| client.reply_permission(&request.session, &request.id, reply));
                }
                Action::Answer { session, form, answer } => {
                    self.call("devflow-form-reply", move |client, out| {
                        if let Err(message) = control::answer_form(client, &session, &form, &answer) {
                            out.send(Msg::Refused { session, form, message });
                        }
                        Ok(())
                    });
                }
                Action::Dismiss { session, form } => {
                    self.call("devflow-form-dismiss", move |client, out| {
                        if let Err(message) = control::dismiss_form(client, &session, &form) {
                            out.send(Msg::Refused { session, form, message });
                        }
                        Ok(())
                    });
                }
                Action::Retry { session } => {
                    let inputs = model_of(sessions, settings, &session).zip(retry_inputs(sessions, skills_dir, &session));
                    let Some((model, (dir, role_prompt))) = inputs else {
                        self.not_retried(sessions, flows, &session, crate::t!("board.retry.unknown").to_owned());
                        continue;
                    };
                    sessions.resumes.prompted(&session);
                    // One whose first prompt was refused gets its role prompt, not "Continue".
                    let unprompted = sessions.saved.flows.iter().any(|f| f.unprompted.contains(&session));
                    // An implementer or fix waiting on uncommitted changes is told what it left, read now.
                    let leftovers = names_leftovers(sessions, flows, &session);
                    let id = session.clone();
                    let started = self.try_call("devflow-retry", move |client, out| {
                        let old = session.clone();
                        let first = role_prompt();
                        let left = if leftovers { crate::flow::worktrees::leftovers(&dir).unwrap_or_default() } else { Vec::new() };
                        let again = if unprompted {
                            first.clone()
                        } else if !left.is_empty() {
                            prompt::leftovers_prompt(&left)
                        } else {
                            prompt::CONTINUE.to_owned()
                        };
                        let result = control::retry_with(client, &session, &model, &dir, &first, &again, |new| {
                            out.send(Msg::Replaced { old, new: new.to_owned() });
                        });
                        out.send(Msg::Retried { session, error: result.err().map(|e| e.to_string()) });
                        Ok(())
                    });
                    if let Err(why) = started {
                        self.not_retried(sessions, flows, &id, why);
                    }
                }
            }
        }
    }
}

/// The model of `session`'s role, from the settings now (D26: a changed model takes effect).
fn model_of(sessions: &Sessions, settings: &Settings, session: &str) -> Option<String> {
    let role: Role = sessions.list.get(session)?.role;
    Some(settings.models.get(role).to_owned())
}

/// Whether a Retry of `session` names the files its worktree left
/// ([`retry_names_leftovers`](crate::flow::board::retry_names_leftovers)):
/// a fix's Retry marked its ticket running already, keeping on its board what it was.
fn names_leftovers(sessions: &Sessions, flows: &Flows, session: &str) -> bool {
    let before = flows.boards.values().find_map(|b| b.retried.get(session)).map(|(_, before)| before);
    sessions.saved.flows.iter().any(|f| crate::flow::board::retry_names_leftovers(f, session, before))
}

/// The role prompt a Retry gives a new session, made on the worker (an implementer's reads the
/// flow's `issues/` for its ticket file).
pub type RolePrompt = Box<dyn FnOnce() -> String + Send>;

/// A retried session's folder and role prompt, from `flows.json`. A ticket's implementer and
/// merger get S10's prompts, on the same branch and in the same worktree (D26); the others their
/// role prompt.
pub fn retry_inputs(sessions: &Sessions, skills_dir: &Path, session: &str) -> Option<(PathBuf, RolePrompt)> {
    sessions.saved.flows.iter().find_map(|flow| {
        let record = flow.sessions.iter().find(|r| r.id == session)?;
        let flow_dir = flow.project.join(".scratch").join(&flow.slug);
        // Review, retro, the bug route and a fix rebuild their own prompts (S11).
        if let Some(prompt) = review::retry_prompt(flow, record, skills_dir) {
            return Some((record.dir.clone(), prompt));
        }
        let item = record.ticket.as_deref().and_then(crate::flow::board::Item::parse);
        let (role, slug, kind, skills, project) = (record.role, flow.slug.clone(), flow.kind, skills_dir.to_owned(), flow.project.clone());
        let integration = flow.integration_branch.clone().unwrap_or_else(|| format!("devflow/{slug}/integration"));
        let prompt: RolePrompt = match (role, item) {
            (Role::Merger, Some(item)) | (Role::Implementer, Some(item @ crate::flow::board::Item::Ticket(_))) => Box::new(move || {
                let agents = crate::config::agents_dir(&skills);
                let names = prompt::Build { skills_dir: &skills, agents_dir: &agents, flow_dir: &flow_dir, slug: &slug, integration: &integration };
                let branch = crate::flows::build::branch_of(&slug, &item.id());
                // Only a merger reaches here with a fix (see the match).
                let (Role::Implementer, crate::flow::board::Item::Ticket(n)) = (role, item) else {
                    return prompt::merger_prompt(&names, &branch);
                };
                let tickets = crate::flow::tickets::Tickets::read(&flow_dir.join("issues"));
                let file = tickets.get(n).map(|t| flow_dir.join("issues").join(&t.file)).unwrap_or_else(|| flow_dir.join("issues"));
                prompt::implementer_prompt(&names, &file, &branch, &crate::flow::worktrees::planning_docs(&project, &integration))
            }),
            _ => Box::new(move || prompt::role_prompt_for(role, &skills, &flow_dir, &slug, kind)),
        };
        Some((record.dir.clone(), prompt))
    })
}

/// The INGEST drain's part for the sessions: what the workers sent, then the view's actions.
/// Whether anything the view shows changed.
pub fn drain(link: &mut Link, sessions: &mut Sessions, terminals: &mut Terminals, flows: &mut Flows, settings: &Settings, skills_dir: &Path) -> bool {
    let mut changed = false;
    if !link.builds.is_empty() {
        changed = true;
        if link.restored_builds(sessions, flows, settings, skills_dir) {
            link.save(sessions);
        }
    }
    if !link.reviews.is_empty() {
        changed = true;
        if link.restored_reviews(sessions, flows, settings, skills_dir) {
            link.save(sessions);
        }
    }
    if !link.unfired.is_empty() {
        changed = true;
        let states = std::mem::take(&mut link.unfired);
        if link.handoffs(sessions, flows, states, settings, skills_dir) {
            link.save(sessions);
        }
    }
    for msg in link.inbox.drain() {
        changed = true;
        match msg {
            Msg::Event(event) if event.kind == "server.connected" => {
                if link.connected_once {
                    let roots = control::roots(&sessions.tracker);
                    let since = link.last_heard_ms.saturating_sub(SLACK_MS);
                    link.call("devflow-resync", move |client, out| {
                        out.send(Msg::Resynced(control::snapshots(client, &roots, since)?));
                        Ok(())
                    });
                }
                link.connected_once = true;
                link.last_heard_ms = now_ms();
            }
            Msg::Event(event) => link.event(&event, sessions, flows, settings, skills_dir),
            Msg::Messages { session, messages } => {
                if let Some(ui) = sessions.list.get_mut(&session) {
                    ui.set_messages(&messages);
                }
            }
            Msg::Resynced(snapshots) => {
                let changes = sessions.resynced(snapshots);
                link.changes(changes, sessions, flows, settings, skills_dir);
            }
            Msg::Replaced { old, new } => {
                sessions.replace(&old, &new);
                link.save(sessions);
                link.fetch(new);
            }
            Msg::Retried { session, error } => {
                if link.retried(sessions, flows, &session, error) {
                    link.save(sessions);
                }
            }
            Msg::Refused { session, form, message } => {
                sleipnir_shell::log::warn(format_args!("opencode refused form {form}: {message}"));
                sessions.form_refused(&session, &form, &message);
            }
            Msg::Terminal(opened) => {
                let Opened { source, pty, kind, session } = opened;
                let terminal = sleipnir_terminal::Terminal::new(source, START.0, START.1, link.waker.clone());
                terminals.add(Term::new(kind, &session, Some(pty), terminal));
            }
            Msg::TerminalFailed(why) => terminals.failed(why),
            Msg::Flow(msg) => {
                // A hand-off's reading applies only if it still holds (S5, S7).
                let Some(msg) = link.handed_off(sessions, flows, msg, settings, skills_dir) else { continue };
                // S7's planning hand-off approved a bug route: Diagnose starts (S11).
                let diagnose = review::diagnose_next(&msg);
                let mut save = flow_apply::apply(sessions, flows, msg);
                if let Some(key) = diagnose {
                    save |= link.start_role(sessions, flows, &key, Role::Diagnose, settings, skills_dir);
                }
                if save {
                    link.save(sessions);
                }
            }
            Msg::Review(msg) => {
                if link.review_msg(sessions, flows, msg, settings, skills_dir) {
                    link.save(sessions);
                }
            }
            Msg::Build(msg) => {
                if link.build_msg(sessions, flows, msg, settings, skills_dir) {
                    link.save(sessions);
                }
            }
            Msg::Failed(e) => sleipnir_shell::log::warn(format_args!("opencode: {e}")),
        }
    }
    changed |= link.watched(flows);
    if !flows.actions.is_empty() {
        changed = true;
        if link.flow_actions(sessions, flows, settings, skills_dir) {
            link.save(sessions);
        }
    }
    link.watch(flows);
    if !sessions.actions.is_empty() {
        changed = true;
        link.actions(sessions, terminals, flows, settings, skills_dir);
    }
    if !terminals.removals.is_empty() {
        changed = true;
        link.remove_ptys(terminals);
    }
    changed |= terminals.poll();
    changed
}
