//! FactStrip: one line of a card's states (checks, review, batch, override) and, at its far
//! end, the reference the card is about.
//!
//! ```ignore
//! FactStrip::new("facts", &card.facts).build(t)
//! ```
//!
//! - **States**: each a [`StatusDot`] and its words, [`sorted`] failing, warning, running or
//!   waiting, passed (stable within a rank). The dot's ink is [`tone`]'s: failing danger,
//!   warning and running warning, waiting neutral, passed success. A failing or warning state's
//!   words are in the strongest ink ([`strong`]), the rest muted.
//! - **Reference**: in quiet mono, the project, the pull request's label (a [`Link`] only with a
//!   URL), the change's lines (`+316 −13`) and the care level only when it is not Default
//!   ([`reference_parts`]).
//! - **Wrap**: whole cells wrap onto a new line, never inside a cell; a value too long for its
//!   cell cuts with an ellipsis and keeps its full text as the cell's accessible description.
//! - **Detail**: a state's `detail` (counts, durations) shows only on hover or focus, as the
//!   cell's `El::help`; a cell with one is a Tab stop. The app gives Rune the library's tooltip
//!   look once per run of its root view: `cx.help_look(tooltip_style(t).help_look())`.
//!
//! Keyed `<key>`; states `<key>-state-<i>` (in sorted order) with `<key>-words-<i>`; the
//! reference `<key>-ref` with `<key>-project`, `<key>-pr`, `<key>-lines` and `<key>-care`.

use rune::{El, row};
use sleipnir_ui::elements::{Link, StatusDot};
use sleipnir_ui::foundations::{SPACE, TextRole, Theme, Tone};

use crate::doc::{Care, FactLevel, FactState, Facts, Reference};

/// The widest a state's cell gets before its words cut.
pub const CELL_MAX: f32 = 280.0;
/// Between a dot and its words.
const DOT_GAP: f32 = SPACE.xs;
/// Between cells, both ways.
const GAP: f32 = SPACE.md;

/// Where a state sorts: failing, warning, running or waiting, passed.
pub fn rank(level: FactLevel) -> u8 {
    match level {
        FactLevel::Failing => 0,
        FactLevel::Warning => 1,
        FactLevel::Running | FactLevel::Waiting => 2,
        FactLevel::Passed => 3,
    }
}

/// `states` in [`rank`] order, keeping the given order within a rank.
pub fn sorted(states: &[FactState]) -> Vec<&FactState> {
    let mut v: Vec<&FactState> = states.iter().collect();
    v.sort_by_key(|s| rank(s.state));
    v
}

/// A state's dot ink.
pub fn tone(level: FactLevel) -> Tone {
    match level {
        FactLevel::Failing => Tone::Danger,
        FactLevel::Warning | FactLevel::Running => Tone::Warning,
        FactLevel::Waiting => Tone::Neutral,
        FactLevel::Passed => Tone::Success,
    }
}

/// Whether a state's words take the strongest ink.
pub fn strong(level: FactLevel) -> bool {
    matches!(level, FactLevel::Failing | FactLevel::Warning)
}

/// The reference's parts as (part, words), in order: `project`, `pr`, `lines`, `care`; a part
/// the reference lacks is left out, and so is Default care.
pub fn reference_parts(r: &Reference) -> Vec<(&'static str, String)> {
    let mut parts = vec![("project", r.project.clone())];
    if let Some(label) = &r.pr_label {
        parts.push(("pr", label.clone()));
    }
    let lines = match (r.added, r.removed) {
        (Some(a), Some(d)) => Some(format!("+{a} \u{2212}{d}")),
        (Some(a), None) => Some(format!("+{a}")),
        (None, Some(d)) => Some(format!("\u{2212}{d}")),
        (None, None) => None,
    };
    if let Some(l) = lines {
        parts.push(("lines", l));
    }
    match r.care {
        Some(Care::Quick) => parts.push(("care", "quick".into())),
        Some(Care::Careful) => parts.push(("care", "careful".into())),
        Some(Care::Default) | None => {}
    }
    parts
}

/// `FactStrip::new("facts", &facts).build(t)`.
pub struct FactStrip<'a> {
    key: String,
    facts: &'a Facts,
}

impl<'a> FactStrip<'a> {
    pub fn new(key: impl Into<String>, facts: &'a Facts) -> Self {
        Self { key: key.into(), facts }
    }

    pub fn build(self, t: Theme) -> El {
        let Self { key, facts } = self;
        let mut strip = row().key(key.clone()).role("list").w_full().flex_wrap().gap(GAP).center_y();
        for (i, s) in sorted(&facts.states).into_iter().enumerate() {
            let words = t
                .typeset(TextRole::Description, s.words.clone())
                .key(format!("{key}-words-{i}"))
                .color(if strong(s.state) { t.text() } else { t.muted() })
                .truncate()
                .shrink()
                .a11y_hidden();
            let mut cell = row()
                .key(format!("{key}-state-{i}"))
                .role("listitem")
                .label(s.words.clone())
                .description(s.words.clone())
                .max_w(CELL_MAX)
                .gap(DOT_GAP)
                .center_y()
                .child(StatusDot::new(tone(s.state)).build(t))
                .child(words);
            if let Some(detail) = &s.detail {
                cell = cell.help(detail.clone()).focusable(true);
            }
            strip = strip.child(cell);
        }
        if let Some(r) = &facts.reference {
            strip = strip.child(reference(t, &key, r));
        }
        strip
    }
}

/// The reference, pushed to the strip's far end, in quiet mono.
fn reference(t: Theme, key: &str, r: &Reference) -> El {
    let parts = reference_parts(r);
    let whole = parts.iter().map(|(_, w)| w.as_str()).collect::<Vec<_>>().join(" · ");
    let mut e = row().key(format!("{key}-ref")).role("group").label(whole.clone()).description(whole).grow(1.0).justify_end().gap(DOT_GAP).center_y();
    for (part, words) in parts {
        let k = format!("{key}-{part}");
        e = e.child(match (part, &r.pr_url) {
            ("pr", Some(url)) => Link::new(words).href(url.clone()).muted().text(TextRole::Code).build(t).key(k),
            _ => t.typeset(TextRole::Code, words).key(k).color(t.faint()).truncate().shrink().a11y_hidden(),
        });
    }
    e
}

#[cfg(test)]
mod tests;
