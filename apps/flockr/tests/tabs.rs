//! Tabs and split panes on the app, headless, with canned terminals: the keys, the tab strip's
//! titles, the window closing with the last pane, and a host exit closing its pane
//! (`scripts/check flockr_panes`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use rune::{Key, Mods, Runtime, Shell};
use sleipnir_flockr::panes::{Axis, Tree};
use sleipnir_flockr::{DEF, STATE, State, Term};
use sleipnir_shell::App;
use sleipnir_shell::testing::*;

fn flockr() -> Runtime<App> {
    runtime_for(App::new(&DEF), true)
}

fn st(rt: &Runtime<App>) -> &State {
    rt.state.kernel.slots.get(&STATE)
}

fn st_mut(rt: &mut Runtime<App>) -> &mut State {
    rt.state.kernel.slots.get_mut(&STATE)
}

fn with(extra: Mods) -> Mods {
    let p = primary();
    Mods { shift: p.shift || extra.shift, alt: p.alt || extra.alt, ctrl: p.ctrl || extra.ctrl, ..p }
}

fn shift() -> Mods {
    with(Mods { shift: true, ..Mods::default() })
}

fn alt() -> Mods {
    with(Mods { alt: true, ..Mods::default() })
}

fn ctrl() -> Mods {
    with(Mods { ctrl: true, ..Mods::default() })
}

/// The current tab's (panes in reading order, focused pane).
fn panes(rt: &Runtime<App>) -> (Vec<u32>, u32) {
    let tab = st(rt).tab().expect("a tab");
    (tab.tree.leaves(), tab.focus)
}

fn x(rt: &Runtime<App>, key: &str) -> f32 {
    rt.find(key).unwrap_or_else(|| panic!("{key} on screen")).0
}

fn y(rt: &Runtime<App>, key: &str) -> f32 {
    rt.find(key).unwrap_or_else(|| panic!("{key} on screen")).1
}

#[test]
fn flockr_panes_tabs_split_right_and_down_add_a_focused_pane_beside_and_below() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('d'), primary());
    assert_eq!(panes(&rt), (vec![0, 1], 1));
    assert!(x(&rt, "flockr-pane-1") > x(&rt, "flockr-pane-0"), "1 is right of 0");
    press(&mut rt, Key::Command('d'), shift());
    assert_eq!(panes(&rt), (vec![0, 1, 2], 2));
    assert!(y(&rt, "flockr-pane-2") > y(&rt, "flockr-pane-1"), "2 is below 1");
    assert!((x(&rt, "flockr-pane-2") - x(&rt, "flockr-pane-1")).abs() < 1.0);
    let tab = st(&rt).tab().unwrap();
    assert!(tab.terms[&2].pane.focused() && !tab.terms[&0].pane.focused() && !tab.terms[&1].pane.focused());
}

/// With the host closed (tests, scenes, `--snap`) every pane is canned: none has a terminal on
/// the host, and each shows the canned prompt.
#[cfg(unix)]
#[test]
fn flockr_panes_tabs_with_the_host_closed_every_pane_is_canned() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('d'), primary());
    press(&mut rt, Key::Command('t'), primary());
    let all: Vec<&Term> = st(&rt).tabs.iter().flat_map(|tab| tab.terms.values()).collect();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|t| t.addr.is_none()));
}

#[test]
fn flockr_panes_tabs_mod_w_closes_the_pane_then_its_tab_then_the_window() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('d'), primary());
    press(&mut rt, Key::Command('w'), primary());
    assert_eq!(panes(&rt), (vec![0], 0), "the split collapsed, its sibling focused");
    assert!(!shown(&rt, "flockr-pane-1"));
    press(&mut rt, Key::Command('t'), primary());
    assert_eq!((st(&rt).tabs.len(), st(&rt).current), (2, 1));
    press(&mut rt, Key::Command('w'), primary());
    assert_eq!((st(&rt).tabs.len(), st(&rt).current), (1, 0), "the tab's last pane closed the tab");
    assert_eq!(rt.take_shell_request(), None, "the window stays");
    press(&mut rt, Key::Command('w'), primary());
    assert!(st(&rt).tabs.is_empty());
    assert_eq!(rt.take_shell_request(), Some(Shell::Close), "the last tab closed the window");
}

#[test]
fn flockr_panes_tabs_mod_digits_and_brackets_pick_the_tab() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('t'), primary());
    press(&mut rt, Key::Command('t'), primary());
    let cur = |rt: &Runtime<App>| st(rt).current;
    assert_eq!(cur(&rt), 2);
    press(&mut rt, Key::Command('1'), primary());
    assert_eq!(cur(&rt), 0);
    press(&mut rt, Key::Command(']'), primary());
    assert_eq!(cur(&rt), 1);
    press(&mut rt, Key::Command('['), primary());
    press(&mut rt, Key::Command('['), primary());
    assert_eq!(cur(&rt), 2, "wraps around");
    press(&mut rt, Key::Command('2'), primary());
    assert_eq!(cur(&rt), 1);
    press(&mut rt, Key::Command('7'), primary());
    assert_eq!(cur(&rt), 1, "no seventh tab");
    press(&mut rt, Key::Command('9'), primary());
    assert_eq!(cur(&rt), 2, "the ninth key is the last tab");
}

