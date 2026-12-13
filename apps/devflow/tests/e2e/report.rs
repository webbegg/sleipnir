//! What the live run keeps: the timeline (every change, permission, form and click, flushed per
//! line and printed live), the findings, and at the end `REPORT.md` and the dumps in `out/`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use sleipnir_devflow::client::Client;
use sleipnir_devflow::flows::{self, Key, flow_of};
use sleipnir_devflow::session::export;
use sleipnir_devflow::session::saved::FlowRecord;
use sleipnir_devflow::{Conn, State};

use super::fixture::git;

/// Something the run found worth a person's look: a production bug, a prompt problem, a gate
/// that refused, a nudge the scripted user had to give.
pub struct Finding {
    pub phase: &'static str,
    pub kind: &'static str,
    pub text: String,
}

/// The timeline and the findings.
pub struct Log {
    file: Option<File>,
    pub started: Instant,
    /// The phase the run is in, as the timeline names it.
    pub phase: &'static str,
    pub findings: Vec<Finding>,
}

/// `d` as `12m03s`.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}m{:02}s", s / 60, s % 60)
}

/// `text` on one line, cut to `max` characters.
pub fn short(text: &str, max: usize) -> String {
    let one = text.replace('\n', " ⏎ ");
    if one.chars().count() <= max { one } else { format!("{}…", one.chars().take(max).collect::<String>()) }
}

impl Log {
    /// A timeline in `<out>/timeline.log`.
    pub fn new(out: &Path) -> Log {
        let file = File::create(out.join("timeline.log")).map_err(|e| eprintln!("devflow e2e: no timeline.log: {e}")).ok();
        Log { file, started: Instant::now(), phase: "setup", findings: Vec::new() }
    }

    /// One timeline line, `[+12m03s] [phase] text`: written, flushed, and printed to stderr.
    pub fn line(&mut self, text: impl AsRef<str>) {
        let line = format!("[+{}] [{}] {}", clock(self.started.elapsed()), self.phase, text.as_ref());
        eprintln!("{line}");
        if let Some(file) = self.file.as_mut() {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
    }

    /// A finding of `kind`, also put on the timeline.
    pub fn finding(&mut self, kind: &'static str, text: impl Into<String>) {
        let text = text.into();
        self.line(format!("FINDING {kind}: {text}"));
        self.findings.push(Finding { phase: self.phase, kind, text });
    }
}

// --- the observer ---

/// What the observer saw last, by name.
#[derive(Default)]
pub struct Observer {
    last: BTreeMap<String, String>,
}

impl Observer {
    /// Puts every change since the last look on the timeline. Whether anything changed.
    pub fn observe(&mut self, st: &State, key: Option<&Key>, log: &mut Log) -> bool {
        let now = snapshot(st, key);
        let mut changed = false;
        for (name, value) in &now {
            if self.last.get(name) != Some(value) {
                changed = true;
                match self.last.get(name) {
                    Some(old) => log.line(format!("{name}: {} → {}", short(old, 160), short(value, 300))),
                    None => log.line(format!("{name}: {}", short(value, 300))),
                }
            }
        }
        for name in self.last.keys().filter(|n| !now.contains_key(*n)) {
            changed = true;
            log.line(format!("{name}: gone"));
        }
        self.last = now;
        changed
    }
}

/// How the connection reads on the timeline.
pub fn conn_text(conn: &Option<Conn>) -> String {
    match conn {
        None => "none".to_owned(),
        Some(Conn::Starting) => "starting".to_owned(),
        Some(Conn::Connected { version, address }) => format!("connected to opencode {version} at {address}"),
        Some(Conn::Problem(p)) => format!("problem: {p:?}"),
        Some(Conn::Stopped { tail }) => format!("stopped: {}", tail.lines().last().unwrap_or("")),
    }
}

/// Everything the timeline follows, by name.
fn snapshot(st: &State, key: Option<&Key>) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    let mut put = |name: &str, value: String| {
        m.insert(name.to_owned(), value);
    };
    put("conn", conn_text(&st.conn));
    if let Some(e) = &st.flows.error {
        put("flows.error", e.clone());
    }
    let errors = &st.flows.form.errors;
    if *errors != Default::default() {
        put("form.errors", format!("{errors:?}"));
    }
    for ui in st.sessions.list.values() {
        let mut value = format!("{:?}", ui.state);
        if !ui.requests.is_empty() {
            let _ = write!(value, ", {} permission request(s)", ui.requests.len());
        }
        if !ui.forms.is_empty() {
            let _ = write!(value, ", {} form(s)", ui.forms.len());
        }
        put(&format!("session {} [{}]", ui.label, ui.id), value);
    }
    let Some(key) = key else { return m };
    if let Some(f) = flow_of(&st.sessions.saved, key) {
        put("flow.phase", format!("{:?}", f.phase));
        put("flow.line", flows::line(Some(f), st.flows.docs.get(key)).text());
        if let Some(w) = &f.waiting {
            put("flow.waiting", w.clone());
        }
        if let Some(b) = &f.integration_branch {
            put("flow.integration", b.clone());
        }
        put("flow.base_sha", f.base_sha.clone());
        if f.fix_round > 0 {
            put("flow.fix_round", f.fix_round.to_string());
        }
        if !f.merge_queue.is_empty() {
            put("flow.merge_queue", f.merge_queue.join(", "));
        }
        if f.merge_paused {
            put("flow.merge_paused", "yes".to_owned());
        }
        for t in &f.tickets {
            put(&format!("ticket {}", t.id), format!("{:?}{}", t.state, t.reason.as_ref().map(|r| format!(" ({r})")).unwrap_or_default()));
        }
    }
    if let Some(doc) = st.flows.docs.get(key) {
        put("FLOW.md status", doc.status().map_or("?", |s| s.as_str()).to_owned());
        for r in doc.route() {
            put(&format!("route {:02} {}", r.number, r.phase.trim()), format!("{} / {}", r.decision.trim(), r.state.trim()));
        }
    }
    if let Some(plan) = st.flows.plans.get(key) {
        let t = &plan.tickets;
        put(
            "plan",
            format!(
                "spec {}, tickets {:?}, unreadable {:?}, cycles {:?}, duplicates {:?}",
                if plan.spec.is_some() { "written" } else { "none" },
                t.list.iter().map(|t| t.file.clone()).collect::<Vec<_>>(),
                t.unreadable,
                t.cycles,
                t.duplicates
            ),
        );
    }
    if let Some(b) = st.flows.boards.get(key) {
        if let Some(e) = &b.error {
            put("board.error", e.clone());
        }
        if let Some(e) = &b.plan_error {
            put("board.plan_error", format!("{e:?}"));
        }
        if !b.kept.is_empty() {
            put("board.kept", format!("{:?}", b.kept));
        }
    }
    if let Some(r) = st.flows.reviews.get(key) {
        put("review.load", format!("{:?}", r.load));
        if let Some(e) = &r.error {
            put("review.error", e.clone());
        }
        if let Some(c) = &r.cleanup {
            put("review.cleanup", format!("{c:?}"));
        }
        if !r.merged.is_empty() {
            put("review.merged", format!("{:?}", r.merged));
        }
    }
    m
}

