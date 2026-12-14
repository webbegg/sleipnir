//! Ending a terminal's process group: HUP, then KILL after 2 s if any of it is left. Signals go
//! through rustix's safe `kill_process_group`, so there is no `unsafe` and, unlike spawning
//! `/bin/kill`, a liveness check costs one syscall (a quit polls it every 50 ms per pane).

use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};

/// How long the group has to go after HUP.
pub const GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);

/// The group `pgid` names, never our own group or every process (`-0`, `-1`).
fn group(pgid: u32) -> Option<Pid> {
    i32::try_from(pgid).ok().filter(|&p| p > 1).and_then(Pid::from_raw)
}

/// Whether anything of the group is there. Only "no such process" counts as gone: a group we
/// may not signal is still there.
fn alive(pid: Pid) -> bool {
    !matches!(test_kill_process_group(pid), Err(Errno::SRCH))
}

/// Polls until the group is gone or `until`, reaping the leader before each look so a zombie
/// leader never keeps its group looking alive.
fn wait_gone(pid: Pid, until: Instant, reap: &mut impl FnMut()) -> bool {
    loop {
        reap();
        if !alive(pid) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// Ends group `pgid`: HUP, then KILL once [`GRACE`] has passed (earlier if that is needed for
/// the KILL to land before `deadline`), and waits for it to go, at most until `deadline`.
pub fn end(pgid: u32, deadline: Instant, mut reap: impl FnMut()) -> bool {
    let Some(pid) = group(pgid) else { return true };
    // A group with no member left frees its number for reuse: signal only one that is there.
    reap();
    if !alive(pid) {
        return true;
    }
    let _ = kill_process_group(pid, Signal::HUP);
    let kill_at = (Instant::now() + GRACE).min(deadline.checked_sub(Duration::from_millis(300)).unwrap_or(deadline));
    if wait_gone(pid, kill_at, &mut reap) {
        return true;
    }
    let _ = kill_process_group(pid, Signal::KILL);
    wait_gone(pid, deadline, &mut reap)
}
