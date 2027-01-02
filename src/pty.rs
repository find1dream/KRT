//! Runs a program on a pseudo terminal.
//!
//! Three threads do the blocking work: one reads output, one writes input and one waits
//! for the program to exit. None of them is ever joined.
//!
//! Dropping a [`Pty`] sends SIGHUP to the program. The terminal itself is only closed when
//! the process exits: portable-pty's writer types a newline when it is dropped, which would
//! submit a half-typed command, so it is never dropped. KRT runs one program per process,
//! for which this is exactly right; see `docs/DECISIONS.md`.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::mem::ManuallyDrop;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;
use std::time::Duration;

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tracing::{debug, warn};

use crate::term::Size;

const READ_CHUNK: usize = 64 * 1024;
/// Chunks of output waiting for the UI; beyond this the program is slowed down.
const OUTPUT_QUEUE: usize = 16;
/// Input bytes waiting for the program.
const MAX_PENDING_INPUT: usize = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PtyError {
    #[error("cannot open a pseudo terminal")]
    Open(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("cannot run {program:?}")]
    Spawn {
        program: OsString,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("{} is not a directory", .0.display())]
    Directory(PathBuf),
    #[error("cannot start a thread")]
    Thread(#[from] std::io::Error),
    #[error("cannot resize the pseudo terminal")]
    Resize(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("the program is not reading its input; {0} bytes were discarded")]
    InputFull(usize),
}

/// What to run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Command {
    /// Program and arguments; the user's shell if empty.
    pub argv: Vec<OsString>,
    /// Working directory; the current one if absent.
    pub directory: Option<PathBuf>,
}

#[derive(Debug)]
pub enum PtyEvent {
    Output(Vec<u8>),
    /// No more output will come.
    Closed,
    /// The program itself exited. Its children may still hold the terminal open.
    Exited,
}

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    exited: Arc<AtomicBool>,
    process: Option<u32>,
    input: Sender<Vec<u8>>,
    pending_input: Arc<AtomicUsize>,
    events: Receiver<PtyEvent>,
    notified: Arc<AtomicBool>,
}

