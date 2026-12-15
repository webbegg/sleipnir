use std::collections::BTreeMap;

use rune::{Cx, El, Env, Runtime, col};
use serde_json::{Value, json};
use sleipnir_ui::elements::testing::{a11y, both, click, info, inside};
use sleipnir_ui::foundations::Theme;

use super::{Picks, ResponseCard};
use crate::doc::{Answer, Card, QuestionKind};
use crate::images::{Images, NoImages};

const EVERY: &str = include_str!("../../fixtures/every-block.json");

fn every() -> Value {
    serde_json::from_str(EVERY).unwrap()
}

fn card(v: &Value) -> Card {
    Card::parse(&v.to_string()).unwrap()
}

fn opts(ids: &[&str]) -> Answer {
    Answer::Options(ids.iter().map(|s| s.to_string()).collect())
}

/// The fixture as a decision with no revision.
fn plain() -> Value {
    let mut v = every();
    v.as_object_mut().unwrap().remove("revision");
    v
}

// ---- the picks machine ----

#[test]
fn studio_card_picks_single_replaces_multi_adds_and_toggle_clears() {
    let mut p = Picks::new();
    p.pick("pick", QuestionKind::Single, "wait");
    p.pick("pick", QuestionKind::Single, "stub");
    assert!(p.is_picked("pick", "stub") && !p.is_picked("pick", "wait"), "a single question holds one");
    p.pick("also", QuestionKind::Multi, "retry");
    p.pick("also", QuestionKind::Multi, "log");
    assert!(p.is_picked("also", "retry") && p.is_picked("also", "log"), "a multi question holds several");
    p.unpick("also", "retry");
    assert!(!p.is_picked("also", "retry") && p.is_picked("also", "log"));
    p.toggle("pick", QuestionKind::Single, "stub");
    assert!(!p.is_picked("pick", "stub"), "pressing the picked one again clears it");
    p.toggle("also", QuestionKind::Multi, "retry");
    assert!(p.is_picked("also", "retry"));
}

#[test]
fn studio_card_picks_answers_follow_the_cards_option_order_and_the_outcome_shape() {
    let c = card(&plain());
    let mut p = Picks::new();
    assert!(p.answers(&c).is_empty());
    p.pick("also", QuestionKind::Multi, "log");
    p.pick("also", QuestionKind::Multi, "retry");
    p.pick("pick", QuestionKind::Single, "wait");
    p.set_text("note", "  use the clock  ");
    let want: BTreeMap<String, Answer> =
        [("also".into(), opts(&["retry", "log"])), ("pick".into(), opts(&["wait"])), ("note".into(), Answer::Text("use the clock".into()))].into();
    assert_eq!(p.answers(&c), want);
    p.set_text("note", "   ");
    assert!(!p.answers(&c).contains_key("note"), "blank words are no answer");
    p.pick("ghost", QuestionKind::Single, "x");
    assert!(!p.answers(&c).contains_key("ghost"), "answers hold only the card's questions");
}

#[test]
fn studio_card_picks_count_answered_questions() {
    let c = card(&plain());
    let mut p = Picks::new();
    assert_eq!((p.answered_count(&c), Picks::total(&c)), (0, 3));
    p.pick("pick", QuestionKind::Single, "wait");
    assert_eq!(p.answered_count(&c), 1);
    p.set_text("note", "x");
    p.pick("also", QuestionKind::Multi, "log");
    assert_eq!(p.answered_count(&c), 3);
    p.unpick("also", "log");
    assert_eq!(p.answered_count(&c), 2);
}

#[test]
fn studio_card_picks_required_marks_off_only_the_primary() {
    let c = card(&plain());
    let (go, later) = (&c.actions[0], &c.actions[1]);
    let mut p = Picks::new();
    let reason = p.marked_off(&c, go).expect("the required question is unanswered");
    assert!(reason.contains("Which way?"), "the reason names the question: {reason}");
    assert_eq!(p.marked_off(&c, later), None, "other actions stay pressable");
    p.pick("pick", QuestionKind::Single, "wait");
    assert_eq!(p.marked_off(&c, go), None);

    let mut v = plain();
    v["actions"] = json!([{ "id": "a", "label": "A" }, { "id": "b", "label": "B" }]);
    let c = card(&v);
    assert!(c.actions.iter().all(|a| Picks::new().marked_off(&c, a).is_none()), "no primary, nothing marked off");
}

