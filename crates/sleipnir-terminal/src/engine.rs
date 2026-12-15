//! The VT engine: `alacritty_terminal`'s `Term` and parser behind an engine-neutral surface.
//!
//! This is the only module that names an alacritty type (D2). [`Core`] takes bytes, resizes,
//! scrolls and builds [`Snapshot`]s; what the engine wants to say back (replies for the program,
//! a title, a bell) is collected during a parse and handed out by [`Core::take_pending`].

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::{Cell as GridCell, Flags};
use alacritty_terminal::term::{Config, MIN_COLUMNS, MIN_SCREEN_LINES, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as GridColor, CursorShape as GridCursorShape, NamedColor, Processor, StdSyncHandler};

use crate::TermEvent;
use crate::osc7::Osc7;
use crate::snapshot::{Cell, CellFlags, CellWidth, Color, Cursor, CursorShape, Modes, Pos, Row, Snapshot};

/// Rows of scrollback kept above the screen.
const SCROLLBACK: usize = 10_000;

/// What a parse produced besides cells.
#[derive(Default)]
pub(crate) struct Pending {
    /// Bytes the engine answers the program with (device attributes, cursor position report…).
    pub replies: Vec<u8>,
    pub events: Vec<TermEvent>,
}

/// Collects the engine's events while it parses.
#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Pending>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut pending = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            Event::PtyWrite(text) => pending.replies.extend_from_slice(text.as_bytes()),
            Event::Title(title) => pending.events.push(TermEvent::Title(title)),
            Event::ResetTitle => pending.events.push(TermEvent::Title(String::new())),
            Event::Bell => pending.events.push(TermEvent::Bell),
            // Colour and size queries, the clipboard and the rest are not answered (yet).
            _ => {}
        }
    }
}

struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

fn clamp(cols: u16, rows: u16) -> Size {
    Size { cols: usize::from(cols).max(MIN_COLUMNS), rows: usize::from(rows).max(MIN_SCREEN_LINES) }
}

/// The engine, its parser and the row cache.
pub(crate) struct Core {
    term: Term<Listener>,
    parser: Processor<StdSyncHandler>,
    pending: Arc<Mutex<Pending>>,
    /// The engine leaves OSC 7 (the current folder) unhandled: this reads it.
    osc7: Osc7,
    title: String,
    /// The rows of the last snapshot: an unchanged row is reused from here.
    rows: Vec<Arc<Row>>,
    generation: u64,
}

impl Core {
    pub(crate) fn new(cols: u16, rows: u16) -> Core {
        let listener = Listener::default();
        let pending = listener.0.clone();
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        Core {
            term: Term::new(config, &clamp(cols, rows), listener),
            parser: Processor::new(),
            pending,
            osc7: Osc7::default(),
            title: String::new(),
            rows: Vec::new(),
            generation: 0,
        }
    }

