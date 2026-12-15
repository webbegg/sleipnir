//! The terminal's look: the mono face and its cell, and the colours a program's colours become
//! in a theme.
//!
//! The ground, the text, the cursor and the selection come from the palette, so a terminal sits
//! in the app as a code view does ([`sleipnir_ui::palette::Pal`]'s `code_bg` and `term_fg`). The
//! sixteen base colours are a table for the dark and one for the light theme (opencode-rune's
//! `terminal` crate, MIT, see `NOTICE`); the 256-colour palette goes on from them with xterm's
//! 6x6x6 cube and its grey ramp, so a program's `38;5;196` is the red it asked for. A 24-bit
//! colour is taken as it is.
//!
//! An app with its own terminal theme hands the view a [`TermPalette`] (a Ghostty theme's
//! colours, say): its sixteen colours, ground, text, cursor and selection then replace the
//! tables and the palette's, and the cube and the grey ramp go on as before.

use std::cell::RefCell;
use std::collections::HashMap;

use rune::color::srgb_decode;
use rune::{Color, TextStyle};
use sleipnir_ui::foundations::{TextRole, Theme};

use crate::snapshot::Color as Paint;

/// A line of the terminal is this many times the face's size, rounded (ghostty-web's cell).
const LINE_SCALE: f32 = 1.3;
/// A dimmed (SGR 2) cell keeps this much of its ink.
const DIM_INK: f32 = 0.6;
/// What a selection washes over text, in dark and in light.
const SELECTION_ALPHA: [f32; 2] = [0.3, 0.25];

/// The dark theme's sixteen colours.
const ANSI_DARK: [[u8; 3]; 16] = [
    [0x1d, 0x1f, 0x21],
    [0xe0, 0x6c, 0x75],
    [0x98, 0xc3, 0x79],
    [0xe5, 0xc0, 0x7b],
    [0x61, 0xaf, 0xef],
    [0xc6, 0x78, 0xdd],
    [0x56, 0xb6, 0xc2],
    [0xc8, 0xcc, 0xd4],
    [0x5c, 0x63, 0x70],
    [0xf0, 0x80, 0x88],
    [0xb5, 0xd6, 0x9c],
    [0xf0, 0xd1, 0x97],
    [0x82, 0xc2, 0xf7],
    [0xd7, 0x99, 0xea],
    [0x78, 0xc9, 0xd3],
    [0xf2, 0xf4, 0xf8],
];

/// The light theme's sixteen colours.
const ANSI_LIGHT: [[u8; 3]; 16] = [
    [0x21, 0x1e, 0x1e],
    [0xc9, 0x3b, 0x43],
    [0x2e, 0x7d, 0x32],
    [0x9e, 0x6a, 0x03],
    [0x1f, 0x6f, 0xeb],
    [0x89, 0x3f, 0xb2],
    [0x0b, 0x7c, 0x8c],
    [0x6e, 0x77, 0x81],
    [0x6e, 0x77, 0x81],
    [0xd9, 0x48, 0x50],
    [0x38, 0x8e, 0x3c],
    [0xb5, 0x7b, 0x05],
    [0x2b, 0x7f, 0xff],
    [0x9c, 0x51, 0xc7],
    [0x15, 0x90, 0xa2],
    [0x24, 0x29, 0x2f],
];

/// An sRGB colour in Rune's linear one.
pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r: srgb_decode(f32::from(r) / 255.0), g: srgb_decode(f32::from(g) / 255.0), b: srgb_decode(f32::from(b) / 255.0), a: 1.0 }
}

/// A terminal theme's colours, from the app: they replace the built-in look's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TermPalette {
    /// The sixteen base colours: 0–7 normal, 8–15 bright.
    pub ansi: [Color; 16],
    pub foreground: Color,
    pub background: Color,
    pub cursor: Color,
    /// The text under a block cursor.
    pub cursor_text: Color,
    pub selection_background: Color,
    pub selection_foreground: Color,
}

impl TermPalette {
    /// Every colour, for [`LookKey`]: two palettes with the same bits look the same.
    fn bits(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let colours = self.ansi.iter().chain([
            &self.foreground,
            &self.background,
            &self.cursor,
            &self.cursor_text,
            &self.selection_background,
            &self.selection_foreground,
        ]);
        for c in colours {
            [c.r, c.g, c.b, c.a].map(f32::to_bits).hash(&mut h);
        }
        h.finish()
    }
}

/// What the look depends on, to tell whether a cached row still holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookKey {
    size: u32,
    cell: (u32, u32),
    dark: bool,
    theme: (usize, u64),
    /// The app's palette's colours, if it gave one.
    palette: Option<u64>,
}

