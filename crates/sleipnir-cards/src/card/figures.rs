//! The figures of a card: bars, a line chart, a table, a diff, code and pictures, drawn on the
//! library's components (`bar_chart`, `line_chart`, `ruled` rows, `DiffFileHeader`, `CodeBlock`).

use rune::{El, SurfaceFit, col, el, row, text};
use sleipnir_i18n::t;
use sleipnir_ui::content::code_block::CodeBlock;
use sleipnir_ui::content::diff::{DiffFileHeader, FileStatus};
use sleipnir_ui::data::charts::{bar_chart, line_chart};
use sleipnir_ui::data::table::ruled;
use sleipnir_ui::elements::Tag;
use sleipnir_ui::foundations::{RADIUS, SPACE, TextRole, Theme};

use crate::doc::{Bar, Figure, Picture, Series, Side};
use crate::images::ImageSource;

/// A diff line's sides.
const LINE_PX: f32 = SPACE.md;

/// A figure keyed `key` in the card keyed `card`, its caption (if any) under it. Its pictures are
/// keyed `<card>-pic-<image>` or, missing, `<card>-missing-<image>` (with `-label`).
pub fn figure(t: Theme, card: &str, key: &str, caption: Option<&str>, f: &Figure, images: &dyn ImageSource, width: f32) -> El {
    let body = match f {
        Figure::Bars { unit, items } => bars(t, key, caption, unit.as_deref(), items),
        Figure::Chart { unit, x_labels, series } => chart(t, key, caption, unit.as_deref(), x_labels, series),
        Figure::Table { columns, rows } => table(t, key, columns, rows),
        Figure::Diff { path, patch } => diff(t, key, path, patch, width),
        Figure::Code { language, text } => {
            let mut c = CodeBlock::new(format!("{key}-code"), text.clone());
            if let Some(l) = language {
                c = c.language(l.clone());
            }
            c.build(t)
        }
        Figure::Pictures { items } => pictures(t, card, key, items, images, width),
    };
    let mut e = col().key(key).role("figure").w_full().gap(SPACE.sm).child(body);
    if let Some(c) = caption {
        e = e.label(c).child(t.typeset(TextRole::Description, c).key(format!("{key}-caption")).wrap().a11y_hidden());
    }
    e
}

fn with_unit(unit: Option<&str>) -> impl Fn(f32) -> String + 'static {
    let unit = unit.map(str::to_owned);
    move |v| match &unit {
        Some(u) => format!("{v} {u}"),
        None => format!("{v}"),
    }
}

fn bars(t: Theme, key: &str, caption: Option<&str>, unit: Option<&str>, items: &[Bar]) -> El {
    let mut c = bar_chart(t, format!("{key}-chart")).horizontal().format(with_unit(unit));
    if let Some(l) = caption {
        c = c.label(l);
    }
    for b in items {
        c = c.bar(b.label.clone(), b.value as f32);
    }
    c.build(t.k)
}

fn chart(t: Theme, key: &str, caption: Option<&str>, unit: Option<&str>, x_labels: &[String], series: &[Series]) -> El {
    let mut c = line_chart(t, format!("{key}-chart")).labels(x_labels.iter().cloned()).format(with_unit(unit));
    if let Some(l) = caption {
        c = c.label(l);
    }
    for s in series {
        c = c.series(s.name.clone(), s.values.iter().map(|v| *v as f32).collect::<Vec<_>>());
    }
    c.build(t.k)
}

/// Equal columns: a header row in the faint group ink, then a hairline under every row.
fn table(t: Theme, key: &str, columns: &[String], rows: &[Vec<String>]) -> El {
    let cell = |i: usize, role: TextRole, ink, words: &str| {
        t.typeset(role, words).key(format!("{key}-cell-{i}")).color(ink).truncate().grow(1.0).shrink().min_w(0.0)
    };
    let line =
        |name: String, cells: Vec<El>, h: f32| row().key(name).role("row").w_full().min_h(h).px(SPACE.sm).gap(SPACE.md).center_y().children(cells);
    let m = t.metrics();
    let head = line(format!("{key}-head"), columns.iter().enumerate().map(|(i, c)| cell(i, TextRole::Group, t.faint(), c)).collect(), m.control_h);
    let mut table = col().key(key.to_owned()).role("table").w_full().child(ruled(t, head));
    for (r, cells) in rows.iter().enumerate() {
        let cells = cells.iter().enumerate().map(|(i, c)| cell(i, TextRole::Row, t.text(), c)).collect();
        table = table.child(ruled(t, line(format!("{key}-row-{r}"), cells, m.row_h)));
    }
    table
}

