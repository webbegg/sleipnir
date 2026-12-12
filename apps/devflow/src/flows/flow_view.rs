//! One flow (S7): its name and folder, where it stands (researching, planning, "Waiting on you:
//! `<reason>`" with Retry, "Paused: needs `<phase>`", "Ready to build", "Diagnosing the bug", or
//! read only, "continue in a plain session"), and its session: the session view's own parts, so the
//! question dock and the answered rows of S8 are the same ones.
//!
//! At the route approval (a form while `FLOW.md` says `Status: routing` and its Route table has
//! rows) the route table and its label show beside the dock.
//!
//! Once planning wrote a spec or a ticket (S9), tabs over the body choose the session, the spec
//! or the tickets ([`super::plan_view`]); the flow opens on its session. A flow in Build that
//! has a board (S10) gets a Board tab first ([`super::board_view`]) and opens on it; one from
//! Review on gets a Review tab first ([`super::review_view`], S11) and opens on it. A flow waiting
//! in Diagnose, Review or Retro retries that phase's session (or starts it); one waiting because
//! the base branch moved shows no Retry (Use new base is on the board or the review screen).
//!
//! Keys: `devflow-flow` with `-head` (`-back`, `-title`, `-folder`), `-status` (`-state`, `-hint`,
//! `-retry`), `-tabs` (with `-panel` under them), `-body`, `-session` (the session parts),
//! `-route` (`-title`, `-label`, `-<n>`) and `-open-session`.

use rune::{El, Tx, col, row};
use sleipnir_shell::App;
use sleipnir_ui::elements::{Button, ButtonVariant, Tag};
use sleipnir_ui::feedback::empty::EmptyState;
use sleipnir_ui::foundations::{SPACE, TextRole, Theme, Tone};
use sleipnir_ui::icons;
use sleipnir_ui::navigation::{TabSpec, Tabs};

use super::{Action as FlowAction, Key, Line, Screen, Tab, board_view, current, flow_of, line, plan_view, review, review_view};
use crate::flow::doc::{FlowDoc, RouteRow};
use crate::flow::tickets::Plan;
use crate::flow::triage::{self, Label};
use crate::session::hub::Action;
use crate::session::saved::Phase;
use crate::session::view::parts;
use crate::state::STATE;
use crate::t;

/// The width of the route table beside the dock.
const ROUTE_W: f32 = 340.0;

/// The label as the route table says it.
pub fn label_text(label: Label) -> &'static str {
    match label {
        Label::Bug => t!("flow.label.bug"),
        Label::Foggy => t!("flow.label.foggy"),
        Label::Gaps => t!("flow.label.gaps"),
        Label::Clear => t!("flow.label.clear"),
    }
}

/// The flow `key`.
pub fn view(t: Theme, s: &App, key: &Key, reduced: bool) -> El {
    let st = s.kernel.slots.get(&STATE);
    let record = flow_of(&st.sessions.saved, key);
    let doc = st.flows.docs.get(key);
    let line = line(record, doc);
    let session = record.and_then(current).map(|c| c.id.clone());
    let plan = st.flows.plans.get(key).filter(|p| p.has_any());
    let board = st.flows.has_board(&st.sessions.saved, key);
    let reviewing = review::has_review(&st.sessions.saved, key);
    let body = match (plan, board, reviewing) {
        (None, false, false) => body(t, s, doc, session.as_deref(), reduced),
        _ => {
            let tabs = Shown { plan, board, review: reviewing, tab: st.flows.tab };
            tabbed(t, s, key, tabs, doc, session.as_deref(), reduced)
        }
    };
    // In Build the flow waits only on the board, and "the base branch moved" anywhere has its own
    // actions: Retry on the flow's planning session would be wrong there. In Diagnose, Review
    // and Retro, Retry goes to that phase's session, or starts it (S11). Diagnose has neither
    // board nor review screen, so its "Use new base" is here.
    let base_moved = record.is_some_and(|r| r.waiting.as_deref() == Some(crate::flow::board::base_moved_reason()));
    let retry = match record {
        Some(r) if base_moved && r.phase == Phase::Diagnose => Some(Retry::NewBase(key.clone())),
        _ if base_moved => None,
        Some(r) if review::phase_role(r.phase).is_some() => Some(Retry::Flow(key.clone())),
        Some(r) if r.phase == Phase::Build => None,
        _ => session.map(Retry::Session),
    };
    col().key("devflow-flow").w_full().grow(1.0).shrink().child(head(t, key)).child(status(t, &line, retry)).child(body)
}

fn back(s: &mut App, _: &mut Tx) {
    s.kernel.slots.get_mut(&STATE).flows.screen = Screen::List;
}

