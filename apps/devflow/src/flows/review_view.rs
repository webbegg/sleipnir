//! The flow view's Review tab (S11): where review stands (code review running, the review
//! screen, retro, done), the open fix with its state and Retry, "Send to fix session", "Run
//! retro", "the base branch moved" with Use new base, what went wrong (here or on the board, which
//! plans, merges and retries the fixes), what the flow's end kept,
//! and the integration branch's diff in `DiffViewer` with line comments: "+" by a line opens the
//! composer under it, a saved comment shows as a card that can be removed.
//!
//! Keys: `devflow-review` with `-head` (`-state`, `-open-session`, `-send`, `-retro`),
//! `-retro-why`, `-fix` (`-fix-state`, `-fix-branch`, `-fix-retry`, `-fix-close`, `-fix-resolve`),
//! `-base-moved` (`-new-base`), `-error`, `-board-error`, `-plan-error`, `-kept-<i>`, `-removed`, the diff's frame
//! `-frame` holding the viewer `devflow-review-diff` (its comments `devflow-review-comment-<id>`
//! and composer `devflow-review-composer`), `-waiting`, `-loading` and `-diff-error`.

use rune::{El, TextEdit, Tx, col, el, row};
use sleipnir_editor::diff::comments::{CommentCard, CommentComposer, is_draft};
use sleipnir_editor::diff::viewer::DiffViewer;
use sleipnir_editor::diff::{Annotation, LineRange};
use sleipnir_shell::{App, views};
use sleipnir_ui::elements::{Button, ButtonVariant, ControlSize};
use sleipnir_ui::feedback::alert::Alert;
use sleipnir_ui::foundations::{RADIUS, SPACE, TextRole, Theme, Tone};

use super::build::Board;
use super::review::{self, Load, Review};
use super::{Action, Key, flow_of};
use crate::config::Role;
use crate::flow::board;
use crate::session::saved::{FlowRecord, Phase, TicketState};
use crate::state::STATE;
use crate::t;

/// The viewer's key: its focus stop.
pub const DIFF: &str = "devflow-review-diff";

/// Pushes a flow action.
fn ask(action: Action) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| s.kernel.slots.get_mut(&STATE).flows.actions.push(action.clone())
}

/// Opens `session`'s view.
fn open(session: String) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |s: &mut App, _: &mut Tx| {
        s.kernel.slots.get_mut(&STATE).sessions.open = Some(session.clone());
        views::open(s, crate::session::view::VIEW);
    }
}

fn review_mut<'a>(s: &'a mut App, key: &Key) -> &'a mut Review {
    s.kernel.slots.get_mut(&STATE).flows.reviews.entry(key.clone()).or_default()
}

/// The Review tab of flow `key`.
pub fn view(t: Theme, s: &App, key: &Key) -> El {
    let st = s.kernel.slots.get(&STATE);
    let Some(record) = flow_of(&st.sessions.saved, key) else { return col().key("devflow-review") };
    let review = st.flows.reviews.get(key);
    let mut out = col().key("devflow-review").w_full().grow(1.0).min_h(0.0).px(SPACE.lg).pb(SPACE.lg).gap(SPACE.md);
    out = out.child(head(t, key, record, review));
    if record.phase == Phase::Review
        && let Err(why) = review::may_run_retro(record, review)
    {
        out = out.child(t.typeset(TextRole::Description, why).key("devflow-review-retro-why").color(t.muted()).wrap());
    }
    if let Some(fix) = fix_line(t, key, record) {
        out = out.child(fix);
    }
    out = out.children(notices(t, key, record, review, st.flows.boards.get(key)));
    // At Done the integration worktree is gone: a diff not read before is not read now.
    let unread = review.is_none_or(|r| r.load == Load::Idle);
    if record.phase == Phase::Done && unread {
        return out;
    }
    out.child(diff(t, s, key, review))
}

