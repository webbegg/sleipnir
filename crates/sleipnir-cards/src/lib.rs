//! Sleipnir's cards, an optional crate on `sleipnir-ui` (see `docs/ui-library.md`): how an agent
//! brings the person something it needs them to see or decide. [`void`] is the Void theme, a
//! deep blue-black with two colour families (an ice-cyan accent for what is calm, ember for what
//! is hot), which any app may offer. [`doc`] is the card document an agent sends: typed blocks,
//! actions and facts, read and checked by [`doc::Card::parse`]. [`facts`] draws a card's states and reference in
//! one line. [`card`] draws a whole card (blocks, questions, actions) and keeps what the person
//! picked in [`card::Picks`]. [`stack`] shows one card at a time over the stage, with peeks of
//! the next two behind it, a pager and the unread marks, from a small machine ([`stack::Stack`])
//! the app keeps beside it.

#![forbid(unsafe_code)]

pub mod card;
pub mod doc;
pub mod facts;
pub mod images;
pub mod stack;
pub mod void;
