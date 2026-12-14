# Devflow

A dev-session orchestrator: role sessions of coding agents on an opencode server.

> [!NOTE]
> Devflow is a working prototype, not a release. Every step of a flow is built and a live
> driver runs one whole flow on a real server, but it is tested on macOS only, its plan lives
> outside this repo, and what is described here can change.

## What it is

Devflow takes a ticket through a flow and shows each step in one window. A flow is research and
triage, a grill only when the ticket lacks information, a spec and tickets, parallel agents that
build them, a review and a retro. Each step is a session of a coding agent with a role (research,
implementer, merger, fix, diagnose, planning, code review, retro), and each role has its own
model, set in Settings.

The agents run on an [opencode](https://opencode.ai) server that Devflow starts itself
(`opencode serve`) and talks to over its HTTP, event-stream and PTY routes. A flow's files
(`FLOW.md`, the spec, the ticket files) live in the target repo under `.scratch/<slug>/`, so a
flow can also be resumed in a plain session.

It demonstrates a real app on Sleipnir: the shell, `sleipnir-chat` for the session view,
`sleipnir-editor` for the review diff and its line comments, `sleipnir-terminal` for terminals
on a session's folder, and `sleipnir-blocks` for state pages.

## Screenshots

These are drawn from fixture data (`--snap` never reaches a server), not from a live run.

![The build board of a flow](tests/golden/flow-board-dark.png)

The build board: a queue, running agents, tickets waiting on you, review and done.

![A session waiting on a permission](tests/golden/session-permission-dark.png)

A role session: the chat transcript and a permission dock with Allow once, Allow always and Deny.

![The review screen with a comment on the diff](tests/golden/flow-review-dark.png)

Review: the flow's diff with a line comment, ready to send to a fix session.

![A terminal on a session's worktree](tests/golden/terminal-dark.png)

A Terminal tab next to the session's Transcript, on the session's worktree.

## Run it

```sh
cargo run -p sleipnir-devflow
```

The binary is named `devflow`. A live run needs, before it starts anything:

- `opencode` on your `PATH`, version 2.4.x (the range the client is tested against), or its
  path set in Settings › Devflow;
- the skills folder the flow uses (the `skillsDir` setting). Its default,
  `~/.marcsh/packs/webbegg/marcsh-matt/skills`, is where marcsh's
  `/agents install webbegg/marcsh-matt` puts the [marcsh-matt](https://github.com/webbegg/marcsh-matt)
  pack; a clone anywhere else works once its `skills/` path is set in the same page.

If one is missing or unsupported, the home shows a page that says what was found and offers to
open Settings. The settings file is `devflow.json` in the app's data folder. The live modules
(`live*.rs`, `sidecar/`) are compiled on Unix only.

`SLEIPNIR_DATA_DIR=/some/folder` keeps its settings and data out of your real data folder.

## What's inside

| Path | What |
| --- | --- |
| `sleipnir.json` | A `shell` window (1100×720) and a `settings` window beside it |
| `src/lib.rs` | `DEF`, the module map and the `--snap` scenes |
| `src/config.rs`, `settings_page.rs` | `devflow.json`, the roles and their models, and Settings › Devflow |
| `src/sidecar/` | Finding `opencode`, its version, starting and stopping `opencode serve`, stale servers (Unix) |
| `src/client/` | The opencode HTTP client, its event stream and PTY socket |
| `src/live*.rs` | The live gate and the effects that link the app to the server |
| `src/session/` | Role sessions: run state from the server's events, the transcript and the session view |
| `src/terminal/` | Terminals on a session's folder or on opencode's own TUI |
| `src/flow/` | A flow's files in the repo, triage decisions, tickets, worktrees, review |
| `src/flows/` | The flows list, the new-flow form, the board, review and the flow view |
| `src/home.rs`, `state.rs`, `feature.rs` | The home view, the app's state and the feature that registers it all |
| `locales/app/en.json` | Its strings, read with `t!` (English only) |

## Tests

Unit tests sit beside the code; `tests/` drives the app headless, mostly against recorded opencode
events in `tests/fixtures/` and fake `opencode` scripts. `tests/record.rs` re-records those
fixtures against a real server, makes live model calls and is `#[ignore]`d, so run it by hand.

`tests/e2e_live.rs` (test `devflow_e2e_live_whole_flow`, also `#[ignore]`d) drives one whole flow
unattended on a real server, from a new flow through the retro, on a throwaway crate, with a
scripted user answering permissions and forms, and writes a timeline and `REPORT.md` to an `out/`
folder it never deletes: `cargo test -p sleipnir-devflow --test e2e_live -- --ignored --nocapture`.
`DEVFLOW_E2E_STOP_AFTER=<phase>` ends it early, `DEVFLOW_E2E_SKILLS=<folder>` points it at a
skills folder other than the default; its module doc lists every knob. It never works around a
product bug: it stops with the phase and the reason, as a finding in the report.

`tests/goldens.rs` draws the start and every scene, dark and light, for the main window and the
settings window, into `tests/golden/` (test `goldens_devflow`), and `tests/snap.rs` checks that
`--snap` leaves the data folder empty. How goldens work, and how to update them, is in the
[root README's Testing section](../../README.md#testing).

```sh
scripts/check devflow
SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens
```
