use serde_json::{Value, json};

use super::{Block, Card, Chip, Figure};

const EVERY: &str = include_str!("../../fixtures/every-block.json");

fn every() -> Value {
    serde_json::from_str(EVERY).unwrap()
}

fn parse(v: &Value) -> Result<Card, String> {
    Card::parse(&v.to_string()).map_err(|e| e.to_string())
}

fn refused(v: &Value, needle: &str) {
    match parse(v) {
        Ok(_) => panic!("accepted, wanted a refusal naming {needle:?}"),
        Err(e) => assert!(e.contains(needle), "refusal {e:?} does not name {needle:?}"),
    }
}

fn block_mut<'a>(v: &'a mut Value, id: &str) -> &'a mut Value {
    v["blocks"].as_array_mut().unwrap().iter_mut().find(|b| b["id"] == id).unwrap()
}

#[test]
fn studio_card_doc_round_trips_every_block_kind() {
    let card = parse(&every()).unwrap();
    let kinds: Vec<&str> = card
        .blocks
        .iter()
        .map(|b| match b {
            Block::Answer { .. } => "answer",
            Block::Paragraph { .. } => "paragraph",
            Block::Figure { figure, .. } => match figure {
                Figure::Bars { .. } => "bars",
                Figure::Chart { .. } => "chart",
                Figure::Table { .. } => "table",
                Figure::Diff { .. } => "diff",
                Figure::Code { .. } => "code",
                Figure::Pictures { .. } => "pictures",
            },
            Block::Details { .. } => "details",
            Block::Question { .. } => "question",
        })
        .collect();
    for k in ["answer", "paragraph", "bars", "chart", "table", "diff", "code", "pictures", "details", "question"] {
        assert!(kinds.contains(&k), "fixture lacks {k}");
    }
    let back = serde_json::to_value(&card).unwrap();
    assert_eq!(back, every(), "serialising the parsed card gives the fixture back");
    assert_eq!(parse(&back).unwrap(), card);
}

#[test]
fn studio_card_doc_refuses_unknown_fields_by_name() {
    let mut v = every();
    v["colour"] = json!("red");
    refused(&v, "colour");
    let mut v = every();
    block_mut(&mut v, "lead")["tone"] = json!("loud");
    refused(&v, "tone");
    let mut v = every();
    v["facts"]["reference"]["branch"] = json!("main");
    refused(&v, "branch");
}

/// A broken document: what is wrong, how to break the fixture, and what the refusal names.
type Breakage = (&'static str, Box<dyn Fn(&mut Value)>, &'static str);

#[test]
fn studio_card_doc_refuses_broken_references() {
    let rows: Vec<Breakage> = vec![
        ("duplicate block id", Box::new(|v| block_mut(v, "why")["id"] = json!("lead")), "lead"),
        ("revision.new unknown", Box::new(|v| v["revision"]["new"] = json!(["nope"])), "nope"),
        ("revision.number 1", Box::new(|v| v["revision"]["number"] = json!(1)), "revision"),
        ("two primaries", Box::new(|v| v["actions"][1]["primary"] = json!(true)), "primary"),
        ("duplicate action id", Box::new(|v| v["actions"][1]["id"] = json!("go")), "go"),
        ("single without options", Box::new(|v| block_mut(v, "pick").as_object_mut().unwrap().remove("options").map(drop).unwrap_or(())), "pick"),
        ("multi without options", Box::new(|v| block_mut(v, "also").as_object_mut().unwrap().remove("options").map(drop).unwrap_or(())), "also"),
        ("text with options", Box::new(|v| block_mut(v, "note")["options"] = json!([{ "id": "x", "label": "X" }])), "note"),
        ("duplicate option id", Box::new(|v| block_mut(v, "pick")["options"][1]["id"] = json!("wait")), "wait"),
        ("recommended unknown option", Box::new(|v| block_mut(v, "pick")["recommended"] = json!(["nope"])), "nope"),
        ("two recommended on single", Box::new(|v| block_mut(v, "pick")["recommended"] = json!(["wait", "stub"])), "pick"),
        (
            "question inside details",
            Box::new(|v| block_mut(v, "more")["blocks"][0] = json!({"type": "question", "label": "?", "kind": "text"})),
            "question",
        ),
        (
            "details inside details",
            Box::new(|v| block_mut(v, "more")["blocks"][0] = json!({"type": "details", "summary": "s", "blocks": []})),
            "details",
        ),
        ("id inside details", Box::new(|v| block_mut(v, "more")["blocks"][0]["id"] = json!("inner")), "id"),
        ("single with no options", Box::new(|v| block_mut(v, "pick")["options"] = json!([])), "`pick` has no options"),
        ("multi with no options", Box::new(|v| block_mut(v, "also")["options"] = json!([])), "`also` has no options"),
        ("ragged chart", Box::new(|v| block_mut(v, "trend")["figure"]["series"][0]["values"] = json!([1.0])), "`trend`"),
        ("ragged table", Box::new(|v| block_mut(v, "options")["figure"]["rows"][1] = json!(["only one"])), "`options`"),
        ("revision.new twice", Box::new(|v| v["revision"]["new"] = json!(["why", "why"])), "`why`"),
        ("zero-width picture", Box::new(|v| block_mut(v, "shots")["figure"]["items"][0]["width"] = json!(0)), "`login-before`"),
        ("zero-height picture", Box::new(|v| block_mut(v, "shots")["figure"]["items"][2]["height"] = json!(0)), "`login-new`"),
        ("picture named twice", Box::new(|v| block_mut(v, "shots")["figure"]["items"][1]["image"] = json!("login-before")), "`login-before` twice"),
        ("file pr_url", Box::new(|v| v["facts"]["reference"]["pr_url"] = json!("file:///etc/passwd")), "pr_url"),
        ("javascript pr_url", Box::new(|v| v["facts"]["reference"]["pr_url"] = json!("javascript:alert(1)")), "pr_url"),
    ];
    for (what, change, needle) in rows {
        let mut v = every();
        change(&mut v);
        match parse(&v) {
            Ok(_) => panic!("{what}: accepted"),
            Err(e) => assert!(e.contains(needle), "{what}: refusal {e:?} does not name {needle:?}"),
        }
    }
}

