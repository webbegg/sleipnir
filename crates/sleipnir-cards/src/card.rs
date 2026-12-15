//! ResponseCard: draws a [`Card`] document, and [`Picks`], the small machine the app keeps
//! beside it.
//!
//! ```ignore
//! ResponseCard::<App>::new("card", &app.card)
//!     .images(&app.images)
//!     .picks(&app.picks, |s: &mut App| &mut s.picks)
//!     .on_send(|s: &mut App, action, answers, _| s.send(action, answers))
//!     .on_close(|s: &mut App, card, _| s.close(card))
//!     .build(t)
//! ```
//!
//! - **Head**: a chip (decision, note, attention: neutral, attention in the warning ink), the
//!   title, and at the end of the row a close button ("Close card") on notes, attentions and past
//!   cards; a decision leaves only by one of its actions. Pressing close calls `on_close(card
//!   id)` and nothing else. Under the title, the revision line and the "You asked" line.
//! - **Revision**: a card with a `revision` reads "Revised · v{n}" with a 2 point accent bar
//!   beside each block in `new`; when more than half of the top-level blocks are new it reads
//!   "Rewritten · v{n}" and draws no bars. A card without one has no line.
//! - **Body**: the blocks in order: answer, paragraph, figure, `details` (folded until opened,
//!   the app's [`Picks`] holds which are open) and questions, which arrive unpicked with the
//!   recommended option marked. A picture the [`ImageSource`] cannot find draws a placeholder
//!   in the box its size gives, scaled down to the card's width.
//! - **Foot**: the [`FactStrip`], then the footer: how many questions are
//!   answered and the actions. Picks send nothing. Pressing any action calls `on_send(action id,
//!   answers)`, `answers` in `outcome.answers`'s shape holding what is picked so far. A `required`
//!   question left unanswered marks off the primary action only (dimmed, still a Tab stop, its
//!   reason its description and tooltip); the others stay pressable; no primary, nothing is
//!   marked off.
//! - **Past**: a card with an `outcome` is read-only: a PAST strip, the submitted answers, the
//!   actions inert with the chosen one marked, and close.
//!
//! Stateless: the app holds a [`Picks`] and gives the card a way to reach it. Keyed `<key>`;
//! `-chip`, `-title`, `-close`, `-revision`, `-asked` (`-asked-text`), `-past` (`-past-label`,
//! `-past-at`), `-block-<id>`, `-bar-<id>`, `-fig-<id>`, `-details-<id>`, `-q-<id>`, `-facts`,
//! `-footer`, `-count`, `-action-<id>`. Strings: `cards.*`.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::rc::Rc;

use rune::{El, Tx, col, row};
use sleipnir_i18n::t;
use sleipnir_ui::elements::{ControlSize, IconButton, IconButtonVariant, Tag};
use sleipnir_ui::foundations::{Elevation, RADIUS, SPACE, TextRole, Theme, Tone};
use sleipnir_ui::icons;

use crate::doc::{Answer, Card, Chip};
use crate::facts::FactStrip;
use crate::images::{ImageSource, NoImages};

mod blocks;
mod figures;
mod footer;
mod picks;
mod questions;

pub use picks::Picks;

/// The card's default width in points; a picture scales down to fit inside it.
pub const WIDTH: f32 = 560.0;
/// The card's sides and top.
const PAD: f32 = SPACE.xl;
/// How far a revision's bar sits left of its block.
const GUTTER: f32 = SPACE.md;

/// How a card reaches the app's [`Picks`].
type Access<S> = Rc<dyn for<'a> Fn(&'a mut S) -> &'a mut Picks>;
type OnSend<S> = Rc<dyn Fn(&mut S, &str, BTreeMap<String, Answer>, &mut Tx)>;
type OnClose<S> = Rc<dyn Fn(&mut S, &str, &mut Tx)>;

