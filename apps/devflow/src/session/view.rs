//! The session view (S5): one role session on `sleipnir-chat`. A header names the session and its
//! run state (with Retry once it failed or was interrupted); the [`VirtualTimeline`] holds its
//! transcript (building only the rows near the view, so a long session costs what a short one
//! does), each prompt a [`UserBubble`] and each turn an [`ActivityGroup`] of its tool calls,
//! its [`Thoughts`], its [`Reply`] and a [`TurnTail`]; under it, the [`PermissionDock`] for its
//! oldest open request, else the [`Composer`] to steer it (Stop while it runs).
//!
//! What the user asks for goes to [`Sessions::actions`]; the live side carries it out.
//!
//! Keys: `devflow-session`, its header `devflow-session-head` (`-title`, `-state`, `-terminal`,
//! `-raw`, `-retry`), the
//! timeline `devflow-session-timeline` (rows `devflow-session-timeline-<i>`, a turn's group
//! `devflow-session-timeline-<i>-activity`), the dock `devflow-session-permission`, the composer
//! `devflow-session-composer`.

use std::borrow::Cow;
use std::rc::Rc;

use rune::{Cx, El, Tx, col, row};
use sleipnir_chat::activity::{ActivityGroup, Step, Thoughts};
use sleipnir_chat::composer::Composer;
use sleipnir_chat::dock::DockFrame;
use sleipnir_chat::dock::permission::PermissionDock;
use sleipnir_chat::dock::question::{Answers, QuestionDock, QuestionRow};
use sleipnir_chat::message::{Reply, UserBubble};
use sleipnir_chat::timeline::{VirtualTimeline, step};
use sleipnir_chat::tool::{Phase, ToolCall};
use sleipnir_chat::turn::{Part, Tail, TurnTail, gap_before};
use sleipnir_shell::App;
use sleipnir_ui::elements::{Button, ButtonVariant};
use sleipnir_ui::feedback::empty::EmptyState;
use sleipnir_ui::foundations::{SPACE, TextRole, Theme};
use sleipnir_ui::icons;
use sleipnir_ui::palette::Pal;

use super::form::Round;
use super::hub::{Action, Request, SessionUi, Sessions};
use super::run_state::{Ended, RunState, Wait};
use super::transcript::{Entry, ToolStatus, Turn};
use crate::client::PermissionReply;
use crate::state::STATE;
use crate::t;
use crate::terminal;

/// The id of the session view.
pub const VIEW: &str = "session";

const KEY: &str = "devflow-session";
const TIMELINE: &str = "devflow-session-timeline";

fn sessions(s: &mut App) -> &mut Sessions {
    &mut s.kernel.slots.get_mut(&STATE).sessions
}

/// The session the view shows, mutably.
fn shown(s: &mut App) -> Option<&mut SessionUi> {
    sessions(s).shown_mut()
}

/// The view.
pub fn session_view(s: &App, p: &Pal, cx: &mut Cx<App>, _: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let reduced = cx.is_reduced_motion();
    let Some(ui) = s.kernel.slots.get(&STATE).sessions.shown() else {
        return EmptyState::new(KEY, &icons::FOLDER, t!("session.none")).hint(t!("session.none.hint")).build(t);
    };
    col().key(KEY).w_full().grow(1.0).shrink().child(head(t, ui)).children(parts(t, s, ui, reduced))
}

/// What the view shows under its header: a terminal's note, the transcript (or an open terminal),
/// and the dock of what the session waits on, else the composer. The flow view (S7) shows the
/// same parts for its own session. They draw the session the view has open, whose rows the
/// timeline builds.
pub fn parts(t: Theme, s: &App, ui: &SessionUi, reduced: bool) -> Vec<El> {
    let terms = &s.kernel.slots.get(&STATE).terminals;
    let mut out: Vec<El> = terminal::view::note(t, terms).into_iter().collect();
    // A permission request first, then a form (S8): what the session waits on.
    let pending = match (ui.requests.first(), ui.forms.first()) {
        (Some(request), _) => Some(permission(t, request, ui.claimed)),
        (None, Some(round)) => Some(form(t, round)),
        (None, None) => None,
    };
    // A terminal opened from this session (S12) takes the transcript's place; what the session
    // waits on still shows under it, so it can't wait unseen.
    if let Some(terminal) = terminal::view::body(t, terms, &ui.id) {
        out.push(terminal);
        out.extend(pending);
        return out;
    }
    out.push(timeline(t, ui, reduced));
    out.push(pending.unwrap_or_else(|| composer(t, ui, reduced)));
    out
}