/// A unified diff of one file: its header, then each line of the patch on its change's fill.
fn diff(t: Theme, key: &str, path: &str, patch: &str, width: f32) -> El {
    let d = t.p.diff;
    let (mut added, mut removed, mut in_hunk) = (0, 0, false);
    let mut lines = Vec::new();
    for l in patch.lines() {
        let hunk = l.starts_with("@@");
        in_hunk |= hunk;
        if !in_hunk && (l.starts_with("--- ") || l.starts_with("+++ ")) {
            continue;
        }
        let (fill, ink) = match l.chars().next() {
            _ if hunk => (None, t.faint()),
            Some('+') => (Some(d.add_row), d.add_text),
            Some('-') => (Some(d.del_row), d.del_text),
            _ => (None, t.muted()),
        };
        added += usize::from(l.starts_with('+') && !hunk);
        removed += usize::from(l.starts_with('-') && !hunk);
        let font = t.font(TextRole::Code);
        let shown = if l.is_empty() { " " } else { l };
        let mut line = row()
            .key(format!("{key}-line-{}", lines.len()))
            .w_full()
            .px(LINE_PX)
            .min_h(font.line_height)
            .child(text(shown.to_owned()).font(font).color(ink));
        if let Some(f) = fill {
            line = line.fill(f);
        }
        lines.push(line);
    }
    let head = DiffFileHeader::new(format!("{key}-file"), path, FileStatus::Modified).lines(added, removed).build(t);
    col()
        .key(key.to_owned())
        .role("group")
        .label(path)
        .w_full()
        .radius(RADIUS.lg)
        .fill(t.p.code_bg)
        .border(t.hair, t.border_muted())
        .border_layout()
        .clip_rounded(RADIUS.lg)
        .child(head)
        .child(col().key(format!("{key}-scroll")).w_full().scroll_x().child(col().key(format!("{key}-patch")).min_w(width).children(lines)))
}

/// Pictures in a wrapping row, each in the box its size gives, scaled down to `width`; the app's
/// image, or the placeholder when the resolver has none.
fn pictures(t: Theme, card: &str, key: &str, items: &[Picture], images: &dyn ImageSource, width: f32) -> El {
    let mut r = row().key(format!("{key}-pictures")).w_full().flex_wrap().gap(SPACE.md);
    for p in items {
        let (w, h) = p.fit(width);
        let name = p.caption.clone().unwrap_or_else(|| p.image.clone());
        let frame = match images.get(&p.image) {
            Some(pixels) => el()
                .key(format!("{card}-pic-{}", p.image))
                .role("img")
                .label(name.clone())
                .size(w, h)
                .radius(RADIUS.md)
                .clip_rounded(RADIUS.md)
                .pixels_fit(pixels, SurfaceFit::Fill),
            None => el()
                .key(format!("{card}-missing-{}", p.image))
                .role("img")
                .label(t!("cards.picture_missing"))
                .size(w, h)
                .radius(RADIUS.md)
                .fill(t.k.c.layer_02)
                .border(t.hair, t.border_muted())
                .center()
                .child(
                    t.typeset(TextRole::Meta, t!("cards.picture_missing"))
                        .key(format!("{card}-missing-{}-label", p.image))
                        .color(t.faint())
                        .a11y_hidden(),
                ),
        };
        let mut cap = row().key(format!("{key}-cap-{}", p.image)).gap(SPACE.xs).center_y();
        if let Some(side) = p.side {
            cap = cap.child(
                Tag::new(match side {
                    Side::Before => t!("cards.side.before"),
                    Side::After => t!("cards.side.after"),
                })
                .build(t),
            );
        }
        if let Some(c) = &p.caption {
            cap = cap.child(t.typeset(TextRole::Description, c.clone()).wrap().a11y_hidden());
        }
        r = r.child(col().gap(SPACE.xs).max_w(w.max(1.0)).child(frame).child(cap));
    }
    r
}
