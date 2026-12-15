//! A snapshot row as the grid draws it, and the cache that keeps a row shaped while it is
//! unchanged.
//!
//! [`plan`] turns a [`Row`] and a [`TermLook`] into a [`Plan`]: plain data (the narrow cells'
//! text, its coloured spans, the fills under it, the cells pinned to their column and the
//! strokes over it) that a test can read. [`Plan::build`] makes the `rune::GridRow` from it.
//!
//! Narrow ASCII and Latin cells share one shaped line, so the face's own advances place them;
//! a wide character, an emoji, another script or a glyph with combining marks sits on its own
//! at its column, so a fallback font's advance cannot move the columns after it.

use std::rc::Rc;
use std::sync::Arc;

use rune::{Color, GridRow, LineCap, Shape, Span, TextStyle};

use crate::look::{LookKey, TermLook};
use crate::select::Selection;
use crate::snapshot::{Cell, CellFlags, CellWidth, Row, Snapshot};

/// A glyph the shaped line draws on its column: ASCII, and Latin to U+024F.
fn on_the_line(cell: &Cell) -> bool {
    cell.zerowidth.is_empty() && (cell.ch.is_ascii_graphic() || cell.ch == ' ' || ('\u{00A0}'..='\u{024F}').contains(&cell.ch))
}

/// A glyph drawn on its own, at its column.
#[derive(Clone, Debug, PartialEq)]
pub struct Pinned {
    pub col: u16,
    pub width: u16,
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub ink: Color,
}

/// A run of the shaped line in one ink.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// Byte range in [`Plan::text`].
    pub start: usize,
    pub end: usize,
    pub ink: Color,
    pub bold: bool,
    pub italic: bool,
}

/// A row, ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The narrow cells' text, one character a column (a space under a pinned or spacer cell),
    /// without trailing spaces.
    pub text: String,
    pub runs: Vec<Run>,
    /// Backgrounds as columns `start..end`.
    pub fills: Vec<(u16, u16, Color)>,
    pub pinned: Vec<Pinned>,
    /// Underlines and strikethroughs as columns `start..end` of one ink.
    pub underlines: Vec<(u16, u16, Color)>,
    pub strikes: Vec<(u16, u16, Color)>,
    /// The line runs on into the next row.
    pub wrapped: bool,
}

/// Extends the last run of `list` when it ends at `start` in the same ink, else pushes one.
fn extend<T: PartialEq + Copy>(list: &mut Vec<(u16, u16, T)>, start: u16, end: u16, ink: T) {
    match list.last_mut() {
        Some(last) if last.1 == start && last.2 == ink => last.1 = end,
        _ => list.push((start, end, ink)),
    }
}

/// Row `row` as it is drawn in `look`.
pub fn plan(row: &Row, look: &TermLook) -> Plan {
    let mut plan = Plan { wrapped: row.wrapped, ..Plan::default() };
    for (i, cell) in row.cells.iter().enumerate() {
        let col = i as u16;
        if cell.width == CellWidth::WideSpacer {
            plan.text.push(' ');
            continue;
        }
        let width: u16 = if cell.width == CellWidth::WideLead { 2 } else { 1 };
        let (mut ink, mut fill) = (look.ink(cell.fg), look.fill(cell.bg));
        if cell.flags.contains(CellFlags::INVERSE) {
            (ink, fill) = (fill.unwrap_or(look.ground), Some(ink));
        }
        if cell.flags.contains(CellFlags::DIM) {
            ink.a *= 0.6;
        }
        if let Some(fill) = fill {
            extend(&mut plan.fills, col, col + width, fill);
        }
        if cell.flags.contains(CellFlags::UNDERLINE) {
            extend(&mut plan.underlines, col, col + width, ink);
        }
        if cell.flags.contains(CellFlags::STRIKEOUT) {
            extend(&mut plan.strikes, col, col + width, ink);
        }
        let shown = cell.ch != ' ' && !cell.flags.contains(CellFlags::HIDDEN);
        let (bold, italic) = (cell.flags.contains(CellFlags::BOLD), cell.flags.contains(CellFlags::ITALIC));
        if shown && (width == 2 || !on_the_line(cell)) {
            let mut text = String::new();
            cell.push_text(&mut text);
            plan.text.push(' ');
            plan.pinned.push(Pinned { col, width, text, bold, italic, ink });
            continue;
        }
        let start = plan.text.len();
        plan.text.push(if shown { cell.ch } else { ' ' });
        if !shown {
            continue;
        }
        let end = plan.text.len();
        match plan.runs.last_mut() {
            Some(last) if last.end == start && last.ink == ink && last.bold == bold && last.italic == italic => last.end = end,
            _ => plan.runs.push(Run { start, end, ink, bold, italic }),
        }
    }
    let kept = plan.text.trim_end_matches(' ').len();
    plan.text.truncate(kept);
    plan.runs.retain_mut(|run| {
        run.end = run.end.min(kept);
        run.end > run.start
    });
    plan
}

