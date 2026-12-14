//! The live end-to-end driver: one whole Devflow flow, unattended, on a real `opencode serve`
//! and real model calls, through the app's own start path and state, with no window. A
//! scripted user ([`user`]) clicks what a person would; every change, permission, form and click
//! goes on a timeline; the run ends with a report. Findings are the product: when the flow can't
//! go on, the run stops with the phase and the reason, and works around nothing.
//!
//! The phases: connect → new flow → research → planning → start build → build → code review →
//! fix round → retro. The target is a throwaway crate, `tally`, in a fresh git repo; the request
//! asks for word and character counts in at most three tickets ([`fixture`]).
//!
//! It makes live model calls on the user's `claude-agent` credential, so it is ignored and run by
//! hand, with nobody present:
//!
//! ```text
//! cargo test -p sleipnir-devflow --test e2e_live -- --ignored --nocapture
//! ```
//!
//! The `out/` folder's path is printed at the start and at the end (stderr), and each timeline
//! line as it happens, with a heartbeat every minute. `out/` holds `timeline.log`, `REPORT.md`,
//! `sessions/` (each session as Markdown and its raw messages as JSON), `flows.json`,
//! `devflow.json`, `scratch/<slug>/` (the flow's `.scratch` folder), `git.txt`, `server.log` and
//! `process.log`. Nothing of the run is deleted. The opencode sessions stay in the user's
//! opencode data store (isolating it would hide the credential too).
//!
//! Knobs (env vars, all optional):
//!
//! - `DEVFLOW_E2E_STOP_AFTER=<phase>`: `connect`, `create`, `research`, `planning`, `build`,
//!   `review`, `fix` or `retro` (the default: the whole flow). The run ends, successfully, after
//!   that phase, and the report is still written. `connect` makes no model call.
//! - `DEVFLOW_E2E_ROOT=<dir>`: where the run's folder `<unix-seconds>/` is made (default
//!   `$TMPDIR/devflow-e2e`). It holds `repo/`, `data/`, `config/` and `out/`.
//! - `DEVFLOW_E2E_OPENCODE=<path>`: the opencode binary (default `~/.opencode/bin/opencode`).
//! - `DEVFLOW_E2E_SKILLS=<dir>`: the marcsh-matt skills folder (default Devflow's,
//!   `~/.marcsh/packs/webbegg/marcsh-matt/skills`). Without one there, the connect phase stops.
//! - `DEVFLOW_E2E_MODEL=<provider/model>`: one model for every role (default
//!   `claude-agent/haiku` for research, fix and retro, `claude-agent/sonnet` for the rest).
//! - `DEVFLOW_E2E_REVIEW=comment|none`: `comment` (the default) adds one line comment on the
//!   review screen and sends it to a fix round; `none` goes straight to the retro.
//! - `DEVFLOW_E2E_SLOW=<factor>`: scales every timeout (default 1: connect 1 min, new flow 30 s,
//!   research 10 min, planning 25 min, start build 1 min, build 40 min, code review 15 min, fix
//!   round 20 min, retro 10 min; 10 min with no change anywhere is a stall; 120 min in all).
//! - `DEVFLOW_E2E_USER_CONFIG=1`: the server reads the user's global opencode config, as the app
//!   does; by default `OPENCODE_CONFIG_DIR` is an empty folder of the run's.
//!
//! Notifications are off. If the test is killed hard, end the server by the pid it printed
//! (`kill -TERM -<pid>`).

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "e2e/fixture.rs"]
mod fixture;
#[path = "e2e/report.rs"]
mod report;
#[path = "e2e/rig.rs"]
mod rig;
mod support;
#[path = "e2e/user.rs"]
mod user;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Duration;

use rune::TextEdit;
use sleipnir_devflow::config::Role;
use sleipnir_devflow::flow::review::fix_item;
use sleipnir_devflow::flow::{board, triage};
use sleipnir_devflow::flows::review::{self, Load};
use sleipnir_devflow::flows::{Action, Screen};
use sleipnir_devflow::session::RunState;
use sleipnir_devflow::session::saved::{Phase, TicketState};
use sleipnir_devflow::{Conn, Problem};
use sleipnir_editor::diff::{LineRange, LineRef, Side};

