//! The stack machine: which cards are in the stack, which one is shown and which have not been
//! read. No view, no motion: state is final the moment an event is handled, and what plays
//! afterwards is chosen from [`Stack::last_move`].
//!
//! The machine holds card ids; the app keeps the cards themselves.
//!
//! - **Arrive**: a card is appended at the end. On an empty stack it is shown and read; otherwise
//!   it lands unread and the shown card stays.
//! - **Page**: previous or next shows the card beside the shown one; showing a card clears its
//!   unread mark. At an end nothing happens.
//! - **Close**: a card leaves at once. Closing the shown card shows the next one, or the previous
//!   one when it was last (either way it loses its mark); closing another card keeps the shown
//!   one; the stack is empty only when no cards remain.

/// How many cards peek out behind the shown one.
pub const PEEKS: usize = 2;

/// What last changed the card shown, for choosing how the change plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Move {
    /// Nothing has changed the shown card yet.
    #[default]
    Still,
    /// Paged to the card before: it comes in from the left.
    Prev,
    /// Paged to the card after: it comes in from the right.
    Next,
    /// The shown card was closed: it drops away and the next rises.
    Drop,
    /// A card arrived on an empty stack: it fades in, rising.
    Arrive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: String,
    unread: bool,
}

/// The cards in order, the shown one and the unread marks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stack {
    cards: Vec<Entry>,
    /// The shown card's place in `cards`; 0 while the stack is empty.
    shown: usize,
    last: Move,
}

impl Stack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends card `id`. On an empty stack it is shown and read; otherwise it lands unread and
    /// the shown card stays. A card already in the stack does not arrive again: returns whether
    /// it was added.
    pub fn arrive(&mut self, id: impl Into<String>) -> bool {
        let id = id.into();
        if self.cards.iter().any(|c| c.id == id) {
            return false;
        }
        let first = self.cards.is_empty();
        self.cards.push(Entry { id, unread: !first });
        if first {
            self.shown = 0;
            self.last = Move::Arrive;
        }
        true
    }

    /// Shows the card before; returns whether there was one.
    pub fn page_prev(&mut self) -> bool {
        if self.cards.is_empty() || self.shown == 0 {
            return false;
        }
        self.show(self.shown - 1, Move::Prev);
        true
    }

    /// Shows the card after; returns whether there was one.
    pub fn page_next(&mut self) -> bool {
        if self.shown + 1 >= self.cards.len() {
            return false;
        }
        self.show(self.shown + 1, Move::Next);
        true
    }

    /// Takes card `id` out; returns whether it was there.
    pub fn close(&mut self, id: &str) -> bool {
        let Some(at) = self.cards.iter().position(|c| c.id == id) else {
            return false;
        };
        self.cards.remove(at);
        if self.cards.is_empty() {
            self.shown = 0;
            self.last = Move::Drop;
        } else if at == self.shown {
            // The next card takes its place; the last one gives way to the one before it.
            self.show(at.min(self.cards.len() - 1), Move::Drop);
        } else if at < self.shown {
            self.shown -= 1;
        }
        true
    }

    /// Makes card `at` the shown one: it is read now.
    fn show(&mut self, at: usize, how: Move) {
        self.shown = at;
        self.cards[at].unread = false;
        self.last = how;
    }

    /// The shown card's id; none when the stack is empty.
    pub fn shown(&self) -> Option<&str> {
        self.cards.get(self.shown).map(|c| c.id.as_str())
    }

    /// The shown card's place and how many cards there are, from 1: `(n, m)`.
    pub fn position(&self) -> Option<(usize, usize)> {
        (!self.cards.is_empty()).then_some((self.shown + 1, self.cards.len()))
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// Every card's id, in order.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.cards.iter().map(|c| c.id.as_str())
    }

    /// Whether card `id` is in the stack and not yet read.
    pub fn is_unread(&self, id: &str) -> bool {
        self.cards.iter().any(|c| c.id == id && c.unread)
    }

    /// How many cards are unread.
    pub fn unread_count(&self) -> usize {
        self.cards.iter().filter(|c| c.unread).count()
    }

    /// Whether the previous arrow leads toward an unread card. Cards arrive at the end and a card
    /// shown is read, so nothing behind the shown card is unread: this stays false, and the
    /// pager asks it for the arrow's sake all the same.
    pub fn unread_before(&self) -> bool {
        self.cards[..self.shown.min(self.cards.len())].iter().any(|c| c.unread)
    }

    /// Whether the next arrow leads toward an unread card.
    pub fn unread_after(&self) -> bool {
        self.cards.iter().skip(self.shown + 1).any(|c| c.unread)
    }

    /// The ids of the next cards behind the shown one, at most [`PEEKS`], nearest first.
    pub fn peeks(&self) -> impl Iterator<Item = &str> {
        self.cards.iter().skip(self.shown + 1).take(PEEKS).map(|c| c.id.as_str())
    }

    /// What last changed the shown card. An arrival that leaves the shown card alone, a close of
    /// another card and a page that cannot go are not moves.
    pub fn last_move(&self) -> Move {
        self.last
    }
}
