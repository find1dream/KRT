//! Images sent with the kitty graphics protocol.
//!
//! Programs are not trusted: sizes are checked before anything is allocated, and all images
//! together stay within a limit.

mod control;
mod decode;

use std::time::Instant;

use control::{Control, Malformed};
use decode::Encoding;

use crate::base64;

/// Images kept at the same time.
const MAX_IMAGES: usize = 1024;
/// Memory of all images together.
const MAX_TOTAL: usize = 256 << 20;

/// Decompressed bytes allowed at once, and per second after that. A few kilobytes can expand to
/// gigabytes, which would keep the processor busy long after the program was stopped.
const WORK_BURST: f64 = (512 << 20) as f64;
const WORK_PER_SECOND: f64 = (256 << 20) as f64;

const TOO_MUCH_WORK: Failure = Failure {
    code: "EBUSY",
    message: "too much compressed data, try again later",
};

/// Pictures sent by programs.
#[derive(Debug, Default)]
pub struct Graphics {
    /// Oldest first.
    images: Vec<Image>,
    upload: Option<Upload>,
    /// The last id that was chosen for a program.
    last_id: u32,
    allowance: Allowance,
}

/// Limits how much work compressed data may cause.
#[derive(Debug)]
struct Allowance {
    /// Bytes that may still be decompressed, negative after a large image.
    left: f64,
    updated: Instant,
}

impl Default for Allowance {
    fn default() -> Self {
        Self {
            left: WORK_BURST,
            updated: Instant::now(),
        }
    }
}

impl Allowance {
    fn is_used_up(&mut self, now: Instant) -> bool {
        let passed = now.saturating_duration_since(self.updated).as_secs_f64();
        self.left = (self.left + passed * WORK_PER_SECOND).min(WORK_BURST);
        self.updated = now;
        self.left <= 0.0
    }

    fn spend(&mut self, bytes: usize) {
        self.left -= bytes as f64;
    }
}

/// A picture in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Chosen by the program, zero if it did not.
    pub id: u32,
    /// Another name chosen by the program, zero if it did not.
    pub number: u32,
    pub pixels: Pixels,
}

/// Pixels in the order red, green, blue, alpha. Not premultiplied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Why a command failed, as told to the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Failure {
    code: &'static str,
    message: &'static str,
}

impl Failure {
    const fn invalid(message: &'static str) -> Self {
        Self {
            code: "EINVAL",
            message,
        }
    }
}

/// Who gets the reply to a command, and which ones.
#[derive(Debug, Clone, Copy)]
struct Recipient {
    id: u32,
    number: u32,
    /// 1: only failures, 2: nothing.
    quiet: u32,
}

impl Recipient {
    fn reply(self, result: Result<(), Failure>) -> Option<String> {
        let silent = match result {
            Ok(()) => self.quiet >= 1,
            Err(_) => self.quiet >= 2,
        };
        // Without a name the program could not tell what the reply is about.
        if silent || (self.id == 0 && self.number == 0) {
            return None;
        }
        let mut names = Vec::new();
        if self.id != 0 {
            names.push(format!("i={}", self.id));
        }
        if self.number != 0 {
            names.push(format!("I={}", self.number));
        }
        let names = names.join(",");
        Some(match result {
            Ok(()) => format!("\x1b_G{names};OK\x1b\\"),
            Err(Failure { code, message }) => format!("\x1b_G{names};{code}:{message}\x1b\\"),
        })
    }
}

/// An image that is arriving, possibly in several commands.
#[derive(Debug)]
struct Upload {
    recipient: Recipient,
    /// Only tests whether the image can be read.
    query: bool,
    /// What is wrong is reported at the end, when all chunks were skipped.
    encoding: Result<Encoding, Failure>,
    data: Vec<u8>,
}

impl Upload {
    fn new(control: &Control<'_>, recipient: Recipient, query: bool) -> Result<Self, Malformed> {
        let medium = control.letter(b't')?.unwrap_or(b'd');
        let (format, compression) = (control.number(b'f')?, control.letter(b'o')?);
        let (width, height) = (control.number(b's')?, control.number(b'v')?);
        let encoding = if medium != b'd' {
            Err(Failure {
                code: "EPERM",
                message: "only direct transmission is allowed",
            })
        } else if recipient.id != 0 && recipient.number != 0 {
            Err(Failure::invalid("both an id and a number"))
        } else {
            Encoding::new(format, width, height, compression)
        };
        Ok(Self {
            recipient,
            query,
            encoding,
            data: Vec::new(),
        })
    }

