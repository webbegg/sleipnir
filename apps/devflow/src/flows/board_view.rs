//! The flow view's Board tab (S10): the tickets in columns (Queue, Running, Waiting on you,
//! Review, Done, by [`board::column`]), a card per ticket, and over them Start build (before the
//! build), the capsule of agents with Stop, "the base branch moved" with Use new base and Stop,
//! and what went wrong. Pressing a card's head opens its session's view.
//!
//! Keys: `devflow-board` (the scroller) with `-head` (`devflow-start-build`, `-refusal`,
//! `devflow-board-capsule`, `-clean-up`), `-agents` (`-agent-<i>` with `-label`, `-state`, `-stop`;
//! `-agents-none`), `-base-moved` (`-new-base`, `-stop`), `-error`, `-plan-error`, `-kept-<i>`,
//! `-columns`, and per column `-column-<id>` (`-title`, `-empty`) holding the cards
//! `-card-<NN>` (`-open`, `-number`, `-title`, `-state`, `-step-<i>`, `-branch`, `-elapsed`,
//! `-reason`, `-retry`, `-resolve`).

use rune::{El, Tx, col, row};
use sleipnir_shell::{App, views};
use sleipnir_ui::elements::{Button, ButtonVariant, ControlSize};
use sleipnir_ui::feedback::alert::Alert;
use sleipnir_ui::foundations::{SPACE, TextRole, Theme, Tone};
use sleipnir_ui::scroller::{Bar, scroller};

use super::build::{self, Board};
use super::{Action, Key, flow_of};
use crate::flow::board::{self, Column, FrontierError, TICKET_ROLES};
use crate::flow::doc::FlowDoc;
use crate::flow::tickets::Tickets;
use crate::session::hub::Action as SessionAction;
use crate::session::saved::{FlowRecord, TicketState};
use crate::session::view::state_text;
use crate::session::{SessionUi, Sessions, StepStatus};
use crate::state::STATE;
use crate::t;

/// A card's least width.
const CARD_MIN_W: f32 = 150.0;

/// The column's id in keys.
fn column_id(column: Column) -> &'static str {
    match column {
        Column::Queue => "queue",
        Column::Running => "running",
        Column::Waiting => "waiting",
        Column::Review => "review",
        Column::Done => "done",
    }
}

fn column_title(column: Column) -> &'static str {
    match column {
        Column::Queue => t!("board.column.queue"),
        Column::Running => t!("board.column.running"),
        Column::Waiting => t!("board.column.waiting"),
        Column::Review => t!("board.column.review"),
        Column::Done => t!("board.column.done"),
    }
}

/// What a card says of a ticket with no session to name.
fn state_word(state: TicketState) -> &'static str {
    match state {
        TicketState::Blocked => t!("board.state.blocked"),
        TicketState::Ready => t!("board.state.ready"),
        TicketState::Running => t!("board.state.running"),
        TicketState::Review => t!("board.state.review"),
        TicketState::Waiting => t!("board.state.waiting"),
        TicketState::Failed => t!("board.state.failed"),
        TicketState::Done => t!("board.state.done"),
    }
}

/// `NN`.
fn number(n: u32) -> String {
    format!("{n:02}")
}

/// Now, in Unix ms.
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// `42s`, `7m`, `1h 05m`.
pub fn elapsed(ms: u64) -> String {
    let secs = ms / 1000;
    match secs {
        0..60 => t!("board.elapsed.seconds", n = secs),
        60..3600 => t!("board.elapsed.minutes", n = secs / 60),
        _ => t!("board.elapsed.hours", h = secs / 3600, m = format!("{:02}", secs % 3600 / 60)),
    }
}

/// Pushes a flow action.
fn ask(action: Action) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| s.kernel.slots.get_mut(&STATE).flows.actions.push(action.clone())
}

/// Interrupts `sessions` (Stop).
fn stop(sessions: Vec<String>) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.sessions.actions.extend(sessions.iter().map(|session| SessionAction::Stop { session: session.clone() }));
    }
}

