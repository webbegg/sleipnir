//! Response card.
//!
//! A card document drawn: a chip and title, the words the person asked, the blocks, the
//! questions, the facts and the actions. Three cards, each a fixture document: a decision, which
//! is live (pick an option and the count under it changes, nothing is sent until an action is
//! pressed, and the line under it says what was sent), a note with a picture and a close control,
//! and a past card, read-only with its answers and the action pressed marked.
//!
//! The picks sit in a kernel slot (`RESPONSE`) the feature registers, which the decision
//! reads and its options change; a press of an action or of a close control only says so in the
//! status line, as an app that sends nothing would.

use rune::{Cx, El, Pixels, col};
use sleipnir_cards::card::{Picks, ResponseCard};
use sleipnir_cards::doc::Card;
use sleipnir_cards::images::Images;
use sleipnir_kernel::Slot;
use sleipnir_shell::App;
use sleipnir_ui::foundations::{SPACE, TextRole, Theme};
use sleipnir_ui::palette::Pal;

use super::read;
use crate::page::{page, section};

/// What the status line says before anything is pressed.
const NOTHING: &str = "Nothing sent yet: pick an option, then press an action.";
/// The picture's pixel size; the note shows it at the size its card gives.
const SHOT: (u32, u32) = (96, 60);

/// The page's state.
pub struct ResponseState {
    cards: Vec<Card>,
    /// What is picked on the decision (and which blocks are open).
    pub picks: Picks,
    images: Images,
    /// What the last press said.
    status: String,
}

impl Default for ResponseState {
    fn default() -> Self {
        let cards = read(&[
            include_str!("fixtures/response-decision.json"),
            include_str!("fixtures/response-note.json"),
            include_str!("fixtures/response-past.json"),
        ]);
        let mut images = Images::new();
        images.insert("response-shot", shot());
        Self { cards, picks: Picks::new(), images, status: NOTHING.to_owned() }
    }
}

impl ResponseState {
    fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }
}

/// The page's state, put in the kernel's slots by its feature.
pub static RESPONSE: Slot<ResponseState> = Slot::new();

fn state(s: &mut App) -> &mut ResponseState {
    s.kernel.slots.get_mut(&RESPONSE)
}

fn picks_of(s: &mut App) -> &mut Picks {
    &mut state(s).picks
}

/// A small page-like picture: a gradient with a header bar and a button.
fn shot() -> Pixels {
    let (w, h) = SHOT;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let fade = y as f32 / (h - 1) as f32;
            let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * fade) as u8;
            let header = y < 8;
            let button = (32..64).contains(&x) && (38..48).contains(&y);
            let px = if header || button { [0x5a, 0x7a, 0x9a] } else { [mix(0x2a, 0x10), mix(0x32, 0x14), mix(0x3c, 0x1c)] };
            rgba.extend([px[0], px[1], px[2], 255]);
        }
    }
    Pixels::from_rgba(w, h, rgba)
}

/// Card `id` as a response card keyed `key`: its picks, its pictures, and its presses said in
/// the status line.
fn card(t: Theme, st: &ResponseState, id: &str, key: &str) -> Option<El> {
    let card = st.card(id)?;
    Some(
        ResponseCard::<App>::new(key, card)
            .images(&st.images)
            .picks(&st.picks, picks_of)
            .on_send(|s: &mut App, action, answers, _| {
                state(s).status = format!("Pressed {action}: {} answered.", answers.len());
            })
            .on_close(|s: &mut App, card, _| state(s).status = format!("Closed {card}."))
            .build(t),
    )
}

/// The decision, and the line under it that says what was pressed.
fn decision(t: Theme, st: &ResponseState) -> El {
    let status = t.typeset(TextRole::Description, st.status.clone()).key("response-status").color(t.muted());
    col().key("response-live").gap(SPACE.sm).children(card(t, st, "response-decision", "response-decision")).child(status)
}

pub fn page_view(s: &App, p: &Pal, cx: &mut Cx<App>, _layer: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let st = s.kernel.slots.get(&RESPONSE);
    let one = |id: &str, key: &str| col().key(format!("{key}-box")).children(card(t, st, id, key));
    page(
        t,
        "card-response",
        "Response card",
        "A card document the agent sends, drawn with the library's pieces.",
        vec![
            section(t, "section-decision", "Decision: picks send nothing until an action is pressed", decision(t, st)),
            section(t, "section-note", "Note: a picture, and a close control", one("response-note", "response-note")),
            section(t, "section-past", "Past: read-only, the answers given and the action pressed", one("response-past", "response-past")),
        ],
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
        rt.update(|s, _| views::open(s, "card-response"));
        for _ in 0..SETTLE {
            rt.frame(1.0 / 60.0);
        }
        rt
    }

    fn of(rt: &Runtime<App>, key: &str) -> rune::ElementInfo {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {key}"))
    }

    #[test]
    fn gallery_cards_response_shows_a_decision_a_note_and_a_past_card() {
        let rt = opened();
        assert_eq!(rt.state.kernel.slots.get(&RESPONSE).cards.len(), 3, "every fixture is a card the schema accepts");
        for key in [
            "response-decision",
            "response-decision-title",
            "response-decision-q-approach-opt-wait",
            "response-decision-q-approach-rec-wait",
            "response-decision-q-extras-opt-retry",
            "response-decision-facts",
            "response-decision-action-go",
            "response-note",
            "response-note-close",
            "response-note-fig-shot",
            "response-past",
            "response-past-past",
            "response-past-close",
            "response-status",
        ] {
            assert!(shown(&rt, key), "{key} on the page");
        }
        assert!(!shown(&rt, "response-decision-close"), "a decision leaves only by an action");
        assert_eq!(of(&rt, "response-status").text.as_deref(), Some(NOTHING));
    }

    #[test]
    fn gallery_cards_response_clicking_a_radio_records_the_pick_in_the_page_state() {
        let mut rt = opened();
        assert!(!rt.state.kernel.slots.get(&RESPONSE).picks.is_picked("approach", "stub"));
        click(&mut rt, "response-decision-q-approach-opt-stub");
        assert!(rt.state.kernel.slots.get(&RESPONSE).picks.is_picked("approach", "stub"), "the radio recorded its pick");
        click(&mut rt, "response-decision-q-approach-opt-wait");
        let picks = &rt.state.kernel.slots.get(&RESPONSE).picks;
        assert!(picks.is_picked("approach", "wait") && !picks.is_picked("approach", "stub"), "a single question holds one");
    }

    #[test]
    fn gallery_cards_response_an_action_and_a_close_say_what_was_pressed() {
        let mut rt = opened();
        click(&mut rt, "response-decision-q-approach-opt-wait");
        click(&mut rt, "response-decision-action-go");
        assert_eq!(of(&rt, "response-status").text.as_deref(), Some("Pressed go: 1 answered."));
        // The past card is below the fold: scroll the page to it.
        for _ in 0..30 {
            rt.wheel(760.0, 400.0, -120.0);
            rt.frame(1.0 / 60.0);
        }
        for _ in 0..SETTLE {
            rt.frame(1.0 / 60.0);
        }
        click(&mut rt, "response-past-close");
        assert_eq!(of(&rt, "response-status").text.as_deref(), Some("Closed response-past."));
    }
}
