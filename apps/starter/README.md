# Starter

The smallest complete app on the Sleipnir shell, and the one to copy for a new windowed app.

## What it is

Starter is about 140 lines of Rust that use each part of the app contract once:

- a view (`home`), in the sidebar and open at launch;
- a feature (`Starter`): its state in a kernel slot and one command, with a shortcut (`mod+1`),
  that opens the view;
- a settings page of its own, with one switch ("Greet loudly"), which settings search and the
  command palette can find;
- its own strings in `locales/app/en.json`, built into a catalog with compile-time checked
  keys and following the Language setting;
- a settings window beside the main one, opened by `mod+,`;
- a `--snap` scene, and headless tests.

Everything else (window placement, sidebar, palette, shortcuts, theme, zoom) comes from the shell.

## Screenshots

![Starter's home view](tests/golden/home-dark.png)

The home view: a greeting that turns loud when the setting is on.

![Starter's settings window with its own page](tests/golden/settings-settings-window-dark.png)

The settings window, with Starter's own page beside the shell's.

## Run it

```sh
cargo run -p sleipnir-starter
```

The binary is named `starter`. `SLEIPNIR_DATA_DIR=/some/folder` keeps its settings out of your
real data folder.

## What's inside

| Path | What |
| --- | --- |
| `sleipnir.json` | The `shell` window (1100×720) and the `settings` window; `id` names the data folder |
| `src/lib.rs` | `DEF`, the `Starter` feature and its `STATE` slot, the `home` view, the settings page, `set_locale` and the `home` and `settings` scenes |
| `src/main.rs` | Calls `sleipnir_shell::run(&sleipnir_starter::DEF)` |
| `build.rs` | Builds `locales/` into the catalog behind `t!` |
| `locales/` | `locales.json` lists the languages (English only); `app/en.json` holds the strings |

## Use it as a template

Copy `apps/starter` to `apps/<name>`; the workspace picks up every folder in `apps/`. Then
rename what says "starter":

- the package and its `[[bin]]` in `Cargo.toml`;
- the `id` in `sleipnir.json` (two apps with one id share their settings), plus its names
  and titles;
- the crate and binary names in `src/main.rs` and `tests/`, and the feature, slot and command
  ids in `src/lib.rs`.

Replace `home` and the settings page with your own, then draw your goldens:

```sh
SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens
```

The [root README](../../README.md#build-an-app) has the same steps, and the rustdoc of
`sleipnir-shell` ("Creating an app") lists each one. For an app that lives in the menu bar,
start from [`apps/menubar`](../menubar/README.md) instead.

## Tests

`tests/starter.rs` runs the app headless: its config, its view, its command, and its settings
window with its page. `tests/goldens.rs` draws the start and every scene, dark and light, for
the main window and the settings window, into `tests/golden/` (test `goldens_starter`), and
`tests/snap.rs` checks that `--snap` leaves the data folder empty. How goldens work, and how to
update them, is in the [root README's Testing section](../../README.md#testing).

```sh
scripts/check starter
```
