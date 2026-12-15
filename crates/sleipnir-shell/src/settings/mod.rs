//! The settings screen: a full page in the main panel (`mod+,` toggles it, Escape leaves it),
//! a rail of pages, and rows whose controls change [`crate::App::settings`] live.
//!
//! A key-only overlay in the kernel's stack, so Escape closes whatever is on top first (the
//! command palette, an open select) and the screen after. The rail's search ([`search`]) finds
//! pages and rows; Escape clears it before it leaves.
//!
//! In a window whose layout is `"settings"` ([`fills_window`]), the app's only one or one beside
//! the main window ([`crate::windows`]), the screen is the window: open from the first frame,
//! and nothing (Escape, `mod+,`, a view) closes it.

mod apply;
mod notifications;
mod pages;
pub mod search;
pub mod shortcuts;
mod view;
pub mod widgets;

use rune::{Chord, KeyEvent, KeyPlatform, TextEdit, Tx};
use sleipnir_i18n::key;
use sleipnir_kernel::{CommandEntry, Feature, KernelBuilder, OverlayEntry, OverlayEvent, OverlayKind, OverlayRegistration, Slot};

use crate::App;
use crate::config::Layout;
use crate::tick::stage;

pub use apply::{Applied, color_scheme, dark, sync_theme};
pub use view::screen;

pub const ID: &str = "settings";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Appearance,
    Notifications,
    Shortcuts,
    Plugins,
    About,
    /// A page a plugin added: `<plugin>.<page>`.
    Plugin(&'static str),
    /// A page the app added ([`AppDef::settings_pages`](crate::AppDef::settings_pages)), by id.
    App(&'static str),
}

impl Page {
    pub const ALL: [Page; 6] = [Page::General, Page::Appearance, Page::Notifications, Page::Shortcuts, Page::Plugins, Page::About];

    pub fn id(self) -> &'static str {
        match self {
            Page::General => "general",
            Page::Appearance => "appearance",
            Page::Notifications => "notifications",
            Page::Shortcuts => "shortcuts",
            Page::Plugins => "plugins",
            Page::About => "about",
            Page::Plugin(id) | Page::App(id) => id,
        }
    }
}

/// `s`'s pages in the rail's order: the shell's, the app's own before About.
pub fn pages(s: &App) -> Vec<Page> {
    let (about, shells) = Page::ALL.split_last().unwrap_or((&Page::About, &[]));
    let apps = s.def.settings_pages.iter().map(|p| Page::App(p.id));
    shells.iter().copied().chain(apps).chain([*about]).collect()
}

/// The screen's window-local state; nothing here is saved.
#[derive(Default)]
pub struct Screen {
    pub open: bool,
    pub page: Page,
    /// The key of the select whose list is open.
    pub select: Option<&'static str>,
    pub ui_font: TextEdit,
    pub code_font: TextEdit,
    pub capture: shortcuts::Capture,
    pub find: search::Find,
}

pub static SCREEN: Slot<Screen> = Slot::new();

pub fn state(s: &App) -> &Screen {
    s.kernel.slots.get(&SCREEN)
}

pub fn state_mut(s: &mut App) -> &mut Screen {
    s.kernel.slots.get_mut(&SCREEN)
}

pub fn is_open(s: &App) -> bool {
    state(s).open
}

/// Whether the screen has a window of its own, which it alone fills and where it stays open: a
/// `"settings"` window, the app's only one or one beside the main window.
pub fn fills_window(s: &App) -> bool {
    s.def.config.get().windows.iter().any(|w| w.layout == Layout::Settings)
}

/// Opens the screen on General, its font fields filled from the settings. Already open, it only
/// fills the font fields again (as after the preferences load).
pub fn open(s: &mut App) {
    let (ui, code) = (s.settings.ui_font.clone(), s.settings.code_font.clone());
    if is_open(s) {
        let st = state_mut(s);
        st.ui_font = TextEdit::new(ui);
        st.code_font = TextEdit::new(code);
        return;
    }
    *state_mut(s) = Screen { open: true, ui_font: TextEdit::new(ui), code_font: TextEdit::new(code), ..Screen::default() };
    let entry = OverlayEntry::new(ID, OverlayKind::Inline).with_dismiss_on_escape(!fills_window(s));
    s.kernel.step_overlay(OverlayEvent::Push(entry));
}

