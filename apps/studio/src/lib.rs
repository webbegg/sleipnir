//! Studio: the stage of an agent studio on the Sleipnir shell, drawn from fixture data (phase 1,
//! the look: no agents yet). One view, the home stage: a card stack over the stage, and under it
//! the last turn and the prompt.
//!
//! - [`fixtures`]: the cards, `fixtures/*.json` read by `Card::parse`, and their pictures;
//! - [`state`]: [`STATE`], what the stage shows, in a kernel slot;
//! - [`feature`]: [`Studio`], which registers Void, the state and the commands that page the
//!   stack (`mod+shift+[` and `mod+shift+]`, listed in the palette);
//! - [`home`]: the view; [`scenes`]: the `--snap` scenes.
//!
//! Studio opens on Void (`sleipnir.json`'s `defaultTheme`) unless the person chose another
//! theme. Its own strings are `locales/app/en.json`, read with [`t!`].

#![forbid(unsafe_code)]

pub mod feature;
pub mod fixtures;
pub mod home;
pub mod scenes;
pub mod state;

use sleipnir_shell::{AppDef, Config, View};

pub use feature::Studio;
pub use scenes::SCENES;
pub use state::{STATE, State, Turn};

// --- strings ---

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub use rune_i18n::Key;

/// Studio's translator.
pub static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&CATALOG);

/// The message for a key of Studio's catalog, checked at compile time.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::I18N.text($crate::key!($key))
    };
}

/// A key of Studio's catalog as a constant, checked at compile time.
#[macro_export]
macro_rules! key {
    ($key:literal) => {{
        const KEY: $crate::Key = $crate::Key::named($crate::KEYS, $key);
        KEY
    }};
}

/// The Language setting's choice for Studio's catalog: that language if the catalog has it,
/// else its source language (English). Returns whether it changed.
pub fn set_locale(id: &str) -> bool {
    I18N.set_locale(I18N.find_locale(id).unwrap_or(0))
}

// --- the app ---

/// Studio.
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    scenes: SCENES,
    bundled: Vec::new,
    features: &[&Studio],
    views: &[View::new(home::VIEW, || t!("home.title"), home::home)],
    settings_pages: &[],
    set_locale: Some(set_locale),
    tray_icon: None,
    tray_state: None,
    tray_text: None,
};
