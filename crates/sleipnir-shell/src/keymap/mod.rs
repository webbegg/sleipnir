//! Effective shortcuts: each command's default, or the user's override from `settings.keybinds`
//! ("none" unbinds; an unreadable override keeps the default).
//!
//! A shortcut is one key or several pressed in turn ("mod+k mod+s"), with commas between
//! alternatives; "leader" stands for the leader key in `settings.leader_key` ("leader b" is
//! Ctrl+A then B, as with tmux's prefix). Rune's `Keybind` holds single keys only, so
//! [`Shortcut`] reads the spec here and [`step`] follows the keys pressed so far.
//!
//! Key dispatch checks overridden commands first, then the app's defaults, then plugins', so a
//! command moved onto a key takes it, one moved off a key frees it, and no plugin shadows the
//! app (see [`bound`]).

use std::fmt;

use rune::{Chord, ChordKey, ChordMod, Key, KeyEvent, KeyPlatform, Tx};

use crate::App;
use crate::commands::{self, Cmd};

/// A shortcut takes at most this many keys in turn.
pub const MAX_KEYS: usize = 4;

/// What a spec says for the leader key.
pub const LEADER: &str = "leader";

/// The leader when `settings.leader_key` doesn't read as one that can lead.
const DEFAULT_LEADER: &str = "ctrl+a";

/// Whether `c` can be the leader: it holds Ctrl, Alt or Super (or `mod`), so a text field
/// wouldn't type it.
pub fn can_lead(c: &Chord) -> bool {
    [ChordMod::Primary, ChordMod::Ctrl, ChordMod::Alt, ChordMod::Super].into_iter().any(|m| c.has(m))
}

/// The leader key now.
pub fn leader(s: &App) -> Chord {
    let parsed = s.settings.leader_key.parse::<Chord>().ok().filter(can_lead);
    parsed.unwrap_or_else(|| DEFAULT_LEADER.parse().unwrap_or_else(|e| unreachable!("{DEFAULT_LEADER} is a chord: {e}")))
}

/// A command's shortcut: alternatives, each one key or several pressed in turn. Empty for "none".
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shortcut {
    combos: Vec<Vec<Chord>>,
}

impl Shortcut {
    /// Each alternative's keys, in the order they're pressed.
    pub fn combos(&self) -> &[Vec<Chord>] {
        &self.combos
    }

    /// The alternative labels show.
    pub fn first(&self) -> Option<&[Chord]> {
        self.combos.first().map(Vec::as_slice)
    }

    /// The first alternative as it reads ("Ctrl+K Ctrl+S"), or "" when there is none.
    pub fn label(&self) -> String {
        self.first().map(label).unwrap_or_default()
    }
}

impl From<&[Chord]> for Shortcut {
    fn from(keys: &[Chord]) -> Self {
        Self { combos: vec![keys.to_vec()] }
    }
}

/// A spec that doesn't read as a shortcut.
#[derive(Debug, PartialEq, Eq)]
pub struct ShortcutError(pub String);

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a shortcut: {:?}", self.0)
    }
}

impl std::error::Error for ShortcutError {}

impl Shortcut {
    /// Reads `spec` ("mod+b", "leader b, mod+k mod+s", "none") with `leader` for "leader".
    pub fn read(spec: &str, leader: Chord) -> Result<Self, ShortcutError> {
        let spec = spec.trim();
        if spec.is_empty() || spec.eq_ignore_ascii_case("none") {
            return Ok(Self::default());
        }
        let fail = || ShortcutError(spec.to_owned());
        let key = |k: &str| if k.eq_ignore_ascii_case(LEADER) { Ok(leader) } else { k.parse::<Chord>().map_err(|_| fail()) };
        let combo = |c: &str| -> Result<Vec<Chord>, ShortcutError> {
            // Rune allows spaces around "+" ("mod + k"): that is one key.
            if let Ok(one) = c.parse::<Chord>() {
                return Ok(vec![one]);
            }
            let keys: Vec<Chord> = c.split_whitespace().map(key).collect::<Result<_, _>>()?;
            if keys.is_empty() || keys.len() > MAX_KEYS {
                return Err(fail());
            }
            Ok(keys)
        };
        Ok(Self { combos: spec.split(',').map(combo).collect::<Result<_, _>>()? })
    }