// --- the report ---

/// How the run ended.
pub struct Outcome {
    /// It did what was asked (the whole flow, or up to `DEVFLOW_E2E_STOP_AFTER`).
    pub ok: bool,
    /// The last phase it was in.
    pub phase: &'static str,
    /// Why it stopped, when it did not finish.
    pub why: Option<String>,
    /// Each phase run: its name, how long it took and how it ended.
    pub phases: Vec<(&'static str, Duration, String)>,
}

/// The run's flow record, if it made one.
pub fn record<'a>(st: &'a State, key: Option<&Key>) -> Option<&'a FlowRecord> {
    key.and_then(|k| flow_of(&st.sessions.saved, k))
}

/// `REPORT.md` in `out`.
pub fn write_report(out: &Path, st: &State, key: Option<&Key>, outcome: &Outcome, log: &Log, head: &str, dumped: &[String]) {
    let mut r = String::new();
    let _ = writeln!(r, "# Devflow live end-to-end run\n");
    let verdict = if outcome.ok { "**success**".to_owned() } else { format!("**stopped** in `{}`", outcome.phase) };
    let _ = writeln!(r, "- Outcome: {verdict}{}", outcome.why.as_ref().map(|w| format!(": {w}")).unwrap_or_default());
    let _ = writeln!(r, "- Took {}, {} finding(s).", clock(log.started.elapsed()), log.findings.len());
    r.push_str(head);
    let flow = record(st, key);
    if let Some(f) = flow {
        let line = flows::line(Some(f), key.and_then(|k| st.flows.docs.get(k))).text();
        let _ = writeln!(r, "- Flow `{}`: phase {:?}, \"{line}\", waiting {:?}.", f.slug, f.phase, f.waiting);
    }
    let _ = writeln!(r, "\n## Phases\n\n| phase | took | result |\n| --- | --- | --- |");
    for (name, took, result) in &outcome.phases {
        let _ = writeln!(r, "| {name} | {} | {} |", clock(*took), short(result, 200).replace('|', "\\|"));
    }
    if let Some(f) = flow {
        let _ = writeln!(r, "\n## Tickets\n\n| id | state | reason |\n| --- | --- | --- |");
        for t in &f.tickets {
            let _ = writeln!(r, "| {} | {:?} | {} |", t.id, t.state, t.reason.as_deref().unwrap_or(""));
        }
        let _ = writeln!(r, "\n## Sessions\n\n| # | role | ticket | state | id |\n| --- | --- | --- | --- | --- |");
        for (i, s) in f.sessions.iter().enumerate() {
            let state = st.sessions.list.get(&s.id).map(|ui| format!("{:?}", ui.state)).unwrap_or_else(|| s.state.clone());
            let _ = writeln!(r, "| {:02} | {} | {} | {} | {} |", i + 1, s.role.key(), s.ticket.as_deref().unwrap_or(""), short(&state, 120), s.id);
        }
    }
    if let Some(k) = key {
        let _ = writeln!(r, "\n## Board and review\n");
        if let Some(b) = st.flows.boards.get(k) {
            let _ = writeln!(r, "- Board error: {:?}; plan error: {:?}; kept: {:?}", b.error, b.plan_error, b.kept);
        }
        if let Some(v) = st.flows.reviews.get(k) {
            let _ = writeln!(r, "- Review load: {:?}; error: {:?}; cleanup: {:?}", v.load, v.error, v.cleanup);
        }
    }
    let _ = writeln!(r, "\n## Findings ({})\n", log.findings.len());
    for (i, f) in log.findings.iter().enumerate() {
        let _ = writeln!(r, "{}. [{}] **{}**: {}", i + 1, f.phase, f.kind, f.text);
    }
    let _ = writeln!(
        r,
        "\n## Files\n\n`timeline.log`, `REPORT.md`, `sessions/`, `flows.json`, `devflow.json`, `scratch/`, `git.txt`, `server.log`, `process.log`."
    );
    if !dumped.is_empty() {
        let _ = writeln!(r, "\nWhat could not be saved:\n");
        dumped.iter().for_each(|d| r.push_str(&format!("- {d}\n")));
    }
    if let Err(e) = std::fs::write(out.join("REPORT.md"), r) {
        eprintln!("devflow e2e: no REPORT.md: {e}");
    }
}

