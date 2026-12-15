# Contributing to Sleipnir

Sleipnir is a personal project. Issues are welcome; pull requests from outside are not accepted
(the repository only lets collaborators open them). If you have a fix in mind, describe it in an
issue, with the code if it helps, and it can land from there. Issues and discussion here follow
the [Code of Conduct](CODE_OF_CONDUCT.md).

## Filing an issue

- **A bug?** Use the bug report form. Include the smallest steps or code that show it, the
  commit (`git rev-parse --short HEAD`) and your platform. For anything visual, a scene drawn
  with `cargo run -p <app> -- --snap out.png --scene <name>` says more than a description.
- **A component, block, shell feature or plugin API you need?** Use the feature request form,
  and say what you are building and where Sleipnir gets in the way.
- **A bug in Rune itself?** If it reproduces in [Rune](https://github.com/anomalyco/rune)
  without Sleipnir, report it there with a minimal repro.
- **A security problem?** Never in a public issue: see [SECURITY.md](SECURITY.md).

## Building it locally

You need macOS, [rustup](https://rustup.rs) and Python 3. The toolchain is pinned in
`rust-toolchain.toml` and installs itself. [cargo-nextest](https://nexte.st) is optional and
gives tests per-test timeouts:

```sh
cargo install cargo-nextest --locked
```

Then:

```sh
cargo run -p sleipnir-gallery   # see every component
scripts/check                  # what CI runs (CI skips goldens and also runs the scripts' own tests)
```

`scripts/check` stops at the first failing stage:

| Exit | Stage | Fix |
| --- | --- | --- |
| 10 | format | `cargo fmt --all` |
| 13 | file size | split the file: source files stay under 1,500 counted lines (code, not tests, blanks or comments) |
| 14 | Rune pin | every Rune entry uses the one `rev` (see `docs/rune-pin.md`) |
| 11 | clippy (`-D warnings`) | no `unwrap`/`expect` outside tests, no `unsafe` |
| 15 | rustdoc (`-D warnings`) | fix the broken intra-doc link |
| 12 | tests | |

Golden images are drawn on a Mac with a GPU (CI skips them);
`SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens` redraws them.

## Conventions

The full list is in [AGENTS.md](AGENTS.md); it is written for coding agents but explains how the
code is laid out for anyone reading it. The design system's rules (tokens only, six type sizes,
the spacing scale, one accent per screen) are in [docs/ui-library.md](docs/ui-library.md).

## Versions and releases

All crates and apps share one version, `[workspace.package]`'s in `Cargo.toml`, and follow
[semver](https://semver.org). Before 1.0:

- a **minor** version (0.2.0 → 0.3.0) may break anything: Sleipnir's public Rust API, the
  `sleipnir.json` format, the plugin API, or the settings and approval files on disk;
- a **patch** version (0.2.0 → 0.2.1) only fixes, and breaks none of those;
- a Rune bump that changes Sleipnir's public API is a minor version.

From 1.0 those contracts are frozen, and breaking one is a major version
([ROADMAP.md](ROADMAP.md)). Nothing is published to crates.io: a release is a git tag.

A change someone using Sleipnir would notice gets a line under `## [Unreleased]` in
[CHANGELOG.md](CHANGELOG.md), in the PR that makes it. To cut a release:

1. In one PR, set the version in `Cargo.toml` (and `Cargo.lock`, with `cargo check`) and the
   `tag` in `templates/app/Cargo.toml.liquid` and any doc line naming a tag (`scripts/check` names
   one left behind), and rename
   `## [Unreleased]` to `## [X.Y.Z] - YYYY-MM-DD`, leaving a new empty `## [Unreleased]` above
   it and updating the links at the bottom.
2. Once it is merged, check the desktop app still builds for Apple silicon and Intel, on a Mac
   with both Rust targets (`rustup target add aarch64-apple-darwin x86_64-apple-darwin`):
   `scripts/release-app.py --dry-run` builds main as it is now, uploads nothing, and prints
   the commit it built.
3. Tag that commit and push the tag:
   `git tag -a vX.Y.Z -m vX.Y.Z <commit> && git push origin vX.Y.Z`.
   A pushed `v*` tag is never moved or deleted; a mistake is fixed by the next patch version.
4. `.github/workflows/release.yml` checks that the tag is on main and names the workspace
   version, and makes a draft GitHub release with that section as its notes
   (`scripts/release-notes.py vX.Y.Z` prints them locally). Only people with write access
   see a draft.
5. Once the draft is there, `scripts/release-app.py vX.Y.Z` (with `gh` logged in, with write
   access to the repo) builds the desktop app from the tag in a temporary worktree,
   attaches `sleipnir-X.Y.Z-macos-universal.zip` and publishes the release, so it is never
   out without its app. It never replaces an app already there; if publishing fails, running
   it again only publishes. Rune and the other dependencies come from the dry run's build,
   so this is much quicker. Building on a Mac rather than in CI is deliberate: a hosted
   macOS runner took most of an hour.

## License

Sleipnir is [MIT](LICENSE) licensed.
