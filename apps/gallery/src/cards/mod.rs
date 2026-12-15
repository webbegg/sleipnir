//! The agent cards pages: the fact strip, the response card and the card stack of
//! `sleipnir-cards`. The cards are fixture documents (`fixtures/*.json`) read by
//! [`Card::parse`](sleipnir_cards::doc::Card::parse), so a document the schema refuses fails the
//! tests, not the page. The gallery stays on its theme: the cards draw with whatever palette is
//! active.

use sleipnir_cards::doc::Card;
use sleipnir_kernel::{Feature, KernelBuilder};
use sleipnir_shell::App;

pub mod facts;
pub mod response;
pub mod stack;

/// The pages' feature: their state's slots. Listed in the gallery's `features`.
pub struct Cards;

impl Feature<App> for Cards {
    fn id(&self) -> &'static str {
        "gallery.cards"
    }

    fn register(&self, b: &mut KernelBuilder<App>) {
        b.register_slot(&response::RESPONSE);
        b.register_slot(&stack::STACK);
    }
}

/// The cards the JSON documents `docs` hold, in order; one the schema refuses is left out (the
/// pages' tests count them).
fn read(docs: &[&str]) -> Vec<Card> {
    docs.iter().filter_map(|json| Card::parse(json).ok()).collect()
}
