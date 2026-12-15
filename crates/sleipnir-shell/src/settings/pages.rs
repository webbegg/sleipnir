//! General, Appearance and About.

use rune::{El, Tx, col, text};
use sleipnir_i18n::t;
use sleipnir_settings::{ReduceMotion, Scheme};
use sleipnir_ui::palette::Pal;
use sleipnir_ui::style::{CODE, UI, UI_MED};
use sleipnir_ui::themes;

use super::state;
use super::widgets::{page, section, segmented, select, setting, switch, text_field};
use crate::App;
use crate::app::ZOOM_LEVELS;

/// The `language` select's id for "follow the system".
const SYSTEM: &str = "system";

pub fn general(s: &App, p: &Pal, layer: &mut Vec<El>) -> El {
    let mut languages = vec![(SYSTEM.to_owned(), t!("settings.language.system").to_owned())];
    languages.extend(sleipnir_i18n::locales().iter().map(|l| (l.id().to_owned(), l.label().to_owned())));
    let language = s.settings.language.as_deref().unwrap_or(SYSTEM);
    let mut rows = vec![setting(
        p,
        "language",
        t!("settings.language"),
        t!("settings.language.desc"),
        select(s, p, "settings-language", t!("settings.language"), languages, language, pick_language, layer),
    )];
    // An app whose only window is its settings has no sidebar to show at launch.
    if crate::shell::has_sidebar(s) {
        rows.push(setting(
            p,
            "sidebar-on-launch",
            t!("settings.sidebar_on_launch"),
            t!("settings.sidebar_on_launch.desc"),
            switch(p, "sidebar-on-launch", s.settings.sidebar_on_launch, |s| s.change_settings(|p| p.sidebar_on_launch = !p.sidebar_on_launch)),
        ));
    }
    // An app with a tray can start at login.
    rows.extend(crate::login::row_el(s, p));
    page(p, "settings-general", t!("settings.general"), t!("settings.general.desc"), vec![section(p, "general-list", None, rows)])
}

fn pick_language(s: &mut App, id: &str, _: &mut Tx) {
    let lang = (id != SYSTEM).then(|| id.to_owned());
    s.change_settings(|p| p.language = lang);
}

pub fn appearance(s: &App, p: &Pal, layer: &mut Vec<El>) -> El {
    let st = state(s);
    let schemes: Vec<_> = Scheme::ALL
        .iter()
        .map(|c| {
            let label = match c {
                Scheme::System => t!("settings.scheme.system"),
                Scheme::Light => t!("settings.scheme.light"),
                Scheme::Dark => t!("settings.scheme.dark"),
            };
            (c.name(), label.to_owned())
        })
        .collect();
    let motions: Vec<_> = ReduceMotion::ALL
        .iter()
        .map(|c| {
            let label = match c {
                ReduceMotion::System => t!("settings.reduce_motion.system"),
                ReduceMotion::On => t!("settings.reduce_motion.on"),
                ReduceMotion::Off => t!("settings.reduce_motion.off"),
            };
            (c.name(), label.to_owned())
        })
        .collect();
    let theme_options: Vec<_> = themes::all().iter().map(|t| (t.id.clone(), t.name.clone())).collect();
    let theme = super::apply::theme(s);
    let mut zooms: Vec<f32> = ZOOM_LEVELS.to_vec();
    if !zooms.iter().any(|z| (z - s.zoom()).abs() < 0.001) {
        zooms.push(s.zoom());
        zooms.sort_by(f32::total_cmp);
    }
    let zoom_options: Vec<_> = zooms.iter().map(|z| (zoom_id(*z), format!("{:.0}%", z * 100.0))).collect();

    let look = vec![
        setting(
            p,
            "scheme",
            t!("settings.scheme"),
            t!("settings.scheme.desc"),
            segmented(p, "scheme", &schemes, s.settings.scheme.name(), |s, id| s.change_settings(|p| p.scheme = Scheme::parse(Some(id)))),
        ),
        setting(
            p,
            "theme",
            t!("settings.theme"),
            t!("settings.theme.desc"),
            select(s, p, "settings-theme", t!("settings.theme"), theme_options, theme, pick_theme, layer),
        ),
        setting(
            p,
            "zoom",
            t!("settings.zoom"),
            t!("settings.zoom.desc"),
            select(s, p, "settings-zoom", t!("settings.zoom"), zoom_options, &zoom_id(s.zoom()), pick_zoom, layer),
        ),
        setting(
            p,
            "reduce-motion",
            t!("settings.reduce_motion"),
            t!("settings.reduce_motion.desc"),
            segmented(p, "reduce-motion", &motions, s.settings.reduce_motion.name(), |s, id| {
                s.change_settings(|p| p.reduce_motion = ReduceMotion::parse(Some(id)))
            }),
        ),
        setting(
            p,
            "system-titlebar",
            t!("settings.system_titlebar"),
            &t!("settings.system_titlebar.desc", name = s.def.name()),
            switch(p, "system-titlebar", s.settings.system_titlebar, |s| s.change_settings(|p| p.system_titlebar = !p.system_titlebar)),
        ),
    ];
    let fonts = vec![
        setting(
            p,
            "ui-font",
            t!("settings.ui_font"),
            t!("settings.ui_font.desc"),
            text_field(p, "settings-ui-font", sleipnir_settings::DEFAULT_SANS, &st.ui_font, UI, |s| &mut super::state_mut(s).ui_font),
        ),
        setting(
            p,
            "code-font",
            t!("settings.code_font"),
            t!("settings.code_font.desc"),
            text_field(p, "settings-code-font", sleipnir_settings::DEFAULT_MONO, &st.code_font, CODE, |s| &mut super::state_mut(s).code_font),
        ),
    ];
    page(
        p,
        "settings-appearance",
        t!("settings.appearance"),
        &t!("settings.appearance.desc", name = s.def.name()),
        vec![section(p, "appearance-list", None, look), section(p, "fonts-list", Some(t!("settings.fonts")), fonts)],
    )
}

fn zoom_id(z: f32) -> String {
    format!("{:.0}", z * 100.0)
}

fn pick_theme(s: &mut App, id: &str, _: &mut Tx) {
    let theme = stored_theme(s, id);
    s.change_settings(|p| p.theme = theme);
}

/// What picking theme `id` stores: none for the app's default, so a change of the app's default
/// reaches the user; any other pick, the shell's default included, as it is.
pub(crate) fn stored_theme(s: &App, id: &str) -> Option<String> {
    (id != s.def.theme_default()).then(|| id.to_owned())
}

fn pick_zoom(s: &mut App, id: &str, _: &mut Tx) {
    if let Ok(pct) = id.parse::<f32>() {
        s.change_settings(|p| p.zoom = pct / 100.0);
    }
}

/// The app's name and version, as its `AppDef` gives them, and the license.
pub fn about(s: &App, p: &Pal) -> El {
    let version = format!("{} {}", t!("settings.about.version"), s.def.version);
    let rows = vec![
        col()
            .key("about-app")
            .py(16.0)
            .gap(4.0)
            .child(text(s.def.name()).font(UI_MED).color(p.text))
            .child(text(version).key("about-version").font(UI).color(p.muted).selectable(true)),
        col()
            .key("about-license")
            .py(16.0)
            .gap(4.0)
            .child(text(t!("settings.about.license")).font(UI_MED).color(p.text))
            .child(text(t!("settings.about.license.desc")).font(UI).color(p.muted).wrap()),
    ];
    page(p, "settings-about", t!("settings.about"), t!("settings.about.desc"), vec![section(p, "about-list", None, rows)])
}