use fixture::{git, knob};
use report::{Outcome, clock, record};
use rig::{Check, Rig, Stopped};
use user::{click, state, with};

/// The phases a run can stop after, in order.
const STAGES: [&str; 8] = ["connect", "create", "research", "planning", "build", "review", "fix", "retro"];

const fn mins(n: u64) -> Duration {
    Duration::from_secs(n * 60)
}

#[test]
#[ignore = "live model calls on the user's claude-agent credential; run by hand"]
fn devflow_e2e_live_whole_flow() {
    let last = knob("DEVFLOW_E2E_STOP_AFTER").unwrap_or_else(|| "retro".to_owned());
    assert!(STAGES.contains(&last.as_str()), "DEVFLOW_E2E_STOP_AFTER={last}: not one of {STAGES:?}");
    let mut rig = Rig::start();
    let ran = catch_unwind(AssertUnwindSafe(|| run(&mut rig, &last)));
    let outcome = match ran {
        Ok(Ok(())) => Outcome { ok: true, phase: rig.log.phase, why: None, phases: rig.phases.clone() },
        Ok(Err(Stopped { phase, why })) => Outcome { ok: false, phase, why: Some(why), phases: rig.phases.clone() },
        Err(panic) => {
            let why = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default();
            rig.log.finding("panic", format!("a panic in phase {}: {why}", rig.log.phase));
            Outcome { ok: false, phase: rig.log.phase, why: Some(format!("panicked: {why}")), phases: rig.phases.clone() }
        }
    };
    rig.finish(&outcome);
    rig.quiesce();
    rig.close();
    let out = rig.root.out.display().to_string();
    eprintln!("devflow e2e: out/ is {out}");
    let findings = rig.log.findings.len();
    assert!(outcome.ok, "stopped in {}: {}; {findings} finding(s); see {out}/REPORT.md", outcome.phase, outcome.why.unwrap_or_default());
    eprintln!("devflow e2e: success through {last} in {}; {findings} finding(s)", clock(rig.log.started.elapsed()));
}

/// One phase of the run.
type Stage = fn(&mut Rig) -> Result<(), Stopped>;

/// The phases up to `last`.
fn run(rig: &mut Rig, last: &str) -> Result<(), Stopped> {
    let review = rig::review_mode() != "none";
    let stages: [(&str, Stage); 8] = [
        ("connect", connect),
        ("create", create),
        ("research", research),
        ("planning", planning),
        ("build", build),
        ("review", code_review),
        ("fix", fix_round),
        ("retro", retro),
    ];
    for (name, stage) in stages {
        if name != "fix" || review {
            stage(rig)?;
        }
        if name == last {
            break;
        }
    }
    Ok(())
}

fn connect(rig: &mut Rig) -> Result<(), Stopped> {
    rig.pump("connect", mins(1), |rt, _| {
        let st = state(rt);
        match &st.conn {
            Some(Conn::Connected { version, address }) => Check::Done(format!("opencode {version} at {address}")),
            Some(Conn::Problem(Problem::MissingSkills { path })) => {
                Check::Stop(format!("there is no skills folder at {}: set DEVFLOW_E2E_SKILLS to the marcsh-matt skills folder", path.display()))
            }
            Some(Conn::Problem(p)) => Check::Stop(format!("a startup check failed: {p:?}")),
            Some(Conn::Stopped { tail }) => Check::Stop(format!("opencode stopped: {}", report::short(tail, 600))),
            _ => Check::Wait,
        }
    })
}

