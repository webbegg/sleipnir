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
| `scripts/bundle-macos.py` | Makes the macOS `.app`, signed ad hoc, and a zip of it |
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

## Ship it as a .app (macOS)

```sh
python3 scripts/bundle-macos.py --universal
```

builds a release binary for Apple silicon and Intel and writes `target/bundle/{{title}}.app`
and a zip of it to hand out. Without `--universal` it builds for this Mac only, quicker. The
bundle id is `bundle-id` in `Cargo.toml`.

The signature is ad hoc: macOS knows the app wasn't changed, but not who made it, so it asks
before a downloaded copy first opens. On macOS 15 and later, open it once, close the dialog,
then **System Settings › Privacy & Security › Open Anyway** and confirm with an administrator's
password; on earlier macOS, Control-click the app › **Open**. If macOS says it "is damaged", it
was changed on the way: unzip it again with Finder. Signing with an Apple Developer ID and notarizing it removes that step.

## Moving to a newer Sleipnir

In `Cargo.toml`, change every `tag`, then copy that release's Rune `rev` (in the dependencies
and `[patch.crates-io]`), its `rust-toolchain.toml` and its `scripts/bundle-macos.py`. The release's CHANGELOG says what
changed.