#[test]
fn studio_card_picks_details_open_and_close() {
    let mut p = Picks::new();
    assert!(!p.is_open("more"));
    p.toggle_open("more");
    assert!(p.is_open("more"));
    p.toggle_open("more");
    assert!(!p.is_open("more"));
}

// ---- the built tree ----

struct Demo {
    t: Theme<'static>,
    card: Card,
    picks: Picks,
    images: Images,
    sent: Vec<(String, BTreeMap<String, Answer>)>,
    closed: Vec<String>,
    width: f32,
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    col().key("window").child(
        ResponseCard::<Demo>::new("card", &s.card)
            .width(s.width)
            .images(&s.images)
            .picks(&s.picks, |s: &mut Demo| &mut s.picks)
            .on_send(|s: &mut Demo, id, answers, _| s.sent.push((id.to_owned(), answers)))
            .on_close(|s: &mut Demo, id, _| s.closed.push(id.to_owned()))
            .build(s.t),
    )
}

fn mount_with(t: Theme<'static>, v: &Value, width: f32) -> Runtime<Demo> {
    let demo = Demo { t, card: card(v), picks: Picks::new(), images: Images::new(), sent: vec![], closed: vec![], width };
    let mut rt = Runtime::new(demo, view, (900.0, 4000.0), Env::new(t.dark(), 2.0));
    rt.frame(0.0);
    rt
}

fn mount(t: Theme<'static>, v: &Value) -> Runtime<Demo> {
    mount_with(t, v, super::WIDTH)
}

fn has(rt: &Runtime<Demo>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn text_of(rt: &Runtime<Demo>, key: &str) -> Option<String> {
    info(rt, key).text
}

fn checked(rt: &Runtime<Demo>, key: &str) -> bool {
    a11y(rt, key).and_then(|n| n.get("states").and_then(|s| s.as_array().map(|a| a.iter().any(|x| x == "checked")))).unwrap_or(false)
}

fn desc(rt: &Runtime<Demo>, key: &str) -> Option<String> {
    a11y(rt, key).and_then(|n| n.get("description").and_then(|d| d.as_str()).map(str::to_owned))
}

#[test]
fn studio_card_picks_send_nothing_and_the_footer_counts_them() {
    for t in both() {
        let mut rt = mount(t, &plain());
        assert_eq!(text_of(&rt, "card-count").as_deref(), Some("0 of 3 answered"));
        click(&mut rt, "card-q-pick-opt-stub");
        click(&mut rt, "card-q-also-opt-log");
        click(&mut rt, "card-q-also-opt-retry");
        assert!(rt.state.sent.is_empty() && rt.state.closed.is_empty(), "picks call nothing");
        assert_eq!(rt.state.picks.answers(&rt.state.card).len(), 2);
        assert_eq!(text_of(&rt, "card-count").as_deref(), Some("2 of 3 answered"));
        assert!(checked(&rt, "card-q-pick-opt-stub") && !checked(&rt, "card-q-pick-opt-wait"));
        click(&mut rt, "card-q-pick-opt-wait");
        assert!(checked(&rt, "card-q-pick-opt-wait") && !checked(&rt, "card-q-pick-opt-stub"), "a single question holds one");
    }
}

#[test]
fn studio_card_questions_arrive_unpicked_with_the_recommended_one_marked() {
    for t in both() {
        let rt = mount(t, &plain());
        assert!(rt.state.picks.answers(&rt.state.card).is_empty());
        assert!(has(&rt, "card-q-pick-rec-wait"), "the recommended option is marked");
        assert!(!has(&rt, "card-q-pick-rec-stub") && !has(&rt, "card-q-also-rec-retry"));
        assert!(!checked(&rt, "card-q-pick-opt-wait") && !checked(&rt, "card-q-pick-opt-stub"));
    }
}

#[test]
fn studio_card_a_non_primary_press_sends_its_id_with_the_partial_answers() {
    let mut rt = mount(both()[0], &plain());
    click(&mut rt, "card-q-also-opt-log");
    click(&mut rt, "card-action-later");
    assert_eq!(rt.state.sent, vec![("later".to_owned(), [("also".to_owned(), opts(&["log"]))].into())]);
    assert!(rt.state.closed.is_empty());
}

#[test]
fn studio_card_a_primary_press_sends_its_id_with_all_answers() {
    let mut rt = mount(both()[1], &plain());
    click(&mut rt, "card-q-pick-opt-wait");
    click(&mut rt, "card-q-also-opt-retry");
    rt.update(|s, _| s.picks.set_text("note", "thanks"));
    rt.frame(0.0);
    click(&mut rt, "card-action-go");
    let want: BTreeMap<String, Answer> =
        [("pick".into(), opts(&["wait"])), ("also".into(), opts(&["retry"])), ("note".into(), Answer::Text("thanks".into()))].into();
    assert_eq!(rt.state.sent, vec![("go".to_owned(), want)]);
}

#[test]
fn studio_card_a_required_question_marks_off_only_the_primary() {
    for t in both() {
        let mut rt = mount(t, &plain());
        let go = info(&rt, "card-action-go");
        assert!(go.focusable, "the marked-off action is still a Tab stop");
        assert!(go.layer_opacity < 1.0, "and dimmed");
        let reason = desc(&rt, "card-action-go").expect("its reason is its description");
        assert!(reason.contains("Which way?"), "{reason}");
        let later = info(&rt, "card-action-later");
        assert!(later.layer_opacity >= 1.0 && desc(&rt, "card-action-later").is_none_or(|d| d.is_empty()));
        click(&mut rt, "card-action-go");
        assert!(rt.state.sent.is_empty(), "a marked-off action sends nothing");
        click(&mut rt, "card-action-later");
        assert_eq!(rt.state.sent.len(), 1, "the other stays pressable");
        click(&mut rt, "card-q-pick-opt-wait");
        assert!(info(&rt, "card-action-go").layer_opacity >= 1.0, "answering lifts the mark");
        assert!(desc(&rt, "card-action-go").is_none_or(|d| d.is_empty()));
        click(&mut rt, "card-action-go");
        assert_eq!(rt.state.sent.len(), 2);
    }
}

#[test]
fn studio_card_without_a_primary_nothing_is_marked_off() {
    let mut v = plain();
    v["actions"] = json!([{ "id": "a", "label": "Option A" }, { "id": "b", "label": "Option B" }]);
    let mut rt = mount(both()[0], &v);
    for k in ["card-action-a", "card-action-b"] {
        assert!(info(&rt, k).layer_opacity >= 1.0, "{k}");
    }
    click(&mut rt, "card-action-a");
    assert_eq!(rt.state.sent.len(), 1);
}

#[test]
fn studio_card_no_revision_line_without_a_revision() {
    let rt = mount(both()[0], &plain());
    assert!(!has(&rt, "card-revision"));
    assert!(rt.elements().iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("card-bar-"))), "and no bars");
}

