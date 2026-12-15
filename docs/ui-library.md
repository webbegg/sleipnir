# The UI library

Sleipnir's UI is built from pieces that fit together like Lego, organised as Nuxt UI or shadcn
organise theirs. They are extracted from two Rune apps whose look we want:
[opencode-rune](https://github.com/anomalyco/opencode-rune) (dense and web-like: hairline rings,
stacked shadows, instant hover) and hex, a native macOS app on Rune that is not public (two
text rails, concentric radii, six type sizes, nothing moving when content changes). Where this
document says a piece or rule comes from hex, that is its source; the rules themselves are
written out here in full.

See every piece in light and dark in the gallery: `cargo run -p sleipnir-gallery`.

## Layers

| Layer | What | Where |
| --- | --- | --- |
| L0 Primitives | Rune's elements, and rune-kit's controls and headless behaviour (Button, Select, Combobox, Menu, Popover, Dialog, Toast stack, Table, Tree, SplitView…) | Rune, used as is |
| L1 Foundations | The `Theme` handle and its tokens: colour roles, type roles, spacing, radius, elevation, tones, motion | `sleipnir_ui::foundations` |
| L2 Components | rune-kit controls in our style, pieces ported from opencode-ui and hex, and new ones, by category | `sleipnir_ui::{layout, elements, forms, data, navigation, overlay, feedback, typography, motion}` |
| L3 Blocks | Whole sections: app shell, settings page, list and detail, command palette, onboarding… | `sleipnir-blocks` |

We style rune-kit; we don't rebuild it. A piece is ported from opencode-ui or hex only where
rune-kit lacks it, and a rune-kit bug is reported upstream (see `AGENTS.md`, "Rune").

## The component contract

- **A function or a builder that ends in `.build(t: Theme) -> El`.** Its callbacks are generic
  over the app's state (`impl Fn(&mut S, &mut Tx)`), so any app can use it.
