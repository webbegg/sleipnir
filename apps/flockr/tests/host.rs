//! The local pane host on real PTYs: `/bin/sh -c` programs with the gate open. Unix only.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Read;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sleipnir_flockr::host::{Gate, Host, HostEvent, RunRequest, TerminalAddress};
use sleipnir_terminal::Source;

fn host() -> Host {
    Host::new(Gate::Open, Box::new(|| {}))
}

fn sh(script: &str) -> RunRequest {
    RunRequest { argv: vec!["/bin/sh".into(), "-c".into(), script.into()], ..RunRequest::default() }
}

/// Reads `output` on a thread; what comes in goes down the channel, chunk by chunk.
fn reader(mut source: Source) -> (mpsc::Receiver<Vec<u8>>, Box<dyn sleipnir_terminal::Control + Send>) {
    let (tx, rx) = mpsc::channel();
    let mut output = source.output;
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match output.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    source.output = Box::new(std::io::empty());
    (rx, source.control)
}

/// Gathers output until `done` holds of all of it, or `within` passes.
fn until(rx: &mpsc::Receiver<Vec<u8>>, seen: &mut Vec<u8>, within: Duration, done: impl Fn(&str) -> bool) -> bool {
    let end = Instant::now() + within;
    loop {
        if done(&String::from_utf8_lossy(seen)) {
            return true;
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match rx.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(chunk) => seen.extend(chunk),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return done(&String::from_utf8_lossy(seen)),
        }
    }
}

