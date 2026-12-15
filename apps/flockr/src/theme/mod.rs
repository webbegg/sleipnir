//! Flockr's theme, `flockr`: the chrome derived from a terminal theme ([`mod@derive`], ZenTerm's
//! deriver) and laid onto sleipnir-ui's tokens, dark from Zen Ink (ZenTerm's own) and light from
//! GitHub Light Default (projekt0n/github-nvim-theme), both MIT and credited in `NOTICE`. It is
//! the app's default theme; under it the terminal is painted from the same file
//! ([`terminal_palette`]), under any other the terminal keeps its own look.

pub mod derive;
pub mod ghostty;

use std::sync::OnceLock;

use serde_json::{Map, Value};
use sleipnir_terminal::TermPalette;
use sleipnir_ui::palette::Pal;
use sleipnir_ui::themes;

use derive::{Chrome, blend};
use ghostty::{Ghostty, Rgb, slot};

/// The theme's id: the app's [`default_theme`](sleipnir_shell::AppDef::default_theme).
pub const ID: &str = "flockr";
/// Its name in Settings › Appearance.
pub const NAME: &str = "Flockr";

/// Zen Ink, the dark side.
pub const ZEN_INK: &str = include_str!("../../themes/zen-ink.ghostty");
/// GitHub Light Default, the light side.
pub const GITHUB_LIGHT: &str = include_str!("../../themes/github-light-default.ghostty");

/// The terminal theme of each side, read once.
pub fn terminal(dark: bool) -> &'static Ghostty {
    static READ: OnceLock<[Ghostty; 2]> = OnceLock::new();
    let both = READ.get_or_init(|| {
        let read = |name: &str, text: &str| Ghostty::parse(text).unwrap_or_else(|e| panic!("themes/{name}.ghostty: {e}"));
        [read("github-light-default", GITHUB_LIGHT), read("zen-ink", ZEN_INK)]
    });
    &both[usize::from(dark)]
}

/// Registers `flockr` (`AppDef::register_themes`); registering it again changes nothing.
pub fn register() {
    themes::register(ID, NAME, [tokens(terminal(false)), tokens(terminal(true))]);
}

/// Whether `p` paints in `flockr`.
pub fn active(p: &Pal) -> bool {
    themes::all().get(p.theme).is_some_and(|t| t.id == ID)
}

/// The terminal's colours under `p`: the side of `flockr` for its mode, or none (the
/// terminal's own look) under another theme.
pub fn terminal_palette(p: &Pal) -> Option<TermPalette> {
    active(p).then(|| palette_of(terminal(p.dark)))
}

/// The cursor and the text drawn on it: the file's, else the accent (ZenTerm's cursor) and the
/// ground. A text that doesn't hold 4.5:1 on the cursor gives way to the ground or the
/// foreground, whichever holds more (GitHub Light's cursor-text is a lighter blue on blue).
pub fn cursor_colours(t: &Ghostty) -> (Rgb, Rgb) {
    let cursor = t.cursor.unwrap_or_else(|| t.accent());
    let text = t.cursor_text.unwrap_or(t.background);
    if derive::contrast(text, cursor) >= derive::SOLID_GLYPH_CONTRAST {
        return (cursor, text);
    }
    let side = if derive::contrast(t.background, cursor) >= derive::contrast(t.foreground, cursor) { t.background } else { t.foreground };
    (cursor, side)
}

/// A Ghostty theme's terminal colours. The cursor is the file's, else the accent (ZenTerm's
/// cursor); the cursor's text and the selection fall back to the ground and the text.
pub fn palette_of(t: &Ghostty) -> TermPalette {
    let (cursor, cursor_text) = cursor_colours(t);
    TermPalette {
        ansi: t.ansi.map(Rgb::color),
        foreground: t.foreground.color(),
        background: t.background.color(),
        cursor: cursor.color(),
        cursor_text: cursor_text.color(),
        selection_background: t.selection_background.unwrap_or_else(|| blend(t.foreground, t.background, 0.25)).color(),
        selection_foreground: t.selection_foreground.unwrap_or(t.foreground).color(),
    }
}

/// ZenTerm's ink levels: the foreground at these alphas.
const INK_SUBTLE: f64 = 0.725;
const INK_MUTED: f64 = 0.53;
const INK_FAINT: f64 = 0.41;
/// ZenTerm's fill levels and edges, before the fill scale.
const FILL_REST: f64 = 0.06;
const FILL_HOVER: f64 = 0.09;
const FILL_ACTIVE: f64 = 0.12;
const HAIRLINE: f64 = 0.08;
const BORDER: f64 = 0.10;
const DIVIDER: f64 = 0.15;
/// A status badge's tint of its hue over the ground, and its edge.
const BADGE_TINT: f64 = 0.15;
const BADGE_EDGE: f64 = 0.5;
/// A hover of the accent: this share toward the text.
const PRIMARY_HOVER: f64 = 0.20;

