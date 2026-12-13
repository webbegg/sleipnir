//! The rig: Devflow's runtime started on the real start path (`live::start`, the INGEST drain on
//! every frame), the pump that drives it phase by phase with the scripted user, the invariant
//! checks after each phase, and the end: the dumps and the report while the server still runs,
//! then the close that ends it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use rune::Runtime;
use sleipnir_devflow::config::Role;
use sleipnir_devflow::flows::Key;
use sleipnir_devflow::live::{Live, StartInputs};
use sleipnir_devflow::session::hub::Action as SessionAction;
use sleipnir_devflow::session::saved::{self, Phase};
use sleipnir_devflow::sidecar::env::{self, ProbeCmd};
use sleipnir_devflow::{Conn, State};
use sleipnir_shell::App;

use super::fixture::{self, Root, git, knob};
use super::report::{self, Dump, Log, Observer, Outcome, clock, short};
use super::support;
use super::user::{User, state, with};

/// Nothing changed anywhere for this long: the run is stuck.
const STALL: Duration = Duration::from_secs(10 * 60);
/// The whole run's limit.
const OVERALL: Duration = Duration::from_secs(120 * 60);
/// How often the timeline says the run is alive.
const HEARTBEAT: Duration = Duration::from_secs(60);

/// What a phase's check says after a frame.
pub enum Check {
    Wait,
    /// The phase is over; what it ended with.
    Done(String),
    /// The flow cannot go on; why.
    Stop(String),
}

/// The run stopped in `phase` because `why`.
#[derive(Debug)]
pub struct Stopped {
    pub phase: &'static str,
    pub why: String,
}

/// The live run.
pub struct Rig {
    pub rt: Runtime<App>,
    pub root: Root,
    pub log: Log,
    pub user: User,
    observer: Observer,
    /// The run's flow, once made.
    pub key: Option<Key>,
    /// `main`'s sha when the repo was made.
    pub main_sha: String,
    /// The timeouts' factor (`DEVFLOW_E2E_SLOW`).
    slow: f64,
    pub phases: Vec<(&'static str, Duration, String)>,
    /// The server's pid, once it runs.
    pid: Option<u32>,
    last_change: Instant,
    last_beat: Instant,
    /// The findings the invariants already made, so each is made once.
    seen: Vec<String>,
    closed: bool,
}

impl Rig {
    /// The run's folders, its repo and settings, and Devflow started on them.
    pub fn start() -> Rig {
        let root = Root::new();
        eprintln!("devflow e2e: out/ is {}", root.out.display());
        let log = Log::new(&root.out);
        let main_sha = fixture::make_repo(&root.repo);
        let settings = fixture::settings();
        settings.save(&root.data).unwrap();
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        let user = User::new(&root.root, &settings.skills_path(&home));
        if let Err(e) = sleipnir_shell::log::setup(&root.data) {
            eprintln!("devflow e2e: no process.log: {e}");
        }
        let mut process_env = env::process_env();
        if knob("DEVFLOW_E2E_USER_CONFIG").is_none() {
            // The user's global opencode config does not apply; their stored credential does.
            process_env.retain(|(k, _)| k != "OPENCODE_CONFIG_DIR");
            process_env.push(("OPENCODE_CONFIG_DIR".into(), root.config.clone().into()));
        }
        let shell = std::env::var_os("SHELL");
        let inputs = StartInputs { data_dir: root.data.clone(), home, process_env, probe: ProbeCmd::login_shell(shell.as_deref()) };
        let mut rt = support::devflow();
        support::start(&mut rt, inputs);
        let slow = knob("DEVFLOW_E2E_SLOW").and_then(|s| s.parse::<f64>().ok()).filter(|f| *f > 0.0).unwrap_or(1.0);
        let mut rig = Rig {
            rt,
            root,
            log,
            user,
            observer: Observer::default(),
            key: None,
            main_sha,
            slow,
            phases: Vec::new(),
            pid: None,
            last_change: Instant::now(),
            last_beat: Instant::now(),
            seen: Vec::new(),
            closed: false,
        };
        rig.log.line(format!("run folder {}; models {:?}", rig.root.root.display(), settings.models));
        rig
    }

    /// Devflow's state.
    pub fn state(&self) -> &State {
        state(&self.rt)
    }