fn create(rig: &mut Rig) -> Result<(), Stopped> {
    let project = rig.root.repo.display().to_string();
    rig.log.phase = "create";
    rig.log.line(format!("new flow: {:?} \"{}\" in {project}", fixture::KIND, fixture::TITLE));
    let asked = with(&mut rig.rt, |st| {
        st.flows.screen = Screen::New;
        let form = &mut st.flows.form;
        form.kind = fixture::KIND;
        form.title = TextEdit::new(fixture::TITLE);
        form.description = TextEdit::new(fixture::REQUEST);
        form.project = TextEdit::new(&project);
        let request = form.submit();
        request.map(|r| st.flows.actions.push(Action::Create(r))).is_some()
    });
    rig.log.line(format!("click: Start ({})", if asked { "the form checked out" } else { "the form refused" }));
    rig.pump("create", Duration::from_secs(30), |rt, _| {
        let st = state(rt);
        if st.flows.form.errors != Default::default() {
            return Check::Stop(format!("the new-flow form says {:?}", st.flows.form.errors));
        }
        match st.sessions.saved.flows.first() {
            Some(f) if f.phase == Phase::Research && f.sessions.iter().any(|s| s.role == Role::Research) => {
                Check::Done(format!("flow {} on {}, research session made", f.slug, f.base_branch))
            }
            _ => Check::Wait,
        }
    })?;
    let f = &rig.state().sessions.saved.flows[0];
    rig.key = Some((f.project.clone(), f.slug.clone()));
    Ok(())
}

fn research(rig: &mut Rig) -> Result<(), Stopped> {
    let key = rig.key.clone().unwrap();
    rig.pump("research", mins(10), move |rt, _| {
        let Some(f) = record(state(rt), Some(&key)) else { return Check::Stop("the flow is gone from flows.json".into()) };
        match (f.phase, &f.waiting) {
            (Phase::Planning, _) => Check::Done("research.md written; planning started".into()),
            (Phase::Research, Some(w)) => Check::Stop(format!("the flow waits: {w}")),
            (Phase::Research, None) => Check::Wait,
            (other, _) => Check::Stop(format!("research went to phase {other:?}")),
        }
    })?;
    let research_md = rig.root.repo.join(".scratch").join(&rig.key.as_ref().unwrap().1).join("research.md");
    if !research_md.exists() {
        rig.log.finding("research", format!("planning started but {} is not there", research_md.display()));
    }
    Ok(())
}

fn planning(rig: &mut Rig) -> Result<(), Stopped> {
    let key = rig.key.clone().unwrap();
    rig.pump("planning", mins(25), move |rt, _| {
        let st = state(rt);
        let Some(f) = record(st, Some(&key)) else { return Check::Stop("the flow is gone from flows.json".into()) };
        let line = sleipnir_devflow::flows::line(Some(f), st.flows.docs.get(&key)).text();
        match f.phase {
            Phase::Build if st.flows.boards.contains_key(&key) => Check::Done("tickets done; the board is up".into()),
            Phase::Build | Phase::Planning if f.waiting.is_none() || f.waiting.as_deref() == Some(triage::PLANNING_STOPPED) => Check::Wait,
            Phase::Paused => Check::Stop(format!("the flow paused: {line}")),
            Phase::Diagnose => Check::Stop("planning approved a bug route (Diagnose)".into()),
            _ => Check::Stop(format!("phase {:?}: {line}", f.phase)),
        }
    })
}

