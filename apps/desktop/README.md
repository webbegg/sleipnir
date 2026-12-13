# Sleipnir Desktop

Sleipnir's reference app: the bare shell, plus two example plugins.

## What it is

Desktop is the shell with nothing of its own on top. Its `AppDef` (`src/lib.rs`) has no views,
no features and no settings pages; everything you see comes from `sleipnir-shell`: the window
with its sidebar, the command palette, the toasts, and Settings with its General, Appearance,
Notifications, Shortcuts, Plugins and About pages. The only content is what its two built-in
plugins add.

It demonstrates:

- what the shell gives any app for free, before the app writes a view;
- the plugin host: two bundled plugins, one that adds commands and a settings page drawn with
  `@rune/ui`, one that uses a permission;
- the `--snap` scenes of the shell's own screens, which are also its golden images.

## Screenshots

![The command palette, listing the shell's commands and the two plugins'](tests/golden/palette-dark.png)

The command palette: the shell's commands with their shortcuts, then the Welcome and Windows plugins' commands.

![Settings, Appearance page](tests/golden/settings-appearance-dark.png)

Settings, Appearance: colour scheme, theme, zoom, reduced motion and fonts, with plugin pages listed under "From plugins".

![Settings, Plugins page](tests/golden/settings-plugins-dark.png)

Settings, Plugins: each plugin's state, a reload button, an on/off switch, and the permission a plugin asks for.

![The Welcome plugin's settings page](tests/golden/settings-plugin-page-dark.png)

A plugin's own settings page, written in JavaScript with `@rune/ui` (the Welcome plugin).

## Run it

```sh
cargo run -p sleipnir-desktop
```

The binary is named `sleipnir`. To try a plugin of your own, point it at a folder of plugins;
those load without asking for approval and reload when you save:

```sh
cargo run -p sleipnir-desktop -- --plugin-dir path/to/plugins
```

`SLEIPNIR_DATA_DIR=/some/folder` keeps its settings and plugin data out of your real data
folder. A `--snap` run (see Tests) never writes there either.

## What's inside

| Path | What |
| --- | --- |
| `sleipnir.json` | One `shell` window, 1280×800, no smaller than 1050×640; no tray |
| `src/lib.rs` | `DEF`, the `bundled` plugins (built in with `include_str!`) and the `--snap` scenes: palette states, key sequences, toasts, and each Settings page |
| `src/main.rs` | Calls `sleipnir_shell::run(&DEF)` |
| `plugins/welcome` | Adds `Welcome: Say hello` and `Welcome: Count` (the count is saved, so it survives a restart) and a Welcome page in Settings with a switch, a segmented control, a text field and a dropdown. Copy it to start a plugin |
| `plugins/windows` | Adds `Windows: Count open windows` and a Windows page in Settings listing every app's windows, grouped by app. It asks for the `windows` permission in `plugin.json`; on macOS, other apps' window titles show only once Sleipnir may record the screen |

There is no `locales/` folder: the shell's own strings are all this app shows.

## Tests

`tests/built_in.rs` covers the app's config, its bundled plugins starting cleanly, the Welcome
page and the Windows page (against a fake window list). `tests/goldens.rs` draws the start and
every scene, dark and light, into `tests/golden/` (test `goldens_desktop`), and `tests/snap.rs`
checks that `--snap` leaves the data folder empty. How goldens work, and how to update them, is
in the [root README's Testing section](../../README.md#testing).

```sh
scripts/check desktop
SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens
```
