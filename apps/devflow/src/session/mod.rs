//! Role sessions on the opencode server (S5): their run state from the events, their last steps,
//! and what devflow does with them.
//!
//! - [`run_state`]: [`RunState`] per role session, from the events (D20);
//! - [`form`]: a server's form as the dock's questions, and the dock's answers as the reply (S8);
//! - [`steps`]: a session's newest tool calls;
//! - [`transcript`]: a session's messages as user prompts and assistant turns;
//! - [`hub`]: the sessions in memory, as the view shows them;
//! - [`view`]: the session view;
//! - [`saved`]: `flows.json`, and the restore rule for runs a shutdown stopped;
//! - [`control`]: resumed runs, back to running, Retry (D26), and the resync after a reconnect;
//! - [`prompt`]: role prompts;
//! - [`notify`]: the notifications;
//! - [`export`]: a flow's role sessions as Markdown files, for retro (S11).

pub mod control;
pub mod export;
pub mod form;
pub mod hub;
pub mod notify;
pub mod prompt;
pub mod run_state;
pub mod saved;
pub mod scenes;
pub mod steps;
pub mod transcript;
pub mod view;

pub use form::{Answered, Form, Invalid, Round};
pub use hub::{Change, Request, SessionUi, Sessions};
pub use run_state::{Ended, RunState, Snapshot, Tracker, Wait};
pub use steps::{Step, StepStatus, Steps};
