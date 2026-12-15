//! Flockr's theme: the Ghostty parser, the port of ZenTerm's deriver, `flockr` as the app's
//! default, and the terminal painted from the same file under it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use rune::Runtime;
use sleipnir_flockr::DEF;
use sleipnir_flockr::theme::derive::{self, Chrome, Tier};
use sleipnir_flockr::theme::ghostty::{Ghostty, ParseError, Rgb};
use sleipnir_flockr::theme::{self, GITHUB_LIGHT, ZEN_INK};
use sleipnir_shell::App;
use sleipnir_shell::testing::*;
use sleipnir_ui::palette::pal;
use sleipnir_ui::themes;

fn rgb(hex: &str) -> Rgb {
    Rgb::hex(hex).unwrap()
}

#[test]
fn flockr_theme_parser_reads_zen_ink_exactly() {
    let t = Ghostty::parse(ZEN_INK).unwrap();
    let ansi = [
        "#161b26", "#f2707a", "#6ee6b8", "#ebc17a", "#6e9bff", "#b58cff", "#5cc8e0", "#c3ccda", "#4a5468", "#ff8c94", "#97f0cf", "#f7d594",
        "#93b4ff", "#c9a8ff", "#82d9ec", "#f1f5fb",
    ];
    assert_eq!(t.ansi, ansi.map(rgb));
    assert_eq!((t.background, t.foreground), (rgb("#0a0d14"), rgb("#dce3ee")));
    assert_eq!((t.cursor, t.cursor_text), (Some(rgb("#6ee6b8")), Some(rgb("#0a0d14"))));
    assert_eq!((t.selection_background, t.selection_foreground), (Some(rgb("#1c2536")), Some(rgb("#dce3ee"))));
    assert_eq!(t.accent, Some(2), "accent-color = green is entry 2");
    assert_eq!(t.accent(), rgb("#6ee6b8"));
    let light = Ghostty::parse(GITHUB_LIGHT).unwrap();
    assert_eq!((light.background, light.accent), (rgb("#ffffff"), None));
    assert_eq!(light.accent(), rgb("#0969da"), "no accent-color: blue");
}

#[test]
fn flockr_theme_parser_refuses_a_malformed_line_with_its_number() {
    let err = |text: &str| Ghostty::parse(text).unwrap_err();
    assert_eq!(err("# a theme\n\nbackground = #000000\nforeground #ffffff\n").line, 4);
    let ParseError { line, why } = err("background = #00000\n");
    assert_eq!(line, 1);
    assert!(why.contains("background") && why.contains("#00000"), "{why}");
    assert_eq!(err("palette = 0=#000000\npalette = 16=#ffffff").line, 2);
    assert_eq!(err("palette = 3\n").line, 1);
    assert_eq!(err("\n\naccent-color = teal").line, 3);
    assert!(Ghostty::parse("nvim-colorscheme = zen-ink\n# palette = 99=#zz").is_ok(), "unknown keys and comments are skipped");
}

#[test]
fn flockr_theme_on_accent_picks_the_side_that_contrasts_more() {
    let zen = Ghostty::parse(ZEN_INK).unwrap();
    // Zen Ink's green accent is light: its dark ground reads on it.
    assert_eq!(Chrome::derive(&zen).on_accent, zen.background);
    let light = Ghostty::parse(GITHUB_LIGHT).unwrap();
    // GitHub's blue on white: the dark text contrasts more than the white ground.
    let blue = light.accent();
    let pick = Chrome::derive(&light).on_accent;
    assert_eq!(
        pick,
        if derive::contrast(light.background, blue) >= derive::contrast(light.foreground, blue) { light.background } else { light.foreground }
    );
    assert!(derive::contrast(pick, blue) >= derive::contrast(if pick == light.background { light.foreground } else { light.background }, blue));
}

#[test]
fn flockr_theme_a_dark_raised_fill_is_lighter_and_under_half_way_to_the_text() {
    let zen = Ghostty::parse(ZEN_INK).unwrap();
    let chrome = Chrome::derive(&zen);
    let (ground, ink) = (derive::lightness(zen.background), derive::lightness(zen.foreground));
    for (tier, fill) in Tier::ALL.iter().zip(chrome.raised).chain([(&Tier::Overlay, chrome.chip_raised)]) {
        let l = derive::lightness(fill);
        assert!(l > ground, "{tier:?} lifts: {l} over {ground}");
        assert!(l - ground <= (ink - ground) * derive::INK_CLEARANCE + 0.5, "{tier:?} stays under half way: {l}");
    }
    let [overlay, float, modal] = chrome.raised.map(derive::lightness);
    assert!(overlay > float && float > modal, "the most stacked tier lifts most");
    let light = Chrome::derive(&Ghostty::parse(GITHUB_LIGHT).unwrap());
    assert_eq!(light.raised, [Rgb::WHITE; 3], "a white ground has nowhere to lift");
}

#[test]
fn flockr_theme_every_deepened_hue_holds_white_text() {
    for t in [ZEN_INK, GITHUB_LIGHT].map(|text| Ghostty::parse(text).unwrap()) {
        for (hue, deep) in t.ansi.iter().zip(Chrome::derive(&t).deepened) {
            assert!(derive::contrast(Rgb::WHITE, deep) >= derive::SOLID_GLYPH_CONTRAST, "{hue:?} → {deep:?}");
        }
    }
}

