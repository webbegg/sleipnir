//! Spec and tickets (S9, T11): the ticket files in to-tickets' local template, the Blocked-by
//! grammar, cycles, and the flow view's Spec and Tickets tabs with their scenes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use rune::Runtime;
use sleipnir_devflow::flow::tickets::{self, Blockers, Ticket, Tickets};
use sleipnir_devflow::flows::{Tab, scenes};
use sleipnir_devflow::{DEF, STATE};
use sleipnir_shell::App;
use sleipnir_shell::testing::{has_text, runtime_for, shown, texts};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tickets");

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("devflow-tickets-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixtures() -> Tickets {
    Tickets::read(Path::new(FIXTURES))
}

/// A ticket numbered `number` with `title`, nothing else.
fn ticket(number: u32, title: &str, blocked_by: &str) -> Ticket {
    let text = format!("# {number:02}: {title}\n\n**What to build:** x\n\n**Blocked by:** {blocked_by}\n\n**Status:** ready-for-agent\n");
    tickets::parse(&format!("{number:02}-t.md"), &text).unwrap()
}

// --- parsing ---

#[test]
fn devflow_tickets_the_fixtures_parse() {
    let set = fixtures();
    assert!(set.unreadable.is_empty(), "{:?}", set.unreadable);
    let heads: Vec<(u32, &str, &str)> = set.list.iter().map(|t| (t.number, t.title.as_str(), t.status.as_str())).collect();
    assert_eq!(
        heads,
        [
            (1, "Write the report table as CSV", "done"),
            (2, "Add an Export CSV button", "ready-for-agent"),
            (3, "Keep the filters in the export", "ready-for-agent"),
            (4, "Export large reports in the background", "ready-for-agent"),
        ]
    );
    let first = &set.list[0];
    assert_eq!(first.file, "01-csv-writer.md");
    assert!(first.what.starts_with("The report table can be written as CSV (RFC 4180)"), "{}", first.what);
    assert!(first.what.ends_with("quoted."), "the whole paragraph: {}", first.what);
    assert_eq!(first.blocked_by, "None (can start immediately)");
    let criteria: Vec<(bool, &str)> = set.list[0].criteria.iter().map(|c| (c.done, c.text.as_str())).collect();
    assert_eq!(
        criteria,
        [
            (true, "A cell with a comma, a quote or a line break is quoted, its quotes doubled"),
            (true, "The header row names the visible columns, in their order")
        ]
    );
    assert_eq!(set.list[2].criteria.len(), 3);
    assert!(set.list[2].criteria.iter().all(|c| !c.done));
    assert_eq!(set.list[3].blocked_by, "add an export CSV button, Streaming writer");
}

#[test]
fn devflow_tickets_a_heading_without_its_number_and_a_paragraph_over_lines() {
    let t = tickets::parse("07-plain.md", "# Plain title\n\n**What to build:** one\ntwo\n\n**Blocked by:**   02  \n**Status:** ready-for-agent\n\n- [X] Big x\n- [ ] small\n* [ ] star\n").unwrap();
    assert_eq!((t.number, t.title.as_str(), t.what.as_str(), t.blocked_by.as_str()), (7, "Plain title", "one two", "02"));
    assert_eq!(t.criteria.iter().map(|c| c.done).collect::<Vec<_>>(), [true, false, false]);
    // The file's number wins over a heading that says another.
    let t = tickets::parse("08-x.md", "# 09: Other\n").unwrap();
    assert_eq!((t.number, t.title.as_str(), t.blocked_by.as_str(), t.status.as_str()), (8, "Other", "", ""));
}

