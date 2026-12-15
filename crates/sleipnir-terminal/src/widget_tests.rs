//! Tests of the widget: the view in a headless window, and the pane's rules on their own.
//!
//! The input rules (`Pane`) are driven with plain values over a canned terminal whose control
//! records what it is sent; the wiring (focus, keys, clipboard, the wheel, the size) through
//! Rune's headless runtime.

use std::io;
use std::sync::{Arc, Mutex};

use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, WheelEvent, col};
use sleipnir_ui::elements::testing::{a11y, both, info};
use sleipnir_ui::foundations::Theme;

use crate::input::Button;
use crate::look::TermLook;
use crate::pane::{Gesture, Phase};
use crate::{Command, Control, Pane, Terminal, TerminalView};

const WIN: (f32, f32) = (480.0, 360.0);

#[derive(Default)]
struct Seen {
    written: Vec<u8>,
    resizes: Vec<(u16, u16)>,
}

/// A control that records what the terminal sends.
struct Rec(Arc<Mutex<Seen>>);

impl Control for Rec {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().written.extend_from_slice(bytes);
        Ok(())
    }

    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.0.lock().unwrap().resizes.push((cols, rows));
        Ok(())
    }
}

type Log = Arc<Mutex<Seen>>;

fn written(log: &Log) -> Vec<u8> {
    std::mem::take(&mut log.lock().unwrap().written)
}

fn canned(bytes: &[u8], cols: u16, rows: u16) -> (Terminal, Log) {
    let log = Log::default();
    (Terminal::canned_with_control(bytes, cols, rows, Box::new(Rec(log.clone()))), log)
}

// --- the pane on its own: cells are 10 by 20 points ---

fn pane(bytes: &str, cols: u16, rows: u16) -> (Pane, Log) {
    let (term, log) = canned(bytes.as_bytes(), cols, rows);
    let pane = Pane::new(term);
    pane.cell_handle().set((10.0, 20.0));
    (pane, log)
}

/// A pointer event in the middle of the cell `col`, `row`.
fn at(phase: Phase, col: u16, row: u16) -> Gesture {
    Gesture {
        phase,
        button: Button::Left,
        x: (f32::from(col) + 0.5) * 10.0,
        y: (f32::from(row) + 0.5) * 20.0,
        travel: if phase == Phase::Down { 0.0 } else { 40.0 },
        clicks: 1,
        mods: Mods::default(),
    }
}

/// Presses at one cell, drags to another and lets go.
fn drag(pane: &mut Pane, from: (u16, u16), to: (u16, u16)) {
    pane.drag(at(Phase::Down, from.0, from.1));
    pane.drag(at(Phase::Move, to.0, to.1));
    pane.drag(at(Phase::Up, to.0, to.1));
}

#[test]
fn terminal_selection_a_drag_selects_across_a_wrapped_line_in_one_piece() {
    let (mut pane, _) = pane("abcdefghijKLMNO\r\nnext", 10, 4);
    drag(&mut pane, (0, 0), (3, 2));
    assert_eq!(pane.selected_text().as_deref(), Some("abcdefghijKLMNO\nnext"), "no break where the terminal wrapped");
    drag(&mut pane, (8, 0), (1, 1));
    assert_eq!(pane.selected_text().as_deref(), Some("ijKL"), "inside the wrap");
    drag(&mut pane, (3, 2), (0, 0));
    assert_eq!(pane.selected_text().as_deref(), Some("abcdefghijKLMNO\nnext"), "dragged upwards");
}

#[test]
fn terminal_selection_trailing_blanks_are_trimmed() {
    let (mut pane, _) = pane("one   \r\ntwo", 10, 3);
    drag(&mut pane, (0, 0), (9, 1));
    assert_eq!(pane.selected_text().as_deref(), Some("one\ntwo"), "to the row's end, no blanks");
    drag(&mut pane, (0, 0), (9, 0));
    assert_eq!(pane.selected_text().as_deref(), Some("one"));
}

