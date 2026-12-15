//! An app's own defaults: the theme it paints in with none picked, and the keys it ships for
//! shell commands in place of the shell's (`AppDef::default_theme`, `register_themes`,
//! `shortcut_defaults`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use rune::{Key, Mods};
use serde_json::{Map, Value, json};
use sleipnir_settings::DEBOUNCE_SECS;
use sleipnir_ui::themes;

use crate::testing::*;
use crate::{App, AppDef};

const THEME: &str = "quokka-ink";
const THEME_NAME: &str = "Quokka Ink";

/// Registers Quokka's own theme: a ground of its own in both modes.
fn register_quokka_ink() {
    let tokens = |hex: &str| -> Map<String, Value> { json!({ "background-base": hex }).as_object().cloned().unwrap() };
    themes::register(THEME, THEME_NAME, [tokens("#f0e0d0"), tokens("#102030")]);
}

static THEMED: AppDef = AppDef { default_theme: Some(THEME), register_themes: Some(register_quokka_ink), ..BASE };

static KEYED: AppDef = AppDef { shortcut_defaults: &[("sidebar.toggle", "mod+shift+y")], ..BASE };

fn temp_path() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("sleipnir-app-defaults-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&dir);
    dir.join("settings.json")
}

/// The id of the theme this thread paints in.
fn painted() -> String {
    themes::all()[themes::active()].id.clone()
}

fn on_appearance(rt: &mut rune::Runtime<App>) {
    press(rt, Key::Command(','), primary());
    click(rt, "settings-nav-appearance");
}

/// Picks theme `id` in Settings › Appearance, opened by [`on_appearance`].
fn pick(rt: &mut rune::Runtime<App>, id: &str) {
    click(rt, "settings-theme-trigger");
    click(rt, &format!("option{}", themes::index(id)));
    // Let the list finish leaving.
    rt.frame(1.0);
}

#[test]
fn shell_app_defaults_theme_with_no_pick_is_the_apps_and_is_shown() {
    let path = temp_path();
    let mut rt = runtime_for(App::open(&THEMED, &path), true);
    assert_eq!(painted(), THEME);
    on_appearance(&mut rt);
    assert!(texts(&rt).iter().any(|t| t == THEME_NAME), "Appearance shows the app's theme as picked: {:?}", texts(&rt));
    rt.frame(DEBOUNCE_SECS + 0.05);
    crate::prefs::on_close(&mut rt.state);
    assert_eq!(rt.state.settings.theme, None);
    let saved = fs::read_to_string(&path).unwrap_or_default();
    assert!(!saved.contains("\"theme\""), "nothing written before a pick: {saved}");
}

#[test]
fn shell_app_defaults_theme_a_pick_wins() {
    let mut rt = runtime_for(App::new(&THEMED), true);
    let other = themes::all().iter().map(|t| t.id.clone()).find(|id| id != THEME && id != themes::DEFAULT).unwrap();
    on_appearance(&mut rt);
    pick(&mut rt, &other);
    assert_eq!(rt.state.settings.theme.as_deref(), Some(other.as_str()));
    rt.frame(0.0);
    assert_eq!(painted(), other);
}

#[test]
fn shell_app_defaults_theme_picking_the_shells_default_keeps_it_after_a_restart() {
    let path = temp_path();
    let mut rt = runtime_for(App::open(&THEMED, &path), true);
    on_appearance(&mut rt);
    pick(&mut rt, themes::DEFAULT);
    assert_eq!(rt.state.settings.theme.as_deref(), Some(themes::DEFAULT), "stored: it isn't the app's default");
    rt.frame(0.0);
    assert_eq!(painted(), themes::DEFAULT);
    crate::prefs::on_close(&mut rt.state);
    drop(rt);
    let rt = runtime_for(App::open(&THEMED, &path), true);
    assert_eq!(rt.state.settings.theme.as_deref(), Some(themes::DEFAULT));
    assert_eq!(painted(), themes::DEFAULT, "still the shell's after a restart");
}

/// The app's own theme sits last in a long list, out of the select's view, so this asks what a
/// pick stores rather than clicking it.
#[test]
fn shell_app_defaults_theme_picking_the_apps_own_default_stores_nothing() {
    let themed = App::new(&THEMED);
    let stored = |app: &App, id: &str| crate::settings::pages::stored_theme(app, id);
    assert_eq!(stored(&themed, THEME), None);
    assert_eq!(stored(&themed, themes::DEFAULT).as_deref(), Some(themes::DEFAULT));
    let plain = App::new(&BASE_DEF);
    assert_eq!(stored(&plain, themes::DEFAULT), None, "without an app default, the shell's is stored as none");
    assert_eq!(stored(&plain, THEME).as_deref(), Some(THEME));
}

static BASE_DEF: AppDef = BASE;

