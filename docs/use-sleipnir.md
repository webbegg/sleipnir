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

## Moving to a newer release

Change every `tag`, then copy the new release's Rune `rev` (dependencies and
`[patch.crates-io]`) and its `rust-toolchain.toml`, and read its CHANGELOG section for what to
change in your code.

## Platforms

Sleipnir is built and tested on macOS. The shell compiles on Windows (CI checks it); other
platforms aren't tested yet ([ROADMAP.md](../ROADMAP.md), 0.5.0).

## For Sleipnir's maintainers

`scripts/check-template.py` (in `scripts/check` and CI's lint job) fails when
`templates/app` drifts from the repo: another Rune rev, a different patch list, toolchain or
`rustfmt.toml`, or a tag other than `v` and the workspace version. The release PR that bumps
the version therefore bumps the template's tag too, and any doc line naming a tag. Until a
release includes the template (0.3.0), the docs generate it from `--branch main`; that release
switches them to its `--tag`. `scripts/try-template.py` renders the
template and builds and tests it against the checkout; CI's `template` job runs it on every PR.
