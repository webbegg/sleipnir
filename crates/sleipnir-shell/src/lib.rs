//! The app shell on Rune: window, sidebar, main panel, command palette, keys, toasts, the
//! settings screen, and the plugin host. An app is an [`AppDef`] handed to [`run`]; Sleipnir's
//! own is `apps/desktop`.
//!
//! # Creating an app
//!
//! Start from `apps/starter`, the smallest complete app with a window, or `apps/menubar`, a
//! menu-bar app with no window at launch, by copying it to `apps/<name>` (the workspace takes
//! every folder in `apps/`, so the copy must build), then rename its package and binary in
//! `Cargo.toml`, its [`AppDef`] in `src/lib.rs`, and its `sleipnir.json`: a new `id` above all,
//! since two apps with one id share their settings and plugin folders. Its `main.rs` runs the
//! def, and a release build opens no console window on Windows:
//!
//! ```ignore
//! #![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//!
//! fn main() { sleipnir_shell::run(&my_app::DEF) }
//! ```
//!
//! ## What it mounts: `sleipnir.json`
//!
//! Next to its `Cargo.toml`, built into the binary with
//! `config: Config::new(include_str!("../sleipnir.json"))` ([`config`]), so editing it needs a
//! rebuild. Format 1, field names in camelCase, unknown fields refused:
//!
//! ```json
//! {
//!   "format": 1,
//!   "id": "my-app",
//!   "name": "My App",
//!   "windows": [{ "label": "main", "layout": "shell", "title": "My App",
//!                 "width": 1100, "height": 720, "minWidth": 1050, "minHeight": 640 }],
//!   "tray": { "title": "", "tooltip": "My App", "iconIsTemplate": true, "menu": [
//!     { "title": "Open…", "open": "main" },
//!     { "title": "Do it", "command": "my-app.do" },
//!     { "separator": true },
//!     { "title": "Quit", "quit": true }
//!   ] }
//! }
//! ```
//!
//! - `format`: always `1` for now.
//! - `id` names its data folder (`<config>/<id>/`: settings, plugins, plugin data; `<id>-dev` in
//!   debug builds, so `cargo run` keeps apart from the installed app; under `$SLEIPNIR_DATA_DIR`
//!   when that is set), log lines and threads: lowercase, no spaces. `name` is what the sidebar, About and the shell's
//!   messages call it.
//! - `windows`: one, or two. `label` names it for a tray item's `open`; `layout` is `"shell"`
//!   (sidebar, main panel, palette, settings over the panel) or `"settings"` (the settings
//!   screen alone fills the window and stays open); `title`, `width` and `height` in points;
//!   `minWidth`/`minHeight` default to the window's own size. `"create": false` keeps it closed
//!   at launch, which needs a `tray` to open it. Two windows are a `"shell"` one, the main
//!   window, and a `"settings"` one beside it, with its own label: the settings get a window of
//!   their own instead of covering the panel, and `mod+,` (`settings.open`), a setting picked in
//!   the palette or a tray item opens it, so it may stay closed at launch without a tray. Both
//!   draw the one app state; the palette and toasts show in the window focused last
//!   ([`windows`]). `apps/starter` has one. Each window opens where it was last, at its last
//!   size, and the main one maximized or full screen again ([`placement`]).
//! - `tray` (optional): a menu-bar icon, its image [`AppDef::tray_icon`]. `title` is text beside
//!   the icon, `tooltip` its hover text, `iconIsTemplate` (true unless `false`) lets macOS tint
//!   it, and elsewhere draws it white on a dark panel or taskbar, black on a light one
//!   ([`tray_icon`]). Each `menu` item is exactly one of: `open` a window by label, run a
//!   `command` of the shell or the app (not a plugin's: those aren't known before plugins
//!   load), a `separator`, or `quit`; the menu needs a `quit` item, and every item a title with words. An
//!   item's text is its `title`, or a `titleKey` of the app's own catalog that
//!   [`AppDef::tray_text`] gives in the current language. A command item is greyed while its
//!   command is disabled, under an id of its own (`tray-<i>-off`, for GNOME). Clicking the
//!   icon opens the window; on macOS a right-click or Control-click shows the menu. With a tray, closing the window leaves the app running until its "Quit";
//!   with `"create": false` too, it has no Dock icon while none of its windows is open
//!   ([`dock`]). Launching it again while it runs opens the window, as clicking the icon does
//!   ([`windows::on_reopen`]). Launched with `--hidden` (as at login), it opens no window and
//!   waits in its tray ([`launch::Launch::hidden`]). If the tray can't start, the app runs as a
//!   plain window app.
//! - Links: `<id>://open/<label>` opens a window and `<id>://command/<command>` runs one of
//!   the tray menu's commands, nothing else (`<id>-dev://` in a debug build; [`links`]). Any
//!   web page can open a link, so a tray `command` item should be one that is safe to run so.
//!   `SLEIPNIR_REGISTER_LINKS=1` asks the system to send the scheme to the running build.
//!
//! Text in it is literal, not catalog keys. A config the shell can't mount stops the app with
//! a `sleipnir.json: …` message; call [`AppDef::check`] in the app's tests so that happens
//! before it ships.
//!
//! ## What it brings: [`AppDef`]
//!
//! - **Version** (`version`), shown in About.
//! - **Tray icon** (`tray_icon`): a PNG through `include_bytes!`, set exactly when the config
//!   has a `tray`.
//! - **Tray state** (`tray_state`, optional, only with a `tray`): what the app's state makes
//!   its tray show ([`tray::TrayState`]): a title beside the icon, a tooltip, command items
//!   drawn as check items, checked or not, a greyed status line atop the menu, and an icon of
//!   its own. The shell reads it after each turn of the app and tells the tray only what
//!   changed; a command item is greyed while its command is disabled. `apps/menubar`, while
//!   paused, checks "Paused", says so atop its menu and shows its paused icon.
//! - **Tray text** (`tray_text`, needed by a `titleKey`): a menu item's text for its key, from the
//!   app's own catalog in its current language; read after each turn, so the menu follows the
//!   Language setting. `apps/menubar` has one.
//! - **Features** (`features`): [`sleipnir_kernel::Feature`]s registered after the shell's.
//!   Keep the app's state in kernel slots they register
//!   ([`sleipnir_kernel::Slot`], read with `s.kernel.slots.get(&SLOT)`), and add commands; a
//!   command's `keybind` is its shortcut and its title may come from the app's own strings
//!   ([`sleipnir_kernel::CommandTitle::Fn`]).
//! - **Views** (`views`, [`View`]): the main panel's content, listed in the sidebar, the first
//!   open at launch; [`views::open`] switches, from a command or anywhere else. A view may
//!   name a [`ViewGroup`] (`group`): the sidebar lists a group's views under its heading,
//!   which folds them away.
//! - **Settings pages** (`settings_pages`, [`SettingsPage`]): drawn with
//!   [`settings::widgets`]; each declared [`SearchRow`] is found by settings search and the
//!   palette and revealed on the page.
//! - **Strings**: a `locales/` folder built by `build.rs` into a catalog with checked keys (as
//!   `apps/starter` and `sleipnir-i18n` do), and `set_locale` so it follows the Language
//!   setting.
//! - **Built-in plugins** (`bundled`) and **`--snap` scenes** (`scenes`).
//! - **Default theme** (`default_theme`, with `register_themes` for the app's own): what the
//!   app paints in until the user picks a theme; `None` is the shell's.
//! - **Shortcut defaults** (`shortcut_defaults`): the keys the app ships for shell commands in
//!   place of the shell's (`[("palette.open", "mod+shift+p")]`); a user's own still wins.
//!
//! Two views, two Settings pages or two features with one id stop the app at launch.
//!
//! Test an app headless through `sleipnir_shell::testing` (the `testing` feature, as a
//! dev-dependency):
//! `testing::runtime_for(App::new(&DEF), dark)` builds the window as [`run`] does
//! (`testing::settings_runtime_for` the settings window beside it), and `press`, `click`,
//! `type_text`, `shown`, `has_text` drive and read it. `apps/starter/tests` shows each.
//! Every app also gets one test, `testing::check_scenes(&DEF, &[])`: its start and each scene
//! mount, name every control, give no two siblings one key, and come to rest with Reduce motion
//! on (`scene_runtime` draws one as `--snap --scene` does), and one golden-image test, `testing::golden::goldens(&DEF, dir)`:
//! each scene, dark and light, compared with the PNGs in `dir`; and one that its binary's
//! `--snap` of each scene writes nothing of the user's, `testing::golden::snap_writes_nothing`.

