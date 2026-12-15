//! Settings the view can't just read: the native window's colour scheme and Rune's font slots
//! need a `Tx`, so a React system applies whatever changed since it last ran.

use rune::{ColorScheme, Cx, Tx};
use sleipnir_settings::{Scheme, families};
use sleipnir_ui::themes;

use crate::App;

/// What the last `apply` handed to Rune.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applied {
    scheme: Option<Scheme>,
    families: Option<(String, String)>,
    /// The language setting last applied (outer `None`: never applied).
    language: Option<Option<String>>,
}

/// Whether the window paints dark: the setting, or the system's when it follows the system.
pub fn dark<S>(s: &App, cx: &Cx<S>) -> bool {
    s.settings.scheme.is_dark(cx.system_dark())
}

/// Points the palette at the chosen theme. Cheap; the view calls it every frame so the palette
/// can never disagree with the settings.
pub fn sync_theme(s: &App) {
    themes::set_active(theme(s));
}

/// The theme in use: the one picked, else the app's default ([`crate::AppDef::theme_default`]).
pub fn theme(s: &App) -> &str {
    s.settings.theme.as_deref().unwrap_or(s.def.theme_default())
}

/// The native chrome's light or dark for `scheme`: the window opens in it (`crate::run`), and
/// `apply` hands each change to Rune.
pub fn color_scheme(scheme: Scheme) -> ColorScheme {
    match scheme {
        Scheme::System => ColorScheme::System,
        Scheme::Light => ColorScheme::Light,
        Scheme::Dark => ColorScheme::Dark,
    }
}

/// React-stage system: hands changed appearance settings to Rune.
pub fn apply(s: &mut App, _now: f64, tx: &mut Tx) -> bool {
    let scheme = s.settings.scheme;
    if s.applied.scheme != Some(scheme) {
        s.applied.scheme = Some(scheme);
        tx.set_color_scheme(color_scheme(scheme));
    }
    let fam = families(&s.settings);
    if s.applied.families.as_ref() != Some(&fam) {
        tx.set_font_families(fam.0.clone(), fam.1.clone());
        s.applied.families = Some(fam);
    }
    if s.applied.language.as_ref() != Some(&s.settings.language) {
        let lang = s.settings.language.clone();
        let id = lang.as_deref().unwrap_or_else(|| sleipnir_i18n::detect());
        let shell = sleipnir_i18n::set_locale(id);
        // The app's own catalog follows, whether or not the shell's has that language.
        let app = s.def.set_locale.is_some_and(|set| set(id));
        if shell || app {
            // Every memoized region may hold text in the old language.
            tx.invalidate_memos_by_prefix("");
        }
        s.applied.language = Some(lang);
        return true;
    }
    false
}

/// Derive-stage system: the font fields' text becomes the font settings as it's typed.
pub fn fonts_from_fields(s: &mut App, _now: f64, _tx: &mut Tx) -> bool {
    let st = super::state(s);
    if !st.open {
        return false;
    }
    let (ui, code) = (st.ui_font.text.trim().to_owned(), st.code_font.text.trim().to_owned());
    if ui == s.settings.ui_font && code == s.settings.code_font {
        return false;
    }
    s.change_settings(|p| {
        p.ui_font = ui;
        p.code_font = code;
    });
    true
}
