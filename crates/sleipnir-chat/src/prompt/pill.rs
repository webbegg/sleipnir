//! PromptPill: the home stage's one field, a pill at one line that grows upward into a rounded
//! box as the draft grows.
//!
//! ```ignore
//! PromptPill::new("prompt", &s.draft)
//!     .placeholder("give your first mate a task")
//!     .on_edit(|s: &mut App| &mut s.draft)
//!     .on_submit(|s: &mut App, _| s.send())
//!     .build(t)
//! ```
//!
//! - **Shape**: at one line a capsule; each further line adds a line's height, up to
//!   [`MAX_LINES`], keeping the one-line radius ([`PromptPill::radius`]), so it reads as a pill
//!   grown into a rounded box. Past eight lines the draft scrolls inside.
//! - **Height**: [`PromptPill::height`] is the pill's height for a draft, from its lines (a line
//!   the draft wraps counts once: the pill is drawn at exactly this height, and wrapped text
//!   scrolls inside it). The stage above reads it to lift with the pill.
//! - **Keys**: Enter sends (never blank text, a held key's repeats, or an input method's Enter);
//!   Shift+Enter breaks the line.
//! - **Accessibility**: the field is named "Message" (or `.label`); the pill is layout only.
//!
//! Keyed `<key>` (the pill) and `<key>-text` (rune-kit's text area, its editor `input` inside).

use std::any::Any;
use std::rc::Rc;

use rune::{El, TextEdit, Tx, col};
use rune_kit::{TextArea, TextAreaMetrics};
use sleipnir_i18n::t;
use sleipnir_ui::foundations::{Elevation, SPACE, Theme};

use crate::composer::dock::is_blank;

/// The most lines the pill grows to before the draft scrolls inside it.
pub const MAX_LINES: usize = 8;
/// The room either side of the text, inside the pill.
const PAD_X: f32 = SPACE.md;
/// The room above and below the text, inside the pill.
const PAD_Y: f32 = SPACE.xs;

type EditOf<S> = Rc<dyn for<'a> Fn(&'a mut S) -> &'a mut TextEdit>;
/// A hook on the field, given where the app keeps the draft (an [`EditOf`] of the app's state
/// type, erased) once every builder call is in.
type FieldHook = Box<dyn FnOnce(TextArea, Option<Rc<dyn Any>>) -> TextArea>;

/// `PromptPill::new("prompt", &s.draft).on_edit(..).on_submit(..).build(t)`.
pub struct PromptPill {
    key: String,
    edit: TextEdit,
    placeholder: Option<String>,
    label: Option<String>,
    edit_of: Option<Rc<dyn Any>>,
    field: Vec<FieldHook>,
}

fn text_metrics(t: Theme) -> TextAreaMetrics {
    t.k.metrics.text_area.unwrap_or_else(|| TextAreaMetrics::kit(t.k))
}

impl PromptPill {
    pub fn new(key: impl Into<String>, edit: &TextEdit) -> Self {
        Self { key: key.into(), edit: edit.clone(), placeholder: None, label: None, edit_of: None, field: Vec::new() }
    }

    /// The pill's height for `edit`: one line's, plus a line's for each further line, up to
    /// [`MAX_LINES`].
    pub fn height(t: Theme, edit: &TextEdit) -> f32 {
        let m = text_metrics(t);
        let lines = edit.text.split('\n').count().clamp(1, MAX_LINES) as f32;
        lines * m.style.line_height + 2.0 * (m.padding + PAD_Y)
    }

    /// The pill's corner radius: half its one-line height, at every height.
    pub fn radius(t: Theme) -> f32 {
        Self::height(t, &TextEdit::new("")) / 2.0
    }

    /// The faint line shown while the draft is empty ("Write a message" unless set).
    pub fn placeholder(mut self, p: impl Into<String>) -> Self {
        self.placeholder = Some(p.into());
        self
    }

    /// The field's accessible name ("Message" unless set).
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.label = Some(l.into());
        self
    }

    /// Where the draft lives in the app's state.
    pub fn on_edit<S: 'static>(mut self, f: impl for<'a> Fn(&'a mut S) -> &'a mut TextEdit + 'static) -> Self {
        let f: EditOf<S> = Rc::new(f);
        self.edit_of = Some(Rc::new(f.clone()));
        self.field.push(Box::new(move |area, _| area.on_edit(rune::edit_access(move |s: &mut S| (*f)(s)))));
        self
    }

    /// Send: Enter with something written (read from the app's state through
    /// [`on_edit`](Self::on_edit) when pressed).
    pub fn on_submit<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        let built = is_blank(&self.edit);
        self.field.push(Box::new(move |area, edit_of| {
            let edit_of = edit_of.and_then(|a| a.downcast::<EditOf<S>>().ok());
            area.on_submit(move |s: &mut S, tx: &mut Tx| {
                let blank = match &edit_of {
                    Some(e) => is_blank((**e)(s)),
                    None => built,
                };
                if !tx.key_repeat() && !blank {
                    f(s, tx);
                }
            })
        }));
        self
    }

    pub fn build(self, t: Theme) -> El {
        let key = self.key;
        let m = text_metrics(t);
        let mut field = TextArea::new(&self.edit)
            .plain()
            .width(None)
            .auto_grow(1, MAX_LINES)
            .max_height(MAX_LINES as f32 * m.style.line_height + 2.0 * m.padding)
            .scroll_bar(true)
            .placeholder(self.placeholder.unwrap_or_else(|| t!("chat.composer.placeholder").to_owned()))
            .label(self.label.unwrap_or_else(|| t!("chat.composer.label").to_owned()));
        for hook in self.field {
            field = hook(field, self.edit_of.clone());
        }
        let c = &t.k.c;
        let fill = if t.dark() { c.layer_01 } else { c.bg_base };
        let pill = col()
            .key(key.clone())
            .w_full()
            .h(Self::height(t, &self.edit))
            .px(PAD_X)
            .py(PAD_Y)
            .radius(Self::radius(t))
            .fill(fill)
            .child(field.build(t.k).key(format!("{key}-text")));
        t.elevate(pill, Elevation::Raised)
    }
}

#[cfg(test)]
mod tests;