/// Start build, then the build until the flow reaches Review.
fn build(rig: &mut Rig) -> Result<(), Stopped> {
    let key = rig.key.clone().unwrap();
    let mut pressed = false;
    let k = key.clone();
    rig.pump("start build", mins(1), move |rt, log| {
        let st = state(rt);
        let Some(f) = record(st, Some(&k)) else { return Check::Stop("the flow is gone from flows.json".into()) };
        if let Some(branch) = &f.integration_branch {
            return Check::Done(format!("integration branch {branch}"));
        }
        if let Some(e) = st.flows.boards.get(&k).and_then(|b| b.error.clone()) {
            return Check::Stop(format!("the board says: {e}"));
        }
        if pressed {
            return Check::Wait;
        }
        let (Some(doc), Some(plan)) = (st.flows.docs.get(&k), st.flows.plans.get(&k)) else { return Check::Wait };
        // A refusal reads the files planning left, which no longer change: say so at once.
        if let Err(r) = board::can_start_build(doc, &plan.tickets) {
            let why = format!("Start build is off: {r}");
            log.finding("tickets", why.clone());
            return Check::Stop(why);
        }
        pressed = true;
        click(rt, log, Action::StartBuild(k.clone()));
        Check::Wait
    })?;
    rig.user.on_board = true;
    rig.pump("build", mins(40), move |rt, log| {
        let st = state(rt);
        let Some(f) = record(st, Some(&key)) else { return Check::Stop("the flow is gone from flows.json".into()) };
        if let Some(e) = st.flows.boards.get(&key).and_then(|b| b.plan_error.clone()) {
            return Check::Stop(format!("the tickets can't be planned: {e:?}"));
        }
        // Run 3 waited 10 minutes on a ticket whose Blocked by named nothing devflow could match:
        // with no ticket under way, such a ticket can never start, so say so at once.
        let moving = f.tickets.iter().any(|t| matches!(t.state, TicketState::Ready | TicketState::Running | TicketState::Review));
        if let (false, Some(plan)) = (moving, st.flows.plans.get(&key)) {
            let stuck: Vec<String> = plan
                .tickets
                .list
                .iter()
                .zip(&plan.tickets.blockers)
                .filter(|(t, b)| {
                    !b.unmatched.is_empty() && f.tickets.iter().any(|r| r.id == board::ticket_id(t.number) && r.state == TicketState::Blocked)
                })
                .map(|(t, b)| format!("{} waits on {:?}", board::ticket_id(t.number), b.unmatched))
                .collect();
            if !stuck.is_empty() {
                let why = format!("no ticket is under way and Blocked by matches no ticket: {}", stuck.join("; "));
                log.finding("tickets", why.clone());
                return Check::Stop(why);
            }
        }
        match f.phase {
            Phase::Review => Check::Done(format!("every ticket merged: {:?}", f.tickets.iter().map(|t| (&t.id, t.state)).collect::<Vec<_>>())),
            Phase::Build => Check::Wait,
            other => Check::Stop(format!("the build went to phase {other:?}")),
        }
    })
}

fn code_review(rig: &mut Rig) -> Result<(), Stopped> {
    let key = rig.key.clone().unwrap();
    rig.pump("code review", mins(15), move |rt, _| {
        let st = state(rt);
        let Some(f) = record(st, Some(&key)) else { return Check::Stop("the flow is gone from flows.json".into()) };
        if let Some(w) = &f.waiting {
            return Check::Stop(format!("the flow waits: {w}"));
        }
        let load = st.flows.reviews.get(&key).map(|r| r.load.clone());
        if let Some(Load::Failed(e)) = &load {
            return Check::Stop(format!("the diff did not load: {e}"));
        }
        let idle = review::newest(f, Role::CodeReview).and_then(|s| st.sessions.list.get(&s.id)).is_some_and(|ui| ui.state == RunState::Idle);
        if idle && load == Some(Load::Loaded) { Check::Done("code review idle; the diff is loaded".into()) } else { Check::Wait }
    })
}

/// The review comment: one change no agent can find already made.
const COMMENT: &str = "Add the comment `// reviewed by devflow e2e` on its own line above this line.";

