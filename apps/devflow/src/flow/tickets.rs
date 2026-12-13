//! The spec and the tickets (S9): `.scratch/<slug>/spec.md`, shown as prose, and
//! `.scratch/<slug>/issues/NN-*.md` in to-tickets' local template:
//!
//! ```markdown
//! # 01: Write the report table as CSV
//!
//! **What to build:** the end-to-end behaviour, from the user's side.
//!
//! **Blocked by:** None (can start immediately)
//!
//! **Status:** ready-for-agent
//!
//! - [ ] Acceptance criterion 1
//! ```
//!
//! A file is a ticket when its name is `NN-<slug>.md` and it has a `# ` heading; the number is the
//! file name's. Lines in a code fence are examples and are not read; a byte order mark is
//! dropped. Everything here is pure but [`Tickets::read`] and [`Plan::read`], which only read
//! (regular files of at most [`MAX_BYTES`], never through a symlink).
//!
//! **Blocked by** ([`blockers`]): the word `None` (`None…`) means no blockers; otherwise a
//! comma-separated list (or a list under the label), each item `NN`, `#NN`, `NN-<slug>` or
//! `NN: <title>`, or a bare title matched case-insensitively. A title wins over a form, so a
//! ticket titled `404` is found by its title. An item that matches no ticket is kept as
//! unmatched, and the ticket stays blocked. A title with a comma in it matches as a whole, bare
//! or after its `NN:`: the longest run of items that is a title wins.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The `**Status:**` of a merged ticket (S10 writes it).
pub const DONE: &str = "done";

/// The largest ticket or spec file read; a bigger one is not a ticket (and no spec shows).
pub const MAX_BYTES: u64 = 256 * 1024;

/// One acceptance criterion: `- [ ] text` or `- [x] text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Criterion {
    pub done: bool,
    pub text: String,
}

/// A ticket file, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    /// `NN` from the file name.
    pub number: u32,
    /// The file's name, `NN-<slug>.md`.
    pub file: String,
    /// The heading, without its `NN:`.
    pub title: String,
    /// `**What to build:**`, its paragraph on one line; empty if missing.
    pub what: String,
    /// `**Blocked by:**` as written; empty if missing.
    pub blocked_by: String,
    /// `**Status:**` as written; empty if missing.
    pub status: String,
    pub criteria: Vec<Criterion>,
}

impl Ticket {
    /// Whether its status is [`DONE`].
    pub fn is_done(&self) -> bool {
        self.status.trim().eq_ignore_ascii_case(DONE)
    }
}

/// What a ticket's `**Blocked by:**` says: the tickets it names, in the order named, and the
/// items that match none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blockers {
    pub tickets: Vec<u32>,
    pub unmatched: Vec<String>,
}

impl Blockers {
    /// Whether the ticket waits on anything: a ticket, or an item that matches none.
    pub fn is_blocked(&self) -> bool {
        !self.tickets.is_empty() || !self.unmatched.is_empty()
    }
}

/// The digits a text starts with, as a number, and what follows them.
fn leading_number(text: &str) -> Option<(u32, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let number = text[..end].parse().ok()?;
    Some((number, &text[end..]))
}

/// The ticket in file `file` holding `text`; `None` when the name is not `NN-<slug>.md` or there
/// is no `# ` heading.
pub fn parse(file: &str, text: &str) -> Option<Ticket> {
    let (number, rest) = leading_number(file)?;
    if !rest.starts_with('-') || !file.ends_with(".md") {
        return None;
    }
    let lines = own_lines(text);
    let heading = lines.iter().find_map(|l| l.strip_prefix("# "))?.trim();
    let title = match leading_number(heading) {
        Some((_, after)) if after.starts_with(':') => after[1..].trim(),
        _ => heading,
    };
    let criteria = lines.iter().filter_map(|l| criterion(l)).collect();
    Some(Ticket {
        number,
        file: file.to_owned(),
        title: title.to_owned(),
        what: field(&lines, "What to build", Shape::Paragraphs),
        blocked_by: field(&lines, "Blocked by", Shape::Items),
        status: field(&lines, "Status", Shape::Line),
        criteria,
    })
}

/// The ticket's own lines: a byte order mark dropped, and the lines in a code fence (and the
/// fences) left out, since a heading, field or checkbox there is an example.
fn own_lines(text: &str) -> Vec<&str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut fenced = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced {
            out.push(line);
        }
    }
    out
}

/// Whether `line` is a Markdown heading (`#` to `######` and a space).
fn is_heading(line: &str) -> bool {
    let line = line.trim_start();
    let hashes = line.len() - line.trim_start_matches('#').len();
    (1..=6).contains(&hashes) && line[hashes..].starts_with(' ')
}

