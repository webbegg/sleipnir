//! Sleipnir's terminal on `sleipnir-ui`: a VT engine, fed by a [`Source`], shown as immutable
//! [`Snapshot`]s. An optional crate: it knows nothing of opencode, and does not depend on
//! `sleipnir-shell`.
//!
//! Two halves: the engine ([`Terminal`], [`Source`], [`Snapshot`]), and the widget on it
//! ([`TerminalView`] over the app's [`Pane`]), which draws the cells, takes keys, paste and the
//! mouse, selects and copies, and scrolls the history under a scroll bar.
//!
//! # Design
//!
//! Adapted from opencode-rune's `crates/terminal` (MIT; credited in `NOTICE`), with a pure-Rust
//! engine, `alacritty_terminal`'s `Term` and parser, in place of Ghostty over FFI (D2). Its
//! `tty` and event loop are not used: there is no local PTY here. Terminals run on a server's
//! PTY and arrive as a [`Source`].
//!
//! - **Source.** What the app gives: `output`, a blocking [`std::io::Read`], and a [`Control`]
//!   for bytes out (input and the engine's replies, such as the answer to `ESC [ c`) and for
//!   resize. The widget owns the size; a server-owned size, suppressed replies and restoring
//!   from a checkpoint are not built (nothing needs them yet).
//! - **Worker.** [`Terminal::new`] starts one worker thread (`sleipnir-terminal-<n>`) which owns
//!   the engine. A small reader thread beside it (`sleipnir-terminal-<n>-read`) only blocks in
//!   `output.read` and hands chunks over, so the worker can also wait on a timer. The worker
//!   feeds each chunk to the engine at once and shows the screen once 2 ms or 256 KiB of output
//!   have gathered: it builds a [`Snapshot`], stores it and calls the [`rune::Waker`]. The UI
//!   reads [`Terminal::snapshot`] (an `Arc` clone) and sends requests ([`Terminal::resize`],
//!   [`Command`]) the other way. The worker ends when the `Terminal` is dropped; the reader ends
//!   when the output does, so closing the source when the [`Control`] is dropped is the way to
//!   let it go.
//! - **Hidden terminals.** After `set_visible(false)` the worker keeps parsing, so the program
//!   never stalls and the state is right, but builds no snapshot and does not wake the UI;
//!   `set_visible(true)` builds one at once.
//! - **Snapshot.** Plain data with no engine type in it (colours, flags, widths, modes are our
//!   own), so another engine can replace this one. Rows are `Arc<Row>`; a rebuilt snapshot
//!   reuses the previous `Arc` for every row whose content is unchanged.
//! - **Canned.** [`Terminal::canned`] has no process and no threads: it parses its bytes on the
//!   caller's thread, so its snapshot is ready at once and scenes and goldens are deterministic.
//!
//! Not answered (yet): colour and text-area-size queries, clipboard requests.
//!
//! # The widget
//!
//! ```ignore
//! // In the app's state: the pane, which holds the terminal, the selection and the pointer.
//! let pane = Pane::new(Terminal::new(source, 80, 24, waker));
//! // In its view: the screen, as big as the space it is given.
//! TerminalView::new("term", &state.pane).on_pane(|s: &mut App| &mut s.pane).build(t)
//! // Per frame: the title and bell events.
//! for event in state.pane.take_events() { /* ... */ }
//! ```
//!
//! - **Drawing** ([`view`], [`look`], `rows`): the snapshot's rows in Rune's `grid`, in the mono
//!   face on the code ground. Colours go through a theme from the palette (16 base colours, the
//!   256-colour cube and greys, truecolor); bold, italic, dim, inverse, underline and
//!   strikethrough are drawn; wide and emoji cells sit on their own columns. The terminal is
//!   made as many cells as fit the view ([`Pane::fit`] on each layout).
//! - **Input** ([`input`]): pure encoders from a key, a paste or a mouse event and the
//!   terminal's [`Modes`] to bytes (xterm's): arrows follow application cursor mode, Alt is an
//!   `ESC` prefix, Ctrl with a letter is its control character, paste is bracketed while mode
//!   2004 is set, and mouse reports go out in SGR (1006) or the old form only while the
//!   program asks (1000, 1002, 1003). [`Pane`] applies them and writes to the [`Source`].
//! - **Selection** (`select`): a drag selects cells (a double click a word, a triple click a
//!   line) in positions ([`Pos`]) that count from the oldest history row, so it keeps its
//!   place while the view scrolls. The text is the engine's ([`Terminal::text_between`]): rows
//!   joined, a wrapped line in one piece, no trailing blanks. Copy goes through Rune's
//!   clipboard.
//! - **Scrollback** ([`scrollbar`]): the wheel scrolls the history ([`Command::Scroll`]); the
//!   bar's thumb follows `display_offset` over `history`, and dragging it ([`Command::ScrollTo`])
//!   scrolls there. A key press or a paste brings the view back to the screen; output does not
//!   move a view that is reading the history.
//! - **Not here yet**: input-method composition, scrolling while a drag runs past the edge,
//!   box-drawing glyphs as vectors, a find bar, links, and translated strings for the two
//!   labels (the view takes them from the app: [`TerminalView::label`]).

mod engine;
pub mod input;
pub mod look;
mod osc7;
mod pane;
mod rows;
pub mod scrollbar;
mod select;
mod snapshot;
mod source;
mod terminal;
pub mod view;
mod wire;

#[cfg(test)]
mod flood_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod widget_tests;

pub use look::TermPalette;
pub use pane::{Gesture, LINES_PER_NOTCH, Pane, Phase};
pub use snapshot::{Cell, CellFlags, CellWidth, Color, Cursor, CursorShape, Modes, Pos, Row, Snapshot};
pub use source::{Control, Source};
pub use terminal::{Command, MAX_QUEUED_INPUT, TermEvent, Terminal};
pub use view::TerminalView;
