//! `TerminalView`: a terminal's screen as an element.
//!
//! ```ignore
//! TerminalView::new("term", &state.pane)
//!     .on_pane(|s: &mut App| &mut s.pane)
//!     .build(t)
//! ```
//!
//! - **Screen**: the snapshot's rows in Rune's `grid`, drawn in the mono face of
//!   [`TextRole::Code`](sleipnir_ui::foundations::TextRole) on the code ground, one cell
//!   [`TermLook::cell_w`] by [`TermLook::cell_h`]. ANSI colours come from the theme
//!   ([`crate::look`]); bold, italic, dim, inverse, underline, strikethrough, wide and emoji
//!   cells are drawn (the crate's `rows` module). The view is as big as the space it is given, and the
//!   terminal is made as many cells as fit it (after the first layout, then on every resize).
//! - **Cursor**: a filled block while the terminal has the keyboard, an outline when it has
//!   not, or the bar or underline the program asked for; none while the program hides it or
//!   the view is scrolled away from it. It does not blink.
//! - **Keyboard**: the screen is one focus stop and takes the keys: see [`crate::input`] for
//!   the encodings. F6 is not taken, so the keyboard is never trapped; Ctrl+F6 is the
//!   program's. Copy is Cmd+C (macOS) or Ctrl+Shift+C, paste Cmd+V or Ctrl+Shift+V; Shift with
//!   Page Up, Page Down, Home and End scrolls the history.
//! - **Mouse**: while the program asks for the mouse (modes 1000, 1002, 1003) it gets presses,
//!   releases, drags and the wheel, in SGR (1006) or the old form; Shift keeps the mouse for
//!   selecting. Otherwise a drag selects, a double click a word and a triple click a line, and
//!   the wheel scrolls the history.
//! - **Scrollback**: a track beside the screen with a thumb that follows the view's place in
//!   the history; dragging it, or pressing in it, scrolls there.
//! - **Accessibility**: the screen is a `terminal` named by [`label`](TerminalView::label), with
//!   the cursor as its caret.
//!
//! Keyed `<key>` (the view), `<key>-screen` (the focus stop), `<key>-host`, `<key>-cursor`,
//! `<key>-scrollbar` and `<key>-scrollbar-thumb`.
//!
//! The view is stateless: it draws what the app's [`Pane`] holds, and
//! [`on_pane`](TerminalView::on_pane) says where the app keeps it, so the handlers can change it.
//! Without `on_pane` the view is a picture.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use rune::{Cursor as Pointer, El, KeyEvent, PointerButton, PointerEvent, Tx, WheelEvent, col, el, grid, row, spacer, text};
use sleipnir_ui::foundations::{SPACE, Theme};

use crate::look::{TermLook, TermPalette};
use crate::pane::Pane;
use crate::rows::RowCache;
use crate::scrollbar::{self, BAR_W};
use crate::select::Selection;
use crate::snapshot::{CellFlags, CellWidth, CursorShape, Snapshot};
use crate::wire::{self, Pick};

/// The room around the screen.
pub const PAD: f32 = SPACE.md;
/// A bar or an underline cursor's thickness.
const CURSOR_THICKNESS: f32 = 2.0;

/// `TerminalView::new("term", &pane).on_pane(|s: &mut App| &mut s.pane).build(t)`.
pub struct TerminalView {
    key: String,
    label: String,
    scroll_label: String,
    snap: Arc<Snapshot>,
    selection: Option<Selection>,
    focused: bool,
    cell: Rc<Cell<(f32, f32)>>,
    rows: Rc<RefCell<RowCache>>,
    palette: Option<TermPalette>,
    wired: Option<Wired>,
}

/// What `on_pane` wires: every handler, over the app's state type.
struct Wired {
    key: Box<dyn Fn(El) -> El>,
    layout: Box<dyn Fn(El, (f32, f32)) -> El>,
    wheel: Box<dyn Fn(El) -> El>,
    scroll: Box<dyn Fn(El, f32) -> El>,
}

