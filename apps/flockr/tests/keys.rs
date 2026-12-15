//! The dogfood keys on a focused canned pane: copy, paste, select all, clear, and the Option as
//! Alt switch applied; ⌘ keys never reach the program (`scripts/check flockr_keys`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::sync::{Arc, Mutex};

use rune::{Key, Mods, Runtime};
use sleipnir_flockr::{DEF, PROMPT, STATE};
use sleipnir_shell::App;
use sleipnir_shell::testing::*;
use sleipnir_terminal::{Control, Pane, Terminal};

/// What the program was sent.
type Log = Arc<Mutex<Vec<u8>>>;

struct Rec(Log);

impl Control for Rec {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    }

    fn resize(&mut self, _: u16, _: u16) -> io::Result<()> {
        Ok(())
    }
}

/// Flockr with its first pane on a canned terminal of `bytes` that records what it is sent,
/// focused, and a clipboard of its own.
fn flockr_with(bytes: &[u8]) -> (Runtime<App>, Log, rune::clipboard::MemoryClipboard) {
    let mut rt = runtime_for(App::new(&DEF), true);
    let log = Log::default();
    let term = Terminal::canned_with_control(bytes, 80, 24, Box::new(Rec(log.clone())));
    let st = rt.state.kernel.slots.get_mut(&STATE);
    let pane = &mut st.tabs[0].terms.get_mut(&0).unwrap().pane;
    *pane = Pane::new(term);
    pane.set_focused(true);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.update(|_, tx| tx.focus("flockr-pane-0-screen", false));
    rt.frame(0.0);
    (rt, log, board)
}

fn flockr() -> (Runtime<App>, Log, rune::clipboard::MemoryClipboard) {
    flockr_with(PROMPT.as_bytes())
}

fn pane(rt: &Runtime<App>) -> &Pane {
    &rt.state.kernel.slots.get(&STATE).tabs[0].terms[&0].pane
}

fn written(log: &Log) -> Vec<u8> {
    std::mem::take(&mut log.lock().unwrap())
}

/// Presses ⌘`c`, and lets what it started (a clipboard read) finish.
fn cmd(rt: &mut Runtime<App>, c: char) {
    press(rt, Key::Command(c), primary());
    for _ in 0..4 {
        rt.frame(0.0);
    }
}

#[test]
fn flockr_keys_select_all_selects_the_whole_text_and_copy_puts_it_on_the_clipboard() {
    let (mut rt, log, board) = flockr();
    cmd(&mut rt, 'a');
    let all = pane(&rt).selected_text().expect("a selection");
    assert!(all.starts_with("Last login") && all.contains("Cargo.toml") && all.contains("on main"), "{all:?}");
    cmd(&mut rt, 'c');
    assert_eq!(board.text().unwrap_or_default().as_str(), all);
    assert!(written(&log).is_empty(), "⌘A and ⌘C reach no program");
}

#[test]
fn flockr_keys_paste_writes_the_clipboard_bracketed_when_the_program_asks() {
    for (bytes, expected) in [(PROMPT.as_bytes(), &b"echo hi\rpwd"[..]), (b"\x1b[?2004h$ ", &b"\x1b[200~echo hi\rpwd\x1b[201~"[..])] {
        let (mut rt, log, board) = flockr_with(bytes);
        board.set_text("echo hi\npwd");
        cmd(&mut rt, 'v');
        assert_eq!(written(&log), expected);
    }
}

#[test]
fn flockr_keys_clear_empties_the_scrollback_and_sends_ctrl_l_and_leaves_the_palette_closed() {
    // More lines than the pane, fitted to the window, shows.
    let lines: String = (0..300).map(|i| format!("line {i}\r\n")).collect();
    let (mut rt, log, _) = flockr_with(lines.as_bytes());
    assert!(pane(&rt).snapshot().history > 0);
    cmd(&mut rt, 'k');
    let snap = pane(&rt).snapshot();
    assert_eq!(snap.history, 0);
    assert!((0..usize::from(snap.rows)).all(|r| snap.row_text(r).trim().is_empty()));
    assert_eq!(written(&log), b"\x0c", "only the form feed reaches the program");
    assert!(!shown(&rt, "palette"), "⌘K is the terminal's here");
}

#[test]
fn flockr_keys_command_chords_are_never_written_to_the_program() {
    let (mut rt, log, _) = flockr();
    for c in ['a', 'c', 'k', 't', 'd', 'w', '1', ']', '[', 'p'] {
        cmd(&mut rt, c);
        if shown(&rt, "palette") {
            press(&mut rt, Key::Escape, Mods::default());
        }
    }
    assert!(written(&log).iter().all(|b| *b == 0x0c), "{:?}", written(&log));
}

#[test]
fn flockr_keys_every_action_is_in_the_palette_with_its_shortcut() {
    let (rt, ..) = flockr();
    for (id, spec) in [("flockr.copy", "mod+c"), ("flockr.paste", "mod+v"), ("flockr.select_all", "mod+a"), ("flockr.clear", "mod+k")] {
        let cmd = rt.state.kernel.commands.get(id).unwrap_or_else(|| panic!("{id} registered"));
        assert!(!cmd.hidden, "{id} shows in the palette");
        assert_eq!(sleipnir_shell::keymap::spec(&rt.state, id).as_deref(), Some(spec), "{id}");
    }
}

#[test]
fn flockr_keys_option_as_alt_follows_the_switch_on_every_pane_and_new_ones() {
    let mut rt = runtime_for(App::new(&DEF), true);
    let metas = |rt: &Runtime<App>| -> Vec<bool> {
        rt.state.kernel.slots.get(&STATE).tabs.iter().flat_map(|t| t.terms.values().map(|term| term.pane.option_as_meta())).collect()
    };
    assert_eq!(metas(&rt), [true], "on by default");
    rt.update(|s, _| sleipnir_flockr::set_option_as_alt(s, false));
    rt.frame(0.0);
    assert_eq!(metas(&rt), [false]);
    press(&mut rt, Key::Command('t'), primary());
    press(&mut rt, Key::Command('d'), primary());
    assert_eq!(metas(&rt), [false, false, false], "new panes follow it");
    rt.update(|s, _| sleipnir_flockr::set_option_as_alt(s, true));
    assert_eq!(metas(&rt), [true, true, true]);
    // The switch in Settings › Flockr flips it.
    let mut settings = settings_runtime_for(App::new(&DEF), true);
    click(&mut settings, "settings-nav-flockr");
    click(&mut settings, "setting-flockr-option-as-alt-switch");
    assert!(!settings.state.kernel.slots.get(&STATE).option_as_alt);
    assert_eq!(metas(&settings), [false]);
}