/// What the header says of `state`.
pub fn state_text(state: &RunState) -> String {
    match state {
        RunState::Idle => t!("session.state.idle").to_owned(),
        RunState::Working => t!("session.state.working").to_owned(),
        RunState::Thinking => t!("session.state.thinking").to_owned(),
        RunState::Retrying => t!("session.state.retrying").to_owned(),
        RunState::WaitingSubagents(0) => t!("session.state.report_back").to_owned(),
        RunState::WaitingSubagents(n) => t!("session.state.subagents", n = n),
        RunState::WaitingUser(Wait::Approval) => t!("session.state.approval").to_owned(),
        RunState::WaitingUser(Wait::Answer) => t!("session.state.answer").to_owned(),
        RunState::Interrupted => t!("session.state.interrupted").to_owned(),
        RunState::Failed(reason) => t!("session.state.failed", reason = reason),
    }
}

/// A header button that asks for a terminal on the open session (S12); it shows in this view
/// once it has opened.
fn terminal_button(t: Theme, key: &str, label: &str, action: fn(String) -> Action) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .on_press(move |s: &mut App, _: &mut Tx| {
            let st = sessions(s);
            let Some(session) = st.open.clone() else { return };
            st.actions.push(action(session));
        })
        .build(t.k)
        .key(format!("{KEY}-{key}"))
}

fn head(t: Theme, ui: &SessionUi) -> El {
    let retry = matches!(ui.state, RunState::Failed(_) | RunState::Interrupted).then(|| {
        Button::new(t!("session.retry"))
            .variant(ButtonVariant::Neutral)
            .on_press(|s: &mut App, _: &mut Tx| {
                let st = sessions(s);
                if let Some(session) = st.open.clone() {
                    st.actions.push(Action::Retry { session });
                }
            })
            .build(t.k)
            .key(format!("{KEY}-retry"))
    });
    row()
        .key(format!("{KEY}-head"))
        .w_full()
        .px(SPACE.lg)
        .py(SPACE.md)
        .gap(SPACE.md)
        .center_y()
        .child(t.typeset(TextRole::Strong, ui.label.clone()).key(format!("{KEY}-title")))
        .child(t.typeset(TextRole::Description, state_text(&ui.state)).key(format!("{KEY}-state")).color(t.faint()).grow(1.0))
        .child(terminal_button(t, "terminal", t!("session.terminal"), |session| Action::OpenTerminal { session }))
        .child(terminal_button(t, "raw", t!("session.raw"), |session| Action::RawView { session }))
        .children(retry)
}

/// The transcript on a [`VirtualTimeline`]: only the rows near the view are built, so a long
/// session costs what a short one does. Its rows are projected from the session each build (a
/// key, what to draw and the room above, no elements), and built from the session by index.
fn timeline(t: Theme, ui: &SessionUi, reduced: bool) -> El {
    let projection = Rc::new(rows(ui));
    let keyed = projection.clone();
    let empty = t.typeset(TextRole::Description, t!("session.empty")).key(format!("{TIMELINE}-empty")).color(t.faint());
    VirtualTimeline::new(
        TIMELINE,
        projection.len(),
        move |_: &App, j| Cow::Owned(keyed[j].key.clone()),
        move |s: &App, j, t| row_view(t, s.kernel.slots.get(&STATE).sessions.shown(), &projection[j], reduced),
    )
    .empty(empty)
    .label(t!("session.timeline"))
    .following(ui.follow.following())
    .on_event(|s: &mut App, ev| {
        if let Some(ui) = shown(s) {
            ui.follow = step(std::mem::take(&mut ui.follow), ev).0;
        }
    })
    .build(t)
}

/// What a transcript row draws: an answered form (by its index in `answered`), or a part of
/// transcript entry `i`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    Form(usize),
    User(usize),
    Activity(usize),
    Thoughts(usize),
    Reply(usize),
    /// How a turn that ended without a word ended.
    Ended(usize),
    Tail(usize),
}

/// One row of the transcript: keyed `key`, drawing `drawn`, with `gap` points above it.
struct Row {
    key: String,
    drawn: Drawn,
    gap: f32,
}

/// Whether turn `i` is the one running: it has no end, it is the last entry, and the session
/// runs.
fn running(ui: &SessionUi, i: usize, turn: &Turn) -> bool {
    turn.end.is_none() && i + 1 == ui.transcript.len() && ui.state.is_active()
}