/// What every part of one card is drawn with.
struct Ctx<'a, S: 'static> {
    t: Theme<'a>,
    key: &'a str,
    images: &'a dyn ImageSource,
    /// The room a block has: the card's width less its sides.
    width: f32,
    picks: &'a Picks,
    access: Option<&'a Access<S>>,
    /// The answers a past card was submitted with.
    past: Option<&'a BTreeMap<String, Answer>>,
}

/// `ResponseCard::<App>::new("card", &card).picks(&picks, |s| &mut s.picks).on_send(..).build(t)`.
pub struct ResponseCard<'a, S: 'static> {
    key: String,
    card: &'a Card,
    images: &'a dyn ImageSource,
    width: f32,
    picks: Option<(&'a Picks, Access<S>)>,
    send: Option<OnSend<S>>,
    close: Option<OnClose<S>>,
    state: PhantomData<fn(&mut S)>,
}

impl<'a, S: 'static> ResponseCard<'a, S> {
    pub fn new(key: impl Into<String>, card: &'a Card) -> Self {
        Self { key: key.into(), card, images: &NoImages, width: WIDTH, picks: None, send: None, close: None, state: PhantomData }
    }

    /// The card's width in points (default [`WIDTH`]).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// What resolves the card's pictures (default: none, every picture a placeholder).
    pub fn images(mut self, images: &'a dyn ImageSource) -> Self {
        self.images = images;
        self
    }

    /// The app's [`Picks`] for this card and how to reach it in the app's state. Without it
    /// options, fields and `details` only show.
    pub fn picks(mut self, picks: &'a Picks, access: impl for<'b> Fn(&'b mut S) -> &'b mut Picks + 'static) -> Self {
        self.picks = Some((picks, Rc::new(access)));
        self
    }

    /// An action was pressed: its id, and what is picked so far in `outcome.answers`'s shape.
    pub fn on_send(mut self, f: impl Fn(&mut S, &str, BTreeMap<String, Answer>, &mut Tx) + 'static) -> Self {
        self.send = Some(Rc::new(f));
        self
    }

    /// The close button was pressed, with the card's id. Nothing is sent.
    pub fn on_close(mut self, f: impl Fn(&mut S, &str, &mut Tx) + 'static) -> Self {
        self.close = Some(Rc::new(f));
        self
    }

    pub fn build(self, t: Theme) -> El {
        let Self { key, card, images, width, picks, send, close, .. } = self;
        let empty = Picks::new();
        let (shown, access) = match &picks {
            Some((p, a)) => (*p, Some(a)),
            None => (&empty, None),
        };
        let past = card.outcome.as_ref().map(|o| &o.answers);
        let cx = Ctx { t, key: &key, images, width: (width - 2.0 * PAD).max(0.0), picks: shown, access, past };
        let c = &t.k.c;

        let mut root = col()
            .key(key.clone())
            .role("group")
            .label(card.title.clone())
            .w(width)
            .fill(c.layer_01)
            .radius(RADIUS.xl)
            .border(t.hair, t.border_muted())
            .border_layout()
            .clip_rounded(RADIUS.xl);
        if let Some(o) = &card.outcome {
            root = root.child(past_strip(t, &key, &o.at));
        }
        root = root.child(body(&cx, card, close.as_ref()));
        if let Some(facts) = &card.facts {
            root = root.child(footer::facts_band(t, &key, FactStrip::new(format!("{key}-facts"), facts).build(t)));
        }
        if let Some(foot) = footer::footer(&cx, card, send.as_ref()) {
            root = root.child(foot);
        }
        t.elevate(root, Elevation::Raised)
    }
}

/// The PAST strip over a card that was answered, with when.
fn past_strip(t: Theme, key: &str, at: &str) -> El {
    row()
        .key(format!("{key}-past"))
        .w_full()
        .px(PAD)
        .py(SPACE.sm)
        .gap(SPACE.sm)
        .center_y()
        .fill(t.k.c.layer_02)
        // Rune's sides are [top, right, bottom, left]: a rule under the strip.
        .border_sides([0.0, 0.0, t.hair, 0.0], t.border_muted())
        .border_layout()
        .child(t.typeset(TextRole::Group, t!("cards.past")).key(format!("{key}-past-label")).color(t.muted()))
        .child(t.typeset(TextRole::Meta, at).key(format!("{key}-past-at")).truncate().shrink())
}

/// Head, the revision and You asked lines, and the blocks.
fn body<S: 'static>(cx: &Ctx<S>, card: &Card, close: Option<&OnClose<S>>) -> El {
    let (t, key) = (cx.t, cx.key);
    let mut body = col().key(format!("{key}-body")).w_full().px(PAD).pt(PAD).pb(SPACE.lg).gap(SPACE.lg);
    body = body.child(head(cx, card, close));
    let mut notes = col().w_full().gap(SPACE.xs);
    let mut any = false;
    if let Some(line) = revision_line(card) {
        notes = notes.child(t.typeset(TextRole::Description, line).key(format!("{key}-revision")).color(t.accent()));
        any = true;
    }
    if let Some(asked) = &card.you_asked {
        let label = t.typeset(TextRole::Meta, t!("cards.you_asked")).key(format!("{key}-asked-label")).color(t.faint());
        let text = t.typeset(TextRole::Description, asked.clone()).key(format!("{key}-asked-text")).wrap().grow(1.0).shrink().min_w(0.0);
        notes = notes.child(row().key(format!("{key}-asked")).w_full().gap(SPACE.sm).child(label).child(text));
        any = true;
    }
    if any {
        body = body.child(notes);
    }
    let new = new_blocks(card);
    for b in &card.blocks {
        body = body.child(blocks::block(cx, b, new.contains(&b.id())));
    }
    body
}

