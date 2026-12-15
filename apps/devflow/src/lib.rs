//! Devflow: a dev-session orchestrator on the Sleipnir shell. A ticket goes through research
//! and triage, a grill only when it lacks information, a spec and tickets, and then parallel
//! agents on an opencode server, tracked on a board.
//!
//! This is the app's table; the parts are modules:
//!
//! - [`state`]: [`STATE`], the settings in memory and the opencode connection the home shows;
//! - [`live`] (Unix): the live gate and the start of Devflow's own `opencode serve`, built on
//!   [`sidecar`] (its logic), [`client`] (its HTTP routes) and [`config`] (the settings file);
//! - [`session`]: role sessions, their run state from the server's events, and the session view;
//!   [`live_sessions`] (Unix) links them to the server;
//! - [`terminal`]: terminals on a session's folder or on opencode's own TUI, over the server's PTY
//!   routes (S12); [`live_terminals`] (Unix) opens and ends them on the server;
//! - [`flow`]: a flow's files in the target repo (`FLOW.md` and what lies next to it), and the
//!   triage decisions on them (S7);
//! - [`flows`]: the flows list, the new-flow form and the flow view, on the home;
//! - [`home`]: the main view; [`settings_page`]: Settings › Devflow;
//! - [`feature`]: the feature that registers all of it.
//!
//! Its own strings are `locales/app/en.json`, read with [`t!`].

#![forbid(unsafe_code)]

pub mod client;
pub mod config;
pub mod feature;
pub mod flow;
pub mod flows;
pub mod home;
#[cfg(unix)]
pub mod live;
#[cfg(unix)]
pub mod live_sessions;
#[cfg(unix)]
pub mod live_terminals;
pub mod session;
pub mod settings_page;
#[cfg(unix)]
pub mod sidecar;
pub mod state;
pub mod terminal;

use sleipnir_shell::settings::{self, Page};
use sleipnir_shell::{AppDef, Config, Scene, View, views};

pub use feature::Devflow;
pub use state::{Conn, Problem, STATE, State};

// --- strings ---

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub use rune_i18n::Key;

/// Devflow's translator.
pub static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&CATALOG);

/// The message for a key of Devflow's catalog, checked at compile time; with `name = value`
/// arguments for a message's `{{name}}` slots.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::I18N.text($crate::key!($key))
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::I18N.format($crate::key!($key), &[$((stringify!($name), &$value as &dyn ::core::fmt::Display)),+])
    };
}

/// A key of Devflow's catalog as a constant, checked at compile time.
#[macro_export]
macro_rules! key {
    ($key:literal) => {{
        const KEY: $crate::Key = $crate::Key::named($crate::KEYS, $key);
        KEY
    }};
}

/// The Language setting's choice for Devflow's catalog: that language if the catalog has it,
/// else its source language (English). Returns whether it changed.
pub fn set_locale(id: &str) -> bool {
    I18N.set_locale(I18N.find_locale(id).unwrap_or(0))
}

// --- the app ---

/// Devflow.
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    scenes: SCENES,
    bundled: Vec::new,
    features: &[&Devflow],
    views: &[
        View::new(home::VIEW, || t!("home.title"), home::home),
        View::new(session::view::VIEW, || t!("session.title"), session::view::session_view),
    ],
    settings_pages: &[sleipnir_shell::SettingsPage {
        id: home::SETTINGS_PAGE,
        title: || t!("settings.title"),
        rows: settings_page::ROWS,
        render: settings_page::settings_page,
    }],
    set_locale: Some(set_locale),
    tray_icon: None,
    tray_state: None,
    tray_text: None,
    default_theme: None,
    register_themes: None,
    shortcut_defaults: &[],
};

/// A fixed stderr tail for the "server stopped" scene.
const STOPPED_TAIL: &str = "error: Failed to start server. Is port 4096 in use?\nerror: listen EADDRINUSE: address already in use 127.0.0.1:4096";

/// A home with `conn`, as a scene starts it.
fn home_with(s: &mut sleipnir_shell::App, conn: Conn) {
    home::show(s, Some(conn));
}

/// Named starting states for `--snap out.png --scene NAME`. `start` and `home` show the fixture's
/// connected state; each of the others fixes the connection.
pub const SCENES: &[Scene] = &[
    ("home", |s| views::open(s, home::VIEW)),
    ("settings", |s| {
        settings::open(s);
        settings::show_page(s, Page::App(home::SETTINGS_PAGE));
    }),
    ("starting", |s| home_with(s, Conn::Starting)),
    ("state-no-binary", |s| home_with(s, Conn::Problem(Problem::NoBinary { looked_for: "opencode".into() }))),
    ("state-unsupported-version", |s| home_with(s, Conn::Problem(unsupported_version()))),
    ("state-missing-skills", |s| home_with(s, Conn::Problem(missing_skills()))),
    ("state-server-stopped", |s| home_with(s, Conn::Stopped { tail: STOPPED_TAIL.into() })),
    ("session", session::scenes::done),
    ("session-permission", session::scenes::permission),
    ("session-failed", session::scenes::failed),
    ("session-question", session::scenes::question),
    ("terminal", terminal::scenes::shell),
    ("flow-new", flows::scenes::new_flow),
    ("flow-route-approval", flows::scenes::route_approval),
    ("flow-tickets", flows::scenes::tickets),
    ("flow-spec", flows::scenes::spec),
    ("flow-board", flows::board_scene::board),
    ("flow-review", flows::review_scene::review),
];

fn unsupported_version() -> Problem {
    Problem::UnsupportedVersion { found: "2.3.0".into() }
}

fn missing_skills() -> Problem {
    Problem::MissingSkills { path: "/Users/ada/.marcsh/packs/webbegg/marcsh-matt/skills".into() }
}
