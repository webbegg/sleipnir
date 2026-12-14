//! The flows (S7): the list the home shows, the new-flow form, and the flow view.
//!
//! - [`Flows`]: what the home keeps: which screen it shows, the form, the flows found on disk and
//!   the last `FLOW.md` of each flow on screen;
//! - [`apply`]: what the workers tell the UI thread, and the gate every hand-off passes;
//! - [`form`]: the new-flow form;
//! - [`list`]: the flows list, with Resume;
//! - [`flow_view`]: one flow: its phase, the states it waits in, and its session, or its spec or
//!   tickets in tabs once planning wrote them;
//! - [`plan_view`]: the Spec and Tickets tabs (S9);
//! - [`build`]: the build board's state on the UI thread and what its workers' messages do (S10);
//! - [`board_view`]: the Board tab (S10);
//! - [`review`]: review, retro and the bug route's state on the UI thread (S11);
//! - [`review_view`]: the Review tab (S11);
//! - [`scenes`]: the flow at its route approval, its tickets, its spec, its board
//!   ([`board_scene`]) and its review screen ([`review_scene`]), from fixtures.
//!
//! The three screens live in the home view (a view of their own would add a row to the sidebar
//! of every golden), and a flow's session is the session view's own parts (S8's dock and rows).

pub mod apply;
pub mod board_scene;
pub mod board_view;
pub mod build;
pub mod flow_view;
pub mod form;
pub mod list;
pub mod plan_view;
pub mod review;
pub mod review_scene;
pub mod review_view;
pub mod scenes;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::config::Role;
use crate::flow::doc::FlowDoc;
use crate::flow::handoff::Entry;
use crate::flow::tickets::Plan;
use crate::flow::triage::{self, Kind, Next};
use crate::session::Sessions;
use crate::session::saved::{FlowRecord, Phase, Saved, SessionRecord};
use crate::t;

/// A flow: its project folder and its slug.
pub type Key = (PathBuf, String);

/// What the home shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    /// The flows list.
    #[default]
    List,
    /// The new-flow form.
    New,
    /// One flow.
    Flow(Key),
}

/// What the flow view shows under its status, once planning wrote a spec or tickets (S9), and
/// the board once the flow builds (S10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// The build board, in phase Build only.
    Board,
    /// The review screen, from phase Review on (S11).
    Review,
    /// The flow's session.
    #[default]
    Session,
    Spec,
    Tickets,
}

impl Tab {
    /// The tabs, in order.
    pub const ALL: [Tab; 5] = [Tab::Board, Tab::Review, Tab::Session, Tab::Spec, Tab::Tickets];

    /// Its id in keys and in what the tabs hand back.
    pub fn id(self) -> &'static str {
        match self {
            Tab::Board => "board",
            Tab::Review => "review",
            Tab::Session => "session",
            Tab::Spec => "spec",
            Tab::Tickets => "tickets",
        }
    }

    /// The tab whose id is `id`.
    pub fn from_id(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| t.id() == id)
    }
}

/// What the new-flow form asks for, once it checks out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub kind: Kind,
    pub title: String,
    /// The request, verbatim.
    pub description: String,
    pub project: PathBuf,
    /// The base branch typed, if any: else the repo's default.
    pub base: Option<String>,
}

/// What the user asked of the flows; the live side carries it out on a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Make a flow and start its research.
    Create(Request),
    /// Resume a flow devflow does not know, by its `FLOW.md`.
    Resume(Key),
    /// Look for flows in a project folder.
    Find(PathBuf),
    /// Start build (S10): the integration branch and worktree, `FLOW.md`, then the first plan.
    StartBuild(Key),
    /// "Use new base": record where the base branch is now, and go on.
    UseNewBase(Key),
    /// "Clean up": remove merged tickets' clean worktrees and branches (S10).
    CleanUp(Key),
    /// "Resolve with agent" on a ticket's merge conflict: a merger session.
    Resolve(Key, String),
    /// Retry on a failed or waiting ticket (D26): the session whose failure set its state.
    RetryTicket(Key, String),
    /// "Close round" on a fix waiting on no commits (S11): done, with nothing merged.
    CloseFix(Key, String),
    /// "Send to fix session" (S11): the review screen's comments go to the next round's fix.
    SendToFix(Key),
    /// "Run retro" (S11): export the sessions, then the retro session.
    RunRetro(Key),
    /// Retry on a flow waiting in Diagnose, Review or Retro (D23, D26).
    RetryFlow(Key),
}

