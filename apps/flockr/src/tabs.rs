//! Tabs and their panes: each tab a [`Tree`] of terminals, the keys that split, close, move the
//! focus and move a divider, and the INGEST system that takes titles and exits in.
//!
//! A new terminal runs the user's login shell on the [host](crate::host) once a live run opened
//! it; until then (tests, `check_scenes`, `--snap`) every pane is a canned one ([`PROMPT`]).
//! A pane closes when the host says its program exited, not when its output ends (a background
//! job can hold the PTY open); the last pane closes its tab, and the last tab the main window.

use std::collections::BTreeMap;
use std::path::PathBuf;

use rune::Tx;
use sleipnir_shell::{App, views};
use sleipnir_terminal::{Pane, TermEvent, Terminal};

use crate::panes::{Axis, Closed, Dir, PaneId, Tree};
use crate::{PROMPT, STATE, State};

/// How far one resize key moves a divider, as a share of its split.
pub const RESIZE_STEP: f32 = 0.05;
/// The size a terminal starts at, until its view fits it.
const START: (u16, u16) = (80, 24);

/// A pane's terminal, and what the app knows of it.
pub struct Term {
    pub pane: Pane,
    /// Its terminal on the host; none for a canned one.
    #[cfg(unix)]
    pub addr: Option<crate::host::TerminalAddress>,
    /// The program's title (OSC 0/2), once it set one.
    pub title: Option<String>,
    /// The shell's folder (OSC 7), once it reported one: where a pane split from it starts.
    pub cwd: Option<PathBuf>,
    /// The folder it was started in; none for `$HOME`.
    pub started_in: Option<PathBuf>,
}

impl Term {
    /// A terminal with no process, showing `bytes`.
    pub fn canned(bytes: &[u8]) -> Term {
        Term {
            pane: Pane::new(Terminal::canned(bytes, START.0, START.1)),
            #[cfg(unix)]
            addr: None,
            title: None,
            cwd: None,
            started_in: None,
        }
    }
}

/// A tab: its pane tree, each pane's terminal, and the pane with the keyboard.
pub struct Tab {
    /// Unique in the app: the tab strip keys its tabs by it.
    pub id: u32,
    pub tree: Tree,
    pub terms: BTreeMap<PaneId, Term>,
    pub focus: PaneId,
}

impl Tab {
    /// Its focused terminal's title.
    pub fn title(&self) -> Option<&str> {
        self.terms.get(&self.focus)?.title.as_deref()
    }

    /// Its focused terminal's folder, once reported.
    pub fn cwd(&self) -> Option<PathBuf> {
        self.terms.get(&self.focus)?.cwd.clone()
    }

    /// Gives `id` the keyboard: in the state now, and on screen once its view shows.
    fn give_focus(&mut self, id: PaneId, tx: Option<&mut Tx>) {
        self.focus = id;
        for (k, term) in &mut self.terms {
            term.pane.set_focused(*k == id);
        }
        if let Some(tx) = tx {
            tx.focus_when_shown(screen_key(id), false);
        }
    }
}

/// This machine's name, as zsh's `$HOST` gives it (both read `uname`'s node name).
pub fn local_host() -> String {
    #[cfg(unix)]
    return rustix::system::uname().nodename().to_string_lossy().into_owned();
    #[cfg(not(unix))]
    String::new()
}

/// Whether an OSC 7 host names this machine: none, `localhost`, or its own name. Any program
/// can print an OSC 7 (a shell over `ssh` does), and a folder on another machine is not one
/// to start a local shell in.
fn is_local(host: &str) -> bool {
    host.is_empty() || host.eq_ignore_ascii_case("localhost") || host.eq_ignore_ascii_case(&local_host())
}

/// The focus stop of pane `id`'s view.
pub fn screen_key(id: PaneId) -> String {
    format!("flockr-pane-{id}-screen")
}

