use super::*;
use rune::{Cx, Env, Runtime, col, el};
use sleipnir_ui::elements::testing::{a11y, both, click, info, states};
use sleipnir_ui::foundations::TextRole;
use sleipnir_ui::foundations::motion::{ARRIVE_SCALE, ARRIVE_SHIFT, PAGE_SHIFT, STACK_SCALE};

// ---- the machine ----

fn of(ids: &[&str]) -> Stack {
    let mut s = Stack::new();
    for id in ids {
        s.arrive(*id);
    }
    s
}

/// (shown, position, unread count) of a stack.
fn look(s: &Stack) -> (Option<&str>, Option<(usize, usize)>, usize) {
    (s.shown(), s.position(), s.unread_count())
}

#[test]
fn studio_stack_machine_arrivals() {
    let mut s = Stack::new();
    assert_eq!(look(&s), (None, None, 0));
    assert!(s.is_empty());
    // An arrival on an empty stack is shown and read.
    assert!(s.arrive("a"));
    assert_eq!((look(&s), s.last_move()), ((Some("a"), Some((1, 1)), 0), Move::Arrive));
    // While reading, an arrival is appended, lands unread and the shown card stays.
    assert!(s.arrive("b") && s.arrive("c"));
    assert_eq!(look(&s), (Some("a"), Some((1, 3)), 2));
    assert_eq!(s.ids().collect::<Vec<_>>(), ["a", "b", "c"], "appended at the end");
    assert!(!s.is_unread("a") && s.is_unread("b") && s.is_unread("c"));
    assert_eq!(s.last_move(), Move::Arrive, "an arrival that changes nothing shown is not a move");
    // A card already in the stack does not arrive twice.
    assert!(!s.arrive("b"));
    assert_eq!((s.len(), s.unread_count()), (3, 2));
}

#[test]
fn studio_stack_machine_paging_clears_the_mark_of_the_card_shown() {
    let mut s = of(&["a", "b", "c"]);
    assert!(s.unread_after() && !s.unread_before());
    assert!(s.page_next());
    assert_eq!((look(&s), s.last_move()), ((Some("b"), Some((2, 3)), 1), Move::Next));
    assert!(s.unread_after(), "c is still unread");
    assert!(s.page_next());
    assert_eq!((look(&s), s.last_move()), ((Some("c"), Some((3, 3)), 0), Move::Next));
    assert!(!s.unread_after() && !s.unread_before());
    assert!(!s.page_next(), "nothing after the last");
    assert!(s.page_prev());
    assert_eq!((look(&s), s.last_move()), ((Some("b"), Some((2, 3)), 0), Move::Prev));
    assert!(s.page_prev());
    assert!(!s.page_prev(), "nothing before the first");
    assert_eq!((look(&s), s.last_move()), ((Some("a"), Some((1, 3)), 0), Move::Prev));
    assert!(!Stack::new().page_next() && !Stack::new().page_prev());
}

#[test]
fn studio_stack_machine_close_table() {
    // (cards, page_next this many times first, close, shown, position, unread)
    type Row = (&'static [&'static str], usize, &'static str, Option<&'static str>, Option<(usize, usize)>, usize);
    let table: [Row; 8] = [
        // The shown card closes: the next is shown (and read), the stack keeps the rest.
        (&["a", "b", "c"], 0, "a", Some("b"), Some((1, 2)), 1),
        (&["a", "b", "c"], 1, "b", Some("c"), Some((2, 2)), 0),
        // The shown card is last: the previous one is shown.
        (&["a", "b", "c"], 2, "c", Some("b"), Some((2, 2)), 0),
        // A card that is not shown: the shown one stays, whichever side the closed one is on.
        (&["a", "b", "c"], 1, "a", Some("b"), Some((1, 2)), 1),
        (&["a", "b", "c"], 1, "c", Some("b"), Some((2, 2)), 0),
        (&["a", "b", "c"], 0, "c", Some("a"), Some((1, 2)), 1),
        // The only card: the stack empties.
        (&["a"], 0, "a", None, None, 0),
        // A card that is not there: nothing changes.
        (&["a", "b"], 0, "z", Some("a"), Some((1, 2)), 1),
    ];
    for (ids, pages, close, shown, position, unread) in table {
        let mut s = of(ids);
        for _ in 0..pages {
            s.page_next();
        }
        let changed = s.close(close);
        assert_eq!(changed, ids.contains(&close), "close {close} of {ids:?}");
        assert_eq!(look(&s), (shown, position, unread), "close {close} of {ids:?} after {pages} pages");
    }
    let mut s = of(&["a", "b"]);
    s.close("a");
    assert_eq!(s.last_move(), Move::Drop);
    assert!(!s.is_empty() && s.close("b") && s.is_empty());
}