#[test]
fn studio_card_revised_draws_bars_only_beside_new_blocks() {
    for t in both() {
        let rt = mount(t, &every());
        assert_eq!(text_of(&rt, "card-revision").as_deref(), Some("Revised \u{b7} v2"));
        let bars: Vec<String> = rt.elements().iter().filter_map(|e| e.key.clone()).filter(|k| k.starts_with("card-bar-")).collect();
        assert_eq!(bars, ["card-bar-why", "card-bar-pick"]);
        let (bar, block) = (info(&rt, "card-bar-why"), info(&rt, "card-block-why"));
        assert_eq!(bar.rect[2], 2.0, "2 px wide");
        assert_eq!(bar.fill, t.accent());
        assert!(bar.rect[0] < block.rect[0], "beside the block, at its start");
        assert!(bar.rect[3] > 0.0 && (bar.rect[1] - block.rect[1]).abs() < 1.0);
    }
}

#[test]
fn studio_card_rewritten_past_half_new_has_no_bars() {
    let mut v = every();
    let ids: Vec<Value> = v["blocks"].as_array().unwrap().iter().map(|b| b["id"].clone()).collect();
    let n = ids.len();
    v["revision"] = json!({ "number": 3, "new": ids[..n / 2 + 1] });
    let rt = mount(both()[0], &v);
    assert_eq!(text_of(&rt, "card-revision").as_deref(), Some("Rewritten \u{b7} v3"));
    assert!(rt.elements().iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("card-bar-"))));
    // Exactly half is still a revision, with bars.
    v["blocks"].as_array_mut().unwrap().truncate(4);
    v["revision"] = json!({ "number": 3, "new": [ids[0], ids[1]] });
    v["actions"] = json!([]);
    let rt = mount(both()[0], &v);
    assert_eq!(text_of(&rt, "card-revision").as_deref(), Some("Revised \u{b7} v3"), "half is not more than half");
    assert!(has(&rt, "card-bar-lead") && has(&rt, "card-bar-why"));
}

