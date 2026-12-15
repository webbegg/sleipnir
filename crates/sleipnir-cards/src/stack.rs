//! CardStack: one card shown at a time over the stage, with peeks of the next two behind it and
//! a pager. [`Stack`] is the machine the app keeps beside it.
//!
//! ```ignore
//! CardStack::<App>::new("stack", &app.stack)
//!     .card(|id| app.card(id).build(t))
//!     .on_page_prev(|s: &mut App, _| { s.stack.page_prev(); })
//!     .on_page_next(|s: &mut App, _| { s.stack.page_next(); })
//!     .build(t)
//! ```
//!
//! - **Card**: the app draws the shown card (the closure gets its id), a [`ResponseCard`]
//!   usually. Only the shown card is built.
//! - **Peeks**: the next two cards behind it, plain surfaces a step smaller each
//!   ([`STACK_SCALE`]) and a step lower, hidden from assistive technology.
//! - **Pager**: previous, `n / m` in mono, next. The arrows are named "Previous card" and "Next
//!   card" and disabled at the ends; the one that leads toward an unread card carries an accent
//!   dot (and the description "An unread card is this way"). Beside them one badge reads "{n}
//!   new" while any card is unread, until each is paged to.
//! - **Events**: pressing an arrow calls `on_page_prev` or `on_page_next`; the app pages the
//!   [`Stack`] there, and from its commands bound to [`PAGE_PREV_KEYS`] and [`PAGE_NEXT_KEYS`].
//!   State is final the moment an event is handled; the motion only follows it.
//! - **Motion** (named tokens in `sleipnir_ui::foundations::motion`), chosen from
//!   [`Stack::last_move`] when a card is added to the tree: paging slides the next card in from
//!   the arrow's side by [`PAGE_SHIFT`] on [`PAGE`]; after a close the next rises [`RISE_SHIFT`]
//!   from [`STACK_SCALE`] on [`PAGE`]; a card on an empty stage fades in rising [`ARRIVE_SHIFT`]
//!   from [`ARRIVE_SCALE`] on [`ARRIVE`]. Rune takes what a leaving card does from how it was
//!   last built, before the event that removes it is known, so every card leaves as a closed one
//!   does: dropping [`DROP_SHIFT`] to [`STACK_SCALE`] and fading on [`DROP`]. Rune shortens all of
//!   this under Reduce Motion; the stack adds nothing of its own.
//!
//! Keyed `<key>`; `-stage`, `-card-<id>` (around the app's card), `-peek-<i>` (1 and 2),
//! `-pager`, `-prev`, `-prev-dot`, `-count`, `-next`, `-next-dot`, `-new`. Strings: `cards.stack.*`.
//!
//! [`ResponseCard`]: crate::card::ResponseCard

use std::rc::Rc;

use rune::{Curve, El, Transition, Tx, col, el, row};
use sleipnir_i18n::t;
use sleipnir_ui::elements::{ControlSize, IconButton, IconButtonVariant, Tag};
use sleipnir_ui::foundations::motion::{ARRIVE, ARRIVE_SCALE, ARRIVE_SHIFT, DROP, DROP_SHIFT, PAGE, PAGE_SHIFT, RISE_SHIFT, STACK_SCALE};
use sleipnir_ui::foundations::{RADIUS, SPACE, TextRole, Theme, Tone};
use sleipnir_ui::icons;
use sleipnir_ui::motion::presence;

mod machine;

pub use machine::{Move, PEEKS, Stack};

/// The keys that page to the previous card: Shift+[ arrives as `[` or as `{`.
pub const PAGE_PREV_KEYS: &str = "mod+shift+[, mod+{";
/// The keys that page to the next card.
pub const PAGE_NEXT_KEYS: &str = "mod+shift+], mod+}";

/// The card's default width in points (a [`ResponseCard`](crate::card::ResponseCard)'s).
pub const WIDTH: f32 = crate::card::WIDTH;
/// How far below the one in front each peek shows.
const PEEK_STEP: f32 = SPACE.sm;
/// A peek's height: more than shows, the card covers the rest.
const PEEK_H: f32 = SPACE.xxl;
/// The accent dot on an arrow, and how far it sits out past the button's corner, clear of the
/// chevron.
const DOT: f32 = 6.0;
const DOT_INSET: f32 = -DOT / 2.0;
/// Between the stage and the pager, and between the pager's parts.
const GAP: f32 = SPACE.md;

type OnPage<S> = Rc<dyn Fn(&mut S, &mut Tx)>;
type Face<'a> = Box<dyn Fn(&str) -> El + 'a>;

/// `CardStack::<App>::new("stack", &stack).card(|id| ..).on_page_next(..).build(t)`.
pub struct CardStack<'a, S: 'static> {
    key: String,
    stack: &'a Stack,
    width: f32,
    card: Option<Face<'a>>,
    prev: Option<OnPage<S>>,
    next: Option<OnPage<S>>,
}