/// The rows so far, and the part of the last.
#[derive(Default)]
struct Projection {
    rows: Vec<Row>,
    prev: Option<Part>,
}

impl Projection {
    /// A row drawing `drawn`, a `part`, spaced from the part before it.
    fn put(&mut self, part: Part, key: String, drawn: Drawn) {
        self.rows.push(Row { key, drawn, gap: gap_before(self.prev, part) });
        self.prev = Some(part);
    }
}

/// The transcript's rows, each part spaced from the one before it: what [`row_view`] builds.
fn rows(ui: &SessionUi) -> Vec<Row> {
    let mut out = Projection::default();
    let len = ui.transcript.len();
    // The answered forms sit before the transcript entry they were answered ahead of (S8).
    let forms = |out: &mut Projection, at: usize| {
        for (j, _) in ui.answered.iter().enumerate().filter(|(_, a)| a.after.min(len) == at) {
            out.put(Part::Tool, format!("{TIMELINE}-form-{j}-row"), Drawn::Form(j));
        }
    };
    for (i, entry) in ui.transcript.iter().enumerate() {
        forms(&mut out, i);
        let key = format!("{TIMELINE}-{i}");
        match entry {
            Entry::User(_) => out.put(Part::User, format!("{key}-row"), Drawn::User(i)),
            Entry::Turn(turn) => {
                let live = running(ui, i, turn);
                if turn.tools().next().is_some() {
                    out.put(Part::Tool, format!("{key}-activity-row"), Drawn::Activity(i));
                }
                // Whether a part has a word, not the joined text: this runs on every turn, every build.
                if turn.has_thoughts() {
                    out.put(Part::Tool, format!("{key}-thoughts-row"), Drawn::Thoughts(i));
                }
                let silent = !turn.has_reply();
                if !silent {
                    out.put(Part::Reply, format!("{key}-reply-row"), Drawn::Reply(i));
                }
                if silent && !live {
                    // Nothing to copy: a turn that ended without a word says how it ended.
                    if matches!(turn.end, Some(Ended::Failed(_) | Ended::Interrupted)) {
                        out.put(Part::Notice, format!("{key}-ended-row"), Drawn::Ended(i));
                    }
                    continue;
                }
                out.put(Part::Tail, format!("{key}-tail-row"), Drawn::Tail(i));
            }
        }
    }
    forms(&mut out, len);
    out.rows
}

/// Row `row`'s element, built from the session it was projected from.
fn row_view(t: Theme, ui: Option<&SessionUi>, row: &Row, reduced: bool) -> El {
    let body = ui.and_then(|ui| row_body(t, ui, row.drawn, reduced));
    // The rows are projected and built from one commit's session, so they agree. One that
    // doesn't would be blank space with no cause to find: in a debug build, say so.
    debug_assert!(body.is_some(), "transcript row {} has nothing to draw: its projection is stale", row.key);
    // Padding, not a margin: the timeline stacks rows by their heights.
    col().key(row.key.clone()).w_full().pt(row.gap).children(body)
}

/// What `drawn` draws in `ui`'s session; `None` if the session has no such part.
fn row_body(t: Theme, ui: &SessionUi, drawn: Drawn, reduced: bool) -> Option<El> {
    let turn = |i: usize| match ui.transcript.get(i) {
        Some(Entry::Turn(turn)) => Some(turn),
        _ => None,
    };
    let entry_key = |i: usize| format!("{TIMELINE}-{i}");
    match drawn {
        Drawn::Form(j) => ui.answered.get(j).map(|answered| {
            QuestionRow::new(format!("{TIMELINE}-form-{j}"), &answered.questions, &answered.texts)
                .dismissed(answered.dismissed)
                .open(answered.open)
                .reduced_motion(reduced)
                .on_toggle(move |s: &mut App, _: &mut Tx| {
                    if let Some(answered) = shown(s).and_then(|ui| ui.answered.get_mut(j)) {
                        answered.open = !answered.open;
                    }
                })
                .build(t)
        }),
        Drawn::User(i) => match ui.transcript.get(i) {
            Some(Entry::User(text)) => Some(UserBubble::new(entry_key(i), text.clone()).build(t)),
            _ => None,
        },
        Drawn::Activity(i) => turn(i).map(|turn| activity(t, &entry_key(i), turn, i, ui.open_groups.contains(&i), running(ui, i, turn), reduced)),
        Drawn::Thoughts(i) => turn(i).map(|turn| {
            Thoughts::new(format!("{}-thoughts", entry_key(i)), turn.thoughts())
                .running(running(ui, i, turn) && ui.state == RunState::Thinking)
                .reduced_motion(reduced)
                .build(t)
        }),
        Drawn::Reply(i) => turn(i).map(|turn| Reply::new(format!("{}-reply", entry_key(i)), turn.reply()).build(t)),
        Drawn::Ended(i) => turn(i)
            .and_then(ended_text)
            .map(|end| t.typeset(TextRole::Description, end).key(format!("{}-ended", entry_key(i))).color(t.faint()).wrap()),
        Drawn::Tail(i) => turn(i)
            .map(|turn| TurnTail::new(format!("{}-tail", entry_key(i))).state(tail(turn, running(ui, i, turn))).reduced_motion(reduced).build(t)),
    }
}