impl Plan {
    /// The `GridRow` for this plan in `look`, with `selected` columns `start..end` washed.
    pub fn build(&self, look: &TermLook, selected: Option<(u16, u16)>) -> GridRow {
        let recolour = self.recolour(look, selected);
        let spans = self.spans(recolour);
        let mut row = GridRow::new(self.text.clone(), spans, look.style).wraps(self.wrapped);
        for &(start, end, color) in &self.fills {
            row = row.fill(start, end, color);
        }
        if let Some((start, end)) = selected {
            row = row.fill(start, end, look.selection);
        }
        for cell in &self.pinned {
            let mut style: TextStyle = look.style;
            if cell.bold {
                style.weight = 700.0;
            }
            style.italic = cell.italic;
            let ink = match recolour {
                Some(r) if cell.col < r.end_col && cell.col + cell.width > r.start_col => r.ink,
                _ => cell.ink,
            };
            row = row.cell(cell.col, cell.width, cell.text.clone(), style, ink);
        }
        let mut shape = Shape::new();
        for &(start, end, ink) in &self.underlines {
            let y = look.cell_h - 2.0;
            shape = shape.line([f32::from(start) * look.cell_w, y], [f32::from(end) * look.cell_w, y], 1.0, LineCap::Butt, ink);
        }
        for &(start, end, ink) in &self.strikes {
            let y = (look.cell_h * 0.52).round();
            shape = shape.line([f32::from(start) * look.cell_w, y], [f32::from(end) * look.cell_w, y], 1.0, LineCap::Butt, ink);
        }
        row.shape(shape)
    }

    /// What a palette's selection text recolours: the selected columns, and as bytes of
    /// [`Plan::text`] (one character a column, so counted by characters).
    fn recolour(&self, look: &TermLook, selected: Option<(u16, u16)>) -> Option<Recolour> {
        selected.zip(look.selection_text).map(|((start_col, end_col), ink)| {
            let byte = |col: u16| self.text.char_indices().nth(usize::from(col)).map_or(self.text.len(), |(b, _)| b);
            Recolour { start: byte(start_col), end: byte(end_col), start_col, end_col, ink }
        })
    }

    /// The shaped line's spans: each run in its ink, the part a selection covers in its text
    /// colour when the palette has one.
    pub(crate) fn spans(&self, recolour: Option<Recolour>) -> Vec<Span> {
        let mut spans = Vec::with_capacity(self.runs.len());
        for run in &self.runs {
            let mut push = |start: usize, end: usize, ink: Color| {
                if end > start {
                    let mut span = Span::new(start, end).color(ink);
                    span.weight = run.bold.then_some(700.0);
                    span.italic = run.italic;
                    spans.push(span);
                }
            };
            match recolour {
                Some(r) if r.start < run.end && r.end > run.start => {
                    let (a, b) = (r.start.max(run.start), r.end.min(run.end));
                    push(run.start, a, run.ink);
                    push(a, b, r.ink);
                    push(b, run.end, run.ink);
                }
                _ => push(run.start, run.end, run.ink),
            }
        }
        spans
    }
}

/// A selection's text colour over a row: bytes `start..end` of its text, columns
/// `start_col..end_col`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Recolour {
    start: usize,
    end: usize,
    start_col: u16,
    end_col: u16,
    ink: Color,
}

/// One row as it was last built: what it was built from, and the result.
struct Entry {
    row: Arc<Row>,
    selected: Option<(u16, u16)>,
    built: Rc<GridRow>,
}