/// The Board tab of flow `key`.
pub fn view(t: Theme, s: &App, key: &Key) -> El {
    let st = s.kernel.slots.get(&STATE);
    let empty = Board::default();
    let board = st.flows.boards.get(key).unwrap_or(&empty);
    let tickets = st.flows.plans.get(key).map(|p| &p.tickets);
    let mut content = col().key("devflow-board-content").w_full().px(SPACE.lg).pb(SPACE.lg).gap(SPACE.md);
    if let Some(record) = flow_of(&st.sessions.saved, key) {
        let default = Tickets::default();
        let tickets = tickets.unwrap_or(&default);
        content = content.child(head(t, key, record, board, st.flows.docs.get(key), tickets, &st.sessions));
        if board.capsule && record.integration_branch.is_some() {
            content = content.child(capsule_list(t, record, &st.sessions));
        }
        content = content.children(notices(t, key, record, board, &st.sessions)).child(columns(t, key, record, board, tickets, &st.sessions));
    }
    scroller("devflow-board").bar(Bar::Native).build::<App>(t.p, col().w_full().grow(1.0).min_h(0.0), content)
}

/// Start build (before the build), or the capsule and "Clean up".
fn head(t: Theme, key: &Key, record: &FlowRecord, board: &Board, doc: Option<&FlowDoc>, tickets: &Tickets, sessions: &Sessions) -> El {
    let mut out = row().key("devflow-board-head").w_full().gap(SPACE.md).center_y();
    if record.integration_branch.is_none() {
        let refusal = match doc {
            Some(doc) => board::can_start_build(doc, tickets).err().map(|r| r.to_string()),
            None => Some(t!("board.no_doc").to_owned()),
        };
        let busy = board.busy || board.start_build;
        let label = if busy { t!("board.starting") } else { t!("board.start") };
        let button = Button::new(label)
            .variant(ButtonVariant::Submit)
            .disabled(busy || refusal.is_some())
            .on_press(ask(Action::StartBuild(key.clone())))
            .build(t.k)
            .key("devflow-start-build");
        let (text, ink) = match &refusal {
            Some(why) => (why.clone(), t.tone(Tone::Warning).fg),
            None => (t!("board.start.hint").to_owned(), t.muted()),
        };
        let note = t.typeset(TextRole::Description, text).key("devflow-board-refusal").color(ink).wrap().grow(1.0).min_w(0.0);
        return out.child(button).child(note);
    }
    let (running, waiting) = build::agents(sessions, key);
    let capsule = Button::new(t!("board.capsule", running = running, waiting = waiting))
        .variant(ButtonVariant::Neutral)
        .expanded(board.capsule)
        .on_press(toggle_capsule(key.clone()))
        .build(t.k)
        .key("devflow-board-capsule");
    out = out.child(capsule).child(col().grow(1.0));
    // S10's cleanup: merged tickets' clean worktrees and branches, when the user asks.
    if record.tickets.iter().any(|t| t.state == TicketState::Done) {
        let busy = board.busy || board.clean_up;
        let clean = Button::new(t!("board.clean_up"))
            .variant(ButtonVariant::Neutral)
            .disabled(busy)
            .on_press(ask(Action::CleanUp(key.clone())))
            .build(t.k)
            .key("devflow-board-clean-up");
        out = out.child(clean);
    }
    out
}

fn toggle_capsule(key: Key) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| {
        let board = s.kernel.slots.get_mut(&STATE).flows.boards.entry(key.clone()).or_default();
        board.capsule = !board.capsule;
    }
}

/// The capsule's list: each ticket agent that runs or waits on the user, with Stop.
fn capsule_list(t: Theme, record: &FlowRecord, sessions: &Sessions) -> El {
    let agents: Vec<&SessionUi> = record
        .sessions
        .iter()
        .filter(|s| TICKET_ROLES.contains(&s.role) && s.ticket.is_some())
        .filter_map(|s| sessions.list.get(&s.id))
        .filter(|ui| ui.state.is_active())
        .collect();
    let mut list = col()
        .key("devflow-board-agents")
        .w_full()
        .px(SPACE.md)
        .py(SPACE.sm)
        .gap(SPACE.xs)
        .radius(8.0)
        .fill(t.p.layer1)
        .border(1.0, t.p.border_muted)
        .child(t.typeset(TextRole::Strong, t!("board.agents")).key("devflow-board-agents-title"));
    if agents.is_empty() {
        list = list.child(t.typeset(TextRole::Description, t!("board.agents.none")).key("devflow-board-agents-none").color(t.muted()));
    }
    for (i, ui) in agents.iter().enumerate() {
        let key = format!("devflow-board-agent-{i}");
        let stop = Button::new(t!("board.agent.stop"))
            .variant(ButtonVariant::Neutral)
            .on_press(stop(vec![ui.id.clone()]))
            .build(t.k)
            .key(format!("{key}-stop"));
        let line = row()
            .key(key.clone())
            .w_full()
            .gap(SPACE.md)
            .center_y()
            .child(t.typeset(TextRole::Row, ui.label.clone()).key(format!("{key}-label")))
            .child(t.typeset(TextRole::Description, state_text(&ui.state)).key(format!("{key}-state")).color(t.muted()).grow(1.0).min_w(0.0))
            .child(stop);
        list = list.child(line);
    }
    list
}

