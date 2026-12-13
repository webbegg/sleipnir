//! Runs a short command and captures its output, with a timeout: the login-shell probe and
//! `opencode --version` both need it. Blocking, so the app calls it from a `Worker`.
//!
//! The command runs in a group of its own, and the group is ended once the command has exited
//! and its output is still held open (a background process an rc file started inherited the
//! pipe): the pipe closes, the reader thread ends and nothing is left running.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::group;

/// The most output kept; a login shell's env is a few KiB.
const MAX_OUTPUT: usize = 1 << 20;
const POLL: Duration = Duration::from_millis(10);
/// How long the last output is waited for after the command ended: a background process the
/// shell's rc file started may hold the pipe open, and must not hold the answer up.
const TAIL: Duration = Duration::from_millis(250);
/// How long the reader is given to end once nothing of the command is left: every write end of
/// the pipe is closed then, so it ends as soon as it is scheduled; this only bounds a busy machine.
const DRAIN: Duration = Duration::from_secs(5);

/// A command that ran to its end.
pub(super) struct Captured {
    pub success: bool,
    pub stdout: Vec<u8>,
    /// It printed more than [`MAX_OUTPUT`]; `stdout` is the first part.
    pub truncated: bool,
}

/// Runs `cmd` with no stdin, its stderr dropped, in a group of its own, and returns its
/// stdout once it ends. `None` if it can't start, can't be waited for, or is still running
/// after `timeout` (its group is then killed, so nothing holds the output open), or if its
/// output can't be read to the end.
pub(super) fn capture(mut cmd: Command, timeout: Duration) -> Option<Captured> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0);
    let mut child = cmd.spawn().ok()?;
    let Some(mut pipe) = child.stdout.take() else {
        give_up(&mut child);
        return None;
    };
    let pgid = child.id();
    let buf = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&buf);
    let cut = Arc::new(AtomicBool::new(false));
    let cut_by_reader = Arc::clone(&cut);
    let reader = std::thread::Builder::new().name("devflow-capture".into()).spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    let mut out = sink.lock().unwrap_or_else(PoisonError::into_inner);
                    let room = MAX_OUTPUT.saturating_sub(out.len());
                    out.extend_from_slice(&chunk[..n.min(room)]);
                    if n > room {
                        cut_by_reader.store(true, Ordering::SeqCst);
                    }
                }
            }
        }
    });
    let Ok(reader) = reader else {
        give_up(&mut child);
        return None;
    };

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) | Err(_) => {
                give_up(&mut child);
                return None;
            }
        }
    };
    // The command is done. Its output ends with it, unless something it started inherited the
    // pipe: then its group is ended, which closes the pipe and ends the reader.
    // A reader that has not ended may also just not have been scheduled yet (a busy machine):
    // its buffer may then be short or empty, which is not the output, so it is waited for, and
    // still not ended means a failure rather than whatever it has read so far.
    if !wait_for_reader(&reader, TAIL) {
        let _ = group::end(pgid);
        if !wait_for_reader(&reader, DRAIN) {
            return None;
        }
    }
    let stdout = buf.lock().unwrap_or_else(PoisonError::into_inner).clone();
    Some(Captured { success: status.success(), stdout, truncated: cut.load(Ordering::SeqCst) })
}

/// Waits up to `within` for the reader to end. Whether it has.
fn wait_for_reader(reader: &JoinHandle<()>, within: Duration) -> bool {
    let until = Instant::now() + within;
    while !reader.is_finished() && Instant::now() < until {
        std::thread::sleep(POLL);
    }
    reader.is_finished()
}

/// Kills the child's whole group (it is not reaped yet, so its pid is still its own) and reaps it.
fn give_up(child: &mut Child) {
    let _ = group::signal(child.id(), "KILL");
    let _ = child.kill();
    let _ = child.wait();
}