#[test]
fn terminal_selection_a_click_selects_nothing_a_double_click_a_word_and_a_triple_click_a_line() {
    let (mut pane, _) = pane("git commit -m wip", 30, 3);
    pane.drag(at(Phase::Down, 6, 0));
    pane.drag(at(Phase::Up, 6, 0));
    assert_eq!(pane.selected_text(), None, "a click that does not move selects nothing");

    pane.drag(Gesture { clicks: 2, ..at(Phase::Down, 6, 0) });
    pane.drag(Gesture { clicks: 2, ..at(Phase::Up, 6, 0) });
    assert_eq!(pane.selected_text().as_deref(), Some("commit"));
    pane.drag(Gesture { clicks: 2, ..at(Phase::Down, 6, 0) });
    pane.drag(at(Phase::Move, 16, 0));
    assert_eq!(pane.selected_text().as_deref(), Some("commit -m wip"), "a drag after a double click grows by the cell");

    pane.drag(Gesture { clicks: 3, ..at(Phase::Down, 2, 0) });
    assert_eq!(pane.selected_text().as_deref(), Some("git commit -m wip"), "the line, without its blanks");
    pane.drag(at(Phase::Up, 2, 0));
}

#[test]
fn terminal_selection_ends_when_the_user_types_and_keeps_its_text_while_the_view_scrolls() {
    let lines: String = (1..=10).map(|n| format!("line{n}\r\n")).collect();
    let (mut pane, log) = pane(&lines, 10, 4);
    assert_eq!(pane.snapshot().history, 7);
    drag(&mut pane, (0, 0), (4, 1));
    let said = pane.selected_text();
    assert_eq!(said.as_deref(), Some("line8\nline9"));
    pane.scroll(3);
    assert_eq!(pane.snapshot().display_offset, 3);
    assert_eq!(pane.selected_text(), said, "the selection is on the same text, wherever the view is");
    assert!(pane.press_key(&KeyEvent { key: Key::Text("x".into()), mods: Mods::default() }));
    assert_eq!(pane.selected_text(), None, "typing clears it");
    assert_eq!(written(&log), b"x");
}

#[test]
fn terminal_selection_shift_selects_while_the_program_has_the_mouse() {
    let (mut pane, log) = pane("\x1b[?1000h\x1b[?1006hhello world", 20, 3);
    let shift = Mods { shift: true, ..Mods::default() };
    pane.drag(Gesture { mods: shift, ..at(Phase::Down, 0, 0) });
    pane.drag(Gesture { mods: shift, ..at(Phase::Move, 4, 0) });
    pane.drag(Gesture { mods: shift, ..at(Phase::Up, 4, 0) });
    assert_eq!(pane.selected_text().as_deref(), Some("hello"));
    assert!(written(&log).is_empty(), "the program heard none of it");
}

#[test]
fn terminal_mouse_drag_reports_press_motion_and_release_to_a_program_that_asks_for_it() {
    let (mut pane, log) = pane("\x1b[?1002h\x1b[?1006h", 20, 5);
    pane.drag(at(Phase::Down, 2, 1));
    pane.drag(at(Phase::Move, 4, 1));
    pane.drag(at(Phase::Up, 4, 1));
    assert_eq!(written(&log), b"\x1b[<0;3;2M\x1b[<32;5;2M\x1b[<0;5;2m");
    assert_eq!(pane.selected_text(), None, "the mouse is the program's: nothing selected");
    pane.hover(5.0, 5.0, Mods::default());
    assert!(written(&log).is_empty(), "1002 has no motion without a button");
    assert!(pane.secondary(5.0, 5.0, Mods::default()));
    assert_eq!(written(&log), b"\x1b[<2;1;1M\x1b[<2;1;1m");
}

#[test]
fn terminal_mouse_motion_without_a_button_is_reported_in_mode_1003_only() {
    let (mut pane, log) = pane("\x1b[?1003h\x1b[?1006h", 20, 5);
    pane.hover(35.0, 45.0, Mods::default());
    assert_eq!(written(&log), b"\x1b[<35;4;3M");
    let (mut off, log) = self::pane("", 20, 5);
    off.hover(35.0, 45.0, Mods::default());
    assert!(!off.secondary(5.0, 5.0, Mods::default()));
    assert!(written(&log).is_empty(), "no mouse mode, no report");
}

