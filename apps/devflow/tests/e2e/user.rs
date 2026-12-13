//! The scripted user: it does what a person at the window would, through the same state the
//! buttons change. It opens a session before acting on it (as the session view would show it),
//! answers its permission requests and forms through [`Sessions`]' own `reply_first`,
//! `submit_form` and `dismiss_form`, nudges a planning session that stopped early (twice at
//! most), and on the board resolves conflicts, retries a failed ticket once and cleans up once.
//! A fix round waiting on "no commits" again after its Retry gets Close round (a finding).
//!
//! - Permissions: Allow once for `external_directory` and `read` when every path is in the run's
//!   folder or the skills or agents folder, and for `edit` when every path is in the run's repo
//!   or devflow's data folder (its worktrees); a path with `..` or `.` in it never is. Every
//!   other request is rejected, and each rejection (a `git push` above all) is a finding.
//! - Forms: each question gets the option that says approve, yes, accept or proceed, else the
//!   recommended one, else the first; a typed question gets [`TYPED`]. A form the dock cannot show
//!   is dismissed (a finding); a refused reply is answered once more, then the run stops.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rune::Runtime;
use sleipnir_chat::dock::question::{Action as Key_, Question};
use sleipnir_devflow::client::PermissionReply;
use sleipnir_devflow::config;
use sleipnir_devflow::flow::{board, review, triage};
use sleipnir_devflow::flows::{self, Action, Key, flow_of};
use sleipnir_devflow::session::hub::Action as SessionAction;
use sleipnir_devflow::session::saved::{Phase, TicketState};
use sleipnir_devflow::session::transcript::Entry;
use sleipnir_devflow::session::{Request, Sessions};
use sleipnir_devflow::{STATE, State};
use sleipnir_shell::App;

use super::report::{Log, short};

/// What a typed question is answered.
pub const TYPED: &str = "Use your recommendation; keep it minimal.";

/// The steer a planning session that stopped before Tickets gets.
pub const NUDGE: &str = "Approved. Continue feature-flow with your recommended answers until Tickets is done.";

/// How many nudges the run gives in all.
const NUDGES: u32 = 2;

/// Devflow's state in `rt`.
pub fn state(rt: &Runtime<App>) -> &State {
    rt.state.kernel.slots.get(&STATE)
}

/// Changes Devflow's state in `rt`, as a button's callback does.
pub fn with<R>(rt: &mut Runtime<App>, f: impl FnOnce(&mut State) -> R) -> R {
    let mut out = None;
    rt.update(|s, _| out = Some(f(s.kernel.slots.get_mut(&STATE))));
    out.unwrap()
}

/// Pushes a flow action, as the flow view's buttons do, and says so on the timeline.
pub fn click(rt: &mut Runtime<App>, log: &mut Log, action: Action) {
    log.line(format!("click: {action:?}"));
    with(rt, |st| st.flows.actions.push(action));
}

/// A ticket the user acted on, and whether it was seen working again since.
#[derive(Default)]
struct Acted {
    seen_again: bool,
}

/// Where the one cleanup stands.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Cleanup {
    #[default]
    NotYet,
    Pressed,
    Running,
    Checked,
}

/// The scripted user.
pub struct User {
    /// The folders `read` and `external_directory` may touch: the run's folder first, then the
    /// skills and agents folders.
    readable: Vec<PathBuf>,
    /// The folders `edit` may touch: the run's repo and devflow's data folder.
    editable: Vec<PathBuf>,
    /// The run's flow, once made.
    pub key: Option<Key>,
    /// Why the run must stop, when the user gives up.
    pub stop: Option<String>,
    /// The board's clicks are on (Build, and the fix round).
    pub on_board: bool,
    steers: u32,
    /// A nudge was sent and its run has not cleared the wait yet.
    nudged: bool,
    /// How many times each form was answered.
    tries: BTreeMap<String, u32>,
    /// The forms whose last Submit sent nothing (a check here refused the answers, not the server).
    unsent: BTreeSet<String>,
    retried: BTreeMap<String, Acted>,
    resolved: BTreeMap<String, Acted>,
    /// The fix rounds Close round was pressed on.
    closed: BTreeSet<String>,
    new_base: bool,
    cleanup: Cleanup,
    /// The permission requests already answered (a claim is cleared when the server answers).
    replied: BTreeSet<String>,
}