#![forbid(unsafe_code)]

pub mod app;
#[cfg(test)]
mod app_defaults_tests;
mod appearance;
pub mod commands;
pub mod config;
#[cfg(test)]
mod config_tests;
pub mod def;
#[cfg(test)]
mod def_tests;
pub mod dock;
#[cfg(test)]
mod dock_tests;
pub mod instance;
#[cfg(test)]
mod instance_tests;
pub mod kernel;
pub mod keymap;
pub mod launch;
#[cfg(test)]
mod launch_tests;
pub mod links;
#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod locale_tests;
pub mod log;
#[cfg(test)]
mod log_tests;
pub mod login;
#[cfg(test)]
mod login_item_tests;
pub mod placement;
#[cfg(test)]
mod placement_tests;
pub mod plugins;
pub mod prefs;
pub mod quit;
#[cfg(test)]
mod quit_tests;
#[cfg(test)]
mod scene_checks_tests;
pub mod settings;
pub mod shell;
#[cfg(unix)]
pub mod supervisor;
#[cfg(all(test, unix))]
mod supervisor_tests;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod tick;
#[cfg(test)]
mod tick_tests;
pub mod tray;
#[cfg(test)]
mod tray_config_tests;
pub mod tray_icon;
#[cfg(test)]
mod tray_icon_tests;
#[cfg(test)]
mod tray_status_tests;
#[cfg(test)]
mod tray_tests;
#[cfg(test)]
mod tray_title_key_tests;
pub mod views;
#[cfg(test)]
mod views_tests;
pub mod windows;
#[cfg(test)]
mod windows_tests;
pub mod worker;
#[cfg(test)]
mod worker_tests;

