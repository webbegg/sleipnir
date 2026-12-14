# {{title}}

An app on the [Sleipnir](https://github.com/webbegg/sleipnir) shell, which brings the window,
sidebar, command palette, settings, toasts and tray. The app brings its views, features and
settings pages.

## Run it

```sh
cargo run
```

The first build compiles Sleipnir and Rune from source and takes several minutes; later ones are
quick. `SLEIPNIR_DATA_DIR=/some/folder cargo run` keeps its settings out of your real data
folder.

## What's inside

| Path | What |
| --- | --- |
| `sleipnir.json` | Who it is (`id` names its data folder, `name`) and its windows: the main one and its settings window |
| `src/lib.rs` | `DEF`, the app: its feature, state, view, settings page, strings and scenes |
| `src/main.rs` | Runs `DEF` |
| `build.rs`, `locales/` | Its strings, built into a catalog with compile-time checked keys |
| `tests/` | Headless tests of the app, and a `--snap` check |
| `rust-toolchain.toml`, `Cargo.toml` | The Rust version, Sleipnir's release tag, and the Rune pin that release needs |

## Tests

```sh
cargo test
```

`tests/app.rs` runs the app headless, with no window: `DEF.check()`, every scene through
`check_scenes`, its view, command and setting. `tests/snap.rs` draws each scene with `--snap`
and checks it writes nothing; without a GPU it skips (`SLEIPNIR_REQUIRE_GPU=1` makes that a
failure).

To guard what it draws with golden images, add a `tests/goldens.rs` calling
`sleipnir_shell::testing::golden::goldens(&DEF, dir)`, then draw them once with
`SLEIPNIR_UPDATE_GOLDENS=1 cargo test goldens` and look at each.

## Moving to a newer Sleipnir

In `Cargo.toml`, change every `tag`, then copy that release's Rune `rev` (in the dependencies
and `[patch.crates-io]`) and its `rust-toolchain.toml`. The release's CHANGELOG says what
changed.