/// Why the plan cannot be made, as the board (and the Review tab) says it.
pub(super) fn plan_error_text(error: &FrontierError) -> String {
    match error {
        FrontierError::Cycle(cycles) => {
            let path = cycles.first().map(|c| c.iter().chain(c.first()).map(|n| number(*n)).collect::<Vec<_>>().join(" → ")).unwrap_or_default();
            t!("plan.tickets.cycle", path = path)
        }
        FrontierError::Duplicates(numbers) => {
            t!("board.start.duplicates", numbers = numbers.iter().map(|n| number(*n)).collect::<Vec<_>>().join(", "))
        }
    }
}

/// What the board says above the columns: the base branch moved, an error, a plan that cannot
/// be made, what cleanup kept.
fn notices(t: Theme, key: &Key, record: &FlowRecord, board: &Board, sessions: &Sessions) -> Vec<El> {
    let mut out = Vec::new();
    if record.waiting.as_deref() == Some(board::base_moved_reason()) {
        let busy: Vec<String> =
            record.sessions.iter().filter(|s| sessions.list.get(&s.id).is_some_and(|ui| ui.state.is_active())).map(|s| s.id.clone()).collect();
        let actions = row()
            .gap(SPACE.sm)
            .child(
                Button::new(t!("board.use_new_base"))
                    .variant(ButtonVariant::Submit)
                    .disabled(board.busy || board.new_base)
                    .on_press(ask(Action::UseNewBase(key.clone())))
                    .build(t.k)
                    .key("devflow-board-new-base"),
            )
            .child(Button::new(t!("board.stop")).variant(ButtonVariant::Neutral).on_press(stop(busy)).build(t.k).key("devflow-board-stop"));
        let alert = Alert::new("devflow-board-base-alert", t!("board.base_moved"))
            .tone(Tone::Warning)
            .detail(t!("board.base_moved.detail", branch = record.base_branch))
            .build(t);
        out.push(col().key("devflow-board-base-moved").w_full().gap(SPACE.sm).child(alert).child(actions));
    }
    if let Some(error) = &board.error {
        out.push(Alert::new("devflow-board-error", error.clone()).tone(Tone::Danger).build(t));
    }
    if let Some(error) = &board.plan_error {
        out.push(Alert::new("devflow-board-plan-error", plan_error_text(error)).tone(Tone::Warning).build(t));
    }
    for (i, kept) in board.kept.iter().enumerate() {
        let text = t!("board.kept", what = kept.what, reason = kept.reason);
        out.push(t.typeset(TextRole::Description, text).key(format!("devflow-board-kept-{i}")).color(t.muted()).wrap());
    }
    out
}

/// The five columns, each with its cards.
fn columns(t: Theme, key: &Key, record: &FlowRecord, board: &Board, tickets: &Tickets, sessions: &Sessions) -> El {
    let states = board::states(record, tickets);
    let now = board.clock.unwrap_or_else(now_ms);
    let mut out = row().key("devflow-board-columns").w_full().gap(SPACE.sm);
    for column in Column::ALL {
        let id = column_id(column);
        let ckey = format!("devflow-board-column-{id}");
        let here: Vec<(u32, TicketState)> = states.iter().copied().filter(|(_, s)| board::column(*s) == column).collect();
        let title = t!("board.column.count", title = column_title(column), count = here.len());
        let mut lane = col()
            .key(ckey.clone())
            .w(0.0)
            .grow(1.0)
            .min_w(CARD_MIN_W)
            .gap(SPACE.sm)
            .child(t.typeset(TextRole::Strong, title).key(format!("{ckey}-title")).color(t.muted()));
        if here.is_empty() {
            lane = lane.child(t.typeset(TextRole::Description, t!("board.column.empty")).key(format!("{ckey}-empty")).color(t.faint()));
        }
        for (n, state) in here {
            lane = lane.child(card(t, key, record, tickets, sessions, n, state, now, board));
        }
        out = out.child(lane);
    }
    out
}

/// Opens `session`'s view.
fn open(session: String) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| {
        s.kernel.slots.get_mut(&STATE).sessions.open = Some(session.clone());
        views::open(s, crate::session::view::VIEW);
    }
}

