//! The live side of the terminals (S12), Unix only (D13): what a session's "Open terminal" and
//! "Raw view" need to know about the server (its address, its password, the resolved opencode
//! program), the request each makes, and the worker that opens it. [`crate::live_sessions`]'s
//! `Link` owns a [`Ptys`], starts the worker on a `Worker` and, when devflow closes, removes
//! every PTY the [`Registry`] still holds.

use std::path::PathBuf;

use crate::live_sessions::Msg;
use crate::terminal::open::{self, Registry, Request};
use crate::terminal::{Kind, Pty};
use crate::{client::Client, client::pty::PtyCreate, t};

/// What opening a terminal needs, and the PTYs that are open.
#[derive(Default)]
pub struct Ptys {
    pub registry: Registry,
    /// The server's address (`http://127.0.0.1:<port>`) and password, once it answered.
    server: Option<(String, String)>,
    /// The resolved `opencodePath` (S4): what the raw view runs.
    binary: Option<PathBuf>,
}

impl Ptys {
    /// A server answered: terminals are opened on it from now on. The PTYs of an earlier one are
    /// gone with it.
    pub fn connect(&mut self, base_url: &str, password: &str) {
        self.registry.reset();
        self.server = Some((base_url.to_owned(), password.to_owned()));
    }

    /// The opencode program the startup checks resolved.
    pub fn set_binary(&mut self, binary: PathBuf) {
        self.binary = Some(binary);
    }

    /// The request for a `kind` terminal on `session`, running in `dir`; or what is missing.
    pub fn request(&self, kind: Kind, session: &str, dir: PathBuf) -> Result<Request, String> {
        let create = match kind {
            Kind::Shell => PtyCreate::shell(),
            Kind::Raw => {
                let (url, password) = self.server.as_ref().ok_or_else(|| t!("terminal.no_server").to_owned())?;
                let binary = self.binary.as_ref().ok_or_else(|| t!("terminal.no_binary").to_owned())?;
                open::raw_view(binary, url, password, session)
            }
        };
        Ok(Request { session: session.to_owned(), kind, dir, create })
    }
}

/// Removes each PTY in `open` from the server (the app closes, S12), all at once, each on its own
/// thread: the wait is one removal's timeout ([`crate::client::pty::REMOVE_TIMEOUT`]) in all, not
/// one per PTY. A thread that cannot be made removes its PTY on this one.
pub fn remove_all(client: &Client, open: Vec<Pty>) {
    std::thread::scope(|scope| {
        for pty in &open {
            let worker = client.clone();
            let spawned = std::thread::Builder::new().name("devflow-pty-remove".to_owned()).spawn_scoped(scope, move || remove(&worker, pty));
            if spawned.is_err() {
                remove(client, pty);
            }
        }
    });
}

/// Removes `pty`; a failure is logged, and so is a panic, caught: [`remove_all`]'s scope would
/// raise it again in `Link::close`, at shutdown.
fn remove(client: &Client, pty: &Pty) {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| client.pty_remove(&pty.dir, &pty.id))) {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => sleipnir_shell::log::warn(format_args!("couldn't remove terminal {}: {e}", pty.id)),
        Err(panic) => {
            let thread = std::thread::current();
            let why = sleipnir_shell::log::panic_message(thread.name(), None, panic.as_ref());
            sleipnir_shell::log::warn(format_args!("couldn't remove terminal {}: {why}", pty.id));
        }
    }
}

/// What a worker sends back for `request`: the terminal, or why it could not be opened.
pub fn work(client: &Client, registry: &Registry, request: Request) -> Msg {
    match open::open(client, registry, request) {
        Ok(opened) => Msg::Terminal(opened),
        Err(why) => Msg::TerminalFailed(why),
    }
}
