//! The chrome derived from a terminal theme: a port of ZenTerm's `ChromeThemeDeriver` (MIT,
//! Praxis Labs; credited in `NOTICE`). The window's colours all come from the terminal's: the
//! text on the accent, how strong the foreground's tints are, the raised fills of each float
//! tier, the shadow strength per tier, and each hue deepened until white text holds on it.

use super::ghostty::{Ghostty, Rgb};

/// A float's tier, as ZenTerm's `FloatShadow.Tier` sets its depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Overlay,
    Float,
    Modal,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::Overlay, Tier::Float, Tier::Modal];

    /// How far (L*) the shadow should darken the ground under it.
    fn darkening(self) -> f64 {
        match self {
            Tier::Overlay => 7.0,
            Tier::Float => 12.0,
            Tier::Modal => 18.0,
        }
    }

    /// How far (L*) its fill lifts from the ground: the tier most often stacked lifts most.
    fn lightening(self) -> f64 {
        match self {
            Tier::Overlay => 7.0,
            Tier::Float => 5.0,
            Tier::Modal => 3.0,
        }
    }

    /// The shadow's alpha at most: a dark ground can't show the darkening without a halo.
    fn max_alpha(self) -> f64 {
        match self {
            Tier::Overlay => 0.18,
            Tier::Float => 0.30,
            Tier::Modal => 0.38,
        }
    }
}

/// A fixed anchor for [`fill_scale`], so adding a theme doesn't reweigh the others.
const REFERENCE_SEPARATION: f64 = 0.714;
/// WCAG AA's floor for body text: a solid chip's white glyph holds it on its tile.
pub const SOLID_GLYPH_CONTRAST: f64 = 4.5;
/// A dark float lifts at most this share of the way toward its ink (the foreground).
pub const INK_CLEARANCE: f64 = 0.5;
/// A chip stands a step above the floats.
const CHIP_LIGHTENING: f64 = 12.0;
/// Lifts fills and tints; above `1 / INK_BOOST` a level is opaque.
pub const INK_BOOST: f64 = 1.15;

/// What the chrome is painted from.
#[derive(Clone, Debug, PartialEq)]
pub struct Chrome {
    pub background: Rgb,
    pub foreground: Rgb,
    pub accent: Rgb,
    /// The text on the accent: the ground or the foreground, whichever contrasts more.
    pub on_accent: Rgb,
    pub info: Rgb,
    pub warning: Rgb,
    pub destructive: Rgb,
    pub positive: Rgb,
    /// How much the foreground's tints are strengthened (1 to 1.8): more when the ground and
    /// text sit close.
    pub fill_scale: f64,
    /// The shadow alpha of each tier, in [`Tier::ALL`]'s order.
    pub shadow_alpha: [f64; 3],
    /// The raised fill of each tier, in [`Tier::ALL`]'s order.
    pub raised: [Rgb; 3],
    pub chip_raised: Rgb,
    /// Each of the sixteen deepened until white text holds 4.5:1 on it.
    pub deepened: [Rgb; 16],
}

impl Chrome {
    pub fn derive(t: &Ghostty) -> Chrome {
        let accent = t.accent();
        Chrome {
            background: t.background,
            foreground: t.foreground,
            accent,
            on_accent: on_accent(accent, t),
            info: t.ansi[super::ghostty::slot::BLUE],
            warning: t.ansi[super::ghostty::slot::YELLOW],
            destructive: t.ansi[super::ghostty::slot::RED],
            positive: t.ansi[super::ghostty::slot::GREEN],
            fill_scale: fill_scale(t),
            shadow_alpha: Tier::ALL.map(|tier| shadow_alpha(t.background, tier)),
            raised: Tier::ALL.map(|tier| raised_fill(t, tier.lightening())),
            chip_raised: raised_fill(t, CHIP_LIGHTENING),
            deepened: t.ansi.map(deepened),
        }
    }

