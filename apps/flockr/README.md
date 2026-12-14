# Flockr

A terminal on the Sleipnir shell, rebuilding [ZenTerm](https://github.com/praxis-labs-io/zen-term)'s
look and features: tabs and split panes, a chrome derived from the terminal theme, the palette
and ZenTerm's keys, and later workspaces, agents and the `zen` CLI.

## Status

Phase 1, dogfood v0, in progress. Today Flockr has its window, a terminal view with one tab of
canned output, a New Tab command (`mod+t`) and an Option as Alt switch in its settings. Live
shells on a local PTY, split panes and the Zen Ink theme come next.

## Run it

```sh
cargo run -p sleipnir-flockr
```

The binary is named `flockr`. `SLEIPNIR_DATA_DIR=/some/folder` keeps its settings out of your
real data folder.

## What's inside

| Path | What |
| --- | --- |
| `sleipnir.json` | The `shell` window and the `settings` window; `id` `flockr` names the data folder |
| `src/lib.rs` | `DEF`, the `Flockr` feature and its `STATE` slot (tabs and panes), New Tab, the settings page and the `split` and `settings` scenes |
| `src/view.rs` | The terminal view: the current tab's panes side by side |
| `src/host/` | The local pane host (Unix): programs on PTYs with herdr-shaped addresses, a `Source` per terminal, exit events, and process-group teardown (HUP, KILL after 2 s; quit in at most 3 s). Closed unless the run is live, so tests and `--snap` start nothing |
| `locales/` | Its strings (English only) |

## Tests

`tests/flockr.rs` runs the app headless. `tests/goldens.rs` draws the start and every scene,
dark and light (`goldens_flockr`), and `tests/snap.rs` checks that `--snap` writes nothing.
`tests/host.rs` runs `/bin/sh` programs on real PTYs through the host (`scripts/check flockr_host`).
`tests/bench.rs` is the engine's throughput gate, ignored by default: 64 MiB of mixed ANSI output
shown in at most 2 s (`cargo test -p sleipnir-flockr --release --test bench -- --ignored`; about
1 s on the dev Mac).

```sh
scripts/check flockr
```