#[test]
fn terminal_mouse_the_wheel_is_a_report_arrow_keys_or_the_history_by_what_the_program_asked() {
    // Mouse reporting: buttons 64 and 65.
    let (mut pane, log) = pane("\x1b[?1000h\x1b[?1006h", 20, 5);
    assert!(pane.wheel(2.0, 5.0, 5.0, Mods::default()));
    assert_eq!(written(&log), b"\x1b[<64;1;1M\x1b[<64;1;1M");
    assert!(pane.wheel(-1.0, 5.0, 5.0, Mods::default()));
    assert_eq!(written(&log), b"\x1b[<65;1;1M");
    // Shift keeps it for scrolling.
    let lines: String = (1..=12).map(|n| format!("line{n}\r\n")).collect();
    let (mut reporting, log) = self::pane(&format!("\x1b[?1000h{lines}"), 20, 4);
    reporting.wheel(2.0, 5.0, 5.0, Mods { shift: true, ..Mods::default() });
    assert_eq!(reporting.snapshot().display_offset, 2);
    assert!(written(&log).is_empty());
    // The alternate screen has no history: arrow keys.
    let (mut alt, log) = self::pane("\x1b[?1049h", 20, 4);
    alt.wheel(2.0, 5.0, 5.0, Mods::default());
    assert_eq!(written(&log), b"\x1b[A\x1b[A");
    // Otherwise the history, in whole lines: a fraction waits for the rest.
    let (mut plain, log) = self::pane(&lines, 20, 4);
    plain.wheel(0.5, 5.0, 5.0, Mods::default());
    assert_eq!(plain.snapshot().display_offset, 0);
    plain.wheel(0.5, 5.0, 5.0, Mods::default());
    assert_eq!(plain.snapshot().display_offset, 1);
    assert!(written(&log).is_empty());
}

#[test]
fn terminal_paste_is_plain_until_the_program_sets_bracketed_paste() {
    let (mut plain, log) = pane("", 20, 3);
    plain.paste("echo hi\npwd");
    assert_eq!(written(&log), b"echo hi\rpwd");
    let (mut bracketed, log) = self::pane("\x1b[?2004h", 20, 3);
    bracketed.paste("echo hi\npwd");
    assert_eq!(written(&log), b"\x1b[200~echo hi\rpwd\x1b[201~");
    bracketed.paste("");
    assert!(written(&log).is_empty());
}

#[test]
fn terminal_paste_and_typing_bring_a_scrolled_view_back_to_the_screen() {
    let lines: String = (1..=12).map(|n| format!("line{n}\r\n")).collect();
    let (mut pane, _) = pane(&lines, 20, 4);
    pane.scroll(3);
    assert_eq!(pane.snapshot().display_offset, 3);
    pane.paste("x");
    assert_eq!(pane.snapshot().display_offset, 0);
    pane.scroll(3);
    pane.press_key(&KeyEvent { key: Key::Enter, mods: Mods::default() });
    assert_eq!(pane.snapshot().display_offset, 0);
}

// --- the view in a window ---

struct Demo {
    t: Theme<'static>,
    pane: Pane,
    size: (f32, f32),
    palette: Option<crate::TermPalette>,
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    let v = TerminalView::new("t", &s.pane).palette(s.palette).on_pane(|s: &mut Demo| &mut s.pane).build(s.t);
    rune::el().w_full().h_full().child(col().key("window").w(s.size.0).h(s.size.1).child(v))
}

fn mount(t: Theme<'static>, bytes: &str) -> (Runtime<Demo>, Log) {
    let (term, log) = canned(bytes.as_bytes(), 40, 10);
    let mut rt = Runtime::new(Demo { t, pane: Pane::new(term), size: WIN, palette: None }, view, WIN, Env::new(t.dark(), 2.0));
    settle(&mut rt);
    (rt, log)
}

/// The focused cursor under a palette: its fill, and the text drawn on it with its ink.
fn palette_cursor(bytes: &str) -> (rune::Color, Vec<(String, Option<rune::Color>)>) {
    let (mut rt, _) = mount(both()[0], bytes);
    rt.update(|s, _| s.palette = Some(crate::look::tests::palette()));
    focus(&mut rt);
    let all = rt.elements();
    let mark = all.iter().find(|e| e.key.as_deref() == Some("t-cursor")).expect("a cursor");
    let inside = all.iter().filter(|e| e.path.starts_with(&mark.path) && e.path != mark.path);
    (mark.fill, inside.filter_map(|e| e.text.clone().map(|t| (t, e.text_color))).collect())
}

