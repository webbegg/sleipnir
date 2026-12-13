//! The live start path (S4), Unix only (D13): the gate, the start function and what the INGEST
//! tick does with the sidecar afterwards. [`crate::sidecar`] holds the logic, this module owns
//! the effects (the `Worker`s, the `Supervisor`, the pid file) and the connection the home shows.
//!
//! The flow, in a live run only ([`is_live`]):
//!
//! 1. The first INGEST tick that passes the gate calls [`start`] once: it loads the settings,
//!    makes the `Inbox`es and the `Supervisor` (`headless: false`), and starts a `Worker` that
//!    probes the login shell's env (5 s), runs the startup checks and ends a stale server.
//! 2. Its answer (the private `Msg::Prepared`) arrives in [`drain`]. A `Problem` becomes a state page and
//!    nothing starts. Else the password is made and the [`Policy`] is started.
//! 3. Each [`Action::Spawn`] takes a free port, spawns `opencode serve` through the
//!    `Supervisor`, records its group and port in `run/opencode.pid` and starts a poller `Worker`
//!    that asks `/api/info` every [`POLL_EVERY`] until it answers.
//! 4. The poller's answer, the supervisor's exit and the clock (`tick`) go to the `Policy`; its
//!    other actions (stop, banner, stopped page) are carried out here. Stderr lines are kept in
//!    a [`StderrTail`] for the stopped page.
//! 5. [`close`] (the app's close hook) ends the server and clears the pid file.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sleipnir_shell::log::Level;
use sleipnir_shell::supervisor::{ChildId, Event, Stream};
use sleipnir_shell::{Inbox, Outbox, Supervisor, Worker};

use crate::client::Client;
use crate::config;
use crate::live_sessions::{self, Link};
use crate::sidecar::checks::{self, Problem, Ready};
use crate::sidecar::env::{self, Env, PROBE_TIMEOUT, ProbeCmd};
use crate::sidecar::policy::{Action, Policy, State as PolicyState, StderrTail};
use crate::sidecar::serve;
use crate::sidecar::stale::{self, PidFile, Stale};
use crate::sidecar::version::VERSION_TIMEOUT;
use crate::state::{Conn, State};

pub use crate::state::is_live;

/// How often the poller asks `/api/info` while the server starts.
pub const POLL_EVERY: Duration = Duration::from_millis(250);

/// How long a poller keeps asking: a little past the policy's 15 s, which stops the server
/// first; this only keeps a forgotten poller from running for ever.
const POLL_FOR: Duration = Duration::from_secs(20);

/// What a start needs from outside, so a test can give its own: the app's data folder, the home
/// `~` expands against, the process's env and the command that probes the login shell's.
pub struct StartInputs {
    pub data_dir: PathBuf,
    pub home: PathBuf,
    pub process_env: Env,
    pub probe: ProbeCmd,
}

impl StartInputs {
    /// The running process's: the one place that reads its env and `$HOME`, called by the
    /// INGEST tick once the gate passed.
    pub fn from_process(data_dir: PathBuf) -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        let shell = std::env::var_os("SHELL");
        Self { data_dir, home, process_env: env::process_env(), probe: ProbeCmd::login_shell(shell.as_deref()) }
    }
}

/// What the workers send to the UI thread.
enum Msg {
    /// The probe, the startup checks and the stale step are done.
    Prepared { env: Env, outcome: Result<Ready, Problem> },
    /// `/api/info` answered on `port`.
    Answered { port: u16, version: String },
}

/// The sidecar's live parts: they exist only after the gate.
pub struct Live {
    inbox: Inbox<Msg>,
    events: Inbox<Event>,
    sup: Supervisor,
    policy: Option<Policy>,
    tail: StderrTail,
    child: Option<ChildId>,
    port: Option<u16>,
    password: String,
    binary: Option<PathBuf>,
    env: Env,
    /// What `serve` is given on top of the env (the password, the permission config).
    serve_env: Vec<(String, String)>,
    skills_dir: PathBuf,
    data_dir: PathBuf,
    /// Stops the current poller.
    cancel: Arc<AtomicBool>,
    /// [`close`] ran: nothing drained afterwards may start a server.
    closed: bool,
    /// The role sessions' link to the server (S5).
    link: Link,
}