#[test]
fn studio_stack_machine_a_card_arriving_after_it_emptied_is_shown_and_read() {
    let mut s = of(&["a"]);
    s.close("a");
    assert!(s.arrive("b"));
    assert_eq!((look(&s), s.last_move()), ((Some("b"), Some((1, 1)), 0), Move::Arrive));
}

#[test]
fn studio_stack_machine_peeks_are_the_next_two() {
    let mut s = of(&["a", "b", "c", "d", "e"]);
    assert_eq!(s.peeks().collect::<Vec<_>>(), ["b", "c"]);
    s.page_next();
    s.page_next();
    s.page_next();
    assert_eq!(s.peeks().collect::<Vec<_>>(), ["e"]);
    s.page_next();
    assert_eq!(s.peeks().count(), 0);
    assert_eq!(Stack::new().peeks().count(), 0);
}

#[test]
fn studio_stack_machine_unread_never_sits_behind_the_shown_card() {
    // Cards arrive at the end and showing one clears its mark, so only the way on can be unread.
    let mut s = of(&["a", "b", "c"]);
    for _ in 0..3 {
        assert!(!s.unread_before());
        s.page_next();
    }
    s.arrive("d");
    s.close("b");
    assert_eq!((s.shown(), s.unread_count()), (Some("c"), 1), "c is shown, d is unread");
    assert!(!s.unread_before() && s.unread_after());
    s.close("c");
    assert_eq!((s.shown(), s.unread_count()), (Some("d"), 0), "the card that becomes shown is read");
}

#[test]
fn studio_stack_keys_cover_what_a_mac_sends() {
    assert_eq!(PAGE_PREV_KEYS, "mod+shift+[, mod+{");
    assert_eq!(PAGE_NEXT_KEYS, "mod+shift+], mod+}");
}

// ---- the built tree ----

const WIDTH: f32 = 400.0;
const CARD_H: f32 = 120.0;

struct Demo {
    t: Theme<'static>,
    stack: Stack,
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    let stack = CardStack::<Demo>::new("stack", &s.stack)
        .width(WIDTH)
        .card(|id| el().key(format!("card-{id}")).size(WIDTH, CARD_H).fill(s.t.k.c.layer_01).label(id.to_owned()))
        .on_page_prev(|s: &mut Demo, _| {
            s.stack.page_prev();
        })
        .on_page_next(|s: &mut Demo, _| {
            s.stack.page_next();
        })
        .build(s.t);
    col().key("window").w_full().items_center().child(stack)
}

fn mount(t: Theme<'static>, ids: &[&str], reduced: bool) -> Runtime<Demo> {
    let mut rt = Runtime::new(Demo { t, stack: of(ids) }, view, (480.0, 360.0), Env::new(t.dark(), 2.0));
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    rt
}