#[test]
fn devflow_tickets_files_that_are_not_tickets_are_listed_not_parsed() {
    let tmp = Tmp::new();
    tmp.write("01-ok.md", "# 01: Fine\n\n**Blocked by:** None\n");
    tmp.write("notes.md", "# Notes\n");
    tmp.write("02-empty.md", "no heading here\n");
    tmp.write("03-other.txt", "# 03: Not markdown\n");
    std::fs::create_dir(tmp.path().join("04-folder.md")).unwrap();
    let set = Tickets::read(tmp.path());
    assert_eq!(set.list.iter().map(|t| t.number).collect::<Vec<_>>(), [1]);
    assert_eq!(set.unreadable, ["02-empty.md", "notes.md"], "sorted by name; .txt files and folders are not looked at");
    // No issues folder: no tickets, nothing unreadable.
    let none = Tickets::read(&tmp.path().join("missing"));
    assert!(none.list.is_empty() && none.unreadable.is_empty());
}

#[test]
fn devflow_tickets_two_tickets_with_one_number_are_a_warning() {
    let tmp = Tmp::new();
    tmp.write("01-a.md", "# 01: A\n");
    tmp.write("01-b.md", "# 01: B\n");
    tmp.write("02-c.md", "# 02: C\n\n**Blocked by:** 01\n");
    let set = Tickets::read(tmp.path());
    assert_eq!(set.duplicates, [1]);
    assert_eq!(set.list.len(), 3, "both are listed");
}

// --- the Blocked-by grammar ---

#[test]
fn devflow_tickets_blocked_by_grammar_as_table() {
    let list = vec![
        ticket(1, "Write the report table as CSV", "None"),
        ticket(2, "Add an Export CSV button", "01"),
        ticket(3, "Keep the filters, as set", "01"),
        ticket(12, "Twelve", "None"),
    ];
    let b =
        |tickets: &[u32], unmatched: &[&str]| Blockers { tickets: tickets.to_vec(), unmatched: unmatched.iter().map(|s| s.to_string()).collect() };
    let table: &[(&str, Blockers)] = &[
        ("None (can start immediately)", b(&[], &[])),
        ("None", b(&[], &[])),
        ("none yet", b(&[], &[])),
        ("", b(&[], &[])),
        ("01", b(&[1], &[])),
        ("1", b(&[1], &[])),
        ("#02", b(&[2], &[])),
        ("# 2", b(&[2], &[])),
        ("02-export-button", b(&[2], &[])),
        ("02: Add an Export CSV button", b(&[2], &[])),
        ("12", b(&[12], &[])),
        ("01, #02", b(&[1, 2], &[])),
        ("01,02, 01", b(&[1, 2], &[])),
        ("add an export csv button", b(&[2], &[])),
        ("  Write the report table as CSV.  ", b(&[1], &[])),
        ("\"Add an Export CSV button\"", b(&[2], &[])),
        ("Keep the filters, as set", b(&[3], &[])),
        ("01, Keep the filters, as set", b(&[1, 3], &[])),
        ("07", b(&[], &["07"])),
        ("#09, 01", b(&[1], &["#09"])),
        ("Streaming writer", b(&[], &["Streaming writer"])),
        ("01 and 02", b(&[], &["01 and 02"])),
        ("01, , 02", b(&[1, 2], &[])),
    ];
    for (raw, want) in table {
        assert_eq!(&tickets::blockers(raw, &list), want, "{raw:?}");
    }
    assert!(!b(&[], &[]).is_blocked());
    assert!(b(&[1], &[]).is_blocked());
    assert!(b(&[], &["x"]).is_blocked(), "an item that matches nothing keeps the ticket blocked");
}

#[test]
fn devflow_tickets_the_fixtures_edges_with_an_unmatched_item() {
    let set = fixtures();
    let edges: Vec<(u32, Vec<u32>, Vec<String>)> =
        set.list.iter().zip(&set.blockers).map(|(t, b)| (t.number, b.tickets.clone(), b.unmatched.clone())).collect();
    assert_eq!(edges, [(1, vec![], vec![]), (2, vec![1], vec![]), (3, vec![1, 2], vec![]), (4, vec![2], vec!["Streaming writer".to_owned()]),]);
    assert!(set.blockers[3].is_blocked());
    assert_eq!(set.blocks(1), [2, 3]);
    assert_eq!(set.blocks(2), [3, 4]);
    assert!(set.blocks(4).is_empty());
    assert!(set.cycles.is_empty());
}