/// What the review stands at, the code-review session's button, "Send to fix session" and
/// "Run retro".
fn head(t: Theme, key: &Key, record: &FlowRecord, review: Option<&Review>) -> El {
    let code_review = review::newest(record, Role::CodeReview);
    let running = code_review.is_some_and(|s| crate::session::saved::ACTIVE.contains(&s.state.as_str()));
    let text = match record.phase {
        Phase::Review if running || code_review.is_none() => t!("review.state.running").to_owned(),
        Phase::Review => t!("review.state.ready").to_owned(),
        Phase::Retro => t!("review.state.retro").to_owned(),
        _ => t!("review.state.done", branch = record.integration_branch.clone().unwrap_or_default()),
    };
    let about = t.typeset(TextRole::Strong, text).key("devflow-review-state").wrap().grow(1.0).min_w(0.0);
    let mut out = row().key("devflow-review-head").w_full().gap(SPACE.md).center_y().child(about);
    if let Some(session) = code_review {
        out = out.child(
            Button::new(t!("review.open_session"))
                .variant(ButtonVariant::Neutral)
                .on_press(open(session.id.clone()))
                .build(t.k)
                .key("devflow-review-open-session"),
        );
    }
    if record.phase != Phase::Review {
        return out;
    }
    let send = Button::new(t!("review.send"))
        .variant(ButtonVariant::Submit)
        .disabled(!review::may_send(record, review))
        .on_press(ask(Action::SendToFix(key.clone())))
        .build(t.k)
        .key("devflow-review-send");
    let retro = Button::new(t!("review.retro"))
        .variant(ButtonVariant::Neutral)
        .disabled(review::may_run_retro(record, review).is_err())
        .on_press(ask(Action::RunRetro(key.clone())))
        .build(t.k)
        .key("devflow-review-retro");
    out.child(send).child(retro)
}

/// The open fix: its id, state and reason, its branch, Retry when it waits or failed,
/// "Resolve with agent" on a merge conflict, and "Close round" when it waits on no commits.
fn fix_line(t: Theme, key: &Key, record: &FlowRecord) -> Option<El> {
    let fix = review::open_fix(record)?;
    let state = match fix.state {
        TicketState::Running => t!("board.state.running"),
        TicketState::Review => t!("board.state.review"),
        TicketState::Failed => t!("board.state.failed"),
        TicketState::Waiting => t!("board.state.waiting"),
        _ => t!("board.state.ready"),
    };
    let line = match &fix.reason {
        Some(reason) => t!("review.fix.state_reason", fix = fix.id, state = state, reason = reason),
        None => t!("review.fix.state", fix = fix.id, state = state),
    };
    let ink = match fix.state {
        TicketState::Failed => t.tone(Tone::Danger).fg,
        TicketState::Waiting => t.tone(Tone::Warning).fg,
        _ => t.text(),
    };
    let about = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(t.typeset(TextRole::Row, line).key("devflow-review-fix-state").color(ink).wrap())
        .child(t.typeset(TextRole::Meta, super::build::branch_of(&record.slug, &fix.id)).key("devflow-review-fix-branch").color(t.faint()));
    let mut out = row()
        .key("devflow-review-fix")
        .w_full()
        .px(SPACE.md)
        .py(SPACE.sm)
        .gap(SPACE.sm)
        .center_y()
        .radius(8.0)
        .fill(t.p.layer1)
        .border(1.0, t.p.border_muted)
        .child(about);
    if fix.state == TicketState::Waiting && fix.reason.as_deref() == Some(t!("board.reason.conflict")) {
        out = out.child(
            Button::new(t!("board.card.resolve"))
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Small)
                .on_press(ask(Action::Resolve(key.clone(), fix.id.clone())))
                .build(t.k)
                .key("devflow-review-fix-resolve"),
        );
    }
    if matches!(fix.state, TicketState::Waiting | TicketState::Failed) {
        out = out.child(
            Button::new(t!("board.card.retry"))
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(ask(Action::RetryTicket(key.clone(), fix.id.clone())))
                .build(t.k)
                .key("devflow-review-fix-retry"),
        );
    }
    if crate::flow::review::may_close_fix(record, &fix.id).is_ok() {
        out = out.child(
            Button::new(t!("review.close"))
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(ask(Action::CloseFix(key.clone(), fix.id.clone())))
                .build(t.k)
                .key("devflow-review-fix-close"),
        );
    }
    Some(out)
}

/// The base branch moved, an error (the review's, the board's, a plan that cannot be made), and
/// what the flow's end removed and kept.
fn notices(t: Theme, key: &Key, record: &FlowRecord, review: Option<&Review>, board: Option<&Board>) -> Vec<El> {
    let mut out = Vec::new();
    if record.waiting.as_deref() == Some(board::base_moved_reason()) {
        let alert = Alert::new("devflow-review-base-alert", t!("board.base_moved"))
            .tone(Tone::Warning)
            .detail(t!("review.base_moved.detail", branch = record.base_branch))
            .build(t);
        let button = Button::new(t!("board.use_new_base"))
            .variant(ButtonVariant::Submit)
            .on_press(ask(Action::UseNewBase(key.clone())))
            .build(t.k)
            .key("devflow-review-new-base");
        out.push(col().key("devflow-review-base-moved").w_full().gap(SPACE.sm).child(alert).child(row().child(button)));
    }
    if let Some(error) = board.and_then(|b| b.error.as_ref()) {
        out.push(Alert::new("devflow-review-board-error", error.clone()).tone(Tone::Danger).build(t));
    }
    if let Some(error) = board.and_then(|b| b.plan_error.as_ref()) {
        out.push(Alert::new("devflow-review-plan-error", super::board_view::plan_error_text(error)).tone(Tone::Warning).build(t));
    }
    let Some(review) = review else { return out };
    if let Some(error) = &review.error {
        out.push(Alert::new("devflow-review-error", error.clone()).tone(Tone::Danger).build(t));
    }
    if let Some(cleanup) = &review.cleanup {
        if !cleanup.removed.is_empty() {
            let text = t!("review.removed", what = cleanup.removed.join(", "));
            out.push(t.typeset(TextRole::Description, text).key("devflow-review-removed").color(t.muted()).wrap());
        }
        for (i, kept) in cleanup.kept.iter().enumerate() {
            let text = t!("board.kept", what = kept.what, reason = kept.reason);
            out.push(t.typeset(TextRole::Description, text).key(format!("devflow-review-kept-{i}")).color(t.muted()).wrap());
        }
    }
    out
}

