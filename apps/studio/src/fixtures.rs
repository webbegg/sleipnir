//! Studio's fixture data: the cards on its stage, read from `fixtures/*.json` by
//! [`Card::parse`] (so a document the schema refuses fails the tests, not the stage), and the
//! small generated pictures the merge card's Before and After resolve to.

use rune::Pixels;
use sleipnir_cards::doc::Card;
use sleipnir_cards::images::Images;

/// Each fixture card by name: its JSON.
const CARDS: &[(&str, &str)] = &[
    ("note", include_str!("../fixtures/note.json")),
    ("decision", include_str!("../fixtures/decision.json")),
    ("merge", include_str!("../fixtures/merge.json")),
    ("revised", include_str!("../fixtures/revised.json")),
    ("attention", include_str!("../fixtures/attention.json")),
    ("summary", include_str!("../fixtures/summary.json")),
    ("past", include_str!("../fixtures/past.json")),
];

/// The names of the fixture cards.
pub fn names() -> impl Iterator<Item = &'static str> {
    CARDS.iter().map(|(name, _)| *name)
}

/// Fixture card `name`; none for a name Studio has no fixture for, or a document the schema
/// refuses (the tests read every one, so that is caught before it ships).
pub fn card(name: &str) -> Option<Card> {
    let (_, json) = CARDS.iter().find(|(n, _)| *n == name)?;
    Card::parse(json).ok()
}

/// What a fixture card is refused for, if it is: for the tests.
pub fn problem(name: &str) -> Option<String> {
    let (_, json) = CARDS.iter().find(|(n, _)| *n == name)?;
    Card::parse(json).err().map(|e| e.to_string())
}

/// The picture size the fixtures are drawn at, in pixels: each shows at the size its card's
/// `width` and `height` give, scaled to fit.
const SHOT: (u32, u32) = (96, 60);

/// The pictures the merge card names: a page before the fix (ember, broken) and after it (ice).
pub fn images() -> Images {
    let mut images = Images::new();
    images.insert("login-before", shot([0x2a, 0x1c, 0x1a], [0xff, 0xa2, 0x57]));
    images.insert("login-after", shot([0x10, 0x1c, 0x24], [0x7f, 0xdc, 0xff]));
    images
}

/// A page-like picture: a gradient from `from` at the top to a dark `to`, a header bar and a
/// button in `to`.
fn shot(from: [u8; 3], to: [u8; 3]) -> Pixels {
    let (w, h) = SHOT;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let t = y as f32 / (h - 1) as f32;
            let mix = |a: u8, b: u8, t: f32| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) as u8;
            let header = y < 8;
            let button = (32..64).contains(&x) && (38..48).contains(&y);
            let px = if header || button { to } else { [mix(from[0], 0x08, t), mix(from[1], 0x0a, t), mix(from[2], 0x10, t)] };
            rgba.extend([px[0], px[1], px[2], 255]);
        }
    }
    Pixels::from_rgba(w, h, rgba)
}
