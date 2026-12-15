//! The dogfood keys, on the focused pane: copy ⌘C, paste ⌘V (bracketed when the program asks),
//! select all ⌘A and clear ⌘K, each a command in the palette with its shortcut. With the
//! terminal focused its widget takes ⌘C (with a selection) and ⌘V itself; the commands are what
//! the palette runs and what a ⌘ chord the widget leaves to the app reaches.

use rune::{ClipboardContent, Tx};
use sleipnir_shell::App;
use sleipnir_terminal::{Command, Pane, Pos};

use crate::STATE;

/// The current tab's focused pane.
fn focused(s: &mut App) -> Option<&mut Pane> {
    let st = s.kernel.slots.get_mut(&STATE);
    let tab = st.tabs.get_mut(st.current)?;
    let focus = tab.focus;
    tab.terms.get_mut(&focus).map(|term| &mut term.pane)
}

/// Puts the focused pane's selection on the clipboard.
pub fn copy(s: &mut App, tx: &mut Tx) {
    if let Some(text) = focused(s).and_then(|pane| pane.selected_text()) {
        tx.copy(text);
    }
}

/// Pastes the clipboard into the focused pane's program, bracketed when it asked.
pub fn paste(_: &mut App, tx: &mut Tx) {
    tx.read_clipboard(|s: &mut App, content: &ClipboardContent, _: &mut Tx| {
        let text = content.text();
        if let (false, Some(pane)) = (text.is_empty(), focused(s)) {
            pane.paste(text);
        }
    });
}

/// Selects the focused pane's whole text, scrollback included.
pub fn select_all(s: &mut App, _: &mut Tx) {
    if let Some(pane) = focused(s) {
        let snap = pane.snapshot();
        let last = (snap.history + usize::from(snap.rows)).saturating_sub(1);
        pane.select(Pos { line: 0, col: 0 }, Pos { line: last, col: snap.cols.saturating_sub(1) });
    }
}

/// Clears the focused pane: its scrollback and screen go, and the program is sent Ctrl-L to
/// draw its prompt again.
pub fn clear(s: &mut App, _: &mut Tx) {
    if let Some(pane) = focused(s) {
        pane.clear_selection();
        pane.terminal().command(Command::Clear);
    }
}