    /// Parses `bytes`; a folder (OSC 7) is queued in order with the engine's events.
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        let mut folders = Vec::new();
        self.osc7.feed(bytes, |end, folder| folders.push((end, folder)));
        let mut at = 0;
        for (end, folder) in folders {
            self.parser.advance(&mut self.term, &bytes[at..end]);
            at = end;
            self.pending.lock().unwrap_or_else(PoisonError::into_inner).events.push(TermEvent::Cwd { host: folder.host, path: folder.path.into() });
        }
        self.parser.advance(&mut self.term, &bytes[at..]);
    }

    /// When a synchronized update (`?2026`) the program began runs out, if one is pending.
    pub(crate) fn sync_deadline(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    /// Ends a synchronized update whose time is up.
    pub(crate) fn stop_sync(&mut self) {
        self.parser.stop_sync(&mut self.term);
    }

    /// Replies and events since the last call; a title event also becomes the snapshot's title.
    pub(crate) fn take_pending(&mut self) -> Pending {
        let pending = std::mem::take(&mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner));
        for event in &pending.events {
            if let TermEvent::Title(title) = event {
                self.title.clone_from(title);
            }
        }
        pending
    }

    /// Resizes the grid, reflowing wrapped lines.
    pub(crate) fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(clamp(cols, rows));
    }

    /// Scrolls the view `lines` up into the history (negative: down).
    pub(crate) fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    /// Scrolls the view to `offset` lines up in the history (0 is the live screen).
    pub(crate) fn scroll_to(&mut self, offset: usize) {
        let now = self.term.grid().display_offset();
        let by = i32::try_from(offset).unwrap_or(i32::MAX).saturating_sub(i32::try_from(now).unwrap_or(i32::MAX));
        self.term.scroll_display(Scroll::Delta(by));
    }

    /// The text from `start` to `end` (both included, `start` first), with a line break between
    /// rows but none inside a wrapped line, and without the blanks that trail a line.
    pub(crate) fn text_between(&self, start: Pos, end: Pos) -> String {
        let history = self.term.grid().history_size();
        let last_line = history + self.term.screen_lines() - 1;
        let last_col = self.term.columns() - 1;
        let point = |p: Pos| {
            let line = p.line.min(last_line);
            Point::new(Line(line as i32 - history as i32), Column(usize::from(p.col).min(last_col)))
        };
        self.term.bounds_to_string(point(start), point(end))
    }

    /// Erases the screen and drops the history, back on the live screen with the cursor home.
    /// Erasing the screen first moves its lines into the history, which then goes too.
    pub(crate) fn clear(&mut self) {
        use alacritty_terminal::vte::ansi::{ClearMode, Handler};
        self.term.scroll_display(Scroll::Bottom);
        self.term.clear_screen(ClearMode::All);
        self.term.clear_screen(ClearMode::Saved);
        self.term.goto(0, 0);
    }

    pub(crate) fn scroll_to_top(&mut self) {
        self.term.scroll_display(Scroll::Top);
    }

    pub(crate) fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// The visible rows, the cursor and the modes as they are now. A row equal to the one in the
    /// same place last time is that `Arc`.
    pub(crate) fn snapshot(&mut self) -> Arc<Snapshot> {
        let cols = self.term.columns();
        let rows = self.term.screen_lines();
        let grid = self.term.grid();
        let offset = grid.display_offset();
        let history = grid.history_size();

        let mut lines = Vec::with_capacity(rows);
        for r in 0..rows {
            let line = &grid[Line(r as i32 - offset as i32)];
            let mut cells = Vec::with_capacity(cols);
            for c in 0..cols {
                cells.push(convert_cell(&line[Column(c)]));
            }
            let wrapped = cols > 0 && line[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            let row = Row { cells, wrapped };
            lines.push(match self.rows.get(r) {
                Some(old) if **old == row => old.clone(),
                _ => Arc::new(row),
            });
        }
        self.rows.clone_from(&lines);

        let content = self.term.renderable_content();
        let point = content.cursor.point;
        let viewport_row = point.line.0 + offset as i32;
        let in_view = (0..rows as i32).contains(&viewport_row);
        let (shape, hidden) = match content.cursor.shape {
            GridCursorShape::Block => (CursorShape::Block, false),
            GridCursorShape::Underline => (CursorShape::Underline, false),
            GridCursorShape::Beam => (CursorShape::Bar, false),
            GridCursorShape::HollowBlock => (CursorShape::HollowBlock, false),
            GridCursorShape::Hidden => (CursorShape::Block, true),
        };
        let cursor = Cursor {
            col: point.column.0.min(cols.saturating_sub(1)) as u16,
            row: viewport_row.clamp(0, rows as i32 - 1) as u16,
            shape,
            visible: in_view && !hidden,
        };
        let modes = modes(content.mode);

        self.generation += 1;
        Arc::new(Snapshot {
            cols: cols as u16,
            rows: rows as u16,
            lines,
            cursor,
            title: self.title.clone(),
            modes,
            display_offset: offset,
            history,
            generation: self.generation,
        })
    }
}

fn modes(mode: TermMode) -> Modes {
    Modes {
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        mouse_click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
        mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
        mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
        mouse_sgr: mode.contains(TermMode::SGR_MOUSE),
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        alt_screen: mode.contains(TermMode::ALT_SCREEN),
    }
}

fn convert_color(color: GridColor) -> Color {
    match color {
        GridColor::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
        GridColor::Indexed(i) => Color::Indexed(i),
        GridColor::Named(named) => match named {
            NamedColor::Foreground | NamedColor::Background => Color::Default,
            NamedColor::Cursor => Color::Cursor,
            NamedColor::BrightForeground => Color::BrightForeground,
            NamedColor::DimForeground => Color::DimForeground,
            NamedColor::DimBlack => Color::Dim(0),
            NamedColor::DimRed => Color::Dim(1),
            NamedColor::DimGreen => Color::Dim(2),
            NamedColor::DimYellow => Color::Dim(3),
            NamedColor::DimBlue => Color::Dim(4),
            NamedColor::DimMagenta => Color::Dim(5),
            NamedColor::DimCyan => Color::Dim(6),
            NamedColor::DimWhite => Color::Dim(7),
            // Black..BrightWhite are the palette's first 16 entries.
            other => Color::Indexed(other as usize as u8),
        },
    }
}

fn convert_cell(cell: &GridCell) -> Cell {
    let mut flags = CellFlags::EMPTY;
    for (grid, own) in [
        (Flags::BOLD, CellFlags::BOLD),
        (Flags::ITALIC, CellFlags::ITALIC),
        (Flags::DIM, CellFlags::DIM),
        (Flags::INVERSE, CellFlags::INVERSE),
        (Flags::STRIKEOUT, CellFlags::STRIKEOUT),
        (Flags::HIDDEN, CellFlags::HIDDEN),
    ] {
        if cell.flags.contains(grid) {
            flags.set(own);
        }
    }
    if cell.flags.intersects(Flags::ALL_UNDERLINES) {
        flags.set(CellFlags::UNDERLINE);
    }
    let width = if cell.flags.contains(Flags::WIDE_CHAR) {
        CellWidth::WideLead
    } else if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
        CellWidth::WideSpacer
    } else {
        CellWidth::Normal
    };
    Cell {
        ch: if width == CellWidth::WideSpacer { ' ' } else { cell.c },
        zerowidth: cell.zerowidth().map(<[char]>::to_vec).unwrap_or_default(),
        fg: convert_color(cell.fg),
        bg: convert_color(cell.bg),
        flags,
        width,
    }
}