/// The diff, as far as it is loaded.
fn diff(t: Theme, s: &App, key: &Key, review: Option<&Review>) -> El {
    let note = |k: &str, text: &str| t.typeset(TextRole::Description, text.to_owned()).key(k.to_owned()).color(t.muted()).wrap();
    match review.map(|r| &r.load) {
        None | Some(Load::Idle) => note("devflow-review-waiting", t!("review.diff.waiting")),
        Some(Load::Loading) => note("devflow-review-loading", t!("review.diff.loading")),
        Some(Load::Failed(message)) => {
            Alert::new("devflow-review-diff-error", t!("review.diff.failed")).tone(Tone::Danger).detail(message.clone()).build(t)
        }
        Some(Load::Loaded) => {
            let viewer = viewer(t, key).build(s, t);
            el().key("devflow-review-frame")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .radius(RADIUS.lg)
                .border(t.hair, t.border_muted())
                .clip_rounded(RADIUS.lg)
                .child(viewer)
        }
    }
}

/// The viewer over flow `key`'s diff, with its comments.
fn viewer(t: Theme, key: &Key) -> DiffViewer<App> {
    let (read, write, comment, annotate) = (key.clone(), key.clone(), key.clone(), key.clone());
    // The annotation closure outlives `t`: it keeps the palette by value (a `Pal` is `Copy`).
    let (p, k, hair, density) = (*t.p, t.k, t.hair, t.density);
    DiffViewer::new(DIFF, move |s: &App| s.kernel.slots.get(&STATE).flows.diff(&read), move |s: &mut App| &mut review_mut(s, &write).diff)
        .on_comment(move |s: &mut App, range: LineRange, _: &mut Tx| {
            let review = review_mut(s, &comment);
            // A draft already open keeps what was typed in it, moved to the new lines.
            if review.comments.draft().is_none() {
                review.draft = TextEdit::default();
            }
            review.comments.open(range);
            review.sync();
        })
        .annotation(move |s: &App, a: &Annotation| annotation(Theme { p: &p, k, hair, density }, s, &annotate, a))
}

/// Focus goes back to the diff's stop once the composer or a card it was in has gone.
fn back_to_diff(tx: &mut Tx) {
    tx.focus_when_shown(DIFF, false);
}

/// What the diff shows under an annotated line: the draft's composer, or a saved comment.
fn annotation(t: Theme, s: &App, key: &Key, a: &Annotation) -> El {
    let Some(review) = s.kernel.slots.get(&STATE).flows.reviews.get(key) else { return el() };
    let (edit, save, cancel, delete) = (key.clone(), key.clone(), key.clone(), key.clone());
    if let Some(draft) = review.comments.draft().filter(|_| is_draft(&a.id)) {
        return CommentComposer::new("devflow-review-composer", draft.range, &review.draft)
            .on_edit(move |s: &mut App| &mut review_mut(s, &edit).draft)
            .on_save(move |s: &mut App, tx: &mut Tx| {
                let review = review_mut(s, &save);
                if let Some(draft) = review.comments.draft() {
                    let text = review.draft.text.clone();
                    review.comments.add(draft.range, &text);
                }
                review.comments.close();
                review.sync();
                back_to_diff(tx);
            })
            .on_cancel(move |s: &mut App, tx: &mut Tx| {
                let review = review_mut(s, &cancel);
                review.comments.close();
                review.sync();
                back_to_diff(tx);
            })
            .build(t);
    }
    match review.comments.get(&a.id) {
        Some(comment) => CommentCard::new(format!("devflow-review-comment-{}", a.id), comment)
            .on_delete(move |s: &mut App, id: &str, tx: &mut Tx| {
                let review = review_mut(s, &delete);
                review.comments.remove(id);
                review.sync();
                back_to_diff(tx);
            })
            .build(t),
        None => el(),
    }
}
