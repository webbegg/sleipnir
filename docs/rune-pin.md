# Bumping Rune

Sleipnir pins Rune (`https://github.com/anomalyco/rune`) to one commit, the same `rev` on every
entry in the root `Cargo.toml`: the dependencies and the `[patch.crates-io]` forks Rune ships.
`scripts/check-rune-pin.py` (run by `scripts/check`) fails when they disagree, or when
`Cargo.lock` is locked to another commit.

A bump is its own PR, with nothing else in it.

1. Pick the new commit (full SHA) on Rune's `main`.
2. Replace the old `rev` on **every** `anomalyco/rune` line of `Cargo.toml`.
3. `cargo update -p rune` (the other Rune packages follow the same source), then confirm
   `python3 scripts/check-rune-pin.py` passes. Make the same change in
   `templates/app/Cargo.toml.liquid` (and its `rust-toolchain.toml`, if Rune needs a newer Rust):
   `python3 scripts/check-template.py` fails until it matches.
4. Read Rune's `CHANGELOG.md` between the two revs (`git log -p <old>..<new> -- CHANGELOG.md`
   in a Rune checkout, or the copy under `~/.cargo/git/checkouts/rune-*/<short-rev>/`), and
   note in the PR body what changes for Sleipnir.
5. Run `scripts/check` and fix what breaks. When Rune is wrong rather than Sleipnir, report it
   upstream with a minimal repro.
6. Run the goldens on a Mac (`SLEIPNIR_REQUIRE_GPU=1 scripts/check goldens_`). If rendering
   changed on purpose, rewrite them (`SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens_`) and look
   at every changed image before committing them; a failing run leaves what it drew under
   `$TMPDIR/sleipnir-goldens/<app>/`.

## Re-check on each bump

Things Sleipnir uses that Rune doesn't promise to keep:

- `rune::image::png_rgba_bytes` (doc-hidden): decodes the golden PNGs in
  `sleipnir_shell::testing::golden` and the tray icon (`crates/sleipnir-shell/src/def.rs`,
  `tray.rs`).
- `rune::runtime_slot` and `runtime_commit_generation` (doc-hidden): per-runtime state for
  `Drum` and `InlineSwap` (`crates/sleipnir-ui/src/typography/drum.rs`, `inline_swap.rs`).
