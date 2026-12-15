//! Flockr: a terminal on the Sleipnir shell, rebuilding
//! [ZenTerm](https://github.com/praxis-labs-io/zen-term)'s look and features (MIT; credited in
//! `NOTICE` as its code and design are ported).
//!
//! Phase 1, dogfood v0 (the plan is outside the repo, `tasks/flockr.md`):
//!
//! - one main view, [`terminal`], open at launch: the tab strip and the current tab's panes;
//! - one feature, [`Flockr`]: the tabs in a kernel slot ([`STATE`]), their keys ([`tabs`]),
//!   and the [pane host](host) a live run opens;
//! - the dogfood keys ([`keys`]: copy, paste, select all, clear) and its theme ([`theme`]);
//! - a settings page of its own, with the Option as Alt switch;
//! - the `split` and `settings` scenes, and headless tests in `tests/`.
//!
//! Each pane runs the user's login shell on a PTY in a live run; under tests, `check_scenes`
//! and `--snap` the host stays closed and every pane is a canned terminal ([`PROMPT`]).

#![forbid(unsafe_code)]

#[cfg(unix)]
pub mod host;
pub mod keys;
pub mod panes;
pub mod tabs;
pub mod theme;
mod view;

use rune::{El, Tx};
use sleipnir_kernel::{CommandEntry, CommandTitle, Feature, KernelBuilder, Slot};
use sleipnir_shell::settings::{self, Page, widgets};
use sleipnir_shell::tick::stage;
use sleipnir_shell::{App, AppDef, Config, Scene, SearchRow, SettingsPage, View, views};
use sleipnir_terminal::{Pane, Terminal};
use sleipnir_ui::palette::Pal;

use panes::{Axis, Dir};
pub use tabs::{Tab, Term};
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
    default_theme: Some(theme::ID),
    register_themes: Some(theme::register),
    // ⌘K clears the terminal (T6), so the palette keeps only ⌘⇧P and the leader's P.
    shortcut_defaults: &[("palette.open", "mod+shift+p, leader p")],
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
    s.kernel.slots.get_mut(&STATE).split_focused(Axis::Row, None);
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

/// Flockr's state, kept in a kernel slot its feature registers.
pub struct State {
    pub tabs: Vec<Tab>,
    /// The tab on screen, an index into `tabs`; with no tab (the last one closed the window)
    /// the view is empty until the window shows again.
    pub current: usize,
    /// The Option key is Alt (Meta) for the program, on every pane ([`set_option_as_alt`]);
    /// held, not persisted, for now.
    pub option_as_alt: bool,
    /// Where live panes run. Closed until the first tick of a live run opens it
    /// ([`tabs::ingest`]), so nothing spawns under tests, `check_scenes` or `--snap`.
    #[cfg(unix)]
    pub host: host::Host,
    /// What every login shell's environment gets (the zsh integration), set when the host opens.
    #[cfg(unix)]
    pub shell_env: Vec<(String, String)>,
    /// The window's waker, from the setup hook: the live terminals' workers wake the app.
    pub waker: Option<rune::Waker>,
    /// The next pane's and the next tab's ids.
    pub next_pane: panes::PaneId,
    pub next_tab: u32,
    /// What the view's handlers get for a pane that is gone (a key racing a close).
    pub spare: Pane,
    /// The close hook ended every terminal (the main window closing, or a quit): no pane
    /// opens until a tick sees the window closed and forgets the tabs ([`tabs::ingest`]).
    pub ended: bool,
}

impl Default for State {
    fn default() -> Self {
        let mut st = State {
            tabs: Vec::new(),
            current: 0,
            option_as_alt: true,
            #[cfg(unix)]
            host: host::Host::default(),
            #[cfg(unix)]
            shell_env: Vec::new(),
            waker: None,
            next_pane: 0,
            next_tab: 0,
            spare: Pane::new(Terminal::canned(b"", 80, 24)),
            ended: false,
        };
        let tab = st.make_tab();
        st.tabs.push(tab);
        st
    }
}

pub static STATE: Slot<State> = Slot::new();

/// A command over the app's state, keyed `mod+…`, in the palette's View section.
fn command(id: &'static str, title: fn() -> &'static str, order: u16, keys: &'static str, run: fn(&mut App, &mut Tx)) -> CommandEntry<App> {
    CommandEntry::new(id, CommandTitle::Fn(title), order, run).keybind(keys).section("view")
}

/// Flockr's feature: its state and its commands.
pub struct Flockr;

