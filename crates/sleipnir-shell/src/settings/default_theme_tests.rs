//! An app's own default theme (`sleipnir.json`'s `defaultTheme`): applied while the person has
//! picked none, and stored as no choice when they pick it back.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sleipnir_ui::themes;

use crate::testing::*;
use crate::{App, AppDef, Config};

/// A test app whose config names `theme` as its default.
fn def_with_default(theme: &str) -> &'static AppDef {
    let text = format!(
        r#"{{"format": 1, "id": "quokka", "name": "Quokka", "defaultTheme": "{theme}", "windows": [{{"label": "main", "layout": "shell", "title": "Quokka", "width": 1280, "height": 800, "minWidth": 1050, "minHeight": 640}}]}}"#
    );
    let text: &'static str = Box::leak(text.into_boxed_str());
    Box::leak(Box::new(AppDef { config: Config::new(text), ..BASE }))
}

/// The theme listed `i`, which is not the shell's default.
fn other_theme() -> (usize, String) {
    let all = themes::all();
    all.iter().enumerate().skip(1).map(|(i, t)| (i, t.id.clone())).next().expect("a second theme")
}

#[test]
fn default_theme_of_the_app_is_applied_and_stored_as_none() {
    let (i, id) = other_theme();
    let def = def_with_default(&id);
    assert_eq!(def.default_theme(), id, "the config's default");
    assert_eq!(TEST_DEF.default_theme(), themes::DEFAULT, "without one, the shell's");

    let mut rt = runtime_with(App::new(def), true);
    rt.frame(0.0);
    assert_eq!(rt.state.settings.theme, None, "nothing is stored for a default");
    assert_eq!(themes::all()[themes::active()].id, id, "the app's default is the one applied");

    // Picking the shell's default stores it, as it is not this app's.
    press(&mut rt, rune::Key::Command(','), primary());
    click(&mut rt, "settings-nav-appearance");
    click(&mut rt, "settings-theme-trigger");
    click(&mut rt, "option0");
    assert_eq!(rt.state.settings.theme.as_deref(), Some(themes::DEFAULT));
    // Picking the app's default back stores no choice.
    click(&mut rt, "settings-theme-trigger");
    click(&mut rt, &format!("option{i}"));
    assert_eq!(rt.state.settings.theme, None);
    assert_eq!(themes::all()[themes::active()].id, id);
    themes::set_active(themes::DEFAULT);
}
