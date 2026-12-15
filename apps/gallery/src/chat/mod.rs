//! The chat pages: the timeline (and a long conversation on the virtual one), messages, a turn's tail, the composer, a conversation of all of
//! them, what a turn did: tool calls, console and file cards, activity, a streaming reply, and
//! the input side: suggestions, a permission request, questions, and the home stage's prompt.

pub mod activity;
pub mod cards;
pub mod composer;
pub mod conversation;
pub mod long;
pub mod messages;
pub mod permission;
pub mod prompt;
pub mod questions;
pub mod streaming;
pub mod suggestions;
pub mod timeline;
pub mod tool_calls;
pub mod turns;