fn present<S>(rt: &Runtime<S>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn text<S>(rt: &Runtime<S>, key: &str) -> String {
    info(rt, key).text.unwrap_or_default()
}

#[test]
fn studio_stack_pager_reads_n_of_m_in_mono_and_follows_paging() {
    for t in both() {
        let mut rt = mount(t, &["a", "b", "c"], true);
        assert_eq!(text(&rt, "stack-count"), "1 / 3");
        assert_eq!(info(&rt, "stack-count").text_style.map(|s| s.size), Some(t.font(TextRole::Code).size), "in mono");
        assert!(present(&rt, "card-a") && !present(&rt, "card-b"), "only the shown card is drawn");
        click(&mut rt, "stack-next");
        assert_eq!(text(&rt, "stack-count"), "2 / 3");
        click(&mut rt, "stack-next");
        assert_eq!(text(&rt, "stack-count"), "3 / 3");
        click(&mut rt, "stack-prev");
        assert_eq!((text(&rt, "stack-count"), rt.state.stack.shown()), ("2 / 3".to_owned(), Some("b")));
    }
}

#[test]
fn studio_stack_arrows_are_named_and_disabled_at_the_ends() {
    let mut rt = mount(both()[1], &["a", "b"], true);
    assert_eq!(info(&rt, "stack-prev").label.as_deref(), Some("Previous card"));
    assert_eq!(info(&rt, "stack-next").label.as_deref(), Some("Next card"));
    assert!(states(&rt, "stack-prev").contains("disabled"), "no card before the first");
    assert!(!states(&rt, "stack-next").contains("disabled"));
    click(&mut rt, "stack-next");
    assert!(!states(&rt, "stack-prev").contains("disabled"));
    assert!(states(&rt, "stack-next").contains("disabled"), "no card after the last");
    let one = mount(both()[0], &["a"], true);
    assert!(states(&one, "stack-prev").contains("disabled") && states(&one, "stack-next").contains("disabled"));
}

#[test]
fn studio_stack_the_arrow_toward_an_unread_card_carries_an_accent_dot() {
    for t in both() {
        let mut rt = mount(t, &["a", "b", "c"], true);
        assert!(present(&rt, "stack-next-dot") && !present(&rt, "stack-prev-dot"));
        assert_eq!(info(&rt, "stack-next-dot").fill, t.accent(), "in the accent");
        let hint = a11y(&rt, "stack-next").and_then(|n| n.get("description").and_then(|d| d.as_str()).map(str::to_owned));
        assert_eq!(hint.as_deref(), Some("An unread card is this way"), "colour is not the only signal");
        click(&mut rt, "stack-next");
        assert!(present(&rt, "stack-next-dot"), "c is still unread");
        click(&mut rt, "stack-next");
        assert!(!present(&rt, "stack-next-dot") && !present(&rt, "stack-prev-dot"), "nothing unread is left");
        assert!(a11y(&rt, "stack-next").and_then(|n| n.get("description").cloned()).is_none());
    }
}

#[test]
fn studio_stack_one_badge_counts_the_unread_until_they_are_paged_to() {
    let mut rt = mount(both()[0], &["a", "b", "c"], true);
    assert_eq!(info(&rt, "stack-new").label.as_deref(), Some("2 new"));
    click(&mut rt, "stack-next");
    assert_eq!(info(&rt, "stack-new").label.as_deref(), Some("1 new"));
    click(&mut rt, "stack-next");
    assert!(!present(&rt, "stack-new"), "paged to them all");
    rt.update(|s, _| {
        s.stack.arrive("d");
    });
    rt.frame(0.0);
    assert_eq!(info(&rt, "stack-new").label.as_deref(), Some("1 new"));
    assert_eq!(rt.elements().iter().filter(|e| e.key.as_deref() == Some("stack-new")).count(), 1, "one badge");
    assert!(!present(&mount(both()[0], &["a"], true), "stack-new"));
}

#[test]
fn studio_stack_shows_at_most_two_peeks_behind_the_card() {
    for (ids, peeks) in [(&["a"][..], 0), (&["a", "b"], 1), (&["a", "b", "c"], 2), (&["a", "b", "c", "d", "e"], 2)] {
        let rt = mount(both()[1], ids, true);
        let got: Vec<usize> = (1..=4).filter(|i| present(&rt, &format!("stack-peek-{i}"))).collect();
        assert_eq!(got, (1..=peeks).collect::<Vec<_>>(), "{} cards", ids.len());
    }
    let rt = mount(both()[1], &["a", "b", "c"], true);
    let (card, near, far) = (info(&rt, "card-a"), info(&rt, "stack-peek-1"), info(&rt, "stack-peek-2"));
    assert!(near.scale < 1.0 && far.scale < near.scale, "each peek is a step smaller");
    assert!(near.rect[1] + near.rect[3] > card.rect[1] + card.rect[3], "and shows below the card");
    assert!(far.rect[1] + far.rect[3] > near.rect[1] + near.rect[3]);
    // The far peek paints first, so the near one sits over it and both edges show.
    let order = |k: &str| rt.elements().iter().position(|e| e.key.as_deref() == Some(k)).unwrap_or(usize::MAX);
    assert!(order("stack-peek-2") < order("stack-peek-1"), "the far peek is behind the near one");
    assert!(order("stack-peek-1") < order("card-a"), "and the card in front of both");
}

#[test]
fn studio_stack_an_empty_stack_draws_no_pager() {
    let rt = mount(both()[0], &[], true);
    assert!(present(&rt, "stack") && !present(&rt, "stack-count") && !present(&rt, "stack-prev") && !present(&rt, "stack-new"));
}

#[test]
fn studio_stack_events_change_state_before_any_frame() {
    let mut rt = mount(both()[0], &["a", "b"], false);
    click(&mut rt, "stack-next");
    assert_eq!(rt.state.stack.shown(), Some("b"), "state is final the moment the event is handled");
    rt.update(|s, _| {
        s.stack.close("b");
    });
    assert_eq!(rt.state.stack.shown(), Some("a"));
}

// ---- motion ----

/// The shown card's (x, y, opacity, scale) right after an event and a first frame.
fn first_frame(rt: &mut Runtime<Demo>, key: &str) -> (f32, f32, f32, f32) {
    rt.frame(1.0 / 60.0);
    let e = info(rt, key);
    (e.rect[0], e.rect[1], e.opacity, e.scale)
}

/// Where a card rests: (x, y).
fn rest(rt: &mut Runtime<Demo>, key: &str) -> (f32, f32) {
    for _ in 0..120 {
        rt.frame(1.0 / 60.0);
    }
    let e = info(rt, key);
    (e.rect[0], e.rect[1])
}

#[test]
fn studio_stack_paging_slides_the_next_card_in_from_the_arrows_side() {
    let mut rt = mount(both()[0], &["a", "b", "c"], false);
    click(&mut rt, "stack-next");
    click(&mut rt, "stack-next");
    click(&mut rt, "stack-prev");
    let (x, y, opacity, scale) = first_frame(&mut rt, "card-b");
    let (rx, ry) = rest(&mut rt, "card-b");
    assert!(x < rx && x > rx - PAGE_SHIFT - 0.5, "paged back: in from the left by at most {PAGE_SHIFT}: {x} to {rx}");
    assert_eq!(y, ry);
    assert!(opacity < 1.0 && scale == 1.0, "it fades in without scaling: {opacity} {scale}");
    click(&mut rt, "stack-next");
    let (x, ..) = first_frame(&mut rt, "card-c");
    let (rx, _) = rest(&mut rt, "card-c");
    assert!(x > rx && x < rx + PAGE_SHIFT + 0.5, "paged on: in from the right: {x} to {rx}");
}

#[test]
fn studio_stack_a_closed_card_drops_and_the_next_rises_from_a_smaller_scale() {
    let mut rt = mount(both()[0], &["a", "b"], false);
    let (_, ry) = (0.0, info(&rt, "card-a").rect[1]);
    rt.update(|s, _| {
        s.stack.close("a");
    });
    rt.frame(1.0 / 60.0);
    let gone = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("card-a")).expect("it is still drawn while it leaves");
    assert!(gone.exiting && gone.rect[1] >= ry && gone.opacity < 1.0, "dropping and fading: {:?}", (gone.rect[1], ry, gone.opacity));
    let (_, y, opacity, scale) = first_frame(&mut rt, "card-b");
    assert!(y > ry - 0.5 && opacity < 1.0, "the next rises from below, fading in: {y} {opacity}");
    assert!((STACK_SCALE - 1e-3..1.0).contains(&scale), "from STACK_SCALE: {scale}");
    rest(&mut rt, "card-b");
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("card-a")), "the closed card is gone");
}