/// The flows' state in the home.
#[derive(Default)]
pub struct Flows {
    pub screen: Screen,
    pub form: form::NewForm,
    /// The flows found on disk (`.scratch/*/FLOW.md`) in the project folders devflow knows.
    pub scanned: Vec<Entry>,
    /// The project folders searched besides those of the flows in `flows.json`.
    pub projects: BTreeSet<PathBuf>,
    /// The last `FLOW.md` of the flows on screen.
    pub docs: BTreeMap<Key, FlowDoc>,
    /// The last spec and tickets of the flow on screen (S9).
    pub plans: BTreeMap<Key, Plan>,
    /// The flow view's tab.
    pub tab: Tab,
    /// What the user asked, oldest first, not yet carried out.
    pub actions: Vec<Action>,
    /// Why the last Resume failed.
    pub error: Option<String>,
    /// The flows devflow does not know whose Resume is in flight: a second press is ignored until
    /// the worker's result is applied or fails.
    pub resuming: BTreeSet<Key>,
    /// The flows whose Resume worker the live side started and whose result is not applied yet:
    /// another `Action::Resume` of one (however it was asked) starts nothing.
    pub resume_running: BTreeSet<Key>,
    /// The research and planning sessions whose Idle was handed off (S5, S7): a second Idle of one
    /// (a resync) is not read again, and what was read applies only while the session is here,
    /// until it runs again (a steer, a Retry).
    pub taken: BTreeSet<String>,
    /// The boards of the flows the live side brought into Build (the planning hand-off, Resume,
    /// a restore): a flow in Build shows its Board tab once it has one (S10).
    pub boards: BTreeMap<Key, build::Board>,
    /// The review screens of the flows from phase Review on, and the bug route's workers (S11).
    pub reviews: BTreeMap<Key, review::Review>,
    /// The diff a flow without a review screen shows: none.
    pub no_diff: sleipnir_editor::diff::DiffState,
}

/// The record of `key` in `saved`.
pub fn flow_of<'a>(saved: &'a Saved, key: &Key) -> Option<&'a FlowRecord> {
    saved.flows.iter().find(|f| f.project == key.0 && f.slug == key.1)
}

/// The record of `key` in `saved`, to change.
pub fn flow_of_mut<'a>(saved: &'a mut Saved, key: &Key) -> Option<&'a mut FlowRecord> {
    saved.flows.iter_mut().find(|f| f.project == key.0 && f.slug == key.1)
}

/// The flow's own session that runs now or ran last: its newest research, planning, diagnose,
/// code-review or retro session.
pub fn current(record: &FlowRecord) -> Option<&SessionRecord> {
    record
        .sessions
        .iter()
        .rev()
        .find(|s| s.ticket.is_none() && (matches!(s.role, Role::Research | Role::Planning) || review::FLOW_ROLES.contains(&s.role)))
}

impl Flows {
    /// Shows flow `key`, and its current session in the session parts under it; on its board if
    /// it has one.
    pub fn open(&mut self, sessions: &mut Sessions, key: Key) {
        if let Some(session) = flow_of(&sessions.saved, &key).and_then(current) {
            sessions.open = Some(session.id.clone());
        }
        self.tab = if self.has_board(&sessions.saved, &key) {
            Tab::Board
        } else if review::has_review(&sessions.saved, &key) {
            Tab::Review
        } else {
            Tab::Session
        };
        self.screen = Screen::Flow(key);
    }

    /// Whether flow `key` shows its Board tab: it is in Build and the live side gave it a board.
    pub fn has_board(&self, saved: &Saved, key: &Key) -> bool {
        flow_of(saved, key).is_some_and(|f| f.phase == Phase::Build) && self.boards.contains_key(key)
    }

    /// Gives flow `key` a board (it entered Build), and shows it if the flow is on screen.
    pub fn board_for(&mut self, key: &Key) {
        self.boards.entry(key.clone()).or_default();
        if self.screen == Screen::Flow(key.clone()) {
            self.tab = Tab::Board;
        }
    }

    /// The diff flow `key`'s review screen shows.
    pub fn diff(&self, key: &Key) -> &sleipnir_editor::diff::DiffState {
        self.reviews.get(key).map_or(&self.no_diff, |r| &r.diff)
    }

