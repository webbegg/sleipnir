//! What an app mounts, from its `sleipnir.json`: [`Config`].
//!
//! Format 1, field names in camelCase:
//! `{"format": 1, "id": …, "name": …, "windows": [{"label", "layout", "title", "width",
//! "height", "minWidth"?, "minHeight"?, "create"?}], "tray"?: {"title"?, "tooltip"?,
//! "iconIsTemplate"?, "menu": […]}, "defaultTheme"?}`, a menu item's text a `"title"` or a `"titleKey"` of the
//! app's own catalog ([`Title`]). Unknown fields are refused.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use serde::Deserialize;

/// An app's `sleipnir.json`, built into the binary:
/// `Config::new(include_str!("../sleipnir.json"))`. Read it with [`Config::get`].
#[derive(Clone, Copy, Debug)]
pub struct Config(&'static str);

impl Config {
    pub const fn new(text: &'static str) -> Self {
        Self(text)
    }

    /// The config, parsed the first time it is read and kept for the process's life.
    ///
    /// # Panics
    ///
    /// When it isn't a config the shell can mount; the message starts `sleipnir.json:` and names
    /// the problem.
    pub fn get(self) -> &'static AppConfig {
        static PARSED: OnceLock<Mutex<HashMap<(usize, usize), &'static AppConfig>>> = OnceLock::new();
        let key = (self.0.as_ptr() as usize, self.0.len());
        let mut parsed = PARSED.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(config) = parsed.get(&key) {
            return config;
        }
        match parse(self.0) {
            Ok(config) => {
                let config: &'static AppConfig = Box::leak(Box::new(config));
                parsed.insert(key, config);
                config
            }
            Err(problem) => {
                drop(parsed);
                panic!("{problem}")
            }
        }
    }
}

/// `text` as a config, or why the shell can't mount it (`sleipnir.json: …`).
pub(crate) fn parse(text: &str) -> Result<AppConfig, String> {
    let config: AppConfig = serde_json::from_str(text).map_err(|e| format!("sleipnir.json: {e}"))?;
    config.check().map_err(|e| format!("sleipnir.json: {e}"))?;
    Ok(config)
}

/// A `sleipnir.json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppConfig {
    /// Always 1, for now.
    pub format: u32,
    /// Names the app's data folder (`<config>/<id>/`, `<id>-dev` in debug builds), its log lines
    /// and its threads: lowercase, no spaces.
    pub id: String,
    /// What the app is called wherever the shell names it (sidebar, About, messages).
    pub name: String,
    /// One, or a `"shell"` window and a `"settings"` one beside it: [`AppConfig::window`],
    /// [`AppConfig::settings_window`].
    pub windows: Vec<Window>,
    /// The menu-bar icon and its menu, if the app has one.
    pub tray: Option<Tray>,
    /// The theme the app opens in until the person picks one: a theme id (`"void"`), which a
    /// feature may register; the shell's default (OpenCode) when none. An id no theme has falls
    /// back to the shell's default, as a stale stored choice does.
    #[serde(default)]
    pub default_theme: Option<String>,
}

impl AppConfig {
    /// The app's main window: the `"shell"` one beside a settings window, else the only one.
    pub fn window(&self) -> &Window {
        self.windows.iter().find(|w| w.layout == Layout::Shell).unwrap_or(&self.windows[0])
    }

    /// The window the app's settings have of their own beside the main window; none with one
    /// window (a `"shell"` window shows them over its panel, a `"settings"` one is them).
    pub fn settings_window(&self) -> Option<&Window> {
        if self.windows.len() < 2 {
            return None;
        }
        self.windows.iter().find(|w| w.layout == Layout::Settings)
    }

