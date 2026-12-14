//! The terminal view: the current tab's panes side by side, each `sleipnir-terminal`'s widget
//! over a [`Pane`] in [`STATE`]. Keys: `flockr-panes`, and `flockr-pane-<i>` per pane.

use rune::{Cx, El, row};
use sleipnir_shell::App;
use sleipnir_terminal::{Pane, TerminalView};
use sleipnir_ui::foundations::{SPACE, Theme};
use sleipnir_ui::palette::Pal;

use crate::{STATE, t};

/// Pane `i` of the current tab, where the widget's handlers change it.
fn pane_mut(s: &mut App, i: usize) -> &mut Pane {
    let st = s.kernel.slots.get_mut(&STATE);
    &mut st.tabs[st.current].panes[i]
}

/// The main view.
pub fn terminal(s: &App, p: &Pal, cx: &mut Cx<App>, _: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let st = s.kernel.slots.get(&STATE);
    let panes = st.tabs.get(st.current).map(|tab| tab.panes.as_slice()).unwrap_or_default();
    let views = panes.iter().enumerate().map(|(i, pane)| {
        TerminalView::new(format!("flockr-pane-{i}"), pane)
            .on_pane(move |s: &mut App| pane_mut(s, i))
            .label(t!("terminal.screen"))
            .scroll_label(t!("terminal.scroll"))
            .build(t)
            .grow(1.0)
            .shrink()
    });
    row().key("flockr-panes").w_full().h_full().gap(SPACE.sm).children(views)
}