/// One ticket: its number and title, its session's run state and last steps, its branch and how
/// long its session has run; a reason and Retry when it waits or failed, and "Resolve with agent"
/// on a merge conflict.
#[allow(clippy::too_many_arguments)]
fn card(t: Theme, key: &Key, record: &FlowRecord, tickets: &Tickets, sessions: &Sessions, n: u32, state: TicketState, now: u64, board: &Board) -> El {
    let id = board::ticket_id(n);
    let ckey = format!("devflow-board-card-{}", number(n));
    let title = tickets.get(n).map(|t| t.title.clone()).unwrap_or_default();
    let session = build::session_of(&sessions.saved, key, &id).and_then(|r| sessions.list.get(&r.id));
    let head = row()
        .w_full()
        .gap(SPACE.sm)
        .child(t.typeset(TextRole::Meta, number(n)).key(format!("{ckey}-number")).color(t.faint()))
        .child(t.typeset(TextRole::Row, title).key(format!("{ckey}-title")).grow(1.0).min_w(0.0).wrap());
    let state_line = match session.filter(|_| state == TicketState::Running) {
        Some(ui) => state_text(&ui.state),
        None => state_word(state).to_owned(),
    };
    let ink = match state {
        TicketState::Failed => t.tone(Tone::Danger).fg,
        TicketState::Waiting => t.tone(Tone::Warning).fg,
        TicketState::Done => t.tone(Tone::Success).fg,
        _ => t.muted(),
    };
    let mut status = row()
        .w_full()
        .gap(SPACE.sm)
        .child(t.typeset(TextRole::Description, state_line).key(format!("{ckey}-state")).color(ink).wrap().grow(1.0).min_w(0.0));
    let since = session.and_then(|ui| board.since.get(&ui.id)).filter(|_| state == TicketState::Running);
    if let Some(since) = since {
        status = status.child(t.typeset(TextRole::Meta, elapsed(now.saturating_sub(*since))).key(format!("{ckey}-elapsed")).color(t.faint()));
    }
    let mut about = col().w_full().gap(SPACE.xs).child(head).child(status);
    if let Some(ui) = session.filter(|_| state != TicketState::Done) {
        for (i, step) in ui.steps.list().enumerate() {
            let mark = match step.status {
                StepStatus::Running => "…",
                StepStatus::Done => "✓",
                StepStatus::Failed => "✗",
            };
            let text = if step.title.is_empty() { format!("{mark} {}", step.tool) } else { format!("{mark} {} {}", step.tool, step.title) };
            about = about.child(t.typeset(TextRole::Meta, text).key(format!("{ckey}-step-{i}")).color(t.muted()).wrap());
        }
    }
    // A ticket devflow worked on has a branch; one done in its file before the build has none.
    if session.is_some() {
        about = about.child(t.typeset(TextRole::Meta, build::branch_of(&record.slug, &id)).key(format!("{ckey}-branch")).color(t.faint()).wrap());
    }
    let about = match session {
        Some(ui) => about.key(format!("{ckey}-open")).role("button").label(t!("board.card.open", number = number(n))).on_press(open(ui.id.clone())),
        None => about.key(format!("{ckey}-about")),
    };
    let mut card = col()
        .key(ckey.clone())
        .w_full()
        .px(SPACE.sm + SPACE.xs)
        .py(SPACE.sm + SPACE.xs)
        .gap(SPACE.sm)
        .radius(8.0)
        .fill(t.p.layer1)
        .border(1.0, t.p.border_muted)
        .child(about);
    let reason = record.tickets.iter().find(|r| r.id == id).and_then(|r| r.reason.clone());
    if matches!(state, TicketState::Waiting | TicketState::Failed) {
        if let Some(reason) = &reason {
            card = card.child(t.typeset(TextRole::Description, reason.clone()).key(format!("{ckey}-reason")).color(t.text()).wrap());
        }
        // Stacked, small: a narrow column has room for one button across.
        let mut actions = col().gap(SPACE.xs);
        if state == TicketState::Waiting && reason.as_deref() == Some(t!("board.reason.conflict")) {
            actions = actions.child(
                Button::new(t!("board.card.resolve"))
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .on_press(ask(Action::Resolve(key.clone(), id.clone())))
                    .build(t.k)
                    .key(format!("{ckey}-resolve")),
            );
        }
        actions = actions.child(
            Button::new(t!("board.card.retry"))
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(ask(Action::RetryTicket(key.clone(), id.clone())))
                .build(t.k)
                .key(format!("{ckey}-retry")),
        );
        card = card.child(actions);
    }
    card
}
