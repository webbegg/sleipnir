//! The home stage: the shown card in a column over the stage, and under it the last turn and
//! the prompt. The prompt grows upward as the draft does, and the stage above it lifts with it.

use rune::{Cx, El, TextEdit, col, el};
use sleipnir_cards::card::ResponseCard;
use sleipnir_cards::stack::{CardStack, WIDTH};
use sleipnir_chat::prompt::{LastTurn, PromptPill};
use sleipnir_shell::App;
use sleipnir_ui::foundations::{SPACE, Theme};
use sleipnir_ui::palette::Pal;

use crate::state::{STATE, State};
use crate::t;

/// The id of the home view.
pub const VIEW: &str = "home";

/// Below the prompt.
const FOOT: f32 = SPACE.xl;

fn state(s: &mut App) -> &mut State {
    s.kernel.slots.get_mut(&STATE)
}

fn draft_of(s: &mut App) -> &mut TextEdit {
    &mut state(s).draft
}

fn picks_of(s: &mut App) -> &mut sleipnir_cards::card::Picks {
    &mut state(s).picks
}

/// The main view.
pub fn home(s: &App, p: &Pal, cx: &mut Cx<App>, _: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let st = s.kernel.slots.get(&STATE);
    // The stage is what is left above the prompt, so it lifts by the pill's height as the draft
    // grows: the pill sets itself to `PromptPill::height` and the stage shrinks to match.
    let stage = col().key("studio-stage").w_full().grow(1.0).shrink().min_h(0.0).center().child(stack(t, st));
    col().key("studio-home").w_full().grow(1.0).shrink().items_center().child(stage).child(dock(t, st))
}

/// The card stack, drawing the shown card.
fn stack(t: Theme, st: &State) -> El {
    CardStack::<App>::new("studio-stack", &st.stack)
        .card(|id| match st.card(id) {
            Some(card) => {
                let id = card.id.clone();
                let sent = id.clone();
                ResponseCard::<App>::new("studio-card", card)
                    .images(&st.images)
                    .picks(&st.picks, picks_of)
                    // Nothing is sent in a fixture app: answering a card puts it away.
                    .on_send(move |s: &mut App, _, _, _| state(s).close(&sent))
                    .on_close(|s: &mut App, card, _| state(s).close(card))
                    .build(t)
            }
            None => el(),
        })
        .on_page_prev(|s: &mut App, _| {
            state(s).stack.page_prev();
        })
        .on_page_next(|s: &mut App, _| {
            state(s).stack.page_next();
        })
        .build(t)
}

/// The last turn above the prompt pill.
fn dock(t: Theme, st: &State) -> El {
    let mut dock = col().key("studio-dock").w(WIDTH).gap(SPACE.md).pb(FOOT);
    if let Some(turn) = &st.last {
        let last = LastTurn::new("studio-last", turn.prompt.clone()).width(WIDTH);
        dock = dock.child(
            match &turn.reply {
                Some(reply) => last.reply(reply.clone()),
                None => last.working(),
            }
            .build(t),
        );
    }
    let pill = PromptPill::new("studio-prompt", &st.draft)
        .placeholder(t!("prompt.placeholder"))
        .label(t!("prompt.label"))
        .on_edit(draft_of)
        .on_submit(|s: &mut App, _| state(s).send_draft());
    dock.child(pill.build(t))
}
