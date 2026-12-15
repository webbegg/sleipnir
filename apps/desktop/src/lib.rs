//! Sleipnir desktop: the shell ([`sleipnir_shell`]) with Sleipnir's window, scenes and built-in
//! plugins.

#![forbid(unsafe_code)]

use sleipnir_plugin::{Plugin, Tier};
use sleipnir_shell::{AppDef, Config, Scene, settings, shell};

/// Sleipnir.
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    scenes: SCENES,
    bundled,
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

/// The plugins built into Sleipnir.
pub fn bundled() -> Vec<Plugin> {
    let welcome = Plugin::from_files(
        Tier::Bundled,
        [("plugin.json", include_str!("../plugins/welcome/plugin.json")), ("init.js", include_str!("../plugins/welcome/init.js"))],
    );
    let windows = Plugin::from_files(
        Tier::Bundled,
        [("plugin.json", include_str!("../plugins/windows/plugin.json")), ("init.js", include_str!("../plugins/windows/init.js"))],
    );
    welcome.into_iter().chain(windows).collect()
}

/// Named starting states for `--snap out.png --scene NAME`.
pub const SCENES: &[Scene] = &[
    ("palette", |s| shell::palette::show(s)),
    ("palette-query", |s| {
        shell::palette::show(s);
        s.kernel.slots.get_mut(&shell::palette::PALETTE).query.replace_text("o");
    }),
    ("palette-recent", |s| {
        s.settings.recent_commands = vec!["zoom.in".into(), "sidebar.toggle".into()];
        shell::palette::show(s);
    }),
    ("palette-settings", |s| {
        shell::palette::show(s);
        s.kernel.slots.get_mut(&shell::palette::PALETTE).query.replace_text("zoom");
    }),
    ("key-sequence", |s| {
        s.settings.keybinds.insert("sidebar.toggle".into(), "mod+j mod+s".into());
        s.settings.keybinds.insert("zoom.in".into(), "mod+j mod+i".into());
        s.settings.keybinds.insert("zoom.out".into(), "mod+j o x".into());
        s.kernel.slots.get_mut(&shell::sequence::HELD).0 = vec![rune::Chord::parse("mod+j").unwrap_or_else(|e| panic!("{e}"))];
    }),
    ("palette-empty", |s| {
        shell::palette::show(s);
        s.kernel.slots.get_mut(&shell::palette::PALETTE).query.replace_text("qqq");
    }),
    ("toast", |s| {
        use shell::toast::{Kind, Notice, show};
        show(s, Notice::new("Settings saved").kind(Kind::Success));
        show(
            s,
            Notice::new("Shortcut taken")
                .body("“Open settings” already has these keys.")
                .kind(Kind::Warning)
                .action("Open settings", "settings.open"),
        );
        show(s, Notice::new("Could not save settings").body("Permission denied (os error 13)").kind(Kind::Error));
    }),
    ("key-sequence-toast", |s| {
        use shell::toast::{Kind, Notice, show};
        s.settings.keybinds.insert("sidebar.toggle".into(), "mod+j mod+s".into());
        s.settings.keybinds.insert("zoom.in".into(), "mod+j mod+i".into());
        show(s, Notice::new("Settings saved").kind(Kind::Success));
        s.kernel.slots.get_mut(&shell::sequence::HELD).0 = vec![rune::Chord::parse("mod+j").unwrap_or_else(|e| panic!("{e}"))];
    }),
    ("collapsed", |s| *s.sidebar_open = false),
    ("settings", |s| settings::open(s)),
    ("settings-appearance", |s| {
        settings::open(s);
        settings::show_page(s, settings::Page::Appearance);
    }),
    ("settings-theme", |s| {
        settings::open(s);
        settings::show_page(s, settings::Page::Appearance);
        settings::state_mut(s).select = Some("settings-theme");
    }),
    ("settings-shortcuts", |s| {
        settings::open(s);
        settings::show_page(s, settings::Page::Shortcuts);
        settings::state_mut(s).capture = settings::shortcuts::Capture::Recording { id: "zoom.in", prefix: Vec::new() };
    }),
    ("settings-notifications", |s| {
        settings::open(s);
        settings::show_page(s, settings::Page::Notifications);
        shell::toast::notify(s, "Plugin loaded", "Welcome 1.0.0 is running.");
        shell::toast::say(s, "Settings saved");
        s.settings.toast_spot = sleipnir_settings::Corner::TopRight;
    }),
    ("settings-plugins", |s| {
        settings::open(s);
        settings::show_page(s, settings::Page::Plugins);
    }),
    ("settings-plugin-page", |s| {
        settings::open(s);
        // Plugins start on the first poll; the page is shown once its plugin is running.
        settings::show_page(s, settings::Page::Plugin("welcome.settings"));
    }),
    ("settings-search", |s| {
        settings::open(s);
        settings::show_page(s, settings::Page::Appearance);
        let find = &mut settings::state_mut(s).find;
        find.query = rune::TextEdit::new("font".to_owned());
        find.query.focused = true;
    }),
    ("settings-about", |s| {
        settings::open(s);
        settings::show_page(s, settings::Page::About);
    }),
];