/// The terminal's tokens for one theme.
#[derive(Clone, Debug)]
pub struct TermLook {
    /// The mono face, spaced so each glyph sits one cell from the next, on lines of one cell's
    /// height, with ligatures off.
    pub style: TextStyle,
    /// One cell in points: whole device pixels wide, so the grid stays integral.
    pub cell_w: f32,
    pub cell_h: f32,
    /// The ground the cells sit on.
    pub ground: Color,
    /// Text in the default colour.
    pub fg: Color,
    pub cursor: Color,
    /// The text under a block cursor: none keeps the cell's own, under a half-tone block.
    pub cursor_text: Option<Color>,
    pub selection: Color,
    /// The text of a selection: none keeps each cell's own.
    pub selection_text: Option<Color>,
    ansi: [Color; 16],
    key: LookKey,
}

thread_local! {
    /// The advance of one mono character by (size, scale, font epoch): measuring shapes text.
    static ADVANCE: RefCell<HashMap<(u32, u32, u64), f32>> = RefCell::new(HashMap::new());
}

/// The advance of the face's glyphs, measured over ten of them.
fn advance(style: TextStyle, scale: f32) -> f32 {
    let key = (style.size.to_bits(), scale.to_bits(), rune::text::font_epoch());
    ADVANCE.with_borrow_mut(|cache| {
        *cache.entry(key).or_insert_with(|| {
            let measured = rune::text::advance("MMMMMMMMMM", style.tracking(0.0)) / 10.0;
            if measured > 1.0 { measured } else { (style.size * 0.6).max(6.0) }
        })
    })
}

impl TermLook {
    /// The built-in look in `t`.
    pub fn new(t: Theme) -> Self {
        Self::with_palette(t, None)
    }

    /// The look in `t`, coloured by `palette` when the app gives one.
    pub fn with_palette(t: Theme, palette: Option<&TermPalette>) -> Self {
        let face = t.font(TextRole::Code);
        let scale = if t.hair > 0.0 { 1.0 / t.hair } else { 1.0 };
        let measured = advance(face, scale);
        let cell_w = ((measured * scale).round().max(1.0)) / scale;
        let cell_h = (face.size * LINE_SCALE).round().max(1.0);
        let mut style = face.tracking(cell_w - measured).lh(cell_h);
        style.features = "'calt' 0, 'liga' 0";
        let dark = t.dark();
        let key = LookKey {
            size: face.size.to_bits(),
            cell: (cell_w.to_bits(), cell_h.to_bits()),
            dark,
            theme: (t.p.theme, t.p.generation),
            palette: palette.map(TermPalette::bits),
        };
        if let Some(p) = palette {
            return Self {
                style,
                cell_w,
                cell_h,
                ground: p.background,
                fg: p.foreground,
                cursor: p.cursor,
                cursor_text: Some(p.cursor_text),
                selection: p.selection_background,
                selection_text: Some(p.selection_foreground),
                ansi: p.ansi,
                key,
            };
        }
        let table = if dark { &ANSI_DARK } else { &ANSI_LIGHT };
        Self {
            style,
            cell_w,
            cell_h,
            ground: t.p.code_bg,
            fg: t.p.term_fg,
            cursor: t.p.term_fg,
            cursor_text: None,
            selection: t.p.term_fg.alpha(SELECTION_ALPHA[usize::from(!dark)]),
            selection_text: None,
            ansi: table.map(|[r, g, b]| rgb(r, g, b)),
            key,
        }
    }

    pub fn key(&self) -> LookKey {
        self.key
    }

    /// One of the sixteen base colours.
    pub fn base(&self, i: u8) -> Color {
        self.ansi[usize::from(i & 15)]
    }

    /// A colour of the 256-colour palette.
    pub fn indexed(&self, i: u8) -> Color {
        match i {
            0..=15 => self.base(i),
            16..=231 => {
                let n = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
            }
            _ => {
                let grey = 8 + (i - 232) * 10;
                rgb(grey, grey, grey)
            }
        }
    }

    /// The ink of a foreground colour.
    pub fn ink(&self, paint: Paint) -> Color {
        match paint {
            Paint::Default | Paint::BrightForeground | Paint::Cursor => self.fg,
            Paint::DimForeground => self.fg.alpha(DIM_INK),
            Paint::Indexed(i) => self.indexed(i),
            Paint::Rgb(r, g, b) => rgb(r, g, b),
            Paint::Dim(i) => self.base(i).alpha(DIM_INK),
        }
    }

