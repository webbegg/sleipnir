//! What the opencode connection looks like: the home screen's states, as scenes and by text,
//! and Settings › Devflow with its saves.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use rune::{Key, Runtime};
use sleipnir_devflow::config::{self, Role, Settings};
use sleipnir_devflow::{Conn, DEF, STATE};
use sleipnir_shell::App;
use sleipnir_shell::settings::{Page, state as settings_state};
use sleipnir_shell::testing::*;

fn st(rt: &Runtime<App>) -> &sleipnir_devflow::State {
    rt.state.kernel.slots.get(&STATE)
}

fn scene(name: &str) -> Runtime<App> {
    scene_runtime(&DEF, Some(name), true)
}

/// The home in `conn`, banner as given, on a fresh runtime.
fn home_with(conn: Conn, banner: bool) -> Runtime<App> {
    let mut rt = runtime_for(App::new(&DEF), true);
    rt.update(move |s, _| {
        let st = s.kernel.slots.get_mut(&STATE);
        st.conn = Some(conn);
        st.banner = banner;
    });
    rt.frame(0.0);
    rt
}

#[test]
fn devflow_opencode_home_connected_shows_the_server_and_no_flows() {
    for rt in [scene("home"), home_with(Conn::Connected { version: "2.4.9".into(), address: "127.0.0.1:5001".into() }, false)] {
        let version = if has_text(&rt, "opencode 2.4.3") { "2.4.3" } else { "2.4.9" };
        assert!(has_text(&rt, &format!("opencode {version}")), "{:?}", texts(&rt));
        assert!(has_text(&rt, "Connected on 127.0.0.1:4096") || has_text(&rt, "Connected on 127.0.0.1:5001"), "{:?}", texts(&rt));
        assert!(has_text(&rt, "No flows yet") && shown(&rt, "devflow-flows"), "{:?}", texts(&rt));
        assert!(!shown(&rt, "devflow-banner") && !shown(&rt, "devflow-starting"));
    }
}

#[test]
fn devflow_opencode_home_starting_shows_a_spinner_line() {
    let rt = scene("starting");
    assert!(shown(&rt, "devflow-starting") && has_text(&rt, "Starting opencode…"), "{:?}", texts(&rt));
    assert!(!has_text(&rt, "No flows yet"));
}

#[test]
fn devflow_opencode_home_stopped_shows_the_stderr_tail_and_a_restart() {
    let rt = scene("state-server-stopped");
    assert!(shown(&rt, "devflow-stopped"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "The opencode server stopped"), "{:?}", texts(&rt));
    assert!(texts(&rt).iter().any(|t| t.contains("EADDRINUSE")), "{:?}", texts(&rt));
    assert!(shown(&rt, "devflow-stopped-action") && has_text(&rt, "Restart"), "{:?}", texts(&rt));
    // Nothing is live in a test: Restart does nothing, and the page stays.
    let mut rt = rt;
    click(&mut rt, "devflow-stopped-action");
    assert!(matches!(st(&rt).conn, Some(Conn::Stopped { .. })));
}

/// The "opencode stopped" banner sits above the connected home, and dismisses.
#[test]
fn devflow_opencode_home_banner_shows_above_the_connected_home_and_dismisses() {
    let mut rt = home_with(Conn::fixture(), true);
    assert!(shown(&rt, "devflow-banner") && has_text(&rt, "opencode stopped"), "{:?}", texts(&rt));
    assert!(has_text(&rt, "No flows yet"), "above the home, not instead of it");
    click(&mut rt, "devflow-banner-dismiss");
    assert!(!st(&rt).banner && !shown(&rt, "devflow-banner"), "{:?}", texts(&rt));
}

/// A problem's page says what was found and its "Open settings" opens Settings › Devflow.
#[test]
fn devflow_opencode_home_problems_name_what_was_found_and_open_the_settings() {
    for (name, page, found) in [
        ("state-no-binary", "devflow-no-binary", "Looked for “opencode” on PATH"),
        ("state-unsupported-version", "devflow-unsupported-version", "Found 2.3.0. Devflow supports 2.4.x."),
        ("state-missing-skills", "devflow-missing-skills", "no folder at /Users/ada/.marcsh/packs/webbegg/marcsh-matt/skills"),
    ] {
        let mut rt = scene(name);
        assert!(shown(&rt, page), "{name}: {:?}", texts(&rt));
        assert!(texts(&rt).iter().any(|t| t.contains(found)), "{name}: {:?}", texts(&rt));
        assert!(has_text(&rt, "Open settings"), "{name}");
        click(&mut rt, &format!("{page}-action"));
        assert_eq!(rt.state.settings_window.as_ref().map(rune::WindowHandle::key), Some("settings"), "{name}");
        assert_eq!(settings_state(&rt.state).page, Page::App("devflow"), "{name}");
    }
}