    /// Runs frames, the scripted user and `check` until the check says the phase is over or the
    /// flow cannot go on, a limit passes (`limit`, the stall, the whole run's), opencode stops,
    /// or the user gives up. The invariants are checked at the end.
    pub fn pump(&mut self, phase: &'static str, limit: Duration, mut check: impl FnMut(&mut Runtime<App>, &mut Log) -> Check) -> Result<(), Stopped> {
        self.log.phase = phase;
        let limit = limit.mul_f64(self.slow);
        let begun = Instant::now();
        self.log.line(format!("phase {phase} begins (limit {})", clock(limit)));
        let result = loop {
            self.rt.frame(0.05);
            self.user.key.clone_from(&self.key);
            self.user.step(&mut self.rt, &mut self.log);
            let now = Instant::now();
            if self.observer.observe(state(&self.rt), self.key.as_ref(), &mut self.log) {
                self.last_change = now;
            }
            if self.pid.is_none()
                && let Some(pid) = self.state().live.as_ref().and_then(Live::pid)
            {
                self.pid = Some(pid);
                eprintln!("devflow e2e: opencode serve pid {pid} (if it is left behind: kill -TERM -{pid})");
                self.log.line(format!("opencode serve pid {pid}"));
            }
            if let Some(why) = self.user.stop.take() {
                break Err(why);
            }
            match check(&mut self.rt, &mut self.log) {
                Check::Done(what) => break Ok(what),
                Check::Stop(why) => break Err(why),
                Check::Wait => {}
            }
            if phase != "connect"
                && let Some(Conn::Stopped { .. } | Conn::Problem(_)) = &self.state().conn
            {
                let tail = self.state().live.as_ref().map(Live::stderr_tail).unwrap_or_default();
                break Err(format!("opencode is not running ({}); stderr: {}", report::conn_text(&self.state().conn), short(&tail, 600)));
            }
            if now >= begun + limit {
                break Err(format!("timed out after {}", clock(limit)));
            }
            if now.duration_since(self.last_change) >= STALL.mul_f64(self.slow) {
                break Err(format!("stalled: nothing changed for {}", clock(now.duration_since(self.last_change))));
            }
            if self.log.started.elapsed() >= OVERALL.mul_f64(self.slow) {
                break Err(format!("the whole run passed its limit of {}", clock(OVERALL.mul_f64(self.slow))));
            }
            if now.duration_since(self.last_beat) >= HEARTBEAT {
                self.last_beat = now;
                let beat = self.heartbeat(begun);
                self.log.line(beat);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let took = begun.elapsed();
        let text = match &result {
            Ok(what) => format!("done: {what}"),
            Err(why) => format!("stopped: {why}"),
        };
        self.log.line(format!("phase {phase} {text} ({})", clock(took)));
        self.phases.push((phase, took, text));
        self.invariants(phase);
        result.map(drop).map_err(|why| Stopped { phase, why })
    }

    fn heartbeat(&self, begun: Instant) -> String {
        let st = self.state();
        let busy: Vec<String> =
            st.sessions.list.values().filter(|ui| ui.state.is_active()).map(|ui| format!("{} {:?}", ui.label, ui.state)).collect();
        format!("heartbeat: {} in this phase, {} in all; busy: {busy:?}", clock(begun.elapsed()), clock(self.log.started.elapsed()))
    }

    /// A finding made once per text.
    fn once(&mut self, kind: &'static str, text: String) {
        if !self.seen.contains(&text) {
            self.seen.push(text.clone());
            self.log.finding(kind, text);
        }
    }

    /// After each phase: `main` has not moved; before the build nothing in the project changed
    /// (outside `.scratch/`, which is ignored, and but for what planning's skills may write:
    /// [`planning_writes`]) and no branch was made; `flows.json` holds what
    /// memory holds.
    fn invariants(&mut self, phase: &'static str) {
        let repo = self.root.repo.clone();
        match git(&repo, &["rev-parse", "main"]) {
            Ok(sha) if sha != self.main_sha => self.once("invariant", format!("main moved from {} to {sha}", self.main_sha)),
            Ok(_) => {}
            Err(e) => self.once("invariant", format!("can't read main: {e}")),
        }
        let before_build = self.key.as_ref().and_then(|k| report::record(self.state(), Some(k))).is_none_or(|f| f.integration_branch.is_none());
        if before_build {
            let status = git(&repo, &["status", "--porcelain", "--untracked-files=all"]).unwrap_or_else(|e| e);
            let status: Vec<&str> = status.lines().filter(|l| !planning_writes(l)).collect();
            let status = status.join("\n");
            if !status.is_empty() {
                self.once("invariant", format!("the project changed before the build: {}", short(&status, 400)));
            }
            let branches = git(&repo, &["branch", "--list", "--format=%(refname:short)"]).unwrap_or_else(|e| e);
            if branches.lines().any(|b| b != "main") {
                self.once("invariant", format!("branches were made before the build: {}", short(&branches, 300)));
            }
        }
        if phase != "connect" {
            match saved::load(&self.root.data) {
                Ok(file) if file != self.state().sessions.saved => {
                    let text = format!(
                        "flows.json differs from memory: file {:?} / memory {:?}",
                        short(&format!("{file:?}"), 300),
                        short(&format!("{:?}", self.state().sessions.saved), 300)
                    );
                    self.once("invariant", text);
                }
                Ok(_) => {}
                Err(e) => self.once("invariant", format!("flows.json can't be read: {e}")),
            }
        }
    }

    /// The dumps and `REPORT.md`, while the server still runs (the sessions are read from it).
    pub fn finish(&mut self, outcome: &Outcome) {
        self.log.phase = "report";
        self.log.line(format!("writing the report in {}", self.root.out.display()));
        let st = state(&self.rt);
        let live = st.live.as_ref();
        let dump = Dump {
            out: &self.root.out,
            data: &self.root.data,
            repo: &self.root.repo,
            main_sha: &self.main_sha,
            client: live.and_then(Live::client),
            server_log: live.map(Live::stderr_tail).unwrap_or_default(),
        };
        let flow = report::record(st, self.key.as_ref());
        let failed = catch_unwind(AssertUnwindSafe(|| report::dump(&dump, flow))).unwrap_or_else(|_| vec!["the dump panicked".to_owned()]);
        let s = &st.settings;
        let mut head = format!("- Run folder: `{}`\n", self.root.root.display());
        head += &format!("- Stop after: `{}`; review: `{}`\n", knob("DEVFLOW_E2E_STOP_AFTER").unwrap_or_else(|| "retro".into()), review_mode());
        let pid = self.pid.map_or_else(|| "none".to_owned(), |p| p.to_string());
        head += &format!("- opencode `{}`, skills `{}`, server pid {pid}\n", s.opencode_path, s.skills_dir);
        let models: Vec<String> = Role::ALL.iter().map(|r| format!("{} {}", r.key(), s.models.get(*r))).collect();
        head += &format!("- Models: {}\n", models.join(", "));
        head += &format!("- Nudges sent: {}\n", self.user.nudges());
        report::write_report(&self.root.out, st, self.key.as_ref(), outcome, &self.log, &head, &failed);
    }

    /// After the report: Stop (as the composer's button does) on every session still running, so
    /// a run that ended early leaves no model call going, and up to 10 s for them to end. A
    /// session prompted a moment ago is given 3 s to show it runs first.
    pub fn quiesce(&mut self) {
        let settle = |rt: &mut Runtime<App>, secs: u64, until_idle: bool| {
            let until = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < until && !(until_idle && !state(rt).sessions.list.values().any(|ui| ui.state.is_active())) {
                rt.frame(0.05);
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        settle(&mut self.rt, 3, false);
        let busy: Vec<String> = self.state().sessions.list.values().filter(|ui| ui.state.is_active()).map(|ui| ui.id.clone()).collect();
        if busy.is_empty() {
            return;
        }
        self.log.line(format!("stopping {} running session(s) before the close: {busy:?}", busy.len()));
        with(&mut self.rt, |st| st.sessions.actions.extend(busy.into_iter().map(|session| SessionAction::Stop { session })));
        settle(&mut self.rt, 10, true);
        let left: Vec<String> = self.state().sessions.list.values().filter(|ui| ui.state.is_active()).map(|ui| ui.label.clone()).collect();
        self.log.line(format!("still running at the close: {left:?}"));
    }

    /// Ends the server (the app's close hook) and checks it is gone. Once.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        support::close(&mut self.rt);
        let Some(pid) = self.pid else { return };
        let alive = Command::new("ps").args(["-p", &pid.to_string()]).output().is_ok_and(|o| o.status.success());
        if alive {
            self.log.finding("close", format!("opencode serve (pid {pid}) is still running after the close hook"));
        } else {
            self.log.line(format!("opencode serve (pid {pid}) is gone"));
        }
    }

    /// The flow's phase, if it has a flow.
    pub fn phase(&self) -> Option<Phase> {
        report::record(self.state(), self.key.as_ref()).map(|f| f.phase)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.close();
    }
}

/// Whether a `git status --porcelain` line is something planning's prompt lets its skills write
/// in the project before the build: an untracked `GLOSSARY.md`, `CONTEXT.md` or file under
/// `docs/adr/`.
fn planning_writes(line: &str) -> bool {
    line.strip_prefix("?? ").is_some_and(|path| matches!(path, "GLOSSARY.md" | "CONTEXT.md") || path.starts_with("docs/adr/"))
}

/// `DEVFLOW_E2E_REVIEW`: `comment` (the default) or `none`.
pub fn review_mode() -> String {
    knob("DEVFLOW_E2E_REVIEW").unwrap_or_else(|| "comment".to_owned())
}
