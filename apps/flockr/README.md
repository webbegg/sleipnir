# Flockr

A terminal on the Sleipnir shell, rebuilding [ZenTerm](https://github.com/praxis-labs-io/zen-term)'s
look and features: tabs and split panes, a chrome derived from the terminal theme, the palette
and ZenTerm's keys, and later workspaces, agents and the `zen` CLI.

## Status

Phase 1, dogfood v0, in progress. Flockr runs your login shell in tabs and split panes:

| Key | Does |
| --- | --- |
| ⌘T | New tab |
| ⌘D / ⌘⇧D | Split right / down |
| ⌘W | Close the pane (the last one closes its tab, the last tab the window) |
| ⌘1–⌘8, ⌘9 | Show that tab, the last tab |
| ⌘[ / ⌘] | Previous / next tab |
| ⌘⌥ + arrow | Focus the pane in that direction |
| ⌘⌃ + arrow | Move the nearest divider |
| ⌘C / ⌘V | Copy the selection / paste (bracketed when the program asks) |
| ⌘A | Select the whole text, scrollback included |
| ⌘K | Clear: the scrollback and screen go, and the shell redraws its prompt |
| ⌘⇧P | The palette, where every action is with its shortcut |
| ⌘= / ⌘- / ⌘0 | Font size (the shell's zoom); the font is Settings › Appearance › Code font |

A pane closes when its shell exits. New panes and tabs start in the focused shell's folder,
which it reports with OSC 7 (a folder named for another machine, as over `ssh`, is ignored); for zsh Flockr adds that itself (below).

It opens in its own theme, Flockr: Zen Ink in dark and GitHub Light Default in light, with
the window's colours derived from the terminal's as ZenTerm derives them. Picking another theme
in Settings › Appearance gives the terminal its built-in colours. Option is Alt (Meta) for the
program unless Settings › Flockr turns it off, so Option+B is a word back in a shell.

### zsh

macOS zsh reports its folder only under Apple's Terminal, so Flockr starts zsh with `ZDOTDIR`
on `<data folder>/shell/zsh`, whose one `.zshenv` hands `ZDOTDIR` back to you (or unsets it),
runs your own `.zshenv`, and adds an OSC 7 hook to `precmd_functions`. Your `.zprofile`,
`.zshrc`, `.zlogin` and history are read from your own folder as usual. An rc that empties
`precmd_functions` loses the hook. Other shells need OSC 7 set up themselves.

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
| `src/lib.rs` | `DEF`, the `Flockr` feature, its `STATE` slot and commands, the settings page and the `split` and `settings` scenes |
| `src/panes.rs` | A tab's pane tree, pure: split, close, rectangles, the neighbour in a direction, resize |
| `src/tabs.rs` | Tabs and their terminals, the key handlers, and the systems that open the host and take titles, folders and exits in |
| `src/keys.rs` | Copy, paste, select all and clear on the focused pane, as palette commands |
| `src/view.rs` | The terminal view: the tab strip (two tabs or more) over the current tab's pane tree |
| `src/theme/` | The `flockr` theme: the Ghostty theme parser, the port of ZenTerm's chrome deriver, its tokens and the terminal's palette |
| `themes/` | Zen Ink and GitHub Light Default, as Ghostty theme files (MIT, credited in `NOTICE`) |
| `src/host/` | The local pane host (Unix): programs on PTYs with herdr-shaped addresses, a `Source` per terminal, exit events, and process-group teardown (HUP, KILL after 2 s; quit in at most 3 s). Closed unless the run is live, so tests and `--snap` start nothing. `zsh.rs` and `zshenv.zsh` are the zsh integration |
| `locales/` | Its strings (English only) |

## Tests

`tests/flockr.rs` runs the app headless. `tests/goldens.rs` draws the start and every scene,
dark and light (`goldens_flockr`), and `tests/snap.rs` checks that `--snap` writes nothing.
`tests/host.rs` runs `/bin/sh` programs on real PTYs through the host (`scripts/check flockr_host`),
and `tests/zsh.rs` a login zsh through the integration with a fake home (`scripts/check osc7`).
`tests/keys.rs` covers the dogfood keys on a canned pane that records what the program is
sent (`scripts/check flockr_keys`). `tests/theme.rs` covers the parser, the deriver and the theme (`scripts/check flockr_theme`).
`tests/panes.rs` covers the pane tree and `tests/tabs.rs` the keys on canned panes
(`scripts/check flockr_panes`).
`tests/bench.rs` is the engine's throughput gate, ignored by default: 64 MiB of mixed ANSI output
shown in at most 2 s (`cargo test -p sleipnir-flockr --release --test bench -- --ignored`; about
1 s on the dev Mac).

```sh
scripts/check flockr
```