impl State {
    /// A new pane's id and terminal, started in `cwd` (none: `$HOME`): the login shell when the
    /// host is open, else canned.
    fn new_term(&mut self, cwd: Option<PathBuf>) -> (PaneId, Term) {
        let id = self.next_pane;
        self.next_pane += 1;
        let mut term = self.spawn(cwd.clone());
        term.pane.set_option_as_meta(self.option_as_alt);
        term.started_in = cwd;
        (id, term)
    }

    #[cfg(unix)]
    fn spawn(&self, cwd: Option<PathBuf>) -> Term {
        use crate::host::{Gate, RunRequest};
        let waker = match (&self.waker, self.host.gate()) {
            (Some(waker), Gate::Open) => waker.clone(),
            _ => return Term::canned(PROMPT.as_bytes()),
        };
        // A folder removed since it was reported starts the shell at home instead.
        let cwd = cwd.filter(|dir| dir.is_dir());
        let run = || -> std::io::Result<Term> {
            let req = RunRequest { cwd: cwd.clone(), env: self.shell_env.clone(), cols: START.0, rows: START.1, ..RunRequest::default() };
            let addr = self.host.run(req)?;
            let source = self.host.attach(&addr).ok_or_else(|| std::io::Error::other("its output was taken"))?;
            let mut term = Term::canned(b"");
            term.pane = Pane::new(Terminal::new(source, START.0, START.1, waker));
            term.addr = Some(addr);
            Ok(term)
        };
        run().unwrap_or_else(|e| Term::canned(format!("flockr: the shell did not start: {e}\r\n").as_bytes()))
    }

    #[cfg(not(unix))]
    fn spawn(&self, _: Option<PathBuf>) -> Term {
        Term::canned(PROMPT.as_bytes())
    }

    /// A new tab with one pane, focused, started in the current tab's folder.
    pub(crate) fn make_tab(&mut self) -> Tab {
        let cwd = self.tab().and_then(Tab::cwd);
        let (pane, term) = self.new_term(cwd);
        let id = self.next_tab;
        self.next_tab += 1;
        let mut tab = Tab { id, tree: Tree::Leaf(pane), terms: BTreeMap::from([(pane, term)]), focus: pane };
        tab.give_focus(pane, None);
        tab
    }

    /// The tab on screen.
    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.current)
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.current)
    }

    /// Ends `term`'s program, if it has one.
    #[cfg_attr(not(unix), allow(unused_variables))]
    fn drop_term(&self, term: Term) {
        #[cfg(unix)]
        if let Some(addr) = &term.addr {
            self.host.close(addr);
        }
    }

    /// The close hook, run when the main window closes and when the app quits (window still
    /// open): every terminal's group ends (at most 3 s), and nothing opens a pane after it, so
    /// no shell outlives the teardown. The tabs stay drawn; [`ingest`] forgets them on a tick
    /// that sees the window closed, ready for a fresh tab if it opens again.
    pub fn end_all(&mut self) {
        #[cfg(unix)]
        self.host.close_all();
        self.ended = true;
    }

    /// Whether a new pane may open: not after the close hook ended everything.
    pub fn may_spawn(&self) -> bool {
        !self.ended
    }

    /// Closes pane `id` of tab `tab`: its parent collapses; the tab's last pane closes the tab.
    /// Returns whether no tab is left.
    fn close_pane_at(&mut self, tab: usize, id: PaneId, tx: Option<&mut Tx>) -> bool {
        let Some(t) = self.tabs.get_mut(tab) else { return self.tabs.is_empty() };
        let term = t.terms.remove(&id);
        match t.tree.close(id) {
            Closed::Missing => {}
            Closed::Collapsed(next) => {
                if t.focus == id {
                    t.give_focus(next, if tab == self.current { tx } else { None });
                }
            }
            Closed::Last => {
                self.tabs.remove(tab);
                // Only the tab on screen closing moves the keyboard (to the one shown now).
                let was_current = tab == self.current;
                if self.current > tab || self.current >= self.tabs.len() {
                    self.current = self.current.saturating_sub(1);
                }
                if let (true, Some(t), Some(tx)) = (was_current, self.tabs.get(self.current), tx) {
                    tx.focus_when_shown(screen_key(t.focus), false);
                }
            }
        }
        if let Some(term) = term {
            self.drop_term(term);
        }
        self.tabs.is_empty()
    }

    /// Shows tab `i`, giving its focused pane the keyboard.
    fn show_tab(&mut self, i: usize, tx: &mut Tx) {
        if let Some(tab) = self.tabs.get(i) {
            self.current = i;
            tx.focus_when_shown(screen_key(tab.focus), false);
        }
    }
}

