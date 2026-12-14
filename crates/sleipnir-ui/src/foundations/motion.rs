//! Motion, named by what moves. Under Reduce Motion Rune shortens curves and springs itself
//! (instant ones stay instant, long ones are capped to settle quickly), so components name a
//! token here and need no reduced variant of their own.
//!
//! The library's rules (the shell adopts them as its pieces move onto the library):
//!
//! - Hover and press fills land at once ([`INSTANT`]), set once at a window's root with
//!   `hover_motion_within`, not per element.
//! - What a hover reveals (a copy button, keycaps, a menu chevron) fades in over
//!   [`HOVER_REVEAL`].
//! - Menus, popovers and tooltips open at once; dialogs grow from [`DIALOG_FROM`] on
//!   [`OVERLAY`].
//! - Panels (sidebar, side region, splits) slide on [`PANEL`], with no bounce.
//! - A glyph or word that swaps in place (send ↔ stop, copy ↔ tick) goes on [`SWAP_IN`] and
//!   leaves on [`SWAP_OUT`].
//! - Nothing bounces, and nothing moves when only content changes.
//! - A card stack's cards glide ([`GLIDE`]): paging slides the next card in [`PAGE_SHIFT`] on
//!   [`PAGE`]; a closed card drops [`DROP_SHIFT`] to [`STACK_SCALE`] and fades on [`DROP`] while
//!   the next rises [`RISE_SHIFT`] from [`STACK_SCALE`] on [`PAGE`]; a card on an empty stage
//!   fades in, rising [`ARRIVE_SHIFT`] from [`ARRIVE_SCALE`], on [`ARRIVE`]. The stack's state
//!   never waits for any of these.

use rune::{Anim, Curve, Easing, Spring};

/// Hover and press fills, menus opening.
pub const INSTANT: Anim = Anim::INSTANT;
/// A control revealed by hover or focus fading in.
pub const HOVER_REVEAL: Anim = Anim::new(Curve::tween(0.15, Easing::EASE));
/// A control changing state: a switch's thumb, a checkbox's mark (the kit's `motion.control`).
pub const CONTROL: Spring = Spring::new(0.2, 0.0);
/// A dialog or sheet opening and closing (the kit's `motion.overlay`).
pub const OVERLAY: Spring = Spring::new(OVERLAY_SECS, 0.0);
/// How long an overlay takes to arrive, and a sheet or scrim to leave (out is quicker).
const OVERLAY_SECS: f32 = 0.24;
const OVERLAY_OUT_SECS: f32 = 0.2;
/// opencode's slide (`cubic-bezier(0.2, 0.8, 0.2, 1)`): quick off the edge, settling softly.
const SLIDE: Easing = Easing::cubic(0.2, 0.8, 0.2, 1.0);
/// A sheet sliding in from its edge, and out again.
pub const SHEET_IN: Curve = Curve::tween(OVERLAY_SECS, SLIDE);
pub const SHEET_OUT: Curve = Curve::tween(OVERLAY_OUT_SECS, SLIDE);
/// A scrim fading in under an overlay (ease-out), and out (ease-in).
pub const SCRIM_IN: Curve = Curve::tween(OVERLAY_SECS, Easing::EASE_OUT);
pub const SCRIM_OUT: Curve = Curve::tween(OVERLAY_OUT_SECS, Easing::EASE_IN);
/// The scale a dialog grows from as it fades in.
pub const DIALOG_FROM: f32 = 0.96;
/// A panel sliding, a section folding (the kit's `motion.disclosure`).
pub const PANEL: Spring = Spring::new(0.3, 0.0);
/// A glyph or word arriving in place of another.
pub const SWAP_IN: Spring = Spring::new(0.2, 0.0);
/// The glyph or word it replaces leaving.
pub const SWAP_OUT: Spring = Spring::new(0.14, 0.0);
/// How long the pointer rests on something before its preview or peek opens.
pub const HOVER_INTENT: f32 = 0.08;
/// One element flying between two places (a shared-element flight, hex's `FLY`).
pub const FLY: Spring = Spring::new(0.42, 0.0);

/// The glide (`cubic-bezier(0.32, 0.72, 0, 1)`): off quickly, settling long and soft.
pub const GLIDE: Easing = Easing::cubic(0.32, 0.72, 0.0, 1.0);
/// A card stack paging, and the card behind a closed one coming forward.
pub const PAGE: Curve = Curve::tween(0.3, GLIDE);
/// A closed card dropping away.
pub const DROP: Curve = Curve::tween(0.2, GLIDE);
/// A card arriving on an empty stage.
pub const ARRIVE: Curve = Curve::tween(0.42, GLIDE);
/// How far (points) the next card slides in from the side it is paged to.
pub const PAGE_SHIFT: f32 = 32.0;
/// How far a closed card drops.
pub const DROP_SHIFT: f32 = 10.0;
/// How far the card behind a closed one rises.
pub const RISE_SHIFT: f32 = 8.0;
/// How far a card arriving on an empty stage rises.
pub const ARRIVE_SHIFT: f32 = 12.0;
/// The scale a closed card drops to, and the card behind it rises from.
pub const STACK_SCALE: f32 = 0.97;
/// The scale a card arriving on an empty stage grows from.
pub const ARRIVE_SCALE: f32 = 0.98;

/// Every token, named, for the gallery and docs: `(name, what moves, seconds)`.
pub const TOKENS: [(&str, &str, f32); 12] = [
    ("INSTANT", "Hover and press fills, menus opening", 0.0),
    ("HOVER_REVEAL", "What hover or focus reveals, fading in", 0.15),
    ("CONTROL", "A switch's thumb, a checkbox's mark", 0.2),
    ("OVERLAY", "A dialog or sheet opening", 0.24),
    ("PANEL", "A panel sliding, a section folding", 0.3),
    ("SWAP_IN", "A glyph or word arriving in place", 0.2),
    ("SWAP_OUT", "The glyph or word it replaces leaving", 0.14),
    ("HOVER_INTENT", "Rest before a preview or peek opens", 0.08),
    ("FLY", "One element flying between two places", 0.42),
    ("PAGE", "A card stack paging", 0.3),
    ("DROP", "A closed card dropping away", 0.2),
    ("ARRIVE", "A card arriving on an empty stage", 0.42),
];