#[test]
fn devflow_tickets_blocked_by_edge_cases_as_table() {
    let list = vec![
        ticket(1, "Add button", "None"),
        ticket(2, "Parse, validate", "None"),
        ticket(3, "2-factor", "None"),
        ticket(4, "404", "None"),
        ticket(5, "Nonexistent id handling", "None"),
    ];
    let b =
        |tickets: &[u32], unmatched: &[&str]| Blockers { tickets: tickets.to_vec(), unmatched: unmatched.iter().map(|s| s.to_string()).collect() };
    let table: &[(&str, Blockers)] = &[
        // `NN: <title>` with a comma in the title: one item.
        ("02: Parse, validate", b(&[2], &[])),
        ("01, 02: Parse, validate", b(&[1, 2], &[])),
        // `None` is a word: a title that starts with it is a title.
        ("Nonexistent id handling", b(&[5], &[])),
        ("None-blocking cleanup", b(&[], &["None-blocking cleanup"])),
        ("None.", b(&[], &[])),
        ("NONE (can start immediately)", b(&[], &[])),
        // A title that looks like a number is that ticket's title.
        ("2-factor", b(&[3], &[])),
        ("404", b(&[4], &[])),
        ("03-two-factor", b(&[3], &[])),
        // `NN: <title>` whose number is missing stays unmatched, even when the title exists.
        ("09: Add button", b(&[], &["09: Add button"])),
        // `NN (<title>)`, as a live run's planner wrote it: the number, whatever the title says.
        ("01 (Add button)", b(&[1], &[])),
        ("02 (Parse, validate)", b(&[2], &[])),
        ("01 (Add button), 02 (Parse, validate)", b(&[1, 2], &[])),
        ("09 (Add button)", b(&[], &["09 (Add button)"])),
        ("01 (unclosed", b(&[], &["01 (unclosed"])),
        // A note that names another ticket's number (a standalone number) is not read as the
        // first ticket alone: the item stays unmatched, so the ticket stays blocked.
        ("01 (and 02)", b(&[], &["01 (and 02)"])),
        ("01 (after 03)", b(&[], &["01 (after 03)"])),
        ("01 (see #4)", b(&[], &["01 (see #4)"])),
        ("01 (Add button, after 02)", b(&[], &["01 (Add button", "after 02)"])),
        // Words only, its own number, a number in a word, or a number that is no ticket: ticket 01.
        ("01 (Strict argument parsing)", b(&[1], &[])),
        ("01 (ticket 1)", b(&[1], &[])),
        ("01 (v2 API)", b(&[1], &[])),
        ("01 (step 9 of the plan)", b(&[1], &[])),
        // One unmatched item named twice is one warning.
        ("Streaming, Streaming", b(&[], &["Streaming"])),
    ];
    for (raw, want) in table {
        assert_eq!(&tickets::blockers(raw, &list), want, "{raw:?}");
    }
}

#[test]
fn devflow_tickets_parsing_survives_lists_paragraphs_fences_bom_and_crlf() {
    // Blocked by as a list on the lines under it.
    let t = tickets::parse("03-x.md", "# 03: X\n\n**Blocked by:**\n- 01\n- #02\n\n**Status:** ready-for-agent\n").unwrap();
    assert_eq!(t.blocked_by, "01, #02");
    // What to build over two paragraphs, up to the next field.
    let t = tickets::parse("04-x.md", "# 04: X\n\n**What to build:** one\ntwo\n\nthree\n\n**Blocked by:** None\n").unwrap();
    assert_eq!(t.what, "one two\n\nthree");
    // A heading, a field or a criterion inside a code fence is an example, not the ticket's.
    let text = "```\n# build\n**Status:** fake\n- [ ] fake\n```\n# 05: Real\n\n**Status:** ready-for-agent\n\n- [ ] real\n";
    let t = tickets::parse("05-x.md", text).unwrap();
    assert_eq!((t.title.as_str(), t.status.as_str(), t.criteria.len()), ("Real", "ready-for-agent", 1));
    // A byte order mark and CRLF line endings.
    let t = tickets::parse("06-x.md", "\u{feff}# 06: Bom\r\n\r\n**Blocked by:** 01\r\n\r\n- [x] done\r\n").unwrap();
    assert_eq!((t.title.as_str(), t.blocked_by.as_str(), t.criteria.len(), t.criteria[0].done), ("Bom", "01", 1, true));
}

