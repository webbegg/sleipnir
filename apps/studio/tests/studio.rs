//! Studio on the shell, headless: its def and scenes, its page commands, Void as its theme, the
//! stage's cards and prompt.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use rune::{Key, Mods};
use sleipnir_cards::doc::Card;
use sleipnir_shell::testing::*;
use studio::{DEF, STATE};

/// The scenes the app is meant to have.
const SCENE_NAMES: [&str; 7] = ["empty", "note", "decision", "merge", "revised", "stack", "past"];

fn scene(name: &str) -> rune::Runtime<sleipnir_shell::App> {
    scene_runtime(&DEF, Some(name), true)
}

fn position(rt: &rune::Runtime<sleipnir_shell::App>) -> Option<(usize, usize)> {
    rt.state.kernel.slots.get(&STATE).stack.position()
}

fn shift() -> Mods {
    Mods { shift: true, ..primary() }
}

/// A config or def the shell can't mount fails here, before it ships.
#[test]
fn studio_def_check() {
    DEF.check();
}

/// Its start and every scene mount, name their controls and come to rest ([`check_scenes`]).
#[test]
fn studio_scenes_check() {
    check_scenes(&DEF, &[]);
}

/// Every scene the plan names is there (and `typing`, the eighth, too).
#[test]
fn studio_scenes_are_the_planned_ones() {
    let names: Vec<_> = DEF.scenes.iter().map(|(n, _)| *n).collect();
    for want in SCENE_NAMES.iter().chain(&["typing"]) {
        assert!(names.contains(want), "no scene {want}: {names:?}");
    }
}

/// Every fixture file is a card `Card::parse` accepts.
#[test]
fn studio_fixtures_are_cards_the_schema_accepts() {
    let names: Vec<_> = studio::fixtures::names().collect();
    assert!(names.len() >= 7, "{names:?}");
    for name in names {
        assert_eq!(studio::fixtures::problem(name), None, "{name}");
        assert!(studio::fixtures::card(name).is_some(), "{name}");
    }
}

/// Its fixtures are cards `Card::parse` accepts, and each one is on the stage in its scene.
#[test]
fn studio_fixtures_parse_and_fill_their_scenes() {
    for (name, want) in [("note", 1), ("decision", 1), ("merge", 1), ("revised", 1), ("past", 1), ("stack", 3)] {
        let rt = scene(name);
        let st = rt.state.kernel.slots.get(&STATE);
        assert_eq!(st.stack.len(), want, "{name}");
        for id in st.stack.ids() {
            let card: &Card = st.card(id).unwrap_or_else(|| panic!("{name}: no card {id}"));
            assert_eq!(card.id, id);
        }
    }
    assert!(scene("empty").state.kernel.slots.get(&STATE).stack.is_empty());
}

/// Studio opens on Void unless the person chose another theme (D9, D11): a wrong id in
/// `sleipnir.json` or a Void that was never registered falls back to OpenCode and fails here.
#[test]
fn studio_opens_on_void() {
    for name in SCENE_NAMES {
        for dark in [true, false] {
            let _rt = scene_runtime(&DEF, Some(name), dark);
            let themes = sleipnir_ui::themes::all();
            assert_eq!(themes[sleipnir_ui::themes::active()].id, "void", "{name} (dark: {dark})");
        }
    }
}

