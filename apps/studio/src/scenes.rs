//! Studio's `--snap` scenes: the stage, each with its fixture cards.

use rune::TextEdit;
use sleipnir_shell::{App, Scene, views};

use crate::fixtures;
use crate::home::VIEW;
use crate::state::{STATE, State, Turn};

/// The last turn the `typing` scene shows above its draft.
const LAST_PROMPT: &str = "Make the login test stop failing on CI, and tell me what you change before you merge anything.";
const LAST_REPLY: &str = "Done: the callback now sets the cookie before it redirects, and the test waits for it.";
/// Three lines of draft.
const DRAFT: &str = "Next, look at the logout flow.\nIt keeps the session cookie after sign-out.\nFix that the same way.";

/// Named starting states for `--snap out.png --scene NAME`.
pub const SCENES: &[Scene] = &[
    ("empty", |s| stage(s, &[], |_| {})),
    ("note", |s| stage(s, &["note"], |_| {})),
    ("decision", |s| stage(s, &["decision"], |_| {})),
    ("merge", |s| stage(s, &["merge"], |_| {})),
    ("revised", |s| stage(s, &["revised"], |_| {})),
    // Three cards: the first shown, the second looked at, and the third still unread ("1 new").
    ("stack", |s| {
        stage(s, &["note", "attention", "summary"], |st| {
            st.stack.page_next();
            st.stack.page_prev();
        })
    }),
    ("past", |s| stage(s, &["past"], |_| {})),
    ("typing", |s| {
        stage(s, &[], |st| {
            st.last = Some(Turn { prompt: LAST_PROMPT.into(), reply: Some(LAST_REPLY.into()) });
            st.draft = TextEdit::new(DRAFT);
        })
    }),
];

/// The home view with `cards` on the stage in order, then `more` applied to the state.
fn stage(s: &mut App, cards: &[&str], more: impl FnOnce(&mut State)) {
    views::open(s, VIEW);
    let st = s.kernel.slots.get_mut(&STATE);
    *st = State::default();
    for name in cards {
        if let Some(card) = fixtures::card(name) {
            st.arrive(card);
        }
    }
    more(st);
}
