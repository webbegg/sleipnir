//! [`Terminal`]: the UI's handle, and the worker behind it.
//!
//! Both kinds of terminal run the same [`Pump`] (engine, snapshot slot, visibility): a worker
//! terminal on its own thread, a canned one synchronously on the caller's.
//!
//! A worker terminal never makes the UI thread wait on the program:
//! - the UI's requests (resize, visibility, commands, text, drop) go into a queue of their own
//!   that the worker reads before each output chunk, and it is woken with a `try_send` that
//!   never blocks, so a flooding program can't hold them up behind its output;
//! - input, the engine's replies and resizes go to the source through a writer thread of their
//!   own, so a program that stops reading its input blocks only that thread.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::engine::Core;
use crate::snapshot::{Pos, Snapshot};
use crate::source::{Control, Sink, Source};

/// How long output may wait before the screen is rebuilt for it.
pub(crate) const BATCH_BUDGET: Duration = Duration::from_millis(2);
/// How much output may wait before the screen is rebuilt for it.
pub(crate) const BATCH_MAX_BYTES: usize = 256 * 1024;
/// How long [`Terminal::text_between`] waits for the worker's answer.
const TEXT_WAIT: Duration = Duration::from_secs(1);
/// The size of one read from the source.
const READ_CHUNK: usize = 64 * 1024;
/// How many chunks the reader may be ahead of the worker (it blocks beyond that).
const QUEUE_CHUNKS: usize = 64;
/// How many events wait for [`Terminal::take_events`] at most; the oldest go first.
const MAX_EVENTS: usize = 256;
/// The longest title an event carries, in characters.
const MAX_TITLE: usize = 256;

/// What the terminal tells the UI besides its picture. Fetched with [`Terminal::take_events`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TermEvent {
    /// The program set the title (OSC 0 / 2); an empty string resets it.
    Title(String),
    /// The program rang the bell (BEL).
    Bell,
    /// The shell's current folder (OSC 7, `file://host/path`): the host as written (empty for
    /// none; any program can print one, so whether it is this machine is the app's call) and
    /// the path, percent-decoded.
    Cwd { host: String, path: std::path::PathBuf },
    /// The source's output ended: the program is gone.
    Exited,
}

/// A request the UI sends to the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Command {
    /// Scrolls the view this many lines up into the history (negative: down).
    Scroll(i32),
    /// Scrolls the view to this many lines up in the history (0 is the live screen).
    ScrollTo(usize),
    /// Scrolls to the oldest line of the history.
    ScrollToTop,
    /// Scrolls back to the live screen.
    ScrollToBottom,
    /// Drops the history and erases the screen, back on the live screen, then sends the program
    /// a form feed (Ctrl-L) so a shell draws its prompt again at the top (⌘K in a terminal).
    Clear,
}

/// Everything the worker's inbox carries: output from the reader, and the UI's requests.
enum Msg {
    Output(Vec<u8>),
    End,
    /// The UI queued a request: read [`Shared::requests`].
    Nudge,
    Resize(u16, u16),
    Visible(bool),
    Command(Command),
    /// The text between two places, answered on the channel.
    Text(Pos, Pos, SyncSender<String>),
    Shutdown,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What goes to the source.
enum Out {
    Bytes(Vec<u8>),
    Resize(u16, u16),
}

/// The most input and replies that may wait for a program that isn't reading its input;
/// beyond it they are refused ([`Terminal::write`] says so, replies are dropped), so a program
/// that floods queries without reading can't grow memory without end.
pub const MAX_QUEUED_INPUT: usize = 1024 * 1024;

/// The way to the source: directly for a canned terminal, through a writer thread otherwise,
/// with the bytes waiting for it counted.
enum Writer {
    Direct(Mutex<Box<dyn Control + Send>>),
    Thread(Sender<Out>, Arc<AtomicUsize>),
}

impl Writer {
    fn send(&self, out: Out) -> io::Result<()> {
        match self {
            Writer::Direct(control) => {
                let mut control = lock(control);
                match out {
                    Out::Bytes(bytes) => control.write(&bytes),
                    Out::Resize(cols, rows) => control.resize(cols, rows),
                }
            }
            Writer::Thread(tx, queued) => {
                if let Out::Bytes(bytes) = &out {
                    let len = bytes.len();
                    if queued.fetch_add(len, Ordering::SeqCst) + len > MAX_QUEUED_INPUT {
                        queued.fetch_sub(len, Ordering::SeqCst);
                        return Err(io::Error::new(io::ErrorKind::WouldBlock, "the program isn't reading its input"));
                    }
                }
                tx.send(out).map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the terminal's source is gone"))
            }
        }
    }
}

/// The writer thread: hands input, replies and resizes to the source, in order. It ends once
/// the terminal and its worker are gone, dropping the source's control. A program that never
/// reads again keeps it inside `write`, holding the control, until the source is closed from
/// its other end (the process exits).
fn run_writer(rx: Receiver<Out>, mut control: Box<dyn Control + Send>, queued: Arc<AtomicUsize>) {
    for out in rx {
        // A failed write is the source's end, which the output side reports.
        let _ = match out {
            Out::Bytes(bytes) => {
                let written = control.write(&bytes);
                queued.fetch_sub(bytes.len(), Ordering::SeqCst);
                written
            }
            Out::Resize(cols, rows) => control.resize(cols, rows),
        };
    }
}

/// What the UI and the worker share.
struct Shared {
    snapshot: Mutex<Arc<Snapshot>>,
    events: Mutex<Vec<TermEvent>>,
    writer: Writer,
    /// The UI's requests to the worker, read before each output chunk.
    requests: Mutex<VecDeque<Msg>>,
    /// Asks the UI for a frame; none for a canned terminal.
    waker: Option<rune::Waker>,
}

impl Shared {
    fn new(cols: u16, rows: u16, writer: Writer, waker: Option<rune::Waker>) -> Shared {
        Shared {
            snapshot: Mutex::new(Arc::new(Snapshot::blank(cols, rows))),
            events: Mutex::new(Vec::new()),
            writer,
            requests: Mutex::new(VecDeque::new()),
            waker,
        }
    }

