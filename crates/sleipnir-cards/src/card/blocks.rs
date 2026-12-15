//! A card's body blocks: the answer, a paragraph, a figure, details folded until opened, and,
//! through [`questions`](super::questions), a question.

use rune::{El, col};
use sleipnir_ui::content::prose::Prose;
use sleipnir_ui::elements::DisclosureLink;
use sleipnir_ui::foundations::{SPACE, TextRole};

use super::figures::figure;
use super::questions::question;
use super::{Ctx, GUTTER};
use crate::doc::{Block, Inner};

/// The bar beside a new block: 2 points wide, in the accent, in the body's left margin.
pub const BAR_W: f32 = 2.0;

/// Block `b` keyed `<key>-block-<id>`; `bar` puts the revision's bar beside it
/// (`<key>-bar-<id>`).
pub fn block<S: 'static>(cx: &Ctx<S>, b: &Block, bar: bool) -> El {
    let (t, key) = (cx.t, cx.key);
    let content = match b {
        Block::Answer { text, .. } => answer(cx, text),
        Block::Paragraph { markdown, id } => paragraph(cx, &format!("{key}-prose-{id}"), markdown),
        Block::Figure { id, caption, figure: f } => figure(t, key, &format!("{key}-fig-{id}"), caption.as_deref(), f, cx.images, cx.width),
        Block::Details { id, summary, blocks } => details(cx, id, summary, blocks),
        Block::Question { id, label, kind, options, recommended, required } => {
            question(cx, id, label, *kind, options.as_deref().unwrap_or_default(), recommended, *required)
        }
    };
    let mut wrap = col().key(format!("{key}-block-{}", b.id())).w_full().child(content);
    if bar {
        wrap = wrap.child(
            rune::el()
                .key(format!("{key}-bar-{}", b.id()))
                .w(BAR_W)
                .radius(BAR_W / 2.0)
                .fill(t.accent())
                .pin(Some(-GUTTER), Some(0.0), None, Some(0.0))
                .a11y_hidden(),
        );
    }
    wrap
}

fn answer<S: 'static>(cx: &Ctx<S>, text: &str) -> El {
    cx.t.typeset(TextRole::Title, text).color(cx.t.text()).wrap().w_full()
}

fn paragraph<S: 'static>(cx: &Ctx<S>, key: &str, markdown: &str) -> El {
    Prose::new(key, markdown).width(cx.width).build(cx.t)
}

/// A summary line that opens and closes its blocks (the app's state, in [`Picks`](super::Picks)).
fn details<S: 'static>(cx: &Ctx<S>, id: &str, summary: &str, blocks: &[Inner]) -> El {
    let (t, key) = (cx.t, cx.key);
    let open = cx.picks.is_open(id);
    let mut link = DisclosureLink::new(summary).open(open);
    if let Some(access) = cx.access {
        let (access, id) = (access.clone(), id.to_owned());
        link = link.on_toggle(move |s: &mut S, _: &mut rune::Tx| access(s).toggle_open(&id));
    }
    let mut e = col().key(format!("{key}-details-{id}")).w_full().gap(SPACE.sm).child(link.build(t).key(format!("{key}-details-{id}-trigger")));
    if open {
        let mut body = col()
            .key(format!("{key}-details-{id}-body"))
            .w_full()
            .gap(SPACE.md)
            .pl(SPACE.md)
            // [top, right, bottom, left]: a rule down the folded body's leading side.
            .border_sides([0.0, 0.0, 0.0, t.hair * 2.0], t.border_muted())
            .border_layout();
        for (i, inner) in blocks.iter().enumerate() {
            body = body.child(match inner {
                Inner::Answer { text } => answer(cx, text),
                Inner::Paragraph { markdown } => paragraph(cx, &format!("{key}-prose-{id}-{i}"), markdown),
                Inner::Figure { caption, figure: f } => figure(t, key, &format!("{key}-fig-{id}-{i}"), caption.as_deref(), f, cx.images, cx.width),
            });
        }
        e = e.child(body);
    }
    e
}
