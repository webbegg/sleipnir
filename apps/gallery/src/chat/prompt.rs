//! Prompt.
//!
//! The home stage's field and the last exchange above it. A [`PromptPill`] is a capsule at one
//! line and grows upward into a rounded box as the draft does (the radius stays half the one-line
//! height), reporting its height so the stage above lifts with it: one with an empty draft, and
//! one with a three-line draft. Both are live: type, Enter has nothing to send here, Shift+Enter
//! breaks the line. A [`LastTurn`] is the person's last message as a bubble, cut at three lines,
//! and under it the first mate's one-line reply, cut at the last whole word: one whose turn is
//! still working, and one with a reply.
//!
//! The drafts sit in a kernel slot (`PROMPT`) the feature registers.

use rune::{Cx, El, TextEdit, col};
use sleipnir_chat::prompt::{LastTurn, PromptPill};
use sleipnir_kernel::{Feature, KernelBuilder, Slot};
use sleipnir_shell::App;
use sleipnir_ui::foundations::Theme;
use sleipnir_ui::palette::Pal;

use crate::page::{page, section};

/// How wide the column of pills and turns is.
const COLUMN_W: f32 = 560.0;
const PLACEHOLDER: &str = "give your first mate a task";
/// Three lines of draft.
const DRAFT: &str = "Next, look at the logout flow.\nIt keeps the session cookie after sign-out.\nFix that the same way.";
/// A message and a reply long enough to be cut.
const MESSAGE: &str = "Make the login test stop failing on CI, and tell me what you change before you merge anything. \
    Check the logout flow too, in case it keeps the session cookie after sign-out, and leave the other tests alone.";
const REPLY: &str = "Done: the callback now sets the cookie before it redirects, and the test waits for it instead of sleeping, \
    so slow runners no longer lose the race.";
const SHORT_MESSAGE: &str = "Make the login test stop failing on CI.";

/// The drafts in the two pills.
pub struct PromptState {
    empty: TextEdit,
    grown: TextEdit,
}

impl Default for PromptState {
    fn default() -> Self {
        Self { empty: TextEdit::default(), grown: TextEdit::new(DRAFT) }
    }
}

/// The page's state, put in the kernel's slots by its feature.
static PROMPT: Slot<PromptState> = Slot::new();

/// The page's feature: its state's slot. Listed in the gallery's `features`.
pub struct PromptDemo;

impl Feature<App> for PromptDemo {
    fn id(&self) -> &'static str {
        "gallery.chat-prompt"
    }

    fn register(&self, b: &mut KernelBuilder<App>) {
        b.register_slot(&PROMPT);
    }
}

fn empty_of(s: &mut App) -> &mut TextEdit {
    &mut s.kernel.slots.get_mut(&PROMPT).empty
}

fn grown_of(s: &mut App) -> &mut TextEdit {
    &mut s.kernel.slots.get_mut(&PROMPT).grown
}

/// A pill keyed `key` on `edit`, in the page's column.
fn pill(t: Theme, key: &str, edit: &TextEdit, of: for<'a> fn(&'a mut App) -> &'a mut TextEdit) -> El {
    col().key(format!("{key}-box")).w(COLUMN_W).child(PromptPill::new(key, edit).placeholder(PLACEHOLDER).label("Message").on_edit(of).build(t))
}

/// A last turn keyed `key`: `prompt` over its reply, or over Working.
fn turn(t: Theme, key: &str, prompt: &str, reply: Option<&str>) -> El {
    let last = LastTurn::new(key, prompt).width(COLUMN_W);
    col().key(format!("{key}-box")).w(COLUMN_W).child(
        match reply {
            Some(reply) => last.reply(reply),
            None => last.working(),
        }
        .build(t),
    )
}

pub fn page_view(s: &App, p: &Pal, cx: &mut Cx<App>, _layer: &mut Vec<El>) -> El {
    let t = Theme::of(p, cx);
    let st = s.kernel.slots.get(&PROMPT);
    page(
        t,
        "chat-prompt",
        "Prompt",
        "The home stage's field, and the last exchange above it.",
        vec![
            section(t, "section-empty", "One line: a capsule", pill(t, "prompt-empty", &st.empty, empty_of)),
            section(
                t,
                "section-grown",
                "Three lines: grown upward into a rounded box, with the same radius",
                pill(t, "prompt-grown", &st.grown, grown_of),
            ),
            section(t, "section-working", "Last turn, working", turn(t, "prompt-working", SHORT_MESSAGE, None)),
            section(
                t,
                "section-reply",
                "Last turn, with a reply: the bubble is cut at three lines, the reply at one",
                turn(t, "prompt-reply", MESSAGE, Some(REPLY)),
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Runtime;
    use sleipnir_shell::testing::{runtime_for, shown};
    use sleipnir_shell::views;

    const SETTLE: usize = 60;

    fn opened() -> Runtime<App> {
        let mut rt = runtime_for(App::new(&crate::DEF), true);
        rt.update(|s, _| views::open(s, "chat-prompt"));
        for _ in 0..SETTLE {
            rt.frame(1.0 / 60.0);
        }
        rt
    }

    fn of(rt: &Runtime<App>, key: &str) -> rune::ElementInfo {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("no element keyed {key}"))
    }

    #[test]
    fn gallery_chat_prompt_shows_two_pills_and_two_turns() {
        let rt = opened();
        for key in [
            "prompt-empty",
            "prompt-empty-text",
            "prompt-grown",
            "prompt-grown-text",
            "prompt-working",
            "prompt-working-bubble",
            "prompt-working-reply",
            "prompt-reply",
            "prompt-reply-bubble",
            "prompt-reply-reply",
        ] {
            assert!(shown(&rt, key), "{key} on the page");
        }
        assert_eq!(of(&rt, "prompt-working-reply").label.as_deref(), Some("Working"));
    }

    #[test]
    fn gallery_chat_prompt_the_three_line_pill_is_taller_than_the_empty_one() {
        let rt = opened();
        let (empty, grown) = (of(&rt, "prompt-empty").rect[3], of(&rt, "prompt-grown").rect[3]);
        assert!(grown > empty, "three lines {grown} are taller than none {empty}");
    }

    #[test]
    fn gallery_chat_prompt_the_long_turn_is_cut_with_an_ellipsis() {
        let rt = opened();
        let reply = of(&rt, "prompt-reply-reply").label.unwrap_or_default();
        assert_eq!(reply, REPLY, "the reply's name is every word, the cut is visual");
        assert!(sleipnir_shell::testing::has_text(&rt, "…"), "a cut shows its ellipsis");
    }
}
