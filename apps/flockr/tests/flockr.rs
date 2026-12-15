//! Flockr on the shell, headless: its name, its terminal at launch, its New Tab command, the
//! palette on mod+shift+p, and its settings window with its page.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use rune::{Key, Mods, Runtime};
use sleipnir_flockr::{DEF, STATE};
use sleipnir_shell::App;
use sleipnir_shell::config::Layout;
use sleipnir_shell::settings::{Page, search, state};
use sleipnir_shell::testing::*;

fn flockr() -> Runtime<App> {
    runtime_for(App::new(&DEF), true)
}

/// Its settings window, on a state of its own.
fn settings_window() -> Runtime<App> {
    settings_runtime_for(App::new(&DEF), true)
}

fn primary_shift() -> Mods {
    Mods { shift: true, ..primary() }
}

/// Its `sleipnir.json`: who it is, a shell window, and its settings window beside it.
#[test]
fn flockr_config_mounts_a_shell_window_and_a_settings_window() {
    assert_eq!((DEF.id(), DEF.name()), ("flockr", "Flockr"));
    let w = DEF.window();
    assert_eq!((w.label.as_str(), w.layout, w.title.as_str(), w.create), ("main", Layout::Shell, "Flockr", true));
    let s = DEF.config.get().settings_window().expect("a settings window");
    assert_eq!((s.label.as_str(), s.title.as_str(), s.create), ("settings", "Flockr Settings", false));
    assert!(DEF.config.get().tray.is_none());
}

/// Its start and every scene mount, name their controls and come to rest ([`check_scenes`]).
#[test]
fn check_scenes_flockr() {
    check_scenes(&DEF, &[]);
}

/// A config or def the shell can't mount fails here, before it ships.
#[test]
fn flockr_def_checks_out() {
    DEF.check();
}

#[test]
fn flockr_is_called_flockr_in_the_sidebar_and_about() {
    let rt = flockr();
    assert!(has_text(&rt, "Flockr"), "{:?}", texts(&rt));
    let mut rt = settings_window();
    click(&mut rt, "settings-nav-about");
    assert!(has_text(&rt, DEF.version));
    assert!(!has_text(&rt, "Sleipnir"), "{:?}", texts(&rt));
}

/// One tab with one canned terminal at launch: no process runs under tests.
#[test]
fn flockr_terminal_is_open_at_launch() {
    let rt = flockr();
    assert!(shown(&rt, "flockr-pane-0") && shown(&rt, "sidebar-view-terminal"), "{:?}", texts(&rt));
    assert!(!shown(&rt, "flockr-pane-1"));
    let st = rt.state.kernel.slots.get(&STATE);
    assert_eq!((st.tabs.len(), st.current), (1, 0));
}

/// The app's pane host stays closed headless: tests and scenes start no process.
#[cfg(unix)]
#[test]
fn flockr_host_is_closed_in_a_headless_app() {
    let rt = flockr();
    assert_eq!(rt.state.kernel.slots.get(&STATE).host.gate(), sleipnir_flockr::host::Gate::Closed);
}

/// `mod+1` picks the first settings page in its settings window, and the first tab in the main
/// one.
#[test]
fn flockr_settings_page_keys_leave_mod_1_to_the_main_window() {
    let mut rt = settings_window();
    *rt.state.view = None;
    *rt.state.front = Layout::Settings;
    click(&mut rt, "settings-nav-appearance");
    press(&mut rt, Key::Command('1'), primary());
    assert_eq!(state(&rt.state).page, Page::General);
    assert_eq!(*rt.state.view, None, "no view opened");
    let mut rt = flockr();
    press(&mut rt, Key::Command('t'), primary());
    press(&mut rt, Key::Command('1'), primary());
    assert_eq!(*rt.state.view, Some("terminal"));
    let st = rt.state.kernel.slots.get(&STATE);
    assert_eq!((st.tabs.len(), st.current), (2, 0));
}

/// mod+t runs New Tab: a second tab, current, with a canned terminal (the host is closed).
#[test]
fn flockr_new_tab_opens_a_canned_pane() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('t'), primary());
    let st = rt.state.kernel.slots.get(&STATE);
    assert_eq!((st.tabs.len(), st.current), (2, 1));
    assert!(shown(&rt, "flockr-pane-1") && !shown(&rt, "flockr-pane-0"), "{:?}", texts(&rt));
}

/// The palette opens on mod+shift+p, and finds New Tab by its own strings.
#[test]
fn flockr_new_tab_is_in_the_palette_titled_from_its_own_strings() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('p'), primary_shift());
    type_text(&mut rt, "tab");
    assert!(shown(&rt, "palette-row-flockr.new_tab"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "New Tab"), "{:?}", texts(&rt));
}

/// ⌘K is the terminal's (clear), so it no longer opens the palette: Flockr ships the palette on
/// mod+shift+p and the leader's p alone.
#[test]
fn flockr_mod_k_leaves_the_palette_closed() {
    let mut rt = flockr();
    press(&mut rt, Key::Command('k'), primary());
    assert!(!shown(&rt, "palette"), "{:?}", texts(&rt));
    assert_eq!(sleipnir_shell::keymap::spec(&rt.state, "palette.open").as_deref(), Some("mod+shift+p, leader p"));
}

#[test]
fn flockr_mod_comma_opens_its_settings_window_and_leaves_the_terminal() {
    let mut rt = flockr();
    press(&mut rt, Key::Command(','), primary());
    assert_eq!(rt.state.settings_window.as_ref().map(rune::WindowHandle::key), Some("settings"));
    assert!(!shown(&rt, "settings") && shown(&rt, "flockr-pane-0"), "{:?}", texts(&rt));
}

/// Its catalog has only English: a language it lacks keeps its English.
#[test]
fn flockr_strings_follow_the_language_setting_and_keep_english_for_one_they_lack() {
    assert!(DEF.set_locale.is_some(), "the shell hands it the language");
    let mut rt = flockr();
    rt.update(|s, _| s.change_settings(|p| p.language = Some("qq".into())));
    rt.frame(0.0);
    assert_eq!(sleipnir_flockr::I18N.info().id(), "en");
    assert!(!sleipnir_flockr::set_locale("qq"), "already English");
}

/// Search finds Option as Alt, and its switch flips the state (on by default).
#[test]
fn flockr_search_finds_option_as_alt_and_the_switch_flips_it() {
    let mut rt = settings_window();
    assert!(rt.state.kernel.slots.get(&STATE).option_as_alt, "on by default");
    click(&mut rt, "settings-search-input");
    type_text(&mut rt, "meta");
    let list = search::shown(&rt.state).0;
    let i = list.iter().position(|e| e.row.as_deref() == Some("setting-flockr-option-as-alt")).expect("its row");
    click(&mut rt, &format!("settings-result-{i}"));
    assert_eq!(state(&rt.state).page, Page::App("flockr"));
    click(&mut rt, "setting-flockr-option-as-alt-switch");
    assert!(!rt.state.kernel.slots.get(&STATE).option_as_alt);
}
