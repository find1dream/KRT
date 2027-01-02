//! Plays sounds through a program of the sound system, so that KRT needs no library for it.

mod synth;

use std::io::{self, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use tracing::{debug, warn};

pub use synth::Sound;
use synth::{RATE, Synth};

/// Sounds waiting for the thread. More at once are not worth hearing.
const QUEUE: usize = 16;
/// Samples that are made at once: 10 ms.
const CHUNK: usize = RATE as usize / 100;
/// The pipe holds 43 ms. A larger one would delay every sound by its size.
const PIPE: usize = 4096;
/// Silence after which the program ends, as it costs power. Until then the next key is heard
/// without delay.
const PATIENCE: Duration = Duration::from_secs(4);

/// A player that takes nothing for this long is stuck.
const ANSWER: Duration = Duration::from_millis(500);
/// What is still played when the window closes: 30 ms to fade out, and as much silence as fits
/// into the pipe and the player.
const FAREWELL: Duration = Duration::from_millis(120);
/// Before trying the next player, and before trying all of them again.
const SHORT_PAUSE: Duration = Duration::from_secs(1);
const LONG_PAUSE: Duration = Duration::from_secs(60);

/// Programs that play samples from a pipe, and their arguments. They call themselves KRT, because
/// desktops remember a volume for each name and for roles such as notifications.
const PLAYERS: [(&str, &[&str]); 3] = [
    (
        "pw-cat",
        &[
            "--playback",
            "--raw",
            "--format=s16",
            "--rate=48000",
            "--channels=1",
            "--latency=20ms",
            "--properties={ application.name = \"KRT\" node.name = \"KRT\" media.role = \"KRT\" }",
            "-",
        ],
    ),
    (
        "pacat",
        &[
            "--playback",
            "--raw",
            "--format=s16ne",
            "--rate=48000",
            "--channels=1",
            "--latency-msec=20",
            "--client-name=KRT",
        ],
    ),
    (
        "aplay",
        &[
            "-q", "-t", "raw", "-f", "S16", "-r", "48000", "-c", "1", "-B", "40000",
        ],
    ),
];

/// Plays sounds on another thread, because writing them takes as long as they last.
pub struct Player {
    /// Nothing while it ends.
    sounds: Option<SyncSender<Sound>>,
    /// Closed when the thread ended.
    ended: Receiver<()>,
}

impl Player {
    pub fn start() -> std::io::Result<Self> {
        let (sounds, receiver) = mpsc::sync_channel(QUEUE);
        let (alive, ended) = mpsc::sync_channel::<()>(0);
        thread::Builder::new().name("sound".into()).spawn(move || {
            let _alive = alive;
            serve(&receiver);
        })?;
        Ok(Self {
            sounds: Some(sounds),
            ended,
        })
    }

    /// Returns whether it will be played, unless there is no way to play anything.
    pub fn play(&self, sound: Sound) -> bool {
        let sounds = self.sounds.as_ref();
        sounds.is_some_and(|sounds| sounds.try_send(sound).is_ok())
    }
}

impl Drop for Player {
    /// Lets the sound fade out, and makes sure that no program is left.
    fn drop(&mut self) {
        self.sounds = None;
        if let Err(RecvTimeoutError::Timeout) = self.ended.recv_timeout(ANSWER + FAREWELL) {
            warn!("the sound does not end");
        }
    }
}

fn serve(sounds: &Receiver<Sound>) {
    let mut synth = Synth::default();
    // Programs that do not work are passed over.
    let mut players = PLAYERS.iter();
    loop {
        if synth.is_silent() {
            let Ok(sound) = sounds.recv() else { return };
            synth.play(sound);
            continue;
        }
        let Some((program, arguments)) = players.as_slice().first() else {
            warn!("no sound: none of pw-cat, pacat and aplay works");
            players = PLAYERS.iter();
            if !pause(&mut synth, sounds, LONG_PAUSE) {
                return;
            }
            continue;
        };
        let started = Instant::now();
        let played =
            Stream::open(program, arguments).and_then(|mut stream| stream.play(&mut synth, sounds));
        match played {
            Ok(End::Silence) => debug!("nothing to hear, the player ends"),
            Ok(End::Closed) => return,
            Err(error) => {
                debug!(program, %error, "the player does not work");
                if started.elapsed() < LONG_PAUSE / 10 {
                    players.next();
                }
                // For example because the sound system is starting again.
                if !pause(&mut synth, sounds, SHORT_PAUSE) {
                    return;
                }
            }
        }
    }
}

/// Waits before the next attempt. Only the hum is still wanted after that. Returns whether the
/// window is still there.
fn pause(synth: &mut Synth, sounds: &Receiver<Sound>, length: Duration) -> bool {
    let end = Instant::now() + length;
    let mut hum = synth.wanted_hum();
    loop {
        match sounds.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Sound::Hum(volume)) => hum = volume,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
    *synth = Synth::default();
    synth.play(Sound::Hum(hum));
    true
}

/// Why a player is not needed any more.
enum End {
    Silence,
    /// The window is gone.
    Closed,
}

/// A program that plays what is written to it.
struct Stream {
    player: Child,
    input: ChildStdin,
}

impl Stream {
    fn open(program: &str, arguments: &[&str]) -> io::Result<Self> {
        let mut player = Command::new(program)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let Some(input) = player.stdin.take() else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        let stream = Self { player, input };
        if let Err(error) = rustix::pipe::fcntl_setpipe_size(&stream.input, PIPE) {
            debug!(%error, "sounds will be late");
        }
        // A player that stops reading must not keep this thread, nor live longer than it.
        rustix::io::ioctl_fionbio(&stream.input, true)?;
        debug!(program, "playing sounds");
        Ok(stream)
    }

    /// Plays until it was silent for a while. The pipe sets the pace.
    fn play(&mut self, synth: &mut Synth, sounds: &Receiver<Sound>) -> io::Result<End> {
        let mut silence = Duration::ZERO;
        while silence < PATIENCE {
            loop {
                match sounds.try_recv() {
                    Ok(sound) => synth.play(sound),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        synth.release();
                        // The silence behind it pushes the rest out of the pipe.
                        for _ in 0..FAREWELL.as_millis() / 10 {
                            self.write(synth)?;
                        }
                        return Ok(End::Closed);
                    }
                }
            }
            if synth.is_silent() {
                silence += Duration::from_millis(10);
            } else {
                silence = Duration::ZERO;
            }
            self.write(synth)?;
        }
        Ok(End::Silence)
    }

    /// Writes the next 10 ms as soon as there is room.
    fn write(&mut self, synth: &mut Synth) -> io::Result<()> {
        let mut samples = [0; CHUNK];
        synth.fill(&mut samples);
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_ne_bytes())
            .collect();
        let mut left = &bytes[..];
        while !left.is_empty() {
            match self.input.write(left) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(count) => left = &left[count..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => self.wait()?,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn wait(&self) -> io::Result<()> {
        let mut input = [PollFd::new(&self.input, PollFlags::OUT)];
        let limit = Timespec::try_from(ANSWER).map_err(io::Error::other)?;
        match poll(&mut input, Some(&limit)) {
            Ok(0) => Err(io::ErrorKind::TimedOut.into()),
            Ok(_) | Err(Errno::INTR) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // What is left in it is silence, or belongs to a window that is gone.
        if let Err(error) = self.player.kill().and_then(|()| self.player.wait()) {
            debug!(%error, "the player does not end");
        }
    }
}