    /// The fill of a background colour; none for the default one, where the ground shows.
    pub fn fill(&self, paint: Paint) -> Option<Color> {
        match paint {
            Paint::Default => None,
            other => Some(self.ink(other)),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sleipnir_ui::elements::testing::both;

    #[test]
    fn terminal_look_maps_base_cube_grey_and_truecolor() {
        for t in both() {
            let look = TermLook::new(t);
            let table = if t.dark() { &ANSI_DARK } else { &ANSI_LIGHT };
            for (i, c) in table.iter().enumerate() {
                assert_eq!(look.ink(Paint::Indexed(i as u8)), rgb(c[0], c[1], c[2]), "base {i}");
            }
            assert_eq!(look.ink(Paint::Indexed(196)), rgb(255, 0, 0), "the cube's red");
            assert_eq!(look.ink(Paint::Indexed(16)), rgb(0, 0, 0), "the cube's first");
            assert_eq!(look.ink(Paint::Indexed(231)), rgb(255, 255, 255), "the cube's last");
            assert_eq!(look.ink(Paint::Indexed(232)), rgb(8, 8, 8), "the first grey");
            assert_eq!(look.ink(Paint::Indexed(255)), rgb(238, 238, 238), "the last grey");
            assert_eq!(look.ink(Paint::Rgb(1, 2, 3)), rgb(1, 2, 3));
            assert_eq!(look.ink(Paint::Default), t.p.term_fg);
            assert_eq!(look.fill(Paint::Default), None, "the default ground shows through");
            assert_eq!(look.fill(Paint::Indexed(1)), Some(look.base(1)));
            assert!(look.ink(Paint::Dim(1)).a < 1.0, "dim ink is fainter");
        }
    }

    /// A palette whose every colour is distinct: entry `i` of the sixteen is grey `i`.
    pub(crate) fn palette() -> TermPalette {
        TermPalette {
            ansi: std::array::from_fn(|i| rgb(i as u8, i as u8, i as u8)),
            foreground: rgb(200, 201, 202),
            background: rgb(20, 21, 22),
            cursor: rgb(250, 100, 0),
            cursor_text: rgb(1, 2, 250),
            selection_background: rgb(40, 80, 120),
            selection_foreground: rgb(255, 255, 0),
        }
    }

    #[test]
    fn terminal_look_palette_paints_base_bright_ground_cursor_and_selection() {
        let p = palette();
        for t in both() {
            let look = TermLook::with_palette(t, Some(&p));
            for i in 0..16u8 {
                assert_eq!(look.ink(Paint::Indexed(i)), p.ansi[usize::from(i)], "base and bright {i}");
            }
            assert_eq!((look.ground, look.fg, look.cursor), (p.background, p.foreground, p.cursor));
            assert_eq!(look.ink(Paint::Default), p.foreground);
            assert_eq!(
                (look.cursor_text, look.selection, look.selection_text),
                (Some(p.cursor_text), p.selection_background, Some(p.selection_foreground))
            );
            assert_eq!(look.ink(Paint::Indexed(196)), rgb(255, 0, 0), "the cube is unchanged");
            assert_eq!(look.ink(Paint::Indexed(232)), rgb(8, 8, 8), "the grey ramp is unchanged");
            assert_eq!(look.ink(Paint::Rgb(1, 2, 3)), rgb(1, 2, 3), "truecolor is unchanged");
        }
    }

    #[test]
    fn terminal_look_without_a_palette_keeps_todays_colours_and_a_palette_changes_the_key() {
        for t in both() {
            let (plain, none) = (TermLook::new(t), TermLook::with_palette(t, None));
            assert_eq!(none.key(), plain.key());
            assert_eq!((none.ground, none.fg, none.cursor_text, none.selection_text), (t.p.code_bg, t.p.term_fg, None, None));
            let p = palette();
            let with = TermLook::with_palette(t, Some(&p));
            assert_ne!(with.key(), plain.key());
            let other = TermPalette { cursor: rgb(0, 255, 0), ..p };
            assert_ne!(TermLook::with_palette(t, Some(&other)).key(), with.key(), "one colour changed is another look");
            assert_eq!(TermLook::with_palette(t, Some(&palette())).key(), with.key());
        }
    }

    #[test]
    fn terminal_look_the_two_themes_differ_and_the_cell_is_whole_device_pixels() {
        let [light, dark] = both().map(TermLook::new);
        assert_ne!(light.base(1), dark.base(1));
        assert_ne!(light.key(), dark.key());
        for look in [&light, &dark] {
            assert!(look.cell_w > 0.0 && look.cell_h >= look.style.size);
            let device = look.cell_w * 2.0;
            assert!((device - device.round()).abs() < 1e-3, "{} points is whole pixels at 2x", look.cell_w);
            assert_eq!(look.style.line_height, look.cell_h);
        }
    }
}
