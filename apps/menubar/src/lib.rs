//! Menubar: a menu-bar app on the Sleipnir shell, and the one to copy for an app that lives in
//! the menu bar instead of a window.
//!
//! Its `sleipnir.json` does the mounting: one window, `"layout": "settings"` and
//! `"create": false`, so nothing opens at launch, and a `tray` whose menu opens that window
//! ("Settings…"), runs the app's own command, and quits. On macOS it has no Dock icon; closing
//! its window leaves it running. The rest is Rust, as in any app:
//!
//! - its tray icon, `icons/tray.png` ([`AppDef::tray_icon`]), a template image macOS tints;
//! - what its tray shows as its state changes, [`tray_state`]: while paused, "Paused" checked,
//!   a status line atop the menu, the tooltip saying so, and `icons/tray-paused.png`
//!   ([`PAUSED_ICON`]);
//! - its own strings: `locales/app/en.json`, built into a catalog by `build.rs`, read with
//!   [`t!`], following the Language setting through [`set_locale`]; its tray menu names them
//!   by `titleKey` and [`tray_text`] looks them up;
//! - one feature, [`Menubar`]: its state in a kernel slot ([`STATE`]) and the command the tray
//!   runs, `menubar.pause`, which says what it did in a toast (in the system's notifications
//!   while the window is closed);
//! - one Settings page, [`settings_page`], with the switch that command flips;
//! - headless tests in `tests/`.

#![forbid(unsafe_code)]

use rune::El;
use sleipnir_kernel::{CommandEntry, CommandTitle, Feature, KernelBuilder, Slot};
use sleipnir_shell::settings::{self, Page, widgets};
use sleipnir_shell::shell::toast::{self, Notice};
use sleipnir_shell::tray::TrayState;
use sleipnir_shell::{App, AppDef, Config, Scene, SearchRow, SettingsPage};
use sleipnir_ui::palette::Pal;

// --- strings ---

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub use rune_i18n::Key;

/// Menubar's translator.
pub static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&CATALOG);

/// The message for a key of Menubar's catalog, checked at compile time.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::I18N.text($crate::key!($key))
    };
}

/// A key of Menubar's catalog as a constant, checked at compile time.
#[macro_export]
macro_rules! key {
    ($key:literal) => {{
        const KEY: $crate::Key = $crate::Key::named($crate::KEYS, $key);
        KEY
    }};
}

/// The Language setting's choice for Menubar's catalog: that language if the catalog has it,
/// else its source language (English). Returns whether it changed.
pub fn set_locale(id: &str) -> bool {
    I18N.set_locale(I18N.find_locale(id).unwrap_or(0))
}

/// The text of a tray menu item's `titleKey` in the current language. The catalog's keys are
/// checked at compile time, so each one the menu names is listed here.
pub fn tray_text(key: &str) -> Option<String> {
    let text = match key {
        "tray.settings" => t!("tray.settings"),
        "tray.paused" => t!("tray.paused"),
        "tray.quit" => t!("tray.quit"),
        _ => return None,
    };
    Some(text.to_owned())
}

// --- the app ---

/// Menubar.
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    scenes: SCENES,
    bundled: Vec::new,
    features: &[&Menubar],
    views: &[],
    settings_pages: &[SettingsPage {
        id: "menubar",
        title: || "Menubar",
        rows: &[SearchRow { key: "menubar-paused", title: || "Paused", description: || DESCRIPTION, keywords: "pause resume stop" }],
        render: settings_page,
    }],
    set_locale: Some(set_locale),
    tray_icon: Some(include_bytes!("../icons/tray.png")),
    tray_state: Some(tray_state),
    tray_text: Some(tray_text),
    default_theme: None,
    register_themes: None,
    shortcut_defaults: &[],
};

/// The tray icon while paused: the ring with two bars instead of its dot.
pub static PAUSED_ICON: &[u8] = include_bytes!("../icons/tray-paused.png");

/// What the tray shows: while paused, "Paused" (the `menubar.pause` item) checked, a status
/// line and a tooltip that say so, and the paused icon.
pub fn tray_state(s: &App) -> TrayState {
    let paused = s.kernel.slots.get(&STATE).paused;
    TrayState {
        tooltip: paused.then(|| t!("tray.tooltip.paused").into()),
        checks: vec![("menubar.pause", paused)],
        status: paused.then(|| t!("tray.status.paused").into()),
        icon: paused.then_some(PAUSED_ICON),
        ..TrayState::default()
    }
}

const DESCRIPTION: &str = "Stop for now. \u{201c}Paused\u{201d} in the menu bar flips it too.";

/// Named starting states for `--snap out.png --scene NAME`.
pub const SCENES: &[Scene] = &[("page", |s| settings::show_page(s, Page::App("menubar")))];

/// Menubar's own state, kept in a kernel slot its feature registers.
#[derive(Default)]
pub struct State {
    pub paused: bool,
}

pub static STATE: Slot<State> = Slot::new();

/// Flips [`State::paused`].
pub fn pause(s: &mut App) {
    let st = s.kernel.slots.get_mut(&STATE);
    st.paused = !st.paused;
}

/// [`pause`], and a toast that says which it is now: run from the tray (or the palette, or a
/// link) with the window closed, the system's notifications show it. The Settings switch
/// calls [`pause`] alone, as it shows the state itself.
pub fn pause_and_say(s: &mut App) {
    pause(s);
    let said = if s.kernel.slots.get(&STATE).paused { t!("toast.paused") } else { t!("toast.resumed") };
    toast::show(s, Notice::new(said));
}

/// Menubar's feature: its state and the command its tray menu runs.
pub struct Menubar;

impl Feature<App> for Menubar {
    fn id(&self) -> &'static str {
        "menubar"
    }

    fn register(&self, b: &mut KernelBuilder<App>) {
        b.register_slot(&STATE);
        b.add_command(CommandEntry::new("menubar.pause", CommandTitle::Fn(|| "Pause or resume"), 30, |s: &mut App, _| pause_and_say(s)));
    }
}

/// Settings › Menubar: one switch, drawn with the shell's row builders so search can reveal it.
pub fn settings_page(s: &App, p: &Pal, _: &mut Vec<El>) -> El {
    let paused = s.kernel.slots.get(&STATE).paused;
    let flip = widgets::switch(p, "menubar-paused", paused, pause);
    let row = widgets::setting(p, "menubar-paused", "Paused", DESCRIPTION, flip);
    widgets::page(p, "settings-menubar", "Menubar", "What runs from the menu bar.", vec![widgets::section(p, "menubar-main", None, vec![row])])
}
