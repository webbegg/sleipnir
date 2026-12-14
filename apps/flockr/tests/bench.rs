//! The engine's throughput gate (S7): 64 MiB of mixed ANSI output (colour SGR, wide characters,
//! scrolling) is parsed and snapshotted in at most 2 s in a release build. Run with
//! `cargo test -p sleipnir-flockr --release --test bench -- --ignored`; ignored by default, since
//! a debug build is far slower and the number only means something on the dev Mac.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{self, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use sleipnir_terminal::{Control, Source, TermEvent, Terminal};

const SIZE: usize = 64 * 1024 * 1024;
const BUDGET: Duration = Duration::from_secs(2);
const END: &str = "flockr-bench-end";

/// Lines like a busy build or `ls --color` in a CJK folder: SGR colours (basic, 256, truecolor),
/// bold and underline, wide characters, long lines that wrap, and every line scrolls.
fn output() -> Vec<u8> {
    let lines: [&[u8]; 6] = [
        b"\x1b[32m   Compiling\x1b[0m sleipnir-terminal v0.1.0 (/Users/dev/projects/orcflow-app)\r\n",
        b"\x1b[1;31merror[E0308]\x1b[0m: \x1b[1mmismatched types\x1b[0m \x1b[38;5;244m--> src/lib.rs:42:7\x1b[0m\r\n",
        "\x1b[38;2;137;180;250m\u{6f22}\u{5b57}\u{304b}\u{306a}\x1b[0m \u{30d5}\u{30a1}\u{30a4}\u{30eb}.txt  \x1b[4m\u{1f600} emoji\x1b[24m  \u{4e2d}\u{6587}\u{76ee}\u{5f55}\r\n".as_bytes(),
        b"\x1b[48;5;236m\x1b[38;5;214m warn \x1b[0m a long line that wraps past the right edge of an eighty column terminal so the engine has to wrap it onto the next row\r\n",
        b"plain text with tabs\tand\tcolumns\t1234\t5678\r\n",
        b"\x1b[2K\x1b[1G\x1b[36m[=====>      ]\x1b[0m 42%\r\n",
    ];
    let mut out = Vec::with_capacity(SIZE + 64);
    let mut i = 0;
    while out.len() < SIZE {
        out.extend_from_slice(lines[i % lines.len()]);
        i += 1;
    }
    out.extend_from_slice(format!("\r\n{END}\r\n").as_bytes());
    out
}

/// Input goes nowhere.
struct Nowhere;

impl Control for Nowhere {
    fn write(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }

    fn resize(&mut self, _: u16, _: u16) -> io::Result<()> {
        Ok(())
    }
}

#[test]
#[ignore = "release-build throughput gate: cargo test -p sleipnir-flockr --release --test bench -- --ignored"]
fn flockr_bench_throughput() {
    let bytes = output();
    let len = bytes.len();
    let snapshots = Arc::new(AtomicUsize::new(0));
    let (woke_tx, woke) = mpsc::channel::<()>();
    let woke_tx = std::sync::Mutex::new(woke_tx);
    let counted = snapshots.clone();
    let waker: rune::Waker = Arc::new(move || {
        counted.fetch_add(1, Ordering::Relaxed);
        let _ = woke_tx.lock().unwrap().send(());
    });

    let start = Instant::now();
    let source = Source { output: Box::new(io::Cursor::new(bytes)) as Box<dyn Read + Send>, control: Box::new(Nowhere) };
    let term = Terminal::new(source, 80, 24, waker);
    let deadline = start + Duration::from_secs(60);
    let mut ended = false;
    loop {
        ended |= term.take_events().contains(&TermEvent::Exited);
        if ended && term.snapshot().text().contains(END) {
            break;
        }
        assert!(Instant::now() < deadline, "the terminal never showed the end of its output");
        let _ = woke.recv_timeout(Duration::from_millis(5));
    }
    let took = start.elapsed();
    let mib_s = len as f64 / (1024.0 * 1024.0) / took.as_secs_f64();
    println!("flockr_bench_throughput: {} MiB in {took:.2?} ({mib_s:.0} MiB/s), {} snapshots", len >> 20, snapshots.load(Ordering::Relaxed));
    assert!(took <= BUDGET, "64 MiB took {took:?}, over the {BUDGET:?} budget");
}
