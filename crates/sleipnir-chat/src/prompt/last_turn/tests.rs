use super::*;
use rune::{Cx, Env, Runtime, col};
use sleipnir_ui::elements::testing::{a11y, both, info};

const LONG: &str = "Rebase the payments branch onto main, rerun the flaky checkout tests until they pass twice, \
                    then open a pull request and ask the reviewer crewmate to look at the migration first";

fn body(t: Theme) -> TextStyle {
    t.font(TextRole::Body)
}

/// A cut: shorter than the text, a prefix of it ending at a word's end, then an ellipsis; it
/// fits `lines` at `width`, and one more word would not.
fn assert_whole_word_cut(t: Theme, text: &str, width: f32, max: usize) {
    let cut = cut_words(text, width, body(t), max);
    let kept = cut.strip_suffix(ELLIPSIS).unwrap_or_else(|| panic!("{width}: no ellipsis on {cut:?}"));
    assert!(kept.len() < text.len() && text.starts_with(kept), "{width}: {kept:?} is not a prefix");
    assert!(text[kept.len()..].starts_with(' '), "{width}: {kept:?} ends inside a word");
    assert!(!kept.ends_with(' '), "{width}: trailing space kept");
    assert!(lines(&cut, width, body(t)) <= max, "{width}: {cut:?} takes more than {max} lines");
    let next = text[kept.len() + 1..].split(' ').next().unwrap_or_default();
    let longer = format!("{kept} {next}{ELLIPSIS}");
    assert!(lines(&longer, width, body(t)) > max, "{width}: {longer:?} would still fit");
}

#[test]
fn studio_prompt_last_turn_cuts_at_whole_words() {
    for t in both() {
        for width in [180.0, 320.0] {
            assert_whole_word_cut(t, LONG, width, 1);
            assert_whole_word_cut(t, LONG, width, BUBBLE_LINES);
        }
        assert_eq!(cut_words("Done.", 320.0, body(t), 1), "Done.", "what fits is kept whole");
        assert_eq!(cut_words("", 320.0, body(t), 1), "");
    }
}

struct Demo {
    t: Theme<'static>,
    reply: Option<String>,
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    let mut turn = LastTurn::new("last", LONG).width(320.0);
    turn = match &s.reply {
        Some(r) => turn.reply(r.clone()),
        None => turn.working(),
    };
    col().key("window").w_full().child(turn.build(s.t))
}

fn mount(t: Theme<'static>, reply: Option<&str>) -> Runtime<Demo> {
    let mut rt = Runtime::new(Demo { t, reply: reply.map(str::to_owned) }, view, (480.0, 360.0), Env::new(t.dark(), 2.0));
    rt.frame(0.0);
    rt
}

#[test]
fn studio_prompt_last_turn_draws_the_bubble_and_one_reply_line() {
    for t in both() {
        let rt = mount(t, Some(LONG));
        let line = body(t).line_px();
        let reply = info(&rt, "last-reply");
        assert!(reply.rect[3] <= line + 0.5, "the reply is one line: {}", reply.rect[3]);
        let words = info(&rt, "last-text");
        assert!(words.rect[3] <= BUBBLE_LINES as f32 * line + 0.5, "the bubble shows at most three lines: {}", words.rect[3]);
        assert!(info(&rt, "last-bubble").rect[1] < reply.rect[1], "the reply sits under the bubble");
        let (bubble, turn) = (info(&rt, "last-bubble"), info(&rt, "last"));
        assert!(
            words.rect[0] + words.rect[2] <= bubble.rect[0] + bubble.rect[2] + 0.5,
            "the words stay inside the bubble: {:?} in {:?}",
            words.rect,
            bubble.rect
        );
        assert!(bubble.rect[0] + bubble.rect[2] <= turn.rect[0] + turn.rect[2] + 0.5, "the bubble stays inside the turn");
        assert!(words.rect[3] > line + 0.5, "the cut prompt wraps onto more than one line: {}", words.rect[3]);
    }
}

#[test]
fn studio_prompt_last_turn_names_the_whole_words() {
    let rt = mount(both()[0], Some("All checks pass."));
    let name = |k| a11y(&rt, k).and_then(|n| n.get("name").and_then(|v| v.as_str()).map(str::to_owned));
    assert_eq!(name("last-bubble").as_deref(), Some(format!("You: {LONG}").as_str()), "the cut is visual: the name holds every word");
    assert_eq!(name("last-reply").as_deref(), Some("All checks pass."));
    let rt = mount(both()[0], None);
    let name = a11y(&rt, "last-reply").and_then(|n| n.get("name").and_then(|v| v.as_str()).map(str::to_owned));
    assert_eq!(name.as_deref(), Some("Working"));
}