/// Both page commands are in the kernel's list with the keys L40 names and titles from the app's
/// catalog, show in the palette, and run: they page the stack.
#[test]
fn studio_page_commands_are_listed_and_page_the_stack() {
    let mut rt = scene("stack");
    let cmds = &rt.state.kernel.commands;
    let prev = cmds.get("studio.page_prev").expect("page previous is a command");
    let next = cmds.get("studio.page_next").expect("page next is a command");
    assert_eq!((prev.title_text(), next.title_text()), ("Previous card", "Next card"));
    assert_eq!(prev.parsed_keybind().map(|_| ()), Some(()));
    assert!(next.chord().is_some() && prev.chord().is_some());
    // In the palette.
    press(&mut rt, Key::Command('k'), primary());
    type_text(&mut rt, "card");
    assert!(shown(&rt, "palette-row-studio.page_prev") && shown(&rt, "palette-row-studio.page_next"), "{:?}", texts(&rt));
    press(&mut rt, Key::Escape, Mods::default());
    // The stack opens on its first card with one unread behind it.
    assert_eq!(position(&rt), Some((1, 3)));
    assert_eq!(rt.state.kernel.slots.get(&STATE).stack.unread_count(), 1);
    // Run by the keys a Mac sends for Shift+] and Shift+[ (the shifted character), and unshifted.
    press(&mut rt, Key::Command('}'), shift());
    assert_eq!(position(&rt), Some((2, 3)));
    press(&mut rt, Key::Command(']'), shift());
    assert_eq!(position(&rt), Some((3, 3)));
    assert_eq!(rt.state.kernel.slots.get(&STATE).stack.unread_count(), 0, "paged to");
    press(&mut rt, Key::Command('{'), shift());
    assert_eq!(position(&rt), Some((2, 3)));
    press(&mut rt, Key::Command('['), shift());
    assert_eq!(position(&rt), Some((1, 3)));
    // The palette's row runs it too.
    press(&mut rt, Key::Command('k'), primary());
    type_text(&mut rt, "next card");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(position(&rt), Some((2, 3)));
}

/// The pager's arrows page the same stack the commands do.
#[test]
fn studio_pager_arrows_page_the_stack() {
    let mut rt = scene("stack");
    assert!(shown(&rt, "studio-stack-new"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "1 new"), "{:?}", texts(&rt));
    click(&mut rt, "studio-stack-next");
    assert_eq!(position(&rt), Some((2, 3)));
    click(&mut rt, "studio-stack-prev");
    assert_eq!(position(&rt), Some((1, 3)));
}

/// A note's close control withdraws it from the stack; the stage is empty then, prompt left.
#[test]
fn studio_closing_the_card_empties_the_stage() {
    let mut rt = scene("note");
    assert!(shown(&rt, "studio-card"));
    click(&mut rt, "studio-card-close");
    assert!(position(&rt).is_none());
    assert!(!shown(&rt, "studio-card") && shown(&rt, "studio-prompt"));
}

/// A decision's action answers it: the card leaves the stack.
#[test]
fn studio_an_action_answers_the_card() {
    let mut rt = scene("decision");
    let action = rt.state.kernel.slots.get(&STATE).card("decision").expect("the decision").actions[0].id.clone();
    click(&mut rt, &format!("studio-card-action-{action}"));
    assert!(position(&rt).is_none());
}

/// The empty stage has the prompt only, with the app's placeholder; Enter sends: the draft
/// becomes the last turn's bubble, its reply working, and the field is empty again.
#[test]
fn studio_the_prompt_sends_into_the_last_turn() {
    let mut rt = scene("empty");
    assert!(shown(&rt, "studio-prompt") && !shown(&rt, "studio-last"));
    // The placeholder is not on the tree (the field draws it); its words are the catalog's.
    assert_eq!(studio::t!("prompt.placeholder"), "give your first mate a task");
    assert!(shown(&rt, "studio-prompt-text"));
    click(&mut rt, "studio-prompt-text");
    type_text(&mut rt, "fix the login loop");
    press(&mut rt, Key::Enter, Mods::default());
    assert!(shown(&rt, "studio-last"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "fix the login loop"));
    assert!(has_text(&rt, "Working"), "{:?}", texts(&rt));
    assert_eq!(rt.state.kernel.slots.get(&STATE).draft.text, "");
}

/// The typing scene: a three-line draft taller than one line, and a last turn above it.
#[test]
fn studio_typing_grows_the_pill_and_lifts_the_stage() {
    let rt = scene("typing");
    assert!(shown(&rt, "studio-last"));
    let st = rt.state.kernel.slots.get(&STATE);
    assert_eq!(st.draft.text.split('\n').count(), 3);
    let one = scene("empty");
    let (tall, short) = (rt.elements(), one.elements());
    let h = |els: &[rune::ElementInfo]| els.iter().find(|e| e.key.as_deref() == Some("studio-prompt")).map(|e| e.rect[3]).expect("the pill");
    assert!(h(&tall) > h(&short), "{} vs {}", h(&tall), h(&short));
}