impl<'a, S: 'static> CardStack<'a, S> {
    pub fn new(key: impl Into<String>, stack: &'a Stack) -> Self {
        Self { key: key.into(), stack, width: WIDTH, card: None, prev: None, next: None }
    }

    /// The stack's width in points, the cards' (default [`WIDTH`]).
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Draws the shown card, given its id. Called for that card only.
    pub fn card(mut self, f: impl Fn(&str) -> El + 'a) -> Self {
        self.card = Some(Box::new(f));
        self
    }

    /// The previous arrow was pressed: the app pages the [`Stack`].
    pub fn on_page_prev(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.prev = Some(Rc::new(f));
        self
    }

    /// The next arrow was pressed: the app pages the [`Stack`].
    pub fn on_page_next(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.next = Some(Rc::new(f));
        self
    }

    /// The stack; with no cards it is an empty, keyed column (the app draws its empty stage).
    pub fn build(self, t: Theme) -> El {
        let Self { key, stack, width, card, prev, next } = self;
        let root = col().key(key.clone()).role("group").label(t!("cards.stack.label")).w(width).items_center().gap(GAP);
        let Some(shown) = stack.shown() else {
            return root;
        };
        let face = card.as_ref().map_or_else(|| el().w(width), |f| f(shown));
        root.child(stage(t, &key, stack, shown, width, face)).child(pager(t, &key, stack, prev.as_ref(), next.as_ref()))
    }
}

/// The shown card over its peeks. Room is kept below for both peeks, so the pager stays put.
fn stage(t: Theme, key: &str, stack: &Stack, shown: &str, width: f32, face: El) -> El {
    let c = &t.k.c;
    let mut stage = col().key(format!("{key}-stage")).w(width).mb(PEEK_STEP * PEEKS as f32);
    // The far peek first, so the near one paints over it and each shows its own edge.
    let peeks = stack.peeks().count();
    for i in (0..peeks).rev() {
        let step = (i + 1) as i32;
        let peek = el()
            .key(format!("{key}-peek-{}", i + 1))
            .pin(Some(0.0), None, Some(0.0), Some(-PEEK_STEP * step as f32))
            .h(PEEK_H)
            .origin(0.5, 1.0)
            .scale(STACK_SCALE.powi(step))
            .radius(RADIUS.xl)
            .fill(if i == 0 { c.layer_01 } else { c.layer_02 })
            .border(t.hair, t.border_muted())
            .transition(presence::fade())
            .a11y_hidden();
        stage = stage.child(peek);
    }
    let (enter, curve) = entrance(stack.last_move());
    let slot = col()
        .key(format!("{key}-card-{shown}"))
        .w(width)
        .transition(Transition::asymmetric(enter, leaving()))
        .transition_motion(curve, DROP)
        .child(face);
    stage.child(slot)
}

/// How a card arrives, by what last changed the shown card, and on which curve.
fn entrance(last: Move) -> (Transition, Curve) {
    let fade = Transition::opacity();
    match last {
        Move::Next => (Transition::offset(PAGE_SHIFT, 0.0).combined(fade), PAGE),
        Move::Prev => (Transition::offset(-PAGE_SHIFT, 0.0).combined(fade), PAGE),
        Move::Drop => (Transition::offset(0.0, RISE_SHIFT).combined(Transition::scale(STACK_SCALE)), PAGE),
        Move::Arrive => (Transition::offset(0.0, ARRIVE_SHIFT).combined(Transition::scale(ARRIVE_SCALE)), ARRIVE),
        Move::Still => (fade, ARRIVE),
    }
}

/// How a card leaves: dropping and fading (Rune fades every removal).
fn leaving() -> Transition {
    Transition::offset(0.0, DROP_SHIFT).combined(Transition::scale(STACK_SCALE))
}

/// Previous, `n / m`, next, and the badge.
fn pager<S: 'static>(t: Theme, key: &str, stack: &Stack, prev: Option<&OnPage<S>>, next: Option<&OnPage<S>>) -> El {
    let (n, m) = stack.position().unwrap_or((0, 0));
    let count = t.typeset(TextRole::Code, format!("{n} / {m}")).key(format!("{key}-count")).label(t!("cards.stack.position", n = n, total = m));
    let mut pager = row()
        .key(format!("{key}-pager"))
        .center()
        .gap(SPACE.sm)
        .child(arrow(t, format!("{key}-prev"), &icons::CHEVRON_LEFT, t!("cards.stack.prev"), n > 1, stack.unread_before(), prev))
        .child(count)
        .child(arrow(t, format!("{key}-next"), &icons::CHEVRON_RIGHT, t!("cards.stack.next"), n < m, stack.unread_after(), next));
    let unread = stack.unread_count();
    if unread > 0 {
        let badge = Tag::new(t!("cards.stack.new", n = unread)).tone(Tone::Accent).build(t).key(format!("{key}-new"));
        pager = pager.child(badge.transition(presence::fade()));
    }
    pager
}

/// An arrow: named, disabled when `enabled` is false, with an accent dot when it leads toward
/// an unread card.
fn arrow<S: 'static>(
    t: Theme,
    key: String,
    glyph: &'static rune::Icon,
    name: &'static str,
    enabled: bool,
    unread: bool,
    on: Option<&OnPage<S>>,
) -> El {
    let mut button = IconButton::new(glyph).variant(IconButtonVariant::Ghost).control_size(ControlSize::Small).label(name).disabled(!enabled);
    if let Some(on) = on {
        let on = on.clone();
        button = button.on_press(move |s: &mut S, tx: &mut Tx| on(s, tx));
    }
    let mut e = button.build(t.k).key(key.clone());
    if unread {
        let dot = el()
            .key(format!("{key}-dot"))
            .pin(None, Some(DOT_INSET), Some(DOT_INSET), None)
            .size(DOT, DOT)
            .radius(DOT / 2.0)
            .fill(t.accent())
            .transition(presence::fade())
            .a11y_hidden();
        e = e.description(t!("cards.stack.unread")).child(dot);
    }
    e
}

#[cfg(test)]
mod tests;
