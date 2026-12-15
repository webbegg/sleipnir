//! Studio's state, in a kernel slot its feature registers: the cards, the stack that says which
//! one is shown, what the person picked, the draft in the prompt and the last turn.

use rune::TextEdit;
use sleipnir_cards::card::Picks;
use sleipnir_cards::doc::Card;
use sleipnir_cards::images::Images;
use sleipnir_cards::stack::Stack;
use sleipnir_kernel::Slot;

use crate::fixtures;

/// The person's last message and the first mate's reply to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub prompt: String,
    /// `None` while the first mate's turn runs.
    pub reply: Option<String>,
}

/// What the stage shows.
pub struct State {
    /// Which card is shown, and which are unread.
    pub stack: Stack,
    cards: Vec<Card>,
    /// What is picked on the shown card (question ids are unique across the fixtures).
    pub picks: Picks,
    /// The pictures cards name.
    pub images: Images,
    /// The prompt's draft.
    pub draft: TextEdit,
    pub last: Option<Turn>,
}

impl Default for State {
    fn default() -> Self {
        Self { stack: Stack::new(), cards: Vec::new(), picks: Picks::new(), images: fixtures::images(), draft: TextEdit::default(), last: None }
    }
}

impl State {
    /// A card arrives: on an empty stage it is shown, otherwise it lands unread behind.
    pub fn arrive(&mut self, card: Card) {
        if self.stack.arrive(card.id.clone()) {
            self.cards.push(card);
        }
    }

    /// The card with this id, while it is on the stage.
    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }

    /// A card is withdrawn or answered: it leaves the stack at once, and what was picked on it
    /// goes with it.
    pub fn close(&mut self, id: &str) {
        if self.stack.close(id) {
            self.cards.retain(|c| c.id != id);
            self.picks = Picks::new();
        }
    }

    /// The prompt was sent: the draft becomes the last message, its reply working.
    pub fn send_draft(&mut self) {
        let prompt = self.draft.text.trim().to_owned();
        if prompt.is_empty() {
            return;
        }
        self.last = Some(Turn { prompt, reply: None });
        self.draft = TextEdit::default();
    }
}

/// Studio's state slot.
pub static STATE: Slot<State> = Slot::new();