/// Whether `line` ends a field: the next field (`**Label:**` or `**Label**:`), a criterion or a
/// heading.
fn starts_part(line: &str) -> bool {
    let line = line.trim_start();
    (line.starts_with("**") && (line.contains(":**") || line.contains("**:"))) || criterion(line).is_some() || is_heading(line)
}

/// A list item's text (`- x`, `* x`, `+ x`), for a line that is one.
fn list_item(line: &str) -> Option<&str> {
    let line = line.trim_start();
    line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("+ ")).map(str::trim)
}

/// How a field's value runs on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// Up to the first blank line, lines joined by spaces (`Status`).
    Line,
    /// Like [`Shape::Line`], with a list under the label read as comma-separated items
    /// (`Blocked by`).
    Items,
    /// Paragraphs up to the next field, criterion or heading, joined by a blank line; a list item
    /// starts its own line (`What to build`).
    Paragraphs,
}

/// The value of `**<label>:**` (or `**<label>**:`, the label in any case): the rest of its line
/// and the lines after it, as `shape` says. A blank line right under the label is skipped.
fn field(lines: &[&str], label: &str, shape: Shape) -> String {
    let tags = [format!("**{label}:**"), format!("**{label}**:")];
    let len = tags[0].len();
    let tagged = |line: &str| line.trim_start().get(..len).is_some_and(|head| tags.iter().any(|t| head.eq_ignore_ascii_case(t)));
    let Some(at) = lines.iter().position(|l| tagged(l)) else { return String::new() };
    let mut paragraphs: Vec<String> = vec![lines[at].trim_start()[len..].trim().to_owned()];
    for line in &lines[at + 1..] {
        let text = line.trim();
        if starts_part(line) {
            break;
        }
        let last = paragraphs.len() - 1;
        if text.is_empty() {
            match (paragraphs[last].is_empty(), shape) {
                (true, _) => {}
                (false, Shape::Paragraphs) => paragraphs.push(String::new()),
                (false, _) => break,
            }
            continue;
        }
        let gap = match (shape, list_item(line)) {
            (_, _) if paragraphs[last].is_empty() => "",
            (Shape::Items, Some(_)) => ", ",
            (Shape::Paragraphs, Some(_)) => "\n",
            _ => " ",
        };
        let text = match shape {
            Shape::Items => list_item(line).unwrap_or(text),
            _ => text,
        };
        paragraphs[last].push_str(gap);
        paragraphs[last].push_str(text);
    }
    paragraphs.retain(|p| !p.is_empty());
    paragraphs.join("\n\n")
}

/// `- [ ] text`, `- [x] text` (or `*`, `+` for `-`, `X` for `x`).
fn criterion(line: &str) -> Option<Criterion> {
    let line = line.trim_start();
    let rest = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("+ "))?;
    let (done, text) = if let Some(text) = rest.strip_prefix("[ ]") {
        (false, text)
    } else {
        (true, rest.strip_prefix("[x]").or_else(|| rest.strip_prefix("[X]"))?)
    };
    Some(Criterion { done, text: text.trim().to_owned() })
}

/// An item as compared: trimmed, a trailing `.` and surrounding quotes or backticks dropped.
fn clean(item: &str) -> &str {
    let item = item.trim().trim_end_matches('.').trim();
    for q in ['"', '\'', '`'] {
        if let Some(inner) = item.strip_prefix(q).and_then(|i| i.strip_suffix(q)) {
            return inner.trim();
        }
    }
    item
}

/// The number an item names by its form (`NN`, `#NN`, `NN-<slug>`, `NN: <title>`,
/// `NN (<title>)`), if it has one of those forms.
fn named_number(item: &str, tickets: &[Ticket]) -> Option<u32> {
    let bare = item.strip_prefix('#').map_or(item, str::trim_start);
    let (number, rest) = leading_number(bare)?;
    let slug = rest.strip_prefix('-').is_some_and(|s| !s.is_empty() && !s.contains(char::is_whitespace));
    (rest.is_empty() || slug || rest.starts_with(':') || is_note(number, rest, tickets)).then_some(number)
}

/// Whether what follows ticket `number` in an item is one note in parentheses (` (<title>)`),
/// with no parenthesis inside it, so `01 (a), 02 (b)` is never read as one item, and naming no
/// other ticket, so `01 (and 02)` is never read as 01 alone: a standalone number in the note
/// (digits with no letter or digit beside them, `02`, `#2`, not `v2`) that is another ticket's.
fn is_note(number: u32, rest: &str, tickets: &[Ticket]) -> bool {
    let inner = rest.trim_start().strip_prefix('(').and_then(|r| r.strip_suffix(')'));
    let names_other = |text: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|w| w.parse::<u32>().ok())
            .any(|n| n != number && tickets.iter().any(|t| t.number == n))
    };
    inner.is_some_and(|i| !i.contains(['(', ')']) && !names_other(i))
}