#[test]
fn flockr_panes_tabs_focus_moves_by_direction_and_resize_moves_the_divider() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('d'), primary());
    press(&mut rt, Key::Left, alt());
    assert_eq!(panes(&rt).1, 0);
    press(&mut rt, Key::Left, alt());
    assert_eq!(panes(&rt).1, 0, "nothing further left");
    press(&mut rt, Key::Right, alt());
    assert_eq!(panes(&rt).1, 1);
    let before = x(&rt, "flockr-pane-1");
    press(&mut rt, Key::Left, ctrl());
    let Tree::Split { ratio, axis: Axis::Row, .. } = st(&rt).tab().unwrap().tree else { panic!() };
    assert!((ratio - 0.45).abs() < 1e-6, "{ratio}");
    for _ in 0..5 {
        rt.frame(1.0);
    }
    assert!(x(&rt, "flockr-pane-1") < before - 1.0, "the right pane grew left: {} vs {before}", x(&rt, "flockr-pane-1"));
}

/// A title the program sets (OSC 2) names its tab in the strip, shown once there are two.
#[test]
fn flockr_panes_tabs_the_strip_shows_each_tabs_title() {
    let mut rt = flockr();
    st_mut(&mut rt).tabs[0].terms.insert(0, Term::canned(b"\x1b]2;vim notes.md\x07"));
    press(&mut rt, Key::Command('t'), primary());
    rt.frame(1.0);
    assert!(shown(&rt, "flockr-tabs"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "vim notes.md") && has_text(&rt, "Terminal"), "{:?}", texts(&rt));
    press(&mut rt, Key::Command('w'), primary());
    assert!(!shown(&rt, "flockr-tabs"), "one tab: no strip");
}

/// The strip is one row of tabs at the top, and the panes take the rest of the view: the kit's
/// strip grows along its parent's axis, so in a column it took half the window.
#[test]
fn flockr_panes_tabs_the_strip_is_one_row_and_the_panes_fill_the_rest() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('t'), primary());
    for _ in 0..5 {
        rt.frame(1.0);
    }
    let rect = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key}")).rect;
    let (view, strip, panes) = (rect("flockr-terminal"), rect("flockr-tabs"), rect("flockr-panes"));
    let row = 28.0; // `tab_height`: a control's height, at either density.
    assert!(strip[3] <= row + 1.0, "the strip is one row of tabs: {strip:?}");
    assert!((strip[1] - view[1]).abs() < 1.0, "the strip sits at the top: {strip:?} in {view:?}");
    assert!(panes[3] > view[3] - row - 24.0, "the panes fill the rest: {panes:?} in {view:?}");
}

/// A folder the shell reported (OSC 7) is where a pane split from it, or a new tab, starts.
#[test]
fn flockr_panes_tabs_osc7_split_starts_in_the_reported_folder() {
    let mut rt = flockr();
    st_mut(&mut rt).tabs[0].terms.insert(0, Term::canned(b"\x1b]7;file://localhost/tmp/my%20work\x07"));
    rt.frame(1.0);
    press(&mut rt, Key::Command('d'), primary());
    let started = |rt: &Runtime<App>, tab: usize, id: u32| st(rt).tabs[tab].terms[&id].started_in.clone();
    assert_eq!(started(&rt, 0, 1), Some("/tmp/my work".into()));
    assert_eq!(started(&rt, 0, 0), None, "the launch pane starts at home");
    press(&mut rt, Key::Command('t'), primary());
    assert_eq!(started(&rt, 1, 2), None, "pane 1 reported no folder yet");
    press(&mut rt, Key::Command('1'), primary());
    press(&mut rt, Key::Left, alt());
    press(&mut rt, Key::Command('t'), primary());
    assert_eq!(started(&rt, 2, 3), Some("/tmp/my work".into()), "a new tab starts in the focused pane's folder");
}

/// A folder another machine reported (an `ssh` session's shell, or a file printed) is not a
/// local one: the split starts at home. No host, or this machine's name, is local.
#[test]
fn flockr_panes_tabs_osc7_from_another_host_is_ignored() {
    let mut rt = flockr();
    st_mut(&mut rt).tabs[0].terms.insert(0, Term::canned(b"\x1b]7;file://far-away-box/tmp\x07"));
    rt.frame(1.0);
    press(&mut rt, Key::Command('d'), primary());
    assert_eq!(st(&rt).tabs[0].terms[&1].started_in, None);
    let here = sleipnir_flockr::tabs::local_host();
    assert!(!here.is_empty());
    for host in [String::new(), here] {
        let bytes = format!("\x1b]7;file://{host}/tmp\x07");
        st_mut(&mut rt).tabs[0].terms.insert(1, Term::canned(bytes.as_bytes()));
        rt.frame(1.0);
        press(&mut rt, Key::Command('d'), primary());
        let tab = st(&rt).tab().unwrap();
        assert_eq!(tab.terms[&tab.focus].started_in, Some("/tmp".into()), "host {host:?}");
        press(&mut rt, Key::Left, alt());
    }
}