    fn wake(&self) {
        if let Some(waker) = &self.waker {
            waker();
        }
    }
}

/// Queues `event`: a title replaces one waiting just before it, a bell right after a bell
/// adds nothing, titles are cut to [`MAX_TITLE`] characters without control characters, and
/// at most [`MAX_EVENTS`] wait (the oldest go first). Program output drives this, so it must
/// stay small however much the program sends.
fn push_event(events: &mut Vec<TermEvent>, event: TermEvent) {
    let event = match event {
        TermEvent::Title(title) => TermEvent::Title(title.chars().filter(|c| !c.is_control()).take(MAX_TITLE).collect()),
        other => other,
    };
    match (events.last_mut(), &event) {
        (Some(TermEvent::Title(last)), TermEvent::Title(title)) => {
            last.clone_from(title);
            return;
        }
        (Some(last @ TermEvent::Cwd { .. }), TermEvent::Cwd { .. }) => {
            last.clone_from(&event);
            return;
        }
        (Some(TermEvent::Bell), TermEvent::Bell) => return,
        _ => {}
    }
    if events.len() >= MAX_EVENTS {
        events.remove(0);
    }
    events.push(event);
}

/// The engine with the rules for when to show it.
struct Pump {
    core: Core,
    shared: Arc<Shared>,
    visible: bool,
    /// The engine changed since the last snapshot.
    dirty: bool,
}

impl Pump {
    fn new(shared: Arc<Shared>, cols: u16, rows: u16) -> Pump {
        Pump { core: Core::new(cols, rows), shared, visible: true, dirty: false }
    }

    /// Parses output, then answers the program and queues the events. Builds nothing.
    fn feed(&mut self, bytes: &[u8]) {
        self.core.feed(bytes);
        self.dirty = true;
        self.settle();
    }

    fn settle(&mut self) {
        let pending = self.core.take_pending();
        if !pending.replies.is_empty() {
            // A failed reply is the source's end, which the output side reports.
            self.shared.writer.send(Out::Bytes(pending.replies)).ok();
        }
        if !pending.events.is_empty() {
            let mut events = lock(&self.shared.events);
            for event in pending.events {
                push_event(&mut events, event);
            }
        }
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.core.resize(cols, rows);
        self.dirty = true;
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Scroll(lines) => self.core.scroll(lines),
            Command::ScrollTo(offset) => self.core.scroll_to(offset),
            Command::ScrollToTop => self.core.scroll_to_top(),
            Command::ScrollToBottom => self.core.scroll_to_bottom(),
            Command::Clear => {
                self.core.clear();
                // A failed write is the source's end, which the output side reports.
                self.shared.writer.send(Out::Bytes(vec![0x0c])).ok();
            }
        }
        self.dirty = true;
    }

    /// Showing builds a snapshot; hiding keeps parsing and builds none.
    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.dirty |= visible;
    }

    /// The output ended. This wakes the UI even when hidden: the program is gone.
    fn end(&mut self) {
        push_event(&mut lock(&self.shared.events), TermEvent::Exited);
        self.dirty = true;
        if !self.visible {
            self.shared.wake();
        }
    }

    /// A synchronized update the program began ran out of time.
    fn expire_sync(&mut self) {
        if self.core.sync_deadline().is_some_and(|d| d <= Instant::now()) {
            self.core.stop_sync();
            self.dirty = true;
            self.settle();
        }
    }

    /// Builds a snapshot and wakes the UI, if the terminal is shown and something changed.
    fn publish(&mut self) {
        if !self.visible || !self.dirty {
            return;
        }
        self.dirty = false;
        *lock(&self.shared.snapshot) = self.core.snapshot();
        self.shared.wake();
    }
}