#[test]
fn studio_card_close_is_on_notes_attentions_and_past_cards_not_decisions() {
    let past = {
        let mut v = plain();
        v["outcome"] = json!({ "answers": { "pick": ["wait"] }, "chosen": "go", "at": "yesterday" });
        v
    };
    let note = {
        let mut v = plain();
        v["actions"] = json!([]);
        v["blocks"].as_array_mut().unwrap().retain(|b| b["type"] != "question");
        v.as_object_mut().unwrap().remove("revision");
        v
    };
    let attention = {
        let mut v = note.clone();
        v["author"] = json!("app");
        v
    };
    let attention_with_actions = {
        let mut v = plain();
        v["author"] = json!("app");
        v
    };
    for (name, v, close) in [
        ("decision", plain(), false),
        ("note", note, true),
        ("attention", attention, true),
        ("attention with actions", attention_with_actions, true),
        ("past", past, true),
    ] {
        let rt = mount(both()[0], &v);
        assert_eq!(has(&rt, "card-close"), close, "{name}");
        if close {
            let node = a11y(&rt, "card-close").expect("in the tree");
            assert_eq!(node["name"].as_str(), Some("Close card"), "{name}");
            assert_eq!(node["role"].as_str(), Some("button"));
        }
    }
}

#[test]
fn studio_card_pressing_close_calls_on_close_with_the_card_id_and_not_on_send() {
    let mut v = plain();
    v["actions"] = json!([]);
    v["blocks"].as_array_mut().unwrap().retain(|b| b["type"] != "question");
    v.as_object_mut().unwrap().remove("revision");
    let mut rt = mount(both()[1], &v);
    click(&mut rt, "card-close");
    assert_eq!(rt.state.closed, ["card-every-block"]);
    assert!(rt.state.sent.is_empty());
}

fn past() -> Value {
    let mut v = plain();
    v["outcome"] = json!({ "answers": { "pick": ["stub"], "also": ["retry", "log"], "note": "Go ahead." }, "chosen": "go", "at": "2 days ago" });
    v
}

#[test]
fn studio_card_past_is_read_only_with_its_answers_and_the_chosen_action_marked() {
    for t in both() {
        let mut rt = mount(t, &past());
        assert!(has(&rt, "card-past"), "the PAST strip");
        assert_eq!(text_of(&rt, "card-past-label").as_deref(), Some("PAST"));
        assert_eq!(text_of(&rt, "card-past-at").as_deref(), Some("2 days ago"), "shown as given");
        for (k, role) in [("card-action-go", "button"), ("card-action-later", "button")] {
            let e = info(&rt, k);
            assert!(!e.focusable && e.role != role, "{k} is inert: {e:?}");
        }
        assert!(has(&rt, "card-action-go-mark") && !has(&rt, "card-action-later-mark"), "the chosen one is marked");
        assert_eq!(desc(&rt, "card-action-go").as_deref(), Some("Chosen"));
        click(&mut rt, "card-action-go");
        click(&mut rt, "card-action-later");
        click(&mut rt, "card-q-pick-opt-wait");
        assert!(rt.state.sent.is_empty(), "nothing is sent");
        assert!(!rt.state.picks.is_picked("pick", "wait"), "options are not pickable");
        assert!(checked(&rt, "card-q-pick-opt-stub") && !checked(&rt, "card-q-pick-opt-wait"), "the submitted answer shows");
        assert!(checked(&rt, "card-q-also-opt-retry") && checked(&rt, "card-q-also-opt-log"));
        assert_eq!(text_of(&rt, "card-q-note-answer").as_deref(), Some("Go ahead."));
        assert!(!has(&rt, "card-count"), "no count on a past card");
        assert!(has(&rt, "card-close"));
    }
}

#[test]
fn studio_card_a_missing_picture_draws_the_placeholder_in_its_box() {
    let mut v = plain();
    v["blocks"] = json!([{ "id": "shots", "type": "figure", "figure": { "kind": "pictures", "items": [
        { "image": "wide", "width": 1200, "height": 600 }, { "image": "small", "width": 200, "height": 100 } ] } }]);
    v["actions"] = json!([]);
    for t in both() {
        let rt = mount_with(t, &v, 560.0);
        assert_eq!(text_of(&rt, "card-missing-wide-label").as_deref(), Some("Picture not available"));
        let small = info(&rt, "card-missing-small");
        assert_eq!((small.rect[2], small.rect[3]), (200.0, 100.0), "the item's own size");
        let wide = info(&rt, "card-missing-wide");
        assert!(wide.rect[2] < 560.0 && wide.rect[2] > 400.0, "scaled to the card's width: {:?}", wide.rect);
        assert!((wide.rect[2] / wide.rect[3] - 2.0).abs() < 0.01, "keeping its shape");
        assert_eq!(info(&rt, "card-missing-wide-label").text_color, Some(t.faint()), "the quietest ink");
    }
    // A narrower card scales it further.
    let rt = mount_with(both()[0], &v, 400.0);
    assert!(info(&rt, "card-missing-wide").rect[2] < 400.0);
}

