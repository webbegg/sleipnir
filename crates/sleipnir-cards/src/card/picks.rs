//! Picks: what the person has chosen on a card so far, a small machine the app holds beside the
//! card (the card itself, like every component here, keeps no state).
//!
//! It holds the options picked per question, the words typed into text questions (as the
//! `TextEdit`s the fields edit) and which `details` are open. Nothing in it is sent: the app
//! reads [`Picks::answers`] when an action is pressed, and the card hands exactly that to its
//! `on_send`.

use std::collections::{BTreeMap, BTreeSet};

use rune::TextEdit;
use sleipnir_i18n::{one_or_other, t};

use crate::doc::{Action, Answer, Block, Card, QuestionKind};

/// The card's view state: the options picked, the words typed and the `details` opened.
#[derive(Clone, Default, PartialEq)]
pub struct Picks {
    chosen: BTreeMap<String, Vec<String>>,
    words: BTreeMap<String, TextEdit>,
    open: BTreeSet<String>,
}

impl Picks {
    pub fn new() -> Self {
        Self::default()
    }

    /// Picks `option` on a `kind` question: a single question swaps its pick, a multi question
    /// adds one. A text question has no options, so it takes none.
    pub fn pick(&mut self, question: &str, kind: QuestionKind, option: &str) {
        match kind {
            QuestionKind::Single => {
                self.chosen.insert(question.to_owned(), vec![option.to_owned()]);
            }
            QuestionKind::Multi => {
                let list = self.chosen.entry(question.to_owned()).or_default();
                if !list.iter().any(|o| o == option) {
                    list.push(option.to_owned());
                }
            }
            QuestionKind::Text => {}
        }
    }

    /// Takes `option` off the question.
    pub fn unpick(&mut self, question: &str, option: &str) {
        if let Some(list) = self.chosen.get_mut(question) {
            list.retain(|o| o != option);
            if list.is_empty() {
                self.chosen.remove(question);
            }
        }
    }

    /// What pressing an option does: pick it, or take it off when it is picked already.
    pub fn toggle(&mut self, question: &str, kind: QuestionKind, option: &str) {
        if self.is_picked(question, option) {
            self.unpick(question, option);
        } else {
            self.pick(question, kind, option);
        }
    }

    pub fn is_picked(&self, question: &str, option: &str) -> bool {
        self.chosen.get(question).is_some_and(|l| l.iter().any(|o| o == option))
    }

    /// Sets a text question's words.
    pub fn set_text(&mut self, question: &str, text: &str) {
        self.edit_mut(question).replace_text(text);
    }

    /// A text question's words as typed.
    pub fn text(&self, question: &str) -> &str {
        self.words.get(question).map_or("", |e| e.text.as_str())
    }

    /// The edit state the question's field draws.
    pub fn edit(&self, question: &str) -> TextEdit {
        self.words.get(question).cloned().unwrap_or_default()
    }

    /// The edit state the question's field changes (`on_edit`).
    pub fn edit_mut(&mut self, question: &str) -> &mut TextEdit {
        self.words.entry(question.to_owned()).or_default()
    }

    /// What is picked so far, in `outcome.answers`'s shape: for each of the card's questions
    /// that has an answer, its options in the card's order or its words trimmed. A question
    /// with nothing picked or typed is left out.
    pub fn answers(&self, card: &Card) -> BTreeMap<String, Answer> {
        let mut out = BTreeMap::new();
        for b in &card.blocks {
            let Block::Question { id, kind, options, .. } = b else { continue };
            match kind {
                QuestionKind::Text => {
                    let words = self.text(id).trim();
                    if !words.is_empty() {
                        out.insert(id.clone(), Answer::Text(words.to_owned()));
                    }
                }
                QuestionKind::Single | QuestionKind::Multi => {
                    let picked: Vec<String> = options
                        .iter()
                        .flatten()
                        .filter(|c| self.is_picked(id, &c.id))
                        .map(|c| c.id.clone())
                        .take(if *kind == QuestionKind::Single { 1 } else { usize::MAX })
                        .collect();
                    if !picked.is_empty() {
                        out.insert(id.clone(), Answer::Options(picked));
                    }
                }
            }
        }
        out
    }

    /// How many questions the card has.
    pub fn total(card: &Card) -> usize {
        card.questions().count()
    }

    /// How many of the card's questions have an answer.
    pub fn answered_count(&self, card: &Card) -> usize {
        self.answers(card).len()
    }

    /// The labels of the required questions still unanswered, in order.
    fn missing<'a>(&self, card: &'a Card) -> Vec<&'a str> {
        let answered = self.answers(card);
        card.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Question { id, label, required: true, .. } if !answered.contains_key(id) => Some(label.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Why `action` is marked off, if it is: only the card's primary action is, while a required
    /// question is unanswered. Its reason names the question (or how many are left).
    pub fn marked_off(&self, card: &Card, action: &Action) -> Option<String> {
        if !action.primary {
            return None;
        }
        let missing = self.missing(card);
        let first = missing.first()?;
        Some(one_or_other(missing.len(), || t!("cards.required.one", label = first), || t!("cards.required.other", n = missing.len())))
    }

    /// Whether the `details` block with this id is open.
    pub fn is_open(&self, block: &str) -> bool {
        self.open.contains(block)
    }

    pub fn toggle_open(&mut self, block: &str) {
        if !self.open.remove(block) {
            self.open.insert(block.to_owned());
        }
    }
}
