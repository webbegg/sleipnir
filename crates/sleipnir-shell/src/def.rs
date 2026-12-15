//! What an app built on the shell says about itself, once: [`AppDef`].

use rune::{Cx, El};
use sleipnir_kernel::Feature;
use sleipnir_plugin::Plugin;
use sleipnir_ui::palette::Pal;

use crate::config::{MenuItem, Title, Window};
use crate::{App, Config};

/// A named starting state for `--snap out.png --scene NAME`.
pub type Scene = (&'static str, fn(&mut App));

/// An app built on the shell: what it mounts (its `sleipnir.json`) and what it brings. Apps
/// declare one as a `pub static` and hand it to [`run`](crate::run).
pub struct AppDef {
    /// What the app mounts: its `sleipnir.json`, next to its `Cargo.toml`,
    /// `Config::new(include_str!("../sleipnir.json"))`. Its id, name and window are read through
    /// [`AppDef::id`], [`AppDef::name`] and [`AppDef::window`].
    pub config: Config,
    /// The app's version, shown in About.
    pub version: &'static str,
    /// Starting states for `--snap` (`--scene NAME`).
    pub scenes: &'static [Scene],
    /// The plugins built into the app, below the ones the user installs.
    pub bundled: fn() -> Vec<Plugin>,
    /// The app's own features (commands, slots, overlays, tick hooks), registered after the
    /// shell's, in this order.
    pub features: &'static [&'static (dyn Feature<App> + Sync)],
    /// The app's main views, listed in the sidebar in this order; the first is open at launch.
    /// None leaves the panel empty.
    pub views: &'static [View],
    /// The app's own Settings pages, in the rail after the shell's and before About.
    pub settings_pages: &'static [SettingsPage],
    /// Hands the app's own string catalog the language the Language setting chose (an id from
    /// the shell's catalog), each time it is applied; returns whether the app's language changed,
    /// so cached text redraws. A catalog without that language falls back to its source one.
    pub set_locale: Option<fn(&str) -> bool>,
    /// The menu-bar icon of the config's `tray`: a PNG (`include_bytes!`).
    pub tray_icon: Option<&'static [u8]>,
    /// What the app's state makes its tray show: a title, a tooltip, check marks
    /// ([`TrayState`](crate::tray::TrayState)). Called after each turn of the app, pointer moves
    /// included, so keep it to reading state (no I/O, no locks held long); `None` shows the
    /// config's tray as it is. Only with a `tray`, and checking only its menu's command items.
    pub tray_state: Option<fn(&App) -> crate::tray::TrayState>,
    /// The text of a tray menu item's `"titleKey"`, from the app's own catalog in its current
    /// language (placeholders filled), or `None` for a key it doesn't know. Needed by a `tray`
    /// with a `titleKey`, and knowing every one ([`AppDef::check`]). The tray reads it after each
    /// turn, so a language change ([`set_locale`](AppDef::set_locale)) reaches the menu.
    pub tray_text: Option<fn(&str) -> Option<String>>,
    /// The theme the app paints in while the user has picked none: a registered theme's id
    /// (the app's own registered by [`register_themes`](AppDef::register_themes)). Settings ›
    /// Appearance shows it as the one picked. `None` is the shell's
    /// [`themes::DEFAULT`](sleipnir_ui::themes::DEFAULT).
    pub default_theme: Option<&'static str>,
    /// Registers the app's own themes ([`themes::register`](sleipnir_ui::themes::register)),
    /// and may run more than once. [`AppDef::check`] calls it first (as do [`App::new`] and
    /// [`run`](crate::run), through it), so they exist in every path, an app's unit test included.
    pub register_themes: Option<fn()>,
    /// The keys this app ships for shell commands in place of the shell's: (command id, key spec
    /// as a command's `keybind` takes it, `"none"` for no keys). A user's own shortcut still
    /// wins. Empty keeps every shell default.
    pub shortcut_defaults: &'static [(&'static str, &'static str)],
}

/// A Settings page of the app. Draw its rows with [`settings::widgets`](crate::settings::widgets)
/// (`page`, `section`, `setting`, …): `setting(p, key, …)` keys a row `setting-<key>`, which is
/// what a search result for one of `rows` reveals. Sections plugins add go only on the shell's
/// own pages, not on these.
pub struct SettingsPage {
    /// Names the page (`settings-nav-<id>`); its rows' search and palette ids are
    /// `setting:<id>:<key>`.
    pub id: &'static str,
    pub title: fn() -> &'static str,
    /// The rows settings search and the palette find, by their title, description and keywords.
    pub rows: &'static [SearchRow],
    /// Draws it; open selects' lists go into the last argument.
    pub render: fn(&App, &Pal, &mut Vec<El>) -> El,
}

