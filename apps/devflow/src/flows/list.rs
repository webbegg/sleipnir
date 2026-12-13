//! The flows list (S7), which is what the connected home shows: the server's version and address,
//! "New flow", and each flow with Resume. The flows are those in `flows.json` and those found as
//! `.scratch/*/FLOW.md` in their project folders; a flow devflow does not know is resumed by its
//! `FLOW.md`.
//!
//! Keys: `devflow-connected` (the screen), `devflow-server` with `-version` and `-address`,
//! `devflow-new-flow`, `devflow-flows` (the empty state), `devflow-flow-list` with its rows
//! `devflow-flow-row-<i>` (`-title`, `-meta`, `-resume`) and `devflow-flows-error`.

use rune::{El, Tx, col, row, text};
use sleipnir_shell::App;
use sleipnir_ui::elements::{Button, ButtonVariant};
use sleipnir_ui::feedback::empty::EmptyState;
use sleipnir_ui::foundations::{SPACE, TextRole, Theme, Tone};
use sleipnir_ui::icons;
use sleipnir_ui::style::{H2, UI};

use super::{Action, Key, Row, Screen, flow_of};
use crate::state::{STATE, State};
use crate::t;

/// The connected home: by the screen, the list, the new-flow form or one flow.
pub fn view(t: Theme, s: &App, version: &str, address: &str, reduced: bool) -> El {
    let st = s.kernel.slots.get(&STATE);
    match &st.flows.screen {
        Screen::List => list(t, st, version, address),
        Screen::New => col().key("devflow-connected").w_full().grow(1.0).shrink().child(super::form::view(t, &st.flows.form)),
        Screen::Flow(key) => col().key("devflow-connected").w_full().grow(1.0).shrink().child(super::flow_view::view(t, s, key, reduced)),
    }
}

fn new_flow(s: &mut App, _: &mut Tx) {
    let flows = &mut s.kernel.slots.get_mut(&STATE).flows;
    flows.error = None;
    flows.screen = Screen::New;
}

/// The server's version and address, with "New flow" at the end.
fn head(t: Theme, version: &str, address: &str) -> El {
    let p = t.p;
    let server = col()
        .key("devflow-server")
        .grow(1.0)
        .gap(4.0)
        .child(text(t!("home.server", version = version)).key("devflow-version").font(H2).color(p.text))
        .child(text(t!("home.address", address = address)).key("devflow-address").font(UI).color(p.muted));
    let new = Button::new(t!("home.new_flow")).variant(ButtonVariant::Submit).on_press(new_flow).build(t.k).key("devflow-new-flow");
    row().key("devflow-home-head").w_full().padding(32.0).gap(SPACE.md).center_y().child(server).child(new)
}

fn list(t: Theme, st: &State, version: &str, address: &str) -> El {
    let rows = st.flows.rows(&st.sessions.saved);
    let body = if rows.is_empty() {
        EmptyState::new("devflow-flows", &icons::FOLDER, t!("home.flows.empty")).hint(t!("home.flows.hint")).build(t)
    } else {
        let busy = |key: &Key| st.flows.resuming.contains(key) || st.flows.resume_running.contains(key);
        let list = rows.iter().enumerate().map(|(i, r)| flow_row(t, i, r, busy(&r.key)));
        col().key("devflow-flow-list").w_full().px(32.0).gap(SPACE.sm).children(list)
    };
    let error =
        st.flows.error.as_ref().map(|e| t.typeset(TextRole::Description, e.clone()).key("devflow-flows-error").color(t.tone(Tone::Danger).fg).wrap());
    col().key("devflow-connected").w_full().grow(1.0).shrink().child(head(t, version, address)).children(error).child(body)
}

/// Resume: a flow devflow knows reopens its state; one it does not is read from its `FLOW.md`,
/// once: a press while that is in flight asks for nothing more (it would start a second planning
/// session).
fn resume(key: Key) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.flows.error = None;
        if flow_of(&st.sessions.saved, &key).is_some() {
            st.flows.open(&mut st.sessions, key.clone());
        } else if st.flows.resuming.insert(key.clone()) {
            st.flows.actions.push(Action::Resume(key.clone()));
        }
    }
}

/// The project folder's own name, for a row's meta line.
fn folder_name(key: &Key) -> String {
    key.0.file_name().map_or_else(|| key.0.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// A row; `busy`: its Resume is in flight.
fn flow_row(t: Theme, i: usize, r: &Row, busy: bool) -> El {
    let key = format!("devflow-flow-row-{i}");
    let state = match (&r.line, &r.status) {
        (Some(line), _) => line.text(),
        (None, Some(status)) => t!("flows.row.plain", status = status),
        (None, None) => t!("flows.row.plain", status = t!("flows.row.unknown")),
    };
    let about = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(t.typeset(TextRole::Strong, r.key.1.clone()).key(format!("{key}-title")))
        .child(t.typeset(TextRole::Description, format!("{} · {state}", folder_name(&r.key))).key(format!("{key}-meta")).color(t.muted()).wrap());
    let resume = Button::new(if busy { t!("flows.row.resuming") } else { t!("flows.row.resume") })
        .variant(ButtonVariant::Neutral)
        .disabled(busy)
        .on_press(resume(r.key.clone()))
        .build(t.k)
        .key(format!("{key}-resume"));
    row().key(key).w_full().px(SPACE.md).py(SPACE.md).gap(SPACE.md).center_y().radius(8.0).fill(t.p.layer1).child(about).child(resume)
}
