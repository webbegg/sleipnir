//! A flow's files (S6): `.scratch/<slug>/FLOW.md` and what lies next to it (`research.md`, the
//! spec, `issues/NN-*.md`). They live in the target repo, so a flow resumes in devflow or in a
//! plain session.
//!
//! - [`doc`]: `FLOW.md` as lines, read and edited without touching any other line;
//! - [`store`]: reading it, and a write that keeps what someone else wrote in between;
//! - [`watch`]: the poll that sees a change by a hash of the bytes (D21);
//! - [`triage`]: the slug, the hand-off and Resume decisions, the route label (S7);
//! - [`new`]: intake: the base branch and the first `FLOW.md`;
//! - [`handoff`]: the files a hand-off reads at Idle, and the flows a folder holds;
//! - [`tickets`]: the spec and the tickets, the Blocked-by grammar and cycles (S9);
//! - [`board`]: the build board's pure decisions (S10);
//! - [`worktrees`]: git on the integration and ticket worktrees (S10);
//! - [`build_files`]: the `FLOW.md` and ticket-file writes during Build (S10);
//! - [`review`]: review, retro and the bug route's pure decisions (S11);
//! - [`review_files`]: their `FLOW.md` writes and the review comments file (S11).

pub mod board;
pub mod build_files;
pub mod doc;
pub mod handoff;
pub mod new;
pub mod review;
pub mod review_files;
pub mod store;
pub mod tickets;
pub mod triage;
pub mod watch;
pub mod worktrees;