/// A row of an app's settings page, as search finds it.
pub struct SearchRow {
    /// The row's key: drawn as `setting(p, key, …)`.
    pub key: &'static str,
    pub title: fn() -> &'static str,
    pub description: fn() -> &'static str,
    /// More words that find it, space-separated.
    pub keywords: &'static str,
}

impl AppDef {
    /// The config's `id`: names the app's data folder (`<config>/<id>/`, `<id>-dev` in debug
    /// builds, under `$SLEIPNIR_DATA_DIR` when set: [`sleipnir_settings::app_dir`]), its log lines
    /// and its threads.
    ///
    /// # Panics
    ///
    /// When the config isn't one the shell can mount (`sleipnir.json: …`), as each accessor does.
    pub fn id(&self) -> &'static str {
        &self.config.get().id
    }

    /// The config's `name`: what the app is called wherever the shell names it (sidebar, About,
    /// messages).
    pub fn name(&self) -> &'static str {
        &self.config.get().name
    }

    /// The config's window: its layout, title and sizes.
    pub fn window(&self) -> &'static Window {
        self.config.get().window()
    }

    /// The theme the app paints in while the user has picked none:
    /// [`default_theme`](AppDef::default_theme), else the shell's.
    pub fn theme_default(&self) -> &'static str {
        self.default_theme.unwrap_or(sleipnir_ui::themes::DEFAULT)
    }

    /// The key spec this app ships for command `id`, when [`shortcut_defaults`](AppDef::shortcut_defaults)
    /// replaces the command's own.
    pub fn shortcut_default(&self, id: &str) -> Option<&'static str> {
        self.shortcut_defaults.iter().find(|(cmd, _)| *cmd == id).map(|(_, spec)| *spec)
    }

    /// Stops the app, with a message, when it can't be mounted: a config the shell can't read
    /// (`sleipnir.json: …`), a tray menu item running a command neither the shell nor the app
    /// registers, a `tray` without [`tray_icon`](AppDef::tray_icon) or the other way round, an
    /// icon that isn't a PNG the shell can decode, a [`tray_state`](AppDef::tray_state) without a
    /// `tray`, a `titleKey` [`tray_text`](AppDef::tray_text) doesn't look up, a tray menu without
    /// a `quit` item or with an item whose title is empty, and
    /// two views or two Settings pages (the shell's among them) sharing an id, whose rows, keys
    /// and search results would clash without a word. [`App::new`] runs it; an app's own test
    /// should too, so a broken one doesn't ship.
    ///
    /// # Panics
    ///
    /// On each of those.
    pub fn check(&self) {
        if let Some(register) = self.register_themes {
            register();
        }
        if let Some(id) = self.default_theme {
            assert!(
                sleipnir_ui::themes::all().iter().any(|t| t.id == id),
                "AppDef.default_theme {id:?} is no registered theme: register it in AppDef.register_themes"
            );
        }
        if !self.shortcut_defaults.is_empty() {
            // Plugin commands aren't known before plugins load, so an app can't rebind one here.
            let kernel = crate::kernel::build(self);
            for (id, spec) in self.shortcut_defaults {
                assert!(kernel.commands.get(id).is_some(), "AppDef.shortcut_defaults: {id:?} is no command of the shell or the app");
                assert!(crate::keymap::readable(spec), "AppDef.shortcut_defaults: {id:?} gets {spec:?}, which is no shortcut");
                if let Some(other) = crate::keymap::default_clash(self, &kernel, id, spec) {
                    panic!("AppDef.shortcut_defaults: {id:?} gets {spec:?}, which {other:?} already has");
                }
            }
        }
        let config = self.config.get();
        match (&config.tray, self.tray_icon) {
            (Some(_), None) => panic!("sleipnir.json: there is a \"tray\" but no icon for it: set AppDef.tray_icon"),
            (None, Some(_)) => panic!("sleipnir.json: AppDef.tray_icon is set but there is no \"tray\" to show it"),
            (Some(_), Some(png)) => {
                assert!(rune::image::png_rgba_bytes(png).is_some(), "sleipnir.json: AppDef.tray_icon isn't a PNG the shell can read");
            }
            (None, None) => {}
        }
        assert!(config.tray.is_some() || self.tray_state.is_none(), "sleipnir.json: AppDef.tray_state is set but there is no \"tray\" to show it");
        if let Some(tray) = &config.tray {
            // Plugin commands aren't known before plugins load, so a tray item can't name one.
            let kernel = crate::kernel::build(self);
            for (i, item) in tray.menu.iter().enumerate() {
                if let MenuItem::Open { title, .. } | MenuItem::Command { title, .. } | MenuItem::Quit { title } = item {
                    assert!(!title.as_written().trim().is_empty(), "sleipnir.json: tray menu item {i} has an empty title");
                }
                if let MenuItem::Command { title, id } = item
                    && kernel.commands.get(id).is_none()
                {
                    let title = title.as_written();
                    panic!("sleipnir.json: tray menu item {title:?} runs {id:?}, which is no command of the shell or the app");
                }
                if let MenuItem::Open { title: Title::Key(key), .. }
                | MenuItem::Command { title: Title::Key(key), .. }
                | MenuItem::Quit { title: Title::Key(key) } = item
                {
                    let Some(lookup) = self.tray_text else {
                        panic!("sleipnir.json: tray menu item titleKey {key:?} needs AppDef.tray_text to look it up");
                    };
                    let Some(text) = lookup(key) else {
                        panic!("sleipnir.json: tray menu item titleKey {key:?} is no key AppDef.tray_text knows");
                    };
                    assert!(!text.trim().is_empty(), "sleipnir.json: tray menu item titleKey {key:?} gives an empty title");
                }
            }
            // A tray app with its window closed is reached only from its tray: it must quit there.
            assert!(
                tray.menu.iter().any(|item| matches!(item, MenuItem::Quit { .. })),
                "sleipnir.json: the tray menu has no \"quit\" item: add {{\"title\": \"Quit\", \"quit\": true}}"
            );
        }
        let mut views = Vec::new();
        // The groups met so far, and the group of the view before.
        let (mut groups, mut before): (Vec<&'static ViewGroup>, Option<&str>) = (Vec::new(), None);
        for v in self.views {
            assert!(!views.contains(&v.id), "view id {:?} is taken: give {}'s view another", v.id, self.name());
            views.push(v.id);
            let group = v.group.map(|g| g.id);
            if let Some(g) = v.group {
                // Compared by what they show, not by address: a `const` group may be copied at
                // each use.
                if let Some(met) = groups.iter().find(|m| m.id == g.id) {
                    assert!((met.title)() == (g.title)(), "two view groups are named {:?}: give {}'s another id", g.id, self.name());
                }
                if before != group {
                    assert!(
                        !groups.iter().any(|m| m.id == g.id),
                        "view group {:?} is split: list {}'s views in it one after another",
                        g.id,
                        self.name()
                    );
                    assert!(!(g.title)().trim().is_empty(), "view group {:?} has no title", g.id);
                    groups.push(g);
                }
            }
            before = group;
        }
        let mut pages: Vec<&str> = crate::settings::Page::ALL.iter().map(|p| p.id()).collect();
        for p in self.settings_pages {
            assert!(!pages.contains(&p.id), "settings page id {:?} is taken: give {}'s page another", p.id, self.name());
            pages.push(p.id);
        }
    }
}

