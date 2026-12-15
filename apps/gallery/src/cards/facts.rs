//! Fact strip.
//!
//! One line of a card's states (checks, review, batch, override), each a dot and its words, sorted
//! failing, warning, running or waiting, then passed, with the reference at the far end in quiet
//! mono. The first strip is given its states out of order, to show the sort, and has a detail on
//! three of them (hover or Tab to one). The second is the same facts in a narrow column: whole
//! cells wrap, never inside a cell. The third is the least a strip is: one state, a bare
//! reference.

use rune::{Cx, El, col};
use sleipnir_cards::doc::{Care, FactKind, FactLevel, FactState, Facts, Reference};
use sleipnir_cards::facts::FactStrip;
use sleipnir_shell::App;
use sleipnir_ui::foundations::Theme;
use sleipnir_ui::palette::Pal;

use crate::page::{page, section};

/// How wide the first and third strips are, and the narrow one.
const COLUMN_W: f32 = 760.0;
const NARROW_W: f32 = 360.0;

fn state(kind: FactKind, level: FactLevel, words: &str, detail: Option<&str>) -> FactState {
    FactState { kind, state: level, words: words.to_owned(), detail: detail.map(str::to_owned) }
}

/// Five states, one of each level, given out of order, and a full reference.
fn all() -> Facts {
    Facts {
        states: vec![
            state(FactKind::Review, FactLevel::Passed, "Reviewed", None),
            state(FactKind::Checks, FactLevel::Running, "Checks running", Some("9 of 13 done, 1m 20s so far")),
            state(FactKind::Checks, FactLevel::Failing, "1 check failing", Some("12 passed, 1 failed (lint) in 3m 10s")),
            state(FactKind::Batch, FactLevel::Waiting, "Batch waiting", None),
            state(FactKind::Override, FactLevel::Warning, "Override on, 2 files", Some("The lint gate is skipped for this change")),
        ],
        reference: Some(Reference {
            project: "orcflow".to_owned(),
            pr_label: Some("#142".to_owned()),
            pr_url: Some("https://example.com/orcflow/pull/142".to_owned()),
            added: Some(316),
            removed: Some(13),
            care: Some(Care::Careful),
        }),
    }
}

/// One state and a reference of only a project.
fn short() -> Facts {
    Facts {
        states: vec![state(FactKind::Review, FactLevel::Passed, "Reviewed", None)],
        reference: Some(Reference { project: "orcflow".to_owned(), pr_label: None, pr_url: None, added: None, removed: None, care: None }),
    }
}

fn strip(t: Theme, key: &str, width: f32, facts: &Facts) -> El {
    col().key(format!("{key}-box")).w(width).child(FactStrip::new(key, facts).build(t))
}

pub fn page_view(_s: &App, p: &Pal, cx: &mut Cx<App>, _layer: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    page(
        t,
        "card-facts",
        "Fact strip",
        "A card's states and its reference, in one line.",
        vec![
            section(
                t,
                "section-all",
                "States sort failing first, passed last; hover or Tab to one for its detail",
                strip(t, "facts-all", COLUMN_W, &all()),
            ),
            section(t, "section-narrow", "Narrow: whole cells wrap, never inside a cell", strip(t, "facts-narrow", NARROW_W, &all())),
            section(t, "section-short", "Short: one state and a bare reference", strip(t, "facts-short", COLUMN_W, &short())),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Runtime;
    use sleipnir_shell::testing::{runtime_for, shown};
    use sleipnir_shell::views;

    const SETTLE: usize = 30;

    fn opened() -> Runtime<App> {
        let mut rt = runtime_for(App::new(&crate::DEF), true);
        rt.update(|s, _| views::open(s, "card-facts"));
        for _ in 0..SETTLE {
            rt.frame(1.0 / 60.0);
        }
        rt
    }

    fn of(rt: &Runtime<App>, key: &str) -> rune::ElementInfo {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {key}"))
    }

    #[test]
    fn gallery_cards_facts_shows_a_full_a_narrow_and_a_short_strip() {
        let rt = opened();
        for key in [
            "facts-all",
            "facts-all-ref",
            "facts-all-project",
            "facts-all-pr",
            "facts-all-lines",
            "facts-all-care",
            "facts-narrow",
            "facts-short",
            "facts-short-state-0",
            "facts-short-project",
        ] {
            assert!(shown(&rt, key), "{key} on the page");
        }
        for i in 0..5 {
            assert!(shown(&rt, &format!("facts-all-state-{i}")), "state {i}");
        }
        assert!(!shown(&rt, "facts-short-care") && !shown(&rt, "facts-short-lines"), "a bare reference has no lines or care");
    }

    #[test]
    fn gallery_cards_facts_the_first_strip_sorts_failing_first_and_passed_last() {
        let rt = opened();
        let words: Vec<_> = (0..5).map(|i| of(&rt, &format!("facts-all-state-{i}")).label.unwrap_or_default()).collect();
        assert_eq!(words, ["1 check failing", "Override on, 2 files", "Checks running", "Batch waiting", "Reviewed"]);
    }

    #[test]
    fn gallery_cards_facts_a_narrow_column_wraps_whole_cells() {
        let rt = opened();
        let wide = of(&rt, "facts-all-box").rect[3];
        let narrow = of(&rt, "facts-narrow-box").rect[3];
        assert!(narrow > wide, "narrow {narrow} wraps onto more lines than wide {wide}");
    }
}
