//! Headless UI tests: the shell's own, and apps' (the `testing` feature).

#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::collections::BTreeSet;

use rune::{Color, Env, Key, KeyEvent, Mods, Runtime};
use sleipnir_plugin::{Plugin, Tier};

use crate::{App, AppDef, Config};

pub mod golden;
#[cfg(test)]
mod golden_tests;

/// [`TEST_DEF`]'s window size.
pub const WINDOW_SIZE: (f32, f32) = (1280.0, 800.0);

/// The shell's own test app, Quokka.
pub static TEST_DEF: AppDef = BASE;

/// [`TEST_DEF`] as a `const`, for a test app that changes a field: `AppDef { features: …, ..BASE }`.
/// Sleipnir's window sizes, one built-in plugin (`sample`), nothing else of its own.
pub const BASE: AppDef = AppDef {
    config: Config::new(
        r#"{"format": 1, "id": "quokka", "name": "Quokka", "windows": [{"label": "main", "layout": "shell", "title": "Quokka", "width": 1280, "height": 800, "minWidth": 1050, "minHeight": 640}]}"#,
    ),
    version: "9.8.7",
    scenes: &[],
    bundled: sample,
    features: &[],
    views: &[],
    settings_pages: &[],
    set_locale: None,
    tray_icon: None,
    tray_state: None,
    tray_text: None,
    default_theme: None,
    register_themes: None,
    shortcut_defaults: &[],
};

