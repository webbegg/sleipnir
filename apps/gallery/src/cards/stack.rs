//! Card stack.
//!
//! One card shown at a time, with the next two peeking out behind it and a pager under it:
//! previous, `n / m` and next. Three fixture cards (a note, an attention and a decision), the
//! third not yet read, so the pager shows "1 new" and an accent dot on the next arrow until the
//! third is paged to. Both arrows page, and so does closing a card: the note has a close control,
//! a decision and an attention leave by one of their actions. Reset brings the three back.
//!
//! The stack machine sits in a kernel slot (`STACK`) the feature registers; the arrows and the
//! cards' presses change it, as the commands of an app would.

use rune::{Cx, El, Tx, col};
use sleipnir_cards::card::ResponseCard;
use sleipnir_cards::doc::Card;
use sleipnir_cards::stack::{CardStack, Stack, WIDTH};
use sleipnir_kernel::Slot;
use sleipnir_shell::App;
use sleipnir_ui::elements::{Button, ButtonVariant};
use sleipnir_ui::foundations::{SPACE, TextRole, Theme};
use sleipnir_ui::palette::Pal;

use super::read;
use crate::page::{page, section};

/// The page's state: the cards, and which is shown.
pub struct StackState {
    stack: Stack,
    cards: Vec<Card>,
}

impl Default for StackState {
    /// Three cards, the first shown and the second looked at, so the third is unread.
    fn default() -> Self {
        let cards = read(&[
            include_str!("fixtures/stack-note.json"),
            include_str!("fixtures/stack-attention.json"),
            include_str!("fixtures/stack-decision.json"),
        ]);
        let mut stack = Stack::new();
        for card in &cards {
            stack.arrive(card.id.clone());
        }
        stack.page_next();
        stack.page_prev();
        Self { stack, cards }
    }
}

impl StackState {
    fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }

    /// A card is withdrawn or answered: it leaves at once.
    fn close(&mut self, id: &str) {
        if self.stack.close(id) {
            self.cards.retain(|c| c.id != id);
        }
    }
}

/// The page's state, put in the kernel's slots by its feature.
pub static STACK: Slot<StackState> = Slot::new();

fn state(s: &mut App) -> &mut StackState {
    s.kernel.slots.get_mut(&STACK)
}

/// The stack with its shown card.
fn stack(t: Theme, st: &StackState) -> El {
    CardStack::<App>::new("stack", &st.stack)
        .card(|id| match st.card(id) {
            Some(card) => {
                let (sent, closed) = (card.id.clone(), card.id.clone());
                ResponseCard::<App>::new("stack-shown", card)
                    // Nothing is sent here: an answered card is put away.
                    .on_send(move |s: &mut App, _, _, _| state(s).close(&sent))
                    .on_close(move |s: &mut App, _, _| state(s).close(&closed))
                    .build(t)
            }
            None => rune::el(),
        })
        .on_page_prev(|s: &mut App, _: &mut Tx| {
            state(s).stack.page_prev();
        })
        .on_page_next(|s: &mut App, _: &mut Tx| {
            state(s).stack.page_next();
        })
        .build(t)
}

/// The stack, or what stands in its place once every card is gone, and Reset under it.
fn stage(t: Theme, st: &StackState) -> El {
    let reset = Button::new("Reset")
        .variant(ButtonVariant::Neutral)
        .on_press(|s: &mut App, _: &mut Tx| *state(s) = StackState::default())
        .build(t.k)
        .key("stack-reset");
    let mut stage = col().key("stack-stage").w(WIDTH).items_center().gap(SPACE.lg);
    stage = if st.stack.is_empty() {
        stage.child(t.typeset(TextRole::Description, "No cards left: Reset brings them back.").key("stack-empty").color(t.muted()))
    } else {
        stage.child(stack(t, st))
    };
    stage.child(reset)
}

pub fn page_view(s: &App, p: &Pal, cx: &mut Cx<App>, _layer: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let st = s.kernel.slots.get(&STACK);
    page(
        t,
        "card-stack",
        "Card stack",
        "One card at a time, the next ones peeking behind it.",
        vec![section(t, "section-stack", "Three cards, the third unread: page with the arrows, or close the shown card", stage(t, st))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Runtime;
    use sleipnir_shell::testing::{click, runtime_for, shown};
    use sleipnir_shell::views;

    const SETTLE: usize = 60;

    fn opened() -> Runtime<App> {
        let mut rt = runtime_for(App::new(&crate::DEF), true);
        rt.update(|s, _| views::open(s, "card-stack"));
        settle(&mut rt);
        rt
    }

    fn settle(rt: &mut Runtime<App>) {
        for _ in 0..SETTLE {
            rt.frame(1.0 / 60.0);
        }
    }

    fn of(rt: &Runtime<App>, key: &str) -> rune::ElementInfo {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {key}"))
    }

    #[test]
    fn gallery_cards_stack_shows_three_cards_the_third_unread() {
        let rt = opened();
        assert_eq!(rt.state.kernel.slots.get(&STACK).cards.len(), 3, "every fixture is a card the schema accepts");
        for key in
            ["stack", "stack-card-stack-note", "stack-peek-1", "stack-peek-2", "stack-pager", "stack-prev", "stack-count", "stack-next", "stack-new"]
        {
            assert!(shown(&rt, key), "{key} on the page");
        }
        assert_eq!(of(&rt, "stack-count").text.as_deref(), Some("1 / 3"));
        assert!(shown(&rt, "stack-next-dot") && !shown(&rt, "stack-prev-dot"), "the dot is on the arrow that leads to the unread card");
        assert!(shown(&rt, "stack-shown-close"), "the shown note has a close control");
    }

    #[test]
    fn gallery_cards_stack_the_next_arrow_pages_to_card_two() {
        let mut rt = opened();
        click(&mut rt, "stack-next");
        settle(&mut rt);
        assert_eq!(of(&rt, "stack-count").text.as_deref(), Some("2 / 3"));
        assert!(shown(&rt, "stack-card-stack-attention"), "the second card is shown");
        click(&mut rt, "stack-prev");
        settle(&mut rt);
        assert_eq!(of(&rt, "stack-count").text.as_deref(), Some("1 / 3"));
    }

    #[test]
    fn gallery_cards_stack_paging_to_the_unread_card_clears_its_badge() {
        let mut rt = opened();
        click(&mut rt, "stack-next");
        click(&mut rt, "stack-next");
        settle(&mut rt);
        assert_eq!(of(&rt, "stack-count").text.as_deref(), Some("3 / 3"));
        assert!(!shown(&rt, "stack-new"), "nothing is unread once the third is shown");
    }

    #[test]
    fn gallery_cards_stack_closing_the_shown_card_shows_the_next_and_reset_brings_them_back() {
        let mut rt = opened();
        click(&mut rt, "stack-shown-close");
        settle(&mut rt);
        assert_eq!(of(&rt, "stack-count").text.as_deref(), Some("1 / 2"));
        assert!(shown(&rt, "stack-card-stack-attention"));
        click(&mut rt, "stack-reset");
        settle(&mut rt);
        assert_eq!(of(&rt, "stack-count").text.as_deref(), Some("1 / 3"));
        assert!(shown(&rt, "stack-card-stack-note"));
    }
}