    /// The problems no kernel is needed to see.
    fn check(&self) -> Result<(), String> {
        if self.format != 1 {
            return Err(format!("format {} isn't one this shell reads: use \"format\": 1", self.format));
        }
        if self.default_theme.as_deref().is_some_and(|t| t.trim().is_empty()) {
            return Err("\"defaultTheme\" is blank: name a theme, or leave it out for the shell's".into());
        }
        let n = self.windows.len();
        if n == 0 || n > 2 {
            return Err(format!("{n} windows: an app has one, or a \"shell\" window and a \"settings\" one"));
        }
        if self.windows.iter().any(|w| w.label.is_empty()) {
            return Err("a window has an empty label: give it one".into());
        }
        if let [a, b] = &self.windows[..] {
            if a.layout == b.layout {
                let layout = if a.layout == Layout::Shell { "shell" } else { "settings" };
                return Err(format!("two \"{layout}\" windows: two windows are a \"shell\" and a \"settings\" one"));
            }
            if a.label == b.label {
                return Err(format!("two windows labelled {:?}: give one another label", a.label));
            }
        }
        // The shell keys its main window `main`, whatever its label.
        if self.settings_window().is_some_and(|w| w.label == "main") {
            return Err("the settings window can't be labelled \"main\": that is the main window's key".into());
        }
        for w in &self.windows {
            // `settings.open` opens a settings window beside the main one.
            let opened_by_mod_comma = self.settings_window().is_some_and(|s| s.label == w.label);
            if !w.create && self.tray.is_none() && !opened_by_mod_comma {
                return Err(format!("window {:?} has \"create\": false and there is no \"tray\": nothing could ever open it", w.label));
            }
        }
        for item in self.tray.iter().flat_map(|t| &t.menu) {
            if let MenuItem::Open { title, window } = item
                && !self.windows.iter().any(|w| &w.label == window)
            {
                return Err(format!("tray menu item {title:?} opens {window:?}, but there is no window labelled {window:?}"));
            }
        }
        Ok(())
    }
}

/// A window: what it shows and its size, in points.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Window {
    /// Names it, for a tray item's `open` (and the headless tools' `--window`).
    pub label: String,
    pub layout: Layout,
    pub title: String,
    pub width: f32,
    pub height: f32,
    /// The smallest it may shrink to; each side left out is the window's own.
    pub min_width: Option<f32>,
    pub min_height: Option<f32>,
    /// Whether it opens at launch (it does unless `false`).
    #[serde(default = "yes")]
    pub create: bool,
}

impl Window {
    /// Its size at launch.
    pub fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    /// The smallest it may shrink to.
    pub fn min_size(&self) -> (f32, f32) {
        (self.min_width.unwrap_or(self.width), self.min_height.unwrap_or(self.height))
    }
}

/// What fills a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Sidebar, main panel, palette, and settings over the panel.
    Shell,
    /// The settings screen alone.
    Settings,
}

/// The menu-bar icon (its image is `AppDef::tray_icon`) and its menu.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tray {
    /// Text beside the icon; none if empty.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub tooltip: String,
    /// The icon is a template the system tints (macOS); true unless `false`.
    #[serde(default = "yes")]
    pub icon_is_template: bool,
    pub menu: Vec<MenuItem>,
}

/// A tray menu item: exactly one of `{"title", "open"}`, `{"title", "command"}`,
/// `{"separator": true}` or `{"title", "quit": true}`, where `"titleKey"` may stand for
/// `"title"`.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawItem")]
pub enum MenuItem {
    /// Opens and focuses the window labelled `window`.
    Open {
        title: Title,
        window: String,
    },
    /// Runs the shell's or the app's command `id`.
    Command {
        title: Title,
        id: String,
    },
    Separator,
    Quit {
        title: Title,
    },
}

/// A menu item's text: as written (`"title"`), or a key of the app's own catalog
/// (`"titleKey"`) that [`AppDef::tray_text`](crate::AppDef::tray_text) looks up in the current
/// language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    Text(String),
    Key(String),
}

impl Title {
    /// As the config has it: the text, or the key.
    pub fn as_written(&self) -> &str {
        match self {
            Self::Text(s) | Self::Key(s) => s,
        }
    }
}

/// A menu item as written, before it is known to be one shape.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawItem {
    title: Option<String>,
    #[serde(rename = "titleKey")]
    title_key: Option<String>,
    open: Option<String>,
    command: Option<String>,
    separator: Option<bool>,
    quit: Option<bool>,
}

impl TryFrom<RawItem> for MenuItem {
    type Error = String;

    fn try_from(raw: RawItem) -> Result<Self, String> {
        const SHAPES: &str = r#"a tray menu item is exactly one of {"title", "open"}, {"title", "command"}, {"separator": true} or {"title", "quit": true}, with "titleKey" instead of "title" for the app's own catalog"#;
        let title = match (raw.title, raw.title_key) {
            (Some(text), None) => Some(Title::Text(text)),
            (None, Some(key)) => Some(Title::Key(key)),
            (None, None) => None,
            (Some(_), Some(_)) => return Err(SHAPES.into()),
        };
        match (title, raw.open, raw.command, raw.separator, raw.quit) {
            (Some(title), Some(window), None, None, None) => Ok(Self::Open { title, window }),
            (Some(title), None, Some(id), None, None) => Ok(Self::Command { title, id }),
            (None, None, None, Some(true), None) => Ok(Self::Separator),
            (Some(title), None, None, None, Some(true)) => Ok(Self::Quit { title }),
            _ => Err(SHAPES.into()),
        }
    }
}

fn yes() -> bool {
    true
}