enum Backend {
    /// Parses on the caller's thread.
    Sync(Box<Mutex<Pump>>),
    /// Parses on a worker thread.
    Worker(SyncSender<Msg>),
}

/// A terminal: a VT engine over a [`Source`], and the picture of it the UI draws.
///
/// All methods take `&self` and are for the UI thread. See the crate docs for the design.
pub struct Terminal {
    shared: Arc<Shared>,
    backend: Backend,
    /// The size last asked for, so a view can call [`Terminal::resize`] every frame.
    size: Mutex<(u16, u16)>,
}

fn clamp_size(cols: u16, rows: u16) -> (u16, u16) {
    (cols.max(2), rows.max(1))
}

impl Terminal {
    /// A terminal on `source`, `cols` by `rows` cells, with a worker thread that reads its
    /// output, batches it (2 ms or 256 KiB), feeds the engine, builds a snapshot and calls
    /// `waker`. Starts shown.
    pub fn new(source: Source, cols: u16, rows: u16, waker: rune::Waker) -> Terminal {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let (cols, rows) = clamp_size(cols, rows);
        let Source { output, control } = source;
        let (out_tx, out_rx) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let counted = queued.clone();
        let writer = match thread::Builder::new().name(format!("sleipnir-terminal-{n}-write")).spawn(move || run_writer(out_rx, control, counted)) {
            Ok(_) => Writer::Thread(out_tx, queued),
            // No thread to write on: the source is gone.
            Err(_) => Writer::Direct(Mutex::new(Box::new(Sink))),
        };
        let shared = Arc::new(Shared::new(cols, rows, writer, Some(waker)));
        let (tx, rx) = mpsc::sync_channel(QUEUE_CHUNKS);
        let worker_shared = shared.clone();
        let worker =
            thread::Builder::new().name(format!("sleipnir-terminal-{n}")).spawn(move || run_worker(rx, Pump::new(worker_shared, cols, rows)));
        let backend = match worker {
            Ok(_) => {
                let reader_tx = tx.clone();
                let spawned = thread::Builder::new().name(format!("sleipnir-terminal-{n}-read")).spawn(move || read_output(output, reader_tx));
                if spawned.is_err() {
                    tx.send(Msg::End).ok();
                }
                Backend::Worker(tx)
            }
            Err(_) => {
                // No thread to run on: an ended terminal.
                let mut pump = Pump::new(shared.clone(), cols, rows);
                pump.end();
                pump.publish();
                Backend::Sync(Box::new(Mutex::new(pump)))
            }
        };
        Terminal { shared, backend, size: Mutex::new((cols, rows)) }
    }

    /// A terminal with no process and no thread: it parses `bytes` now, on this thread, so
    /// [`snapshot`](Terminal::snapshot) is ready at once. For scenes, goldens and tests. Its
    /// writes go nowhere.
    pub fn canned(bytes: &[u8], cols: u16, rows: u16) -> Terminal {
        Terminal::canned_with_control(bytes, cols, rows, Box::new(Sink))
    }

    /// [`canned`](Terminal::canned) with a `control` that sees the terminal's input, replies and
    /// resizes (a test's fake source).
    pub fn canned_with_control(bytes: &[u8], cols: u16, rows: u16, control: Box<dyn Control + Send>) -> Terminal {
        let (cols, rows) = clamp_size(cols, rows);
        let shared = Arc::new(Shared::new(cols, rows, Writer::Direct(Mutex::new(control)), None));
        let mut pump = Pump::new(shared.clone(), cols, rows);
        pump.feed(bytes);
        pump.publish();
        Terminal { shared, backend: Backend::Sync(Box::new(Mutex::new(pump))), size: Mutex::new((cols, rows)) }
    }

