use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::{ID, NAME, register, tokens};

/// OpenCode's token file: the keys every theme lays its own over.
const BASE: &str = include_str!("../../../sleipnir-ui/assets/theme.json");

/// The families: calm accent, hot and danger, exempt from the neutral rules.
const FAMILY: &[&str] = &[
    "text-text-accent",
    "text-text-code-accent",
    "icon-icon-accent",
    "border-border-focus",
    "state-fg-success",
    "state-fg-info",
    "text-text-accent-hover",
    "icon-icon-accent-hover",
    "background-bg-accent",
    "state-bg-success",
    "state-bg-info",
    "state-border-success",
    "state-border-info",
    "state-fg-warning",
    "state-bg-warning",
    "state-border-warning",
    "state-fg-danger",
    "state-bg-danger",
    "state-border-danger",
];

/// Code and diff keys in a family (the rest of `syntax-*` is grey).
const CODE_COLOURED: &[&str] =
    &["syntax-diff-add", "syntax-diff-delete", "syntax-keyword", "syntax-type", "syntax-string", "syntax-constant", "syntax-primitive"];
const CODE_GREY: &[&str] = &["syntax-comment", "syntax-property", "syntax-variable", "syntax-operator", "syntax-punctuation"];

/// Keys the palette reads outside the four prefixes.
const EXTRA_BACKGROUNDS: &[&str] = &["background-stronger", "surface-raised-stronger-non-alpha", "surface-raised-base-hover"];
const EXTRA_GREYS: &[&str] = &["text-strong", "text-stronger", "text-weak", "text-base", "icon-base", "icon-interactive-base"];

fn rgb(v: &Value) -> (i32, i32, i32) {
    let s = v.as_str().unwrap_or_else(|| panic!("not a string: {v}"));
    let h = s.strip_prefix('#').unwrap_or_else(|| panic!("not hex: {s}"));
    assert!(h.len() == 6 || h.len() == 8, "not 6 or 8 hex digits: {s}");
    let ch = |i: usize| i32::from_str_radix(&h[i..i + 2], 16).unwrap_or_else(|e| panic!("{s}: {e}"));
    (ch(0), ch(2), ch(4))
}

fn spread((r, g, b): (i32, i32, i32)) -> i32 {
    r.max(g).max(b) - r.min(g).min(b)
}

/// Every key with one of the four neutral prefixes in OpenCode's file, less the family ones.
fn prefixed_neutral_keys() -> BTreeSet<String> {
    let base: Map<String, Value> = serde_json::from_str::<Value>(BASE).unwrap()["dark"].as_object().unwrap().clone();
    base.keys()
        .filter(|k| ["background-bg-", "text-text-", "border-border-", "icon-icon-"].iter().any(|p| k.starts_with(p)))
        .filter(|k| !FAMILY.contains(&k.as_str()))
        .cloned()
        .collect()
}

fn is_background(k: &str) -> bool {
    k.starts_with("background-") || k.starts_with("surface-")
}

#[test]
fn studio_theme_is_listed_after_register() {
    register();
    let all = sleipnir_ui::themes::all();
    let void = all.iter().find(|t| t.id == ID).expect("void is listed");
    assert_eq!(void.name, NAME);
}

#[test]
fn studio_theme_sets_every_family_code_and_neutral_key_in_both_modes() {
    let want: BTreeSet<String> = FAMILY
        .iter()
        .chain(CODE_COLOURED)
        .chain(CODE_GREY)
        .chain(EXTRA_BACKGROUNDS)
        .chain(EXTRA_GREYS)
        .map(|k| k.to_string())
        .chain(prefixed_neutral_keys())
        .collect();
    for (mode, map) in ["light", "dark"].iter().zip(tokens()) {
        let missing: Vec<&String> = want.iter().filter(|k| !map.contains_key(k.as_str())).collect();
        assert!(missing.is_empty(), "{mode} misses {missing:?}");
    }
}

#[test]
fn studio_theme_values_are_hex() {
    for (mode, map) in ["light", "dark"].iter().zip(tokens()) {
        for (k, v) in &map {
            let s = v.as_str().unwrap_or_default();
            let ok = s.starts_with('#') && matches!(s.len(), 7 | 9) && s[1..].chars().all(|c| c.is_ascii_hexdigit());
            assert!(ok, "{mode} {k} is not 6 or 8 hex digits: {v}");
        }
    }
}

#[test]
fn studio_theme_bases_and_families() {
    let [light, dark] = tokens();
    let s = |m: &Map<String, Value>, k: &str| m[k].as_str().unwrap().to_owned();
    for k in ["background-bg-deep", "background-bg-base"] {
        assert_eq!(s(&dark, k), "#05070d", "dark {k}");
        assert_eq!(s(&light, k), "#f6f7f9", "light {k}");
    }
    let rows: &[(&[&str], &str, &str)] = &[
        (
            &["text-text-accent", "text-text-code-accent", "icon-icon-accent", "border-border-focus", "state-fg-success", "state-fg-info"],
            "#7fdcff",
            "#0a7ea8",
        ),
        (&["text-text-accent-hover", "icon-icon-accent-hover"], "#a6e8ff", "#06698d"),
        (&["background-bg-accent"], "#7fdcff29", "#0a7ea81f"),
        (&["state-bg-success", "state-bg-info"], "#7fdcff1f", "#0a7ea814"),
        (&["state-border-success", "state-border-info"], "#7fdcff66", "#0a7ea866"),
        (&["state-fg-warning"], "#ffa257", "#b85a10"),
        (&["state-bg-warning"], "#ffa2571f", "#b85a1014"),
        (&["state-border-warning"], "#ffa25766", "#b85a1066"),
        (&["state-fg-danger"], "#ff6b52", "#c8371e"),
        (&["state-bg-danger"], "#ff6b521f", "#c8371e14"),
        (&["state-border-danger"], "#ff6b5266", "#c8371e66"),
        (&["syntax-diff-add", "syntax-keyword"], "#7fdcff", "#0a7ea8"),
        (&["syntax-diff-delete"], "#ff6b52", "#c8371e"),
        (&["syntax-type"], "#a6e8ff", "#06698d"),
        (&["syntax-string"], "#bfe9ff", "#2f6f8a"),
        (&["syntax-constant", "syntax-primitive"], "#ffa257", "#b85a10"),
        (&["syntax-comment"], "#707274", "#8b8c8e"),
        (&["syntax-property", "syntax-variable", "syntax-operator", "syntax-punctuation"], "#d7d8da", "#2c2d30"),
    ];
    for (keys, d, l) in rows {
        for k in *keys {
            assert_eq!(s(&dark, k), *d, "dark {k}");
            assert_eq!(s(&light, k), *l, "light {k}");
        }
    }
}

#[test]
fn studio_theme_neutrals_follow_their_rules() {
    let neutral: BTreeSet<String> =
        prefixed_neutral_keys().into_iter().chain(EXTRA_BACKGROUNDS.iter().chain(EXTRA_GREYS).chain(CODE_GREY).map(|k| k.to_string())).collect();
    for (mode, map) in ["light", "dark"].iter().zip(tokens()) {
        for k in &neutral {
            let c = rgb(&map[k.as_str()]);
            if is_background(k) {
                assert!(spread(c) <= 10 && c.2 >= c.0 && c.2 >= c.1, "{mode} {k} {c:?} is not a near-neutral blue background");
            } else {
                assert!(spread(c) <= 4, "{mode} {k} {c:?} is not grey");
            }
        }
    }
}