/// The ids of the blocks that carry a bar: those `revision.new` names, unless more than half of
/// the top-level blocks are new.
fn new_blocks(card: &Card) -> Vec<&str> {
    match &card.revision {
        Some(r) if !rewritten(card) => r.new.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    }
}

/// Whether more than half of the top-level blocks are new.
fn rewritten(card: &Card) -> bool {
    card.revision.as_ref().is_some_and(|r| r.new.len() * 2 > card.blocks.len())
}

fn revision_line(card: &Card) -> Option<String> {
    let r = card.revision.as_ref()?;
    Some(if rewritten(card) { t!("cards.rewritten", number = r.number) } else { t!("cards.revised", number = r.number) })
}

/// The chip, the title and, where the card may be put away, the close button.
fn head<S: 'static>(cx: &Ctx<S>, card: &Card, close: Option<&OnClose<S>>) -> El {
    let (t, key) = (cx.t, cx.key);
    let (word, tone) = match card.chip() {
        Chip::Decision => (t!("cards.chip.decision"), Tone::Neutral),
        Chip::Note => (t!("cards.chip.note"), Tone::Neutral),
        Chip::Attention => (t!("cards.chip.attention"), Tone::Warning),
    };
    let title = t.typeset(TextRole::Display, card.title.clone()).key(format!("{key}-title")).wrap().grow(1.0).shrink().min_w(0.0);
    let mut head = row()
        .key(format!("{key}-head"))
        .w_full()
        .gap(SPACE.md)
        .items_start()
        .child(Tag::new(word).tone(tone).build(t).key(format!("{key}-chip")).mt(SPACE.xs))
        .child(title);
    // A decision leaves only by one of its actions.
    if card.chip() != Chip::Decision || card.outcome.is_some() {
        let name = t!("cards.close");
        let mut button =
            IconButton::new(&icons::CLOSE_SMALL).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label(name).help(name);
        if let Some(close) = close {
            let (close, id) = (close.clone(), card.id.clone());
            button = button.on_press(move |s: &mut S, tx: &mut Tx| close(s, &id, tx));
        }
        head = head.child(button.build(t.k).key(format!("{key}-close")));
    }
    head
}

#[cfg(test)]
mod tests;