    /// The latest picture. Cheap: an `Arc` clone.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        lock(&self.shared.snapshot).clone()
    }

    /// Sends `bytes` to the program (key presses, paste). Never waits for the program: an
    /// error only means the source is gone.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        self.shared.writer.send(Out::Bytes(bytes.to_vec()))
    }

    /// Resizes to `cols` by `rows`: the engine reflows its lines and the source is told. Does
    /// nothing when the size is the one already asked for.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let (cols, rows) = clamp_size(cols, rows);
        {
            let mut size = lock(&self.size);
            if *size == (cols, rows) {
                return Ok(());
            }
            *size = (cols, rows);
        }
        let told = self.shared.writer.send(Out::Resize(cols, rows));
        self.send(Msg::Resize(cols, rows));
        told
    }

    /// Shows or hides the terminal. A hidden one keeps parsing its output but builds no
    /// snapshot and never wakes the UI; showing it builds one at once.
    pub fn set_visible(&self, visible: bool) {
        self.send(Msg::Visible(visible));
    }

    /// Sends the worker a [`Command`].
    pub fn command(&self, command: Command) {
        self.send(Msg::Command(command));
    }

    /// The text from `start` to `end` (either order, both cells included) anywhere in the
    /// screen and its scrollback: a line break between rows but none inside a wrapped line, and
    /// no blanks trailing a line. Asks the worker, so it waits for it (up to a second, then
    /// answers with nothing); meant for a copy, not for every frame.
    pub fn text_between(&self, start: Pos, end: Pos) -> String {
        let (start, end) = if start <= end { (start, end) } else { (end, start) };
        match &self.backend {
            Backend::Sync(pump) => lock(pump).core.text_between(start, end),
            Backend::Worker(_) => {
                let (reply, answer) = mpsc::sync_channel(1);
                self.send(Msg::Text(start, end, reply));
                answer.recv_timeout(TEXT_WAIT).unwrap_or_default()
            }
        }
    }

    /// The events since the last call: titles, bells, the end of the output.
    pub fn take_events(&self) -> Vec<TermEvent> {
        std::mem::take(&mut *lock(&self.shared.events))
    }

    fn send(&self, msg: Msg) {
        match &self.backend {
            Backend::Worker(tx) => {
                lock(&self.shared.requests).push_back(msg);
                // Never waits: a full queue means the worker is busy and reads the requests
                // before its next chunk, and a worker that is gone has nothing left to tell.
                match tx.try_send(Msg::Nudge) {
                    Ok(()) | Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {}
                }
            }
            Backend::Sync(pump) => {
                let mut pump = lock(pump);
                apply(&mut pump, msg);
                pump.publish();
            }
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Backend::Worker(_) = &self.backend {
            self.send(Msg::Shutdown);
        }
    }
}

/// Applies a message that is not output to the pump; false for the one that ends the worker.
fn apply(pump: &mut Pump, msg: Msg) -> bool {
    match msg {
        Msg::Output(bytes) => pump.feed(&bytes),
        Msg::End => pump.end(),
        Msg::Nudge => {}
        Msg::Resize(cols, rows) => pump.resize(cols, rows),
        Msg::Visible(visible) => pump.set_visible(visible),
        Msg::Command(command) => pump.command(command),
        Msg::Text(start, end, reply) => {
            reply.send(pump.core.text_between(start, end)).ok();
        }
        Msg::Shutdown => return false,
    }
    true
}

/// The reader thread: blocks on the source's output and hands chunks to the worker.
fn read_output(mut output: Box<dyn io::Read + Send>, tx: SyncSender<Msg>) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match output.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if tx.send(Msg::Output(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    tx.send(Msg::End).ok();
}

/// The worker: feeds output to the engine at once, and shows the screen after 2 ms or 256 KiB
/// of it. It ends when the terminal is dropped.
fn run_worker(rx: Receiver<Msg>, mut pump: Pump) {
    // When the oldest output not yet shown arrived, and how much there is.
    let mut batch: Option<(Instant, usize)> = None;
    loop {
        // The UI's requests first, so they never wait behind queued output.
        let requests: Vec<Msg> = lock(&pump.shared.requests).drain(..).collect();
        if !requests.is_empty() {
            for msg in requests {
                if !apply(&mut pump, msg) {
                    return;
                }
            }
            batch = None;
            pump.publish();
        }
        let deadline = [batch.map(|(since, _)| since + BATCH_BUDGET), pump.core.sync_deadline()].into_iter().flatten().min();
        let msg = match deadline {
            None => match rx.recv() {
                Ok(msg) => Some(msg),
                Err(_) => break,
            },
            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(msg) => Some(msg),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
        };
        match msg {
            Some(Msg::Output(bytes)) => {
                let (since, total) = batch.unwrap_or((Instant::now(), 0));
                batch = Some((since, total + bytes.len()));
                pump.feed(&bytes);
            }
            // The next turn reads the requests.
            Some(Msg::Nudge) => {}
            Some(msg) => {
                if !apply(&mut pump, msg) {
                    break;
                }
                // The output is over: show it now.
                batch = None;
                pump.publish();
            }
            None => {}
        }
        pump.expire_sync();
        if let Some((since, total)) = batch
            && (total >= BATCH_MAX_BYTES || since.elapsed() >= BATCH_BUDGET)
        {
            batch = None;
            pump.publish();
        }
        if pump.core.sync_deadline().is_none() && batch.is_none() {
            // A synchronized update that just ended shows now.
            pump.publish();
        }
    }
}
