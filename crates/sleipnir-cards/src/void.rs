//! Void: a theme of deep blue-black (light: a blue-white) with exactly two colour families.
//! The calm one, ice cyan, is the accent and every ok or info state; the hot one, ember, is
//! warning and every working state, with danger beside it. Everything else is neutral grey.

use serde_json::{Map, Value};

/// The theme's id in `sleipnir_ui::themes`.
pub const ID: &str = "void";
/// Its name in the theme picker.
pub const NAME: &str = "Void";

/// Each token as `(key, dark, light)`. Families first, then code, then the neutrals: the
/// backgrounds a near-neutral blue-black (blue-white in light), text, borders and icons grey.
const TOKENS: &[(&str, &str, &str)] = &[
    // Calm: the accent, ok and info.
    ("text-text-accent", "#7fdcff", "#0a7ea8"),
    ("text-text-code-accent", "#7fdcff", "#0a7ea8"),
    ("icon-icon-accent", "#7fdcff", "#0a7ea8"),
    ("border-border-focus", "#7fdcff", "#0a7ea8"),
    ("state-fg-success", "#7fdcff", "#0a7ea8"),
    ("state-fg-info", "#7fdcff", "#0a7ea8"),
    ("text-text-accent-hover", "#a6e8ff", "#06698d"),
    ("icon-icon-accent-hover", "#a6e8ff", "#06698d"),
    ("background-bg-accent", "#7fdcff29", "#0a7ea81f"),
    ("state-bg-success", "#7fdcff1f", "#0a7ea814"),
    ("state-bg-info", "#7fdcff1f", "#0a7ea814"),
    ("state-border-success", "#7fdcff66", "#0a7ea866"),
    ("state-border-info", "#7fdcff66", "#0a7ea866"),
    // Hot: warning, and anything working.
    ("state-fg-warning", "#ffa257", "#b85a10"),
    ("state-bg-warning", "#ffa2571f", "#b85a1014"),
    ("state-border-warning", "#ffa25766", "#b85a1066"),
    ("state-fg-danger", "#ff6b52", "#c8371e"),
    ("state-bg-danger", "#ff6b521f", "#c8371e14"),
    ("state-border-danger", "#ff6b5266", "#c8371e66"),
    // Code and diffs: the two families, and grey.
    ("syntax-diff-add", "#7fdcff", "#0a7ea8"),
    ("syntax-diff-delete", "#ff6b52", "#c8371e"),
    ("syntax-keyword", "#7fdcff", "#0a7ea8"),
    ("syntax-type", "#a6e8ff", "#06698d"),
    ("syntax-string", "#bfe9ff", "#2f6f8a"),
    ("syntax-constant", "#ffa257", "#b85a10"),
    ("syntax-primitive", "#ffa257", "#b85a10"),
    ("syntax-comment", "#707274", "#8b8c8e"),
    ("syntax-property", "#d7d8da", "#2c2d30"),
    ("syntax-variable", "#d7d8da", "#2c2d30"),
    ("syntax-operator", "#d7d8da", "#2c2d30"),
    ("syntax-punctuation", "#d7d8da", "#2c2d30"),
    // Backgrounds.
    ("background-bg-deep", "#05070d", "#f6f7f9"),
    ("background-bg-base", "#05070d", "#f6f7f9"),
    ("background-bg-layer-01", "#0c0f16", "#eef0f3"),
    ("background-bg-layer-02", "#12151c", "#e6e8ec"),
    ("background-bg-layer-03", "#191c23", "#dcdfe4"),
    ("background-bg-layer-04", "#21242b", "#d1d4da"),
    ("background-bg-contrast", "#2c2f36", "#c4c7ce"),
    ("background-bg-button-neutral", "#ffffff0f", "#ffffff"),
    ("background-bg-inverse", "#eef0f4", "#0c0f16"),
    ("background-bg-icon-button-contrast", "#9a9da4", "#2c2f36"),
    ("background-bg-code-path", "#12151c", "#eef0f3"),
    ("background-stronger", "#0a0d13", "#eef0f3"),
    ("surface-raised-stronger-non-alpha", "#161920", "#ffffff"),
    ("surface-raised-base-hover", "#1e2128", "#eef0f3"),
    // Text.
    ("text-text-base", "#e6e7e9", "#16171a"),
    ("text-text-muted", "#9b9c9f", "#5a5b5e"),
    ("text-text-faint", "#6b6c6f", "#8a8b8e"),
    ("text-text-contrast", "#f4f5f6", "#f4f5f6"),
    ("text-text-inverse", "#0d0e10", "#f4f5f6"),
    ("text-text-code-path", "#c8c9cb", "#3a3b3e"),
    ("text-strong", "#eeeff1", "#111214"),
    ("text-stronger", "#f4f5f6", "#0d0e10"),
    ("text-weak", "#6b6c6f", "#8a8b8e"),
    ("text-base", "#9b9c9f", "#5a5b5e"),
    // Borders.
    ("border-border-base", "#ffffff1a", "#0000001a"),
    ("border-border-muted", "#ffffff14", "#00000014"),
    ("border-border-strong", "#ffffff33", "#00000033"),
    ("border-border-inverse", "#e6e7e9", "#16171a"),
    // Icons.
    ("icon-icon-base", "#9b9c9f", "#3a3b3e"),
    ("icon-icon-muted", "#6b6c6f", "#6b6c6f"),
    ("icon-icon-faint", "#4a4b4e", "#a6a7aa"),
    ("icon-icon-contrast", "#f4f5f6", "#f4f5f6"),
    ("icon-icon-inverse", "#0d0e10", "#f4f5f6"),
    ("icon-base", "#9b9c9f", "#3a3b3e"),
    ("icon-interactive-base", "#e6e7e9", "#16171a"),
];

/// Void's own tokens, `[light, dark]`, before `themes::register` lays them over OpenCode's.
/// OpenCode's `overlay-*`, `illustration-*`, `agent-*` and `avatar-*` tokens stay: Void's
/// chrome draws none of them.
pub fn tokens() -> [Map<String, Value>; 2] {
    let mode =
        |dark: bool| -> Map<String, Value> { TOKENS.iter().map(|&(key, d, l)| (key.to_owned(), Value::from(if dark { d } else { l }))).collect() };
    [mode(false), mode(true)]
}

/// Adds Void to the theme list (or keeps it, unchanged, when it is already there).
pub fn register() {
    sleipnir_ui::themes::register(ID, NAME, tokens());
}

#[cfg(test)]
mod tests;
