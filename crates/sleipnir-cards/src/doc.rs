//! The card document: what an agent sends to bring the person one answer, finding or decision.
//!
//! It is plain JSON (snake_case), read with [`Card::parse`], which refuses an unknown field
//! anywhere and a document whose parts don't fit together (a duplicate id, a reference to
//! nothing, two primary actions...), naming what is wrong. A card's [`Chip`] is never declared:
//! it follows from who wrote it and whether it asks for an action.
//!
//! ```json
//! { "id": "c1", "title": "Two ways to fix the flaky test", "author": "crewmate",
//!   "blocks": [{ "id": "lead", "type": "answer", "text": "Wait for the cookie." }],
//!   "actions": [{ "id": "go", "label": "Fix it", "primary": true }] }
//! ```

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

/// The card's fields, declared once for [`Card`] and for the unchecked form serde reads
/// first ([`Unchecked`]), so the two never drift apart.
macro_rules! card_fields {
    ($(#[$m:meta])* $vis:vis struct $name:ident) => {
        $(#[$m])*
        $vis struct $name {
            pub id: String,
            pub title: String,
            pub author: Author,
            /// The person's own words this card answers.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub you_asked: Option<String>,
            /// Absent on a first card (version 1).
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub revision: Option<Revision>,
            pub blocks: Vec<Block>,
            /// None on a note.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            pub actions: Vec<Action>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub facts: Option<Facts>,
            /// Present only on a past card: what the person answered and pressed.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub outcome: Option<Outcome>,
        }
    };
}

card_fields! {
    /// One card. Reading one through serde (`serde_json::from_str`, `from_value`) checks it as
    /// [`Card::parse`] does; a card built or changed in code is checked by [`Card::check`].
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields, try_from = "Unchecked")]
    pub struct Card
}

card_fields! {
    /// A card as read, before its parts are checked against each other.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Unchecked
}

impl TryFrom<Unchecked> for Card {
    type Error = DocError;

    fn try_from(u: Unchecked) -> Result<Card, DocError> {
        let Unchecked { id, title, author, you_asked, revision, blocks, actions, facts, outcome } = u;
        let card = Card { id, title, author, you_asked, revision, blocks, actions, facts, outcome };
        card.check()?;
        Ok(card)
    }
}

/// Who wrote the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    FirstMate,
    Crewmate,
    /// The app itself: a sign-in, an agent that stopped, a worker stuck.
    App,
}

/// What a card is, derived by [`Card::chip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// It asks for one of its actions.
    Decision,
    /// A fact, with nothing to press.
    Note,
    /// Raised by the app itself.
    Attention,
}

/// A card's later version: its number (2 and up) and which top-level blocks are new since the
/// person last looked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub number: u32,
    pub new: Vec<String>,
}

/// A top-level block, with an id unique in its card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Block {
    /// The card's answer, in one sentence.
    Answer { id: String, text: String },
    /// Markdown.
    Paragraph { id: String, markdown: String },
    Figure {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        figure: Figure,
    },
    /// Supporting material, folded until opened.
    Details { id: String, summary: String, blocks: Vec<Inner> },
    Question {
        id: String,
        label: String,
        kind: QuestionKind,
        /// Required for single and multi, absent for text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        options: Option<Vec<Choice>>,
        /// The options the author recommends (at most one on a single question).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        recommended: Vec<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        required: bool,
    },
}

impl Block {
    /// The block's id.
    pub fn id(&self) -> &str {
        match self {
            Block::Answer { id, .. }
            | Block::Paragraph { id, .. }
            | Block::Figure { id, .. }
            | Block::Details { id, .. }
            | Block::Question { id, .. } => id,
        }
    }
}

/// A block inside `details`: no id (it counts as its parent), no question, no further details.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Inner {
    Answer {
        text: String,
    },
    Paragraph {
        markdown: String,
    },
    Figure {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        figure: Figure,
    },
}

/// What a figure draws.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Figure {
    Bars {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        items: Vec<Bar>,
    },
    /// A line chart: one value per label in each series.
    Chart {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        x_labels: Vec<String>,
        series: Vec<Series>,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// A unified diff of one file.
    Diff {
        path: String,
        patch: String,
    },
    Code {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        text: String,
    },
    Pictures {
        items: Vec<Picture>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bar {
    pub label: String,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
}

/// A picture the app resolves by its `image` id; `width` and `height` (pixels) fix its box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub image: String,
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    Single,
    Multi,
    Text,
}

/// One option of a question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// A button in the card's footer; at most one is primary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub primary: bool,
}

