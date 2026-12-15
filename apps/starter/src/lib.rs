//! Starter: the smallest app on the Sleipnir shell, and the one to copy for a new app.
//!
//! An app is an [`AppDef`] handed to [`sleipnir_shell::run`] (see `main.rs`). This one has:
//!
//! - its own strings: `locales/app/en.json`, built into a catalog by `build.rs`, read with
//!   [`t!`] (keys checked at compile time) and following the Language setting through
//!   [`set_locale`];
//! - one main view, [`home`], in the sidebar and open at launch;
//! - one feature, [`Starter`]: its state in a kernel slot ([`STATE`]) and a command with a
//!   shortcut that opens the view;
//! - its settings in a window of their own beside the main one (`sleipnir.json`'s second window,
//!   opened by `mod+,`), with one page of its own, [`settings_page`], whose row settings search
//!   and the palette find;
//! - a `--snap` scene, `home`, and headless tests in `tests/`.

#![forbid(unsafe_code)]

use rune::{Cx, El, col, text};
use sleipnir_kernel::{CommandEntry, CommandTitle, Feature, KernelBuilder, Slot};
use sleipnir_shell::settings::{self, Page, widgets};
use sleipnir_shell::{App, AppDef, Config, Scene, SearchRow, SettingsPage, View, views};
use sleipnir_ui::palette::Pal;
use sleipnir_ui::style::{H2, UI};

// --- strings ---

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub use rune_i18n::Key;

/// Starter's translator.
pub static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&CATALOG);

/// The message for a key of Starter's catalog, checked at compile time.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::I18N.text($crate::key!($key))
    };
}

/// A key of Starter's catalog as a constant, checked at compile time.
#[macro_export]
macro_rules! key {
    ($key:literal) => {{
        const KEY: $crate::Key = $crate::Key::named($crate::KEYS, $key);
        KEY
    }};
}

/// The Language setting's choice for Starter's catalog: that language if the catalog has it,
/// else its source language (English). Returns whether it changed.
pub fn set_locale(id: &str) -> bool {
    I18N.set_locale(I18N.find_locale(id).unwrap_or(0))
}

// --- the app ---

/// Starter.
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    scenes: SCENES,
    bundled: Vec::new,
    features: &[&Starter],
    views: &[View::new("home", || t!("home.title"), home)],
    settings_pages: &[SettingsPage {
        id: "starter",
        title: || t!("settings.title"),
        rows: &[SearchRow {
            key: "starter-loud",
            title: || t!("settings.loud"),
            description: || t!("settings.loud.desc"),
            keywords: "shout volume greeting",
        }],
        render: settings_page,
    }],
    set_locale: Some(set_locale),
    tray_icon: None,
    tray_state: None,
    tray_text: None,
    default_theme: None,
    register_themes: None,
    shortcut_defaults: &[],
};

/// Named starting states for `--snap out.png --scene NAME`.
pub const SCENES: &[Scene] = &[
    ("home", |s| views::open(s, "home")),
    ("settings", |s| {
        settings::open(s);
        settings::show_page(s, Page::App("starter"));
    }),
];

/// Starter's own state, kept in a kernel slot its feature registers.
#[derive(Default)]
pub struct State {
    pub loud: bool,
}

pub static STATE: Slot<State> = Slot::new();

/// Starter's feature: its state and its command.
pub struct Starter;

impl Feature<App> for Starter {
    fn id(&self) -> &'static str {
        "starter"
    }

    fn register(&self, b: &mut KernelBuilder<App>) {
        b.register_slot(&STATE);
        b.add_command(
            CommandEntry::new("starter.home", CommandTitle::Fn(|| t!("command.home")), 30, |s: &mut App, _| views::open(s, "home"))
                .keybind("mod+1")
                .section("view"),
        );
    }
}

/// The main view: a greeting, loud or not as the setting says.
pub fn home(s: &App, p: &Pal, _: &mut Cx<App>, _: &mut Vec<El>) -> El {
    let hello = if s.kernel.slots.get(&STATE).loud { t!("home.hello.loud") } else { t!("home.hello") };
    col()
        .key("starter-home")
        .padding(32.0)
        .gap(8.0)
        .child(text(hello).key("starter-hello").font(H2).color(p.text))
        .child(text(t!("home.hint")).font(UI).color(p.muted).wrap())
}

/// Settings › Starter: one switch, drawn with the shell's row builders so search can reveal it.
pub fn settings_page(s: &App, p: &Pal, _: &mut Vec<El>) -> El {
    let loud = s.kernel.slots.get(&STATE).loud;
    let flip = widgets::switch(p, "starter-loud", loud, |s| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.loud = !st.loud;
    });
    let row = widgets::setting(p, "starter-loud", t!("settings.loud"), t!("settings.loud.desc"), flip);
    widgets::page(p, "settings-starter", t!("settings.title"), t!("settings.desc"), vec![widgets::section(p, "starter-main", None, vec![row])])
}
