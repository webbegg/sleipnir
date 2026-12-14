//! The live side of the flows (S7): making a flow and starting its research, resuming one,
//! the hand-offs from research to planning and from planning to what is next, and the watch on
//! the open flow's `FLOW.md`. Every server call and every read of the disk runs on a worker.
//!
//! The worker functions ([`create`], [`resume`], [`hand_to_planning`]) take the [`Client`] and a
//! `send` for what the UI thread should apply ([`Msg`]), so a test drives them against a fake
//! server; [`after_idle`] only reads the files and returns what it decided, which the UI thread
//! checks still holds before planning starts. A session is announced to the UI thread (`Started`) before it is prompted, so the
//! events of its run find it, as a Retry's new session does.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sleipnir_shell::{Outbox, Worker};

use super::build::BoardAction;
use super::{Link, Msg as Live};
use crate::client::Client;
use crate::config::{Role, Settings};
use crate::flow::handoff::{self, Entry};
use crate::flow::new::{self, BaseError, flow_dir};
use crate::flow::tickets;
use crate::flow::triage::{self, Kind, Next};
use crate::flow::{store, watch};
use crate::flows::apply::{Field, HandedOff, Handoff, How, Msg, Opened, Started, apply, handoff as gate};
use crate::flows::build::ticket_handoff;
use crate::flows::review;
use crate::flows::{Action, Flows, Key, Request, Screen, flow_of};
use crate::session::saved::{Phase, SessionRecord};
use crate::session::{RunState, Sessions, prompt};
use crate::t;

/// What the workers need of the settings: the skills folder and the role models, read when the
/// work starts so a changed model takes effect (D26).
#[derive(Clone, Debug)]
pub struct Plan {
    pub skills_dir: PathBuf,
    pub research_model: String,
    pub planning_model: String,
}

impl Plan {
    pub fn new(settings: &Settings, skills_dir: &Path) -> Plan {
        Plan {
            skills_dir: skills_dir.to_owned(),
            research_model: settings.models.get(Role::Research).to_owned(),
            planning_model: settings.models.get(Role::Planning).to_owned(),
        }
    }
}

/// The record of a flow's own session just made.
fn record(id: &str, role: Role, project: &Path) -> SessionRecord {
    SessionRecord { id: id.to_owned(), role, dir: project.to_owned(), ticket: None, state: "idle".to_owned() }
}

/// The new-flow form's Start (S7): finds the base branch, writes `.scratch/<slug>/FLOW.md`, starts
/// the research session in the project folder with the role's model, and tells the UI thread.
pub fn create(client: &Client, plan: &Plan, request: Request, send: &dyn Fn(Msg)) {
    let Request { kind, title, description, project, base } = request;
    let detected = new::base_branch(&project);
    let base = match (base, detected) {
        (_, Err(BaseError::NotARepo)) => return send(Msg::CreateFailed(Field::Project, BaseError::NotARepo.to_string())),
        (Some(base), _) => match new::check_base(&project, &base) {
            Ok(()) => base,
            Err(why) => return send(Msg::CreateFailed(Field::Base, why)),
        },
        (None, Ok(base)) => base,
        (None, Err(e)) => return send(Msg::CreateFailed(Field::Base, e.to_string())),
    };
    let created = match new::create(&project, &title, &description) {
        Ok(created) => created,
        Err(e) => return send(Msg::CreateFailed(Field::Form, t!("new.error.write", path = project.display(), error = e))),
    };
    let key = (project.clone(), created.slug.clone());
    let prompt = prompt::role_prompt_for(Role::Research, &plan.skills_dir, &created.dir, &created.slug, Some(kind));
    let session = match client.create_session(&project) {
        Ok(id) => id,
        // The folder just made goes again, unless something else is in it now: a retried Start
        // takes the same slug.
        Err(e) if new::discard(&created) => return send(Msg::CreateFailed(Field::Form, t!("new.error.session", error = e))),
        Err(e) => return send(Msg::CreateFailed(Field::Form, t!("new.error.session_kept", slug = created.slug, error = e))),
    };
    let doc = std::fs::read_to_string(created.dir.join("FLOW.md")).ok();
    send(Msg::Started(Started {
        key: key.clone(),
        kind: Some(kind),
        base_branch: base,
        phase: Phase::Research,
        session: record(&session, Role::Research, &project),
        doc,
        focus: true,
    }));
    if let Err(e) = client.prompt(&session, &plan.research_model, &prompt) {
        send(Msg::Decided { key, session, next: Next::Waiting(e.to_string()), doc: None });
    }
}