/// The facts the host knows about the work: checks, review and the like, and where it lives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    pub states: Vec<FactState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Reference>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactState {
    pub kind: FactKind,
    pub state: FactLevel,
    pub words: String,
    /// Shown only on hover or focus: counts, durations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    Checks,
    Review,
    Batch,
    Override,
}

/// A fact's state, in the order the strip sorts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactLevel {
    Failing,
    Warning,
    Running,
    Waiting,
    Passed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub care: Option<Care>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Care {
    Quick,
    Default,
    Careful,
}

/// What the person answered and pressed on a card now past.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub answers: BTreeMap<String, Answer>,
    pub chosen: String,
    /// Shown as given, never parsed.
    pub at: String,
}

/// One question's answer: option ids for single and multi, words for text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    Options(Vec<String>),
    Text(String),
}

/// Why a document was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocError(pub String);

impl fmt::Display for DocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DocError {}

fn is_false(b: &bool) -> bool {
    !b
}

impl Card {
    /// Reads a card from JSON, refusing unknown fields and parts that don't fit together.
    pub fn parse(json: &str) -> Result<Card, DocError> {
        serde_json::from_str(json).map_err(|e| DocError(format!("card: {e}")))
    }

    /// What the card is: the app's own cards are attentions; otherwise one with actions is a
    /// decision, and one without a note.
    pub fn chip(&self) -> Chip {
        match (self.author, self.actions.is_empty()) {
            (Author::App, _) => Chip::Attention,
            (_, false) => Chip::Decision,
            (_, true) => Chip::Note,
        }
    }

    /// The card's questions, in order.
    pub fn questions(&self) -> impl Iterator<Item = &Block> {
        self.blocks.iter().filter(|b| matches!(b, Block::Question { .. }))
    }

    /// Whether the card's parts fit together, naming the first that does not. Reading a card
    /// runs it; call it on a card built or changed in code before handing it on.
    pub fn check(&self) -> Result<(), DocError> {
        let err = |m: String| Err(DocError(m));
        let mut ids = HashSet::new();
        for b in &self.blocks {
            if !ids.insert(b.id()) {
                return err(format!("block id `{}` is used twice", b.id()));
            }
            match b {
                Block::Question { id, kind, options, recommended, .. } => check_question(id, *kind, options.as_deref(), recommended)?,
                Block::Figure { id, figure, .. } => check_figure(id, figure)?,
                Block::Details { id, blocks, .. } => {
                    for inner in blocks {
                        if let Inner::Figure { figure, .. } = inner {
                            check_figure(id, figure)?;
                        }
                    }
                }
                Block::Answer { .. } | Block::Paragraph { .. } => {}
            }
        }
        if let Some(r) = &self.revision {
            if r.number < 2 {
                return err(format!("revision number {} is below 2 (a first card has no revision)", r.number));
            }
            if let Some(n) = r.new.iter().find(|n| !ids.contains(n.as_str())) {
                return err(format!("revision names block `{n}`, which is not a top-level block"));
            }
            let mut seen = HashSet::new();
            if let Some(n) = r.new.iter().find(|n| !seen.insert(n.as_str())) {
                return err(format!("revision names block `{n}` twice"));
            }
        }
        if let Some(url) = self.facts.as_ref().and_then(|f| f.reference.as_ref()).and_then(|r| r.pr_url.as_deref())
            && !(url.starts_with("https://") || url.starts_with("http://"))
        {
            return err(format!("facts.reference.pr_url `{url}` is not an http(s) link"));
        }
        if self.actions.iter().filter(|a| a.primary).count() > 1 {
            return err("more than one primary action".into());
        }
        let mut actions = HashSet::new();
        for a in &self.actions {
            if !actions.insert(a.id.as_str()) {
                return err(format!("action id `{}` is used twice", a.id));
            }
        }
        if let Some(o) = &self.outcome {
            if !actions.contains(o.chosen.as_str()) {
                return err(format!("outcome chose `{}`, which is not an action", o.chosen));
            }
            for (q, a) in &o.answers {
                self.check_answer(q, a)?;
            }
        }
        Ok(())
    }

