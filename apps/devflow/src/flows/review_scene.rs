//! The `flow-review` scene (S11), from fixtures and never from a live server or git: the flow
//! `export-csv` after every ticket merged and its code review went Idle, on its review screen:
//! the integration branch's diff (canned text, as `git diff` writes it) with one line comment.

use sleipnir_editor::diff::{LineRange, LineRef, Side};
use sleipnir_shell::{App, views};
use sleipnir_ui::content::diff::parse_patch;

use super::review::{Load, Review};
use super::scenes::key;
use crate::config::Role;
use crate::flow::doc::FlowDoc;
use crate::flow::triage::Kind;
use crate::home;
use crate::session::saved::{FlowRecord, Phase, SessionRecord, TicketRecord, TicketState};
use crate::session::{RunState, SessionUi};
use crate::state::STATE;

const ROUTING: &str = include_str!("../../tests/fixtures/flow/routing.md");

/// The integration branch's diff against the base sha.
pub const DIFF: &str = "diff --git a/src/report/export.rs b/src/report/export.rs
new file mode 100644
index 0000000..3b18e51
--- /dev/null
+++ b/src/report/export.rs
@@ -0,0 +1,9 @@
+use crate::report::{Filters, Table};
+
+/// The report table as CSV, with the filters the user set.
+pub fn export_csv(table: &Table, filters: &Filters) -> String {
+    let rows = table.rows().filter(|r| filters.keep(r));
+    let mut out = table.header().join(\",\") + \"\\n\";
+    rows.for_each(|r| out.push_str(&(r.join(\",\") + \"\\n\")));
+    out
+}
diff --git a/src/report/mod.rs b/src/report/mod.rs
index 9a1c0de..5d2e7f4 100644
--- a/src/report/mod.rs
+++ b/src/report/mod.rs
@@ -1,4 +1,5 @@
+pub mod export;
 pub mod filters;
 pub mod table;
 
 pub use filters::Filters;
";

/// The line the scene's comment is on, in `src/report/export.rs`.
const COMMENTED_LINE: u32 = 7;

/// The comment.
const COMMENT: &str = "Quote fields that hold a comma or a quote (RFC 4180).";

/// The review screen, with one comment.
pub fn review(s: &mut App) {
    views::open(s, home::VIEW);
    let key = key();
    let st = s.kernel.slots.get_mut(&STATE);
    let session = |id: &str, role: Role, ticket: Option<&str>| SessionRecord {
        id: id.into(),
        role,
        dir: key.0.clone(),
        ticket: ticket.map(Into::into),
        state: "idle".into(),
    };
    let flow = FlowRecord {
        project: key.0.clone(),
        slug: key.1.clone(),
        kind: Some(Kind::Feature),
        base_branch: "main".into(),
        base_sha: "4f1c2ab9d0e3".into(),
        integration_branch: Some("devflow/export-csv/integration".into()),
        phase: Phase::Review,
        tickets: vec![TicketRecord { id: "t01".into(), state: TicketState::Done, reason: None }],
        sessions: vec![
            session("scene-research", Role::Research, None),
            session("scene-planning", Role::Planning, None),
            session("scene-t01", Role::Implementer, Some("t01")),
            session("scene-review", Role::CodeReview, None),
        ],
        ..FlowRecord::default()
    };
    for record in &flow.sessions {
        let label = format!("{} · {}", record.ticket.as_deref().unwrap_or(&key.1), record.role.key());
        let mut ui = SessionUi::new(&record.id, record.role, &label);
        ui.state = RunState::Idle;
        st.sessions.add(ui);
    }
    st.sessions.saved.flows.push(flow);
    st.flows.docs.insert(key.clone(), FlowDoc::parse(ROUTING));
    let mut review = Review { load: Load::Loaded, ..Review::default() };
    review.diff.set_files(parse_patch(DIFF));
    review.comments.add(LineRange::line(0, LineRef::new(Side::New, COMMENTED_LINE)), COMMENT);
    review.sync();
    st.flows.reviews.insert(key.clone(), review);
    st.flows.open(&mut st.sessions, key);
}