impl Live {
    /// The server's pid, which is its process group's id, while it runs.
    pub fn pid(&self) -> Option<u32> {
        self.child.and_then(|id| self.sup.pid(id))
    }

    /// The port the current server was started on.
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    /// The startup machine's state, once the checks passed.
    pub fn policy_state(&self) -> Option<PolicyState> {
        self.policy.as_ref().map(Policy::state)
    }

    /// Whether the server was started and has not answered: the tick must keep coming for the
    /// policy's deadline.
    pub fn is_starting(&self) -> bool {
        matches!(self.policy_state(), Some(PolicyState::Starting { .. }))
    }

    /// The server's last stderr lines.
    pub fn stderr_tail(&self) -> String {
        self.tail.text()
    }

    /// A client of the current server (its port and this run's password), while one runs: what
    /// a driver outside the app (the live end-to-end test) exports and reads sessions with.
    pub fn client(&self) -> Option<Client> {
        let port = self.port.filter(|_| self.child.is_some() && !self.password.is_empty())?;
        Some(Client::new(&format!("http://{}:{port}", serve::HOST), &self.password))
    }
}

/// The start function: called once, by the first INGEST tick that passes the gate. Loads the
/// settings from `inputs.data_dir`, makes the `Supervisor` and the `Inbox`es, and starts the
/// worker that prepares (env probe, checks, stale server). Nothing here blocks.
pub fn start(st: &mut State, waker: rune::Waker, inputs: StartInputs) {
    st.started = true;
    let StartInputs { data_dir, home, process_env, probe } = inputs;
    let loaded = config::load(&data_dir);
    let program = loaded.settings.opencode_program(&home);
    let skills_dir = loaded.settings.skills_path(&home);
    st.set_settings(loaded.settings);
    st.settings_error = loaded.error;
    st.dirty = false;
    st.data_dir = Some(data_dir.clone());
    st.banner = false;
    st.conn = Some(Conn::Starting);

    let inbox = Inbox::new(waker.clone());
    let link = Link::new(waker.clone(), data_dir.clone());
    let events = Inbox::new(waker);
    let sup = Supervisor::new(false, events.outbox());
    let (skills, dir) = (skills_dir.clone(), data_dir.clone());
    let prepare = Worker::spawn("devflow-prepare", inbox.outbox(), move |out: Outbox<Msg>| {
        let env = env::live_env(env::probe_env(&probe, PROBE_TIMEOUT), process_env);
        let outcome = checks::run(&program, &env, &skills, VERSION_TIMEOUT);
        // A server an earlier run left behind is ended only when this run will start its own.
        if outcome.is_ok() {
            log_stale(&stale::end_stale(&dir));
        }
        out.send(Msg::Prepared { env, outcome });
    });
    if let Err(e) = prepare {
        st.conn = Some(Conn::Stopped { tail: e.to_string() });
    }
    st.live = Some(Live {
        inbox,
        events,
        sup,
        policy: None,
        tail: StderrTail::default(),
        child: None,
        port: None,
        password: String::new(),
        binary: None,
        env: Vec::new(),
        serve_env: Vec::new(),
        skills_dir,
        data_dir,
        cancel: Arc::new(AtomicBool::new(false)),
        closed: false,
        link,
    });
}

