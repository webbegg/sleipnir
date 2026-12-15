# Changelog

What changes between releases of Sleipnir, its crates and apps. All crates share one version
(`[workspace.package]` in `Cargo.toml`). The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow the policy in
[CONTRIBUTING.md](CONTRIBUTING.md#versions-and-releases). Before 1.0, a minor version may break
anything; [ROADMAP.md](ROADMAP.md) says what each version brings.

## [Unreleased]

### Added

- **`sleipnir.json`**: an optional `"defaultTheme"`, the theme an app opens in until the person
  picks one (`AppDef::default_theme`). Existing configs and apps need no change.
- **`sleipnir-cards`**: a new optional crate for cards an agent brings the person: the Void
  theme (deep blue-black with an ice-cyan accent and ember for what is hot) and the card
  document (typed blocks, actions, facts and a past card's outcome, checked by `Card::parse`), `FactStrip`, a card's states and reference in one
  line, `ResponseCard`, a card drawn with its questions, picks and actions, and `CardStack`,
  one card at a time with a pager and unread marks.
- **`sleipnir-ui`**: the card stack's motion tokens, `motion::{GLIDE, PAGE, DROP, ARRIVE}` with
  their shifts and scales.
- **`sleipnir-chat`**: `prompt`, for a home stage instead of a chat: `PromptPill`, a field that
  grows from a pill into a rounded box and reports its height, and `LastTurn`, the last prompt
  and reply cut at whole words.

### Fixed

- **Building on a release tag** no longer prints ``error: invalid character `{` in package name``
  for every cargo command: Cargo reads every manifest in a git dependency, and the template's
  was named `{{project-name}}`. It is `templates/app/Cargo.toml.liquid` now; an app made from
  the template is unchanged (#152).

## [0.3.0] - 2026-12-15

Usable outside this repo: an app template that builds on a release tag, `.app` bundles, and
the desktop app attached to each release. There is no 0.2.0: the release plumbing its
milestone planned shipped with 0.1.0.

### Added

- **`templates/app`**: a `cargo generate` template for an app in a repo of its own, built on a
  release tag, and [`docs/use-sleipnir.md`](docs/use-sleipnir.md) on depending on a tag. CI
  builds and tests an app made from it on every PR, and `scripts/check` keeps it on the repo's
  Rune rev, patches and toolchain (#139).
- **`scripts/bundle-macos.py`**: an app as a macOS `.app`, signed ad hoc, and a zip of it
  (`--universal` for Apple silicon and Intel). The bundle id is `[package.metadata.sleipnir]
  bundle-id`; the template ships the script and asks for its prefix (#140).
- **The desktop app in each release**, as `sleipnir-X.Y.Z-macos-universal.zip`. It isn't
  signed by an Apple Developer ID or notarized yet: macOS asks once before it opens. A
  maintainer builds it from the tag and attaches it (`scripts/release-app.py`); the release
  stays a draft until it has (#140, #141, #147).

### Fixed

- **Devflow** takes no optional git locks when it reads a worktree, so an agent's `git merge`
  or `git commit` there no longer fails on `index.lock` (#145).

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

[Unreleased]: https://github.com/webbegg/sleipnir/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/webbegg/sleipnir/compare/v0.1.0...v0.3.0
[0.1.0]: https://github.com/webbegg/sleipnir/releases/tag/v0.1.0