/// A palette's block cursor is solid in its colour, with the cell's character redrawn on it in
/// the cursor's text colour; on a blank cell, and on concealed (SGR 8) text, it draws none.
#[test]
fn terminal_look_palette_cursor_is_solid_and_redraws_its_glyph_but_never_concealed_text() {
    let p = crate::look::tests::palette();
    let (fill, glyphs) = palette_cursor("ab\x1b[D");
    assert_eq!(fill, p.cursor);
    assert_eq!(glyphs, [("b".to_owned(), Some(p.cursor_text))]);
    assert_eq!(palette_cursor("ab").1, [], "a blank cell: no glyph");
    assert_eq!(palette_cursor("a\x1b[8mpw\x1b[0m\x1b[D").1, [], "concealed text stays concealed");
    let (_, wide) = palette_cursor("a\u{6f22}\x1b[2D");
    assert_eq!(wide, [("\u{6f22}".to_owned(), Some(p.cursor_text))], "a wide cell's character");
}

fn settle(rt: &mut Runtime<Demo>) {
    for _ in 0..4 {
        rt.frame(0.0);
    }
    // Whatever eases (a fill, a thumb) has come to rest.
    for _ in 0..600 {
        if !rt.frame(1.0 / 60.0) {
            return;
        }
    }
}

fn focus(rt: &mut Runtime<Demo>) {
    rt.update(|_, tx| tx.focus("t-screen", false));
    settle(rt);
}

fn press(rt: &mut Runtime<Demo>, key: Key, mods: Mods) {
    press_ev(rt, KeyEvent { key, mods });
}

fn press_ev(rt: &mut Runtime<Demo>, ev: KeyEvent) {
    rt.key(ev);
    settle(rt);
}

fn none() -> Mods {
    Mods::default()
}

/// The window point in the middle of the cell `col`, `row` of the screen.
fn cell_point(rt: &Runtime<Demo>, col: u16, row: u16) -> (f32, f32) {
    let look = TermLook::new(rt.state.t);
    let r = info(rt, "t-screen").rect;
    (r[0] + (f32::from(col) + 0.5) * look.cell_w, r[1] + (f32::from(row) + 0.5) * look.cell_h)
}

