//! The home stage's prompt: [`pill`] the field that grows from a pill into a rounded box, and
//! [`last_turn`] the last exchange above it, cut to a few lines.

pub mod last_turn;
pub mod pill;

pub use last_turn::{BUBBLE_LINES, LastTurn, cut_words};
pub use pill::{MAX_LINES, PromptPill};