    /// Every flow the list shows: those in `flows.json`, then the others found on disk.
    pub fn rows(&self, saved: &Saved) -> Vec<Row> {
        let known = saved.flows.iter().map(|f| Row {
            key: (f.project.clone(), f.slug.clone()),
            line: Some(line(Some(f), self.docs.get(&(f.project.clone(), f.slug.clone())))),
            status: None,
        });
        let others = self.scanned.iter().filter(|e| flow_of(saved, &(e.project.clone(), e.slug.clone())).is_none()).map(|e| Row {
            key: (e.project.clone(), e.slug.clone()),
            line: None,
            status: e.status.map(|s| s.as_str().to_owned()),
        });
        known.chain(others).collect()
    }

    /// The project folders to look for flows in: those of the flows in `flows.json`, and those
    /// the user searched.
    pub fn project_folders(&self, saved: &Saved) -> BTreeSet<PathBuf> {
        saved.flows.iter().map(|f| f.project.clone()).chain(self.projects.iter().cloned()).collect()
    }
}

/// One row of the flows list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: Key,
    /// Where the flow stands, for one devflow knows.
    pub line: Option<Line>,
    /// The `Status:` of one it does not (started or advanced in a plain session).
    pub status: Option<String>,
}

/// Where a flow stands, as its view and its list row say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Researching,
    Planning,
    /// Waiting on you, for this reason, with Retry.
    Waiting(String),
    /// Paused: needs this phase (empty if `FLOW.md` does not say), to continue in a plain session.
    Paused(String),
    /// Tickets are done: "Ready to build", until Start build.
    Build,
    /// Start build ran: the board's agents work on the tickets.
    Building,
    /// The bug route's diagnose session works on the fix (S11).
    Diagnose,
    Review,
    Retro,
    Done,
    /// Devflow cannot go on with it: continue in a plain session.
    ReadOnly,
    /// `FLOW.md` has not been read yet.
    Loading,
}

/// The line of a flow: its record (none for one devflow does not know) and its last `FLOW.md`.
pub fn line(record: Option<&FlowRecord>, doc: Option<&FlowDoc>) -> Line {
    let Some(record) = record else {
        return if doc.is_some() { Line::ReadOnly } else { Line::Loading };
    };
    if let Some(reason) = &record.waiting {
        return Line::Waiting(reason.clone());
    }
    match record.phase {
        Phase::Research => Line::Researching,
        Phase::Planning => Line::Planning,
        Phase::Paused => match doc.map(triage::planning_idle) {
            Some(Next::Paused(phase)) => Line::Paused(phase.to_owned()),
            _ => Line::Paused(String::new()),
        },
        Phase::Build if record.integration_branch.is_some() => Line::Building,
        Phase::Build => Line::Build,
        Phase::Diagnose => Line::Diagnose,
        Phase::Review => Line::Review,
        Phase::Retro => Line::Retro,
        Phase::Done => Line::Done,
    }
}

impl Line {
    /// What the flow view and the list say.
    pub fn text(&self) -> String {
        match self {
            Line::Researching => t!("flow.state.researching").to_owned(),
            Line::Planning => t!("flow.state.planning").to_owned(),
            Line::Waiting(reason) => t!("flow.state.waiting", reason = reason),
            Line::Paused(phase) if phase.is_empty() => t!("flow.state.paused.any").to_owned(),
            Line::Paused(phase) => t!("flow.state.paused", phase = phase),
            Line::Build => t!("flow.state.build").to_owned(),
            Line::Building => t!("flow.state.building").to_owned(),
            Line::Diagnose => t!("flow.state.diagnose").to_owned(),
            Line::Review => t!("flow.state.review").to_owned(),
            Line::Retro => t!("flow.state.retro").to_owned(),
            Line::Done => t!("flow.state.done").to_owned(),
            Line::ReadOnly => t!("flow.state.read_only").to_owned(),
            Line::Loading => t!("flow.state.loading").to_owned(),
        }
    }

    /// What the user does about it, when it is not in Devflow.
    pub fn hint(&self) -> Option<&'static str> {
        matches!(self, Line::Paused(_) | Line::ReadOnly).then(|| t!("flow.hint.plain"))
    }
}