/// The page shows the settings: each field its value, each switch its state, a row per role.
#[test]
fn devflow_opencode_settings_page_shows_the_settings() {
    let mut rt = settings_runtime_for(App::new(&DEF), true);
    let mut settings = Settings { opencode_path: "/opt/oc/opencode".into(), skills_dir: "/s/skills".into(), ..Settings::default() };
    *settings.models.get_mut(Role::Retro) = "claude-agent/haiku".into();
    settings.notify.failed = true;
    rt.update(move |s, _| {
        sleipnir_shell::settings::show_page(s, Page::App("devflow"));
        s.kernel.slots.get_mut(&STATE).set_settings(settings);
    });
    rt.frame(0.0);
    assert!(has_text(&rt, "Devflow") && has_text(&rt, "opencode program") && has_text(&rt, "Skills folder"), "{:?}", texts(&rt));
    for role in ["research", "implementer", "merger", "fix", "diagnose", "planning", "code-review", "retro"] {
        let key = format!("setting-devflow-model-{role}");
        assert!(shown(&rt, &key), "{key}: {:?}", texts(&rt));
    }
    for key in ["devflow-opencode-path", "devflow-skills-dir", "devflow-notify-waiting-user", "devflow-notify-done", "devflow-notify-failed"] {
        assert!(shown(&rt, &format!("setting-{key}")), "{key}");
    }
    let page = texts(&rt).join("\n");
    for value in ["/opt/oc/opencode", "/s/skills", "claude-agent/haiku", "claude-agent/opus"] {
        assert!(page.contains(value), "{value} in {page}");
    }
    assert!(!st(&rt).settings.notify.done && st(&rt).settings.notify.failed && st(&rt).settings.notify.waiting_user);
}

/// A change updates the settings in memory and, with a data folder set (a live run), saves them
/// to `devflow.json`, where a reload finds them. Without one, nothing is written.
#[test]
fn devflow_opencode_settings_change_is_saved_and_survives_a_reload() {
    let dir = std::env::temp_dir().join(format!("devflow-opencode-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let edit = |rt: &mut Runtime<App>| {
        click(rt, "settings-devflow-skills-dir");
        press(rt, Key::Command('a'), primary());
        type_text(rt, "/x/skills");
        click(rt, "settings-devflow-model-research");
        press(rt, Key::Command('a'), primary());
        type_text(rt, "claude-agent/haiku");
        // The notification rows are below the fold: search scrolls one into view.
        click(rt, "settings-search-input");
        type_text(rt, "Notify when an agent finishes");
        let found = sleipnir_shell::settings::search::shown(&rt.state).0;
        let i = found.iter().position(|e| e.row.as_deref() == Some("setting-devflow-notify-done")).expect("its row");
        click(rt, &format!("settings-result-{i}"));
        click(rt, "setting-devflow-notify-done-switch");
        rt.frame(0.0);
        rt.frame(0.0);
    };
    let open = |rt: &mut Runtime<App>, data_dir: Option<std::path::PathBuf>| {
        rt.update(move |s, _| {
            sleipnir_shell::settings::show_page(s, Page::App("devflow"));
            s.kernel.slots.get_mut(&STATE).data_dir = data_dir;
        });
        rt.frame(0.0);
    };

    // No data folder: the change is in memory, and nothing is written.
    let mut rt = settings_runtime_for(App::new(&DEF), true);
    open(&mut rt, None);
    edit(&mut rt);
    assert_eq!(st(&rt).settings.skills_dir, "/x/skills");
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "headless: nothing written");

    // With one: saved.
    let mut rt = settings_runtime_for(App::new(&DEF), true);
    open(&mut rt, Some(dir.clone()));
    edit(&mut rt);
    let loaded = config::load(&dir);
    assert_eq!(loaded.error, None);
    assert_eq!(loaded.settings, st(&rt).settings);
    assert_eq!(loaded.settings.skills_dir, "/x/skills");
    assert_eq!(loaded.settings.models.research, "claude-agent/haiku");
    assert!(loaded.settings.notify.done);
    assert_eq!(loaded.settings.opencode_path, "opencode", "untouched");

    // A new run reads it back, and the page shows it.
    let mut again = settings_runtime_for(App::new(&DEF), true);
    let settings = config::load(&dir).settings;
    again.update(move |s, _| {
        sleipnir_shell::settings::show_page(s, Page::App("devflow"));
        s.kernel.slots.get_mut(&STATE).set_settings(settings);
    });
    again.frame(0.0);
    let page = texts(&again).join("\n");
    assert!(page.contains("/x/skills") && page.contains("claude-agent/haiku"), "{page}");
    assert_eq!(st(&again).settings, st(&rt).settings);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An empty field means the default, so a cleared setting never leaves the program unnamed.
#[test]
fn devflow_opencode_settings_an_empty_field_means_the_default() {
    let mut rt = settings_runtime_for(App::new(&DEF), true);
    rt.update(|s, _| sleipnir_shell::settings::show_page(s, Page::App("devflow")));
    rt.frame(0.0);
    click(&mut rt, "settings-devflow-opencode-path");
    press(&mut rt, Key::Command('a'), primary());
    type_text(&mut rt, "/bin/oc");
    rt.frame(0.0);
    assert_eq!(st(&rt).settings.opencode_path, "/bin/oc");
    press(&mut rt, Key::Command('a'), primary());
    press(&mut rt, Key::Backspace, rune::Mods::default());
    rt.frame(0.0);
    assert_eq!(st(&rt).settings.opencode_path, "opencode");
}