#[test]
fn flockr_theme_shadows_and_fill_scale_follow_the_ground() {
    let zen = Chrome::derive(&Ghostty::parse(ZEN_INK).unwrap());
    let light = Chrome::derive(&Ghostty::parse(GITHUB_LIGHT).unwrap());
    assert_eq!(zen.shadow_alpha, [0.18, 0.30, 0.38], "a dark ground can't show the darkening: each tier's cap");
    assert!(light.shadow_alpha.iter().zip([0.18, 0.30, 0.38]).all(|(a, cap)| *a > 0.0 && *a <= cap), "{:?}", light.shadow_alpha);
    assert!(light.shadow_alpha[0] < light.shadow_alpha[1] && light.shadow_alpha[1] < light.shadow_alpha[2]);
    assert!((1.0..=1.8).contains(&zen.fill_scale) && (1.0..=1.8).contains(&light.fill_scale));
}

fn temp_path() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("flockr-theme-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("settings.json")
}

fn painted() -> String {
    themes::all()[themes::active()].id.clone()
}

#[test]
fn flockr_theme_is_active_with_no_pick_and_shown_in_appearance() {
    let mut rt = settings_runtime_for(App::new(&DEF), true);
    assert_eq!(painted(), theme::ID);
    click(&mut rt, "settings-nav-appearance");
    assert!(has_text(&rt, theme::NAME), "{:?}", texts(&rt));
    assert_eq!(rt.state.settings.theme, None, "nothing written");
}

#[test]
fn flockr_theme_a_picked_theme_stays_after_a_restart() {
    let path = temp_path();
    let mut rt = settings_runtime_for(App::open(&DEF, &path), true);
    click(&mut rt, "settings-nav-appearance");
    click(&mut rt, "settings-theme-trigger");
    click(&mut rt, &format!("option{}", themes::index(themes::DEFAULT)));
    assert_eq!(rt.state.settings.theme.as_deref(), Some(themes::DEFAULT));
    sleipnir_shell::prefs::on_close(&mut rt.state);
    drop(rt);
    let rt = runtime_for(App::open(&DEF, &path), true);
    assert_eq!(rt.state.settings.theme.as_deref(), Some(themes::DEFAULT));
    assert_eq!(painted(), themes::DEFAULT);
}

/// The ground the first pane paints.
fn pane_ground(rt: &Runtime<App>) -> rune::Color {
    fill_of(rt, "flockr-pane-0")
}

#[test]
fn flockr_theme_terminal_is_zen_ink_in_dark_and_github_light_in_light() {
    for (dark, text) in [(true, ZEN_INK), (false, GITHUB_LIGHT)] {
        let rt = runtime_for(App::new(&DEF), dark);
        let file = Ghostty::parse(text).unwrap();
        assert_eq!(pane_ground(&rt), file.background.color(), "dark {dark}");
        // The ground alone can't tell: the theme's own ground is the file's too. The cursor can:
        // the built-in look draws a half-tone of the text, the palette the file's cursor.
        let cursor = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("flockr-pane-0-cursor")).expect("a cursor");
        assert_eq!(cursor.fill, file.cursor.unwrap().color(), "dark {dark}");
        let palette = theme::terminal_palette(pal(dark)).expect("a palette under flockr");
        assert_eq!(palette, theme::palette_of(&file));
        assert_eq!(palette.ansi[1], file.ansi[1].color());
        assert_eq!(palette.cursor, file.cursor.unwrap().color());
        assert_eq!(palette.selection_background, file.selection_background.unwrap().color());
    }
}

/// The character under the cursor stays readable: a file's `cursor-text` that doesn't hold
/// 4.5:1 on its cursor (GitHub Light's #3c9cff on #0969da) gives way to the ground or the text,
/// whichever holds more.
#[test]
fn flockr_theme_terminal_cursor_text_holds_on_the_cursor() {
    for text in [ZEN_INK, GITHUB_LIGHT] {
        let file = Ghostty::parse(text).unwrap();
        let (cursor, on) = theme::cursor_colours(&file);
        assert_eq!(cursor, file.cursor.unwrap());
        assert!(derive::contrast(on, cursor) >= derive::SOLID_GLYPH_CONTRAST, "{on:?} on {cursor:?}");
        assert_eq!(theme::palette_of(&file).cursor_text, on.color());
    }
    let zen = Ghostty::parse(ZEN_INK).unwrap();
    assert_eq!(theme::cursor_colours(&zen).1, zen.cursor_text.unwrap(), "a cursor-text that holds is kept");
}

#[test]
fn flockr_theme_terminal_under_another_theme_keeps_its_own_look() {
    let mut rt = runtime_for(App::new(&DEF), true);
    rt.state.change_settings(|p| p.theme = Some(themes::DEFAULT.into()));
    rt.frame(0.0);
    assert_eq!(painted(), themes::DEFAULT);
    assert!(theme::terminal_palette(pal(true)).is_none());
    assert_eq!(pane_ground(&rt), pal(true).code_bg, "sleipnir-terminal's own ground");
}
