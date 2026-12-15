//! A program on a PTY (`alacritty_terminal::tty`), and its [`Source`].
//!
//! The master is non-blocking (`tty` sets `O_NONBLOCK`), and every `tty::new` installs a
//! process-wide SIGCHLD handler, so a `poll`, `read` or `write` can be interrupted by any
//! child's exit: `EINTR` is always retried, and never ends the source or fails a write.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, Options, Pty, Shell};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use sleipnir_terminal::{Control, Source};

use super::{Msg, RunRequest};

/// How long a wait for the PTY lasts before the reader looks at its closed flag again.
const WAIT: Duration = Duration::from_millis(100);
/// A write that makes no progress for this long fails.
const WRITE_STALL: Duration = Duration::from_secs(10);

/// A spawned program: the `Pty`, which only its worker touches, and the flag its reader checks.
pub(super) struct Spawned {
    pty: Pty,
    closed: Arc<AtomicBool>,
}

impl Spawned {
    /// The program's process group: it is a session leader (`setsid` in `tty`).
    pub(super) fn pgid(&self) -> u32 {
        self.pty.child().id()
    }

    pub(super) fn resize(&mut self, cols: u16, rows: u16) {
        // `on_resize` exits the process if the ioctl fails, which only a closed master does; the
        // worker owns the `Pty`, so the master is open while it can be asked.
        self.pty.on_resize(size(cols, rows));
    }

    /// Reaps the child if it has exited (SIGCHLD seen), and returns its status the first time.
    pub(super) fn reap(&mut self) -> Option<ExitStatus> {
        match self.pty.next_child_event()? {
            ChildEvent::Exited(status) => status,
        }
    }

    /// The reader's cue to end.
    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }
}

fn size(cols: u16, rows: u16) -> WindowSize {
    WindowSize { num_cols: cols.max(1), num_lines: rows.max(1), cell_width: 0, cell_height: 0 }
}

/// The program `req` asks for: its argv, or the login shell.
fn program(req: &RunRequest) -> Shell {
    match req.argv.split_first() {
        Some((program, args)) => Shell::new(program.clone(), args.to_vec()),
        None => Shell::new(login_shell(), vec!["-l".to_owned()]),
    }
}

/// The user's login shell: `$SHELL`, else `/bin/zsh`.
pub(crate) fn login_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".to_owned())
}

/// Spawns `req` on a new PTY.
pub(super) fn spawn(req: &RunRequest) -> io::Result<Spawned> {
    let mut env: std::collections::HashMap<String, String> = [
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("TERM_PROGRAM", "flockr"),
        // `tty` sets these two and they can't be removed (its env only sets values).
        ("ALACRITTY_WINDOW_ID", ""),
        ("WINDOWID", ""),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    env.extend(req.env.iter().cloned());
    let cwd = req.cwd.clone().or_else(|| std::env::var_os("HOME").map(Into::into));
    let options = Options { shell: Some(program(req)), working_directory: cwd, drain_on_exit: false, env };
    let (cols, rows) = if req.cols == 0 || req.rows == 0 { (80, 24) } else { (req.cols, req.rows) };
    let pty = tty::new(&options, size(cols, rows), 0)?;
    Ok(Spawned { pty, closed: Arc::new(AtomicBool::new(false)) })
}

/// The source of `spawned`: a reader and a control over clones of its master, the control's
/// resizes going to its worker over `tx`.
pub(super) fn source(spawned: &Spawned, tx: Sender<Msg>) -> io::Result<Source> {
    let file = spawned.pty.file();
    let output = Reader { file: file.try_clone()?, closed: spawned.closed.clone() };
    let control = Writer { file: file.try_clone()?, tx };
    Ok(Source { output: Box::new(output), control: Box::new(control) })
}

/// Waits until `file` is ready for `flags` (or hangs up), at most `within`. `EINTR` counts as a
/// wait that ended early. Returns what it saw.
fn wait(file: &File, flags: PollFlags, within: Duration) -> io::Result<PollFlags> {
    let timeout = Timespec { tv_sec: within.as_secs() as _, tv_nsec: within.subsec_nanos() as _ };
    let mut fds = [PollFd::new(file, flags)];
    match poll(&mut fds, Some(&timeout)) {
        Ok(_) => Ok(fds[0].revents()),
        Err(rustix::io::Errno::INTR) => Ok(PollFlags::empty()),
        Err(e) => Err(e.into()),
    }
}

/// The program's output: blocks until there is some, the program is gone, or the host closes it.
struct Reader {
    file: File,
    closed: Arc<AtomicBool>,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.closed.load(Ordering::Acquire) {
                return Ok(0);
            }
            match self.file.read(buf) {
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    let seen = wait(&self.file, PollFlags::IN, WAIT)?;
                    // Hung up with nothing left to read: the program's side is closed.
                    if seen.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) && !seen.contains(PollFlags::IN) {
                        return Ok(0);
                    }
                }
                // macOS and Linux say EIO once every slave fd is closed.
                Err(e) if e.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) => return Ok(0),
                Err(e) => return Err(e),
            }
        }
    }
}

/// Input and resize.
struct Writer {
    file: File,
    tx: Sender<Msg>,
}

impl Control for Writer {
    /// Writes all of `bytes`, waiting for room while the program reads; fails only after
    /// [`WRITE_STALL`] without progress.
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        let mut progress = Instant::now();
        while !bytes.is_empty() {
            match self.file.write(bytes) {
                Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "the PTY took nothing")),
                Ok(n) => {
                    bytes = &bytes[n..];
                    progress = Instant::now();
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if progress.elapsed() >= WRITE_STALL {
                        return Err(io::Error::new(ErrorKind::TimedOut, "the program read nothing for 10 s"));
                    }
                    wait(&self.file, PollFlags::OUT, WAIT)?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.tx.send(Msg::Resize(cols, rows)).map_err(|_| io::Error::other("the terminal is closed"))
    }
}
