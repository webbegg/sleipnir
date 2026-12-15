use super::*;
use rune::{Cx, Env, Ime, Key, KeyEvent, Mods, Runtime, col};
use sleipnir_ui::elements::testing::{both, click, info, inside};

struct Demo {
    t: Theme<'static>,
    edit: TextEdit,
    log: Vec<String>,
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    let pill = PromptPill::new("p", &s.edit)
        .placeholder("give your first mate a task")
        .on_edit(|s: &mut Demo| &mut s.edit)
        .on_submit(|s: &mut Demo, _: &mut Tx| s.log.push(format!("send {}", s.edit.text)));
    col().key("window").w_full().child(pill.build(s.t))
}

fn mount(t: Theme<'static>, text: &str) -> Runtime<Demo> {
    let mut rt = Runtime::new(Demo { t, edit: TextEdit::new(text), log: Vec::new() }, view, (480.0, 480.0), Env::new(t.dark(), 2.0));
    rt.frame(0.0);
    rt
}

fn press(rt: &mut Runtime<Demo>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(0.0);
}

fn focus(rt: &mut Runtime<Demo>) {
    click(rt, "p-text");
    assert!(inside(rt, "p-text", "input").focused, "the field holds focus");
}

fn lines(n: usize) -> String {
    (0..n).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n")
}

/// What each Enter does: `(text, modifiers, composing, sends, text after)`.
#[test]
fn studio_prompt_enter_rules() {
    let shift = Mods { shift: true, ..Mods::default() };
    let rows: [(&str, Mods, bool, bool, &str); 5] = [
        ("fix it", Mods::default(), false, true, "fix it"),
        ("fix it", shift, false, false, "fix it\n"),
        ("fix it", Mods::default(), true, false, ""),
        ("", Mods::default(), false, false, ""),
        ("  \n ", Mods::default(), false, false, "  \n "),
    ];
    for (text, mods, composing, sends, after) in rows {
        let mut rt = mount(both()[0], text);
        focus(&mut rt);
        press(&mut rt, Key::End, Mods::default());
        if composing {
            rt.ime(Ime::Preedit("か".into(), Some((0, 3)), Vec::new()));
            rt.frame(0.0);
        }
        press(&mut rt, Key::Enter, mods);
        let want: Vec<String> = if sends { vec![format!("send {text}")] } else { Vec::new() };
        assert_eq!(rt.state.log, want, "{text:?} shift={} composing={composing}", mods.shift);
        if !composing {
            assert_eq!(rt.state.edit.text, after, "{text:?} shift={}", mods.shift);
        }
    }
}

#[test]
fn studio_prompt_height_grows_with_lines_and_stops_at_eight() {
    for t in both() {
        let one = PromptPill::height(t, &TextEdit::new(""));
        assert_eq!(one, PromptPill::height(t, &TextEdit::new("one line")));
        let mut last = one;
        for n in 2..=MAX_LINES {
            let h = PromptPill::height(t, &TextEdit::new(lines(n)));
            assert!(h > last, "{n} lines are taller than {}: {h} vs {last}", n - 1);
            last = h;
        }
        for n in [9, 20, 400] {
            assert_eq!(PromptPill::height(t, &TextEdit::new(lines(n))), last, "{n} lines stop at eight");
        }
    }
}

#[test]
fn studio_prompt_draws_at_its_reported_height_as_a_pill_then_a_rounded_box() {
    for t in both() {
        for n in [1, 3, 8, 30] {
            let rt = mount(t, &lines(n));
            let pill = info(&rt, "p");
            let want = PromptPill::height(t, &TextEdit::new(lines(n)));
            assert!((pill.rect[3] - want).abs() < 0.5, "{n} lines: drawn {} vs reported {want}", pill.rect[3]);
        }
        let one = PromptPill::height(t, &TextEdit::new(""));
        assert_eq!(PromptPill::radius(t), one / 2.0, "a pill at one line, keeping that radius as it grows");
    }
}

#[test]
fn studio_prompt_field_is_named_message() {
    let rt = mount(both()[1], "");
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("\"Message\""), "{json}");
}
