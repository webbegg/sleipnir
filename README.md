<div align="center">

# Sleipnir

**Native, GPU-rendered desktop apps in Rust, with the boring half already built.**

Sleipnir is an app framework on [Rune](https://github.com/anomalyco/rune), a GPU UI framework.
You describe your app; the shell gives it a window, sidebar, command palette, settings, toasts,
a menu-bar icon and a sandboxed JavaScript plugin host. A design system and optional chat,
code editor and terminal crates cover the rest.

[![check](https://github.com/webbegg/sleipnir/actions/workflows/check.yml/badge.svg)](https://github.com/webbegg/sleipnir/actions/workflows/check.yml)
![Rust 1.99](https://img.shields.io/badge/rust-1.99-orange)
![macOS first](https://img.shields.io/badge/platform-macOS%20first-lightgrey)
![status: pre-1.0](https://img.shields.io/badge/status-pre--1.0-yellow)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="apps/gallery/tests/golden/chat-conversation-dark.png">
  <img alt="A chat conversation in the Sleipnir gallery" src="apps/gallery/tests/golden/chat-conversation-light.png" width="800">
</picture>

</div>

> [!NOTE]
> Sleipnir is young and moves fast. Rune itself is pre-release, so Sleipnir pins one Rune commit
> and APIs here can still change between commits. macOS is the platform it is built and tested
> on today.

## Why use Sleipnir

Rune draws fast, native, accessible UI on the GPU. A real app needs much more than widgets,
though: window placement that survives restarts, a palette that finds every command and
setting, shortcuts, light and dark themes, zoom, a tray menu, deep links, translations, plugins,
and tests that catch a broken screen before it ships. Sleipnir is that layer, written once, so
an app is mostly its own views and logic.

- **An app is a value.** An `AppDef` (views, settings pages, commands, scenes) and a
  `sleipnir.json` (windows, tray) handed to `sleipnir_shell::run`. No framework subclassing, no
  central switchboard to edit.
- **The shell is complete.** Sidebar and main panel, command palette with recent items,
  shortcuts page, searchable settings, toasts, menu-bar apps with launch at login, a separate
  settings window, `<id>://` links, and window size and position remembered per window.
- **A design system with rules.** Tokens only, six type sizes, a 4 pt spacing scale, concentric
  radii, one accent per screen. The gallery shows every piece live, in light and dark.
- **Plugins in JavaScript or TypeScript.** Each runs in its own sandboxed VM with a time
  budget and reloads when its folder changes. Plugins the user installs run only once they
  approve that exact code, and again after every change.
- **Tested like a product.** Apps run headless in tests; every screen must name each control
  and come to rest; golden images of every screen, in dark and light, catch visual regressions.

## A tour

| | |
| --- | --- |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/gallery/tests/golden/dashboard-dark.png"><img alt="Dashboard block" src="apps/gallery/tests/golden/dashboard-light.png"></picture> **Blocks**: whole screens such as a dashboard, onboarding, a feature store, list and detail | <picture><source media="(prefers-color-scheme: dark)" srcset="apps/desktop/tests/golden/palette-dark.png"><img alt="Command palette" src="apps/desktop/tests/golden/palette-light.png"></picture> **Command palette**: every command, shortcut and setting, plugins' included |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/gallery/tests/golden/editor-diff-dark.png"><img alt="Diff viewer with a line comment" src="apps/gallery/tests/golden/editor-diff-light.png"></picture> **Editor**: a virtualised code view, find, an editor, and a diff viewer with line comments | <picture><source media="(prefers-color-scheme: dark)" srcset="apps/gallery/tests/golden/terminal-dark.png"><img alt="Terminal" src="apps/gallery/tests/golden/terminal-light.png"></picture> **Terminal**: a VT engine with colour, wide and emoji cells, selection and scrollback |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/desktop/tests/golden/settings-appearance-dark.png"><img alt="Settings" src="apps/desktop/tests/golden/settings-appearance-light.png"></picture> **Settings**: searchable pages from the shell, the app and its plugins | <picture><source media="(prefers-color-scheme: dark)" srcset="apps/devflow/tests/golden/session-dark.png"><img alt="Devflow session" src="apps/devflow/tests/golden/session-light.png"></picture> **Devflow**: an app built on Sleipnir that runs coding agents |

Every image above is a golden test image drawn by the code in this repo; change a pixel and a
test says so.

## Quick start

You need macOS, [rustup](https://rustup.rs) (the pinned toolchain, Rust 1.99.1, installs
itself from `rust-toolchain.toml`) and Python 3 for the checks.

```sh
git clone https://github.com/webbegg/sleipnir
cd sleipnir

cargo run -p sleipnir-gallery   # every component and block, in light and dark
cargo run -p sleipnir-starter   # the smallest complete app
cargo run -p sleipnir-desktop   # the reference app, with two example plugins
```

The first build fetches and compiles Rune, so give it a few minutes.

Or download the desktop app: each [release](https://github.com/webbegg/sleipnir/releases) from
0.3.0 has `sleipnir-X.Y.Z-macos-universal.zip`, for Apple silicon and Intel. It is signed ad
hoc, not by an Apple Developer ID, so macOS asks before it first opens: on macOS 15 and later,
open it once, close the dialog, then **System Settings › Privacy & Security › Open Anyway**
([more](docs/use-sleipnir.md#ship-it-as-a-app)).

## Build an app

In a repo of your own, start from the template (it builds on a release tag):

```sh
cargo generate --git https://github.com/webbegg/sleipnir --branch main templates/app
```

[`docs/use-sleipnir.md`](docs/use-sleipnir.md) says what it sets up, and how to add Sleipnir to
a crate you already have.

In this repo, copy `apps/starter` to `apps/<name>`; the workspace picks up every folder in `apps/`. Then
rename what says "starter": the package and its `[[bin]]` in `Cargo.toml`, the `id` in
`sleipnir.json` (two apps with one id share their settings), and the crate and binary names in
`src/main.rs` and `tests/`. Finally draw its own goldens with
`SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens`.

The `sleipnir-shell` docs ("Creating an app") list each step.

`sleipnir.json` says what the shell mounts:

```json
{
  "format": 1,
  "id": "my-app",
  "name": "My App",
  "windows": [{ "label": "main", "layout": "shell", "title": "My App",
                "width": 1100, "height": 720 }]
}
```

The `AppDef` says what the app brings. This is a sketch of `apps/starter`, cut down to show
the shape; it won't compile as it is, because every `AppDef` field must be given:

```rust
// src/lib.rs
pub static DEF: AppDef = AppDef {
    config: Config::new(include_str!("../sleipnir.json")),
    version: env!("CARGO_PKG_VERSION"),
    features: &[&Starter],                                  // state and commands
    views: &[View::new("home", || t!("home.title"), home)], // the sidebar's places
    settings_pages: &[/* pages that settings search can find */],
    // …scenes, bundled plugins, locale and tray
};

/// A view: plain Rune elements, styled from the theme's palette.
pub fn home(_s: &App, p: &Pal, _: &mut Cx<App>, _: &mut Vec<El>) -> El {
    col()
        .key("starter-home")
        .padding(32.0)
        .child(text(t!("home.hello")).key("starter-hello").font(H2).color(p.text))
}

// src/main.rs
fn main() {
    sleipnir_shell::run(&sleipnir_starter::DEF)
}
```

State lives in kernel slots your feature registers, commands get a palette entry and an
optional shortcut, and strings come from a catalog whose keys are checked at compile time. The
full guide is the rustdoc of `sleipnir-shell` ("Creating an app"):

```sh
cargo doc --workspace --no-deps --open
```

Want a menu-bar app with no window at launch? Start from `apps/menubar` instead.

## Write a plugin

A plugin is a folder with a `plugin.json` and an `init.js` (or `init.ts`):

```json
{ "id": "hello", "name": "Hello", "version": "0.1.0" }
```

```js
const ui = require("@rune/ui");

module.exports = {
  activate(ctx) {
    ctx.AddCommand({
      id: "hello.say",
      title: "Hello: Say hello",
      run: () => ctx.Toast("Hello", "This came from a plugin."),
    });
  },
};
```

A command's id starts with the plugin's id and a dot. `ctx` is all a plugin can reach:
commands, toasts, its own saved values, settings pages drawn with `@rune/ui`, text fields, and,
with permission, the system's window list (macOS). To try one, put its folder in a folder of
plugins and run `cargo run -p sleipnir-desktop -- --plugin-dir path/to/plugins`. Those plugins
load without asking for approval, and reload whenever you save. See
`apps/desktop/plugins/welcome` for a complete example.

## What's inside

| Crate | What it gives you |
| --- | --- |
| [`sleipnir-shell`](crates/sleipnir-shell) | `AppDef` and `run`: windows, sidebar, palette, keys, toasts, settings, tray, links, the plugin host, and `testing` |
| [`sleipnir-kernel`](crates/sleipnir-kernel) | Registries that keep features apart: state slots, overlays, a lifecycle scheduler, commands |
| [`sleipnir-ui`](crates/sleipnir-ui) | The design system: themes, tokens and components, from buttons to charts, prose, motion |
| [`sleipnir-blocks`](crates/sleipnir-blocks) | Whole screens: onboarding, feature store, what's new, dashboard, settings, list and detail |
| [`sleipnir-chat`](crates/sleipnir-chat) | *Optional.* Chat for agent apps: timeline, replies, tool calls, streaming, composer, permission docks |
| [`sleipnir-editor`](crates/sleipnir-editor) | *Optional.* Code: a virtualised view, find, an editor, a diff viewer |
| [`sleipnir-terminal`](crates/sleipnir-terminal) | *Optional.* A terminal: `alacritty_terminal`'s VT engine and a grid widget |
| [`sleipnir-settings`](crates/sleipnir-settings) | The settings model, its tolerant JSON form, a debounced file store |
| [`sleipnir-plugin`](crates/sleipnir-plugin) | Plugin manifests, plugin folders by tier, and the plugin life cycle |
| [`sleipnir-i18n`](crates/sleipnir-i18n) | UI strings with compile-time checked keys |
| [`sleipnir-window-list`](crates/sleipnir-window-list) | The OS's list of every app's windows (macOS) |

| | App | What it is |
| --- | --- | --- |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/gallery/tests/golden/chat-conversation-dark.png"><img alt="Gallery" src="apps/gallery/tests/golden/chat-conversation-light.png" width="160"></picture> | [`apps/gallery`](apps/gallery/README.md) | Every foundation, component and block, live, in light and dark |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/starter/tests/golden/home-dark.png"><img alt="Starter" src="apps/starter/tests/golden/home-light.png" width="160"></picture> | [`apps/starter`](apps/starter/README.md) | The template for a windowed app |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/menubar/tests/golden/page-dark.png"><img alt="Menubar" src="apps/menubar/tests/golden/page-light.png" width="160"></picture> | [`apps/menubar`](apps/menubar/README.md) | The template for a menu-bar app |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/desktop/tests/golden/palette-dark.png"><img alt="Desktop" src="apps/desktop/tests/golden/palette-light.png" width="160"></picture> | [`apps/desktop`](apps/desktop/README.md) | Sleipnir's reference app, with example plugins |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/devflow/tests/golden/flow-board-dark.png"><img alt="Devflow" src="apps/devflow/tests/golden/flow-board-light.png" width="160"></picture> | [`apps/devflow`](apps/devflow/README.md) | *In progress.* A dev-session orchestrator: role sessions of coding agents on an [opencode](https://opencode.ai) server, with chat, terminals and the flow's files |
| <picture><source media="(prefers-color-scheme: dark)" srcset="apps/flockr/tests/golden/split-dark.png"><img alt="Flockr" src="apps/flockr/tests/golden/split-light.png" width="160"></picture> | [`apps/flockr`](apps/flockr/README.md) | *In progress.* A terminal rebuilding [ZenTerm](https://github.com/praxis-labs-io/zen-term)'s look and features on Sleipnir |

## Testing

Apps run headless: `sleipnir_shell::testing` builds the window as `run` does, and tests press
keys, click, type and read what is shown. Every app's tests also call these:

- **`check_scenes`** mounts the app's start and every named scene, and fails if a control has no
  accessible name or the screen does not come to rest with Reduce motion on.
- **Goldens**: each scene is drawn to a PNG in dark and light and compared with the one in
  `apps/<app>/tests/golden/`. Update them with `SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens`.
- **`--snap`** (not a test, but built on the same scenes): `cargo run -p sleipnir-starter -- --snap out.png --scene home` draws one scene to a
  file, for docs and bug reports.

`scripts/check` is the one command to run before a commit: format, file size, the Rune pin,
clippy with `-D warnings`, rustdoc with `-D warnings`, then the tests. `scripts/check <filter>`
runs only the matching tests.

## Status and platforms

- **Pre-1.0.** APIs change as apps need them. The crates are not on crates.io yet, because Rune
  is consumed by a pinned git commit; an app depends on a release tag from git
  ([docs/use-sleipnir.md](docs/use-sleipnir.md)). The path
  to 1.0 is in [ROADMAP.md](ROADMAP.md).
- **macOS first.** CI runs on macOS 15, and the goldens are made on a Mac. The shell has code
  for Windows and Linux (tray colours, a release build without a console window, GNOME). CI
  checks that the shell compiles on Windows, but nothing runs there or on Linux yet. Help
  there is welcome.
- **Rune is pinned.** One Rune revision for the whole workspace, bumped in dedicated PRs
  ([docs/rune-pin.md](docs/rune-pin.md)). Rune bugs are reported upstream with a minimal repro.

## Documentation

- [docs/README.md](docs/README.md): where to start, by task
- [docs/ui-library.md](docs/ui-library.md): the design system's layers, contract and rules
- `cargo doc --workspace --no-deps --open`: the API, with guides in each crate's docs
- [AGENTS.md](AGENTS.md): the repo's conventions, written for coding agents and useful to humans

## Contributing

Sleipnir is a personal project. Issues are welcome: bug reports, feature requests and
questions. Pull requests from outside are not accepted (only collaborators can open them), so
if you have a fix in mind, describe it in an issue. [CONTRIBUTING.md](CONTRIBUTING.md) says how
to file a good one. Security reports go through [SECURITY.md](SECURITY.md), not public issues.
Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## The name

In Norse myth, Sleipnir is Odin's eight-legged horse, and the runes are carved on its teeth
(*Sigrdrífumál*). This framework carries [Rune](https://github.com/anomalyco/rune), and its
legs are the many kinds of app it runs: windowed or menu-bar, with chat, code, a terminal or
plugins. Its crates are `sleipnir-*`; the bare `sleipnir` crate on crates.io is an unrelated
font library.

The project was called Orcflow until December 2026.

## License

[MIT](LICENSE). Sleipnir includes code adapted from
[opencode-rune](https://github.com/anomalyco/opencode-rune), also MIT; see
[NOTICE](NOTICE).

## Acknowledgements

Sleipnir stands on [Rune](https://github.com/anomalyco/rune) and rune-kit, and borrows pieces
and taste from [opencode-rune](https://github.com/anomalyco/opencode-rune). The terminal uses
[alacritty_terminal](https://github.com/alacritty/alacritty).