fn past() -> Value {
    let mut v = every();
    v["outcome"] = json!({
        "answers": { "pick": ["wait"], "also": ["retry", "log"], "note": "Ship it today" },
        "chosen": "go",
        "at": "Nov 18, 4:50 PM"
    });
    v
}

#[test]
fn studio_card_doc_outcome_round_trips_and_is_checked() {
    let card = parse(&past()).unwrap();
    let outcome = card.outcome.as_ref().unwrap();
    assert_eq!(outcome.chosen, "go");
    assert_eq!(outcome.at, "Nov 18, 4:50 PM");
    assert_eq!(serde_json::to_value(&card).unwrap(), past());

    let rows: Vec<(&str, Value, &str)> = vec![
        ("unknown question", json!({ "ghost": ["wait"] }), "ghost"),
        ("unknown option", json!({ "pick": ["nope"] }), "nope"),
        ("string to single", json!({ "pick": "wait" }), "pick"),
        ("list to text", json!({ "note": ["a"] }), "note"),
        ("two options to single", json!({ "pick": ["wait", "stub"] }), "pick"),
        ("no option to single", json!({ "pick": [] }), "`pick`"),
        ("no option to multi", json!({ "also": [] }), "`also`"),
        ("one option twice", json!({ "also": ["retry", "retry"] }), "`retry`"),
    ];
    for (what, answers, needle) in rows {
        let mut v = past();
        v["outcome"]["answers"] = answers;
        match parse(&v) {
            Ok(_) => panic!("{what}: accepted"),
            Err(e) => assert!(e.contains(needle), "{what}: refusal {e:?} does not name {needle:?}"),
        }
    }
    let mut v = past();
    v["outcome"]["chosen"] = json!("vanish");
    refused(&v, "vanish");
}

#[test]
fn studio_card_doc_chip_is_derived() {
    let base = |author: &str, actions: Value| {
        let mut v = json!({ "id": "c", "title": "T", "author": author, "blocks": [{ "id": "a", "type": "answer", "text": "x" }] });
        if !actions.is_null() {
            v["actions"] = actions;
        }
        parse(&v).unwrap().chip()
    };
    let go = json!([{ "id": "go", "label": "Go" }]);
    let rows = [
        ("crewmate", go.clone(), Chip::Decision),
        ("first_mate", go.clone(), Chip::Decision),
        ("crewmate", Value::Null, Chip::Note),
        ("first_mate", Value::Null, Chip::Note),
        ("app", Value::Null, Chip::Attention),
        ("app", go, Chip::Attention),
    ];
    for (author, actions, want) in rows {
        assert_eq!(base(author, actions.clone()), want, "{author} with {actions}");
    }
}

/// Reading a card through serde checks it as `Card::parse` does: there is one way in.
#[test]
fn studio_card_doc_serde_checks_too() {
    let mut v = every();
    block_mut(&mut v, "why")["id"] = json!("lead");
    let e = serde_json::from_value::<Card>(v.clone()).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(e.contains("`lead` is used twice"), "from_value accepted or misnamed: {e:?}");
    let e = serde_json::from_str::<Card>(&v.to_string()).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(e.contains("`lead` is used twice"), "from_str accepted or misnamed: {e:?}");
    assert!(serde_json::from_value::<Card>(every()).is_ok());
}

#[test]
fn studio_card_doc_https_pr_url_is_kept() {
    for url in ["https://github.com/o/r/pull/1", "http://localhost:3000/pr/1"] {
        let mut v = every();
        v["facts"]["reference"]["pr_url"] = json!(url);
        assert!(parse(&v).is_ok(), "{url}");
    }
}

#[test]
fn studio_card_doc_first_card_has_no_revision() {
    let v = json!({ "id": "c", "title": "T", "author": "crewmate", "blocks": [] });
    let card = parse(&v).unwrap();
    assert!(card.revision.is_none());
    assert_eq!(serde_json::to_value(&card).unwrap(), v);
}