impl User {
    /// A user whose permissions may read `root` (canonical) and the skills folder (with its agents
    /// folder), and edit `root/repo` and `root/data`.
    pub fn new(root: &Path, skills: &Path) -> User {
        let skills = skills.canonicalize().unwrap_or_else(|_| skills.to_owned());
        let agents = config::agents_dir(&skills);
        User {
            readable: vec![root.to_owned(), skills, agents],
            editable: vec![root.join("repo"), root.join("data")],
            key: None,
            stop: None,
            on_board: false,
            steers: 0,
            nudged: false,
            tries: BTreeMap::new(),
            unsent: BTreeSet::new(),
            retried: BTreeMap::new(),
            resolved: BTreeMap::new(),
            closed: BTreeSet::new(),
            new_base: false,
            cleanup: Cleanup::default(),
            replied: BTreeSet::new(),
        }
    }

    /// How many nudges were sent.
    pub fn nudges(&self) -> u32 {
        self.steers
    }

    /// One look at the window, and what a person would click.
    pub fn step(&mut self, rt: &mut Runtime<App>, log: &mut Log) {
        self.permissions(rt, log);
        self.forms(rt, log);
        self.nudge(rt, log);
        if self.on_board {
            self.board(rt, log);
        }
    }

    // --- permissions ---

    fn permissions(&mut self, rt: &mut Runtime<App>, log: &mut Log) {
        let pending: Vec<(String, String, Request)> = state(rt)
            .sessions
            .list
            .values()
            .filter(|ui| !ui.claimed)
            .filter_map(|ui| ui.requests.first().map(|r| (ui.id.clone(), ui.label.clone(), r.clone())))
            .filter(|(_, _, r)| !self.replied.contains(&r.id))
            .collect();
        for (id, label, request) in pending {
            let (reply, why) = self.decide(&request);
            log.line(format!("permission on {label}: {} {:?} → {reply:?}", request.action, request.resources));
            if let Some(why) = why {
                log.finding("permission", why);
            }
            self.replied.insert(request.id.clone());
            let sent = with(rt, |st| {
                st.sessions.open = Some(id);
                st.sessions.reply_first(reply)
            });
            if !sent {
                log.finding("driver", format!("reply_first queued nothing for request {}", request.id));
            }
        }
    }

    fn decide(&self, r: &Request) -> (PermissionReply, Option<String>) {
        let what = format!("{} {:?} (session {})", r.action, r.resources, r.session);
        match r.action.as_str() {
            "shell" | "bash" => {
                let push = r.resources.iter().any(|c| c.contains("git") && c.contains("push"));
                let why = if push { "an agent tried `git push`" } else { "an agent asked to run a command the config does not ask about" };
                (PermissionReply::Reject, Some(format!("{why}: {what}")))
            }
            "external_directory" | "read" | "edit" if !r.resources.is_empty() && r.resources.iter().all(|p| self.allows(&r.action, p)) => {
                // The config allows the skills and agents folders and `*/.scratch/*` outright.
                let outside = |p: &String| normal(p).is_some_and(|p| !p.starts_with(&self.readable[0]));
                let preallowed = r.action == "external_directory" && r.resources.iter().all(outside);
                let note = preallowed.then(|| format!("asked for a folder the serve config allows outright: {what}"));
                (PermissionReply::Once, note)
            }
            _ => (PermissionReply::Reject, Some(format!("rejected a request outside the run's folders: {what}"))),
        }
    }

    /// Whether `action` may touch `path`: an `edit` only in [`User::editable`], the rest in
    /// [`User::readable`].
    fn allows(&self, action: &str, path: &str) -> bool {
        let dirs = if action == "edit" { &self.editable } else { &self.readable };
        normal(path).is_some_and(|path| path.is_absolute() && dirs.iter().any(|dir| path.starts_with(dir)))
    }

    // --- forms ---

