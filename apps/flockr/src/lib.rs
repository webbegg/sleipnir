//! Flockr: a terminal on the Sleipnir shell, rebuilding
//! [ZenTerm](https://github.com/praxis-labs-io/zen-term)'s look and features (MIT; credited in
//! `NOTICE` as its code and design are ported).
//!
//! Phase 1, dogfood v0 (the plan is outside the repo, `tasks/flockr.md`):
//!
//! - one main view, [`terminal`], open at launch: the current tab's panes side by side;
//! - one feature, [`Flockr`]: the tabs in a kernel slot ([`STATE`]) and the New Tab command;
//! - a settings page of its own, with the Option as Alt switch;
//! - the `split` and `settings` scenes, and headless tests in `tests/`.
//!
//! Every pane is a canned terminal for now: the local pane host (live shells on a PTY) comes
//! next, behind a gate that keeps tests, scenes and `--snap` from starting a process.

#![forbid(unsafe_code)]

#[cfg(unix)]
pub mod host;
mod view;

use rune::El;
use sleipnir_kernel::{CommandEntry, CommandTitle, Feature, KernelBuilder, Slot};
use sleipnir_shell::settings::{self, Page, widgets};
use sleipnir_shell::{App, AppDef, Config, Scene, SearchRow, SettingsPage, View, views};
use sleipnir_terminal::{Pane, Terminal};
use sleipnir_ui::palette::Pal;

pub use view::terminal;

// --- strings ---

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub use rune_i18n::Key;

/// Flockr's translator.
pub static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&CATALOG);

/// The message for a key of Flockr's catalog, checked at compile time.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::I18N.text($crate::key!($key))
    };
}

/// A key of Flockr's catalog as a constant, checked at compile time.
#[macro_export]
macro_rules! key {
    ($key:literal) => {{
        const KEY: $crate::Key = $crate::Key::named($crate::KEYS, $key);
        KEY
    }};
}

/// The Language setting's choice for Flockr's catalog: that language if the catalog has it,
/// else English. Returns whether it changed.
pub fn set_locale(id: &str) -> bool {
    I18N.set_locale(I18N.find_locale(id).unwrap_or(0))
}

// --- the app ---

/// Flockr.
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    scenes: SCENES,
    bundled: Vec::new,
    features: &[&Flockr],
    views: &[View::new("terminal", || t!("terminal.title"), terminal)],
    settings_pages: &[SettingsPage {
        id: "flockr",
        title: || t!("settings.title"),
        rows: &[SearchRow {
            key: "flockr-option-as-alt",
            title: || t!("settings.option_as_alt"),
            description: || t!("settings.option_as_alt.desc"),
            keywords: "meta alt option escape keyboard",
        }],
        render: settings_page,
    }],
    set_locale: Some(set_locale),
    tray_icon: None,
    tray_state: None,
    tray_text: None,
};

/// Named starting states for `--snap out.png --scene NAME`. The start (one tab, one pane) is
/// the launch itself.
pub const SCENES: &[Scene] = &[
    ("split", split_scene),
    ("settings", |s| {
        settings::open(s);
        settings::show_page(s, Page::App("flockr"));
    }),
];

/// One tab, two panes side by side, the right one focused.
fn split_scene(s: &mut App) {
    views::open(s, "terminal");
    let st = s.kernel.slots.get_mut(&STATE);
    let tab = &mut st.tabs[st.current];
    tab.panes.push(canned_pane());
    tab.focus = 1;
    for (i, pane) in tab.panes.iter_mut().enumerate() {
        pane.set_focused(i == 1);
    }
}

/// What a canned pane shows: a login line and a prompt after `ls`, in colour.
pub const PROMPT: &str = concat!(
    "Last login: Mon Dec 14 09:41:07 on ttys001\r\n",
    "\x1b[1;34m~/projects/flockr\x1b[0m on \x1b[1;35mmain\x1b[0m\r\n",
    "\x1b[32m$\x1b[0m ls\r\n",
    "Cargo.toml  README.md  \x1b[1;34msrc\x1b[0m  \x1b[1;34mtests\x1b[0m\r\n",
    "\r\n",
    "\x1b[1;34m~/projects/flockr\x1b[0m on \x1b[1;35mmain\x1b[0m\r\n",
    "\x1b[32m$\x1b[0m ",
);

/// A terminal with no process: [`PROMPT`], parsed at once.
pub fn canned_pane() -> Pane {
    Pane::new(Terminal::canned(PROMPT.as_bytes(), 80, 24))
}

/// A tab: its panes, side by side for now, and the one with the keyboard.
pub struct Tab {
    pub panes: Vec<Pane>,
    pub focus: usize,
}

impl Tab {
    fn new() -> Tab {
        let mut pane = canned_pane();
        pane.set_focused(true);
        Tab { panes: vec![pane], focus: 0 }
    }
}

/// Flockr's state, kept in a kernel slot its feature registers.
pub struct State {
    pub tabs: Vec<Tab>,
    /// The tab on screen, an index into `tabs`.
    pub current: usize,
    /// The Option key is Alt for the program (applied to keys in a later task; held, not
    /// persisted, for now).
    pub option_as_alt: bool,
    /// Where live panes run. Closed until the app opens it in a live run (panes, next task),
    /// so nothing spawns under tests, `check_scenes` or `--snap`.
    #[cfg(unix)]
    pub host: host::Host,
}

impl Default for State {
    fn default() -> Self {
        State {
            tabs: vec![Tab::new()],
            current: 0,
            option_as_alt: true,
            #[cfg(unix)]
            host: host::Host::default(),
        }
    }
}

pub static STATE: Slot<State> = Slot::new();

/// Opens a tab after the others and shows it.
pub fn new_tab(s: &mut App) {
    let st = s.kernel.slots.get_mut(&STATE);
    st.tabs.push(Tab::new());
    st.current = st.tabs.len() - 1;
    views::open(s, "terminal");
}

/// Flockr's feature: its state and its commands.
pub struct Flockr;

impl Feature<App> for Flockr {
    fn id(&self) -> &'static str {
        "flockr"
    }

    fn register(&self, b: &mut KernelBuilder<App>) {
        b.register_slot(&STATE);
        b.add_command(
            CommandEntry::new("flockr.new_tab", CommandTitle::Fn(|| t!("command.new_tab")), 30, |s: &mut App, _| new_tab(s))
                .keybind("mod+t")
                .section("view"),
        );
        // Closing the main window or quitting ends every terminal's group, at most 3 s; a
        // second run, with nothing left, returns at once.
        #[cfg(unix)]
        b.add_close("flockr.host", |s: &mut App| s.kernel.slots.get_mut(&STATE).host.close_all());
    }
}

/// Settings › Flockr: the Option as Alt switch, drawn with the shell's row builders so search
/// can reveal it.
pub fn settings_page(s: &App, p: &Pal, _: &mut Vec<El>) -> El {
    let on = s.kernel.slots.get(&STATE).option_as_alt;
    let flip = widgets::switch(p, "flockr-option-as-alt", on, |s| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.option_as_alt = !st.option_as_alt;
    });
    let row = widgets::setting(p, "flockr-option-as-alt", t!("settings.option_as_alt"), t!("settings.option_as_alt.desc"), flip);
    widgets::page(p, "settings-flockr", t!("settings.title"), t!("settings.desc"), vec![widgets::section(p, "flockr-main", None, vec![row])])
}