fn head(t: Theme, key: &Key) -> El {
    let folder = key.0.display().to_string();
    let back = Button::new(t!("flow.back")).variant(ButtonVariant::Neutral).on_press(back).build(t.k).key("devflow-flow-back");
    row()
        .key("devflow-flow-head")
        .w_full()
        .px(SPACE.lg)
        .py(SPACE.md)
        .gap(SPACE.md)
        .center_y()
        .child(back)
        .child(t.typeset(TextRole::Title, key.1.clone()).key("devflow-flow-title"))
        .child(t.typeset(TextRole::Description, folder).key("devflow-flow-folder").color(t.faint()).grow(1.0))
}

/// What the flow's Retry goes to.
enum Retry {
    /// The flow's research or planning session.
    Session(String),
    /// The session of the flow's phase after Build ([`review::retry`]).
    Flow(Key),
    /// Not a Retry: "Use new base", for a flow in Diagnose whose base branch moved.
    NewBase(Key),
}

/// Retry (D26) on the flow's session: it is prompted again, or started again if it is gone.
fn retry(target: &Retry) -> impl Fn(&mut App, &mut Tx) + 'static {
    let (session, action) = match target {
        Retry::Session(session) => (Some(session.clone()), None),
        Retry::Flow(key) => (None, Some(FlowAction::RetryFlow(key.clone()))),
        Retry::NewBase(key) => (None, Some(FlowAction::UseNewBase(key.clone()))),
    };
    move |s: &mut App, _: &mut Tx| {
        let st = s.kernel.slots.get_mut(&STATE);
        if let Some(session) = &session {
            st.sessions.actions.push(Action::Retry { session: session.clone() });
        }
        if let Some(action) = &action {
            st.flows.actions.push(action.clone());
        }
    }
}

fn status(t: Theme, line: &Line, target: Option<Retry>) -> El {
    let tone = match line {
        Line::Waiting(_) => Tone::Warning,
        Line::Build | Line::Building | Line::Diagnose | Line::Done => Tone::Success,
        _ => Tone::Neutral,
    };
    let ink = t.tone(tone).fg;
    let retry = match (line, target) {
        (Line::Waiting(_), Some(target @ Retry::NewBase(_))) => Some(
            Button::new(t!("board.use_new_base")).variant(ButtonVariant::Submit).on_press(retry(&target)).build(t.k).key("devflow-flow-new-base"),
        ),
        (Line::Waiting(_), Some(target)) => {
            Some(Button::new(t!("flow.retry")).variant(ButtonVariant::Neutral).on_press(retry(&target)).build(t.k).key("devflow-flow-retry"))
        }
        _ => None,
    };
    let hint = line.hint().map(|h| t.typeset(TextRole::Description, h).key("devflow-flow-hint").color(t.muted()).wrap());
    let about = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(t.typeset(TextRole::Strong, line.text()).key("devflow-flow-state").color(ink).wrap())
        .children(hint);
    row().key("devflow-flow-status").w_full().px(SPACE.lg).pb(SPACE.md).gap(SPACE.md).center_y().child(about).children(retry)
}

fn select(s: &mut App, id: &str, _: &mut Tx) {
    if let Some(tab) = Tab::from_id(id) {
        s.kernel.slots.get_mut(&STATE).flows.tab = tab;
    }
}

/// What the tabs have to show: the plan planning wrote, if any, the board, in Build, and the
/// review screen, from Review on.
struct Shown<'a> {
    plan: Option<&'a Plan>,
    board: bool,
    review: bool,
    tab: Tab,
}

/// The tabs over the board (in Build) or the review screen (from Review on), the session, the
/// spec and the tickets, and the selected one's panel.
fn tabbed(t: Theme, s: &App, key: &Key, shown: Shown, doc: Option<&FlowDoc>, session: Option<&str>, reduced: bool) -> El {
    let empty = Plan::default();
    let plan = shown.plan.unwrap_or(&empty);
    let tab = match shown.tab {
        Tab::Board if !shown.board => Tab::Session,
        Tab::Review if !shown.review => Tab::Session,
        tab => tab,
    };
    let count = plan.tickets.list.len();
    let mut tickets = TabSpec::new(Tab::Tickets.id(), t!("flow.tab.tickets"));
    if count > 0 {
        tickets = tickets.count(count);
    }
    let mut tabs = Tabs::new("devflow-flow-tabs");
    if shown.board {
        tabs = tabs.tab(Tab::Board.id(), t!("flow.tab.board"));
    }
    if shown.review {
        tabs = tabs.tab(Tab::Review.id(), t!("flow.tab.review"));
    }
    let tabs = tabs
        .tab(Tab::Session.id(), t!("flow.tab.session"))
        .tab(Tab::Spec.id(), t!("flow.tab.spec"))
        .item(tickets)
        .selected(tab.id())
        .label(t!("flow.tabs"))
        .on_select(select)
        .build(t)
        .w_full();
    let (panel, name) = match tab {
        Tab::Board => (board_view::view(t, s, key), t!("flow.tab.board")),
        Tab::Review => (review_view::view(t, s, key), t!("flow.tab.review")),
        Tab::Session => (body(t, s, doc, session, reduced), t!("flow.tab.session")),
        Tab::Spec => (plan_view::spec(t, plan.spec.as_deref()), t!("flow.tab.spec")),
        Tab::Tickets => (plan_view::tickets(t, &plan.tickets), t!("flow.tab.tickets")),
    };
    // The panel sits beside the tabs, not in them, so it can take the height left.
    let panel = col().key("devflow-flow-tabs-panel").role("tabpanel").label(name).w_full().grow(1.0).shrink().min_h(0.0).child(panel);
    col()
        .key("devflow-flow-main")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .gap(SPACE.md)
        .child(row().key("devflow-flow-tabs-row").w_full().px(SPACE.lg).child(tabs))
        .child(panel)
}