/// Closes the screen; in the `"settings"` layout it stays.
pub fn close(s: &mut App) {
    if fills_window(s) {
        return;
    }
    let st = state_mut(s);
    st.open = false;
    st.select = None;
    st.capture = shortcuts::Capture::Idle;
    s.kernel.step_overlay(OverlayEvent::Close(ID));
}

/// Whether the screen is open in the window in front, where keys go: always for one window,
/// beside the main window only while the settings window is the one focused last.
pub fn here(s: &App) -> bool {
    is_open(s) && (s.def.config.get().settings_window().is_none() || *s.front == Layout::Settings)
}

/// The settings window lost the focus or closed: an open list and a shortcut recording end,
/// so keys pressed in the main window aren't taken for them.
pub fn leave_window(s: &mut App) {
    let st = state_mut(s);
    st.select = None;
    st.capture = shortcuts::Capture::Idle;
}

/// Brings the screen up: its window when it has one beside the main window, else opened over
/// the panel or kept as it is.
pub fn show(s: &mut App, tx: &mut Tx) {
    if s.def.config.get().settings_window().is_some() {
        crate::windows::open_settings(s, tx);
    } else if !is_open(s) {
        open(s);
    }
}

pub fn toggle(s: &mut App, tx: &mut Tx) {
    if s.def.config.get().settings_window().is_some() {
        crate::windows::open_settings(s, tx);
    } else if is_open(s) && !fills_window(s) {
        close(s);
        tx.blur();
    } else {
        open(s);
    }
}

/// The rail's pages in its order: [`pages`], then the ones plugins added.
pub fn rail_pages(s: &App) -> Vec<Page> {
    pages(s).into_iter().chain(s.plugins.pages().into_iter().map(|(id, _)| Page::Plugin(id))).collect()
}

/// The settings overlay's keys: a shortcut recording takes every key ([`shortcuts::key`]);
/// else `mod+1`…`mod+9` open the rail's n-th page while the screen has the keyboard
/// ([`here`]), before an app command on the same keys. One past the last page goes on. Escape
/// on a control a search result focused goes back to the results ([`search::back_to_results`]).
fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if shortcuts::key(s, ev, tx) {
        return true;
    }
    if !here(s) {
        return false;
    }
    // An overlay over the screen (the palette) has the keys.
    if s.kernel.overlays.top().is_some_and(|top| top.id != ID) {
        return false;
    }
    if search::back_to_results(s, ev, tx) {
        return true;
    }
    let Some(n) = crate::keymap::chord_of(ev).and_then(|c| page_number(&c)) else { return false };
    let Some(page) = rail_pages(s).into_iter().nth(n - 1) else { return false };
    tx.instant();
    show_page(s, page);
    true
}

/// 1 to 9 for `mod+1` to `mod+9`.
fn page_number(chord: &Chord) -> Option<usize> {
    static KEYS: std::sync::LazyLock<Vec<Chord>> = std::sync::LazyLock::new(|| (1..=9).filter_map(|n| format!("mod+{n}").parse().ok()).collect());
    KEYS.iter().position(|c| chord.same_keys(c, KeyPlatform::current())).map(|i| i + 1)
}

pub fn show_page(s: &mut App, page: Page) {
    let st = state_mut(s);
    st.page = page;
    st.select = None;
    st.capture = shortcuts::Capture::Idle;
    search::leave(s);
}

pub struct Settings;

impl Feature<App> for Settings {
    fn id(&self) -> &'static str {
        "settings"
    }

    fn register(&self, b: &mut KernelBuilder<App>) {
        b.register_slot(&SCREEN).register_overlay(
            OverlayRegistration::new(ID).with_key_in(crate::kernel::band::DIALOGS, key).with_dismiss(|s: &mut App, _: &mut Tx| close(s)),
        );
        b.schedule(stage::DERIVE, "settings.fonts", apply::fonts_from_fields);
        b.schedule(stage::REACT, "settings.apply", apply::apply);
        b.schedule(stage::REACT, "settings.search", search::poll);
        b.add_command(CommandEntry::from_key("settings.open", key!("command.settings.open"), 0, toggle).keybind("mod+comma, leader comma"));
        b.add_command(CommandEntry::from_key("settings.search", key!("command.settings.search"), 1, search::focus).keybind("mod+f").when(here));
    }
}

#[cfg(test)]
mod app_pages_tests;
#[cfg(test)]
mod default_theme_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod page_keys_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod shortcuts_tests;
#[cfg(test)]
mod tests;
