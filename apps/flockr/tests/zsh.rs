//! The zsh integration on a real PTY: `zsh -l -i` through the wrapper with a fake home reports
//! its folder (OSC 7), runs the user's own startup files, and hands `ZDOTDIR` and `HISTFILE`
//! back to the user (`scripts/check osc7`). Skipped where there is no `/bin/zsh`.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sleipnir_flockr::host::{Gate, Host, RunRequest, zsh};

const ZSH: &str = "/bin/zsh";

/// A fresh folder under the temp dir, removed first if a run left it.
fn fresh(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("flockr-zsh-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes the four startup files into `dir`, each saying it ran.
fn startup_files(dir: &Path) {
    for file in ["zshenv", "zprofile", "zshrc", "zlogin"] {
        std::fs::write(dir.join(format!(".{file}")), format!("print -r -- ran:{file}\n")).unwrap();
    }
}

/// Runs `zsh -l -i` through the wrapper with `home` as `$HOME` and `user_zdotdir` as the user's
/// own `ZDOTDIR`, types `script`, and returns what it printed once `done` holds (or 20 s pass).
fn session(home: &Path, user_zdotdir: Option<&Path>, script: &str, done: impl Fn(&str) -> bool) -> String {
    let wrapper = zsh::install(&home.join("app")).unwrap();
    let mut env = zsh::env(&wrapper, user_zdotdir.map(|z| z.to_string_lossy().into_owned()));
    env.push(("HOME".into(), home.to_string_lossy().into_owned()));
    let host = Host::new(Gate::Open, Box::new(|| {}));
    let req = RunRequest { argv: vec![ZSH.into(), "-l".into(), "-i".into()], env, cwd: Some(home.to_owned()), cols: 120, rows: 40 };
    let addr = host.run(req).unwrap();
    let source = host.attach(&addr).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut output = source.output;
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n @ 1..) = output.read(&mut buf) {
            if tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut control = source.control;
    control.write(script.as_bytes()).unwrap();
    let mut seen = Vec::new();
    let end = Instant::now() + Duration::from_secs(20);
    while !done(&String::from_utf8_lossy(&seen)) && Instant::now() < end {
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(50)) {
            seen.extend(chunk);
        }
    }
    host.close_all();
    String::from_utf8_lossy(&seen).into_owned()
}

fn osc7(path: &str) -> String {
    format!("\x1b]7;file://{}{path}\x07", hostname())
}

/// zsh's `$HOST`, as the wrapper prints it.
fn hostname() -> String {
    let out = std::process::Command::new(ZSH).args(["-f", "-c", "print -rn -- $HOST"]).output().unwrap();
    String::from_utf8(out.stdout).unwrap()
}

/// The user has no `ZDOTDIR` (most macOS users): their files are read from `$HOME`, `ZDOTDIR`
/// ends unset, and history stays in `$HOME`.
#[test]
fn flockr_host_zsh_osc7_without_a_user_zdotdir() {
    if !Path::new(ZSH).exists() {
        return;
    }
    let home = fresh("plain");
    startup_files(&home);
    std::fs::create_dir(home.join("a b")).unwrap();
    let out = session(&home, None, "cd /tmp\rcd ~/'a b'\rprint -r -- \"Z=[$ZDOTDIR] H=[$HISTFILE] F=[${FLOCKR_USER_ZDOTDIR-unset}]\"\r", |o| {
        o.contains("F=[unset]")
    });
    assert!(out.contains(&osc7("/tmp")), "{out:?}");
    assert!(out.contains(&osc7(&format!("{}/a%20b", home.display()))), "{out:?}");
    for file in ["zshenv", "zprofile", "zshrc", "zlogin"] {
        assert!(out.contains(&format!("ran:{file}")), "{file}: {out:?}");
    }
    assert!(out.contains("Z=[] "), "ZDOTDIR is unset: {out:?}");
    let history = format!("H=[{}/.zsh_history]", home.display());
    assert!(out.contains(&history) || out.contains("H=[]"), "HISTFILE is the user's: {out:?}");
    let _ = std::fs::remove_dir_all(&home);
}

/// The user's own `ZDOTDIR` (inside the fake home): their files are read from it, and
/// `ZDOTDIR` and `HISTFILE` point into it.
#[test]
fn flockr_host_zsh_osc7_with_a_user_zdotdir() {
    if !Path::new(ZSH).exists() {
        return;
    }
    let home = fresh("zdotdir");
    let zdotdir = home.join("config").join("zsh");
    std::fs::create_dir_all(&zdotdir).unwrap();
    startup_files(&zdotdir);
    let out = session(&home, Some(&zdotdir), "cd /tmp\rprint -r -- \"Z=[$ZDOTDIR] H=[$HISTFILE] ${:-do}ne\"\r", |o| o.contains("] done"));
    assert!(out.contains(&osc7("/tmp")), "{out:?}");
    for file in ["zshenv", "zprofile", "zshrc", "zlogin"] {
        assert!(out.contains(&format!("ran:{file}")), "{file}: {out:?}");
    }
    assert!(out.contains(&format!("Z=[{}]", zdotdir.display())), "{out:?}");
    let history = format!("H=[{}/.zsh_history]", zdotdir.display());
    assert!(out.contains(&history) || out.contains("H=[]"), "HISTFILE is the user's: {out:?}");
    let _ = std::fs::remove_dir_all(&home);
}