    /// The spec it reads back from: "leader b, mod+k mod+s", or "none".
    pub fn spec(&self, leader: Chord) -> String {
        if self.combos.is_empty() {
            return "none".into();
        }
        self.combos.iter().map(|keys| spec_of(keys, leader)).collect::<Vec<_>>().join(", ")
    }
}

/// Keys in turn as a spec, the leader key as "leader": "leader b", "mod+k mod+s".
pub fn spec_of(keys: &[Chord], leader: Chord) -> String {
    let platform = KeyPlatform::current();
    let key = |k: &Chord| if k.same_keys(&leader, platform) { LEADER.to_owned() } else { k.to_string() };
    keys.iter().map(key).collect::<Vec<_>>().join(" ")
}

/// Keys in turn as they read: "Ctrl+K Ctrl+S".
pub fn label(keys: &[Chord]) -> String {
    keys.iter().map(Chord::label).collect::<Vec<_>>().join(" ")
}

/// Keys in turn as keycaps: one per key of a single chord (Ctrl, K), one per chord of several
/// (Ctrl+K, Ctrl+S).
pub fn caps(keys: &[Chord]) -> Vec<String> {
    match keys {
        [one] => one.keycaps_on(KeyPlatform::current()),
        many => many.iter().map(Chord::label).collect(),
    }
}

/// The override for `id`, parsed: `Some` (possibly empty, for "none"), or `None` when there is
/// no usable override.
fn override_for(s: &App, id: &str) -> Option<Shortcut> {
    Shortcut::read(s.settings.keybinds.get(id)?, leader(s)).ok()
}

/// The shortcut `cmd` ships with in this app (its own, or the app's in its place), read with the
/// leader now.
pub fn default_of(s: &App, cmd: &Cmd) -> Option<Shortcut> {
    let spec = s.def.shortcut_default(cmd.id).or(cmd.default.as_deref())?;
    Shortcut::read(spec, leader(s)).ok()
}

/// Whether `spec` reads as a shortcut with the default leader (`AppDef::check`).
pub(crate) fn readable(spec: &str) -> bool {
    DEFAULT_LEADER.parse::<Chord>().is_ok_and(|l| Shortcut::read(spec, l).is_ok())
}

/// The command other than `id` whose shipped keys in `def`'s app (its own, or the app's in their
/// place) clash with `spec`, read with the default leader (`AppDef::check`).
pub(crate) fn default_clash(def: &crate::AppDef, kernel: &sleipnir_kernel::Kernel<App>, id: &str, spec: &str) -> Option<&'static str> {
    let leader = DEFAULT_LEADER.parse::<Chord>().ok()?;
    let mine = Shortcut::read(spec, leader).ok()?;
    kernel.commands.iter().filter(|c| c.id != id).map(|c| c.id).find(|other| {
        let theirs = def.shortcut_default(other).or_else(|| kernel.commands.get(other).and_then(|c| c.keybind));
        let theirs = theirs.and_then(|s| Shortcut::read(s, leader).ok()).unwrap_or_default();
        mine.combos.iter().any(|k| theirs.combos.iter().any(|t| overlaps(k, t)))
    })
}

/// The shortcut `cmd` answers to now.
pub fn effective(s: &App, cmd: &Cmd) -> Option<Shortcut> {
    override_for(s, cmd.id).or_else(|| default_of(s, cmd)).filter(|sc| !sc.combos.is_empty())
}

/// The spec of command `id`'s effective shortcut ("mod+b"), if it has one.
pub fn spec(s: &App, id: &str) -> Option<String> {
    let cmd = commands::get(s, id)?;
    effective(s, &cmd).map(|sc| sc.spec(leader(s)))
}

