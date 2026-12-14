# Docs

Most documentation is rustdoc beside the code (`cargo doc --workspace --no-deps --open`).
Where to start, by task:

| Task | Read |
| --- | --- |
| Build an app in its own repo | [`use-sleipnir.md`](use-sleipnir.md): the `templates/app` template, or depending on a release tag by hand |
| Ship a macOS `.app` | [`use-sleipnir.md`](use-sleipnir.md#ship-it-as-a-app): `scripts/bundle-macos.py`, ad-hoc signing, Gatekeeper |
| Build an app in this repo | `crates/sleipnir-shell/src/lib.rs`: "Creating an app", `sleipnir.json`, `AppDef`; then copy `apps/starter` or `apps/menubar` |
| Build UI: tokens, components, blocks | [`ui-library.md`](ui-library.md); see them in `apps/gallery` (`cargo run -p sleipnir-gallery`) |
| Write a plugin | `crates/sleipnir-plugin/src/lib.rs` (a plugin folder, `plugin.json`, tiers) and `crates/sleipnir-shell/src/plugins/mod.rs` (the `ctx` API a plugin's `activate` gets) |
| Verify a change | `AGENTS.md` ("Verifying a change") and `scripts/check` |
| Bump Rune | [`rune-pin.md`](rune-pin.md) |
| Work in this repo as an agent | `AGENTS.md` |