impl Pty {
    /// Starts `command`. `notify` is called from other threads when events are waiting;
    /// it is not called again until [`Pty::next_event`] has been used.
    pub fn spawn(
        command: &Command,
        size: Size,
        cell: (u32, u32),
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, PtyError> {
        // The library would silently start in the home directory.
        if let Some(directory) = &command.directory
            && !directory.is_dir()
        {
            return Err(PtyError::Directory(directory.clone()));
        }
        let pair = native_pty_system()
            .openpty(pty_size(size, cell))
            .map_err(|error| PtyError::Open(error.into()))?;

        let argv = if command.argv.is_empty() {
            vec![CommandBuilder::new_default_prog().get_shell().into()]
        } else {
            command.argv.clone()
        };
        let program = argv[0].clone();
        let mut builder = CommandBuilder::from_argv(argv);
        // Without an explicit directory the library would start in the home directory.
        if let Some(directory) = command.directory.clone().or(std::env::current_dir().ok()) {
            builder.cwd(directory);
        }
        builder.env("TERM", "xterm-256color");
        builder.env("COLORTERM", "truecolor");
        builder.env("TERM_PROGRAM", "KRT");
        builder.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        for stale in ["COLUMNS", "LINES", "WINDOWID", "VTE_VERSION"] {
            builder.env_remove(stale);
        }

        let open = |error: anyhow::Error| PtyError::Open(error.into());
        let reader = pair.master.try_clone_reader().map_err(open)?;
        let writer = pair.master.take_writer().map_err(open)?;
        let mut child = pair
            .slave
            .spawn_command(builder)
            .map_err(|error| PtyError::Spawn {
                program,
                source: error.into(),
            })?;
        // The reader only sees the end of output once every slave handle is closed.
        drop(pair.slave);
        debug!(pid = child.process_id(), "program started");

        let (event_sender, events) = mpsc::sync_channel(OUTPUT_QUEUE);
        let notified = Arc::new(AtomicBool::new(false));
        let sender = EventSender {
            events: event_sender,
            notified: Arc::clone(&notified),
            notify: Arc::new(notify),
        };
        let (input, input_receiver) = mpsc::channel();
        let pending_input = Arc::new(AtomicUsize::new(0));
        let exited = Arc::new(AtomicBool::new(false));
        let pty = Self {
            master: pair.master,
            killer: child.clone_killer(),
            process: child.process_id(),
            exited: Arc::clone(&exited),
            input,
            pending_input: Arc::clone(&pending_input),
            events,
            notified,
        };

        let output_sender = sender.clone();
        thread::Builder::new()
            .name("pty-read".into())
            .spawn(move || read_output(reader, &output_sender))?;
        thread::Builder::new()
            .name("pty-write".into())
            .spawn(move || write_input(writer, &input_receiver, &pending_input))?;
        thread::Builder::new()
            .name("pty-wait".into())
            .spawn(move || {
                let status = child.wait();
                exited.store(true, Ordering::Release);
                debug!(?status, "program exited");
                sender.send(PtyEvent::Exited);
            })?;
        Ok(pty)
    }

    /// Next event, waiting up to `timeout` for one.
    pub fn next_event(&self, timeout: Duration) -> Option<PtyEvent> {
        // Cleared before looking, so an event that arrives in between notifies again.
        self.notified.store(false, Ordering::Release);
        self.events.recv_timeout(timeout).ok()
    }

    /// Queues input for the program without blocking. Input is queued entirely or not at
    /// all, so that a command is never cut in half.
    pub fn write(&self, bytes: Vec<u8>) -> Result<(), PtyError> {
        let len = bytes.len();
        if len == 0 {
            return Ok(());
        }
        // Only this side adds to the counter, so it cannot overshoot.
        if self.pending_input.load(Ordering::Acquire) + len > MAX_PENDING_INPUT {
            return Err(PtyError::InputFull(len));
        }
        self.pending_input.fetch_add(len, Ordering::AcqRel);
        if self.input.send(bytes).is_err() {
            debug!("input after the program closed its terminal");
        }
        Ok(())
    }

    /// Where the program in the foreground is, or else the one that was started.
    /// They may not exist any more. Looking at them can take long, e.g. on a network.
    pub fn directories(&self) -> Vec<PathBuf> {
        let foreground = self.master.process_group_leader();
        let foreground = foreground.and_then(|process| u32::try_from(process).ok());
        // Once the program was reaped its process id may belong to someone else.
        let started = self
            .process
            .filter(|_| !self.exited.load(Ordering::Acquire));
        let directory = |process| std::fs::read_link(format!("/proc/{process}/cwd")).ok();
        // Those of other users are secret.
        let found = [foreground, started].into_iter().flatten();
        found.filter_map(directory).collect()
    }

    /// `cell` is the width and height of a cell in pixels, zero if unknown.
    pub fn resize(&self, size: Size, cell: (u32, u32)) -> Result<(), PtyError> {
        self.master
            .resize(pty_size(size, cell))
            .map_err(|error| PtyError::Resize(error.into()))
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // Once the program was reaped its process id may belong to someone else.
        if !self.exited.load(Ordering::Acquire)
            && let Err(error) = self.killer.kill()
        {
            debug!(%error, "cannot hang up the program");
        }
    }
}

fn pty_size(size: Size, cell: (u32, u32)) -> PtySize {
    let pixels = |count: usize, cell: u32| u16::try_from(count * cell as usize).unwrap_or(u16::MAX);
    PtySize {
        // `Size` was built from values that fit into u16.
        rows: size.rows() as u16,
        cols: size.cols() as u16,
        pixel_width: pixels(size.cols(), cell.0),
        pixel_height: pixels(size.rows(), cell.1),
    }
}

#[derive(Clone)]
struct EventSender {
    events: SyncSender<PtyEvent>,
    notified: Arc<AtomicBool>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl EventSender {
    /// Returns whether anyone is still interested.
    fn send(&self, event: PtyEvent) -> bool {
        // A full queue must have been announced already, otherwise this could block
        // without anyone knowing; every successful send below guarantees that.
        let delivered = self.events.send(event).is_ok();
        if delivered && !self.notified.swap(true, Ordering::AcqRel) {
            (self.notify)();
        }
        delivered
    }
}

fn read_output(mut reader: Box<dyn Read + Send>, sender: &EventSender) {
    let mut buffer = vec![0; READ_CHUNK];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(len) => {
                if !sender.send(PtyEvent::Output(buffer[..len].to_vec())) {
                    return;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                warn!(%error, "cannot read from the terminal");
                break;
            }
        }
    }
    sender.send(PtyEvent::Closed);
}

fn write_input(writer: Box<dyn Write + Send>, input: &Receiver<Vec<u8>>, pending: &AtomicUsize) {
    let mut writer = ManuallyDrop::new(writer);
    while let Ok(bytes) = input.recv() {
        let result = writer.write_all(&bytes).and_then(|()| writer.flush());
        pending.fetch_sub(bytes.len(), Ordering::AcqRel);
        if let Err(error) = result {
            debug!(%error, "cannot write to the terminal");
            return;
        }
    }
}