    fn add(&mut self, payload: &[u8]) {
        let Ok(encoding) = self.encoding else {
            return;
        };
        let failure = match base64::decode(payload) {
            None => Failure::invalid("malformed base64"),
            Some(data) if self.data.len() + data.len() > encoding.max_transmission() => Failure {
                code: "EFBIG",
                message: "too much data",
            },
            Some(data) => {
                self.data.extend_from_slice(&data);
                return;
            }
        };
        self.encoding = Err(failure);
        self.data = Vec::new();
    }
}

impl Graphics {
    /// Carries out the body of a graphics escape code, without the leading `G`. Returns the
    /// reply for the program.
    pub fn execute(&mut self, body: &[u8]) -> Option<String> {
        self.execute_at(body, Instant::now())
    }

    fn execute_at(&mut self, body: &[u8], now: Instant) -> Option<String> {
        // Like kitty, says nothing about commands it does not understand.
        self.try_execute(body, now).unwrap_or_default()
    }

    fn try_execute(&mut self, body: &[u8], now: Instant) -> Result<Option<String>, Malformed> {
        let end = body.iter().position(|byte| *byte == b';');
        let (control, payload) = match end {
            Some(end) => (&body[..end], &body[end + 1..]),
            None => (body, &[][..]),
        };
        let control = Control::parse(control)?;
        let action = control.letter(b'a')?;
        let quiet = control.number(b'q')?;
        let more = control.number(b'm')? != 0;

        let continues = control.only_has(b"maqiI") && matches!(action, None | Some(b'f'));
        let upload = self.upload.take();
        if let Some(mut upload) = upload.filter(|_| continues) {
            upload.recipient.quiet = upload.recipient.quiet.max(quiet);
            upload.add(payload);
            return Ok(self.proceed(upload, more, now));
        }

        let recipient = Recipient {
            id: control.number(b'i')?,
            number: control.number(b'I')?,
            quiet,
        };
        Ok(match action.unwrap_or(b't') {
            action @ (b't' | b'q') => {
                let mut upload = Upload::new(&control, recipient, action == b'q')?;
                upload.add(payload);
                self.proceed(upload, more, now)
            }
            b'd' => None,
            _ => recipient.reply(Err(Failure::invalid("unsupported action"))),
        })
    }

    /// Waits for more data or finishes an upload.
    fn proceed(&mut self, upload: Upload, more: bool, now: Instant) -> Option<String> {
        if more {
            self.upload = Some(upload);
            return None;
        }
        let Upload {
            mut recipient,
            query,
            encoding,
            data,
        } = upload;
        let result = encoding.and_then(|encoding| {
            if encoding.expands() && self.allowance.is_used_up(now) {
                return Err(TOO_MUCH_WORK);
            }
            let mut work = 0;
            let pixels = encoding.decode(data, &mut work);
            self.allowance.spend(work);
            pixels
        });
        let result = result.map(|pixels| {
            if query {
                return;
            }
            if recipient.number != 0 {
                recipient.id = self.free_id();
            }
            self.insert(Image {
                id: recipient.id,
                number: recipient.number,
                pixels,
            });
        });
        recipient.reply(result)
    }

    /// An id no image has. Goes on from the last one, so that it does not search for long.
    fn free_id(&mut self) -> u32 {
        loop {
            self.last_id = self.last_id.wrapping_add(1).max(1);
            if self.images.iter().all(|image| image.id != self.last_id) {
                return self.last_id;
            }
        }
    }

    /// Adds an image, replaces one with the same id, and removes old ones if there are too
    /// many.
    fn insert(&mut self, image: Image) {
        if image.id != 0 {
            self.images.retain(|old| old.id != image.id);
        }
        self.images.push(image);
        let mut total: usize = self
            .images
            .iter()
            .map(|image| image.pixels.rgba.len())
            .sum();
        let mut excess = 0;
        while total > MAX_TOTAL || self.images.len() - excess > MAX_IMAGES {
            total -= self.images[excess].pixels.rgba.len();
            excess += 1;
        }
        self.images.drain(..excess);
    }

    /// Removes everything when the terminal is reset, but not what was learned about the
    /// program: it could reset the terminal after every command.
    pub fn clear(&mut self) {
        self.images.clear();
        self.upload = None;
    }

    pub fn images(&self) -> &[Image] {
        &self.images
    }

    /// Size of the unfinished upload.
    #[cfg(test)]
    fn pending_bytes(&self) -> usize {
        self.upload.as_ref().map_or(0, |upload| upload.data.len())
    }
}

#[cfg(test)]
mod tests;