/// The INGEST drain: what the workers and the supervisor sent, then the clock. Whether the home
/// changed.
pub fn drain(st: &mut State, now: Instant) -> bool {
    let State { live, conn, banner, sessions, terminals, flows, settings, .. } = st;
    let Some(live) = live.as_mut() else { return false };
    if live.closed {
        // The app is going away: a worker's late answer must not start a server nothing ends.
        let _ = (live.inbox.drain(), live.events.drain());
        return false;
    }
    let mut changed = false;
    for msg in live.inbox.drain() {
        changed = true;
        match msg {
            Msg::Prepared { env, outcome } => live.prepared(env, outcome, now, conn, banner),
            Msg::Answered { port, version } => {
                if live.answered(port, version, now, conn) {
                    live.link.connect(&format!("http://{}:{port}", serve::HOST), &live.password, sessions);
                }
            }
        }
    }
    changed |= live_sessions::drain(&mut live.link, sessions, terminals, flows, settings, &live.skills_dir);
    for event in live.events.drain() {
        changed |= live.event(event, now, conn, banner);
    }
    if let Some(policy) = live.policy.as_mut() {
        let actions = policy.tick(now);
        changed |= !actions.is_empty();
        live.run(actions, now, conn, banner);
    }
    changed
}

/// "Restart" on the stopped page: a fresh `Policy::start` on a new port. Nothing unless the
/// server is stopped in a live run, and nothing after [`close`].
pub fn restart(st: &mut State, now: Instant) {
    let State { live, conn, banner, .. } = st;
    let Some(live) = live.as_mut().filter(|l| !l.closed) else { return };
    if !matches!(conn, Some(Conn::Stopped { .. })) {
        return;
    }
    live.tail.clear();
    *banner = false;
    *conn = Some(Conn::Starting);
    let (policy, actions) = Policy::start(now);
    live.policy = Some(policy);
    live.run(actions, now, conn, banner);
}

/// The close hook: ends the server (blocking until its group is gone), forgets its record, and
/// leaves the home saying it is stopped, in case the app stays up after its window closed. It is
/// final: what a worker sends later is dropped, and [`restart`] does nothing.
pub fn close(st: &mut State) {
    let State { live, conn, .. } = st;
    let Some(live) = live.as_mut() else { return };
    live.closed = true;
    live.link.close();
    live.cancel.store(true, Ordering::SeqCst);
    live.child = None;
    live.policy = None;
    live.sup.stop_all();
    stale::clear_pid(&live.data_dir);
    *conn = Some(Conn::Stopped { tail: live.tail.text() });
}

impl Live {
    fn prepared(&mut self, env: Env, outcome: Result<Ready, Problem>, now: Instant, conn: &mut Option<Conn>, banner: &mut bool) {
        let ready = match outcome {
            Ok(ready) => ready,
            Err(problem) => {
                *conn = Some(Conn::Problem(problem));
                return;
            }
        };
        match serve::new_password() {
            Ok(password) => self.password = password,
            Err(e) => {
                *conn = Some(Conn::Stopped { tail: format!("no password: {e}") });
                return;
            }
        }
        let agents = config::agents_dir(&self.skills_dir);
        self.serve_env = serve::serve_env(&self.password, &self.skills_dir, &agents);
        self.link.set_binary(ready.binary.clone());
        self.binary = Some(ready.binary);
        self.env = env;
        let (policy, actions) = Policy::start(now);
        self.policy = Some(policy);
        self.run(actions, now, conn, banner);
    }

    /// Whether the answer was the current server's: it is connected.
    fn answered(&mut self, port: u16, version: String, now: Instant, conn: &mut Option<Conn>) -> bool {
        // An answer from a server that was stopped meanwhile, or from an earlier port, is stale.
        let current = self.child.is_some() && self.port == Some(port);
        let Some(policy) = self.policy.as_mut().filter(|p| current && matches!(p.state(), PolicyState::Starting { .. })) else { return false };
        policy.answered(now);
        *conn = Some(Conn::Connected { version, address: format!("{}:{port}", serve::HOST) });
        true
    }