/// A planning session to start for a flow.
struct Planning {
    key: Key,
    kind: Option<Kind>,
    /// The flow's base branch, for a record that does not exist yet.
    base: String,
    /// `FLOW.md`'s text as read.
    doc: Option<String>,
    /// The user asked for it: show the flow.
    focus: bool,
}

/// Starts the planning session of a flow in its project folder: its first prompt runs
/// feature-flow `resume <slug>` on the `FLOW.md` devflow wrote. `Err` is why no session started.
fn start_planning(client: &Client, plan: &Plan, planning: Planning, send: &dyn Fn(Msg)) -> Result<(), String> {
    let Planning { key, kind, base, doc, focus } = planning;
    let prompt = prompt::role_prompt_for(Role::Planning, &plan.skills_dir, &flow_dir(&key.0, &key.1), &key.1, kind);
    let session = client.create_session(&key.0).map_err(|e| e.to_string())?;
    let record = record(&session, Role::Planning, &key.0);
    send(Msg::Started(Started { key: key.clone(), kind, base_branch: base, phase: Phase::Planning, session: record, doc, focus }));
    if let Err(e) = client.prompt(&session, &plan.planning_model, &prompt) {
        send(Msg::Decided { key, session, next: Next::Waiting(e.to_string()), doc: None });
    }
    Ok(())
}

/// Resume (S7) on a flow devflow does not know: reads its `FLOW.md` and goes by
/// [`triage::resume`]. A planning session is started to run feature-flow `resume <slug>`; the
/// board, Diagnose and a read-only flow open without a session.
///
/// The base branch is found as the new-flow form finds it; with none (no origin HEAD and a
/// detached HEAD, or not a repo), Resume refuses with the form's reason rather than record the
/// flow with an empty base, which Build and its base check could not use.
///
/// A panic in it is a Resume that failed, said so, so the flow's Resume is not left running for
/// good (the worker has no other guard).
pub fn resume(client: &Client, plan: &Plan, key: Key, send: &dyn Fn(Msg)) {
    let slug = key.1.clone();
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| resume_unguarded(client, plan, key.clone(), send)));
    if ran.is_err() {
        send(Msg::ResumeFailed(key, t!("flows.error.resume_stopped", slug = slug)));
    }
}

fn resume_unguarded(client: &Client, plan: &Plan, key: Key, send: &dyn Fn(Msg)) {
    let path = flow_dir(&key.0, &key.1).join("FLOW.md");
    let read = match store::read(&path) {
        Ok(read) => read,
        Err(e) => return send(Msg::ResumeFailed(key, t!("flows.error.read", path = path.display(), error = e))),
    };
    let doc = Some(read.doc.to_text());
    let base = match new::base_branch(&key.0) {
        Ok(base) => base,
        Err(e) => return send(Msg::ResumeFailed(key.clone(), t!("flows.error.base", slug = key.1, error = e))),
    };
    let next = triage::resume(&read.doc, new::has_devflow_refs(&key.0, &key.1));
    match next {
        Next::Planning => {
            let planning = Planning { key: key.clone(), kind: None, base, doc, focus: true };
            if let Err(why) = start_planning(client, plan, planning, send) {
                send(Msg::ResumeFailed(key.clone(), t!("flows.error.session", slug = key.1, error = why)));
            }
        }
        other => send(Msg::Opened(Opened { key, next: other, base_branch: base, doc })),
    }
}

