//! A terminal connected to a running program.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tracing::warn;

use crate::pty::{Command, Pty, PtyError, PtyEvent};
use crate::term::{Place, ReportedColors, Size, Terminal};

/// How long to wait for remaining output after the program exited. Background processes
/// can keep the terminal open forever.
const DRAIN_TIME: Duration = Duration::from_millis(200);

/// Output processed between looks at the clock. Small, because a few bytes can be enough to
/// redraw the whole screen.
const FEED_CHUNK: usize = 256;

/// Result of [`Session::poll`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Nothing is waiting.
    Idle,
    /// The time budget ran out before all output was processed.
    More,
    /// The program exited and its output was processed.
    Ended,
}

pub struct Session {
    pub terminal: Terminal,
    pty: Pty,
    /// Width and height of a cell in pixels, zero while unknown.
    cell: (u32, u32),
    /// Output that was received but not processed when the time budget ran out.
    backlog: Vec<u8>,
    closed: bool,
    drain_until: Option<Instant>,
}

impl Session {
    pub fn spawn(
        command: &Command,
        size: Size,
        scrollback: usize,
        colors: ReportedColors,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, PtyError> {
        Self::with_cell(command, size, (0, 0), scrollback, colors, notify)
    }

    /// Like [`Session::spawn`] if the width and height of a cell in pixels are known.
    pub fn with_cell(
        command: &Command,
        size: Size,
        cell: (u32, u32),
        scrollback: usize,
        colors: ReportedColors,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, PtyError> {
        let mut terminal = Terminal::new(size, scrollback, colors);
        terminal.set_cell_size(cell);
        Ok(Self {
            terminal,
            pty: Pty::spawn(command, size, cell, notify)?,
            cell,
            backlog: Vec::new(),
            closed: false,
            drain_until: None,
        })
    }

    /// Waits up to `wait` for output, then processes what is there for about `budget`.
    pub fn poll(&mut self, wait: Duration, budget: Duration) -> Progress {
        let mut wait = wait;
        let mut deadline = None;
        loop {
            if self.backlog.is_empty() {
                match self.pty.next_event(wait) {
                    Some(PtyEvent::Output(bytes)) => self.backlog = bytes,
                    Some(PtyEvent::Closed) => self.closed = true,
                    Some(PtyEvent::Exited) => {
                        self.drain_until = Some(Instant::now() + DRAIN_TIME);
                    }
                    None if self.ended() => return Progress::Ended,
                    None => return Progress::Idle,
                }
                wait = Duration::ZERO;
            }
            let deadline = *deadline.get_or_insert_with(|| Instant::now() + budget);
            if self.process_backlog(deadline) {
                return if self.ended() {
                    Progress::Ended
                } else {
                    Progress::More
                };
            }
        }
    }

    /// Feeds the backlog to the terminal. Returns true when `deadline` has passed.
    fn process_backlog(&mut self, deadline: Instant) -> bool {
        let backlog = std::mem::take(&mut self.backlog);
        let mut chunks = backlog.chunks(FEED_CHUNK);
        let mut late = false;
        while !late && let Some(chunk) = chunks.next() {
            self.terminal.feed(chunk);
            late = Instant::now() >= deadline;
        }
        let rest: usize = chunks.map(<[u8]>::len).sum();
        self.backlog = backlog;
        self.backlog.drain(..self.backlog.len() - rest);
        let replies = self.terminal.take_replies();
        self.write(replies);
        late || Instant::now() >= deadline
    }

    fn ended(&self) -> bool {
        self.drain_until.is_some_and(|until| {
            (self.closed && self.backlog.is_empty()) || Instant::now() >= until
        })
    }

    /// When [`Session::poll`] has to be called again even without a notification.
    pub fn deadline(&self) -> Option<Instant> {
        self.drain_until
    }

    /// Where the program in the foreground is, or else the one that was started.
    pub fn directories(&self) -> Vec<PathBuf> {
        self.pty.directories()
    }

    /// Sends input to the program. Input that cannot be queued is dropped with a warning.
    pub fn write(&self, bytes: Vec<u8>) {
        if let Err(error) = self.pty.write(bytes) {
            warn!(%error, "input lost");
        }
    }

    /// Changes the size of the screen and how many pixels a cell has, and tells the program.
    /// Places stay with their text.
    pub fn fit<'a>(
        &mut self,
        size: Size,
        cell: (u32, u32),
        places: impl IntoIterator<Item = &'a mut Place>,
    ) {
        if size == self.terminal.size() && cell == self.cell {
            return;
        }
        self.cell = cell;
        self.terminal.set_cell_size(cell);
        self.terminal.resize_with(size, places);
        if let Err(error) = self.pty.resize(size, cell) {
            warn!(%error, "the program was not told about the new size");
        }
    }
}
