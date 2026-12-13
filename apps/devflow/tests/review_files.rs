//! Review, retro and the bug route's file writes (S11, T13 unit A): the Diagnose and Retro rows
//! and `Status: done` in `FLOW.md`, through S6's safe write and without touching any other line,
//! and the review comments file.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use sleipnir_devflow::flow::build_files::Error;
use sleipnir_devflow::flow::doc::{FlowDoc, Status};
use sleipnir_devflow::flow::review::Comment;
use sleipnir_devflow::flow::review_files;

const FLOW: &str = include_str!("fixtures/flow/FLOW.md");

/// A fresh folder under the system temp folder, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-review-files-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The lines of `a` and `b` that differ, as `(a's, b's)`, for two texts of the same line count.
fn changed(a: &str, b: &str) -> Vec<(String, String)> {
    assert_eq!(a.lines().count(), b.lines().count(), "no line was added or removed");
    a.lines().zip(b.lines()).filter(|(x, y)| x != y).map(|(x, y)| (x.to_owned(), y.to_owned())).collect()
}

/// The fixture `FLOW.md` on an approved bug route: Diagnose to run, nothing started.
fn bug_route() -> String {
    FLOW.replace("Status: in progress", "Status: approved")
        .replace("| 2 | Diagnose | skip | nothing is broken | skipped | |", "| 2 | Diagnose | run | a bug | pending | |")
}

#[test]
fn devflow_review_diagnose_started_sets_status_and_the_diagnose_row_with_the_integration_pointer() {
    let tmp = Tmp::new();
    let path = tmp.write("FLOW.md", &bug_route());
    review_files::diagnose_started(tmp.path(), "export-csv").unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        changed(&bug_route(), &after),
        [
            ("Status: approved".into(), "Status: in progress".into()),
            (
                "| 2 | Diagnose | run | a bug | pending | |".into(),
                "| 2 | Diagnose | run | a bug | in progress | devflow/export-csv/integration |".into()
            ),
        ]
    );
    review_files::diagnose_done(tmp.path()).unwrap();
    let done = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        changed(&after, &done),
        [(
            "| 2 | Diagnose | run | a bug | in progress | devflow/export-csv/integration |".into(),
            "| 2 | Diagnose | run | a bug | done | devflow/export-csv/integration |".into()
        )]
    );
}

#[test]
fn devflow_review_retro_done_marks_the_retro_row_and_the_flow_done() {
    let tmp = Tmp::new();
    let crlf = FLOW.replace('\n', "\r\n");
    let path = tmp.write("FLOW.md", &crlf);
    review_files::retro_done(tmp.path()).unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        changed(&crlf, &after),
        [
            ("Status: in progress".into(), "Status: done".into()),
            ("| 11 | Retro | run | always | pending | |".into(), "| 11 | Retro | run | always | done | |".into()),
        ]
    );
    assert_eq!(after.matches("\r\n").count(), crlf.matches("\r\n").count(), "line endings kept");
    let doc = FlowDoc::parse(&after);
    assert_eq!(doc.status(), Some(Status::Done));
    assert!(review_files::retro_done(&tmp.path().join("missing")).is_err());
}

#[test]
fn devflow_review_comments_are_written_to_the_rounds_file() {
    let tmp = Tmp::new();
    let comments = [
        Comment { file: "src/a.rs".into(), line: 4, text: "use the helper".into() },
        Comment { file: "src/b.rs".into(), line: 9, text: "a\nb".into() },
    ];
    let first = review_files::write_comments(tmp.path(), 1, &comments).unwrap();
    assert_eq!(first, tmp.path().join("review-comments.md"));
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "- src/a.rs:4: use the helper\n- src/b.rs:9: a b\n");
    let second = review_files::write_comments(tmp.path(), 2, &comments[..1]).unwrap();
    assert_eq!(second, tmp.path().join("review-comments-2.md"));
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "- src/a.rs:4: use the helper\n");
    assert_eq!(std::fs::read_to_string(&first).unwrap().lines().count(), 2, "round 1's file is kept");
    let again = review_files::write_comments(tmp.path(), 2, &comments[1..]).unwrap();
    assert_eq!(std::fs::read_to_string(again).unwrap(), "- src/b.rs:9: a b\n", "replaced");
    let leftovers: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(leftovers.len(), 2, "no temp file left: {leftovers:?}");
}

#[test]
fn devflow_review_comments_are_never_written_through_a_symlink() {
    let tmp = Tmp::new();
    let target = tmp.write("elsewhere.md", "keep me\n");
    std::os::unix::fs::symlink(&target, tmp.path().join("review-comments.md")).unwrap();
    let comments = [Comment { file: "a".into(), line: 1, text: "x".into() }];
    let err = review_files::write_comments(tmp.path(), 1, &comments).unwrap_err();
    assert!(matches!(err, Error::NotRegular(_)), "{err:?}");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep me\n");
    assert!(review_files::write_comments(&tmp.path().join("missing"), 1, &comments).is_err(), "no flow folder");
}

#[test]
fn devflow_review_a_symlink_swapped_in_after_the_check_is_replaced_never_written_through() {
    let (tmp, outside) = (Tmp::new(), Tmp::new());
    let target = outside.write("elsewhere.md", "keep me\n");
    let link = tmp.path().join("review-comments.md");
    // The race: a symlink lands at the path after the comments' and the exports' check, before
    // their write (`durable::write_no_follow`, which both use).
    std::os::unix::fs::symlink(&target, &link).unwrap();
    sleipnir_settings::durable::write_no_follow(&link, b"- a:1: x\n").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep me\n", "the file outside is untouched");
    assert!(std::fs::symlink_metadata(&link).unwrap().is_file(), "the link is replaced by the file");
    assert_eq!(std::fs::read_to_string(&link).unwrap(), "- a:1: x\n");
}