#[test]
fn studio_stack_a_card_on_an_empty_stage_fades_in_rising() {
    let mut rt = mount(both()[0], &[], false);
    rt.update(|s, _| {
        s.stack.arrive("a");
    });
    let (_, y, opacity, scale) = first_frame(&mut rt, "card-a");
    let (_, ry) = rest(&mut rt, "card-a");
    assert!(y > ry && y <= ry + ARRIVE_SHIFT + 0.5, "rising from below by at most {ARRIVE_SHIFT}: {y} to {ry}");
    assert!(opacity < 1.0 && (ARRIVE_SCALE - 1e-3..1.0).contains(&scale), "{opacity} {scale}");
}

type Event = fn(&mut Stack);

/// Frames until the tree is at rest after `event`, with every card's position, opacity and scale
/// final and no card left leaving.
fn frames_to_rest(ids: &[&str], at: usize, event: Event, shown: &str, reduced: bool) -> usize {
    let mut rt = mount(both()[0], ids, reduced);
    for _ in 0..at {
        rt.state.stack.page_next();
    }
    rt.frame(0.0);
    rt.update(move |s, _| event(&mut s.stack));
    let n = (0..120).position(|_| !rt.frame(1.0 / 60.0)).expect("it comes to rest");
    let card = info(&rt, &format!("card-{shown}"));
    assert_eq!((card.opacity, card.scale), (1.0, 1.0), "opacity and scale are final");
    assert_eq!([card.rect[0], card.rect[2]], [(480.0 - WIDTH) / 2.0, WIDTH], "and so is the position");
    assert!(rt.elements().iter().all(|e| !e.exiting), "nothing is left leaving");
    n
}

#[test]
fn studio_stack_comes_to_rest_within_15_frames_under_reduce_motion() {
    let events: [(&str, &[&str], usize, Event, &str); 4] = [
        (
            "page next",
            &["a", "b", "c"],
            0,
            |s| {
                s.page_next();
            },
            "b",
        ),
        (
            "page prev",
            &["a", "b", "c"],
            1,
            |s| {
                s.page_prev();
            },
            "a",
        ),
        (
            "close the shown card",
            &["a", "b", "c"],
            0,
            |s| {
                s.close("a");
            },
            "b",
        ),
        (
            "arrive on an empty stack",
            &[],
            0,
            |s| {
                s.arrive("a");
            },
            "a",
        ),
    ];
    for (name, ids, at, event, shown) in events {
        let moving = frames_to_rest(ids, at, event, shown, false);
        let reduced = frames_to_rest(ids, at, event, shown, true);
        assert!(moving >= 3, "{name}: it plays: {moving} frames");
        assert!(reduced < moving, "{name}: quicker under Reduce Motion: {reduced} against {moving}");
        assert!(reduced <= 15, "{name}: at rest within 15 frames, took {reduced}");
    }
}