/// A hand-off on a session that went Idle (S5): reads the files now and decides, nothing more.
/// The UI thread checks that the reading still holds (`Link::handed_off`) before anything starts.
pub fn after_idle(handoff: &Handoff, session: &str) -> HandedOff {
    let decision = handoff::decide(&handoff.key.0, &handoff.key.1, handoff.role);
    HandedOff { key: handoff.key.clone(), session: session.to_owned(), kind: handoff.kind, next: decision.next, doc: decision.doc }
}

/// Research's hand-off to planning, once the UI thread found it still holds: starts the planning
/// session from base branch `base`; if it cannot, the flow waits on its research session.
pub fn hand_to_planning(client: &Client, plan: &Plan, handed: HandedOff, base: &str, send: &dyn Fn(Msg)) {
    let HandedOff { key, session, kind, doc, .. } = handed;
    let planning = Planning { key: key.clone(), kind, base: base.to_owned(), doc: doc.clone(), focus: false };
    if let Err(why) = start_planning(client, plan, planning, send) {
        send(Msg::Decided { key, session, next: Next::Waiting(why), doc });
    }
}

/// The open flow's `FLOW.md` watch.
pub struct Watch {
    key: Key,
    stop: Arc<AtomicBool>,
}

impl Link {
    /// Carries out what the flows asked, each on a worker. Whether `flows.json` changed.
    pub(super) fn flow_actions(&self, sessions: &mut Sessions, flows: &mut Flows, settings: &Settings, skills_dir: &Path) -> bool {
        let plan = Plan::new(settings, skills_dir);
        let mut saved = false;
        for action in std::mem::take(&mut flows.actions) {
            let board = match action {
                Action::StartBuild(key) => BoardAction::StartBuild(key),
                // After Build (S11), "Use new base" re-records the sha and goes on from where the
                // flow stands.
                Action::UseNewBase(key) if flow_of(&sessions.saved, &key).is_some_and(|f| review::phase_role(f.phase).is_some()) => {
                    saved |= self.review_action(sessions, flows, Action::UseNewBase(key), settings, skills_dir);
                    continue;
                }
                Action::UseNewBase(key) => BoardAction::UseNewBase(key),
                action @ (Action::SendToFix(_) | Action::RunRetro(_) | Action::RetryFlow(_)) => {
                    saved |= self.review_action(sessions, flows, action, settings, skills_dir);
                    continue;
                }
                Action::RetryTicket(key, ticket) => match self.retry_fix_without_session(sessions, flows, &key, &ticket, settings, skills_dir) {
                    Some(changed) => {
                        saved |= changed;
                        continue;
                    }
                    None => BoardAction::RetryTicket(key, ticket),
                },
                Action::CloseFix(key, ticket) => {
                    saved |= self.close_fix(sessions, flows, &key, &ticket);
                    continue;
                }
                Action::CleanUp(key) => BoardAction::CleanUp(key),
                Action::Resolve(key, ticket) => BoardAction::Resolve(key, ticket),
                other => {
                    self.flow_action(flows, &plan, other);
                    continue;
                }
            };
            saved |= self.board_action(sessions, flows, board, settings, skills_dir);
        }
        saved
    }

    /// Carries out one of the flows' own actions (S7) on a worker.
    fn flow_action(&self, flows: &mut Flows, plan: &Plan, action: Action) {
        match action {
            Action::Create(request) => {
                let plan = plan.clone();
                let started = self.try_call("devflow-new-flow", move |client, out| {
                    create(client, &plan, request, &|m| {
                        out.send(Live::Flow(m));
                    });
                    Ok(())
                });
                if let Err(why) = started {
                    flows.form.failed(Field::Form, why);
                }
            }
            // One Resume worker per flow at a time: a second would start a second planning session.
            Action::Resume(key) if flows.resume_running.contains(&key) => {}
            Action::Resume(key) => {
                flows.resume_running.insert(key.clone());
                let plan = plan.clone();
                let worker_key = key.clone();
                let started = self.try_call("devflow-resume-flow", move |client, out| {
                    resume(client, &plan, worker_key, &|m| {
                        out.send(Live::Flow(m));
                    });
                    Ok(())
                });
                if let Err(why) = started {
                    flows.resuming.remove(&key);
                    flows.resume_running.remove(&key);
                    flows.error = Some(why);
                }
            }
            Action::Find(project) => self.scan(vec![project]),
            Action::StartBuild(_)
            | Action::UseNewBase(_)
            | Action::CleanUp(_)
            | Action::Resolve(..)
            | Action::RetryTicket(..)
            | Action::CloseFix(..)
            | Action::SendToFix(_)
            | Action::RunRetro(_)
            | Action::RetryFlow(_) => {}
        }
    }