    fn forms(&mut self, rt: &mut Runtime<App>, log: &mut Log) {
        let st = state(rt);
        let route = self.key.as_ref().and_then(|k| st.flows.docs.get(k)).is_some_and(triage::is_route_approval);
        let open: Vec<OpenForm> = st
            .sessions
            .list
            .values()
            .filter_map(|ui| {
                let round = ui.forms.first().filter(|r| !r.sent)?;
                Some(OpenForm {
                    id: ui.id.clone(),
                    label: ui.label.clone(),
                    form: round.id.clone(),
                    questions: round.questions.clone(),
                    card: round.card().map(str::to_owned),
                })
            })
            .collect();
        for OpenForm { id, label, form, questions, card } in open {
            let tries = self.tries.entry(form.clone()).or_default();
            *tries += 1;
            let tries = *tries;
            let kind = if route { "route approval" } else { "grill/quiz" };
            if let Some(field) = card {
                log.finding("form", format!("the dock cannot show form {form} on {label} (field {field}); dismissed"));
                dismiss(rt, &id);
                continue;
            }
            let who = if self.unsent.contains(&form) { "a check in devflow" } else { "the server" };
            if tries > 2 {
                log.finding("form", format!("{who} refused form {form} on {label} twice; dismissed"));
                dismiss(rt, &id);
                self.stop = Some(format!("a form on {label} was refused twice"));
                continue;
            }
            if tries == 2 {
                let hints: Vec<&str> = questions.iter().filter_map(|q| q.hint.as_deref()).collect();
                log.finding("form", format!("{who} refused the answer to form {form} on {label}: {hints:?}"));
            }
            let picks: Vec<Option<usize>> = questions.iter().map(pick).collect();
            log.line(format!("form {form} on {label} ({kind}), {} question(s):", questions.len()));
            for (q, p) in questions.iter().zip(&picks) {
                let options: Vec<&str> = q.options.iter().map(|c| c.label.as_str()).collect();
                let answer = p.and_then(|i| q.options.get(i)).map_or(TYPED, |c| c.label.as_str());
                log.line(format!("  Q: {} {options:?} → {answer}", short(&q.prompt, 300)));
            }
            let sent = with(rt, |st| {
                st.sessions.open = Some(id.clone());
                if let Some(round) = st.sessions.list.get_mut(&id).and_then(|ui| ui.forms.first_mut()) {
                    let qs = round.questions.clone();
                    for (q, p) in picks.iter().enumerate() {
                        round.answers.apply(&qs, Key_::Go(q));
                        match p {
                            Some(i) => round.answers.apply(&qs, Key_::Pick(*i)),
                            None => round.answers.apply(&qs, Key_::Type(TYPED.to_owned())),
                        };
                    }
                }
                st.sessions.submit_form()
            });
            if sent {
                self.unsent.remove(&form);
            } else {
                log.finding("form", format!("Submit sent nothing for form {form} on {label} (a check refused the answers)"));
                self.unsent.insert(form);
            }
        }
    }

    // --- nudges ---

    fn nudge(&mut self, rt: &mut Runtime<App>, log: &mut Log) {
        let Some(key) = self.key.clone() else { return };
        let st = state(rt);
        let Some(flow) = flow_of(&st.sessions.saved, &key) else { return };
        if flow.waiting.is_none() {
            self.nudged = false;
        }
        if self.nudged || flow.phase != Phase::Planning || flow.waiting.as_deref() != Some(triage::PLANNING_STOPPED) {
            return;
        }
        let Some(session) = flows::current(flow).map(|s| s.id.clone()) else { return };
        let Some(ui) = st.sessions.list.get(&session) else { return };
        if ui.state.is_active() || !ui.forms.is_empty() || !ui.requests.is_empty() {
            return;
        }
        if self.steers >= NUDGES {
            self.stop = Some(format!("planning stopped before Tickets after {} nudge(s)", self.steers));
            return;
        }
        let said = last_reply(&st.sessions, &session);
        self.steers += 1;
        self.nudged = true;
        log.finding(
            "prompt",
            format!("planning stopped before Tickets; nudge {} of {NUDGES}. Its last words: \"{}\"", self.steers, short(&said, 600)),
        );
        log.line(format!("steer {}: {NUDGE}", ui.label));
        with(rt, |st| {
            st.sessions.open = Some(session.clone());
            st.sessions.actions.push(SessionAction::Steer { session, text: NUDGE.to_owned() });
        });
    }

    // --- the board ---