fn sample() -> Vec<Plugin> {
    let files = [("plugin.json", r#"{"id":"sample","name":"Sample","version":"1.0.0"}"#), ("init.js", "module.exports = {};")];
    Plugin::from_files(Tier::Bundled, files).into_iter().collect()
}

/// `app` on the headless runtime, wired as [`crate::app()`] wires its def's, one frame in.
pub fn runtime_for(mut app: App, dark: bool) -> Runtime<App> {
    off_the_system(&mut app);
    let window = app.def.window();
    let spec = rune::AppSpec {
        poll: Some(crate::tick::poll),
        on_key: Some(crate::shell::keys::on_key),
        ..rune::AppSpec::new(&window.title, window.size(), crate::unlaunched, crate::shell::view)
    };
    let mut rt = crate::with_hooks(spec).init(move || app).headless_runtime(window.size(), Env::new(dark, 1.0));
    rt.frame(0.0);
    rt
}

/// The settings window beside `app`'s main one ([`crate::windows`]) on the headless runtime,
/// wired as [`crate::run`] opens it, one frame in. Its state is a fresh one: the main window's
/// is another runtime's, so drive what both share through `rt.update`.
///
/// # Panics
///
/// When `app`'s config has no such window.
pub fn settings_runtime_for(mut app: App, dark: bool) -> Runtime<App> {
    off_the_system(&mut app);
    let window = app.def.config.get().settings_window().expect("a settings window beside the main one");
    let spec = rune::AppSpec {
        poll: Some(crate::windows::poll_settings),
        on_key: Some(crate::shell::keys::on_key),
        ..rune::AppSpec::new(&window.title, window.size(), crate::unlaunched, crate::shell::settings_view)
    };
    let mut rt = crate::with_hooks(spec).init(move || app).headless_runtime(window.size(), Env::new(dark, 1.0));
    rt.frame(0.0);
    rt
}

/// A test never asks the system for its login item: one not given a backend of its own gets
/// [`LoginItems::OFF`](crate::login::LoginItems::OFF), read now, so the row draws its switch
/// (never "Checking…") in goldens and scene checks.
fn off_the_system(app: &mut App) {
    if app.login.items.is_none() {
        *app.login = crate::login::Login::with(crate::login::LoginItems::OFF);
    }
}

/// [`runtime_for`], as the shell's tests call it.
pub fn runtime_with(app: App, dark: bool) -> Runtime<App> {
    runtime_for(app, dark)
}

pub fn runtime() -> Runtime<App> {
    runtime_with(App::default(), true)
}

/// One frame's time in [`scene_runtime`] and [`check_scenes`].
const FRAME: f64 = 1.0 / 60.0;
/// How many frames [`scene_runtime`] waits for the bundled plugins to start: 5 s, past a
/// failed first start's retry (`plugins::RETRY_SECS`).
const PLUGIN_FRAMES: usize = 300;
/// How many frames [`check_scenes`] gives a scene to stop asking for frames.
const SETTLE_FRAMES: usize = 600;
/// The accessibility roles of controls a reader needs a name for.
const CONTROL_ROLES: &[&str] = &[
    "button",
    "default-button",
    "check-box",
    "switch",
    "radio-button",
    "combo-box",
    "text-input",
    "search-input",
    "multiline-text-input",
    "slider",
    "link",
    "menu-item",
];

/// `def`'s app as `--snap --scene NAME` draws it: in memory, default settings, its bundled
/// plugins started (frames of 1/60 s until none is starting), then `scene` (none: the start)
/// applied, settled, and one frame in.
///
/// # Panics
///
/// When a bundled plugin is still starting after 300 frames or failed to start (naming it),
/// and on a scene `def` hasn't (listing those it has).
pub fn scene_runtime(def: &'static AppDef, scene: Option<&str>, dark: bool) -> Runtime<App> {
    scene_in(def, scene, dark, runtime_for, &mut |_| {})
}

/// [`scene_runtime`] for the settings window beside `def`'s main one ([`settings_runtime_for`]):
/// what the scene shows there.
///
/// # Panics
///
/// As [`scene_runtime`] does, and when `def` has no such window.
pub fn settings_scene_runtime(def: &'static AppDef, scene: Option<&str>, dark: bool) -> Runtime<App> {
    scene_in(def, scene, dark, settings_runtime_for, &mut |_| {})
}

/// The runtime [`scene_runtime`] makes in `window`, calling `committed` after each commit it
/// makes (Rune keeps what a commit found only until the next one).
fn scene_in(
    def: &'static AppDef,
    scene: Option<&str>,
    dark: bool,
    window: fn(App, bool) -> Runtime<App>,
    committed: &mut dyn FnMut(&mut Runtime<App>),
) -> Runtime<App> {
    let apply = scene.map(|name| {
        def.scenes.iter().find(|(n, _)| *n == name).map(|(_, f)| *f).unwrap_or_else(|| {
            let names: Vec<_> = def.scenes.iter().map(|(n, _)| *n).collect();
            panic!("no scene {name:?}; scenes: {}", names.join(", "))
        })
    });
    let app = App { plugins: crate::plugins::load(def, None, None), ..App::new(def) };
    let mut rt = window(app, dark);
    committed(&mut rt);
    for _ in 0..PLUGIN_FRAMES {
        if starting(&rt).is_empty() {
            break;
        }
        rt.frame(FRAME);
        committed(&mut rt);
    }
    let left = starting(&rt);
    assert!(left.is_empty(), "{}: plugins still starting after {PLUGIN_FRAMES} frames: {}", def.id(), left.join(", "));
    let failed: Vec<_> = rt.state.plugins.iter().filter(|p| p.life == sleipnir_plugin::Life::Errored).map(|p| p.id().to_owned()).collect();
    assert!(failed.is_empty(), "{}: plugins failed to start: {}", def.id(), failed.join(", "));
    if let Some(f) = apply {
        rt.update(move |s, _| f(s));
        committed(&mut rt);
    }
    rt.settle_all();
    committed(&mut rt);
    rt.frame(FRAME);
    committed(&mut rt);
    rt
}

/// The plugins not yet started: still stopped (their start is queued) or starting. A disabled
/// one is done: it is off.
fn starting(rt: &Runtime<App>) -> Vec<String> {
    use sleipnir_plugin::Life;
    rt.state.plugins.iter().filter(|p| matches!(p.life, Life::Stopped | Life::Starting { .. })).map(|p| p.id().to_owned()).collect()
}

/// Checks `def`'s start and each of its scenes, in dark ([`scene_runtime`]):
/// - it mounts without a panic;
/// - every control (a button, switch, field, link, … or anything clickable) has a name a
///   reader can say;
/// - no two siblings share a key (Rune repairs the second, `key#dup1`, so it loses its state
///   and motion), from the mount through every frame that follows;
/// - with Reduce motion on (the app's and the system's), it stops asking for frames within
///   600 frames: no motion, input or timer wake left (`wake_after` loops included), unless
///   `may_keep_running` lists the scene (`start` for the start) with its reason (a caret
///   blinking in a focused field). An entry naming no scene, or without a reason, fails.
///
/// In an app with a settings window beside its main one ([`has_settings_window`]), each scene
/// is checked in that window too, as `<scene> (settings window)`.
///
/// Every app's tests call it once with its `DEF`.
///
/// # Panics
///
/// Listing every failure, one per line: `<scene>: <role> <key>` for an unnamed control,
/// `<scene>: duplicate key "<key>" among the children of <parent>` for twin siblings.
pub fn check_scenes(def: &'static AppDef, may_keep_running: &[(&str, &str)]) {
    let mut failures = Vec::new();
    for (name, reason) in may_keep_running {
        if !scenes_of(def).any(|s| s.unwrap_or("start") == *name) {
            failures.push(format!("may_keep_running names {name:?}, which isn't a scene"));
        } else if reason.trim().is_empty() {
            failures.push(format!("may_keep_running gives {name:?} no reason"));
        }
    }
    for scene in scenes_of(def) {
        let name = scene.unwrap_or("start");
        let allowed = may_keep_running.iter().any(|(n, _)| *n == name);
        let mut windows = vec![(name.to_owned(), runtime_for as fn(App, bool) -> Runtime<App>)];
        if has_settings_window(def) {
            windows.push((format!("{name} (settings window)"), settings_runtime_for));
        }
        for (label, window) in windows {
            let mut twins = Twins::new();
            let make = || scene_in(def, scene, true, window, &mut |rt| take_twins(rt, &mut twins));
            if let Some(rt) = mount(&label, make, &mut failures) {
                check_one(&label, rt, twins, allowed, &mut failures);
            }
        }
    }
    assert!(failures.is_empty(), "{} scene checks failed:\n{}", def.id(), failures.join("\n"));
}

/// `def`'s start (`None`) and each of its scenes.
pub fn scenes_of(def: &'static AppDef) -> impl Iterator<Item = Option<&'static str>> {
    std::iter::once(None).chain(def.scenes.iter().map(|(n, _)| Some(*n)))
}

/// Whether `def`'s settings show in a window beside its main one, open from launch (its settings
/// screen is open in every scene: [`crate::settings::fills_window`]).
pub fn has_settings_window(def: &AppDef) -> bool {
    def.config.get().settings_window().is_some()
}

/// `make()`, or a failure for `label` when it panics.
fn mount(label: &str, make: impl FnOnce() -> Runtime<App>, failures: &mut Vec<String>) -> Option<Runtime<App>> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)) {
        Ok(rt) => Some(rt),
        Err(e) => {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()));
            failures.push(format!("{label}: panicked: {}", msg.unwrap_or_default()));
            None
        }
    }
}