// --- the dumps ---

/// What the dumps read from.
pub struct Dump<'a> {
    pub out: &'a Path,
    pub data: &'a Path,
    pub repo: &'a Path,
    /// `main`'s sha when the repo was made.
    pub main_sha: &'a str,
    pub client: Option<Client>,
    pub server_log: String,
}

/// Saves the sessions, the files and git's view in `out`. Returns what could not be saved.
pub fn dump(d: &Dump, flow: Option<&FlowRecord>) -> Vec<String> {
    let mut failed = Vec::new();
    let mut keep = |what: &str, r: Result<(), String>| {
        if let Err(e) = r {
            failed.push(format!("{what}: {e}"));
        }
    };
    keep("server.log", std::fs::write(d.out.join("server.log"), &d.server_log).map_err(|e| e.to_string()));
    for (from, to) in [("flows.json", "flows.json"), ("devflow.json", "devflow.json"), ("logs/process.log", "process.log")] {
        let src = d.data.join(from);
        if src.exists() {
            keep(to, std::fs::copy(&src, d.out.join(to)).map(|_| ()).map_err(|e| e.to_string()));
        }
    }
    let Some(flow) = flow else { return failed };
    let scratch = d.repo.join(".scratch").join(&flow.slug);
    keep("scratch", copy_tree(&scratch, &d.out.join("scratch").join(&flow.slug)));
    keep("git.txt", std::fs::write(d.out.join("git.txt"), git_text(d, flow)).map_err(|e| e.to_string()));
    match &d.client {
        Some(client) => {
            keep("sessions (markdown)", export::export_sessions(client, d.out, flow).map(|_| ()).map_err(|e| e.to_string()));
            // The raw JSON goes there even when the export failed before making the folder.
            keep("sessions/", std::fs::create_dir_all(d.out.join(export::SESSIONS_DIR)).map_err(|e| e.to_string()));
            for (i, s) in flow.sessions.iter().enumerate() {
                let name = format!("{:02}-{}.json", i + 1, s.role.key());
                let raw =
                    client.all_messages(&s.id).map_err(|e| e.to_string()).and_then(|m| serde_json::to_string_pretty(&m).map_err(|e| e.to_string()));
                keep(&name, raw.and_then(|text| std::fs::write(d.out.join(export::SESSIONS_DIR).join(&name), text).map_err(|e| e.to_string())));
            }
        }
        None => keep("sessions", Err("no server to read them from".to_owned())),
    }
    failed
}

/// Copies the folder `from` to `to`: its folders and regular files, no symlinks.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let (path, kind) = (entry.path(), entry.file_type().map_err(|e| e.to_string())?);
        if kind.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()))?;
        } else if kind.is_file() {
            std::fs::copy(&path, to.join(entry.file_name())).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The repo as git sees it: every branch's log, the worktrees and their status, and the flow's
/// diff against its base.
fn git_text(d: &Dump, flow: &FlowRecord) -> String {
    let mut t = String::new();
    let mut run = |dir: &Path, args: &[&str]| {
        let _ = writeln!(t, "$ git -C {} {}\n{}\n", dir.display(), args.join(" "), git(dir, args).unwrap_or_else(|e| e));
    };
    run(d.repo, &["log", "--all", "--graph", "--oneline", "--decorate"]);
    run(d.repo, &["worktree", "list"]);
    let list = git(d.repo, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    for dir in list.lines().filter_map(|l| l.strip_prefix("worktree ")) {
        run(Path::new(dir), &["status", "--short", "--branch"]);
    }
    let base = if flow.base_sha.is_empty() { d.main_sha.to_owned() } else { flow.base_sha.clone() };
    if let Some(integration) = &flow.integration_branch {
        let range = format!("{base}...{integration}");
        run(d.repo, &["diff", "--stat", &range]);
        run(d.repo, &["diff", &range]);
    }
    t
}
