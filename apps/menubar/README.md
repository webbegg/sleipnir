# Menubar

A menu-bar app with no window at launch, and the one to copy for an app that lives in the tray.

## What it is

Menubar shows what the shell does for an app that has no main window. Its `sleipnir.json`
mounts one window, a settings window with `"create": false`, so nothing opens at launch, and a
`tray` whose menu opens that window ("Settings…"), runs the app's own command ("Paused") and
quits. On macOS it has no Dock icon, and closing its window leaves it running.

It demonstrates:

- a tray icon (`icons/tray.png`) and a state-driven tray: while paused, "Paused" is checked,
  a status line tops the menu, the tooltip says so and the icon changes (`tray_state`);
- one feature with its state in a kernel slot and a command, `menubar.pause`, that the tray
  runs, the palette finds and a toast reports (in the system's notifications while the window
  is closed);
- one Settings page with the switch that command flips;
- tray menu titles from its own catalog, by `titleKey` (`tray_text`), following the Language
  setting;
- Settings › General's "Launch at login", which starts it waiting in the tray.

## Screenshots

Its tray menu is drawn by the OS, so the goldens show the settings window, the only window it has.

![Menubar's own settings page](tests/golden/page-dark.png)

Its page in Settings: the switch that the tray's "Paused" item also flips.

![Settings, General page, with launch at login](tests/golden/start-dark.png)

General: Language and "Launch at login", which starts the app in the tray with no window.

## Run it

```sh
cargo run -p sleipnir-menubar
```

The binary is named `menubar`. It opens no window: look for its icon in the menu bar, and
choose "Settings…" there. `SLEIPNIR_DATA_DIR=/some/folder` keeps its settings out of your real
data folder.

## What's inside

| Path | What |
| --- | --- |
| `sleipnir.json` | The hidden `settings` window and the `tray` menu: Settings…, Paused, a separator, Quit |
| `src/lib.rs` | `DEF`, the `Menubar` feature and its `STATE` slot, `pause`, `tray_state`, `tray_text`, the settings page and the `page` scene |
| `src/main.rs` | Calls `sleipnir_shell::run(&sleipnir_menubar::DEF)` |
| `icons/` | `tray.png` and `tray-paused.png`, built in with `include_bytes!` |
| `build.rs`, `locales/` | The catalog behind `t!`: `app/en.json` (English only) holds the tray and toast strings |

## Use it as a template

Copy `apps/menubar` to `apps/<name>`; the workspace picks up every folder in `apps/`. Then
rename what says "menubar":

- the package and its `[[bin]]` in `Cargo.toml`;
- the `id`, the names, the window title and the tray tooltip in `sleipnir.json`;
- the crate and binary names in `src/main.rs` and `tests/`, and the feature, slot and command
  ids (`menubar.pause`) in `src/lib.rs`, which the tray menu's `command` also names.

Swap the icons in `icons/` (a template image macOS tints), edit the tray menu, and draw your
goldens:

```sh
SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens
```

The [root README](../../README.md#build-an-app) has the same steps for a windowed app, which
start from [`apps/starter`](../starter/README.md) instead.

## Tests

`tests/menubar.rs` runs the app headless: it starts in the menu bar with no window, its
window is its settings with its page, its tray command flips the switch and says so in a
notification, and its tray reads its own catalog and shows the paused state in its menu and
icon. `tests/goldens.rs` draws the start and every scene, dark and light, into `tests/golden/`
(test `goldens_menubar`), and `tests/snap.rs` checks that `--snap` leaves the data folder
empty. How goldens work, and how to update them, is in the
[root README's Testing section](../../README.md#testing).

```sh
scripts/check menubar
```