/// A main view of the app: what fills the panel while it is open (settings aside).
pub struct View {
    /// Names it for [`views::open`](crate::views::open) and keys its sidebar row
    /// (`sidebar-view-<id>`).
    pub id: &'static str,
    /// Its name in the sidebar.
    pub title: fn() -> &'static str,
    /// Draws it; open selects' lists go into the last argument, as settings pages do.
    pub render: fn(&App, &Pal, &mut Cx<App>, &mut Vec<El>) -> El,
    /// The group the sidebar lists it under, or `None` for no heading. A group's views come
    /// one after another in [`AppDef::views`] ([`AppDef::check`] says so when they don't).
    pub group: Option<&'static ViewGroup>,
}

impl View {
    /// View `id`, named `title` in the sidebar and drawn by `render`, in no group. Usable in a
    /// `const`/`static`: `View::new("home", || t!("home.title"), home).group(&WORK)`. Prefer it
    /// to a struct literal, which breaks when a field is added.
    pub const fn new(id: &'static str, title: fn() -> &'static str, render: fn(&App, &Pal, &mut Cx<App>, &mut Vec<El>) -> El) -> Self {
        Self { id, title, render, group: None }
    }

    /// In view group `group`.
    pub const fn group(mut self, group: &'static ViewGroup) -> Self {
        self.group = Some(group);
        self
    }
}

/// A heading the sidebar gathers views under, which folds them away: the views that name it
/// in [`View::group`]. Its sidebar section is keyed `sidebar-group-<id>`, its heading's button
/// `sidebar-group-<id>-toggle`. Folded or open is the window's, not saved; opening a view in a
/// folded group opens the group. Declare each group once: [`AppDef::check`] refuses two groups
/// with one id and different titles, and a group with an empty title.
pub struct ViewGroup {
    /// Names it in the sidebar's keys and in [`App::sidebar_folded`](crate::App::sidebar_folded).
    pub id: &'static str,
    /// Its heading in the sidebar.
    pub title: fn() -> &'static str,
}