/// A background tab closing (its shell exited) leaves the keyboard where it was: on the
/// palette here, not pulled back to the current tab's pane.
#[cfg(unix)]
#[test]
fn flockr_panes_tabs_a_background_tab_closing_keeps_the_focus() {
    use sleipnir_flockr::host::TerminalAddress;
    let mut rt = flockr();
    press(&mut rt, Key::Command('t'), primary());
    st_mut(&mut rt).tabs[0].terms.get_mut(&0).unwrap().addr = Some(TerminalAddress::new("local/fake0"));
    press(&mut rt, Key::Command('p'), shift());
    rt.frame(1.0);
    let focused = |rt: &Runtime<App>| rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key);
    let before = focused(&rt);
    assert!(before.as_deref().is_some_and(|k| !k.starts_with("flockr-pane")), "the palette has the keyboard: {before:?}");
    st(&rt).host.report_exit(TerminalAddress::new("local/fake0"));
    for t in 2..6 {
        rt.frame(t as f64);
    }
    assert_eq!(st(&rt).tabs.len(), 1);
    assert_eq!(focused(&rt), before);
}

/// Closing the main window (its close hook) ends every terminal; the next tick with the window
/// closed forgets the tabs, so a window opened again starts with a fresh tab rather than panes
/// whose shells are gone.
#[test]
fn flockr_panes_tabs_closing_the_window_forgets_its_tabs() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('d'), primary());
    press(&mut rt, Key::Command('t'), primary());
    rt.update(sleipnir_shell::windows::on_close_main);
    rt.frame(1.0);
    assert!(st(&rt).tabs.is_empty());
    assert!(!st(&rt).ended, "ready for a reopened window");
}

/// Quitting runs the same close hook with the window still open: the panes stay drawn while
/// their groups end, and nothing starts a shell after the teardown, which would outlive it.
#[test]
fn flockr_panes_tabs_quitting_keeps_the_tabs_and_starts_nothing() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('d'), primary());
    rt.update(|s: &mut App, _: &mut rune::Tx| sleipnir_shell::prefs::on_close(s));
    rt.frame(1.0);
    assert_eq!(st(&rt).tabs.len(), 1, "still drawn");
    assert!(st(&rt).ended);
    assert!(!st(&rt).may_spawn(), "no shell after the teardown");
    press(&mut rt, Key::Command('t'), primary());
    assert_eq!(st(&rt).tabs.len(), 1, "no new tab either");
}

/// With no tabs left (the window closing), the tab keys do nothing, and panic nowhere.
#[test]
fn flockr_panes_tabs_keys_with_no_tabs_do_nothing() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('w'), primary());
    assert!(st(&rt).tabs.is_empty());
    for (key, mods) in [('9', primary()), ('1', primary()), (']', primary()), ('[', primary()), ('d', primary()), ('d', shift()), ('w', primary())] {
        press(&mut rt, Key::Command(key), mods);
    }
    for key in [Key::Left, Key::Right] {
        press(&mut rt, key.clone(), alt());
        press(&mut rt, key, ctrl());
    }
    assert!(st(&rt).tabs.is_empty());
}

/// The host saying a program exited (a fake host: it spawns nothing) closes its pane,
/// collapses its split, and closes its tab when it was the tab's last pane.
#[cfg(unix)]
#[test]
fn flockr_panes_tabs_exit_closes_the_pane_and_its_tab() {
    use sleipnir_flockr::host::TerminalAddress;
    let mut rt = flockr();
    press(&mut rt, Key::Command('d'), primary());
    press(&mut rt, Key::Command('t'), primary());
    let fake = |n: u32| TerminalAddress::new(format!("local/fake{n}"));
    let state = st_mut(&mut rt);
    for (i, tab) in state.tabs.iter_mut().enumerate() {
        for (id, term) in &mut tab.terms {
            term.addr = Some(fake(10 * i as u32 + id));
        }
    }
    state.host.report_exit(fake(0));
    rt.frame(1.0);
    assert_eq!(st(&rt).tabs[0].tree, Tree::Leaf(1), "pane 0 closed, its split collapsed");
    assert_eq!(st(&rt).tabs.len(), 2);
    let last = st(&rt).tabs[1].tree.first();
    st(&rt).host.report_exit(fake(10 + last));
    rt.frame(2.0);
    assert_eq!(st(&rt).tabs.len(), 1, "the tab's last pane closed the tab");
    assert_eq!(st(&rt).current, 0);
}