#[test]
fn shell_app_defaults_theme_none_keeps_the_shells_default() {
    let rt = runtime();
    assert_eq!(rt.state.def.theme_default(), themes::DEFAULT);
    assert_eq!(painted(), themes::DEFAULT);
}

#[test]
#[should_panic(expected = "AppDef.default_theme \"nowhere\" is no registered theme")]
fn shell_app_defaults_theme_unregistered_fails_the_check() {
    static UNKNOWN: AppDef = AppDef { default_theme: Some("nowhere"), ..BASE };
    UNKNOWN.check();
}

#[test]
fn shell_app_defaults_theme_registered_by_the_check_itself() {
    static FRESH: AppDef = AppDef {
        default_theme: Some("quokka-fresh"),
        register_themes: Some(|| themes::register("quokka-fresh", "Fresh", Default::default())),
        ..BASE
    };
    FRESH.check();
    assert!(themes::all().iter().any(|t| t.id == "quokka-fresh"));
}

fn shift_primary() -> Mods {
    Mods { shift: true, ..primary() }
}

#[test]
fn shell_app_defaults_keys_replace_the_shipped_default() {
    let mut rt = runtime_for(App::new(&KEYED), true);
    assert_eq!(crate::keymap::spec(&rt.state, "sidebar.toggle").as_deref(), Some("mod+shift+y"));
    press(&mut rt, Key::Command('b'), primary());
    assert!(*rt.state.sidebar_open, "the old key no longer runs it");
    press(&mut rt, Key::Command('y'), shift_primary());
    assert!(!*rt.state.sidebar_open, "the app's key does");
}

#[test]
fn shell_app_defaults_keys_show_in_the_palette_and_settings() {
    let mut rt = runtime_for(App::new(&KEYED), true);
    press(&mut rt, Key::Command('p'), shift_primary());
    type_text(&mut rt, "toggle sidebar");
    let caps = crate::keymap::caps(&[rune::Chord::parse("mod+shift+y").unwrap()]);
    let shown_texts = texts(&rt);
    assert!(caps.iter().all(|c| shown_texts.contains(c)), "palette shows {caps:?}: {shown_texts:?}");
    assert!(!shown_texts.iter().any(|t| t == "B"), "not the shell's key: {shown_texts:?}");
    press(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, Key::Command(','), primary());
    click(&mut rt, "settings-nav-shortcuts");
    let label = rune::Keybind::new("mod+shift+y").label();
    assert!(texts(&rt).contains(&label), "Shortcuts shows {label}");
}

#[test]
fn shell_app_defaults_keys_a_user_override_wins() {
    let mut rt = runtime_for(App::new(&KEYED), true);
    rt.state.change_settings(|p| {
        p.keybinds.insert("sidebar.toggle".into(), "mod+shift+u".into());
    });
    rt.frame(0.0);
    assert_eq!(crate::keymap::spec(&rt.state, "sidebar.toggle").as_deref(), Some("mod+shift+u"));
    press(&mut rt, Key::Command('y'), shift_primary());
    assert!(*rt.state.sidebar_open, "the app's default gave way");
    press(&mut rt, Key::Command('u'), shift_primary());
    assert!(!*rt.state.sidebar_open);
}

#[test]
#[should_panic(expected = "AppDef.shortcut_defaults: \"nope.nothing\" is no command of the shell or the app")]
fn shell_app_defaults_keys_unknown_command_fails_the_check() {
    static UNKNOWN: AppDef = AppDef { shortcut_defaults: &[("nope.nothing", "mod+shift+y")], ..BASE };
    UNKNOWN.check();
}

/// An app's default may not take keys another command ships with: both would answer them.
#[test]
#[should_panic(expected = "AppDef.shortcut_defaults: \"sidebar.toggle\" gets \"mod+shift+p\", which \"palette.open\" already has")]
fn shell_app_defaults_keys_clashing_with_another_commands_fails_the_check() {
    static CLASH: AppDef = AppDef { shortcut_defaults: &[("sidebar.toggle", "mod+shift+p")], ..BASE };
    CLASH.check();
}

/// Replacing a command's keys frees its old ones: another command's default may then take them.
#[test]
fn shell_app_defaults_keys_may_take_keys_another_default_gave_up() {
    static SWAP: AppDef = AppDef { shortcut_defaults: &[("palette.open", "mod+shift+p"), ("sidebar.toggle", "mod+k")], ..BASE };
    SWAP.check();
}

#[test]
#[should_panic(expected = "AppDef.shortcut_defaults: \"sidebar.toggle\" gets \"mod+\", which is no shortcut")]
fn shell_app_defaults_keys_unreadable_spec_fails_the_check() {
    static BAD: AppDef = AppDef { shortcut_defaults: &[("sidebar.toggle", "mod+")], ..BASE };
    BAD.check();
}