/// The sleipnir-ui tokens of one side, laid over OpenCode's by `themes::register`: grounds and
/// layers from the raised fills, text and icons from the ink levels, edges and hovers from the
/// fill levels, states and code from the sixteen colours.
pub fn tokens(t: &Ghostty) -> Map<String, Value> {
    let c = Chrome::derive(t);
    let (bg, fg) = (c.background, c.foreground);
    let ink = |alpha: f64| blend(fg, bg, alpha);
    let tint = |alpha: f64| fg.to_hex(c.fill_alpha(alpha));
    // A raised fill lifts toward white, which a white ground already is: there the layers are
    // the text's rest, hover and active tints instead, so a selected row still shows.
    let lifts = derive::is_dark(bg) || c.raised.iter().any(|r| *r != bg);
    let tinted = |a: f64| blend(fg, bg, c.fill_alpha(a));
    let [overlay, float, modal] = if lifts { c.raised } else { [FILL_ACTIVE, FILL_HOVER, FILL_REST].map(tinted) };
    let chip = if lifts { c.chip_raised } else { tinted(DIVIDER) };
    let hue = |i: usize| t.ansi[i];
    let accent_hover = blend(fg, c.accent, PRIMARY_HOVER);
    let deep = blend(Rgb::BLACK, bg, if derive::is_dark(bg) { 0.4 } else { 0.04 });
    let mut out = Map::new();
    let mut put = |keys: &[&str], value: String| {
        for k in keys {
            out.insert((*k).to_owned(), Value::String(value.clone()));
        }
    };
    let hex = |c: Rgb| c.to_hex(1.0);
    put(&["background-bg-base", "background-stronger", "icon-icon-inverse", "text-text-inverse", "border-border-inverse"], hex(bg));
    put(&["background-bg-deep"], hex(deep));
    put(&["background-bg-layer-01", "illustration-illustration-layer-01", "surface-raised-base-hover"], hex(modal));
    put(&["background-bg-layer-02", "illustration-illustration-layer-02", "surface-raised-stronger-non-alpha"], hex(float));
    put(&["background-bg-layer-03", "illustration-illustration-layer-03"], hex(overlay));
    put(&["background-bg-layer-04", "background-bg-contrast"], hex(chip));
    put(
        &["text-text-base", "text-base", "text-strong", "text-stronger", "text-text-contrast", "icon-icon-contrast", "background-bg-inverse"],
        hex(fg),
    );
    put(&["text-text-muted", "text-weak", "icon-icon-base"], hex(ink(INK_SUBTLE)));
    put(&["text-text-faint", "icon-icon-muted", "icon-base"], hex(ink(INK_MUTED)));
    put(&["icon-icon-faint", "icon-weak-base"], hex(ink(INK_FAINT)));
    put(
        &["text-text-accent", "icon-icon-accent", "border-border-focus", "text-text-code-accent", "icon-interactive-base", "blue-400", "blue-500"],
        hex(c.accent),
    );
    put(&["text-text-accent-hover", "icon-icon-accent-hover", "text-text-code-path"], hex(accent_hover));
    put(&["background-bg-accent", "blue-700"], hex(c.deepened[t.accent.unwrap_or(slot::BLUE)]));
    put(&["background-bg-code-path", "blue-1100"], hex(blend(c.accent, bg, BADGE_TINT)));
    put(&["border-border-base"], tint(BORDER));
    put(&["border-border-muted"], tint(HAIRLINE));
    put(&["border-border-strong"], tint(DIVIDER));
    put(&["overlay-simple-overlay-hover", "background-bg-button-neutral"], tint(FILL_HOVER));
    put(&["overlay-simple-overlay-pressed"], tint(FILL_ACTIVE));
    for (name, colour) in [("danger", c.destructive), ("success", c.positive), ("warning", c.warning), ("info", c.info)] {
        put(&[&format!("state-fg-{name}")], hex(colour));
        put(&[&format!("state-bg-{name}")], hex(blend(colour, bg, BADGE_TINT)));
        put(&[&format!("state-border-{name}")], hex(blend(colour, bg, BADGE_EDGE)));
    }
    put(&["icon-warning-base"], hex(c.warning));
    put(&["syntax-comment"], hex(hue(slot::BRIGHT_BLACK)));
    put(&["syntax-string", "syntax-diff-add", "agent-review-solid"], hex(hue(slot::GREEN)));
    put(&["syntax-keyword", "syntax-constant", "agent-plan-solid", "agent-writer-solid"], hex(hue(slot::MAGENTA)));
    put(&["syntax-primitive", "syntax-info", "agent-build-solid"], hex(hue(slot::BLUE)));
    put(&["syntax-type", "agent-explore-solid"], hex(hue(slot::YELLOW)));
    put(&["syntax-property", "syntax-regexp"], hex(hue(slot::CYAN)));
    put(&["syntax-diff-delete", "red-900"], hex(hue(slot::RED)));
    put(&["syntax-variable"], hex(fg));
    put(&["syntax-operator", "syntax-punctuation"], hex(ink(INK_SUBTLE)));
    out
}
