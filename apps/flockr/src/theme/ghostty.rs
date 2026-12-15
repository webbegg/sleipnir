//! Ghostty theme files: `key = value` lines, `#` comments. Read: the sixteen colours
//! (`palette = N=#rrggbb`), `background`, `foreground`, `cursor-color`, `cursor-text`,
//! `selection-background`, `selection-foreground` and `accent-color` (a colour's name,
//! `green` or `bright-blue`, as ZenTerm takes it). Other keys (`nvim-colorscheme`, …) are
//! skipped; a line that isn't `key = value`, or a value a read key can't take, is refused
//! with its line number.

use std::fmt;

/// An 8-bit sRGB colour, as theme files write them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };
    pub const WHITE: Rgb = Rgb { r: 255, g: 255, b: 255 };

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }

    /// `#rrggbb` (the `#` optional, as Ghostty allows).
    pub fn hex(s: &str) -> Option<Rgb> {
        let s = s.strip_prefix('#').unwrap_or(s);
        if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
        Some(Rgb { r: byte(0)?, g: byte(2)?, b: byte(4)? })
    }

    /// `#rrggbb`, or `#rrggbbaa` at `alpha` (0 to 1) below one.
    pub fn to_hex(self, alpha: f64) -> String {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 255 { format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b) } else { format!("#{:02x}{:02x}{:02x}{a:02x}", self.r, self.g, self.b) }
    }

    /// The colour as Rune paints it.
    pub fn color(self) -> rune::Color {
        sleipnir_terminal::look::rgb(self.r, self.g, self.b)
    }
}

/// The names `accent-color` takes, in palette order: `green` is 2, `bright-blue` 12.
pub const SLOTS: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "bright-black",
    "bright-red",
    "bright-green",
    "bright-yellow",
    "bright-blue",
    "bright-magenta",
    "bright-cyan",
    "bright-white",
];

/// A palette entry by name: what ZenTerm's accent falls back to (blue) and its status hues.
pub mod slot {
    pub const RED: usize = 1;
    pub const GREEN: usize = 2;
    pub const YELLOW: usize = 3;
    pub const BLUE: usize = 4;
    pub const MAGENTA: usize = 5;
    pub const CYAN: usize = 6;
    pub const BRIGHT_BLACK: usize = 8;
}

/// A terminal theme as a Ghostty file gives it. Unset entries are `None`; the sixteen start
/// black and the ground and text black and white until the file sets them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ghostty {
    pub ansi: [Rgb; 16],
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Option<Rgb>,
    pub cursor_text: Option<Rgb>,
    pub selection_background: Option<Rgb>,
    pub selection_foreground: Option<Rgb>,
    /// The palette entry `accent-color` names.
    pub accent: Option<usize>,
}

/// A line the parser refuses: its number (from 1) and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub why: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.why)
    }
}

impl std::error::Error for ParseError {}

impl Ghostty {
    /// Reads a theme file.
    pub fn parse(text: &str) -> Result<Ghostty, ParseError> {
        let mut theme = Ghostty {
            ansi: [Rgb::BLACK; 16],
            background: Rgb::BLACK,
            foreground: Rgb::WHITE,
            cursor: None,
            cursor_text: None,
            selection_background: None,
            selection_foreground: None,
            accent: None,
        };
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fail = |why: String| ParseError { line: i + 1, why };
            let Some((key, value)) = line.split_once('=') else {
                return Err(fail(format!("{line:?} is not `key = value`")));
            };
            let (key, value) = (key.trim(), value.trim());
            let colour = |v: &str| Rgb::hex(v).ok_or_else(|| fail(format!("{key}: {v:?} is not a #rrggbb colour")));
            match key {
                "background" => theme.background = colour(value)?,
                "foreground" => theme.foreground = colour(value)?,
                "cursor-color" => theme.cursor = Some(colour(value)?),
                "cursor-text" => theme.cursor_text = Some(colour(value)?),
                "selection-background" => theme.selection_background = Some(colour(value)?),
                "selection-foreground" => theme.selection_foreground = Some(colour(value)?),
                "accent-color" => {
                    let name = value.to_ascii_lowercase();
                    let Some(at) = SLOTS.iter().position(|s| *s == name) else {
                        return Err(fail(format!("accent-color: {value:?} is no palette colour's name")));
                    };
                    theme.accent = Some(at);
                }
                "palette" => {
                    let Some((n, v)) = value.split_once('=') else {
                        return Err(fail(format!("palette: {value:?} is not `N=#rrggbb`")));
                    };
                    let at = n.trim().parse::<usize>().ok().filter(|n| *n < 16);
                    let Some(at) = at else {
                        return Err(fail(format!("palette: {:?} is not an entry from 0 to 15", n.trim())));
                    };
                    theme.ansi[at] = colour(v.trim())?;
                }
                _ => {}
            }
        }
        Ok(theme)
    }

    /// The accent: the colour `accent-color` names, else blue (ZenTerm's default).
    pub fn accent(&self) -> Rgb {
        self.ansi[self.accent.unwrap_or(slot::BLUE)]
    }
}