pub use app::App;
pub use config::Config;
pub use def::{AppDef, Scene, SearchRow, SettingsPage, View, ViewGroup};
#[cfg(unix)]
pub use supervisor::Supervisor;
pub use worker::{Inbox, Outbox, Worker};
// The shell's tests size their runtimes as the test app's window.
use rune::AppSpec;
#[cfg(test)]
use testing::WINDOW_SIZE;

/// The window `def` describes, with the shell's hooks. Its `init` panics: the first state
/// comes from [`app()`], so start the app through it (or [`run`]), not from this spec alone.
pub fn spec(def: &'static AppDef) -> AppSpec<App> {
    let window = def.window();
    AppSpec {
        min_size: Some(window.min_size()),
        scenes: def.scenes,
        setup: Some(tick::setup),
        poll: Some(tick::poll),
        on_key: Some(shell::keys::on_key),
        ..AppSpec::new(&window.title, window.size(), unlaunched, shell::view)
    }
}

/// `AppSpec::init` is a plain `fn`, which can't know the app; [`app()`] and the test runtime
/// replace it with one that does (scenes still apply on top).
fn unlaunched() -> App {
    unreachable!("sleipnir_shell::app sets the first state")
}

/// The app `def` describes, launched from the user's preferences.
pub fn app(def: &'static AppDef) -> rune::App<App> {
    with_hooks(spec(def)).init(move || App::launch(def))
}

/// `spec`, with the hooks `AppSpec` has no field for.
fn with_hooks(spec: AppSpec<App>) -> rune::App<App> {
    rune::App::new(spec).on_key_capture(shell::keys::on_key_capture)
}

