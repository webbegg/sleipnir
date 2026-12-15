//! Sleipnir's cards, an optional crate on `sleipnir-ui` (see `docs/ui-library.md`): how an agent
//! brings the person something it needs them to see or decide. [`void`] is the Void theme, a
//! deep blue-black with two colour families (an ice-cyan accent for what is calm, ember for what
//! is hot), which any app may offer. [`doc`] is the card document an agent sends: typed blocks,
//! actions and facts, read and checked by [`doc::Card::parse`]. [`facts`] draws a card's states and reference in
//! one line.

#![forbid(unsafe_code)]

pub mod doc;
pub mod facts;
pub mod images;
pub mod void;