/// The ticket whose title is `item`, case-insensitively.
fn titled(item: &str, tickets: &[Ticket]) -> Option<u32> {
    let want = clean(item).to_lowercase();
    tickets.iter().find(|t| clean(&t.title).to_lowercase() == want).map(|t| t.number)
}

/// Whether `raw` says there are no blockers: empty, or the word `None` (any case) and anything
/// after it that does not go on with the word (`None (can start immediately)`, `None.`).
fn says_none(raw: &str) -> bool {
    let Some(head) = raw.get(..4) else { return raw.is_empty() };
    head.eq_ignore_ascii_case("none") && !raw[4..].starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_')
}

/// The ticket `run` (several comma-separated items) names as a whole: a title with commas in it,
/// bare or after `NN:` (whose number must be that ticket's), or `NN (<note with commas>)`.
fn titled_run(run: &str, tickets: &[Ticket]) -> Option<u32> {
    if let Some(n) = titled(run, tickets) {
        return Some(n);
    }
    let bare = run.trim_start();
    let bare = bare.strip_prefix('#').map_or(bare, str::trim_start);
    let (number, rest) = leading_number(bare)?;
    if is_note(number, rest, tickets) {
        // `NN (<title, with commas>)`: the number decides, as for one item.
        return tickets.iter().any(|t| t.number == number).then_some(number);
    }
    let title = rest.strip_prefix(':')?;
    titled(title, tickets).filter(|n| *n == number)
}

/// What `raw` (a `**Blocked by:**` value) says among `tickets`.
pub fn blockers(raw: &str, tickets: &[Ticket]) -> Blockers {
    let mut out = Blockers::default();
    let raw = raw.trim();
    if says_none(raw) {
        return out;
    }
    let parts: Vec<&str> = raw.split(',').collect();
    let add = |out: &mut Blockers, n: u32| {
        if !out.tickets.contains(&n) {
            out.tickets.push(n);
        }
    };
    let mut i = 0;
    while i < parts.len() {
        // A title with commas in it: the longest run of items from here that is a title.
        let joined = (i + 1..parts.len()).rev().find_map(|j| titled_run(&parts[i..=j].join(","), tickets).map(|n| (j, n)));
        if let Some((j, n)) = joined {
            add(&mut out, n);
            i = j + 1;
            continue;
        }
        let item = clean(parts[i]);
        i += 1;
        if item.is_empty() {
            continue;
        }
        // A title wins over a form, so a ticket titled `404` or `2-factor` is found by it.
        let found = titled(item, tickets).or_else(|| named_number(item, tickets).filter(|n| tickets.iter().any(|t| t.number == *n)));
        match found {
            Some(n) => add(&mut out, n),
            None if !out.unmatched.iter().any(|u| u == item) => out.unmatched.push(item.to_owned()),
            None => {}
        }
    }
    out
}

/// The cycles among tickets given as `(number, the numbers that block it)`: each a sorted set of
/// tickets that block each other (or one that blocks itself), sorted. Edges to numbers not
/// listed are left out.
pub fn cycles(edges: &[(u32, Vec<u32>)]) -> Vec<Vec<u32>> {
    let mut graph: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (n, _) in edges {
        graph.entry(*n).or_default();
    }
    for (n, to) in edges {
        let known: Vec<u32> = to.iter().copied().filter(|t| graph.contains_key(t)).collect();
        graph.entry(*n).or_default().extend(known);
    }
    let mut tarjan =
        Tarjan { graph: &graph, index: BTreeMap::new(), low: BTreeMap::new(), stack: Vec::new(), on: BTreeSet::new(), next: 0, out: Vec::new() };
    for &n in graph.keys() {
        if !tarjan.index.contains_key(&n) {
            tarjan.visit(n);
        }
    }
    let mut out: Vec<Vec<u32>> = tarjan
        .out
        .into_iter()
        .filter(|c| c.len() > 1 || graph.get(&c[0]).is_some_and(|to| to.contains(&c[0])))
        .map(|mut c| {
            c.sort_unstable();
            c
        })
        .collect();
    out.sort();
    out
}

/// Tarjan's strongly connected components.
struct Tarjan<'a> {
    graph: &'a BTreeMap<u32, BTreeSet<u32>>,
    index: BTreeMap<u32, usize>,
    low: BTreeMap<u32, usize>,
    stack: Vec<u32>,
    on: BTreeSet<u32>,
    next: usize,
    out: Vec<Vec<u32>>,
}