    /// Looks for flows in `projects`, on a worker.
    pub(super) fn scan(&self, projects: Vec<PathBuf>) {
        if projects.is_empty() {
            return;
        }
        let worker = Worker::spawn("devflow-scan-flows", self.inbox.outbox(), move |out: Outbox<Live>| {
            for project in projects {
                let entries: Vec<Entry> = handoff::scan(&project);
                out.send(Live::Flow(Msg::Scanned { project, entries }));
            }
        });
        if let Err(e) = worker {
            sleipnir_shell::log::warn(format_args!("couldn't scan for flows: {e}"));
        }
    }

    /// The hand-offs the run states that just changed call for (S5, S7). A failure or an
    /// interruption is decided now; an Idle session's files are read on a worker. Returns whether
    /// `flows.json` changed.
    pub fn handoffs(
        &self,
        sessions: &mut Sessions,
        flows: &mut Flows,
        states: Vec<(String, RunState)>,
        settings: &Settings,
        skills_dir: &Path,
    ) -> bool {
        let mut saved = false;
        for (session, state) in states {
            if !matches!(state, RunState::Idle) {
                review::ran_again(flows, &session);
                // What a hand-off read of its last Idle no longer holds.
                flows.taken.remove(&session);
            }
            // A ticket session's hand-off (S10), a diagnose, code-review or retro session's (S11);
            // a flow's research and planning go on below.
            if let Some(ticket) = ticket_handoff(&sessions.saved, &session, &state) {
                saved |= self.ticket_handoff(sessions, flows, ticket, settings, skills_dir);
                continue;
            }
            if let Some(handoff) = review::flow_handoff(&sessions.saved, &session, &state) {
                saved |= self.review_handoff(sessions, flows, handoff, settings, skills_dir);
                continue;
            }
            let Some(handoff) = gate(&sessions.saved, &session, &state) else { continue };
            match handoff.how.clone() {
                How::Now(next) => {
                    let msg = Msg::Decided { key: handoff.key.clone(), session, next, doc: None };
                    saved |= apply(sessions, flows, msg);
                }
                How::Read => {
                    // Once per run: a second Idle of it (a resync) is not read again.
                    if !flows.taken.insert(session.clone()) {
                        continue;
                    }
                    let (key, id) = (handoff.key.clone(), session.clone());
                    let started = self.try_call("devflow-handoff", move |_, out| {
                        out.send(Live::Flow(Msg::HandedOff(after_idle(&handoff, &session))));
                        Ok(())
                    });
                    // A hand-off that cannot run is not dropped: the flow waits with why, and Retry.
                    if let Err(why) = started {
                        flows.taken.remove(&id);
                        saved |= apply(sessions, flows, Msg::Decided { key, session: id, next: Next::Waiting(why), doc: None });
                    }
                }
            }
        }
        saved
    }