/// The route table and its label, as read from `FLOW.md`.
fn route(t: Theme, doc: &FlowDoc) -> El {
    let rows = doc.route();
    let label = triage::route_label(&rows);
    let list = rows.iter().map(|r| route_row(t, r));
    col()
        .key("devflow-flow-route")
        .w(ROUTE_W)
        .shrink()
        .px(SPACE.md)
        .py(SPACE.md)
        .gap(SPACE.sm)
        .radius(8.0)
        .fill(t.p.layer1)
        .border(1.0, t.p.border_muted)
        .child(t.typeset(TextRole::Strong, t!("flow.route.title")).key("devflow-flow-route-title"))
        .child(row().child(Tag::new(t!("flow.route.label", label = label_text(label))).tone(Tone::Accent).build(t).key("devflow-flow-route-label")))
        .children(list)
}

fn route_row(t: Theme, r: &RouteRow) -> El {
    let key = format!("devflow-flow-route-{}", r.number);
    let runs = r.decision.trim().eq_ignore_ascii_case("run");
    let mut name = row().gap(SPACE.sm).center_y().child(
        t.typeset(if runs { TextRole::Row } else { TextRole::Description }, format!("{} {}", r.number, r.phase))
            .key(format!("{key}-phase"))
            .color(if runs { t.text() } else { t.faint() })
            .grow(1.0),
    );
    name = name.child(t.typeset(TextRole::Meta, r.decision.clone()).key(format!("{key}-decision")).color(if runs { t.muted() } else { t.faint() }));
    let mut out = col().key(key.clone()).w_full().gap(1.0).child(name);
    if runs && !r.reason.trim().is_empty() {
        out = out.child(t.typeset(TextRole::Description, r.reason.clone()).key(format!("{key}-reason")).color(t.muted()).wrap());
    }
    out
}

/// "Show the session": the session view's parts draw the session the view has open, so this one
/// is opened first when another is.
fn open_session(session: String) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| s.kernel.slots.get_mut(&STATE).sessions.open = Some(session.clone())
}

fn body(t: Theme, s: &App, doc: Option<&FlowDoc>, session: Option<&str>, reduced: bool) -> El {
    let st = s.kernel.slots.get(&STATE);
    let ui = session.and_then(|id| st.sessions.list.get(id));
    let Some(ui) = ui else {
        return col()
            .key("devflow-flow-body")
            .w_full()
            .grow(1.0)
            .shrink()
            .child(EmptyState::new("devflow-flow-empty", &icons::FOLDER, t!("flow.no_session")).build(t));
    };
    // The session parts draw the session the session view has open (its rows are built from it).
    if st.sessions.open.as_deref() != Some(ui.id.as_str()) {
        let button = Button::new(t!("flow.open_session"))
            .variant(ButtonVariant::Neutral)
            .on_press(open_session(ui.id.clone()))
            .build(t.k)
            .key("devflow-flow-open-session");
        return col().key("devflow-flow-body").w_full().grow(1.0).shrink().px(SPACE.lg).child(button);
    }
    let approval = doc.filter(|d| triage::is_route_approval(d)).filter(|_| !ui.forms.is_empty());
    let session = col().key("devflow-flow-session").grow(1.0).min_w(0.0).shrink().children(parts(t, s, ui, reduced));
    match approval {
        Some(doc) => row().key("devflow-flow-body").w_full().grow(1.0).shrink().px(SPACE.lg).gap(SPACE.lg).child(route(t, doc)).child(session),
        None => row().key("devflow-flow-body").w_full().grow(1.0).shrink().child(session),
    }
}