impl Tarjan<'_> {
    fn visit(&mut self, n: u32) {
        self.index.insert(n, self.next);
        self.low.insert(n, self.next);
        self.next += 1;
        self.stack.push(n);
        self.on.insert(n);
        let graph = self.graph;
        for &m in graph.get(&n).into_iter().flatten() {
            if !self.index.contains_key(&m) {
                self.visit(m);
                let low = self.low[&n].min(self.low[&m]);
                self.low.insert(n, low);
            } else if self.on.contains(&m) {
                let low = self.low[&n].min(self.index[&m]);
                self.low.insert(n, low);
            }
        }
        if self.low[&n] == self.index[&n] {
            let mut component = Vec::new();
            while let Some(m) = self.stack.pop() {
                self.on.remove(&m);
                component.push(m);
                if m == n {
                    break;
                }
            }
            self.out.push(component);
        }
    }
}

/// A flow's tickets, with what each one's Blocked by says and what is wrong with the set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tickets {
    /// By number, then file name.
    pub list: Vec<Ticket>,
    /// `list[i]`'s blockers.
    pub blockers: Vec<Blockers>,
    /// The tickets that block each other ([`cycles`]).
    pub cycles: Vec<Vec<u32>>,
    /// The `*.md` files that are not tickets, by name.
    pub unreadable: Vec<String>,
    /// The numbers more than one ticket has.
    pub duplicates: Vec<u32>,
}

impl Tickets {
    /// The set of `list`, with `unreadable` the files that did not parse.
    pub fn new(mut list: Vec<Ticket>, mut unreadable: Vec<String>) -> Tickets {
        list.sort_by(|a, b| (a.number, &a.file).cmp(&(b.number, &b.file)));
        unreadable.sort();
        let blockers: Vec<Blockers> = list.iter().map(|t| blockers(&t.blocked_by, &list)).collect();
        let edges: Vec<(u32, Vec<u32>)> = list.iter().zip(&blockers).map(|(t, b)| (t.number, b.tickets.clone())).collect();
        let mut duplicates: Vec<u32> = list.windows(2).filter(|w| w[0].number == w[1].number).map(|w| w[0].number).collect();
        duplicates.dedup();
        Tickets { cycles: cycles(&edges), list, blockers, unreadable, duplicates }
    }

    /// The tickets in `dir` (a flow's `issues/`): every `*.md` file in it, read; none when it is
    /// not there. A symlink, or a file over [`MAX_BYTES`], is listed as unreadable, not read.
    pub fn read(dir: &Path) -> Tickets {
        let Ok(entries) = std::fs::read_dir(dir) else { return Tickets::default() };
        let (mut list, mut unreadable) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
            if !name.ends_with(".md") || entry.file_type().is_ok_and(|k| k.is_dir()) {
                continue;
            }
            match read_small(&path).and_then(|text| parse(&name, &text)) {
                Some(ticket) => list.push(ticket),
                None => unreadable.push(name),
            }
        }
        Tickets::new(list, unreadable)
    }

    /// The ticket numbered `number` (the first, if two are: see `duplicates`, which the board
    /// must refuse to build with, since their branches would collide).
    pub fn get(&self, number: u32) -> Option<&Ticket> {
        self.list.iter().find(|t| t.number == number)
    }

    /// What the ticket numbered `number` is blocked by.
    pub fn blockers_of(&self, number: u32) -> Option<&Blockers> {
        self.list.iter().position(|t| t.number == number).map(|i| &self.blockers[i])
    }

    /// The tickets `number` blocks, by number.
    pub fn blocks(&self, number: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self.list.iter().zip(&self.blockers).filter(|(_, b)| b.tickets.contains(&number)).map(|(t, _)| t.number).collect();
        out.dedup();
        out
    }
}

/// `path`'s text, when it is a regular file (not a symlink) of at most [`MAX_BYTES`].
fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// What planning wrote for a flow: its spec and its tickets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// `spec.md`, as written.
    pub spec: Option<String>,
    pub tickets: Tickets,
}

impl Plan {
    /// The plan in the flow folder `dir`: `spec.md` and `issues/`.
    pub fn read(dir: &Path) -> Plan {
        Plan { spec: read_small(&dir.join("spec.md")), tickets: Tickets::read(&dir.join("issues")) }
    }

    /// Whether there is anything to show: a spec, or a file in `issues/`.
    pub fn has_any(&self) -> bool {
        self.spec.is_some() || !self.tickets.list.is_empty() || !self.tickets.unreadable.is_empty()
    }
}