    /// Checks a hand-off's reading on the UI thread (S5, S7), passing any other message through:
    /// it holds only while its session has not run again since that Idle (still taken), is still
    /// the flow's current one, and the flow runs in that session's phase (a steer meanwhile, or a
    /// flow that moved on, and it is dropped). Then research's Planning starts the planning
    /// session on a worker, and anything else comes back as the [`Msg::Decided`] to apply.
    pub(super) fn handed_off(&self, sessions: &Sessions, flows: &Flows, msg: Msg, settings: &Settings, skills_dir: &Path) -> Option<Msg> {
        let Msg::HandedOff(handed) = msg else { return Some(msg) };
        let holds =
            flows.taken.contains(&handed.session) && gate(&sessions.saved, &handed.session, &RunState::Idle).is_some_and(|h| h.key == handed.key);
        if !holds {
            return None;
        }
        if handed.next != Next::Planning {
            let HandedOff { key, session, next, doc, .. } = handed;
            return Some(Msg::Decided { key, session, next, doc });
        }
        let base = flow_of(&sessions.saved, &handed.key).map(|f| f.base_branch.clone()).unwrap_or_default();
        let plan = Plan::new(settings, skills_dir);
        let (key, id) = (handed.key.clone(), handed.session.clone());
        let started = self.try_call("devflow-planning", move |client, out| {
            hand_to_planning(client, &plan, handed, &base, &|m| {
                out.send(Live::Flow(m));
            });
            Ok(())
        });
        // A planning session that cannot start is not dropped: the flow waits with why, and Retry.
        started.err().map(|why| Msg::Decided { key, session: id, next: Next::Waiting(why), doc: None })
    }

    /// Watches the open flow's files (S6): every second a worker compares a hash of their bytes,
    /// and a changed `FLOW.md` is read again into `flows.docs`, a changed spec or ticket file the
    /// flow's plan into `flows.plans` (S9). Starts the watch when a flow opens, ends it when
    /// another opens or none does.
    pub(super) fn watch(&mut self, flows: &mut Flows) {
        let want = match &flows.screen {
            Screen::Flow(key) => Some(key.clone()),
            _ => None,
        };
        if self.watching.as_ref().map(|w| &w.key) == want.as_ref() {
            return;
        }
        if let Some(old) = self.watching.take() {
            old.stop.store(true, Ordering::SeqCst);
        }
        let Some(key) = want else { return };
        let dir = flow_dir(&key.0, &key.1);
        if let Ok(read) = store::read(&dir.join("FLOW.md")) {
            flows.docs.insert(key.clone(), read.doc);
        }
        flows.plans.insert(key.clone(), tickets::Plan::read(&dir));
        let stop = Arc::new(AtomicBool::new(false));
        match watch::spawn(watch::Poller::start(&dir), watch::EVERY, stop.clone(), self.files.outbox()) {
            Ok(_) => self.watching = Some(Watch { key, stop }),
            Err(e) => sleipnir_shell::log::warn(format_args!("couldn't watch {}: {e}", dir.display())),
        }
    }

    /// Takes what the watch saw: the open flow's `FLOW.md`, read again if it changed, and its plan
    /// if `spec.md` or a file in `issues/` changed. Whether the view changed.
    pub(super) fn watched(&mut self, flows: &mut Flows) -> bool {
        let Some(key) = self.watching.as_ref().map(|w| w.key.clone()) else {
            self.files.drain();
            return false;
        };
        let dir = flow_dir(&key.0, &key.1);
        let mut changed = false;
        for batch in self.files.drain() {
            if batch.iter().any(|p| p.file_name().is_some_and(|n| n == "FLOW.md"))
                && let Ok(read) = store::read(&dir.join("FLOW.md"))
            {
                flows.docs.insert(key.clone(), read.doc);
                changed = true;
            }
            if batch.iter().any(|p| is_plan_file(&dir, p)) {
                flows.plans.insert(key.clone(), tickets::Plan::read(&dir));
                changed = true;
            }
        }
        changed
    }

    /// Ends the watch (the app closes).
    pub(super) fn unwatch(&mut self) {
        if let Some(old) = self.watching.take() {
            old.stop.store(true, Ordering::SeqCst);
        }
    }
}

/// Whether `path` is part of the plan of the flow in `dir`: its `spec.md`, or a file in its
/// `issues/`.
fn is_plan_file(dir: &Path, path: &Path) -> bool {
    path == dir.join("spec.md") || path.parent() == Some(dir.join("issues").as_path())
}