/// The grid rows of the last frame, by place on the screen: a row whose cells, selection and
/// look are as they were is handed back as it was, so it keeps its shaped layout.
#[derive(Default)]
pub struct RowCache {
    look: Option<LookKey>,
    entries: Vec<Entry>,
}

impl RowCache {
    /// The grid rows for `snap` in `look`, with `selection` washed.
    pub fn rows(&mut self, snap: &Snapshot, look: &TermLook, selection: Option<&Selection>) -> Vec<Rc<GridRow>> {
        if self.look != Some(look.key()) {
            self.look = Some(look.key());
            self.entries.clear();
        }
        let mut out = Vec::with_capacity(snap.lines.len());
        let mut kept = Vec::with_capacity(snap.lines.len());
        for (r, row) in snap.lines.iter().enumerate() {
            let selected = selection.and_then(|s| s.span(snap.line_of(r), row));
            let built = match self.entries.get(r) {
                Some(old) if Arc::ptr_eq(&old.row, row) && old.selected == selected => old.built.clone(),
                _ => Rc::new(plan(row, look).build(look, selected)),
            };
            kept.push(Entry { row: row.clone(), selected, built: built.clone() });
            out.push(built);
        }
        self.entries = kept;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::rgb;
    use crate::{Pos, Terminal};
    use sleipnir_ui::elements::testing::both;

    /// The plan of row `row` of `bytes` drawn on a screen of 40 by 4.
    fn planned(bytes: &str, row: usize, look: &TermLook) -> Plan {
        plan(&Terminal::canned(bytes.as_bytes(), 40, 4).snapshot().lines[row], look)
    }

    #[test]
    fn terminal_cells_colour_weight_and_decoration_reach_the_plan() {
        for t in both() {
            let look = TermLook::new(t);
            let p = planned(
                "\x1b[31mred\x1b[0m \x1b[1mbold\x1b[0m \x1b[3mit\x1b[0m \x1b[44mbg\x1b[0m \x1b[4mul\x1b[0m \x1b[9mst\x1b[0m \x1b[2mdim\x1b[0m",
                0,
                &look,
            );
            assert_eq!(p.text, "red bold it bg ul st dim");
            assert_eq!(p.runs[0], Run { start: 0, end: 3, ink: look.base(1), bold: false, italic: false }, "red is the theme's red");
            let bold = p.runs.iter().find(|r| r.bold).unwrap();
            assert_eq!(&p.text[bold.start..bold.end], "bold");
            assert_eq!(bold.ink, look.fg, "in the default ink");
            let it = p.runs.iter().find(|r| r.italic).unwrap();
            assert_eq!(&p.text[it.start..it.end], "it");
            assert_eq!(p.fills, vec![(12, 14, look.base(4))], "a background fills its columns");
            assert_eq!(p.underlines, vec![(15, 17, look.fg)]);
            assert_eq!(p.strikes, vec![(18, 20, look.fg)]);
            let dim = p.runs.iter().find(|r| &p.text[r.start..r.end] == "dim").unwrap();
            assert!(dim.ink.a < 1.0, "dim ink is fainter");
            assert!(p.runs.windows(2).all(|w| w[0].end <= w[1].start), "runs in order, apart");
        }
    }

    #[test]
    fn terminal_cells_inverse_swaps_the_two_and_256_and_truecolor_are_taken_as_given() {
        let look = TermLook::new(both()[1]);
        let p = planned("\x1b[7mgo\x1b[0m \x1b[31;7mhi\x1b[0m \x1b[38;5;196mA\x1b[38;2;10;20;30mB\x1b[48;2;1;2;3mC", 0, &look);
        assert_eq!(p.fills[0], (0, 2, look.fg), "inverse: the ink is the ground, the cell is filled in the ink");
        assert_eq!(p.runs[0].ink, look.ground);
        assert_eq!(p.fills[1], (3, 5, look.base(1)), "coloured inverse fills with the colour");
        let inks: Vec<_> = p.runs.iter().map(|r| r.ink).collect();
        assert!(inks.contains(&rgb(255, 0, 0)), "256-colour 196");
        assert!(inks.contains(&rgb(10, 20, 30)), "24-bit");
        assert_eq!(p.fills.last(), Some(&(8, 9, rgb(1, 2, 3))));
    }

    #[test]
    fn terminal_cells_wide_characters_and_emoji_sit_on_their_own_columns() {
        let look = TermLook::new(both()[0]);
        let p = planned("a\u{6f22}\u{1f600}b\x1b[31m\u{6f22}", 0, &look);
        assert_eq!(p.text, "a    b", "a space for each column the pinned cells take");
        let pinned: Vec<_> = p.pinned.iter().map(|c| (c.col, c.width, c.text.as_str())).collect();
        assert_eq!(pinned, vec![(1, 2, "\u{6f22}"), (3, 2, "\u{1f600}"), (6, 2, "\u{6f22}")]);
        assert_eq!(p.pinned[2].ink, look.base(1), "a colour reaches a wide cell");
        assert_eq!(p.runs.iter().map(|r| &p.text[r.start..r.end]).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn terminal_cells_combining_marks_other_scripts_and_hidden_text_are_handled() {
        let look = TermLook::new(both()[0]);
        let p = planned("e\u{301}x\u{43f}\x1b[8mgone\x1b[0m!", 0, &look);
        let pinned: Vec<_> = p.pinned.iter().map(|c| (c.col, c.width, c.text.as_str())).collect();
        assert_eq!(pinned, vec![(0, 1, "e\u{301}"), (2, 1, "\u{43f}")], "combining marks and Cyrillic are pinned");
        assert_eq!(p.text, " x     !", "a space in each column that is pinned or hidden");
        assert!(!p.text.contains("gone"), "hidden text is not drawn");
        assert!(planned("", 0, &look).text.is_empty() && planned("", 0, &look).runs.is_empty());
    }

    #[test]
    fn terminal_cells_a_wrapped_row_says_so() {
        let look = TermLook::new(both()[0]);
        let t = Terminal::canned("x".repeat(25).as_bytes(), 20, 3);
        let rows = &t.snapshot().lines;
        assert!(plan(&rows[0], &look).wrapped && !plan(&rows[1], &look).wrapped);
    }

    /// A palette's selection text recolours exactly the selected columns, splitting a run, and
    /// counts columns by characters (`é` is two bytes); without a palette nothing is recoloured.
    #[test]
    fn terminal_look_palette_selection_text_recolours_the_selected_columns() {
        let p = crate::look::tests::palette();
        let look = TermLook::with_palette(both()[0], Some(&p));
        let plan = planned("étude fine", 0, &look);
        let spans = plan.spans(plan.recolour(&look, Some((1, 4))));
        let pieces: Vec<_> = spans.iter().map(|s| (&plan.text[s.start as usize..s.end as usize], s.color)).collect();
        assert_eq!(
            pieces,
            [("é", Some(p.foreground)), ("tud", Some(p.selection_foreground)), ("e", Some(p.foreground)), ("fine", Some(p.foreground))]
        );
        let plain = TermLook::new(both()[0]);
        let plan = planned("étude", 0, &plain);
        assert!(plan.recolour(&plain, Some((1, 4))).is_none(), "the built-in look keeps each cell's ink");
    }

    #[test]
    fn terminal_cells_rows_are_kept_while_unchanged_and_only_the_selected_row_is_rebuilt() {
        let look = TermLook::new(both()[0]);
        let snap = Terminal::canned(b"one\r\ntwo\r\nthree", 20, 4).snapshot();
        let mut cache = RowCache::default();
        let first = cache.rows(&snap, &look, None);
        let again = cache.rows(&snap, &look, None);
        assert!(first.iter().zip(&again).all(|(a, b)| Rc::ptr_eq(a, b)), "the same snapshot, the same rows");
        let sel = Selection::new(Pos { line: 1, col: 0 }, Pos { line: 1, col: 2 });
        let washed = cache.rows(&snap, &look, Some(&sel));
        let same: Vec<bool> = first.iter().zip(&washed).map(|(a, b)| Rc::ptr_eq(a, b)).collect();
        assert_eq!(same, [true, false, true, true], "only the row the selection covers is built again");
        let other = TermLook::new(both()[1]);
        let dark = cache.rows(&snap, &other, None);
        assert!(first.iter().zip(&dark).all(|(a, b)| !Rc::ptr_eq(a, b)), "another look, every row again");
    }
}
