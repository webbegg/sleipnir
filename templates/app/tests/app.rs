//! The app on the shell, headless: its config, its view, its command, and its settings window
//! with its page. `cargo test` runs them; none needs a window or a GPU.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use rune::{Key, Runtime};
use sleipnir_shell::App;
use sleipnir_shell::config::Layout;
use sleipnir_shell::settings::{Page, search, state};
use sleipnir_shell::testing::*;

// A group of its own: where the app's name sorts among the others varies.
use {{crate_name}}::{DEF, STATE};

fn app() -> Runtime<App> {
    runtime_for(App::new(&DEF), true)
}

/// Its settings window, on a state of its own.
fn settings_window() -> Runtime<App> {
    settings_runtime_for(App::new(&DEF), true)
}

/// A config or def the shell can't mount fails here, before it ships.
#[test]
fn its_def_checks_out() {
    DEF.check();
}

/// Its start and every scene mount, name their controls, give no two siblings one key, and come
/// to rest with Reduce motion on.
#[test]
fn check_scenes_app() {
    check_scenes(&DEF, &[]);
}

#[test]
fn its_config_mounts_a_shell_window_and_a_settings_window() {
    assert_eq!((DEF.id(), DEF.name()), ("{{project-name}}", "{{title}}"));
    let w = DEF.window();
    assert_eq!((w.label.as_str(), w.layout, w.create), ("main", Layout::Shell, true));
    assert!(DEF.config.get().settings_window().is_some());
}

#[test]
fn its_home_view_is_open_at_launch() {
    let rt = app();
    assert!(shown(&rt, "home-view") && shown(&rt, "sidebar-view-home"));
    assert!(has_text(&rt, "Hello from {{title}}."), "{:?}", texts(&rt));
}

#[test]
fn its_command_is_in_the_palette() {
    let mut rt = app();
    press(&mut rt, Key::Command('k'), primary());
    type_text(&mut rt, "home");
    assert!(shown(&rt, "palette-row-home.open"));
    assert!(has_text(&rt, "Go home"), "{:?}", texts(&rt));
}

#[test]
fn search_finds_its_setting_and_the_switch_changes_the_view() {
    let mut rt = settings_window();
    click(&mut rt, "settings-search-input");
    type_text(&mut rt, "shout");
    let list = search::shown(&rt.state).0;
    let i = list.iter().position(|e| e.row.as_deref() == Some("setting-app-loud")).expect("its row");
    click(&mut rt, &format!("settings-result-{i}"));
    assert_eq!(state(&rt.state).page, Page::App("app"));
    click(&mut rt, "setting-app-loud-switch");
    assert!(rt.state.kernel.slots.get(&STATE).loud);
}