fn state(s: &mut App) -> &mut State {
    s.kernel.slots.get_mut(&STATE)
}

/// Closes the main window: through the running app's handle (whichever window ticked), or the
/// handler's own window when there is none (tests).
fn close_main(s: &App, tx: &mut Tx) {
    match &s.handle {
        Some(app) => app.close(),
        None => tx.close_window(),
    }
}

/// Opens a tab after the others and shows it.
pub fn new_tab(s: &mut App, tx: &mut Tx) {
    let st = state(s);
    if !st.may_spawn() {
        return;
    }
    let tab = st.make_tab();
    st.tabs.push(tab);
    let last = st.tabs.len() - 1;
    st.show_tab(last, tx);
    views::open(s, "terminal");
}

/// Splits the focused pane along `axis`; the new pane, after it, takes the keyboard.
pub fn split(s: &mut App, axis: Axis, tx: &mut Tx) {
    state(s).split_focused(axis, Some(tx));
}

impl State {
    /// Splits the current tab's focused pane along `axis`; the new pane, after it, starts in
    /// the focused pane's folder and takes the keyboard (on screen too, given `tx`).
    pub fn split_focused(&mut self, axis: Axis, tx: Option<&mut Tx>) {
        let Some(cwd) = self.tab().map(Tab::cwd).filter(|_| self.may_spawn()) else { return };
        let (id, term) = self.new_term(cwd);
        let Some(tab) = self.tab_mut() else { return };
        if tab.tree.split(tab.focus, axis, id) {
            tab.terms.insert(id, term);
            tab.give_focus(id, tx);
        } else {
            self.drop_term(term);
        }
    }
}

/// Closes the focused pane (⌘W); the last one closes the window.
pub fn close_pane(s: &mut App, tx: &mut Tx) {
    let st = state(s);
    let Some(id) = st.tab().map(|t| t.focus) else { return };
    let tab = st.current;
    if st.close_pane_at(tab, id, Some(tx)) {
        close_main(s, tx);
    }
}

/// Closes tab `i` and every pane in it; the last one closes the window.
pub fn close_tab(s: &mut App, i: usize, tx: &mut Tx) {
    let st = state(s);
    if i >= st.tabs.len() {
        return;
    }
    let tab = st.tabs.remove(i);
    for term in tab.terms.into_values() {
        st.drop_term(term);
    }
    if st.current > i || st.current >= st.tabs.len() {
        st.current = st.current.saturating_sub(1);
    }
    if st.tabs.is_empty() {
        close_main(s, tx);
    } else {
        let cur = st.current;
        st.show_tab(cur, tx);
    }
}

/// Shows tab `n` (from 0); the ninth key shows the last tab, as in other macOS apps.
pub fn select_tab(s: &mut App, n: usize, tx: &mut Tx) {
    let st = state(s);
    let i = if n == 8 { st.tabs.len().saturating_sub(1) } else { n };
    st.show_tab(i, tx);
}

/// Shows the next tab (`by` 1) or the previous one (-1), wrapping around.
pub fn step_tab(s: &mut App, by: isize, tx: &mut Tx) {
    let st = state(s);
    let n = st.tabs.len() as isize;
    if n > 0 {
        let i = (st.current as isize + by).rem_euclid(n) as usize;
        st.show_tab(i, tx);
    }
}

/// Moves the keyboard to the pane next to the focused one in `dir`.
pub fn focus_dir(s: &mut App, dir: Dir, tx: &mut Tx) {
    let Some(tab) = state(s).tab_mut() else { return };
    if let Some(next) = tab.tree.neighbour(tab.focus, dir) {
        tab.give_focus(next, Some(tx));
    }
}