/// How a turn ended, if it failed or was interrupted (as [`rows`] tells).
fn ended_text(turn: &Turn) -> Option<String> {
    match &turn.end {
        Some(Ended::Failed(reason)) => Some(t!("session.state.failed", reason = reason)),
        Some(Ended::Interrupted) => Some(t!("session.state.interrupted").to_owned()),
        _ => None,
    }
}

/// A turn's tail: working while it runs; once done, how it ended, else its model.
fn tail(turn: &Turn, running: bool) -> Tail {
    if running {
        return Tail::working();
    }
    Tail::done().meta(ended_text(turn).or_else(|| turn.model.clone()).unwrap_or_default())
}

fn activity(t: Theme, key: &str, turn: &Turn, i: usize, open: bool, running: bool, reduced: bool) -> El {
    let key = format!("{key}-activity");
    let mut steps = Vec::new();
    let mut calls = Vec::new();
    for (j, tool) in turn.tools().enumerate() {
        let errored = tool.status == ToolStatus::Error;
        let still = tool.status == ToolStatus::Running;
        steps.push(Step::of_tool(&tool.name, errored, &tool.output).running(still && running));
        let phase = match tool.status {
            ToolStatus::Completed => Phase::Completed,
            ToolStatus::Error => Phase::Errored,
            ToolStatus::Running if running => Phase::Running,
            ToolStatus::Running => Phase::Stopped,
        };
        calls.push(
            ToolCall::new(format!("{key}-step-{j}"), tool.name.clone()).subject(tool.subject.clone()).phase(phase).reduced_motion(reduced).build(t),
        );
    }
    ActivityGroup::of(key, &steps)
        .rows(calls)
        .open(open)
        .running(running)
        .reduced_motion(reduced)
        .on_toggle(move |s: &mut App, _: &mut Tx| {
            if let Some(ui) = shown(s)
                && !ui.open_groups.remove(&i)
            {
                ui.open_groups.insert(i);
            }
        })
        .build(t)
}

/// The dock's request answered with `reply`: claimed until the server says it was replied.
fn answer(s: &mut App, reply: PermissionReply) {
    sessions(s).reply_first(reply);
}

fn permission(t: Theme, request: &Request, claimed: bool) -> El {
    let what = request.resources.first().cloned().unwrap_or_default();
    let message = if what.is_empty() { request.action.clone() } else { t!("session.permission.message", what = what) };
    let args = (request.resources.len() > 1).then(|| request.resources.join("\n"));
    PermissionDock::new(format!("{KEY}-permission"), request.action.clone())
        .message(message)
        .args(args)
        .patterns(request.save.clone())
        .claimed(claimed)
        .on_deny(|s: &mut App, _: &mut Tx| answer(s, PermissionReply::Reject))
        .on_always(|s: &mut App, _: &mut Tx| answer(s, PermissionReply::Always))
        .on_once(|s: &mut App, _: &mut Tx| answer(s, PermissionReply::Once))
        .build(t)
}

/// The dock's answers: those of the form it shows (a spare when none is open).
fn round_answers(s: &mut App) -> &mut Answers {
    let Sessions { list, open, spare_answers, .. } = sessions(s);
    match open.as_ref().and_then(|id| list.get_mut(id)).and_then(|ui| ui.forms.first_mut()) {
        Some(round) => &mut round.answers,
        None => spare_answers,
    }
}

/// The dock's Submit (S8): a number that fails its check keeps the dock on its question with the
/// reason as the hint; else the reply goes out, and the dock waits for the server's word.
fn submit(s: &mut App, _: &mut Tx) {
    sessions(s).submit_form();
}