fn exited(host: &Host, addr: &TerminalAddress, within: Duration) -> bool {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if host.take_events().iter().any(|e| matches!(e, HostEvent::Exited(a) if a == addr)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn pid_alive(pid: u32) -> bool {
    Command::new("/bin/kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

#[test]
fn flockr_host_output_arrives_in_order() {
    let host = host();
    let addr = host.run(sh("for i in 1 2 3 4 5; do echo line$i; done")).unwrap();
    assert!(addr.as_str().starts_with("local/t"), "{addr:?}");
    let (rx, _control) = reader(host.attach(&addr).unwrap());
    let mut seen = Vec::new();
    assert!(until(&rx, &mut seen, Duration::from_secs(5), |s| s.contains("line5")));
    let s = String::from_utf8_lossy(&seen);
    let at: Vec<usize> = (1..=5).map(|i| s.find(&format!("line{i}")).unwrap()).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{s:?}");
    host.close_all();
}

#[test]
fn flockr_host_reports_the_exit_status() {
    let host = host();
    let addr = host.run(sh("exit 3")).unwrap();
    let _source = host.attach(&addr).unwrap();
    assert!(exited(&host, &addr, Duration::from_secs(5)), "an exit event");
    assert_eq!(host.exit_status(&addr).and_then(|s| s.code()), Some(3), "the status is stored before the event");
    host.close_all();
}

#[test]
fn flockr_host_attaches_once_and_knows_no_stranger() {
    let host = host();
    let addr = host.run(sh("sleep 5")).unwrap();
    assert!(host.attach(&addr).is_some());
    assert!(host.attach(&addr).is_none(), "one source per terminal");
    assert!(host.attach(&TerminalAddress::new("local/t999999")).is_none());
    host.close_all();
}

#[test]
fn flockr_host_resize_reaches_the_pty() {
    let host = host();
    let addr = host.run(sh("while read x; do stty size; done")).unwrap();
    let (rx, mut control) = reader(host.attach(&addr).unwrap());
    control.resize(100, 30).unwrap();
    let mut seen = Vec::new();
    let end = Instant::now() + Duration::from_secs(5);
    let mut ok = false;
    while Instant::now() < end && !ok {
        control.write(b"\n").unwrap();
        ok = until(&rx, &mut seen, Duration::from_millis(200), |s| s.contains("30 100"));
    }
    assert!(ok, "{:?}", String::from_utf8_lossy(&seen));
    host.close_all();
}

#[test]
fn flockr_host_close_ends_a_grandchild_that_ignores_hup() {
    let host = host();
    let addr = host.run(sh("(trap '' HUP; sleep 60) & echo pid:$!; wait")).unwrap();
    let (rx, _control) = reader(host.attach(&addr).unwrap());
    let mut seen = Vec::new();
    assert!(until(&rx, &mut seen, Duration::from_secs(5), |s| s.lines().any(|l| l.starts_with("pid:") && l.trim_end().len() > 4)));
    let s = String::from_utf8_lossy(&seen).into_owned();
    let pid: u32 = s.lines().find_map(|l| l.trim().strip_prefix("pid:")).unwrap().trim().parse().unwrap();
    assert!(pid_alive(pid));
    host.close(&addr);
    let end = Instant::now() + Duration::from_secs(5);
    while pid_alive(pid) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!pid_alive(pid), "KILL after the grace period");
}

#[test]
fn flockr_host_quit_ends_every_group() {
    let host = host();
    let script = "(trap '' HUP; sleep 60) & echo pid:$!; wait";
    let mut pids = Vec::new();
    let mut keep = Vec::new();
    for _ in 0..3 {
        let addr = host.run(sh(script)).unwrap();
        let (rx, control) = reader(host.attach(&addr).unwrap());
        let mut seen = Vec::new();
        assert!(until(&rx, &mut seen, Duration::from_secs(5), |s| s.lines().any(|l| l.starts_with("pid:") && l.trim_end().len() > 4)));
        let s = String::from_utf8_lossy(&seen).into_owned();
        pids.push(s.lines().find_map(|l| l.trim().strip_prefix("pid:")).unwrap().trim().parse::<u32>().unwrap());
        keep.push((rx, control));
    }
    let start = Instant::now();
    host.close_all();
    let took = start.elapsed();
    assert!(took <= Duration::from_millis(3200), "at most 3 s whatever the number of panes, took {took:?}");
    assert!(pids.iter().all(|&p| !pid_alive(p)), "every group is gone when it returns");
    let again = Instant::now();
    host.close_all();
    assert!(again.elapsed() < Duration::from_millis(100), "a second run returns at once");
}

#[test]
fn flockr_host_close_returns_once_the_group_is_gone() {
    let host = host();
    let addr = host.run(sh("sleep 60")).unwrap();
    let _source = host.attach(&addr).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let start = Instant::now();
    host.close_all();
    assert!(start.elapsed() < Duration::from_millis(500), "took {:?}", start.elapsed());
}

#[test]
fn flockr_host_write_waits_for_room() {
    let dir = std::env::temp_dir().join(format!("flockr-host-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("out");
    let host = host();
    let script = format!("stty raw -echo -iexten; echo ready; exec cat > '{}'", file.display());
    let addr = host.run(sh(&script)).unwrap();
    let (rx, mut control) = reader(host.attach(&addr).unwrap());
    let mut seen = Vec::new();
    assert!(until(&rx, &mut seen, Duration::from_secs(5), |s| s.contains("ready")));
    // 64 KiB of pseudo-random bytes, with no NUL to keep the reading simple.
    let mut x: u32 = 0x9e37_79b9;
    let payload: Vec<u8> = (0..64 * 1024)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x % 255) as u8 + 1
        })
        .collect();
    control.write(&payload).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while std::fs::metadata(&file).map_or(0, |m| m.len()) < payload.len() as u64 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    let got = std::fs::read(&file).unwrap();
    assert_eq!(got.len(), payload.len());
    assert!(got == payload, "byte for byte");
    host.close_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn flockr_host_eintr_keeps_other_terminals_reading() {
    let host = host();
    let addr = host.run(sh("while read x; do echo got$x; done")).unwrap();
    let (rx, mut control) = reader(host.attach(&addr).unwrap());
    let mut seen = Vec::new();
    // Between each line and its reply, other programs exit and are killed: SIGCHLD reaches
    // every thread, this terminal's reader and writer included.
    for k in 0..8 {
        let other = host.run(sh("exit 0")).unwrap();
        let _o = host.attach(&other);
        let killed = host.run(sh("sleep 60")).unwrap();
        let _k = host.attach(&killed);
        control.write(format!("{k}\n").as_bytes()).unwrap();
        host.close(&killed);
        let want = format!("got{k}");
        assert!(until(&rx, &mut seen, Duration::from_secs(10), |s| s.contains(&want)), "{want}: {:?}", String::from_utf8_lossy(&seen));
    }
    host.close_all();
}

#[test]
fn flockr_host_spawns_nothing_with_the_gate_closed() {
    let host = Host::new(Gate::Closed, Box::new(|| {}));
    assert!(host.run(sh("echo hi")).is_err());
    assert!(Host::default().run(sh("echo hi")).is_err(), "the default host is closed");
}

#[test]
fn flockr_host_gate_opens_only_in_a_running_window_that_is_not_headless() {
    assert_eq!(Gate::of(true, false), Gate::Open);
    assert_eq!(Gate::of(true, true), Gate::Closed, "--snap and tests");
    assert_eq!(Gate::of(false, false), Gate::Closed);
}
