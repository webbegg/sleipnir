//! The card's foot: how many questions are answered and the actions. On a past card the actions
//! are inert and the one chosen is marked.

use std::collections::BTreeMap;

use rune::{El, Tx, col, el, icon, row};
use rune_kit::ButtonSkin;
use sleipnir_i18n::t;
use sleipnir_ui::elements::{Button, ButtonVariant};
use sleipnir_ui::foundations::{RADIUS, SPACE, TextRole};
use sleipnir_ui::icons;

use super::picks::Picks;
use super::{Ctx, OnSend, PAD};
use crate::doc::{Action, Answer, Card};

const MARK_ICON: f32 = 14.0;

/// The footer, keyed `<key>-footer`, or none when the card has nothing to put in it: its count
/// `<key>-count` and its actions `<key>-action-<id>` (past: with `-mark` on the chosen one).
pub fn footer<S: 'static>(cx: &Ctx<S>, card: &Card, send: Option<&OnSend<S>>) -> Option<El> {
    let (t, key) = (cx.t, cx.key);
    let questions = Picks::total(card);
    let mut foot = row().key(format!("{key}-footer")).w_full().px(PAD).py(SPACE.md).gap(SPACE.md).center_y().flex_wrap();
    let mut anything = false;
    if cx.past.is_none() && questions > 0 {
        let n = cx.picks.answered_count(card);
        foot = foot.child(t.typeset(TextRole::Description, t!("cards.answered", n = n, total = questions)).key(format!("{key}-count")).grow(1.0));
        anything = true;
    } else {
        foot = foot.child(el().grow(1.0));
    }
    if !card.actions.is_empty() {
        let mut actions = row().key(format!("{key}-actions")).gap(SPACE.sm).center_y().flex_wrap();
        let snapshot = cx.picks.answers(card);
        for a in &card.actions {
            actions = actions.child(match &card.outcome {
                Some(o) => past_action(cx, a, a.id == o.chosen),
                None => action(cx, card, a, send, &snapshot),
            });
        }
        foot = foot.child(actions);
        anything = true;
    }
    anything.then_some(foot)
}

/// An action button. The primary one is marked off while a required question is unanswered:
/// dimmed and still a Tab stop, its reason its description (and tooltip), pressing it does
/// nothing.
fn action<S: 'static>(cx: &Ctx<S>, card: &Card, a: &Action, send: Option<&OnSend<S>>, snapshot: &BTreeMap<String, Answer>) -> El {
    let (t, key) = (cx.t, cx.key);
    let variant = if a.primary { ButtonVariant::Submit } else { ButtonVariant::Neutral };
    let mut b = Button::new(a.label.clone()).variant(variant);
    let reason = cx.picks.marked_off(card, a);
    match (&reason, send) {
        (Some(why), _) => b = b.help(why.clone()),
        (None, Some(send)) => {
            let (send, id, answers) = (send.clone(), a.id.clone(), snapshot.clone());
            b = b.on_press(move |s: &mut S, tx: &mut Tx| send(s, &id, answers.clone(), tx));
        }
        (None, None) => {}
    }
    let e = b.build(t.k).key(format!("{key}-action-{}", a.id));
    match reason {
        Some(_) => t.k.disabled_dim_alpha(e, true, ButtonSkin::for_variant(t.k, variant).disabled_opacity).aria_disabled(true),
        None => e,
    }
}

/// An action of a past card: a plain label, the chosen one marked and said to be.
fn past_action<S: 'static>(cx: &Ctx<S>, a: &Action, chosen: bool) -> El {
    let (t, key) = (cx.t, cx.key);
    let name = format!("{key}-action-{}", a.id);
    let words = t.typeset(TextRole::Strong, a.label.clone()).color(if chosen { t.text() } else { t.faint() }).a11y_hidden();
    let mut e = row()
        .key(name.clone())
        .role("group")
        .label(a.label.clone())
        .h(t.metrics().control_h)
        .px(SPACE.md)
        .gap(SPACE.xs)
        .center()
        .radius(RADIUS.md)
        .border(t.hair, if chosen { t.accent() } else { t.border_muted() });
    if chosen {
        e = e.description(t!("cards.chosen")).child(icon(&icons::CHECK_SMALL, MARK_ICON).key(format!("{name}-mark")).color(t.accent()).a11y_hidden());
    }
    e.child(words)
}

/// The facts strip's place at the foot of the body, over the footer.
pub fn facts_band(cx_t: sleipnir_ui::foundations::Theme, key: &str, strip: El) -> El {
    col()
        .key(format!("{key}-facts-band"))
        .w_full()
        .px(PAD)
        .py(SPACE.md)
        // [top, right, bottom, left]: a rule over the band.
        .border_sides([cx_t.hair, 0.0, 0.0, 0.0], cx_t.border_muted())
        .border_layout()
        .child(strip)
}