    fn board(&mut self, rt: &mut Runtime<App>, log: &mut Log) {
        let Some(key) = self.key.clone() else { return };
        let st = state(rt);
        let flows_list = &st.sessions.saved.flows;
        let Some(at) = flows_list.iter().position(|f| f.project == key.0 && f.slug == key.1) else { return };
        let flow = &flows_list[at];
        if flow.integration_branch.is_none() {
            return;
        }
        let mut clicks = Vec::new();
        if flow.waiting.as_deref() == Some(board::base_moved_reason()) && !self.new_base {
            self.new_base = true;
            log.finding("board", "the base branch moved during the build; pressing Use new base");
            clicks.push(Action::UseNewBase(key.clone()));
        }
        let conflict = sleipnir_devflow::t!("board.reason.conflict");
        for t in &flow.tickets {
            let stuck = matches!(t.state, TicketState::Waiting | TicketState::Failed);
            for acted in [self.retried.get_mut(&t.id), self.resolved.get_mut(&t.id)].into_iter().flatten() {
                acted.seen_again |= !stuck;
            }
            if !stuck {
                continue;
            }
            let reason = t.reason.clone().unwrap_or_default();
            if t.reason.as_deref() == Some(conflict) && !self.resolved.contains_key(&t.id) {
                if board::may_resolve(flows_list, at, &t.id).is_ok() {
                    log.line(format!("{} waits on a merge conflict: Resolve with agent", t.id));
                    self.resolved.insert(t.id.clone(), Acted::default());
                    clicks.push(Action::Resolve(key.clone(), t.id.clone()));
                }
                continue;
            }
            match self.retried.get(&t.id) {
                // A fix round with nothing to commit after its Retry: Close round, and on to retro.
                Some(acted) if acted.seen_again && review::may_close_fix(flow, &t.id).is_ok() => {
                    if self.closed.insert(t.id.clone()) {
                        log.finding("fix", format!("fix round {} is Waiting ({reason}) again after a retry; pressing Close round", t.id));
                        clicks.push(Action::CloseFix(key.clone(), t.id.clone()));
                    }
                }
                Some(acted) if acted.seen_again => {
                    self.stop = Some(format!("ticket {} is {:?} again after a retry: {reason}", t.id, t.state));
                }
                Some(_) => {}
                None => {
                    let Some(session) = board::retry_session(flow, &t.id).map(|s| s.id.clone()) else { continue };
                    if board::may_retry(flows_list, at, &session).is_ok() {
                        log.finding("ticket", format!("ticket {} is {:?} ({reason}); retrying it once", t.id, t.state));
                        self.retried.insert(t.id.clone(), Acted::default());
                        clicks.push(Action::RetryTicket(key.clone(), t.id.clone()));
                    }
                }
            }
        }
        self.clean_up(st, &key, log, &mut clicks);
        for action in clicks {
            click(rt, log, action);
        }
    }

