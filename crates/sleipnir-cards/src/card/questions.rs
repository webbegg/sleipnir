//! A card's questions: a label over its options (a radio for a single question, a checkbox for a
//! multi one, the recommended option marked) or a text field. Pressing an option changes the
//! app's [`Picks`](super::Picks) and sends nothing. On a past card the same rows show what was
//! submitted, inert.

use rune::{El, Tx, col, edit_access, el, icon, row};
use rune_kit::TextArea;
use sleipnir_i18n::t;
use sleipnir_ui::elements::Tag;
use sleipnir_ui::focus::FocusExt;
use sleipnir_ui::forms::field::REQUIRED_MARK;
use sleipnir_ui::foundations::{RADIUS, SPACE, TextRole, Tone};
use sleipnir_ui::icons;

use super::Ctx;
use crate::doc::{Answer, Choice, QuestionKind};

/// The round or square mark before an option.
const MARK: f32 = 16.0;
const MARK_ICON: f32 = 12.0;
/// How many lines a text answer shows before it scrolls.
const FIELD_ROWS: (usize, usize) = (2, 6);

/// Question `id`: keyed `<key>-q-<id>`, its options `<key>-q-<id>-opt-<option>` (with
/// `-rec-<option>` for the recommended mark), its field `<key>-q-<id>-text` and, past,
/// `<key>-q-<id>-answer`.
pub fn question<S: 'static>(
    cx: &Ctx<S>,
    id: &str,
    label: &str,
    kind: QuestionKind,
    options: &[Choice],
    recommended: &[String],
    required: bool,
) -> El {
    let (t, key) = (cx.t, cx.key);
    let mut head = row().gap(SPACE.xxs).center_y().a11y_hidden().child(t.typeset(TextRole::Label, label).color(t.text()).wrap());
    if required {
        head = head.child(t.typeset(TextRole::Label, REQUIRED_MARK));
    }
    let body = match kind {
        QuestionKind::Text => text_answer(cx, id, label),
        QuestionKind::Single | QuestionKind::Multi => {
            col().w_full().gap(SPACE.xxs).children(options.iter().map(|c| option(cx, id, kind, c, recommended.contains(&c.id))))
        }
    };
    col().key(format!("{key}-q-{id}")).role("group").label(label).w_full().gap(SPACE.sm).child(head).child(body)
}

/// Whether `option` of question `id` is on: what was submitted on a past card, else what is picked.
fn is_on<S: 'static>(cx: &Ctx<S>, id: &str, option: &str) -> bool {
    match cx.past {
        Some(answers) => matches!(answers.get(id), Some(Answer::Options(o)) if o.iter().any(|x| x == option)),
        None => cx.picks.is_picked(id, option),
    }
}

fn option<S: 'static>(cx: &Ctx<S>, id: &str, kind: QuestionKind, c: &Choice, recommended: bool) -> El {
    let (t, key) = (cx.t, cx.key);
    let on = is_on(cx, id, &c.id);
    let name = format!("{key}-q-{id}-opt-{}", c.id);
    let ink = &t.k.c;
    let radius = if kind == QuestionKind::Single { MARK / 2.0 } else { RADIUS.sm };
    let mut mark = el().key(format!("{name}-mark")).size(MARK, MARK).radius(radius).center().a11y_hidden();
    mark = if on {
        mark.fill(t.p.accent).child(icon(&icons::CHECK_SMALL, MARK_ICON).color(ink.text_contrast))
    } else {
        mark.border(t.hair * 2.0, t.border())
    };
    let words =
        t.typeset(TextRole::Row, c.label.clone()).color(if on { t.text() } else { t.muted() }).wrap().grow(1.0).shrink().min_w(0.0).a11y_hidden();
    let mut e = row()
        .key(name)
        .role(if kind == QuestionKind::Single { "radio" } else { "checkbox" })
        .label(c.label.clone())
        .checked(on)
        .w_full()
        .px(SPACE.sm)
        .py(SPACE.xs)
        .gap(SPACE.sm)
        .center_y()
        .radius(RADIUS.md)
        .child(mark)
        .child(words);
    if recommended {
        e = e
            .description(t!("cards.recommended"))
            .child(Tag::new(t!("cards.recommended")).tone(Tone::Accent).build(t).key(format!("{key}-q-{id}-rec-{}", c.id)).a11y_hidden());
    }
    match (cx.access, cx.past) {
        (Some(access), None) => {
            let (access, q, o) = (access.clone(), id.to_owned(), c.id.clone());
            t.k.interactive_with(e, ink.hover, ink.pressed)
                .focusable(true)
                .focus_default(t.p)
                .on_press(move |s: &mut S, _: &mut Tx| access(s).toggle(&q, kind, &o))
        }
        _ => e,
    }
}

/// The words of a text question: a field the person types in, or, past, what they submitted.
fn text_answer<S: 'static>(cx: &Ctx<S>, id: &str, label: &str) -> El {
    let (t, key) = (cx.t, cx.key);
    if let Some(answers) = cx.past {
        return match answers.get(id) {
            Some(Answer::Text(words)) => t.typeset(TextRole::Row, words.clone()).key(format!("{key}-q-{id}-answer")).color(t.text()).wrap(),
            _ => t.typeset(TextRole::Row, t!("cards.no_answer")).key(format!("{key}-q-{id}-answer")).color(t.faint()),
        };
    }
    let mut area = TextArea::new(&cx.picks.edit(id))
        .plain()
        .width(None)
        .auto_grow(FIELD_ROWS.0, FIELD_ROWS.1)
        .placeholder(t!("cards.text_placeholder"))
        .label(label);
    if let Some(access) = cx.access {
        let access = access.clone();
        let q = id.to_owned();
        area = area.on_edit(edit_access(move |s: &mut S| access(s).edit_mut(&q)));
    }
    area.build(t.k).key(format!("{key}-q-{id}-text"))
}