/// Moves the divider nearest the focused pane towards `dir`.
pub fn resize(s: &mut App, dir: Dir) {
    if let Some(tab) = state(s).tab_mut() {
        let at = tab.focus;
        tab.tree.resize(at, dir, RESIZE_STEP);
    }
}

/// The DERIVE system: a pane the user clicked has the keyboard, so it is the tab's focus.
pub fn follow_focus(s: &mut App) -> bool {
    let Some(tab) = state(s).tab_mut() else { return false };
    let clicked = tab.terms.iter().find(|(id, t)| t.pane.focused() && **id != tab.focus).map(|(id, _)| *id);
    match clicked {
        Some(id) => {
            tab.give_focus(id, None);
            true
        }
        None => false,
    }
}

/// The INGEST system: the first live tick opens the host and starts a shell in every pane;
/// every tick takes the terminals' titles and the host's exits in.
pub fn ingest(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    #[cfg(unix)]
    {
        changed |= start(s);
    }
    // The main window closed after the close hook ended its terminals: forget the tabs. Only
    // a closed window, not a quit (whose window stays open while it ends), clears the way.
    let main_open = s.main_open;
    let st = state(s);
    if st.ended && !main_open {
        st.tabs.clear();
        st.current = 0;
        st.ended = false;
        changed = true;
    }
    // The running app's main window opened again with no tabs: a fresh tab.
    let reopened = main_open && s.handle.is_some();
    let st = state(s);
    if reopened && st.tabs.is_empty() && st.may_spawn() {
        let tab = st.make_tab();
        st.tabs.push(tab);
        st.current = 0;
        changed = true;
    }
    for tab in &mut st.tabs {
        for term in tab.terms.values_mut() {
            for ev in term.pane.take_events() {
                match ev {
                    TermEvent::Title(title) => {
                        term.title = (!title.is_empty()).then_some(title);
                        changed = true;
                    }
                    TermEvent::Cwd { host, path } if is_local(&host) => term.cwd = Some(path),
                    _ => {}
                }
            }
        }
    }
    #[cfg(unix)]
    for crate::host::HostEvent::Exited(addr) in st.host.take_events() {
        let at =
            st.tabs.iter().enumerate().find_map(|(i, tab)| tab.terms.iter().find(|(_, t)| t.addr.as_ref() == Some(&addr)).map(|(id, _)| (i, *id)));
        if let Some((tab, id)) = at {
            changed = true;
            if st.close_pane_at(tab, id, Some(tx)) {
                close_main(s, tx);
                return true;
            }
        }
    }
    changed
}

/// Opens the host on the first tick of a live run that has its waker, and gives every canned
/// pane (the launch one) a shell.
#[cfg(unix)]
fn start(s: &mut App) -> bool {
    use crate::host::{Gate, Host};
    let live = Gate::of(s.handle.is_some(), rune::is_headless());
    let st = state(s);
    if live == Gate::Closed || st.host.gate() == Gate::Open || !st.may_spawn() {
        return false;
    }
    let Some(waker) = st.waker.clone() else { return false };
    st.host = Host::new(Gate::Open, Box::new(move || waker()));
    st.shell_env = crate::host::zsh::login_env(sleipnir_settings::app_dir(crate::DEF.id()).as_deref());
    let canned: Vec<(usize, PaneId)> =
        st.tabs.iter().enumerate().flat_map(|(i, tab)| tab.terms.iter().filter(|(_, t)| t.addr.is_none()).map(move |(id, _)| (i, *id))).collect();
    for (i, id) in canned {
        let mut term = st.spawn(None);
        term.pane.set_option_as_meta(st.option_as_alt);
        let tab = &mut st.tabs[i];
        if let Some(old) = tab.terms.get_mut(&id) {
            term.pane.set_focused(old.pane.focused());
            *old = term;
        }
    }
    true
}
