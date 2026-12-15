//! Response card.
//!
//! A card document drawn: a chip and title, the words the person asked, the blocks, the
//! questions, the facts and the actions. Three cards, one at a time by a switch (a scene each),
//! each a fixture document: a decision, which
//! is live (pick an option and the count under it changes, nothing is sent until an action is
//! pressed, and the line under it says what was sent), a note with a picture and a close control,
//! and a past card, read-only with its answers and the action pressed marked.
//!
//! The picks sit in a kernel slot (`RESPONSE`) the feature registers, which the decision
//! reads and its options change; a press of an action or of a close control only says so in the
//! status line, as an app that sends nothing would.

use rune::{Cx, El, Pixels, Tx, col};
use sleipnir_cards::card::{Picks, ResponseCard};
use sleipnir_cards::doc::Card;
use sleipnir_cards::images::Images;
use sleipnir_kernel::Slot;
use sleipnir_shell::App;
use sleipnir_ui::forms::SegmentedControl;
use sleipnir_ui::foundations::{SPACE, TextRole, Theme};
use sleipnir_ui::palette::Pal;

use super::read;
use crate::page::{page, section};

/// What the status line says before anything is pressed.
const NOTHING: &str = "Nothing sent yet: pick an option, then press an action.";
/// The picture's pixel size; the note shows it at the size its card gives.
const SHOT: (u32, u32) = (96, 60);

/// Which card the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Decision,
    Note,
    Past,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Decision, Kind::Note, Kind::Past];
    const LABELS: [&'static str; 3] = ["Decision", "Note", "Past"];

    fn index(self) -> usize {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}

/// Shows card `kind` (a scene's start, and the switch's pick).
pub fn show(s: &mut App, kind: Kind) {
    state(s).shown = kind;
}

/// The page's state.
pub struct ResponseState {
    cards: Vec<Card>,
    /// What is picked on the decision (and which blocks are open).
    pub picks: Picks,
    images: Images,
    /// What the last press said.
    status: String,
    /// The card on the page.
    shown: Kind,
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
        Self { cards, picks: Picks::new(), images, status: NOTHING.to_owned(), shown: Kind::default() }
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

/// The switch, the card it picks, and the line under it that says what was pressed.
fn shown(t: Theme, st: &ResponseState) -> El {
    let switch = SegmentedControl::new(&Kind::LABELS, Some(st.shown.index()))
        .label("Card")
        .on_pick(|s: &mut App, i: usize, _: &mut Tx| show(s, Kind::ALL.get(i).copied().unwrap_or_default()))
        .build(t.k)
        .key("response-kind");
    let id = match st.shown {
        Kind::Decision => "response-decision",
        Kind::Note => "response-note",
        Kind::Past => "response-past",
    };
    let status = t.typeset(TextRole::Description, st.status.clone()).key("response-status").color(t.muted());
    col().key("response-live").gap(SPACE.md).child(switch).children(card(t, st, id, id)).child(status)
}

pub fn page_view(s: &App, p: &Pal, cx: &mut Cx<App>, _layer: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let st = s.kernel.slots.get(&RESPONSE);
    let what = match st.shown {
        Kind::Decision => "Decision: picks send nothing until an action is pressed",
        Kind::Note => "Note: a picture, and a close control",
        Kind::Past => "Past: read-only, the answers given and the action pressed",
    };
    page(
        t,
        "card-response",
        "Response card",
        "A card document the agent sends, drawn with the library's pieces.",
        vec![section(t, "section-card", what, shown(t, st))],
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

    fn switch(rt: &mut Runtime<App>, to: Kind) {
        rt.update(|s, _| show(s, to));
        for _ in 0..SETTLE {
            rt.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn gallery_cards_response_shows_a_decision_a_note_and_a_past_card_one_at_a_time() {
        let mut rt = opened();
        assert_eq!(rt.state.kernel.slots.get(&RESPONSE).cards.len(), 3, "every fixture is a card the schema accepts");
        let decision = [
            "response-decision",
            "response-decision-title",
            "response-decision-q-approach-opt-wait",
            "response-decision-q-approach-rec-wait",
            "response-decision-q-extras-opt-retry",
            "response-decision-facts",
            "response-decision-action-go",
        ];
        let note = ["response-note", "response-note-close", "response-note-fig-shot"];
        let past = ["response-past", "response-past-past", "response-past-close"];
        assert!(shown(&rt, "response-kind"), "the switch is on the page");
        for (kind, on) in [(Kind::Decision, &decision[..]), (Kind::Note, &note[..]), (Kind::Past, &past[..])] {
            switch(&mut rt, kind);
            for key in [&decision[..], &note[..], &past[..]].concat() {
                assert_eq!(shown(&rt, key), on.contains(&key), "{key} with {kind:?} shown");
            }
            assert!(shown(&rt, "response-status"));
            // A whole card fits the page's golden: its foot is above the window's.
            let card = of(&rt, on[0]);
            assert!(card.rect[1] + card.rect[3] <= 760.0, "{kind:?} ends at {}", card.rect[1] + card.rect[3]);
        }
        switch(&mut rt, Kind::Decision);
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
        switch(&mut rt, Kind::Past);
        click(&mut rt, "response-past-close");
        assert_eq!(of(&rt, "response-status").text.as_deref(), Some("Closed response-past."));
    }
}
