//! The local pane host: programs on PTYs, shaped like herdr-core's model (a terminal address,
//! run, attach, resize, exit) so herdr can be added later as a second host (D2).
//!
//! - [`Host::run`] spawns a program on a PTY through `alacritty_terminal::tty` (the child is a
//!   session leader, so its pgid is its pid) and gives it a [`TerminalAddress`], `local/t<n>`.
//! - [`Host::attach`] hands out its [`Source`] once: a reader that waits with
//!   `rustix::event::poll` on the non-blocking master, and a control whose writes wait for room
//!   (`pty.rs`).
//! - A worker thread per terminal owns the `Pty`: it resizes it, polls `next_child_event` every
//!   100 ms, stores the exit status and only then queues [`HostEvent::Exited`] and wakes the app.
//! - [`Host::close`] ends a terminal's group on its worker (`group.rs`: HUP, KILL after 2 s);
//!   [`Host::close_all`], the quit, does it for all at once and waits at most 3 s.
//! - Nothing spawns unless the [`Gate`] is open: a running window that is not headless.
//!   Tests, `check_scenes` and `--snap` keep it closed.

mod group;
mod pty;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sleipnir_terminal::Source;

/// How long the quit waits for every group, HUP and KILL included.
pub const QUIT_DEADLINE: Duration = Duration::from_secs(3);

/// Whether this host may start processes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Open,
    Closed,
}

impl Gate {
    /// Open only in a running window (`handle`) that is not headless. The handle alone is not
    /// enough (`--snap` sets it), and not being headless alone is not enough (`cargo test`).
    pub fn of(handle_present: bool, headless: bool) -> Gate {
        if handle_present && !headless { Gate::Open } else { Gate::Closed }
    }
}

/// A terminal's name on its host: `local/t<n>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TerminalAddress(String);

impl TerminalAddress {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What to run. An empty `argv` is the user's login shell (`$SHELL -l`, else `/bin/zsh -l`);
/// no `cwd` is `$HOME`. `env` is added to the host's own.
#[derive(Clone, Debug, Default)]
pub struct RunRequest {
    pub cwd: Option<PathBuf>,
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
}

/// What the host tells the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// The terminal's program exited; [`Host::exit_status`] has its status.
    Exited(TerminalAddress),
}

/// What a terminal's worker is told.
enum Msg {
    Resize(u16, u16),
    /// End the group, drop the PTY, then say so on the sender.
    Close(Sender<()>),
}

struct Entry {
    tx: Sender<Msg>,
    source: Option<Source>,
}

/// What the workers share with the host.
#[derive(Default)]
struct Shared {
    status: Mutex<HashMap<TerminalAddress, ExitStatus>>,
    events: Mutex<Vec<HostEvent>>,
}

/// The local pane host.
pub struct Host {
    gate: Gate,
    wake: Arc<dyn Fn() + Send + Sync>,
    terminals: Mutex<HashMap<TerminalAddress, Entry>>,
    shared: Arc<Shared>,
}

impl Default for Host {
    /// A closed host: it never spawns.
    fn default() -> Self {
        Host::new(Gate::Closed, Box::new(|| {}))
    }
}

impl Host {
    /// A host behind `gate`; `wake` is called from a worker when an event is queued.
    pub fn new(gate: Gate, wake: Box<dyn Fn() + Send + Sync>) -> Host {
        Host { gate, wake: Arc::from(wake), terminals: Mutex::new(HashMap::new()), shared: Arc::default() }
    }

    pub fn gate(&self) -> Gate {
        self.gate
    }

    /// Spawns `req` on a new PTY.
    pub fn run(&self, req: RunRequest) -> io::Result<TerminalAddress> {
        if self.gate == Gate::Closed {
            return Err(io::Error::other("the pane host is closed: no process starts under tests or --snap"));
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let addr = TerminalAddress(format!("local/t{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        let spawned = pty::spawn(&req)?;
        let (tx, rx) = mpsc::channel();
        let source = pty::source(&spawned, tx.clone())?;
        let worker = Worker { addr: addr.clone(), pty: spawned, shared: self.shared.clone(), wake: self.wake.clone() };
        std::thread::Builder::new().name(format!("flockr-{}", addr.0.replace('/', "-"))).spawn(move || worker.run(&rx))?;
        self.lock().insert(addr.clone(), Entry { tx, source: Some(source) });
        Ok(addr)
    }

    /// The terminal's source, the first time it is asked for.
    pub fn attach(&self, addr: &TerminalAddress) -> Option<Source> {
        self.lock().get_mut(addr)?.source.take()
    }

    /// How the terminal's program exited, once it has.
    pub fn exit_status(&self, addr: &TerminalAddress) -> Option<ExitStatus> {
        self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).get(addr).copied()
    }

    /// The events since the last call.
    pub fn take_events(&self) -> Vec<HostEvent> {
        std::mem::take(&mut *self.shared.events.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Ends the terminal's group on its worker, without waiting.
    pub fn close(&self, addr: &TerminalAddress) {
        if let Some(entry) = self.lock().remove(addr) {
            let (done, _) = mpsc::channel();
            let _ = entry.tx.send(Msg::Close(done));
        }
    }

    /// Ends every group at once and waits until they are gone, at most [`QUIT_DEADLINE`]. A
    /// second call, with nothing left, returns at once.
    pub fn close_all(&self) {
        let entries: Vec<Entry> = self.lock().drain().map(|(_, e)| e).collect();
        let deadline = Instant::now() + QUIT_DEADLINE;
        let waits: Vec<_> = entries
            .into_iter()
            .filter_map(|e| {
                let (done, wait) = mpsc::channel();
                e.tx.send(Msg::Close(done)).ok().map(|()| wait)
            })
            .collect();
        for wait in waits {
            let _ = wait.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<TerminalAddress, Entry>> {
        self.terminals.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How often a worker asks for the child's exit while it waits for a message.
const TICK: Duration = Duration::from_millis(100);

/// One terminal's worker: it owns the `Pty`.
struct Worker {
    addr: TerminalAddress,
    pty: pty::Spawned,
    shared: Arc<Shared>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Worker {
    fn run(mut self, rx: &mpsc::Receiver<Msg>) {
        let mut exited = false;
        loop {
            match rx.recv_timeout(TICK) {
                Ok(Msg::Resize(cols, rows)) => self.pty.resize(cols, rows),
                Ok(Msg::Close(done)) => {
                    self.end(Instant::now() + QUIT_DEADLINE - Duration::from_millis(100));
                    let _ = done.send(());
                    return;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // The host is gone: end the group as the quit would.
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.end(Instant::now() + QUIT_DEADLINE);
                    return;
                }
            }
            if !exited && let Some(status) = self.pty.reap() {
                exited = true;
                self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).insert(self.addr.clone(), status);
                self.shared.events.lock().unwrap_or_else(PoisonError::into_inner).push(HostEvent::Exited(self.addr.clone()));
                (self.wake)();
            }
        }
    }

    /// Ends the group by `deadline`, then drops the PTY (its `Drop` waits on the child, which is
    /// gone by then).
    fn end(self, deadline: Instant) {
        let Worker { mut pty, .. } = self;
        let pgid = pty.pgid();
        group::end(pgid, deadline, || {
            pty.reap();
        });
        pty.close();
        drop(pty);
    }
}