impl TerminalView {
    /// A view of `pane` as it is now.
    pub fn new(key: impl Into<String>, pane: &Pane) -> Self {
        Self {
            key: key.into(),
            label: "Terminal".to_owned(),
            scroll_label: "Scrollback".to_owned(),
            snap: pane.snapshot(),
            selection: pane.selection(),
            focused: pane.focused(),
            cell: pane.cell_handle(),
            rows: pane.rows(),
            palette: None,
            wired: None,
        }
    }

    /// The app's terminal colours (a terminal theme): its sixteen colours, ground, text, cursor
    /// and selection replace the built-in look's. `None` (the default) keeps the built-in look.
    pub fn palette(mut self, palette: Option<TermPalette>) -> Self {
        self.palette = palette;
        self
    }

    /// The screen's name for assistive technology (default "Terminal").
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// The scroll bar's name (default "Scrollback").
    pub fn scroll_label(mut self, label: impl Into<String>) -> Self {
        self.scroll_label = label.into();
        self
    }

    /// Where the app keeps the pane: keys, the pointer, the wheel and the size change it there.
    /// The pane must be the one this view was given.
    pub fn on_pane<S: 'static>(mut self, pane: impl for<'a> Fn(&'a mut S) -> &'a mut Pane + 'static) -> Self {
        let pick: Pick<S> = Rc::new(pane);
        let (for_key, for_layout, for_wheel, for_scroll) = (pick.clone(), pick.clone(), pick.clone(), pick);
        self.wired = Some(Wired {
            key: Box::new(move |screen| {
                let (on_key, on_drag, on_hover, on_secondary, on_focus) =
                    (for_key.clone(), for_key.clone(), for_key.clone(), for_key.clone(), for_key.clone());
                screen
                    .on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| wire::key(&on_key, s, ev, tx))
                    .pointer_buttons([PointerButton::Middle])
                    .on_drag(move |s: &mut S, d: &mut rune::Drag, tx: &mut Tx| wire::drag(on_drag(s), d, tx))
                    .on_pointer_move_local(move |s: &mut S, p: PointerEvent, tx: &mut Tx| {
                        let mods = tx.mods();
                        wire::hover(on_hover(s), p, mods, tx);
                    })
                    .on_secondary_press_local(move |s: &mut S, p: PointerEvent, tx: &mut Tx| {
                        let mods = tx.mods();
                        on_secondary(s).secondary(p.x, p.y, mods);
                    })
                    .on_focus_change(move |s: &mut S, focused: bool, _: &mut Tx| on_focus(s).set_focused(focused))
            }),
            // The cell is the view's own, so the first fit is right even of a pane that was never
            // drawn (the app made it after this view was built).
            layout: Box::new(move |view, cell| {
                let pick = for_layout.clone();
                view.on_layout(move |s: &mut S, r: [f32; 4]| {
                    let pane = pick(s);
                    pane.cell_handle().set(cell);
                    pane.fit(r[2] - 2.0 * PAD - BAR_W, r[3] - 2.0 * PAD);
                })
            }),
            wheel: Box::new(move |view| {
                let pick = for_wheel.clone();
                view.on_wheel(move |s: &mut S, ev: WheelEvent, tx: &mut Tx| wire::wheel(pick(s), &ev, PAD, tx))
            }),
            scroll: Box::new(move |track, h| {
                let pick = for_scroll.clone();
                track.on_drag(move |s: &mut S, d: &mut rune::Drag, tx: &mut Tx| wire::scroll_to(pick(s), d, h, tx))
            }),
        });
        self
    }

    pub fn build(self, t: Theme) -> El {
        let look = TermLook::with_palette(t, self.palette.as_ref());
        self.cell.set((look.cell_w, look.cell_h));
        let snap = &self.snap;
        let rows = self.rows.borrow_mut().rows(snap, &look, self.selection.as_ref());
        let (screen_w, screen_h) = (f32::from(snap.cols) * look.cell_w, f32::from(snap.rows) * look.cell_h);

        let mut screen = grid(snap.cols, look.cell_w, look.cell_h, rows)
            .key(format!("{}-screen", self.key))
            .w(screen_w)
            .h(screen_h)
            .focusable(true)
            // The cursor shows where the keys go; a ring would only draw over the cells.
            .no_focus_ring()
            .cursor(Pointer::Text)
            .label(self.label.clone());
        if snap.cursor.visible {
            screen = screen.grid_caret(snap.cursor.col, snap.cursor.row);
        }
        if let Some(wired) = &self.wired {
            screen = (wired.key)(screen);
        }
        let mut host = el().key(format!("{}-host", self.key)).w(screen_w).h(screen_h).clip_soft(0.0).child(screen);
        host = host.children(cursor(&self.key, &look, snap, self.focused));

        let mut track = scrollbar::track(&format!("{}-scrollbar", self.key), t, snap, screen_h);
        track = if snap.history > 0 { track.role("scrollbar").label(self.scroll_label.clone()) } else { track.a11y_hidden() };
        if let Some(wired) = &self.wired {
            track = (wired.scroll)(track, screen_h);
        }
        let body = row().key(format!("{}-body", self.key)).padding(PAD).child(host).child(spacer()).child(track);
        let mut view = col().key(self.key.clone()).w_full().grow(1.0).min_h(0.0).fill(look.ground).instant_changes().child(body);
        if let Some(wired) = &self.wired {
            view = (wired.wheel)((wired.layout)(view, (look.cell_w, look.cell_h)));
        }
        view
    }
}

