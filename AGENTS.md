# AGENTS.md

Sleipnir is an app framework on the [Rune](https://github.com/anomalyco/rune) GPU UI
framework, plus the apps built on it. An app is an `AppDef` (Rust) and a `sleipnir.json`
(what it mounts) handed to `sleipnir_shell::run`; the shell brings the window, sidebar, palette,
settings, toasts, tray and the plugin host.

## Layout

| Path | What |
| --- | --- |
| `crates/sleipnir-shell` | The app shell and plugin host; `AppDef`, `run`, `testing` |
| `crates/sleipnir-kernel` | Registries: tracked slots, overlays, lifecycle scheduler, commands |
| `crates/sleipnir-settings` | The settings model, its JSON form, the debounced file store |
| `crates/sleipnir-plugin` | Plugin manifest, folders by tier, the `Life` machine (no VM) |
| `crates/sleipnir-ui` | Design system: palette, themes, tokens, and components from elements to content, typography and motion |
| `crates/sleipnir-chat` | Chat on `sleipnir-ui`, an optional crate: the timeline, bubbles and replies, a turn's tail, the composer, tool calls, activity groups, console and file cards, the streaming reveal, mention and command suggestions, the permission and question docks |
| `crates/sleipnir-cards` | Cards on `sleipnir-ui`, an optional crate: the Void theme and the card document an agent sends (typed blocks, actions, facts), read and checked by `Card::parse` |
| `crates/sleipnir-editor` | Code on `sleipnir-ui`, an optional crate: a virtualised read-only code view, find and its bar, an editor on rune-kit's `CodeEditor` with a status line |
| `crates/sleipnir-terminal` | A terminal on `sleipnir-ui`, an optional crate: a VT engine (`alacritty_terminal`'s parser and grid) fed by a `Source`, a worker that batches output, immutable snapshots with a row cache, `Terminal::canned` for scenes, and the grid widget with keys, paste, mouse, selection and a scrollback bar |
| `crates/sleipnir-blocks` | Page-level blocks on `sleipnir-ui`: onboarding, feature store, what's new, state pages, and app screens (dashboard, settings page, list & detail, preview palette) |
| `crates/sleipnir-i18n` | UI strings with compile-time checked keys |
| `crates/sleipnir-window-list` | The OS's list of windows (macOS) |
| `apps/desktop` | Sleipnir's reference app, with example plugins |
| `apps/devflow` | Devflow, a dev-session orchestrator (in progress; plan outside the repo) |
| `apps/starter`, `apps/menubar` | Templates to copy for a new app in this repo |
| `templates/app` | The `cargo generate` template for an app in its own repo, on a release tag (`docs/use-sleipnir.md`) |

## The app contract

- `sleipnir.json` next to the app's `Cargo.toml`, built in with `include_str!`: format 1,
  camelCase, unknown fields refused; `id` names the app's data folder. Documented in
  `crates/sleipnir-shell/src/lib.rs` ("Creating an app").
- `AppDef` fields: `config`, `version`, `scenes` (for `--snap`), `bundled` plugins,
  `features`, `views`, `settings_pages`, `set_locale`, `tray_icon`, `tray_state`.
- Every app's tests call `AppDef::check`, `testing::check_scenes(&DEF, &[])` (its start and
  every scene mount, name every control, give no two siblings one key, and come to rest with
  Reduce motion on), `testing::golden::goldens` (in `tests/goldens.rs`, test `goldens_<app>`), and
  `testing::golden::snap_writes_nothing` (in `tests/snap.rs`, test `snap_writes_nothing_<app>`:
  a `--snap` of every scene leaves an empty `SLEIPNIR_DATA_DIR` empty).

## Verifying a change

- An app outside the repo is made from `templates/app`: a change to the public API keeps it
  building (`scripts/try-template.py`, CI's `template` job), and a Rune or toolchain bump
  updates it too (the template check, 16, fails until it does).
- Run `scripts/check` before every commit, not raw `cargo test`. It runs, in order: the
  format check (10; `cargo fmt --all` fixes it, per `rustfmt.toml`), the file-size check (13), the Rune pin check (14), the template check (16), clippy with `-D warnings` (11), `cargo doc` with `-D warnings` (15), the tests (12),
  stopping at the first failure with that exit code.
- `scripts/check <filter>` runs only the tests whose name contains `<filter>`, and fails when
  none ran. Name new tests so a filter can pick them out.
- With cargo-nextest installed (`cargo install cargo-nextest --locked`) tests get per-test
  timeouts from `.config/nextest.toml`; without it `scripts/check` falls back to `cargo test`.
- Dependencies: `deny.toml` (cargo-deny, run by `.github/workflows/security.yml` on every PR,
  on main and weekly) refuses known vulnerabilities, wildcard versions and git sources other
  than Rune's. Dependabot proposes crates.io and action updates, never Rune.
- Source files stay under 1,500 counted lines (warning over 800): split them, don't grow them.
- No `unsafe` (`unsafe_code = "deny"`; only `sleipnir-window-list` allows it, at its OS calls).
- No `unwrap`/`expect` outside tests (clippy warns, and `-D warnings` makes it fatal).
- `target/` grows without bound: cargo never deletes stale artifacts. Each checkout or
  worktree builds into its own `target/`; never point `CARGO_TARGET_DIR` at another
  checkout's (two source trees then fight over one lock and pile up both sets of
  artifacts). Run `cargo clean` after a Rune bump, and prune now and then with
  `cargo sweep --time 14` (`cargo install cargo-sweep`).
- Golden images: each app's start and scenes, dark and light (and its settings window beside
  the main one, if it has one), in `apps/<app>/tests/golden/`. A change to what a window draws
  updates its goldens in the same PR: `SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens`, then
  look at every changed PNG; a golden no scene draws any more fails until removed (updating
  removes it). They are
  made on a Mac; CI skips them (`SLEIPNIR_SKIP_GOLDENS=1`), and without a GPU they are skipped
  unless `SLEIPNIR_REQUIRE_GPU=1`. A failing run writes what it drew to
  `$TMPDIR/sleipnir-goldens/<app>/<name>-actual.png`.

## Rune

- One rev everywhere: every `anomalyco/rune` entry in `Cargo.toml`, dependencies and
  `[patch.crates-io]`, uses the same `rev`, and `Cargo.lock` agrees (`scripts/check` enforces it).
- Bump it only in a dedicated PR, following `docs/rune-pin.md`.
- When Rune is wrong, report it upstream with a minimal repro rather than working around it
  here; a workaround that can't wait names the upstream issue in a comment.

## Git

- Branch from `main` (`type/desc`, e.g. `fix/settings-store`); changes land through PRs only.
- One finished unit per commit; the commit message says why.

More docs: `docs/README.md`.