#[test]
fn devflow_tickets_a_field_label_matches_in_any_case_and_with_its_colon_outside_the_bold() {
    let t = tickets::parse("07-x.md", "# 07: X\n\n**Blocked By:** 01\n\n**status:** done\n").unwrap();
    assert_eq!((t.blocked_by.as_str(), t.status.as_str()), ("01", "done"));
    let t = tickets::parse("08-x.md", "# 08: X\n\n**What to build**: one\n**Blocked by**: 01, 02\n**Status**: ready-for-agent\n").unwrap();
    assert_eq!((t.what.as_str(), t.blocked_by.as_str(), t.status.as_str()), ("one", "01, 02", "ready-for-agent"));
}

#[test]
fn devflow_tickets_a_symlink_or_a_huge_file_is_not_read_as_a_ticket() {
    let tmp = Tmp::new();
    tmp.write("01-ok.md", "# 01: Fine\n");
    let target = tmp.path().join("elsewhere.txt");
    std::fs::write(&target, "# 02: Secret\n").unwrap();
    std::os::unix::fs::symlink(&target, tmp.path().join("02-link.md")).unwrap();
    tmp.write("03-huge.md", &format!("# 03: Huge\n{}", "x".repeat(tickets::MAX_BYTES as usize)));
    let set = Tickets::read(tmp.path());
    assert_eq!(set.list.iter().map(|t| t.number).collect::<Vec<_>>(), [1]);
    assert_eq!(set.unreadable, ["02-link.md", "03-huge.md"]);
}

#[test]
fn devflow_tickets_lookups_for_the_board() {
    let set = fixtures();
    assert_eq!(set.get(3).map(|t| t.title.as_str()), Some("Keep the filters in the export"));
    assert!(set.get(9).is_none());
    assert_eq!(set.blockers_of(3).map(|b| b.tickets.clone()), Some(vec![1, 2]));
    assert!(set.get(1).unwrap().is_done() && !set.get(2).unwrap().is_done());
    assert_eq!(tickets::DONE, "done");
}

// --- cycles ---

#[test]
fn devflow_tickets_cycle_detection() {
    /// (name, each ticket and what blocks it, the cycles found)
    type Case<'a> = (&'a str, &'a [(u32, &'a [u32])], &'a [&'a [u32]]);
    let table: &[Case] = &[
        ("none", &[(1, &[]), (2, &[1]), (3, &[1, 2])], &[]),
        ("two block each other", &[(1, &[]), (2, &[3]), (3, &[2])], &[&[2, 3]]),
        ("a ring of three, and a pair", &[(1, &[3]), (2, &[1]), (3, &[2]), (4, &[5]), (5, &[4]), (6, &[4])], &[&[1, 2, 3], &[4, 5]]),
        ("blocked by itself", &[(1, &[1]), (2, &[1])], &[&[1]]),
        ("an edge to a missing ticket", &[(1, &[9]), (2, &[1])], &[]),
    ];
    for (name, edges, want) in table {
        let edges: Vec<(u32, Vec<u32>)> = edges.iter().map(|(n, to)| (*n, to.to_vec())).collect();
        let want: Vec<Vec<u32>> = want.iter().map(|c| c.to_vec()).collect();
        assert_eq!(tickets::cycles(&edges), want, "{name}");
    }
}

#[test]
fn devflow_tickets_a_set_with_a_cycle_says_which() {
    let tmp = Tmp::new();
    tmp.write("01-a.md", "# 01: A\n\n**Blocked by:** None\n");
    tmp.write("02-b.md", "# 02: B\n\n**Blocked by:** 03\n");
    tmp.write("03-c.md", "# 03: C\n\n**Blocked by:** B\n");
    assert_eq!(Tickets::read(tmp.path()).cycles, [vec![2, 3]]);
}

