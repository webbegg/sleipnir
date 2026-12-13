# Gallery

Every foundation, component and block of Sleipnir's design system, live, in light and dark.

## What it is

Gallery is the design system's storybook. Each page in its sidebar shows one part of
`sleipnir-ui` the way an app would use it, built from a theme with no colour or size of its
own. It also covers the optional crates (chat, editor, terminal) and the page-level blocks of
`sleipnir-blocks`.

The sidebar groups pages by section: Foundations, Elements, Forms, Feedback, Overlay, Layout,
Navigation, Data, Content, Blocks, Typography & motion, Chat, Editor and Terminal. Many pages
are interactive: type in the chat composer, step through a diff with the keyboard, comment on a
line, click in the terminal.

Because every page is a `--snap` scene, its golden images show each change to what it draws.

## Screenshots

![The chat conversation page](tests/golden/chat-conversation-dark.png)

Chat: a live conversation with replies, tool-call summaries, a composer and a "jump to latest" button.

![The dashboard block](tests/golden/dashboard-dark.png)

Blocks: a dashboard window with stats, a recent list and a chart, built from `sleipnir-blocks`.

![The diff viewer with a line comment](tests/golden/editor-diff-dark.png)

Editor: a unified diff with word-level highlights and a comment on a line.

![The terminal page](tests/golden/terminal-dark.png)

Terminal: ANSI colours, wide and emoji cells, selection, a scrollback bar and the cursor styles.

## Run it

```sh
cargo run -p sleipnir-gallery
```

Gallery has no flags of its own. It opens on the Colours page; the palette and Settings come
from the shell, as in any app.

## What's inside

| Path | What |
| --- | --- |
| `sleipnir.json` | One `shell` window, 1100×760, no smaller than 900×640 |
| `src/lib.rs` | `DEF`, the sidebar groups, `VIEWS` (one per page) and `SCENES` (one per page but the first, plus a few open states such as the lightbox, onboarding steps and the diff's find) |
| `src/foundations.rs` | The foundations pages: colours, typography, spacing and radius, elevation, motion |
| `src/page.rs` | The shared layout of a page |
| `src/elements`, `forms`, `feedback`, `overlay`, `layout`, `navigation`, `data`, `content` | One module per section of `sleipnir-ui` |
| `src/motion` | Numbers and timers, words, flights |
| `src/blocks` | Onboarding, feature store, what's new, dashboard, settings page, list and detail, preview palette |
| `src/chat`, `editor`, `terminal` | The pages for `sleipnir-chat`, `sleipnir-editor` and `sleipnir-terminal` |

Gallery has no plugins and no locales; its text is the demo content of each page.

## Tests

`tests/gallery.rs` mounts every page, checks that each control has an accessible name and that
the page comes to rest, and that each sidebar view opens its page. `tests/goldens.rs` draws
the start and every scene, dark and light, into `tests/golden/` (test `goldens_gallery`), and
`tests/snap.rs` checks that `--snap` leaves the data folder empty. How goldens work, and how to
update them, is in the [root README's Testing section](../../README.md#testing).

To draw one page to a file, for docs or a bug report:

```sh
cargo run -p sleipnir-gallery -- --snap out.png --scene chat-conversation
```
