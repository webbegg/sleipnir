# Changelog

What changes between releases of Sleipnir, its crates and apps. All crates share one version
(`[workspace.package]` in `Cargo.toml`). The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow the policy in
[CONTRIBUTING.md](CONTRIBUTING.md#versions-and-releases). Before 1.0, a minor version may break
anything; [ROADMAP.md](ROADMAP.md) says what each version brings.

## [Unreleased]

### Added

- **`templates/app`**: a `cargo generate` template for an app in a repo of its own, built on a
  release tag, and [`docs/use-sleipnir.md`](docs/use-sleipnir.md) on depending on a tag. CI
  builds and tests an app made from it on every PR, and `scripts/check` keeps it on the repo's
  Rune rev, patches and toolchain.
- **`scripts/bundle-macos.py`**: an app as a macOS `.app`, signed ad hoc, and a zip of it
  (`--universal` for Apple silicon and Intel). The bundle id is `[package.metadata.sleipnir]
  bundle-id`; the template ships the script and asks for its prefix.
- **The desktop app in each release**, as `sleipnir-X.Y.Z-macos-universal.zip`. It isn't
  signed by an Apple Developer ID or notarized yet: macOS asks once before it opens. A
  maintainer builds it from the tag and attaches it (`scripts/release-app.py`).
- **`apps/flockr`** (in progress): Flockr, a terminal rebuilding
  [ZenTerm](https://github.com/praxis-labs-io/zen-term) on Sleipnir. So far: the app with
  canned panes and its scenes, and a local pane host that runs programs on PTYs and ends each
  one's process group on close and quit (at most 3 s). Now usable: your login shell in tabs and
  split panes (⌘T, ⌘D, ⌘⇧D, ⌘W, ⌘1–9, ⌘[ ⌘], ⌘⌥ and ⌘⌃ with an arrow), a tab strip
  titled by each shell, and new panes starting in the shell's folder (zsh is set up for it).
  Its own theme, Flockr (Zen Ink dark, GitHub Light Default light), with the chrome derived
  from the terminal theme as ZenTerm does, and the terminal painted from the same file. The
  dogfood keys: ⌘C, ⌘V, ⌘A and ⌘K (clear) on the focused pane, each in the palette, and the
  Option as Alt switch applied to every pane.
- **`sleipnir-terminal`**: `TermEvent::Cwd { host, path }`, the folder a shell reports with
  OSC 7, read across output chunks and ended by BEL or `ESC \`. `TermEvent` is now
  `#[non_exhaustive]`: a `match` on it needs a `_` arm.
- **`sleipnir-terminal`**: `TerminalView::palette(Option<TermPalette>)`, an app's terminal
  colours (the sixteen, ground, text, cursor and selection) in place of the built-in look, and
  `Command::Clear`, which drops the scrollback, erases the screen and sends the program Ctrl-L.
- **`sleipnir-shell`**: `AppDef::default_theme` (with `register_themes` for an app's own
  themes), what an app paints in until the user picks a theme, and
  `AppDef::shortcut_defaults`, the keys an app ships for shell commands in place of the
  shell's. Every `AppDef` now names the three (`None`, `None`, `&[]` keep today's behaviour).
  Flockr opens the palette with ⌘⇧P and the leader's P only, leaving ⌘K free.

## [0.1.0] - 2026-12-14

The first tagged release: what the repository held when it went public, renamed from Orcflow to
Sleipnir (#115). Nothing is published to crates.io; depend on the tag from git.

### Added

- **`sleipnir-shell`**: the app shell (window, sidebar, palette, settings, toasts, tray), the
  plugin host, `AppDef` and `run`, `Worker` and `Supervisor`, and `testing` (scene checks,
  goldens, `--snap`).
- **`sleipnir-kernel`**, **`sleipnir-settings`**, **`sleipnir-plugin`**, **`sleipnir-i18n`**:
  registries and commands, the settings model and its file store, plugin manifests and
  lifecycle, and compile-time checked UI strings.
- **`sleipnir-ui`**: the design system, from palette, themes and tokens to components, content,
  typography and motion.
- **`sleipnir-chat`**: a chat timeline (with `VirtualTimeline` for long conversations), the
  composer, tool calls, activity groups, the streaming reveal, mention and command suggestions,
  and permission and question docks.
- **`sleipnir-editor`**: a virtualised code view, find, an editor, and a diff viewer with a
  keyboard line cursor and line comments.
- **`sleipnir-terminal`**: an embedded terminal on `alacritty_terminal`'s parser and grid.
- **`sleipnir-blocks`**: onboarding, a feature store, what's new, state pages and app screens.
- **`sleipnir-window-list`**: the OS's list of windows (macOS).
- **Apps**: the reference `desktop` app with example plugins, the `gallery` of every
  component, the `starter` and `menubar` templates, and **Devflow**, a working prototype of a
  dev-session orchestrator on an opencode server, with a live end-to-end driver (#135, #137).
- **Project**: `scripts/check` (format, file size, Rune pin, clippy, rustdoc, tests), golden
  images for every app, CI on macOS with a Windows compile check (#120), cargo-deny, zizmor,
  Dependabot (#116), a code of conduct (#121), a roadmap (#136), this changelog and a release
  workflow that publishes a GitHub release from a `v*` tag.

[Unreleased]: https://github.com/webbegg/sleipnir/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/webbegg/sleipnir/releases/tag/v0.1.0
