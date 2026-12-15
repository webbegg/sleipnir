//! LastTurn: above the home stage's prompt, the person's last message as a bubble and, under
//! it, the first mate's one-line reply (or "Working" while its turn runs).
//!
//! ```ignore
//! LastTurn::new("last", &s.last_prompt).width(stage_w).reply(s.last_reply.clone()).build(t)
//! ```
//!
//! - **Cut**: the bubble shows at most [`BUBBLE_LINES`] lines and the reply one, each cut at
//!   the last whole word that fits at [`width`](LastTurn::width), with an ellipsis
//!   ([`cut_words`]). A word longer than the line is cut inside it, as nothing else fits.
//! - **Look**: the bubble is [`TextRole::Body`] on `layer_02` with [`RADIUS`]`.xl` corners at
//!   the end of the line, as the chat's bubble; the reply is muted body text at the start.
//! - **Accessibility**: the cut is visual. The bubble is a `group` named "You: " and every
//!   word; the reply a `status` named by every word of it, or "Working".
//!
//! Keyed `<key>`, `<key>-bubble`, `<key>-text` and `<key>-reply`.

use std::borrow::Cow;

use rune::text::RichLayoutOptions;
use rune::{El, TextStyle, col, row, text};
use sleipnir_i18n::t;
use sleipnir_ui::foundations::{RADIUS, SPACE, TextRole, Theme};

use crate::READING_W;

/// The most lines the bubble shows.
pub const BUBBLE_LINES: usize = 3;
/// What ends a cut.
pub const ELLIPSIS: &str = "…";
/// The bubble's padding, sideways and up and down.
const PAD_X: f32 = SPACE.md;
const PAD_Y: f32 = SPACE.sm;
/// The share of the width the bubble takes at most.
const LANE: f32 = 0.82;

/// How many lines `text` takes at `width` in `font`, wrapping at words.
pub fn lines(text: &str, width: f32, font: TextStyle) -> usize {
    let (_, height) = rune::text::measure_with(text, &[], font, Some(width.max(1.0)), RichLayoutOptions::new());
    ((height / font.line_px()).round() as usize).max(1)
}

/// `text` as it fits in `max` lines at `width`: whole, or cut after the last whole word that
/// leaves room for an [`ELLIPSIS`].
pub fn cut_words(text: &str, width: f32, font: TextStyle, max: usize) -> Cow<'_, str> {
    let fits = |s: &str| lines(s, width, font) <= max;
    if fits(text) {
        return Cow::Borrowed(text);
    }
    // Where each word ends; the longest run of them that fits with the ellipsis is the cut,
    // found by halving (more words never take fewer lines).
    let ends: Vec<usize> = text.char_indices().filter(|&(i, c)| c == ' ' && i > 0 && !text[..i].ends_with(' ')).map(|(i, _)| i).collect();
    let with = |end: usize| format!("{}{ELLIPSIS}", &text[..end]);
    let (mut lo, mut hi) = (0, ends.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&with(ends[mid - 1])) { lo = mid } else { hi = mid - 1 }
    }
    if lo > 0 {
        return Cow::Owned(with(ends[lo - 1]));
    }
    // Not even the first word fits: cut inside it.
    let mut cut = String::new();
    for c in text.chars() {
        let next = format!("{cut}{c}{ELLIPSIS}");
        if !fits(&next) {
            break;
        }
        cut.push(c);
    }
    Cow::Owned(format!("{cut}{ELLIPSIS}"))
}

enum Said {
    Working,
    Reply(String),
}

/// `LastTurn::new("last", prompt).reply(words).build(t)`.
pub struct LastTurn {
    key: String,
    prompt: String,
    said: Said,
    width: f32,
}

impl LastTurn {
    pub fn new(key: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self { key: key.into(), prompt: prompt.into(), said: Said::Working, width: READING_W }
    }

    /// The width the turn lays out in (the stage's column; [`READING_W`] unless set).
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    /// The first mate's reply.
    pub fn reply(mut self, words: impl Into<String>) -> Self {
        self.said = Said::Reply(words.into());
        self
    }

    /// The first mate's turn is running.
    pub fn working(mut self) -> Self {
        self.said = Said::Working;
        self
    }

    pub fn build(self, t: Theme) -> El {
        let Self { key, prompt, said, width } = self;
        let font = t.font(TextRole::Body);
        let lane = width * LANE;
        let shown = cut_words(&prompt, lane - 2.0 * PAD_X, font, BUBBLE_LINES).into_owned();
        let bubble = col()
            .key(format!("{key}-bubble"))
            .role("group")
            .label(format!("{}: {prompt}", t!("chat.you")))
            .max_w(lane)
            .px(PAD_X)
            .py(PAD_Y)
            .radius(RADIUS.xl)
            .fill(t.k.c.layer_02)
            .child(text(shown).key(format!("{key}-text")).font(font).color(t.text()).wrap().a11y_hidden());
        let (name, words) = match said {
            Said::Working => (t!("chat.tail.working").to_owned(), format!("{}{ELLIPSIS}", t!("chat.tail.working"))),
            Said::Reply(r) => {
                let words = cut_words(&r, width, font, 1).into_owned();
                (r, words)
            }
        };
        let reply =
            row().key(format!("{key}-reply")).role("status").label(name).w_full().child(text(words).font(font).color(t.muted()).a11y_hidden());
        col().key(key).w(width).gap(SPACE.sm).child(row().w_full().justify_end().child(bubble)).child(reply)
    }
}

#[cfg(test)]
mod tests;