    fn event(&mut self, event: Event, now: Instant, conn: &mut Option<Conn>, banner: &mut bool) -> bool {
        match event {
            Event::Line { child, stream: Stream::Stderr, line } if Some(child) == self.child => {
                self.tail.push(line);
                false
            }
            Event::Exited { child, .. } if Some(child) == self.child => {
                // The exit of a child this app stopped has another id and never gets here.
                self.child = None;
                self.cancel.store(true, Ordering::SeqCst);
                stale::clear_pid(&self.data_dir);
                let actions = self.policy.as_mut().map(|p| p.exited(now)).unwrap_or_default();
                self.run(actions, now, conn, banner);
                true
            }
            _ => false,
        }
    }

    /// Carries out the policy's actions. A spawn that fails counts as an exit before the first
    /// answer, so it retries and gives up as a bind failure does.
    fn run(&mut self, actions: Vec<Action>, now: Instant, conn: &mut Option<Conn>, banner: &mut bool) {
        let mut queue: VecDeque<Action> = actions.into();
        while let Some(action) = queue.pop_front() {
            match action {
                Action::Spawn => match self.spawn() {
                    Ok(()) => *conn = Some(Conn::Starting),
                    Err(e) => {
                        self.tail.push(e);
                        queue.extend(self.policy.as_mut().map(|p| p.exited(now)).unwrap_or_default());
                    }
                },
                Action::Stop => self.end_child(),
                Action::ShowBanner => *banner = true,
                Action::ShowStopped(_) => {
                    self.end_child();
                    *conn = Some(Conn::Stopped { tail: self.tail.text() });
                }
            }
        }
    }

    /// Starts the server on a new free port, records its group and port, and starts asking it
    /// for `/api/info`.
    fn spawn(&mut self) -> Result<(), String> {
        let binary = self.binary.clone().ok_or("no opencode binary")?;
        let port = serve::free_port().map_err(|e| format!("no free port: {e}"))?;
        let spec = serve::spec(&binary, port, &self.env, &self.serve_env);
        let id = self.sup.spawn(spec).map_err(|e| e.to_string())?;
        self.child = Some(id);
        self.port = Some(port);
        // A server that already exited has no pid left to record.
        if let Some(pgid) = self.sup.pid(id)
            && let Err(e) = stale::write_pid(&self.data_dir, PidFile { pgid, port })
        {
            sleipnir_shell::log::warn(format_args!("couldn't record the opencode server: {e}"));
        }
        self.poll(port);
        Ok(())
    }

    /// Stops the child this app started, if it runs, and its poller.
    fn end_child(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(id) = self.child.take() {
            self.sup.stop(id);
        }
        stale::clear_pid(&self.data_dir);
    }

    fn poll(&mut self, port: u16) {
        self.cancel.store(true, Ordering::SeqCst);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let client = Client::new(&format!("http://{}:{port}", serve::HOST), &self.password);
        let worker = Worker::spawn("devflow-poll", self.inbox.outbox(), move |out: Outbox<Msg>| poll_info(&client, port, &cancel, &out));
        if let Err(e) = worker {
            sleipnir_shell::log::warn(format_args!("couldn't start the opencode poller: {e}"));
        }
    }
}

/// Logs what the stale step found, when it matters. A group that survived is not a reason to
/// stop: the new server is on a new port.
fn log_stale(outcome: &Stale) {
    let Some(note) = stale::note(outcome) else { return };
    let level = if matches!(outcome, Stale::Stuck(_)) { Level::Warn } else { Level::Info };
    sleipnir_shell::log::write(level, note);
}

/// Asks `/api/info` until it answers, `cancel` is set or [`POLL_FOR`] has passed.
fn poll_info(client: &Client, port: u16, cancel: &AtomicBool, out: &Outbox<Msg>) {
    let until = Instant::now() + POLL_FOR;
    while !cancel.load(Ordering::SeqCst) && Instant::now() < until {
        if let Ok(info) = client.info() {
            out.send(Msg::Answered { port, version: info.version });
            return;
        }
        std::thread::sleep(POLL_EVERY);
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
