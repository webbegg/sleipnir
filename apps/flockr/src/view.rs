//! The terminal view: the tab strip (with more than one tab) over the current tab's pane tree,
//! each pane `sleipnir-terminal`'s widget over a [`Pane`] in [`STATE`]. Keys: `flockr-tabs`
//! (the strip, its tabs `t-<tab id>`), `flockr-panes`, `flockr-split-<depth>-<first pane>`, and
//! `flockr-pane-<id>` per pane.

use rune::{Cx, El, Tx, col, row};
use sleipnir_shell::App;
use sleipnir_terminal::{Pane, TerminalView};
use sleipnir_ui::foundations::{SPACE, Theme};
use sleipnir_ui::navigation::tab_strip::tab_height;
use sleipnir_ui::navigation::{TabItem, tab_strip};
use sleipnir_ui::palette::Pal;

use crate::panes::{Axis, PaneId, Tree};
use crate::{STATE, Tab, t, tabs};

/// Pane `id` of the current tab, where the widget's handlers change it.
fn pane_mut(s: &mut App, id: PaneId) -> &mut Pane {
    let st = s.kernel.slots.get_mut(&STATE);
    match st.tabs.get_mut(st.current).and_then(|tab| tab.terms.get_mut(&id)) {
        Some(term) => &mut term.pane,
        None => &mut st.spare,
    }
}

/// The main view.
pub fn terminal(s: &App, p: &Pal, cx: &mut Cx<App>, _: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let st = s.kernel.slots.get(&STATE);
    let panes = st.tabs.get(st.current).map(|tab| node(t, tab, &tab.tree, 0));
    let body = col().key("flockr-panes").w_full().grow(1.0).min_h(0.0).children(panes);
    let strip = (st.tabs.len() > 1).then(|| {
        let width = cx.layout_size("flockr-tabs").map(|[w, _]| w);
        let items = st.tabs.iter().map(|tab| TabItem::new(tab.id.to_string(), tab.title().unwrap_or(t!("terminal.title")).to_owned()));
        let active = st.tab().map(|tab| tab.id.to_string());
        tab_strip(t, "flockr-tabs", items)
            .active(active.as_deref())
            .viewport_width(width)
            .on_select(|s: &mut App, id, tx: &mut Tx| {
                if let Some(i) = index_of(s, id) {
                    tabs::select_tab(s, i, tx);
                }
            })
            .on_close(|s: &mut App, id, tx: &mut Tx| {
                if let Some(i) = index_of(s, id) {
                    tabs::close_tab(s, i, tx);
                }
            })
            .build(t.k)
    });
    // The kit's strip grows along its parent's axis: in a row one tab high it takes the width,
    // where straight in this column it would take half the height.
    let strip = strip.map(|s| row().key("flockr-tabs-bar").w_full().h(tab_height(t)).child(s));
    col().key("flockr-terminal").w_full().h_full().gap(SPACE.sm).children(strip).child(body)
}

/// The index of the tab the strip keys `id`.
fn index_of(s: &App, id: &str) -> Option<usize> {
    s.kernel.slots.get(&STATE).tabs.iter().position(|tab| tab.id.to_string() == id)
}

/// A subtree: a pane's terminal, or the two sides of a split sharing its room by its ratio.
fn node(t: Theme, tab: &Tab, tree: &Tree, depth: usize) -> El {
    match tree {
        Tree::Leaf(id) => match tab.terms.get(id) {
            Some(term) => {
                let id = *id;
                TerminalView::new(format!("flockr-pane-{id}"), &term.pane)
                    .palette(crate::theme::terminal_palette(t.p))
                    .on_pane(move |s: &mut App| pane_mut(s, id))
                    .label(t!("terminal.screen"))
                    .scroll_label(t!("terminal.scroll"))
                    .build(t)
                    .grow(1.0)
                    .shrink()
            }
            None => col().key(format!("flockr-pane-{id}")).grow(1.0),
        },
        Tree::Split { axis, ratio, a, b } => {
            let side = |tree: &Tree, share: f32| {
                let el = node(t, tab, tree, depth + 1).grow(share);
                match axis {
                    Axis::Row => el.w(0.0).min_w(0.0).h_full(),
                    Axis::Column => el.h(0.0).min_h(0.0).w_full(),
                }
            };
            let split = match axis {
                Axis::Row => row(),
                Axis::Column => col(),
            };
            split
                .key(format!("flockr-split-{depth}-{}", tree.first()))
                .w_full()
                .h_full()
                .gap(SPACE.sm)
                .child(side(a, *ratio))
                .child(side(b, 1.0 - ratio))
        }
    }
}