/// The label of `cmd`'s effective shortcut ("Ctrl+B", "⌘B"), or "" when it has none.
pub fn label_of(s: &App, cmd: &Cmd) -> String {
    effective(s, cmd).map(|sc| sc.label()).unwrap_or_default()
}

/// Whether one of two key runs starts the other, so the shorter would run before the longer
/// could finish. Equal runs clash too.
fn overlaps(a: &[Chord], b: &[Chord]) -> bool {
    let platform = KeyPlatform::current();
    a.iter().zip(b).all(|(x, y)| x.same_keys(y, platform))
}

/// The command other than `id` whose effective shortcut clashes with `keys`, if any.
pub fn clash(s: &App, id: &str, keys: &[Chord]) -> Option<&'static str> {
    commands::all(s)
        .into_iter()
        .filter(|c| c.id != id)
        .find(|c| effective(s, c).is_some_and(|sc| sc.combos.iter().any(|k| overlaps(k, keys))))
        .map(|c| c.id)
}

/// A shortcut a command answers to, in dispatch order.
pub struct Bound {
    pub id: &'static str,
    pub title: String,
    pub enabled: bool,
    pub keys: Vec<Chord>,
}

/// Every command's keys: overridden commands' first, then the app's defaults, then plugins'.
/// A plugin's default that clashes with one before it ("ctrl+a" while that is the leader) is
/// dropped: a plugin can't shadow the app's shortcuts or the user's.
pub fn bound(s: &App) -> Vec<Bound> {
    let all = commands::all(s);
    let mut out: Vec<Bound> = Vec::new();
    // 0: overridden; 1: the app's defaults; 2: plugins' defaults.
    for pass in 0..3 {
        for c in &all {
            let own = override_for(s, c.id);
            let rank = if own.is_some() {
                0
            } else if c.plugin.is_none() {
                1
            } else {
                2
            };
            if rank != pass {
                continue;
            }
            for keys in own.or_else(|| default_of(s, c)).unwrap_or_default().combos {
                if rank == 2 && out.iter().any(|b| overlaps(&b.keys, &keys)) {
                    continue;
                }
                out.push(Bound { id: c.id, title: c.title.clone(), enabled: c.enabled, keys });
            }
        }
    }
    out
}

/// The command a plugin's default shortcut gives way to, when [`bound`] dropped some of its
/// keys for clashing with that command's. `None` for the app's commands, overridden ones, and
/// plugin shortcuts that work.
pub fn gives_way_to(s: &App, c: &Cmd) -> Option<&'static str> {
    if c.plugin.is_none() || override_for(s, c.id).is_some() {
        return None;
    }
    let all = bound(s);
    let own = default_of(s, c)?;
    own.combos.iter().find_map(|keys| {
        if all.iter().any(|b| b.id == c.id && &b.keys == keys) {
            return None;
        }
        all.iter().find(|b| b.id != c.id && overlaps(&b.keys, keys)).map(|b| b.id)
    })
}

/// What a key did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No shortcut's: it goes on to whatever else takes it.
    Pass,
    /// Taken: the keys so far grew, shrank or were cleared.
    Held,
    /// Taken: it finished command `id`'s shortcut.
    Run(&'static str),
}