fn click_cell(rt: &mut Runtime<Demo>, col: u16, row: u16) {
    let (x, y) = cell_point(rt, col, row);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn drag_cells(rt: &mut Runtime<Demo>, from: (u16, u16), to: (u16, u16)) {
    let (x0, y0) = cell_point(rt, from.0, from.1);
    let (x1, y1) = cell_point(rt, to.0, to.1);
    rt.pointer_down(x0, y0);
    rt.frame(0.0);
    rt.pointer_move(x1, y1);
    rt.frame(0.0);
    rt.pointer_up(x1, y1);
    settle(rt);
}

fn wheel(rt: &mut Runtime<Demo>, ticks: f32) {
    let (x, y) = cell_point(rt, 2, 2);
    rt.wheel_event(WheelEvent::new(0.0, ticks * 48.0).at(x, y).ticks(Some(ticks)));
    settle(rt);
}

/// Ctrl+C as a platform sends it: text with Ctrl on macOS, a command key elsewhere.
fn ctrl_c() -> KeyEvent {
    if cfg!(target_os = "macos") {
        KeyEvent { key: Key::Text("c".into()), mods: Mods { ctrl: true, ..none() } }
    } else {
        KeyEvent { key: Key::Command('c'), mods: Mods { ctrl: true, cmd: true, ..none() } }
    }
}

/// The platform's copy (or paste) chord for `letter`: Cmd on macOS, Ctrl+Shift elsewhere.
fn chord(letter: char) -> KeyEvent {
    let mods =
        if cfg!(target_os = "macos") { Mods { cmd: true, logo: true, ..none() } } else { Mods { ctrl: true, cmd: true, shift: true, ..none() } };
    KeyEvent { key: Key::Command(letter), mods }
}

#[test]
fn terminal_view_is_a_named_terminal_and_one_focus_stop() {
    for t in both() {
        let (rt, _) = mount(t, "hi");
        let node = a11y(&rt, "t-screen").unwrap();
        assert_eq!((node["role"].as_str(), node["name"].as_str()), (Some("terminal"), Some("Terminal")));
        assert!(info(&rt, "t-screen").focusable);
        assert!(a11y(&rt, "t-scrollbar").is_none(), "no history, no scroll bar to read");
    }
}

#[test]
fn terminal_view_makes_the_terminal_as_many_cells_as_fit_and_tells_the_source() {
    for t in both() {
        let (mut rt, log) = mount(t, "hi");
        let look = TermLook::new(t);
        let (cols, rows) =
            (((WIN.0 - 2.0 * crate::view::PAD - 8.0) / look.cell_w).floor() as u16, ((WIN.1 - 2.0 * crate::view::PAD) / look.cell_h).floor() as u16);
        let snap = rt.state.pane.snapshot();
        assert_eq!((snap.cols, snap.rows), (cols, rows));
        assert_eq!(log.lock().unwrap().resizes.last(), Some(&(cols, rows)), "the source is told");
        let r = info(&rt, "t-screen").rect;
        assert_eq!((r[2], r[3]), (f32::from(cols) * look.cell_w, f32::from(rows) * look.cell_h), "the screen is exactly its cells");

        rt.update(|s, _| s.size = (300.0, 200.0));
        settle(&mut rt);
        let (smaller_cols, smaller_rows) =
            (((300.0 - 2.0 * crate::view::PAD - 8.0) / look.cell_w).floor() as u16, ((200.0 - 2.0 * crate::view::PAD) / look.cell_h).floor() as u16);
        let snap = rt.state.pane.snapshot();
        assert_eq!((snap.cols, snap.rows), (smaller_cols, smaller_rows), "a smaller view, fewer cells");
        assert_eq!(log.lock().unwrap().resizes.last(), Some(&(smaller_cols, smaller_rows)));
        assert_eq!(snap.row_text(0), "hi", "the text came along");
    }
}

#[test]
fn terminal_view_the_cursor_marks_its_cell_and_a_wide_character_under_it_takes_two() {
    let t = both()[1];
    let look = TermLook::new(t);
    let (mut rt, _) = mount(t, "ab");
    let screen = info(&rt, "t-screen").rect;
    let cur = info(&rt, "t-cursor");
    assert_eq!(cur.rect[..2], [screen[0] + 2.0 * look.cell_w, screen[1]], "after the two letters");
    assert_eq!(cur.rect[2..], [look.cell_w, look.cell_h]);
    assert_eq!(cur.fill.a, 0.0, "the keyboard is elsewhere: an outline, not a block");
    assert!(cur.border_color.is_some());
    focus(&mut rt);
    let cur = info(&rt, "t-cursor");
    assert!(cur.fill.a > 0.0 && cur.border_color.is_none(), "with the keyboard: a block");

    // On a wide character's lead: two cells.
    let (rt, _) = mount(t, "ab\u{6f22}\x1b[2D");
    assert_eq!(rt.state.pane.snapshot().cursor.col, 2);
    assert_eq!(info(&rt, "t-cursor").rect[2], 2.0 * look.cell_w);

    // The program hides it, or asks for a bar.
    let (rt, _) = mount(t, "ab\x1b[?25l");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("t-cursor")));
    let (rt, _) = mount(t, "\x1b[6 q");
    assert_eq!(info(&rt, "t-cursor").rect[2], 2.0, "a bar is two points wide");
    let (rt, _) = mount(t, "\x1b[4 q");
    assert_eq!(info(&rt, "t-cursor").rect[3], 2.0, "an underline two points tall");
}

#[test]
fn terminal_keys_enter_arrows_ctrl_c_and_alt_reach_the_source() {
    let (mut rt, log) = mount(both()[0], "");
    focus(&mut rt);
    press(&mut rt, Key::Enter, none());
    assert_eq!(written(&log), b"\r");
    press(&mut rt, Key::Up, none());
    press(&mut rt, Key::Left, none());
    assert_eq!(written(&log), b"\x1b[A\x1b[D", "normal cursor mode");
    press_ev(&mut rt, ctrl_c());
    assert_eq!(written(&log), [3], "Ctrl+C is ETX");
    press(&mut rt, Key::Text("b".into()), Mods { alt: true, ..none() });
    assert_eq!(written(&log), b"\x1bb", "Alt is an ESC prefix");
    press(&mut rt, Key::Text("ls".into()), none());
    press(&mut rt, Key::Backspace, none());
    press(&mut rt, Key::Tab, none());
    press(&mut rt, Key::Escape, none());
    assert_eq!(written(&log), b"ls\x7f\t\x1b");
}

#[test]
fn terminal_keys_arrows_are_application_arrows_while_the_program_sets_mode_1() {
    let (mut rt, log) = mount(both()[0], "\x1b[?1h");
    focus(&mut rt);
    press(&mut rt, Key::Up, none());
    press(&mut rt, Key::Home, none());
    assert_eq!(written(&log), b"\x1bOA\x1bOH");
}