/// Twin siblings Rune repaired: `(key, parent path)`.
type Twins = BTreeSet<(String, String)>;

/// Adds the twins `rt`'s latest commit repaired to `twins`: Rune keeps them only until the next
/// commit, so this runs after every one.
fn take_twins(rt: &mut Runtime<App>, twins: &mut Twins) {
    twins.extend(rt.take_duplicate_keys().into_iter().map(|d| (d.key, d.parent_path)));
}

/// [`check_scenes`]' naming, sibling key and resting checks on one window, whose mount found
/// `twins`.
fn check_one(label: &str, mut rt: Runtime<App>, mut twins: Twins, may_keep_running: bool, failures: &mut Vec<String>) {
    let mut unnamed = Vec::new();
    unnamed_controls(&rt.accessibility_json(), &mut unnamed);
    failures.extend(unnamed.into_iter().map(|(role, key)| format!("{label}: {role} {key}")));

    rt.update(|s, _| s.settings.reduce_motion = sleipnir_settings::ReduceMotion::On);
    take_twins(&mut rt, &mut twins);
    rt.set_system_reduced_motion(true);
    let settled = (0..SETTLE_FRAMES).any(|_| {
        let moving = rt.frame(FRAME);
        take_twins(&mut rt, &mut twins);
        !moving && !rt.has_pending_input() && !rt.live_pending() && rt.wake_deadline().is_none()
    });
    failures.extend(twins.into_iter().map(|(key, parent)| format!("{label}: duplicate key {key:?} among the children of {parent}")));
    if !settled && !may_keep_running {
        failures.push(format!("{label}: still asking for frames after {SETTLE_FRAMES} with Reduce motion on"));
    }
}

/// `(role, key)` of each control under `node` with no name.
fn unnamed_controls(node: &serde_json::Value, out: &mut Vec<(String, String)>) {
    let role = node["role"].as_str().unwrap_or_default();
    let clickable = node["actions"].as_array().is_some_and(|a| a.iter().any(|x| x == "click"));
    let named = node["name"].as_str().is_some_and(|n| !n.trim().is_empty());
    if (CONTROL_ROLES.contains(&role) || clickable) && !named {
        out.push((role.to_owned(), node["key"].as_str().unwrap_or("(no key)").to_owned()));
    }
    for child in node["children"].as_array().into_iter().flatten() {
        unnamed_controls(child, out);
    }
}

/// The platform's primary modifier: Cmd on macOS, Ctrl elsewhere.
pub fn primary() -> Mods {
    Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), logo: cfg!(target_os = "macos"), ..Mods::default() }
}

pub fn press(rt: &mut Runtime<App>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(0.0);
}

pub fn type_text(rt: &mut Runtime<App>, s: &str) {
    press(rt, Key::Text(s.into()), Mods::default());
}

pub fn click(rt: &mut Runtime<App>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element keyed {key:?}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

/// Element `key` is on screen, and not on its way out.
pub fn shown(rt: &Runtime<App>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

pub fn fill_of(rt: &Runtime<App>, key: &str) -> Color {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key:?}")).fill
}

pub fn texts(rt: &Runtime<App>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.text).collect()
}

/// Some text on screen contains `needle`.
pub fn has_text(rt: &Runtime<App>, needle: &str) -> bool {
    texts(rt).iter().any(|t| t.contains(needle))
}