/// `ev` against the keys pressed so far (`held`, each the chord it matched) and the shortcuts
/// bound. A key that goes on with nothing ends the keys so far and counts on its own. A plain key
/// starts nothing while a field has focus: there it types. Escape clears the keys so far and
/// Backspace takes the last one back. If the first command a key finishes is disabled, nothing
/// runs rather than a second one.
pub fn step(held: &mut Vec<Chord>, bound: &[Bound], ev: &KeyEvent, tx: &Tx) -> Outcome {
    let bare = !(ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.shift || ev.mods.logo);
    match ev.key {
        // A modifier going down or up, where the window reports them, is no key of its own:
        // letting it go between keys is fine.
        Key::Modifier { .. } => return Outcome::Pass,
        Key::Escape if bare && !held.is_empty() => {
            held.clear();
            return Outcome::Held;
        }
        Key::Backspace if bare && !held.is_empty() => {
            held.pop();
            return Outcome::Held;
        }
        _ => {}
    }
    let plain = !(ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.logo);
    if held.is_empty() && plain && tx.focused().is_some() {
        return Outcome::Pass;
    }
    let platform = KeyPlatform::current();
    let next: Vec<&Bound> = bound
        .iter()
        .filter(|b| b.keys.len() > held.len() && held.iter().zip(&b.keys).all(|(x, y)| x.same_keys(y, platform)))
        .filter(|b| b.keys[held.len()].matches_tx(ev, tx))
        .collect();
    let Some(first) = next.first() else {
        if held.is_empty() {
            return Outcome::Pass;
        }
        held.clear();
        return step(held, bound, ev, tx);
    };
    if let Some(done) = next.iter().find(|b| b.keys.len() == held.len() + 1) {
        held.clear();
        return if done.enabled { Outcome::Run(done.id) } else { Outcome::Pass };
    }
    held.push(first.keys[held.len()]);
    Outcome::Held
}

/// The keys that go on from `held`, for the hint: each key, and the command it runs, or `None`
/// when more keys follow.
pub fn continuations(held: &[Chord], bound: &[Bound]) -> Vec<(Chord, Option<String>)> {
    let platform = KeyPlatform::current();
    let mut out: Vec<(Chord, Option<String>)> = Vec::new();
    if held.is_empty() {
        return out;
    }
    for b in bound.iter().filter(|b| b.keys.len() > held.len() && held.iter().zip(&b.keys).all(|(x, y)| x.same_keys(y, platform))) {
        let key = b.keys[held.len()];
        let ends = b.keys.len() == held.len() + 1;
        if !out.iter().any(|(k, _)| k.same_keys(&key, platform)) {
            out.push((key, ends.then(|| b.title.clone())));
        }
    }
    out
}

/// The chord a key press makes, for recording: the platform's primary modifier as `mod`, so a
/// shortcut recorded on one platform means the same on the others. `None` for a modifier alone
/// or a key no chord can name.
pub fn chord_of(ev: &KeyEvent) -> Option<Chord> {
    let mac = KeyPlatform::current() == KeyPlatform::Mac;
    let key = match &ev.key {
        Key::Command(c) => ChordKey::Char(*c),
        Key::Text(t) => {
            let mut chars = t.chars();
            let c = chars.next().filter(|_| chars.next().is_none())?;
            ChordKey::Char(c.to_ascii_lowercase())
        }
        Key::Enter => ChordKey::Enter,
        Key::Tab => ChordKey::Tab,
        Key::Backspace => ChordKey::Backspace,
        Key::Delete => ChordKey::Delete,
        Key::Insert => ChordKey::Insert,
        Key::Home => ChordKey::Home,
        Key::End => ChordKey::End,
        Key::PageUp => ChordKey::PageUp,
        Key::PageDown => ChordKey::PageDown,
        Key::Left => ChordKey::Left,
        Key::Right => ChordKey::Right,
        Key::Up => ChordKey::Up,
        Key::Down => ChordKey::Down,
        Key::Function(n) => ChordKey::Function(*n),
        _ => return None,
    };
    let m = ev.mods;
    let mut chord = Chord::new(key);
    if if mac { m.cmd || m.logo } else { m.cmd || m.ctrl } {
        chord = chord.with(ChordMod::Primary);
    }
    if mac && m.ctrl {
        chord = chord.with(ChordMod::Ctrl);
    }
    if !mac && m.logo {
        chord = chord.with(ChordMod::Super);
    }
    if m.alt {
        chord = chord.with(ChordMod::Alt);
    }
    if m.shift {
        chord = chord.with(ChordMod::Shift);
    }
    Some(chord)
}

#[cfg(test)]
mod tests;