    /// The one Clean up, once a ticket is done while the flow builds, and then the check that
    /// each done ticket's worktree is gone or kept with a reason.
    fn clean_up(&mut self, st: &State, key: &Key, log: &mut Log, clicks: &mut Vec<Action>) {
        let (Some(flow), Some(b)) = (flow_of(&st.sessions.saved, key), st.flows.boards.get(key)) else { return };
        let done: Vec<&str> = flow.tickets.iter().filter(|t| t.state == TicketState::Done && t.id.starts_with('t')).map(|t| t.id.as_str()).collect();
        match self.cleanup {
            Cleanup::NotYet if flow.phase == Phase::Build && !done.is_empty() && !b.busy => {
                self.cleanup = Cleanup::Pressed;
                clicks.push(Action::CleanUp(key.clone()));
            }
            Cleanup::Pressed if b.clean_up || b.busy => self.cleanup = Cleanup::Running,
            Cleanup::Running if !b.clean_up && !b.busy => {
                self.cleanup = Cleanup::Checked;
                log.line(format!("cleanup done; kept: {:?}", b.kept));
                for id in done {
                    let dirs = flow.sessions.iter().filter(|s| s.ticket.as_deref() == Some(id) && s.dir != flow.project).map(|s| &s.dir);
                    for dir in dirs.filter(|d| d.exists()) {
                        if !b.kept.iter().any(|k| k.what == id) {
                            log.finding(
                                "cleanup",
                                format!("{id} is done and cleaned up, but its worktree {} is still there and not listed as kept", dir.display()),
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// A session's open form, as the dock shows it.
struct OpenForm {
    id: String,
    label: String,
    form: String,
    questions: Vec<Question>,
    card: Option<String>,
}

/// Dismisses the open form of session `id`.
fn dismiss(rt: &mut Runtime<App>, id: &str) {
    with(rt, |st| {
        st.sessions.open = Some(id.to_owned());
        st.sessions.dismiss_form()
    });
}

/// The option a person in a hurry picks: approve, yes, accept or proceed; else the recommended
/// one; else the first. `None` for a typed question.
fn pick(q: &Question) -> Option<usize> {
    let has = |s: &str, words: &[&str]| {
        let s = s.to_lowercase();
        words.iter().any(|w| s.contains(w))
    };
    if q.options.is_empty() {
        return None;
    }
    let approve = q.options.iter().position(|c| has(&c.label, &["approve", "yes", "accept", "proceed"]));
    let recommended =
        || q.options.iter().position(|c| has(&c.label, &["recommended"]) || c.description.as_deref().is_some_and(|d| has(d, &["recommended"])));
    approve.or_else(recommended).or(Some(0))
}

/// `path` as a folder to compare: a trailing `*`, `**` or `/` dropped, and its longest existing
/// part made canonical (`/var` is `/private/var`). `None` for a path with a `..` or `.` part,
/// which the canonical prefix would not stop (`<root>/nope/../../etc` is outside `<root>`).
fn normal(path: &str) -> Option<PathBuf> {
    use std::path::Component;
    let trimmed = path.trim_end_matches('*').trim_end_matches('/');
    let path = PathBuf::from(if trimmed.is_empty() { "/" } else { trimmed });
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return None;
    }
    let mut base = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(mut real) = base.canonicalize() {
            rest.iter().rev().for_each(|name| real.push(name));
            return Some(real);
        }
        match (base.parent(), base.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                base = parent;
            }
            _ => return Some(path),
        }
    }
}

/// What `session` said last.
fn last_reply(sessions: &Sessions, session: &str) -> String {
    let Some(ui) = sessions.list.get(session) else { return String::new() };
    ui.transcript.iter().rev().find_map(|e| if let Entry::Turn(t) = e { t.has_reply().then(|| t.reply()) } else { None }).unwrap_or_default()
}

// The permission rules, checked without a server (these run with the plain tests).
#[cfg(test)]
mod tests {
    use super::*;

    /// A run folder (`repo`, `data`, `config`, `out`) and a skills folder beside it, canonical.
    fn folders(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("devflow-e2e-user-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for dir in ["run/repo", "run/data", "run/config", "run/out", "home/skills", "home/agents"] {
            std::fs::create_dir_all(base.join(dir)).unwrap();
        }
        let base = base.canonicalize().unwrap();
        (base.join("run"), base.join("home/skills"))
    }

    fn ask(user: &User, action: &str, path: &Path) -> PermissionReply {
        let r = Request { session: "s".into(), id: "p".into(), action: action.into(), resources: vec![path.display().to_string()], save: vec![] };
        user.decide(&r).0
    }

    #[test]
    fn devflow_e2e_user_edits_only_in_the_repo_and_data_and_only_reads_the_rest() {
        let (root, skills) = folders("edit");
        let user = User::new(&root, &skills);
        let agents = skills.parent().unwrap().join("agents");
        for (action, path, ok) in [
            ("edit", root.join("repo/src/lib.rs"), true),
            ("edit", root.join("data/worktrees/x/*"), true),
            ("edit", root.join("config/opencode.json"), false),
            ("edit", root.join("out/REPORT.md"), false),
            ("edit", root.join("repo-sibling/x"), false),
            ("edit", skills.join("tdd/SKILL.md"), false),
            ("edit", agents.join("a.md"), false),
            ("read", root.join("config/opencode.json"), true),
            ("read", skills.join("tdd/SKILL.md"), true),
            ("external_directory", agents.join("*"), true),
            ("read", PathBuf::from("/etc/passwd"), false),
        ] {
            let want = if ok { PermissionReply::Once } else { PermissionReply::Reject };
            assert_eq!(ask(&user, action, &path), want, "{action} {}", path.display());
        }
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn devflow_e2e_user_refuses_a_path_that_climbs_out_with_dot_dot() {
        let (root, skills) = folders("dots");
        let user = User::new(&root, &skills);
        let climbs = [root.join("nope/../../../etc/x"), root.join("repo/../../x"), root.join("repo/nope/../../../../etc/passwd")];
        for path in climbs {
            for action in ["read", "edit", "external_directory"] {
                assert_eq!(ask(&user, action, &path), PermissionReply::Reject, "{action} {}", path.display());
            }
        }
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }
}
