use super::*;
use crate::doc::{Care, FactKind, FactLevel, FactState, Facts, Reference};
use rune::{Cx, Env, Runtime, col};
use sleipnir_ui::elements::testing::{a11y, both, info};

fn state(kind: FactKind, level: FactLevel, words: &str) -> FactState {
    FactState { kind, state: level, words: words.into(), detail: None }
}

fn reference(care: Option<Care>, url: Option<&str>) -> Reference {
    Reference { project: "payments".into(), pr_label: Some("#482".into()), pr_url: url.map(str::to_owned), added: Some(316), removed: Some(13), care }
}

#[test]
fn studio_facts_sort_and_tones() {
    use FactLevel::*;
    // (given order, sorted order): failing, warning, running or waiting (kept in their order), passed.
    let table: [(&[FactLevel], &[FactLevel]); 4] = [
        (&[Passed, Failing], &[Failing, Passed]),
        (&[Waiting, Running, Warning], &[Warning, Waiting, Running]),
        (&[Passed, Running, Failing, Warning], &[Failing, Warning, Running, Passed]),
        (&[Passed, Passed], &[Passed, Passed]),
    ];
    for (given, want) in table {
        let states: Vec<FactState> = given.iter().map(|l| state(FactKind::Checks, *l, "x")).collect();
        let got: Vec<FactLevel> = sorted(&states).iter().map(|s| s.state).collect();
        assert_eq!(got, want, "{given:?}");
    }
    let tones = [(Failing, Tone::Danger), (Warning, Tone::Warning), (Running, Tone::Warning), (Waiting, Tone::Neutral), (Passed, Tone::Success)];
    for (level, want) in tones {
        assert_eq!(tone(level), want, "{level:?}");
    }
    assert!(strong(Failing) && strong(Warning) && !strong(Running) && !strong(Waiting) && !strong(Passed));
}

#[test]
fn studio_facts_reference_parts_hide_default_care() {
    let parts = |r: &Reference| reference_parts(r).into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>();
    assert_eq!(parts(&reference(None, None)), ["project=payments", "pr=#482", "lines=+316 \u{2212}13"]);
    assert_eq!(parts(&reference(Some(Care::Default), None)), ["project=payments", "pr=#482", "lines=+316 \u{2212}13"], "Default care is not shown");
    assert_eq!(parts(&reference(Some(Care::Careful), None)), ["project=payments", "pr=#482", "lines=+316 \u{2212}13", "care=careful"]);
    let bare = Reference { project: "web".into(), pr_label: None, pr_url: None, added: Some(4), removed: None, care: Some(Care::Quick) };
    assert_eq!(parts(&bare), ["project=web", "lines=+4", "care=quick"]);
}

struct Demo {
    t: Theme<'static>,
    facts: Facts,
}

fn view(s: &Demo, _: &mut Cx<Demo>) -> El {
    col().key("window").w(360.0).child(FactStrip::new("facts", &s.facts).build(s.t))
}

fn mount(t: Theme<'static>, facts: Facts) -> Runtime<Demo> {
    let mut rt = Runtime::new(Demo { t, facts }, view, (480.0, 360.0), Env::new(t.dark(), 2.0));
    rt.frame(0.0);
    rt
}

const LONG: &str = "Checks failing on checkout-flow, payment-intent-retry and the webhook signature suite";

fn demo_facts(url: Option<&str>) -> Facts {
    let mut checks = state(FactKind::Checks, FactLevel::Failing, LONG);
    checks.detail = Some("3 of 41 failed · 2m 14s".into());
    Facts { states: vec![state(FactKind::Review, FactLevel::Passed, "Approved"), checks], reference: Some(reference(Some(Care::Default), url)) }
}

#[test]
fn studio_facts_cells_cut_keep_words_and_carry_detail_as_help() {
    for t in both() {
        let rt = mount(t, demo_facts(None));
        // Sorted: the failing checks first.
        let first = info(&rt, "facts-state-0");
        assert_eq!(first.label.as_deref(), Some(LONG));
        assert_eq!(first.help.as_deref(), Some("3 of 41 failed · 2m 14s"));
        assert!(first.focusable, "a cell with a detail is a Tab stop");
        let desc = a11y(&rt, "facts-state-0").and_then(|n| n.get("description").and_then(|d| d.as_str()).map(str::to_owned));
        assert_eq!(desc.as_deref(), Some(LONG), "the cut value keeps its full text");
        assert!(info(&rt, "facts-words-0").rect[2] < 360.0, "the long words are cut, not wider than the strip");
        let second = info(&rt, "facts-state-1");
        assert_eq!((second.label.as_deref(), second.help.as_deref(), second.focusable), (Some("Approved"), None, false));
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("facts-care")), "Default care draws nothing");
        assert!(info(&rt, "facts-lines").rect[2] > 0.0);
    }
}

#[test]
fn studio_facts_pr_label_is_a_link_only_with_a_url() {
    let rt = mount(both()[0], demo_facts(Some("https://github.com/o/r/pull/482")));
    let pr = a11y(&rt, "facts-pr").expect("the pr label");
    assert_eq!(pr.get("role").and_then(|r| r.as_str()), Some("link"));
    let rt = mount(both()[0], demo_facts(None));
    let pr = a11y(&rt, "facts-pr");
    assert_ne!(pr.as_ref().and_then(|p| p.get("role")).and_then(|r| r.as_str()), Some("link"));
}