impl Feature<App> for Flockr {
    fn id(&self) -> &'static str {
        "flockr"
    }

    fn register(&self, b: &mut KernelBuilder<App>) {
        b.register_slot(&STATE);
        let commands = [
            command("flockr.new_tab", || t!("command.new_tab"), 30, "mod+t", tabs::new_tab),
            command("flockr.split_right", || t!("command.split_right"), 31, "mod+d", |s, tx| tabs::split(s, Axis::Row, tx)),
            command("flockr.split_down", || t!("command.split_down"), 32, "mod+shift+d", |s, tx| tabs::split(s, Axis::Column, tx)),
            command("flockr.close_pane", || t!("command.close_pane"), 33, "mod+w", tabs::close_pane),
            command("flockr.next_tab", || t!("command.next_tab"), 34, "mod+]", |s, tx| tabs::step_tab(s, 1, tx)),
            command("flockr.previous_tab", || t!("command.previous_tab"), 35, "mod+[", |s, tx| tabs::step_tab(s, -1, tx)),
            command("flockr.focus_left", || t!("command.focus_left"), 36, "mod+alt+left", |s, tx| tabs::focus_dir(s, Dir::Left, tx)),
            command("flockr.focus_right", || t!("command.focus_right"), 37, "mod+alt+right", |s, tx| tabs::focus_dir(s, Dir::Right, tx)),
            command("flockr.focus_up", || t!("command.focus_up"), 38, "mod+alt+up", |s, tx| tabs::focus_dir(s, Dir::Up, tx)),
            command("flockr.focus_down", || t!("command.focus_down"), 39, "mod+alt+down", |s, tx| tabs::focus_dir(s, Dir::Down, tx)),
            command("flockr.resize_left", || t!("command.resize_left"), 40, "mod+ctrl+left", |s, _| tabs::resize(s, Dir::Left)),
            command("flockr.resize_right", || t!("command.resize_right"), 41, "mod+ctrl+right", |s, _| tabs::resize(s, Dir::Right)),
            command("flockr.resize_up", || t!("command.resize_up"), 42, "mod+ctrl+up", |s, _| tabs::resize(s, Dir::Up)),
            command("flockr.resize_down", || t!("command.resize_down"), 43, "mod+ctrl+down", |s, _| tabs::resize(s, Dir::Down)),
            command("flockr.copy", || t!("command.copy"), 20, "mod+c", keys::copy),
            command("flockr.paste", || t!("command.paste"), 21, "mod+v", keys::paste),
            command("flockr.select_all", || t!("command.select_all"), 22, "mod+a", keys::select_all),
            command("flockr.clear", || t!("command.clear"), 23, "mod+k", keys::clear),
        ];
        for entry in commands {
            b.add_command(entry);
        }
        // ⌘1–⌘8 show that tab, ⌘9 the last; one hidden command each.
        macro_rules! select_tab {
            ($($n:literal => $id:literal, $keys:literal;)*) => {$(
                b.add_command(command($id, || t!("command.select_tab"), 50 + $n, $keys, |s, tx| tabs::select_tab(s, $n, tx)).hidden());
            )*};
        }
        select_tab! {
            0 => "flockr.tab_1", "mod+1"; 1 => "flockr.tab_2", "mod+2"; 2 => "flockr.tab_3", "mod+3";
            3 => "flockr.tab_4", "mod+4"; 4 => "flockr.tab_5", "mod+5"; 5 => "flockr.tab_6", "mod+6";
            6 => "flockr.tab_7", "mod+7"; 7 => "flockr.tab_8", "mod+8"; 8 => "flockr.tab_last", "mod+9";
        }
        b.schedule(stage::INGEST, "flockr.ingest", |s: &mut App, _: f64, tx: &mut Tx| tabs::ingest(s, tx));
        b.schedule(stage::DERIVE, "flockr.focus", |s: &mut App, _: f64, _: &mut Tx| tabs::follow_focus(s));
        b.add_setup("flockr.waker", |s: &mut App, waker| s.kernel.slots.get_mut(&STATE).waker = Some(waker));
        // Closing the main window or quitting ends every terminal's group, at most 3 s, and
        // forgets the tabs; a second run, with nothing left, returns at once.
        b.add_close("flockr.host", |s: &mut App| s.kernel.slots.get_mut(&STATE).end_all());
    }
}

/// Turns Option as Alt on or off, for every pane now and each one opened after.
pub fn set_option_as_alt(s: &mut App, on: bool) {
    let st = s.kernel.slots.get_mut(&STATE);
    st.option_as_alt = on;
    for term in st.tabs.iter_mut().flat_map(|tab| tab.terms.values_mut()) {
        term.pane.set_option_as_meta(on);
    }
}

/// Settings › Flockr: the Option as Alt switch, drawn with the shell's row builders so search
/// can reveal it.
pub fn settings_page(s: &App, p: &Pal, _: &mut Vec<El>) -> El {
    let on = s.kernel.slots.get(&STATE).option_as_alt;
    let flip = widgets::switch(p, "flockr-option-as-alt", on, |s| {
        let on = s.kernel.slots.get(&STATE).option_as_alt;
        set_option_as_alt(s, !on);
    });
    let row = widgets::setting(p, "flockr-option-as-alt", t!("settings.option_as_alt"), t!("settings.option_as_alt.desc"), flip);
    widgets::page(p, "settings-flockr", t!("settings.title"), t!("settings.desc"), vec![widgets::section(p, "flockr-main", None, vec![row])])
}