/// The cursor's mark over its cell, if it shows.
fn cursor(key: &str, look: &TermLook, snap: &Snapshot, focused: bool) -> Option<El> {
    if !snap.cursor.visible {
        return None;
    }
    let (col, row) = (snap.cursor.col, snap.cursor.row);
    let wide = snap.cell(usize::from(col), usize::from(row)).is_some_and(|c| c.width == CellWidth::WideLead);
    let (x, y) = (f32::from(col) * look.cell_w, f32::from(row) * look.cell_h);
    let w = if wide { 2.0 * look.cell_w } else { look.cell_w };
    // It changes at once, as the program moves it: no easing between shapes or places.
    let mark = el().key(format!("{key}-cursor")).inert().a11y_hidden().instant_changes().transition(rune::Transition::none());
    Some(match (snap.cursor.shape, focused, look.cursor_text) {
        // A palette's cursor is solid, with the cell's character redrawn on it in its own ink;
        // concealed text (SGR 8) stays concealed, as the row draws it.
        (CursorShape::Block, true, Some(ink)) => {
            let mut glyph = String::new();
            if let Some(cell) = snap.cell(usize::from(col), usize::from(row)).filter(|c| c.ch != ' ' && !c.flags.contains(CellFlags::HIDDEN)) {
                cell.push_text(&mut glyph);
            }
            let block = mark.absolute(x, y).size(w, look.cell_h).fill(look.cursor);
            if glyph.is_empty() { block } else { block.child(text(glyph).font(look.style).color(ink).a11y_hidden()) }
        }
        (CursorShape::Block, true, None) => mark.absolute(x, y).size(w, look.cell_h).fill(look.cursor.alpha(0.5)),
        (CursorShape::Block | CursorShape::HollowBlock, ..) => mark.absolute(x, y).size(w, look.cell_h).border(1.0, look.cursor.alpha(0.8)),
        (CursorShape::Bar, ..) => mark.absolute(x, y).size(CURSOR_THICKNESS, look.cell_h).fill(look.cursor),
        (CursorShape::Underline, ..) => mark.absolute(x, y + look.cell_h - CURSOR_THICKNESS).size(w, CURSOR_THICKNESS).fill(look.cursor),
    })
}