    /// A tint of the foreground at `alpha`, strengthened by the fill scale.
    pub fn fill_alpha(&self, alpha: f64) -> f64 {
        (alpha * INK_BOOST * self.fill_scale).min(1.0)
    }
}

pub fn on_accent(accent: Rgb, t: &Ghostty) -> Rgb {
    if contrast(t.background, accent) >= contrast(t.foreground, accent) { t.background } else { t.foreground }
}

/// WCAG's contrast ratio.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn channels(c: Rgb) -> [f64; 3] {
    [c.r, c.g, c.b].map(f64::from)
}

/// WCAG's relative luminance of 0–255 channels.
fn luminance_of(ch: [f64; 3]) -> f64 {
    let lin = ch.map(|v| {
        let c = v / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]
}

fn luminance(c: Rgb) -> f64 {
    luminance_of(channels(c))
}

/// CIE L* of a relative luminance.
fn lightness_of(y: f64) -> f64 {
    let f = if y > 216.0 / 24389.0 { y.cbrt() } else { (24389.0 / 27.0 * y + 16.0) / 116.0 };
    116.0 * f - 16.0
}

pub fn lightness(c: Rgb) -> f64 {
    lightness_of(luminance(c))
}

/// The formula ZenTerm's `isDark` uses.
fn perceived(c: Rgb) -> f64 {
    0.299 * f64::from(c.r) / 255.0 + 0.587 * f64::from(c.g) / 255.0 + 0.114 * f64::from(c.b) / 255.0
}

pub fn is_dark(c: Rgb) -> bool {
    perceived(c) <= 0.5
}

pub fn fill_scale(t: &Ghostty) -> f64 {
    let separation = (perceived(t.foreground) - perceived(t.background)).abs();
    if separation <= 0.01 {
        return 1.8;
    }
    (REFERENCE_SEPARATION / separation).clamp(1.0, 1.8)
}

/// How far (L*) black at `alpha` darkens `ground`.
fn darkening(ground: Rgb, alpha: f64) -> f64 {
    lightness(ground) - lightness_of(luminance_of(channels(ground).map(|v| v * (1.0 - alpha))))
}

pub fn shadow_alpha(ground: Rgb, tier: Tier) -> f64 {
    let (cap, goal) = (tier.max_alpha(), tier.darkening());
    if darkening(ground, cap) < goal {
        return cap;
    }
    let (mut low, mut high) = (0.0, cap);
    for _ in 0..60 {
        let mid = (low + high) / 2.0;
        if darkening(ground, mid) < goal {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

/// `a` at share `t` over `b` (`t` 1 is `a`), rounded per channel.
pub fn blend(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let mix = |x: u8, y: u8| (f64::from(x) * t + f64::from(y) * (1.0 - t)).round().clamp(0.0, 255.0) as u8;
    Rgb::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
}

/// `hue` darkened toward black, the least, until white text reaches 4.5:1 on it.
pub fn deepened(hue: Rgb) -> Rgb {
    (0..100)
        .map(|step| blend(Rgb::BLACK, hue, f64::from(step) / 100.0))
        .find(|tile| contrast(Rgb::WHITE, *tile) >= SOLID_GLYPH_CONTRAST)
        .unwrap_or(Rgb::BLACK)
}

/// The ground lifted by `steps` of L*: toward the foreground on a dark ground (at most half
/// the way, so ink stays readable on it), toward white on a light one.
pub fn raised_fill(t: &Ghostty, steps: f64) -> Rgb {
    let ground = t.background;
    let dark = is_dark(ground);
    let toward = if dark { t.foreground } else { Rgb::WHITE };
    let available = lightness(toward) - lightness(ground);
    if available <= 0.0 {
        return ground;
    }
    let goal = steps.min(if dark { available * INK_CLEARANCE } else { available });
    if available <= goal {
        return toward;
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (low + high) / 2.0;
        if lightness(blend(toward, ground, mid)) - lightness(ground) < goal {
            low = mid;
        } else {
            high = mid;
        }
    }
    blend(toward, ground, high)
}