- **No state of its own.** Behaviour that needs state is a small machine beside it (an `enum`
  and `step(event) -> effects`, as rune-kit's `headless` does); the app keeps the state and
  passes it in. Cancel puts back what was there.
- **Popups go into the overlay layer** the view is handed (`&mut Vec<El>`), mounted once at the
  root; Escape closes only the top one.
- **Named and keyed.** Every control has an accessible name and a stable key derived from the
  caller's key, so `check_scenes` passes and tests can find it.
- **One file per component**, under the 1,500-line limit.
- **In the gallery.** Each component has a gallery page or section, so its golden images show
  every change to it, and its machine has unit tests.

## Rules

Adopted from hex's design system, and checked in review.

1. **Tokens only.** A component reads colours and type from the `Theme` and sizes and motion
   from `foundations`. No colour literal outside the theme; a number the tokens lack becomes a
   new named token.
2. **Six type sizes** (22, 18, 14, 13, 12, 11), named by role (`TextRole`). Hierarchy steps
   size or colour, never two styles of one size side by side. Numbers that change in place are
   tabular; mono is for code, paths and commands.
3. **A 4 pt spacing scale** (2, 4, 8, 12, 16, 24, 32, 48) and two rails per page side: the card
   edge (16) and the text rail (32), where titles, section labels and row text start.
4. **Concentric radii.** A shape inside a rounded one rounds by what is left
   (`inner = outer - inset`); further in than the curve it takes its own token. The pairs in
   use are checked at compile time.
5. **One accent per screen.** At most one primary button: the thing the person came to do.
   Danger is for destructive and armed actions only.
6. **Few visible actions.** A header shows one to three; the rest go in an overflow menu, with
   the destructive choice last, ending in "…" and confirmed in two steps.
7. **Hover is instant, and only on one target.** A window root sets
   `hover_motion_within(INSTANT, INSTANT)` once (the shell still fades its hovers; it adopts
   this in P3). Hover fills belong to things that are one
   clickable target (list rows, menu rows, sidebar items), never to a settings row around its
   control. What hover reveals also shows on keyboard focus, and always shows when the pointer
   can't hover.
8. **Nothing moves when content changes.** Reserve room for the widest label, a count that
   ticks, a status that appears.
9. **Motion has names, and nothing bounces.** Menus open at once; panels slide on `PANEL`;
   under Reduce Motion Rune shortens every move, so components need no reduced variant.
10. **Verify by looking.** A change to what a component draws updates its goldens in the same
    PR, after looking at every changed image.

## Catalogue

Source: **kit** = style rune-kit's; **oc** = port from opencode-rune; **hex** = port from hex;
**new** = build it. The research behind each entry (with file and line references in the
reference apps) is kept outside the repo, in the maintainers' notes.

### Foundations (P0)

Theme handle (kit `Kit` + `Pal` + hairline + density) · colour roles · tones · text roles ·
spacing and metrics per density · radii and the concentric rule · elevation · motion tokens ·
focus ring (oc) · icon set (hex).

### Elements (P1)

| Component | Source |
| --- | --- |
| Button, IconButton | kit |
| SplitButton, ButtonGroup | oc, new |
| Badge, Tag (tones) | hex, kit |
| StatusPill, StatusDot, PulsingDot | hex, oc |
| Chip (filter, removable) | hex |
| Kbd: flat keycaps, a physical keycap tray | oc, hex |
| Avatar, AvatarGroup (+N) | hex, new |
| IconTile | hex |
| Link | new |
| DisclosureArrow | oc |
| LabeledDivider | oc |

### Forms (P1)

| Component | Source |
| --- | --- |
| Field (label, help, error) | kit |
| TextInput, TextArea, NumberField | kit |
| SearchField, FilterField | oc, hex |
| Select, QuietSelect, ValueButton | kit, hex |
| Combobox | kit |
| Checkbox, Radio, Switch | kit |
| ChoiceCard (mode card) | oc, hex |
| Slider, SegmentedControl (room for its widest label) | kit, hex |
| ShortcutRecorder | kit, hex |
| ColorPicker, DatePicker, TimeField | kit |
| Settings rows: toggle, described, with icon, managed | hex |
| InlineRename | oc |
| Dropzone | oc |
| Form validation | new |

### Overlay (P2)

| Component | Source |
| --- | --- |
| OverlayStack (one modal, one menu; Escape closes the top) | hex, oc |
| Modal, Dialog (S/M/L/XL, grows from 0.96) | hex, oc, kit |
| ConfirmDialog, AlertDialog | new |
| InlineConfirm (two-step destructive) | hex |
| Sheet, Drawer | oc |
| Popover (anchored by key), HoverCard, Tooltip | kit, oc |
| FloatingCapsule, CapsuleConfirm (OS overlay windows) | hex |

### Feedback (P2)

| Component | Source |
| --- | --- |
| Toast, ToastStack (progress, outcome, undo) | kit, oc |
| Alert, Banner, Callout | hex, new |
| EmptyState, UnavailableState | hex, oc |
| Skeleton | oc |
| Progress, ProgressCircle, ring meter | kit, hex |
| Spinner, Loader | kit |
| ShimmerText | oc, hex |
| LevelMeter, CountdownRing | hex |
| CopiedTick | oc |
| PermissionControl (Allow → Waiting → Allowed) | hex |
| Tips | oc |

### Layout (P3)

| Component | Source |
| --- | --- |
| AppShell (ground + raised panel) | oc, hex |
| Titlebar, Toolbar | kit |
| Page, PageHeader (gives way as room runs out), Section | hex, oc |
| Card (rows that fold away) | hex |
| SplitPane, ResizeHandle | kit, oc |
| DockableSidebar (hover peek) | kit, oc |
| MasterDetail | hex |
| ScrollArea (edge fades) | oc, hex |
| Divider, BottomDock | kit, oc |

### Navigation (P3)

| Component | Source |
| --- | --- |
| Tabs (underline, segmented), TabStrip | kit, oc, new |
| Breadcrumb | oc |
| SidebarNav, NavItem (keycaps on hover) | hex, oc |
| CommandPalette | oc, shell |
| SearchPopover | hex |
| Dropdown and context menus (submenu aim, press-drag-release) | kit, oc |
| KeySequenceHint | oc |
| Stepper, Pagination | new |

### Data (P4)

| Component | Source |
| --- | --- |
| List, ListRow (sliding highlight, sticky group headings) | oc, hex |
| SourceList (selection is the focus) | hex |
| ListItem (hover actions replace its time) | hex |
| GroupHeading, relative day labels | hex |
| Table | kit |
| Tree, FileTree | kit, oc |
| DescriptionList | hex |
| StatTiles, StatStrip | hex |
| Charts: line, bar (kit presets), DailyBars, Heatmap, HourStrip | kit, hex |
| Timeline, ActivityFeed | new |
| SelectionBar | hex, oc |
| SortableList, Accordion, Collapsible | kit |

### Content (P4b, `sleipnir_ui::content`)

| Component | Source |
| --- | --- |
| Prose (Markdown on our type, `prose_style`) | kit, oc |
| CodeBlock (language, Copy, Wrap) | kit, oc |
| DiffStat, DiffFileHeader, `diff_view`, `diff_look` (rune-kit's diff colours from the Pal's diff inks and our syntax colours) | kit, oc |
| ImageGallery (justified rows), Lightbox | kit, oc |

### Typography and motion (P6, `sleipnir_ui::typography`, `sleipnir_ui::motion`)

| Component | Source |
| --- | --- |
| RollingNumber (digits roll to a new value; rune-kit's RollingText on our tokens, tabular digits, trailing) | kit, oc |
| LiveTimer (an app-held `LiveText`, so a tick rebuilds nothing; the widest digits reserved), `clock_text` | hex |
| Drum (a status word rises into place), InlineSwap (a word glides in width and dissolves; on a prefix change only the suffix) | oc |
| Flight (one matched id and the `FLY` token on both ends of a shared-element flight); the Lightbox flies from its thumbnail | hex, oc |
| `presence`: `fade` and `soft` enter/exit Transitions, exits quicker than enters | hex |

hex's Roll (old words leave before new ones arrive; a burst shows only the last) is how Drum
and InlineSwap behave, not a type of its own. Under Reduce Motion Rune matches nothing and
jumps scale and travel, keeping a short crossfade: a flight or a `soft` card fades in place, a
Drum lands at once, InlineSwap's width lands at once while its words crossfade, and a
RollingNumber's changing digits land at once (pass `cx.is_reduced_motion()` to its
`reduced_motion` so digits that enter land at once too). hex's
screenshot flights move OS windows and stay out (D9 in the feature doc).

### Blocks (P5, `sleipnir-blocks`)

| Block | Source |
| --- | --- |
| `onboarding`: OnboardingFrame, StepHeading, StepActions (Continue →, Skip →), PermissionStep (rows ending in PermissionControl), ReadyFinale | hex |
| `features`: FilterBar (chips as one radio group, with counts), FeatureCard (its switch the one control), FeatureGroup (folding, as many 280 pt columns as fit), FeatureSetup (the opt-in screen of a feature that is off) | hex |
| `feed`: WhatsNew (dated entries grouped by day, newest first), StatePage (a whole page that is empty, unavailable or failed) | hex |
| `dashboard`: DashboardShell (AppShell with a brand header, the app's nav and a pinned foot; a titlebar of the page's title and actions), DashboardPage (a header, a stats row, panels in two columns) | oc |
| `settings`: SettingsPage (a rail of pages and a search beside the current page; the search ranks the app's entries into Pages and Settings, lit by the arrows), `rank` | oc, hex |
| `list_detail`: ListDetailPage (a searchable list grouped by day beside the selected item's detail; no items, no match and nothing selected told apart), DetailHeader, Detail | hex |
| `palette`: PreviewPalette (a rail of rows beside the lit row's preview and up to three actions, a footer of key hints; Up/Down, Enter, Escape) | hex |

P5a shipped the first three, P5b the app screens. The shell's own settings screen stays on
`MasterDetail` and `SidebarNav`: its search knows the shell's rows, shortcuts and plugins.
The catalogue's CommandPalette is `overlay::CommandPalette` (P2b). Blocks are tested with `sleipnir_ui::elements::testing`,
public behind `sleipnir-ui`'s `testing` feature.

### Chat (P7, `sleipnir-chat`, an optional crate)

| Component | Source |
| --- | --- |
| `timeline`: `follow` (the pure machine: following, detached, anchored to a disclosure), Timeline (a keyed scroll of the app's rows that holds its end while following and keeps the rows above in place otherwise, reporting at-end and far), VirtualTimeline (the same timeline with its rows built from the app's state by index, only those near the view, for a long conversation: an estimate for rows not yet drawn, `append_only` and `version` for which keys changed; rows grow in, and their spacing is top padding, not margin), JumpToLatest (rises in when a screen up) | oc |
| `message`: UserBubble (end-aligned; a run tightens its corners; pending is muted; a prompt over 12 lines folds to 8 under a fade, Read more / Show less), Reply (Prose at the reading width, no bubble) | oc |
| `turn`: TurnTail (running: a Drum status word and a LiveTimer; done: Copy and a meta line on hover or focus; interrupted; one polite live region), `rhythm` (the gap before a part by who spoke and what it is) | oc |
| `composer`: Composer (rune-kit's TextArea in a raised dock, growing to 180 pt then scrolling; Enter sends, never blank or mid-composition; Shift+Enter breaks the line; Escape stops while busy; toolbar slots; attachment chips), SubmitButton (Send and Stop, the glyph swapping by scale) | oc |
| `prompt`: PromptPill (a home stage's field: a pill at one line growing into a rounded box up to eight lines, keeping the one-line radius, then scrolling; `PromptPill::height` reports its height so the stage can lift with it; Enter sends, never blank or mid-composition; Shift+Enter breaks the line), LastTurn (the last prompt as a bubble cut to three lines and the reply, or Working, cut to one, at the last whole word with an ellipsis; `cut_words`; named by every word) | new |
| `tool`: ToolCall (a 28 pt row: the title shimmering while it runs, subject, arguments, a count, a tag, a `×N` badge; the arrow on hover or focus; opens to the app's body), ToolError (a failed call's first line in danger ink, opening to the whole error and Copy), RepeatBadge | oc |
| `card`: Console (a command over its output, cleaned of ANSI escapes, one scroll capped at 240 pt that follows its end while it runs; Copy per section), FileChanges (a card of DiffFileHeader rows, each opening its diff beneath, fitted up to 240 pt), TurnDiff ("N changed files" with the sums, shut past five); pure `plain` and `log` (a long output's tail within a cap) | oc |
| `activity`: ActivityGroup (a turn's steps folded into one line, "Edited 2 files · 3 reads, 1 command", shimmering while a step runs, opening to the steps beside a rail), Thoughts ("Thought for 4s" or the live heading, opening to the reasoning); pure `rules`, `label` and `heading` | oc |
| `reveal`: Reveal (the app holds one per streaming part: `step` each frame, draw `shown` in a Reply with `.streaming(..)`); pure Drip (paces shown text to how fast it arrives, never back, drains in 80 ms, instant under Reduce Motion) and `snap` (never cuts inside a block marker, a fence or a half table row) | oc |
| `suggest`: Suggestions (rune-kit's PopupList above the composer's box: Mentions or Commands, rows of an icon, the label, a muted detail and keys, an empty and a searching line), Menu (what the app keeps for its list: the highlight, closed by Escape; steers it from the composer's `on_key`); pure `trigger` (the `@word` or `/word` at the caret), `parse_slash`, `filter` (label prefix, word prefix, anywhere), `apply` (a pick as plain `@label ` or `/name `), `route` and `step` (the list's keys), Debounce (an app's search 0.1 s after the last keystroke, a late answer dropped) | oc |
| `dock`: DockFrame (the composer's own box, a dialog, for what takes its place), PermissionDock (the tool, its request, arguments and patterns; Allow once, Allow always, and Deny where the composer's Send/Stop was; one answer per build; claimed waits; Escape denies; the dock, not an answer, takes focus and gets it back after an answer, so a stray Enter or click allows nothing), QuestionDock (options with number marks and no row highlighted until the user moves or picks, so a stray Enter answers nothing; one or many picks, a typed answer of one's own, a `hint` line under the prompt beside "Pick any" (a suggestion, or why an answer was refused), an `optional` question that can go on with no answer, Back and Next or Submit; keys 1-9, arrows, Space, Enter, Escape through the pure `Answers::apply`), QuestionRow (the answered questions folded into one line in the timeline) | oc |

Chat is its own crate on `sleipnir-ui`, so an app with no chat never builds it. It is ported
from opencode-rune's `session-view` with the session model cut: the pieces take plain data
and callbacks, and the app holds the transcript, the composer's text and the `Follow` state.
The pieces share one reading width (`sleipnir_chat::READING_W`). P7a ships the conversation
and the composer; P7b what a turn did: tool-call rows and activity groups, console and
file-change cards, and the streaming reveal (`Prose` and `Reply` hand the open inline markup
of a stream to rune-kit's streaming Markdown); P7c the input side: `@` mention and `/` command
lists over the composer (`Composer::on_key` lets them steer from the field), and the
permission and question docks that take the composer's place.

### Editor (P8, `sleipnir-editor`, an optional crate)

| Component | Source |
| --- | --- |
| `look`: CodeLook (a code surface's tokens: 24 pt rows in the code face, the syntax colours, the code ground, faint numbers, the hover and selected rows, a find match's wash toward the warning hue and the active match's stronger one) | oc |
| `doc`: CodeDoc (what the app holds for one viewed file: Loading, Text, Binary, Missing or Failed; its lines, highlighted in 128-line bands; the line selection made on the numbers; the keyboard's line; the line keys: arrows, Page Up/Down, Home/End, Shift extends, Escape clears, the primary modifier with C copies; `scroll_to_line`); pure `Lines` (line starts, `line_of` a byte), `digits`, `visual_columns`, `expand_tabs` | oc |
| `view`: CodeView (a virtualised, read-only file: only the bands on screen are built; a number gutter that holds to the leading edge over code scrolling sideways; syntax colours and the find matches it is given; one focus stop, the keyboard's line; each row a list item named "Line N: code"; one quiet line in place of code that is loading, binary, missing or failed) | oc |
| `find`: Find (the query, its folded matches capped at 10,000, the active one stepping with wrap and kept nearest as the text changes; `opens` for the primary modifier with F, `route` for the bar's keys), FindBar (a floating 32 pt bar: a field, "3 of 12" or "No results", Previous, Next, Close; Enter and Shift+Enter step, Escape closes; its field takes focus as it opens) | oc |
| `editor`: Editor (rune-kit's CodeEditor on our code face, syntax colours and scroll bar: line numbers, active line, matching brackets, read-only, wrap, find matches), StatusLine ("Ln 12, Col 4 · Rust · Spaces: 4 · LF"; pure `caret_position` in characters, `line_ending`) | rune-kit |
| `diff::viewer`: DiffViewer (rune-kit's DiffView over `diff_view`, our file headers: LineInfo fold rows, every label in the app's strings, our scroll bar, one focus stop whose keys are j/k hunks, ]/[ files, Escape clears, the primary modifier with C copies; `on_select`, `on_comment`, `comment_filter`, `annotation`, `on_visible_file`; `find` washes a DiffFind's matches in CodeLook's colours, the active one keyed `<key>-found`) | rune-kit |
| `diff::find`: DiffFind (a Find over the hunks' lines, file after file: `step` and `active_line` name the file and line for `DiffState::scroll_to_line`, `on_line` the matches in a line by either side's number, `near` starts from the file in sight) | new |
| `diff::toolbar`: DiffToolbar (a 32 pt row: Unified/Split, Wrap, "File 2 of 5" with Previous and Next, Collapse all/Expand all; pure `file_position`, `step_file`, `all_collapsed`, `set_all_collapsed`; `FileInSight`, the file a jump went to until the reader scrolls away) | new |
| `diff::comments`: Comments (the app's line comments and its open draft, as the viewer's annotations), CommentCard (the lines, the text, Delete), CommentComposer (a field, Cancel and Comment; the primary modifier with Enter saves, Escape cancels; the field takes focus as it opens), on a comment wash | oc |

Code is its own crate on `sleipnir-ui`, so an app that shows no code never builds it. The
read-only view is ported from opencode-rune's `opencode-code-view` with its session model cut
(no line comments, no worker threads): rune-kit's CodeEditor edits, highlights and matches
brackets but builds every line, so a long file to read gets the virtualised view, and an
editing surface wraps rune-kit's. Find is pure and the app's: it hands a view or an editor its
matches as byte ranges. P8a ships code; P8b the diff viewer over rune-kit's DiffView (unified
and split, hunk keys, fold rows, line comments); P8c fits it to us: its header row at our
header's height (anomalyco/rune#4321), find through `DiffView::text_highlights` (#4319), its
rows in our colours through `DiffView::look` (#4320). The rows stay rune-kit's 20 pt ones. Its
keys are rune-kit's `DiffState::handle_key`, which takes them while focus is in its view
(anomalyco/rune#4302): a line cursor on the arrows, Home/End and Page Up/Down, Shift to select,
Space and Escape, and Enter to comment (#4322), with the stop naming the cursor's row.

### Terminal (`sleipnir-terminal`, an optional crate)

| Component | Source |
| --- | --- |
| `Terminal`, `Source`, `Snapshot`: a VT engine (`alacritty_terminal`'s `Term` and parser, pinned exactly; its PTY is not used) fed by a `Source` (an output reader and a `Control` for input, replies and resize); one worker thread per terminal that batches output (2 ms or 256 KiB); engine-neutral immutable snapshots whose unchanged rows are shared `Arc`s; a hidden terminal parses on and builds none; `Terminal::canned` (no process, no thread) for scenes and tests | oc (the shape) |
| `look`: TermLook (the code face on the code ground, one cell a whole number of device pixels wide; the theme's sixteen base colours for dark and light, then xterm's 256-colour cube and greys, and true colour as given) | oc |
| `view`: TerminalView over the app's `Pane` (the snapshot's rows in Rune's `grid`: bold, italic, dim, inverse, underline, strikethrough, wide and emoji cells on their own columns; the cursor as an outline, a block, a bar or an underline, none while hidden or scrolled away; one focus stop, named; made as many cells as fit the space it is given) | oc |
| `input`: pure `encode_key` (xterm's: arrows follow application cursor mode, a modifier as the parameter, Alt as an `ESC` prefix, Ctrl with a letter as its control character, F1 to F12), `encode_paste` (bracketed while mode 2004 is set, line breaks as Return sends them, no escape characters), `encode_mouse` (SGR for 1006, else the three-byte form, only for what 1000, 1002 and 1003 ask) | oc |
| `Pane`, `select`: the app's state for one terminal (the selection, the pointer's gesture, the shaped rows); a drag selects, a double click a word, a triple click a line, Shift keeps the mouse for selecting while a program has it; positions count from the oldest history row so a selection keeps its place under scrolling; the text is the engine's (rows joined, a wrapped line whole, no trailing blanks); copy through Rune's clipboard | oc |
| `scrollbar`: a track beside the screen with a thumb that follows `display_offset` over `history`, and drags to scroll there; the wheel scrolls the history (a notch is three lines), the alternate screen gets arrow keys, a program that asked for the mouse gets button 4 and 5 | oc |

Terminal is its own crate on `sleipnir-ui`, so an app with no terminal never builds it (nor
`alacritty_terminal`). It knows nothing of opencode and does not depend on `sleipnir-shell`: an
app hands it a `Source`. The app holds a `Pane` in its state and draws
`TerminalView::new(key, &pane).on_pane(|s| &mut s.pane)`; the view's strings (its name, the scroll
bar's) are the app's to translate (`label`, `scroll_label`). Keys the app owns are not taken: F6
(Ctrl+F6 is the program's), and Command chords on macOS. Copy is Cmd+C (Ctrl+Shift+C elsewhere),
paste Cmd+V (Ctrl+Shift+V), Shift with Page Up, Page Down, Home and End scrolls the history. A key
press or a paste brings a view in the history back to the screen; output does not move one that is
reading it. Not built yet: input-method composition, scrolling while a drag runs past the edge,
box-drawing glyphs as vectors, find, links.

### Cards (`sleipnir-cards`, an optional crate)

| Component | Source |
| --- | --- |
| `void`: the Void theme (a deep blue-black, blue-white in light, with two colour families: an ice-cyan accent for what is calm and ok, ember for warning and working, danger beside it; everything else neutral), `register` adds it to the theme list | new |
| `doc`: Card (the card document an agent sends: typed blocks (answer, paragraph, figure, folded details, question), actions, facts and a past card's outcome; `Card::parse` refuses unknown fields and parts that don't fit together, naming them; its `Chip` is derived: the app's own cards are attentions, a card with actions a decision, one without a note) | new |
| `card`: ResponseCard (a card document drawn: chip and title, You asked, the blocks with details folded, questions unpicked with the recommended option marked, the revision line with accent bars beside new blocks ("Rewritten" and none past half), a Close card control on notes, attentions and past cards, the fact strip and the actions; picks are the app's `Picks` and send nothing, the footer counts them; any action sends its id with the answers so far, and a required unanswered question marks off only the primary; a past card is read-only with its chosen action marked; a missing picture is a placeholder in the picture's box) | new |
| `stack`: Stack (the stack's machine: arrivals append and land unread, a shown card is read, an arrival on an empty stack is shown; closing the shown card shows the next, or the previous when it was last) and CardStack (the shown card over two peeks, a pager with `n / m` in mono, an accent dot on the arrow towards an unread card and an "n new" badge; paging slides in from the arrow's side, a closed card drops while the next rises, an arrival fades in rising, on the `motion` tokens; `PAGE_PREV_KEYS` and `PAGE_NEXT_KEYS` for the app's commands) | new |
| `facts`: FactStrip (a card's states in one line, each a status dot and its words, sorted failing, warning, running or waiting, passed, failing and warning in the strongest ink; whole cells wrap and a long value cuts, keeping its full text as the description; a state's detail is its cell's help, and makes it a Tab stop; at the far end the reference in quiet mono: project, the pull request (a link with a URL), `+316 −13`, and the care level unless Default) | new |

Cards are how an agent brings the person something it needs them to see or decide, one at a
time, instead of a stream of chat. The crate builds on `sleipnir-ui` alone. The stack's motion
lives with the other tokens (`motion::{GLIDE, PAGE, DROP, ARRIVE}` and their shifts and scales).

## Phases

| Phase | Delivers |
| --- | --- |
| P0 | Foundations, the gallery app, this document |
| P1 | Elements (P1a), then Forms (P1b), as two PRs |
| P2 | Overlay and Feedback; the shell's toast and palette move onto them |
| P3 | Layout and Navigation; the shell's sidebar and settings move onto them |
| P4 | Data (P4a: lists and records), then charts and Content (P4b), as two PRs |
| P5 | Blocks, in `sleipnir-blocks`: onboarding and feature pages (P5a), then app screens (P5b), as two PRs |
| P6 | Typography and motion: rolling numbers, timers, words in place, flights, presence |
| P7 | Chat, an optional crate: the conversation and composer (P7a), what a turn did: tools, activity, cards, the streaming reveal (P7b), then popovers and docks (P7c) |
| P8 | Editor, an optional crate: code to read and to edit, with find (P8a), then diffs (P8b) |

Each phase is one PR, with its gallery pages and goldens.