#[test]
fn studio_card_a_found_picture_draws_instead_of_the_placeholder() {
    let mut v = plain();
    v["blocks"] =
        json!([{ "id": "shots", "type": "figure", "figure": { "kind": "pictures", "items": [ { "image": "here", "width": 200, "height": 100 } ] } }]);
    v["actions"] = json!([]);
    let t = both()[0];
    let demo = Demo { t, card: card(&v), picks: Picks::new(), images: Images::new(), sent: vec![], closed: vec![], width: 560.0 };
    let mut demo = demo;
    demo.images.insert("here", rune::Pixels::from_rgba(1, 1, vec![255, 0, 0, 255]));
    let mut rt = Runtime::new(demo, view, (900.0, 4000.0), Env::new(t.dark(), 2.0));
    rt.frame(0.0);
    assert!(has(&rt, "card-pic-here") && !has(&rt, "card-missing-here"));
    assert_eq!(info(&rt, "card-pic-here").rect[2..], [200.0, 100.0]);
}

#[test]
fn studio_card_details_are_folded_until_opened_and_the_fact_strip_is_at_the_foot() {
    for t in both() {
        let mut rt = mount(t, &plain());
        assert!(has(&rt, "card-details-more-trigger"));
        assert!(!has(&rt, "card-details-more-body"), "folded by default");
        click(&mut rt, "card-details-more-trigger");
        assert!(rt.state.picks.is_open("more"));
        assert!(has(&rt, "card-details-more-body"));
        click(&mut rt, "card-details-more-trigger");
        assert!(!has(&rt, "card-details-more-body"));
        let (facts, foot) = (info(&rt, "card-facts"), info(&rt, "card-footer"));
        let last_block = info(&rt, "card-block-note");
        assert!(facts.rect[1] > last_block.rect[1] && facts.rect[1] < foot.rect[1], "the strip sits between the body and the actions");
        assert!(has(&rt, "card-facts-state-0"));
    }
}

#[test]
fn studio_card_header_has_chip_title_and_you_asked() {
    let rt = mount(both()[0], &plain());
    assert_eq!(inside(&rt, "card-chip", "label").text.as_deref(), Some("Decision"));
    assert_eq!(text_of(&rt, "card-title").as_deref(), Some("Two ways to fix the flaky login test"));
    assert_eq!(text_of(&rt, "card-asked-text").as_deref(), Some("Why does the login test fail on CI?"));
    let mut v = plain();
    v.as_object_mut().unwrap().remove("you_asked");
    let rt = mount(both()[0], &v);
    assert!(!has(&rt, "card-asked"));
}

#[test]
fn studio_card_without_images_every_picture_is_a_placeholder() {
    let _ = NoImages;
    let rt = mount(both()[0], &every());
    for img in ["login-before", "login-after", "login-new"] {
        assert!(has(&rt, &format!("card-missing-{img}")), "{img}");
    }
}

#[test]
fn studio_card_nothing_is_drawn_past_the_cards_sides() {
    for t in both() {
        let rt = mount(t, &every());
        let card = info(&rt, "card");
        assert_eq!(card.rect[2], super::WIDTH);
        let (left, right) = (card.rect[0], card.rect[0] + card.rect[2]);
        for e in rt.elements().iter().filter(|e| e.path.starts_with(&card.path) && !e.exiting) {
            let (l, r) = (e.rect[0], e.rect[0] + e.rect[2]);
            assert!(l >= left - 0.5 && r <= right + 0.5, "{:?} {:?} leaves the card [{left}, {right}]", e.key, e.rect);
        }
        // The blocks come in order, one under the other.
        let ys: Vec<f32> = rt.state.card.blocks.iter().map(|b| info(&rt, &format!("card-block-{}", b.id())).rect[1]).collect();
        assert!(ys.windows(2).all(|w| w[0] < w[1]), "{ys:?}");
    }
}
