//! `sleipnir.json`: what it says, its defaults, and the configs the shell can't mount.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::config::{Config, Layout, MenuItem, Title, parse};

/// `windows` and `tray` as given, in an otherwise complete config.
fn with(windows: &str, tray: &str) -> String {
    let tray = if tray.is_empty() { String::new() } else { format!(r#", "tray": {tray}"#) };
    format!(r#"{{"format": 1, "id": "quokka", "name": "Quokka", "windows": {windows}{tray}}}"#)
}

const MAIN: &str = r#"[{"label": "main", "layout": "shell", "title": "Quokka", "width": 1280, "height": 800}]"#;

/// Why `text` can't be mounted.
fn problem(text: &str) -> String {
    let problem = parse(text).expect_err("a config the shell can't mount");
    assert!(problem.starts_with("sleipnir.json: "), "{problem}");
    problem
}

/// A tray with one menu item, beside [`MAIN`].
fn item(item: &str) -> String {
    problem(&with(MAIN, &format!(r#"{{"menu": [{item}]}}"#)))
}

#[test]
fn a_full_config_reads_as_written() {
    let text = with(
        r#"[{"label": "prefs", "layout": "settings", "title": "Prefs", "width": 600, "height": 400, "minWidth": 500, "minHeight": 300, "create": false}]"#,
        r#"{"title": "Q", "tooltip": "Quokka", "iconIsTemplate": false, "menu": [
            {"title": "Settings…", "open": "prefs"},
            {"title": "Hop", "command": "hop.hop"},
            {"separator": true},
            {"title": "Quit", "quit": true}
        ]}"#,
    );
    let c = parse(&text).unwrap();
    assert_eq!((c.format, c.id.as_str(), c.name.as_str()), (1, "quokka", "Quokka"));
    let w = c.window();
    assert_eq!((w.label.as_str(), w.layout, w.title.as_str(), w.create), ("prefs", Layout::Settings, "Prefs", false));
    assert_eq!((w.size(), w.min_size()), ((600.0, 400.0), (500.0, 300.0)));
    let tray = c.tray.as_ref().unwrap();
    assert_eq!((tray.title.as_str(), tray.tooltip.as_str(), tray.icon_is_template), ("Q", "Quokka", false));
    assert_eq!(
        tray.menu,
        [
            MenuItem::Open { title: Title::Text("Settings…".into()), window: "prefs".into() },
            MenuItem::Command { title: Title::Text("Hop".into()), id: "hop.hop".into() },
            MenuItem::Separator,
            MenuItem::Quit { title: Title::Text("Quit".into()) },
        ]
    );
}

#[test]
fn left_out_fields_take_their_defaults() {
    let c = parse(&with(MAIN, r#"{"menu": []}"#)).unwrap();
    let w = c.window();
    assert!(w.create, "the window opens at launch");
    assert_eq!(w.min_size(), w.size(), "no minimum: the window's own size");
    let tray = c.tray.as_ref().unwrap();
    assert_eq!((tray.title.as_str(), tray.tooltip.as_str(), tray.icon_is_template), ("", "", true));
    assert!(parse(&with(MAIN, "")).unwrap().tray.is_none());
}

#[test]
fn one_minimum_side_defaults_alone() {
    let c = parse(&with(r#"[{"label": "main", "layout": "shell", "title": "Q", "width": 900, "height": 700, "minWidth": 800}]"#, "")).unwrap();
    assert_eq!(c.window().min_size(), (800.0, 700.0));
}

#[test]
fn text_that_isnt_json_is_refused() {
    assert!(problem("{\"format\": 1,").contains("EOF"), "names the problem");
}

#[test]
fn an_unknown_field_is_refused() {
    assert!(problem(&with(MAIN, "").replace(r#""id""#, r#""colour": "red", "id""#)).contains("unknown field `colour`"));
    let w = r#"[{"label": "main", "layout": "shell", "title": "Q", "width": 1, "height": 1, "resizable": true}]"#;
    assert!(problem(&with(w, "")).contains("unknown field `resizable`"));
    let p = problem(&with(MAIN, r#"{"menu": [], "icon": "x.png"}"#));
    assert!(p.contains("unknown field `icon`"), "{p}");
    let p = item(r#"{"title": "Quit", "quit": true, "accelerator": "Q"}"#);
    assert!(p.contains("unknown field `accelerator`"), "{p}");
}

#[test]
fn only_format_1_is_read() {
    let p = problem(&with(MAIN, "").replace(r#""format": 1"#, r#""format": 2"#));
    assert!(p.contains("format 2"), "{p}");
}

/// The main window and, beside it, its settings in a window of their own.
const TWO: &str = r#"[{"label": "prefs", "layout": "settings", "title": "Prefs", "width": 700, "height": 500, "create": false},
    {"label": "main", "layout": "shell", "title": "Quokka", "width": 1280, "height": 800}]"#;

#[test]
fn a_shell_window_can_have_its_settings_in_a_window_beside_it() {
    let c = parse(&with(TWO, "")).unwrap();
    assert_eq!(c.window().label, "main", "the main window is the shell one, wherever it is listed");
    let prefs = c.settings_window().expect("a settings window");
    assert_eq!((prefs.label.as_str(), prefs.title.as_str(), prefs.create), ("prefs", "Prefs", false));
    assert!(parse(&with(MAIN, "")).unwrap().settings_window().is_none(), "one window: settings go over its panel");
    let alone = MAIN.replace(r#""shell""#, r#""settings""#);
    assert!(parse(&with(&alone, "")).unwrap().settings_window().is_none(), "a lone settings window is the main one");
}

#[test]
fn an_app_has_one_window_or_a_shell_and_a_settings_window() {
    assert!(problem(&with("[]", "")).contains("0 windows"));
    let shells = MAIN.replace(']', &format!(", {}", MAIN[1..].replace(r#""main""#, r#""other""#)));
    let p = problem(&with(&shells, ""));
    assert!(p.contains(r#"two "shell" windows"#), "{p}");
    let three = TWO.replace(']', &format!(", {}", MAIN[1..].replace(r#""main""#, r#""third""#)));
    assert!(problem(&with(&three, "")).contains("3 windows"));
}

#[test]
fn a_label_is_never_empty_and_main_is_the_main_windows() {
    let p = problem(&with(&MAIN.replace(r#""label": "main""#, r#""label": """#), ""));
    assert!(p.contains("empty label"), "{p}");
    // The shell keys its main window `main` whatever its label: a settings window can't take it.
    let swapped = TWO.replace(r#""label": "main""#, r#""label": "app""#).replace(r#""label": "prefs""#, r#""label": "main""#);
    let p = problem(&with(&swapped, ""));
    assert!(p.contains(r#"the settings window can't be labelled "main""#), "{p}");
}

#[test]
fn two_windows_cant_share_a_label() {
    let p = problem(&with(&TWO.replace(r#""prefs""#, r#""main""#), ""));
    assert!(p.contains(r#"two windows labelled "main""#), "{p}");
}

#[test]
fn a_settings_window_beside_the_main_one_waits_for_mod_comma_without_a_tray() {
    assert!(parse(&with(TWO, "")).is_ok(), "settings.open opens it");
    let hidden_main = TWO.replace(r#""height": 800"#, r#""height": 800, "create": false"#);
    let p = problem(&with(&hidden_main, ""));
    assert!(p.contains(r#"window "main" has "create": false"#), "{p}");
}

#[test]
fn an_unknown_layout_is_refused() {
    let p = problem(&with(&MAIN.replace(r#""shell""#, r#""tabs""#), ""));
    assert!(p.contains("unknown variant `tabs`"), "{p}");
}

#[test]
fn a_window_nothing_could_open_is_refused() {
    let hidden = MAIN.replace(r#""height": 800"#, r#""height": 800, "create": false"#);
    let p = problem(&with(&hidden, ""));
    assert!(p.contains(r#""create": false"#) && p.contains("nothing could ever open it"), "{p}");
    assert!(parse(&with(&hidden, r#"{"menu": [{"title": "Open", "open": "main"}]}"#)).is_ok(), "the tray opens it");
}

#[test]
fn a_tray_item_opens_only_a_window_the_config_has() {
    let p = item(r#"{"title": "Settings…", "open": "prefs"}"#);
    assert!(p.contains(r#""prefs""#) && p.contains("no window"), "{p}");
}

#[test]
fn a_tray_item_is_exactly_one_shape() {
    for shape in [
        r#"{"title": "Both", "open": "main", "command": "hop.hop"}"#,
        r#"{"title": "Neither"}"#,
        r#"{"title": "Quit", "quit": false}"#,
        r#"{"separator": false}"#,
        r#"{"title": "Line", "separator": true}"#,
        r#"{"open": "main"}"#,
    ] {
        let p = item(shape);
        assert!(p.contains("a tray menu item is exactly one of"), "{shape}: {p}");
    }
}

#[test]
fn a_config_is_parsed_once() {
    static TEXT: &str = r#"{"format": 1, "id": "once", "name": "Once", "windows": [{"label": "main", "layout": "shell", "title": "Once", "width": 10, "height": 10}]}"#;
    let config = Config::new(TEXT);
    assert!(std::ptr::eq(config.get(), config.get()));
    assert_eq!(config.get().id, "once");
}

#[test]
#[should_panic(expected = "sleipnir.json: 0 windows: an app has one, or a \"shell\" window and a \"settings\" one")]
fn reading_a_config_the_shell_cant_mount_stops_the_app() {
    Config::new(r#"{"format": 1, "id": "q", "name": "Q", "windows": []}"#).get();
}

#[test]
fn default_theme_is_read_from_the_config_and_optional() {
    let plain = parse(&with(MAIN, "")).unwrap();
    assert_eq!(plain.default_theme, None);
    let text = format!(r#"{{"format": 1, "id": "q", "name": "Q", "defaultTheme": "void", "windows": {MAIN}}}"#);
    assert_eq!(parse(&text).unwrap().default_theme.as_deref(), Some("void"));
    let empty = format!(r#"{{"format": 1, "id": "q", "name": "Q", "defaultTheme": " ", "windows": {MAIN}}}"#);
    assert!(problem(&empty).contains("defaultTheme"), "a blank default is refused");
}