/// One comment on the review screen, Send to fix session, and the fix round Done: merged, or
/// closed with nothing to merge (the scripted user's Close round after a Retry, see [`user`]);
/// then the diff loaded again.
fn fix_round(rig: &mut Rig) -> Result<(), Stopped> {
    let key = rig.key.clone().unwrap();
    let (file, line) = comment_spot(rig);
    rig.log.line(format!("comment on file #{file}, new line {line}: \"{COMMENT}\""));
    with(&mut rig.rt, |st| {
        if let Some(r) = st.flows.reviews.get_mut(&key) {
            r.comments.add(LineRange::line(file, LineRef::new(Side::New, line)), COMMENT);
            r.sync();
        }
    });
    let mut sent = false;
    rig.pump("fix", mins(20), move |rt, log| {
        let st = state(rt);
        let Some(f) = record(st, Some(&key)) else { return Check::Stop("the flow is gone from flows.json".into()) };
        let r = st.flows.reviews.get(&key);
        if !sent {
            if review::may_send(f, r) {
                sent = true;
                click(rt, log, Action::SendToFix(key.clone()));
            }
            return Check::Wait;
        }
        let id = fix_item(f.fix_round).id();
        let Some(fix) = f.tickets.iter().find(|t| t.id == id && t.state == TicketState::Done) else { return Check::Wait };
        let closed = fix.reason.as_deref() == Some(sleipnir_devflow::t!("review.close.reason"));
        let reloaded = r.is_some_and(|r| r.merged.contains(&id) && r.load == Load::Loaded && !r.reload);
        match (reloaded, closed) {
            (false, _) => Check::Wait,
            (true, true) => Check::Done(format!("{id} closed with nothing to merge; the diff loaded again")),
            (true, false) => Check::Done(format!("{id} merged; the diff loaded again")),
        }
    })
}

/// Where the comment goes: the first `src/` file of the diff (else the first), on its first
/// added line (else line 1).
fn comment_spot(rig: &Rig) -> (usize, u32) {
    let st = rig.state();
    let Some(key) = rig.key.as_ref() else { return (0, 1) };
    let paths: Vec<String> = st.flows.reviews.get(key).map(|r| r.diff.files().iter().map(|f| f.path().to_owned()).collect()).unwrap_or_default();
    let file = paths.iter().position(|p| p.starts_with("src/")).unwrap_or(0);
    let f = record(st, Some(key));
    let range = f.and_then(|f| f.integration_branch.as_ref().map(|i| format!("{}...{i}", f.base_sha)));
    let line = match (range, paths.get(file)) {
        (Some(range), Some(path)) => first_added(&rig.root.repo, &range, path).unwrap_or(1),
        _ => 1,
    };
    (file, line)
}

/// The new-side number of the first added line of `path` in `range`'s diff.
fn first_added(repo: &Path, range: &str, path: &str) -> Option<u32> {
    let diff = git(repo, &["diff", range, "--", path]).ok()?;
    let mut at: Option<u32> = None;
    for l in diff.lines() {
        if let Some(hunk) = l.strip_prefix("@@ ") {
            let new = hunk.split_whitespace().find_map(|w| w.strip_prefix('+'))?;
            at = new.split(',').next()?.parse().ok();
        } else if let Some(n) = at.as_mut() {
            match l.chars().next() {
                Some('+') => return Some(*n),
                Some(' ') => *n += 1,
                _ => {}
            }
        }
    }
    None
}

fn retro(rig: &mut Rig) -> Result<(), Stopped> {
    let key = rig.key.clone().unwrap();
    let (mut pressed, mut off) = (false, String::new());
    rig.pump("retro", mins(10), move |rt, log| {
        let st = state(rt);
        let Some(f) = record(st, Some(&key)) else { return Check::Stop("the flow is gone from flows.json".into()) };
        let r = st.flows.reviews.get(&key);
        if let Some(e) = r.and_then(|r| r.error.clone()) {
            return Check::Stop(format!("the review screen says: {e}"));
        }
        if f.phase == Phase::Done && r.is_some_and(|r| r.cleanup.is_some()) {
            return Check::Done(format!("the flow is done; cleanup {:?}", r.and_then(|r| r.cleanup.clone())));
        }
        if let Some(w) = &f.waiting {
            return Check::Stop(format!("the flow waits: {w}"));
        }
        if !pressed {
            match review::may_run_retro(f, r) {
                Ok(()) => {
                    pressed = true;
                    click(rt, log, Action::RunRetro(key.clone()));
                }
                Err(why) if why != off => {
                    off.clone_from(&why);
                    log.line(format!("Run retro is off: {why}"));
                }
                Err(_) => {}
            }
        }
        Check::Wait
    })?;
    if rig.phase() != Some(Phase::Done) {
        rig.log.finding("retro", "the retro ended but the flow is not Done");
    }
    Ok(())
}
