# Use Sleipnir from your own repo

Sleipnir isn't on crates.io (crates.io refuses git dependencies, and Rune is one), so an app
outside this repo depends on a **release tag** from git. The [releases](https://github.com/webbegg/sleipnir/releases)
list the tags, and [CHANGELOG.md](../CHANGELOG.md) says what each changed. Before 1.0 a minor
version may break things ([CONTRIBUTING.md](../CONTRIBUTING.md#versions-and-releases)).

## Start from the template

`templates/app` is a complete app (a view, a feature with a command, a settings page, its own
strings, headless tests) set up to build against a tag. With
[cargo-generate](https://github.com/cargo-generate/cargo-generate)
(`cargo install cargo-generate --locked`):

```sh
cargo generate --git https://github.com/webbegg/sleipnir --branch main templates/app
cd my-app
cargo run
```

It asks for the project's name (its crate, binary and data folder `id`) and the app's name as
people see it. The app it makes depends on the latest release's tag (`Cargo.toml`). The
template first ships in a release with 0.3.0; from then on, `--tag vX.Y.Z` instead of
`--branch main` takes the template as it was at that release.

The first build compiles Sleipnir and Rune from source: several minutes, and a few GB in
`target/`. Later builds are quick.

## Add it to a crate you already have

An app needs four things from the release it builds on; the template has them all:

1. **Sleipnir's crates by tag**, all on the same one:
   ```toml
   [dependencies]
   sleipnir-shell = { git = "https://github.com/webbegg/sleipnir", tag = "v0.1.0" }
   sleipnir-ui = { git = "https://github.com/webbegg/sleipnir", tag = "v0.1.0" }
   ```
   Take the others (`sleipnir-kernel`, `sleipnir-chat`, `sleipnir-editor`, …) the same way, and
   `features = ["testing"]` on `sleipnir-shell` in `[dev-dependencies]` for headless tests.
2. **Rune on that release's rev**: each Rune crate the app names directly (`rune`,
   `rune-i18n`, …) with the `rev` in that tag's root `Cargo.toml`. Another rev builds a second
   Rune, whose types don't match Sleipnir's.
3. **Rune's `[patch.crates-io]` block**, copied from that tag's root `Cargo.toml`. Cargo applies
   patches only from the top-level project, so Sleipnir's can't reach your app; without them
   the build picks crates.io's `winit`, `naga` and the rest instead of Rune's forks, and fails.
4. **That tag's `rust-toolchain.toml`**. Rune follows a recent stable Rust, and an older one
   fails to resolve its dependencies.

Sleipnir's root `Cargo.toml` also sets `[profile.dev]` so the per-frame crates (`rune`,
`rune-text`, `rune-image`, `parley_engine`) are optimized even in debug builds; copy it, or
debug builds draw slowly.

Then write your app: an `AppDef` and a `sleipnir.json`, handed to `sleipnir_shell::run`. The
rustdoc of `sleipnir-shell` ("Creating an app") describes both
(`cargo doc -p sleipnir-shell --open` in your app).

## Ship it as a .app

`scripts/bundle-macos.py` (in the template; copy it from a release otherwise) makes the macOS
app, run in the folder with the app's `Cargo.toml` and `sleipnir.json`:

```sh
python3 scripts/bundle-macos.py --universal
```

It builds a release binary for Apple silicon and Intel (`rustup target add
aarch64-apple-darwin x86_64-apple-darwin` once; without `--universal`, for this Mac only),
then writes `<name>.app` and `<id>-<version>-macos-universal.zip` into `target/bundle/`. The
name and `id` come from `sleipnir.json`, the version from `Cargo.toml`, and the bundle
identifier from `Cargo.toml` too, a reverse-DNS name you own:

```toml
[package.metadata.sleipnir]
bundle-id = "com.example.my-app"
```

`--profile dev` bundles a debug build, `--bin` picks one of several binaries, and
`MACOSX_DEPLOYMENT_TARGET` sets the oldest macOS it runs on (default 11.0).

The app is **signed ad hoc**: macOS can tell it hasn't been changed since, but not who made
it, so it asks before a downloaded copy first opens. Tell people how to get past that once:

- **macOS 15 and later:** open it once and close the dialog that says Apple couldn't check it,
  then **System Settings › Privacy & Security › Open Anyway** (shown for about an hour after
  that attempt) and confirm with an administrator's password.
- **Earlier macOS:** Control-click the app › **Open**.
- **If macOS says the app "is damaged"**, its seal was broken on the way (an unzip tool that
  changed its files, say): unzip it again with Finder, or, trusting where it came from, clear
  the download mark with `xattr -dr com.apple.quarantine /path/to/App.app`.

Signing with an Apple Developer ID and notarizing removes that step; Sleipnir doesn't do it
yet ([ROADMAP.md](../ROADMAP.md)).

## Moving to a newer release

Change every `tag`, then copy the new release's Rune `rev` (dependencies and
`[patch.crates-io]`), its `rust-toolchain.toml` and its `scripts/bundle-macos.py`, and read its CHANGELOG section for what to
change in your code.

## Platforms

Sleipnir is built and tested on macOS. The shell compiles on Windows (CI checks it); other
platforms aren't tested yet ([ROADMAP.md](../ROADMAP.md), 0.5.0).

## For Sleipnir's maintainers

`scripts/check-template.py` (in `scripts/check` and CI's lint job) fails when
`templates/app` drifts from the repo: another Rune rev, a different patch list, toolchain or
`rustfmt.toml`, a bundler other than `scripts/bundle-macos.py`, or a tag other than `v` and
the workspace version. The release PR that bumps
the version therefore bumps the template's tag too, and any doc line naming a tag. Until a
release includes the template (0.3.0), the docs generate it from `--branch main`; that release
switches them to its `--tag`. `scripts/try-template.py` renders the
template and builds, tests and bundles it against the checkout; CI's `template` job runs it on
every PR. The release workflow bundles the desktop app (`--universal`) and attaches the zip to
the release; a PR changing it or the bundler builds the zip without releasing.