#[test]
fn terminal_keys_f6_and_what_the_app_owns_are_not_taken() {
    let (mut rt, log) = mount(both()[0], "");
    focus(&mut rt);
    press(&mut rt, Key::Function(6), none());
    assert!(written(&log).is_empty(), "F6 leaves the terminal, so the keyboard is never trapped");
    press(&mut rt, Key::Function(6), Mods { ctrl: true, ..none() });
    assert_eq!(written(&log), b"\x1b[17;5~", "Ctrl+F6 is the program's");
    press_ev(&mut rt, chord('k'));
    assert!(written(&log).is_empty(), "a chord of the app's reaches no program");
}

#[test]
fn terminal_keys_shift_page_keys_scroll_the_history_and_leave_the_program_out_of_it() {
    let lines: String = (1..=80).map(|n| format!("line{n}\r\n")).collect();
    let (mut rt, log) = mount(both()[0], &lines);
    focus(&mut rt);
    let shift = Mods { shift: true, ..none() };
    press(&mut rt, Key::PageUp, shift);
    let up = rt.state.pane.snapshot().display_offset;
    assert!(up > 0, "a page up into the history");
    press(&mut rt, Key::Home, shift);
    let s = rt.state.pane.snapshot();
    assert_eq!(s.display_offset, s.history, "the oldest line");
    press(&mut rt, Key::End, shift);
    assert_eq!(rt.state.pane.snapshot().display_offset, 0);
    assert!(written(&log).is_empty());
}

#[test]
fn terminal_paste_the_chord_pastes_the_clipboard_bracketed_while_the_program_asks() {
    for (mode, expected) in [("", &b"echo hi\rpwd"[..]), ("\x1b[?2004h", &b"\x1b[200~echo hi\rpwd\x1b[201~"[..])] {
        let (mut rt, log) = mount(both()[0], mode);
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        board.set_text("echo hi\npwd");
        focus(&mut rt);
        press_ev(&mut rt, chord('v'));
        assert_eq!(written(&log), expected);
    }
}

#[test]
fn terminal_mouse_an_sgr_report_is_written_while_1000_and_1006_are_set() {
    let (mut rt, log) = mount(both()[0], "\x1b[?1000h\x1b[?1006h");
    click_cell(&mut rt, 3, 2);
    assert_eq!(written(&log), b"\x1b[<0;4;3M\x1b[<0;4;3m", "press and release at column 4, row 3");
    assert_eq!(rt.state.pane.selected_text(), None, "a click the program heard selects nothing");
    drag_cells(&mut rt, (1, 1), (5, 1));
    let w = written(&log);
    assert!(w.starts_with(b"\x1b[<0;2;2M") && w.ends_with(b"\x1b[<0;6;2m"), "{}", String::from_utf8_lossy(&w));
}

#[test]
fn terminal_mouse_nothing_is_written_when_no_mouse_mode_is_set_and_the_drag_selects() {
    let (mut rt, log) = mount(both()[0], "hello world");
    click_cell(&mut rt, 3, 0);
    assert!(written(&log).is_empty());
    drag_cells(&mut rt, (0, 0), (4, 0));
    assert!(written(&log).is_empty(), "the mouse is the terminal's");
    assert_eq!(rt.state.pane.selected_text().as_deref(), Some("hello"));
    let row = rt.state.pane.snapshot().lines[0].clone();
    assert!(rt.state.pane.selection().unwrap().span(0, &row) == Some((0, 5)));
}

#[test]
fn terminal_mouse_the_wheel_over_a_program_that_asked_for_the_mouse_is_reported() {
    let (mut rt, log) = mount(both()[0], "\x1b[?1000h\x1b[?1006h");
    wheel(&mut rt, 1.0);
    assert_eq!(written(&log), b"\x1b[<64;3;3M\x1b[<64;3;3M\x1b[<64;3;3M", "a notch is three lines");
    assert_eq!(rt.state.pane.snapshot().display_offset, 0);
}