/// Runs the app `def` describes until it quits: its window and menu-bar icon as its
/// `sleipnir.json` says ([`launch::plan`], [`tray::start`]).
///
/// # Panics
///
/// When `def` can't be mounted ([`AppDef::check`]).
pub fn run(def: &'static AppDef) {
    def.check();
    let headless = rune::is_headless();
    let mut plan = launch::plan(def.config.get(), headless);
    // A launch at login waits in the tray (Windows and Linux pass it; macOS starts a tray app
    // with `"create": false` windowless anyway).
    if launch::hidden_arg(std::env::args().skip(1)) {
        plan = plan.hidden();
    }
    // Only arguments on the app's own scheme are links ([`links`]); named before a second launch
    // hands its link over.
    let linked = links::setup(def.id(), cfg!(debug_assertions), headless, std::env::var_os(links::REGISTER_ENV).as_deref());
    rune::url_schemes(&linked.schemes);
    // Keyed by the data folder ([`instance::key`]), so a debug build (`-dev`) or a run on its own
    // `SLEIPNIR_DATA_DIR` runs beside the installed app, as it has its own data. A second launch
    // has handed over to the running app: done.
    if plan.single_instance && !rune::single_instance(&instance::current(def.id())) {
        return;
    }
    if plan.prewarm_gpu {
        rune::prewarm_gpu();
    }
    let data_dir = sleipnir_settings::app_dir(def.id());
    // Where each window was: a headless run reads (and writes) none.
    let placements = placement::Placements::load(data_dir.clone().filter(|_| !headless));
    // A headless run writes nothing of the user's: its lines go to stderr only.
    if !headless
        && let Some(dir) = &data_dir
        && let Err(e) = log::setup(dir)
    {
        log::warn(format_args!("{}: no log file in {}: {e}", def.id(), dir.display()));
    }
    // The frame is chosen when the window opens, so the preference is read before `init`.
    let settings = app::launch_settings(data_dir.as_deref(), headless);
    // Linux: the first frame draws in the light or dark the last run saw, without waiting for
    // the desktop portal's answer.
    appearance::keep(data_dir, headless);
    // The native chrome opens in the saved light or dark, not the OS's for a frame first, and
    // the app draws its own titlebar: no native bar over the theme (GNOME's grey one included).
    let mut app = shell::chrome::opening(app(def), &settings);
    // The main window opens where it was, and keeps telling where it is.
    if let Some(saved) = placements.get(&def.window().label) {
        app = app.window_placement(saved.placement());
    }
    if !headless {
        app = app.on_placement(placement::on_placement);
    }
    // Registering the scheme with the system is asked for, never assumed ([`links::register`]).
    if let Some(scheme) = &linked.register {
        links::register(&app.handle(), def.id(), scheme);
    }
    // First of the updates: the hooks open windows and set the Dock icon through it.
    let handle = app.handle();
    app.handle().update(move |s, _| {
        s.handle = Some(handle);
        s.dock = dock::Dock::launched(plan.accessory);
        s.main_open = plan.open;
        // A toast reaches the system's notifications while no window is open; never headless.
        s.system_notices = !headless;
        // "Launch at login" asks the system once the app runs (an app with a tray only).
        login::start(s);
    });
    // The settings window beside the main one, when it opens at launch; else `mod+,` opens it.
    if plan.settings
        && let Some(spec) = windows::spec(&settings, def, def.config.get().settings_window().and_then(|w| placements.get(&w.label)))
    {
        let window = app.shared_window(spec);
        app.handle().update(move |s, _| s.settings_window = Some(window));
    }
    if plan.tray {
        // Once the app runs: macOS makes a menu-bar item only then (before, it aborts).
        let handle = app.handle();
        app.handle().update(move |s, _| tray::start_on(s, def, handle, plan));
    }
    let mut app = app
        .on_close(windows::on_close_main)
        .on_quit(|s, _| prefs::on_close(s))
        .on_focus(windows::on_focus_main)
        .on_reopen(windows::on_reopen)
        .on_open_url(links::on_open_url)
        .on_visibility(tick::on_visibility)
        // After each turn the state may have changed: the tray shows it.
        .turn_scope(|_| {}, tray::sync);
    if !plan.open {
        app = app.windowless();
    }
    if plan.keep_running {
        app = app.keep_running();
    }
    if plan.accessory {
        // An accessory app gets no menu bar of its own: this one gives its window ⌘W and ⌘M.
        app = app.accessory().standard_menus();
    }
    // Linux: the tray icon follows the desktop's light or dark while the app runs.
    let _colour_scheme = plan.tray.then(|| tray_icon::follow(app.handle()));
    app.run();
}