// --- the flow view ---

fn scene(f: fn(&mut App)) -> Runtime<App> {
    let mut rt = runtime_for(App::new(&DEF), true);
    rt.update(|s, _| f(s));
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

#[test]
fn devflow_tickets_scene_lists_every_ticket_with_its_edges() {
    let rt = scene(scenes::tickets);
    for key in [
        "devflow-flow-tabs",
        "devflow-tickets",
        "devflow-tickets-01",
        "devflow-tickets-02",
        "devflow-tickets-03",
        "devflow-tickets-04",
        "devflow-tickets-04-unmatched",
    ] {
        assert!(shown(&rt, key), "{key}: {:?}", texts(&rt));
    }
    for text in [
        "Write the report table as CSV",
        "No blockers",
        "Blocked by 01, 02",
        "Blocks 03, 04",
        "\"Streaming writer\" matches no ticket, so this one stays blocked",
        "Ready to build",
    ] {
        assert!(has_text(&rt, text), "{text}: {:?}", texts(&rt));
    }
    assert!(!shown(&rt, "devflow-tickets-cycle-0"), "the fixtures have no cycle");
    assert!(!shown(&rt, "devflow-session-composer"), "the Tickets tab shows instead of the session");
}

#[test]
fn devflow_tickets_a_cycle_shows_a_warning_in_the_list() {
    let mut rt = scene(scenes::tickets);
    let tmp = Tmp::new();
    tmp.write("01-a.md", "# 01: A\n\n**Blocked by:** 02\n");
    tmp.write("02-b.md", "# 02: B\n\n**Blocked by:** 01\n");
    let set = Tickets::read(tmp.path());
    rt.update(move |s, _| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.flows.plans.get_mut(&scenes::key()).unwrap().tickets = set;
    });
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(shown(&rt, "devflow-tickets-cycle-0"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "These tickets block each other: 01 → 02 → 01"), "{:?}", texts(&rt));
}

#[test]
fn devflow_tickets_scene_shows_the_spec_as_prose() {
    let rt = scene(scenes::spec);
    assert!(shown(&rt, "devflow-spec"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "Export the report table as CSV"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "Out of scope"), "headings show as text, not as markdown: {:?}", texts(&rt));
    assert!(!texts(&rt).iter().any(|t| t.contains("## ")), "no raw markdown");
}

#[test]
fn devflow_tickets_tabs_show_only_with_a_spec_or_tickets() {
    // The route approval has neither: no tabs, the session as before.
    let rt = scene(scenes::route_approval);
    assert!(!shown(&rt, "devflow-flow-tabs"));
    // A spec only: the tabs show, Tickets without a count.
    let mut rt = scene(scenes::spec);
    assert!(shown(&rt, "devflow-flow-tabs"));
    rt.update(|s, _| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.flows.tab = Tab::Session;
    });
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(!shown(&rt, "devflow-spec"));
    assert!(shown(&rt, "devflow-flow-session") || shown(&rt, "devflow-flow-open-session"), "{:?}", texts(&rt));
}

#[test]
fn devflow_tickets_opening_a_flow_shows_its_session_first() {
    let mut rt = scene(scenes::tickets);
    rt.update(|s, _| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.flows.open(&mut st.sessions, scenes::key());
    });
    assert_eq!(rt.state.kernel.slots.get(&STATE).flows.tab, Tab::Session);
}

#[test]
fn devflow_tickets_a_plan_reads_the_spec_and_the_issues() {
    let tmp = Tmp::new();
    std::fs::create_dir(tmp.path().join("issues")).unwrap();
    std::fs::write(tmp.path().join("issues/01-a.md"), "# 01: A\n").unwrap();
    let plan = tickets::Plan::read(tmp.path());
    assert!(plan.spec.is_none() && plan.tickets.list.len() == 1);
    tmp.write("spec.md", "# Spec\n");
    assert_eq!(tickets::Plan::read(tmp.path()).spec.as_deref(), Some("# Spec\n"));
    assert!(!tickets::Plan::read(&tmp.path().join("nope")).has_any());
}