    fn check_answer(&self, question: &str, answer: &Answer) -> Result<(), DocError> {
        let err = |m: String| Err(DocError(m));
        let Some(Block::Question { kind, options, .. }) = self.blocks.iter().find(|b| b.id() == question && matches!(b, Block::Question { .. }))
        else {
            return err(format!("outcome answers `{question}`, which is not a question"));
        };
        match (kind, answer) {
            (QuestionKind::Text, Answer::Text(_)) => Ok(()),
            (QuestionKind::Text, Answer::Options(_)) => err(format!("outcome gives options to text question `{question}`")),
            (_, Answer::Text(_)) => err(format!("outcome gives words to choice question `{question}`")),
            (kind, Answer::Options(picked)) => {
                if picked.is_empty() {
                    return err(format!("outcome picks no option on question `{question}`"));
                }
                if *kind == QuestionKind::Single && picked.len() > 1 {
                    return err(format!("outcome picks {} options on single question `{question}`", picked.len()));
                }
                let known: Vec<&str> = options.iter().flatten().map(|c| c.id.as_str()).collect();
                if let Some(p) = picked.iter().find(|p| !known.contains(&p.as_str())) {
                    return err(format!("outcome picks `{p}`, which is not an option of `{question}`"));
                }
                let mut seen = HashSet::new();
                match picked.iter().find(|p| !seen.insert(p.as_str())) {
                    Some(p) => err(format!("outcome picks `{p}` twice on question `{question}`")),
                    None => Ok(()),
                }
            }
        }
    }
}

fn check_question(id: &str, kind: QuestionKind, options: Option<&[Choice]>, recommended: &[String]) -> Result<(), DocError> {
    let err = |m: String| Err(DocError(m));
    let options = match (kind, options) {
        (QuestionKind::Text, None) => return if recommended.is_empty() { Ok(()) } else { err(format!("text question `{id}` recommends an option")) },
        (QuestionKind::Text, Some(_)) => return err(format!("text question `{id}` has options")),
        (_, None) => return err(format!("question `{id}` has no options")),
        (_, Some([])) => return err(format!("question `{id}` has no options")),
        (_, Some(o)) => o,
    };
    let mut seen = HashSet::new();
    for c in options {
        if !seen.insert(c.id.as_str()) {
            return err(format!("option id `{}` is used twice in question `{id}`", c.id));
        }
    }
    if let Some(r) = recommended.iter().find(|r| !seen.contains(r.as_str())) {
        return err(format!("question `{id}` recommends `{r}`, which is not one of its options"));
    }
    if kind == QuestionKind::Single && recommended.len() > 1 {
        return err(format!("single question `{id}` recommends more than one option"));
    }
    Ok(())
}

/// A figure's shape: a chart's series and a table's rows as long as their labels and columns,
/// pictures with a size. `id` is the block it sits in.
fn check_figure(id: &str, figure: &Figure) -> Result<(), DocError> {
    let err = |m: String| Err(DocError(m));
    match figure {
        Figure::Chart { x_labels, series, .. } => match series.iter().find(|s| s.values.len() != x_labels.len()) {
            Some(s) => err(format!("chart `{id}`: series `{}` has {} values for {} labels", s.name, s.values.len(), x_labels.len())),
            None => Ok(()),
        },
        Figure::Table { columns, rows } => match rows.iter().position(|r| r.len() != columns.len()) {
            Some(i) => err(format!("table `{id}`: row {i} has {} cells for {} columns", rows[i].len(), columns.len())),
            None => Ok(()),
        },
        Figure::Pictures { items } => {
            if let Some(p) = items.iter().find(|p| p.width == 0 || p.height == 0) {
                return err(format!("pictures `{id}`: picture `{}` has no size ({} x {})", p.image, p.width, p.height));
            }
            // Each picture is keyed by its image: one image shown twice would repeat a key.
            let mut seen = HashSet::new();
            match items.iter().find(|p| !seen.insert(p.image.as_str())) {
                Some(p) => err(format!("pictures `{id}`: names `{}` twice", p.image)),
                None => Ok(()),
            }
        }
        Figure::Bars { .. } | Figure::Diff { .. } | Figure::Code { .. } => Ok(()),
    }
}

#[cfg(test)]
mod tests;