/// Dismiss, on the dock or the card (S8).
fn dismiss(s: &mut App, _: &mut Tx) {
    sessions(s).dismiss_form();
}

/// The open form: in the dock, or a card when the dock cannot show it.
fn form(t: Theme, round: &Round) -> El {
    if let Some(field) = round.card() {
        return card(t, field, round.sent);
    }
    let dock = QuestionDock::new(format!("{KEY}-question"), &round.questions, &round.answers);
    // Once sent it is a picture: the server's word (answered, or a refusal) comes next.
    if round.sent {
        return dock.build(t);
    }
    dock.on_answers(round_answers).on_submit(submit).on_dismiss(dismiss).build(t)
}

/// "A question needs an answer the dock can't show", naming the field, with Dismiss.
fn card(t: Theme, field: &str, sent: bool) -> El {
    let key = format!("{KEY}-card");
    let mut button = Button::new(t!("session.form.dismiss")).variant(ButtonVariant::Neutral).disabled(sent);
    if !sent {
        button = button.on_press(dismiss);
    }
    let face = col()
        .key(format!("{key}-face"))
        .w_full()
        .px(SPACE.md)
        .py(SPACE.md)
        .gap(SPACE.sm)
        .child(t.typeset(TextRole::Strong, t!("session.form.card.title")).key(format!("{key}-title")).wrap())
        .child(t.typeset(TextRole::Description, t!("session.form.card.field", field = field)).key(format!("{key}-field")).color(t.muted()).wrap())
        .child(row().key(format!("{key}-actions")).child(button.build(t.k).key(format!("{key}-dismiss"))));
    DockFrame::new(key, t!("session.form.card.title")).child(face).build(t)
}

/// Send: the trimmed text becomes a steer, and the field empties.
fn send(s: &mut App, _: &mut Tx) {
    let st = sessions(s);
    let Some(ui) = st.shown_mut() else { return };
    let text = ui.edit.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    ui.edit.clear();
    let session = ui.id.clone();
    st.actions.push(Action::Steer { session, text });
}

fn stop(s: &mut App, _: &mut Tx) {
    let st = sessions(s);
    if let Some(session) = st.open.clone() {
        st.actions.push(Action::Stop { session });
    }
}

fn composer(t: Theme, ui: &SessionUi, reduced: bool) -> El {
    Composer::new(format!("{KEY}-composer"), &ui.edit)
        .label(t!("session.composer"))
        .placeholder(t!("session.composer"))
        .busy(ui.state.is_active())
        .reduced_motion(reduced)
        .on_edit(|s: &mut App| {
            let Sessions { list, open, spare, .. } = sessions(s);
            // The composer only shows with a session open; `spare` takes a keystroke that races a close.
            match open.as_ref().and_then(|id| list.get_mut(id)) {
                Some(ui) => &mut ui.edit,
                None => spare,
            }
        })
        .on_submit(send)
        .on_stop(stop)
        .build(t)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::{DEF, SCENES, STATE};

    fn theme() -> Theme<'static> {
        Theme::new(sleipnir_ui::palette::pal(true), 2.0)
    }

    fn app(scene: fn(&mut App)) -> App {
        let mut s = App::new(&DEF);
        scene(&mut s);
        s
    }

    #[test]
    fn devflow_session_view_every_projected_row_has_something_to_draw() {
        for (name, scene) in SCENES.iter().filter(|(name, _)| name.starts_with("session")) {
            let s = app(*scene);
            let ui = s.kernel.slots.get(&STATE).sessions.shown().expect(name);
            let rows = rows(ui);
            assert!(!rows.is_empty(), "{name}");
            for row in &rows {
                assert!(row_body(theme(), ui, row.drawn, false).is_some(), "{name}: {}", row.key);
            }
        }
    }

    #[test]
    fn devflow_session_view_a_stale_row_draws_nothing() {
        let mut s = app(crate::session::scenes::done);
        let ui = s.kernel.slots.get_mut(&STATE).sessions.shown_mut().unwrap();
        let rows = rows(ui);
        ui.transcript.clear();
        ui.answered.clear();
        assert!(rows.iter().all(|row| row_body(theme(), ui, row.drawn, false).is_none()), "no panic, no stale part");
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "transcript row devflow-session-timeline-0-row has nothing to draw")]
    fn devflow_session_view_a_stale_row_fails_a_debug_build() {
        let row = Row { key: format!("{TIMELINE}-0-row"), drawn: Drawn::User(0), gap: 0.0 };
        drop(row_view(theme(), None, &row, false));
    }
}