#[test]
fn terminal_selection_copy_puts_the_selected_text_on_the_clipboard() {
    let (mut rt, log) = mount(both()[0], "hello world");
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    drag_cells(&mut rt, (6, 0), (10, 0));
    focus(&mut rt);
    press_ev(&mut rt, chord('c'));
    assert_eq!(board.text().unwrap_or_default().as_str(), "world");
    assert!(written(&log).is_empty(), "copy is not sent to the program");
    // With nothing selected, Ctrl+Shift+C still sends nothing (macOS leaves ⌘C to the app).
    rt.update(|s, _| s.pane.clear_selection());
    press_ev(&mut rt, chord('c'));
    assert!(written(&log).is_empty());
}

fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("line{i}\r\n")).collect()
}

#[test]
fn terminal_scrollback_lines_past_the_screen_are_kept_and_the_wheel_shows_them() {
    let (mut rt, log) = mount(both()[0], &lines(60));
    let s = rt.state.pane.snapshot();
    assert!(s.history > 0, "{} rows of history", s.history);
    assert_eq!(usize::from(s.rows) + s.history, 61, "all 60 lines and the cursor's, none lost");
    let first: usize = s.row_text(0).trim_start_matches("line").parse().unwrap();
    assert_eq!(s.display_offset, 0);

    wheel(&mut rt, 1.0);
    let s = rt.state.pane.snapshot();
    assert_eq!(s.display_offset, 3, "a notch is three lines up");
    assert_eq!(s.row_text(0), format!("line{}", first - 3), "older lines show");
    wheel(&mut rt, -1.0);
    assert_eq!(rt.state.pane.snapshot().display_offset, 0, "and back down");
    assert!(written(&log).is_empty(), "scrolling is the view's, the program is not told");
}

#[test]
fn terminal_scrollback_the_bar_has_a_thumb_that_follows_the_view() {
    for t in both() {
        let (mut rt, _) = mount(t, &lines(60));
        let track = info(&rt, "t-scrollbar").rect;
        let rest = info(&rt, "t-scrollbar-thumb").rect;
        assert_eq!(rest[1] + rest[3], track[1] + track[3], "at the bottom the thumb rests at the track's end");
        wheel(&mut rt, 2.0);
        let up = info(&rt, "t-scrollbar-thumb").rect;
        assert!(up[1] < rest[1], "scrolled up, the thumb climbs: {up:?} from {rest:?}");
        assert_eq!(up[3], rest[3], "its length is the share on screen");
        rt.update(|s, _| s.pane.terminal().command(Command::ScrollToTop));
        settle(&mut rt);
        let top = info(&rt, "t-scrollbar-thumb").rect;
        assert_eq!(top[1], track[1], "at the oldest line it is at the track's start");
        assert!(a11y(&rt, "t-scrollbar").is_some(), "a reader finds the bar once there is history");
    }
}

#[test]
fn terminal_scrollback_dragging_the_bar_scrolls_there() {
    let (mut rt, _) = mount(both()[0], &lines(60));
    let track = info(&rt, "t-scrollbar").rect;
    let x = track[0] + track[2] / 2.0;
    rt.pointer_down(x, track[1] + 1.0);
    rt.frame(0.0);
    let s = rt.state.pane.snapshot();
    assert_eq!(s.display_offset, s.history, "the track's start is the oldest line");
    assert_eq!(s.row_text(0), "line1");
    rt.pointer_move(x, track[1] + track[3] - 1.0);
    rt.frame(0.0);
    rt.pointer_up(x, track[1] + track[3] - 1.0);
    settle(&mut rt);
    assert_eq!(rt.state.pane.snapshot().display_offset, 0, "its end is the screen");
}

#[test]
fn terminal_scrollback_typing_returns_the_view_to_the_screen() {
    let (mut rt, log) = mount(both()[0], &lines(60));
    focus(&mut rt);
    wheel(&mut rt, 2.0);
    assert!(rt.state.pane.snapshot().display_offset > 0);
    press(&mut rt, Key::Text("q".into()), none());
    assert_eq!(rt.state.pane.snapshot().display_offset, 0);
    assert_eq!(written(&log), b"q");
}

#[test]
fn terminal_view_title_and_bell_events_are_the_panes_to_take() {
    let (rt, _) = mount(both()[0], "\x1b]2;build\x07\x07");
    let events = rt.state.pane.take_events();
    assert!(events.contains(&crate::TermEvent::Title("build".into())) && events.contains(&crate::TermEvent::Bell), "{events:?}");
    assert_eq!(rt.state.pane.snapshot().title, "build");
    assert!(rt.state.pane.take_events().is_empty(), "each event once");
}
