//! Images sent with the kitty graphics protocol.
//!
//! Programs are not trusted: sizes are checked before anything is allocated, and all images
//! together stay within a limit.

mod control;
mod decode;
mod film;
pub mod placeholder;
mod placement;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

pub use film::Frame;
pub use placeholder::PLACEHOLDER;
use placeholder::Tile;
pub use placement::{Canvas, Picture, Sampling};

use control::{Control, Malformed};
use decode::Encoding;
use film::{Blend, Controls, Drawing, Film, Patch};
use placement::{Placement, Request};

use crate::base64;

/// Images kept at the same time.
const MAX_IMAGES: usize = 1024;
/// Placements on one screen.
const MAX_PLACEMENTS: usize = 1024;
/// Memory of all images together.
const MAX_TOTAL: usize = 256 << 20;
/// Memory of the frames of all animations, besides the first ones.
const MAX_FRAMES_TOTAL: usize = 512 << 20;

/// Decompressed bytes allowed at once, and per second after that. A few kilobytes can expand to
/// gigabytes, which would keep the processor busy long after the program was stopped.
const WORK_BURST: f64 = (512 << 20) as f64;
const WORK_PER_SECOND: f64 = (256 << 20) as f64;
/// Copying bytes is this many times faster than decompressing them.
const COPY_SPEED: usize = 8;

/// The key of the next image or frame.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

/// A number that was never returned before.
fn new_key() -> u64 {
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}

const NO_IMAGE: Failure = Failure {
    code: "ENOENT",
    message: "no such image",
};
const NO_SPACE: Failure = Failure {
    code: "ENOSPC",
    message: "too many frames",
};
const TOO_MUCH_WORK: Failure = Failure {
    code: "EBUSY",
    message: "too much work, try again later",
};

/// Pictures sent by programs.
#[derive(Debug, Default)]
pub struct Graphics {
    /// No animation goes on before.
    resting_until: Option<Instant>,
    /// Oldest first.
    images: Vec<Image>,
    /// On the primary and the alternate screen, oldest first.
    placements: [Vec<Placement>; 2],
    /// Those that only placeholders refer to.
    virtuals: Vec<Placement>,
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
    /// Never used twice, unlike the other names.
    pub key: u64,
    /// Chosen by the program, zero if it did not.
    pub id: u32,
    /// Another name chosen by the program, zero if it did not.
    pub number: u32,
    film: Film,
}

impl Image {
    /// What is visible of it now.
    pub fn shown(&self) -> &Frame {
        self.film.shown()
    }

    /// Memory of the image without an animation.
    fn bytes(&self) -> usize {
        self.shown().pixels.rgba.len()
    }

    fn is_nameless(&self) -> bool {
        self.id == 0 && self.number == 0
    }
}

/// Pixels in the order red, green, blue, alpha. Not premultiplied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Nothing behind it shows through.
    pub opaque: bool,
}

impl Pixels {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        let opaque = film::is_opaque(&rgba);
        Self {
            width,
            height,
            rgba,
            opaque,
        }
    }

    /// Where a pixel is in the data.
    fn offset(&self, x: u32, y: u32) -> usize {
        (y as usize * self.width as usize + x as usize) * 4
    }

    /// A copy of a rectangle, which must be inside.
    fn part(&self, (x, y): (u32, u32), (width, height): (u32, u32)) -> Self {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for row in y..y + height {
            rgba.extend_from_slice(&self.rgba[self.offset(x, row)..][..width as usize * 4]);
        }
        Self::new(width, height, rgba)
    }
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
    placement: u32,
    frame: u32,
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
        if self.placement != 0 {
            names.push(format!("p={}", self.placement));
        }
        if self.frame != 0 {
            names.push(format!("r={}", self.frame));
        }
        let names = names.join(",");
        Some(match result {
            Ok(()) => format!("\x1b_G{names};OK\x1b\\"),
            Err(Failure { code, message }) => format!("\x1b_G{names};{code}:{message}\x1b\\"),
        })
    }
}

/// What happens to an image once it is complete.
#[derive(Debug, Clone, Copy)]
enum Purpose {
    /// Only tests whether it can be read.
    Query,
    Keep,
    Display(Request),
    /// It is a part of an existing image.
    Frame(Drawing),
}

/// An image that is arriving, possibly in several commands.
#[derive(Debug)]
struct Upload {
    recipient: Recipient,
    purpose: Purpose,
    /// What is wrong is reported at the end, when all chunks were skipped.
    encoding: Result<Encoding, Failure>,
    data: Vec<u8>,
}

impl Upload {
    fn new(
        control: &Control<'_>,
        recipient: Recipient,
        purpose: Purpose,
    ) -> Result<Self, Malformed> {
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
            let supported = match purpose {
                Purpose::Display(request) => request.check(),
                _ => Ok(()),
            };
            supported.and_then(|()| Encoding::new(format, width, height, compression))
        };
        Ok(Self {
            recipient,
            purpose,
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

fn parse_blend(mode: u32) -> Blend {
    if mode == 1 {
        Blend::Replace
    } else {
        Blend::Over
    }
}

fn parse_drawing(control: &Control<'_>) -> Result<Drawing, Malformed> {
    Ok(Drawing {
        frame: control.number(b'r')?,
        base: control.number(b'c')?,
        background: control.number(b'Y')?.to_be_bytes(),
        at: (control.number(b'x')?, control.number(b'y')?),
        gap: control.signed(b'z')?,
        blend: parse_blend(control.number(b'X')?),
    })
}

fn parse_patch(control: &Control<'_>) -> Result<Patch, Malformed> {
    Ok(Patch {
        from: control.number(b'r')?,
        to: control.number(b'c')?,
        source: (control.number(b'X')?, control.number(b'Y')?),
        target: (control.number(b'x')?, control.number(b'y')?),
        size: (control.number(b'w')?, control.number(b'h')?),
        blend: parse_blend(control.number(b'C')?),
    })
}

fn parse_controls(control: &Control<'_>) -> Result<Controls, Malformed> {
    Ok(Controls {
        state: control.number(b's')?,
        loops: control.number(b'v')?,
        show: control.number(b'c')?,
        frame: control.number(b'r')?,
        gap: control.signed(b'z')?,
    })
}

/// Whether a value that is not the default has an effect for an action.
fn is_supported(action: u8, key: u8, value: &str) -> bool {
    let transmits = b"tTqf".contains(&action);
    let displays = b"Tp".contains(&action);
    let number: Option<u32> = value.parse().ok();
    let is_positive = number.is_some_and(|number| number > 0);
    let is_negative = value.parse::<i32>().is_ok_and(|number| number < 0);
    match (action, key) {
        // The keys of animations have meanings of their own.
        (b'f' | b'c', b'x' | b'y' | b'c' | b'r' | b'Y') => return is_positive,
        (b'f', b'X') | (b'c', b'C') => return value == "1",
        (b'c', b'X' | b'w' | b'h') | (b'a', b'v' | b'r' | b'c') | (b'd', b'r') => {
            return is_positive;
        }
        (b'f' | b'a', b'z') => return is_positive || is_negative,
        (b'a', b's') => return matches!(value, "1" | "2" | "3"),
        _ => {}
    }
    match key {
        b'f' => transmits && matches!(value, "24" | "100"),
        b'o' => transmits && value == "z",
        b's' | b'v' => transmits && is_positive,
        b'p' => (displays || action == b'd') && is_positive,
        b'w' | b'h' | b'X' | b'Y' | b'c' | b'r' => displays && is_positive,
        b'C' | b'U' => displays && value == "1",
        b'k' => displays && matches!(value, "1" | "2"),
        b'x' | b'y' => (displays || action == b'd') && is_positive,
        b'z' => (displays || action == b'd') && (is_positive || is_negative),
        b'd' => {
            action == b'd'
                && matches!(value.as_bytes(), [what] if *what != b'a' && b"ainrcpqxyzf".contains(&what.to_ascii_lowercase()))
        }
        _ => false,
    }
}

/// Whether a command that names `images`, and a placement unless it is zero, means this one.
fn chosen_by_name(placement: &Placement, images: &HashSet<u64>, name: u32) -> bool {
    images.contains(&placement.image) && (name == 0 || placement.id() == name)
}

/// What the terminal has to do after a command.
#[derive(Debug, Default)]
pub struct Outcome {
    /// For the program.
    pub reply: Option<String>,
    /// Columns and rows to move the cursor behind an image.
    pub covered: Option<(u32, u32)>,
}

impl From<Option<String>> for Outcome {
    fn from(reply: Option<String>) -> Self {
        Self {
            reply,
            covered: None,
        }
    }
}

impl Graphics {
    /// Carries out the body of a graphics escape code, without the leading `G`.
    pub fn execute(&mut self, body: &[u8], canvas: &Canvas) -> Outcome {
        self.execute_at(body, canvas, Instant::now())
    }

    fn execute_at(&mut self, body: &[u8], canvas: &Canvas, now: Instant) -> Outcome {
        // Like kitty, says nothing about commands it does not understand.
        self.try_execute(body, canvas, now).unwrap_or_default()
    }

    fn try_execute(
        &mut self,
        body: &[u8],
        canvas: &Canvas,
        now: Instant,
    ) -> Result<Outcome, Malformed> {
        let end = body.iter().position(|byte| *byte == b';');
        let (control, payload) = match end {
            Some(end) => (&body[..end], &body[end + 1..]),
            None => (body, &[][..]),
        };
        let control = Control::parse(control)?;
        let action = control.letter(b'a')?;
        let quiet = control.number(b'q')?;
        if action == Some(b'q')
            && let Some(asked) = control.letter(b'e')?
        {
            return Ok(Self::report_features(&control, asked, quiet)?.into());
        }
        let more = control.number(b'm')? != 0;

        // Only chunks have neither a format nor a size.
        let continues =
            control.only_has(b"maqiI") && matches!(action, None | Some(b't' | b'T' | b'q' | b'f'));
        let upload = self.upload.take();
        if let Some(mut upload) = upload.filter(|_| continues) {
            upload.recipient.quiet = upload.recipient.quiet.max(quiet);
            upload.add(payload);
            return Ok(self.proceed(upload, more, canvas, now));
        }

        let mut recipient = Recipient {
            id: control.number(b'i')?,
            number: control.number(b'I')?,
            placement: 0,
            frame: 0,
            quiet,
        };
        Ok(match action.unwrap_or(b't') {
            action @ (b't' | b'T' | b'q' | b'f') => {
                let purpose = match action {
                    b'T' => {
                        let request = Request::parse(&control)?;
                        recipient.placement = request.id;
                        Purpose::Display(request)
                    }
                    b'f' => Purpose::Frame(parse_drawing(&control)?),
                    b'q' => Purpose::Query,
                    _ => Purpose::Keep,
                };
                let mut upload = Upload::new(&control, recipient, purpose)?;
                upload.add(payload);
                self.proceed(upload, more, canvas, now)
            }
            b'p' => {
                let request = Request::parse(&control)?;
                recipient.placement = request.id;
                let image = self.find(recipient.id, recipient.number);
                let result = image.ok_or(NO_IMAGE).and_then(|index| {
                    recipient.id = self.images[index].id;
                    self.place(index, request, canvas)
                });
                Outcome {
                    reply: recipient.reply(result.map(|_| ())),
                    covered: result.unwrap_or_default(),
                }
            }
            b'a' => {
                let mut controls = parse_controls(&control)?;
                let result = match self.find(recipient.id, recipient.number) {
                    Some(index) => {
                        let film = &mut self.images[index].film;
                        // Each other frame has to be copied to the GPU.
                        if controls.show > 0 && !film.shows(controls.show) {
                            if self.allowance.is_used_up(now) {
                                controls.show = 0;
                            } else {
                                self.allowance.spend(film.pixel_bytes());
                            }
                        }
                        film.control(&controls);
                        // Nobody waits for a reply, as with deleting.
                        return Ok(Outcome::default());
                    }
                    None => Err(NO_IMAGE),
                };
                recipient.reply(result).into()
            }
            b'c' => {
                let patch = parse_patch(&control)?;
                let image = self.find(recipient.id, recipient.number);
                let result = image.ok_or(NO_IMAGE).and_then(|index| {
                    if self.allowance.is_used_up(now) {
                        return Err(TOO_MUCH_WORK);
                    }
                    let film = &mut self.images[index].film;
                    self.allowance.spend(film.frame_bytes());
                    film.compose(&patch)
                });
                recipient.reply(result).into()
            }
            b'd' => {
                self.delete(&control, canvas)?;
                Outcome::default()
            }
            _ => recipient
                .reply(Err(Failure::invalid("unsupported action")))
                .into(),
        })
    }

    /// Tells which of the keys of a command would have an effect, without doing anything.
    fn report_features(
        control: &Control<'_>,
        action: u8,
        quiet: u32,
    ) -> Result<Option<String>, Malformed> {
        let id = control.number(b'i')?;
        if id == 0 || quiet >= 1 {
            return Ok(None);
        }
        let mut reply = format!("\x1b_Gi={id}");
        if b"tTpqdfac".contains(&action) {
            reply.push_str(",e=");
            reply.push(char::from(action));
            for (key, value) in control.pairs() {
                if is_supported(action, key, value) {
                    reply.push_str(&format!(",{}={value}", char::from(key)));
                }
            }
        }
        reply.push_str(";OK\x1b\\");
        Ok(Some(reply))
    }

    /// Waits for more data or finishes an upload.
    fn proceed(&mut self, upload: Upload, more: bool, canvas: &Canvas, now: Instant) -> Outcome {
        if more {
            self.upload = Some(upload);
            return Outcome::default();
        }
        let Upload {
            mut recipient,
            purpose,
            encoding,
            data,
        } = upload;
        let admitted = encoding.as_ref().is_ok_and(|encoding| encoding.expands());
        let result = encoding.and_then(|encoding| {
            if admitted && self.allowance.is_used_up(now) {
                return Err(TOO_MUCH_WORK);
            }
            let mut work = 0;
            let pixels = encoding.decode(data, &mut work);
            self.allowance.spend(work);
            pixels
        });
        let result = result.and_then(|pixels| {
            if let Purpose::Query = purpose {
                return Ok(None);
            }
            if let Purpose::Frame(drawing) = purpose {
                recipient.frame = self.draw_frame(&recipient, pixels, &drawing, admitted, now)?;
                return Ok(None);
            }
            if recipient.number != 0 {
                recipient.id = self.free_id();
            }
            self.insert(Image {
                key: new_key(),
                id: recipient.id,
                number: recipient.number,
                film: Film::new(pixels),
            });
            match purpose {
                Purpose::Display(request) => {
                    let result = self.place(self.images.len() - 1, request, canvas);
                    self.sweep();
                    result
                }
                _ => Ok(None),
            }
        });
        Outcome {
            reply: recipient.reply(result.map(|_| ())),
            covered: result.unwrap_or_default(),
        }
    }

    /// Adds or changes a frame of an image. Returns its number. If it was `admitted`, it is not
    /// asked again whether there is too much to do: that would waste the work done for it.
    fn draw_frame(
        &mut self,
        recipient: &Recipient,
        pixels: Pixels,
        drawing: &Drawing,
        admitted: bool,
        now: Instant,
    ) -> Result<u32, Failure> {
        let index = self.find(recipient.id, recipient.number).ok_or(NO_IMAGE)?;
        let image = &mut self.images[index];
        let (key, size) = (image.key, image.film.frame_bytes());
        let adds = image.film.adds(drawing.frame);
        if adds && image.film.is_full() {
            return Err(NO_SPACE);
        }
        // A few bytes can change a large frame.
        let copied = image.film.pixel_bytes().saturating_sub(pixels.rgba.len()) / COPY_SPEED;
        if copied > 0 && !admitted && self.allowance.is_used_up(now) {
            return Err(TOO_MUCH_WORK);
        }
        self.allowance.spend(copied);
        if !adds {
            return image.film.draw(pixels, drawing);
        }
        self.make_room_for_frame(key, size)?;
        // Other images may be gone now.
        let index = self.find(recipient.id, recipient.number).ok_or(NO_IMAGE)?;
        self.images[index].film.draw(pixels, drawing)
    }

    /// Removes animations that are not displayed until there is room for another frame of the
    /// image `key`.
    fn make_room_for_frame(&mut self, key: u64, size: usize) -> Result<(), Failure> {
        let total = |images: &[Image]| -> usize {
            images.iter().map(|image| image.film.extra_bytes()).sum()
        };
        let mut excess = (total(&self.images) + size).saturating_sub(MAX_FRAMES_TOTAL);
        if excess == 0 {
            return Ok(());
        }
        let used = self.used();
        let mut removed = HashSet::new();
        for image in &self.images {
            let bytes = image.film.extra_bytes();
            if excess > 0 && bytes > 0 && image.key != key && !used.contains(&image.key) {
                excess = excess.saturating_sub(bytes);
                removed.insert(image.key);
            }
        }
        if excess > 0 {
            return Err(NO_SPACE);
        }
        self.images.retain(|image| !removed.contains(&image.key));
        Ok(())
    }

    /// Index of the image with this id, or of the newest one with this number.
    fn find(&self, id: u32, number: u32) -> Option<usize> {
        self.images.iter().rposition(|image| {
            if id != 0 {
                image.id == id
            } else {
                number != 0 && image.number == number
            }
        })
    }

    /// Displays an image at the cursor. Returns how many columns and rows to move the cursor.
    fn place(
        &mut self,
        index: usize,
        mut request: Request,
        canvas: &Canvas,
    ) -> Result<Option<(u32, u32)>, Failure> {
        let image = &self.images[index];
        if image.id == 0 {
            request.id = 0;
            if request.is_virtual {
                return Err(Failure::invalid("placeholders need an image with an id"));
            }
        }
        let placement = Placement::new(image.key, &image.shown().pixels, request, canvas)?;
        if request.is_virtual {
            let key = image.key;
            self.virtuals
                .retain(|old| old.image != key || old.id() != request.id);
            if self.virtuals.len() == MAX_PLACEMENTS {
                self.virtuals.remove(0);
            }
            self.virtuals.push(placement);
            return Ok(None);
        }
        if request.id != 0 {
            let key = image.key;
            self.placements[usize::from(canvas.alternate)]
                .retain(|old| old.image != key || old.id() != request.id);
        }
        let covered = (placement.cols, placement.rows);
        let placements = &mut self.placements[usize::from(canvas.alternate)];
        if image.is_nameless() && image.shown().pixels.opaque {
            // The frames of a video: nothing can bring back what is below.
            let images = &self.images;
            placements.retain(|old| {
                let is_old = |image: &&Image| image.key == old.image;
                !(old.covers_the_same(&placement)
                    && images.iter().find(is_old).is_some_and(Image::is_nameless))
            });
        }
        if placements.len() == MAX_PLACEMENTS {
            placements.remove(0);
        }
        placements.push(placement);
        self.sweep();
        Ok((!request.keeps_cursor).then_some(covered))
    }

    fn delete(&mut self, control: &Control<'_>, canvas: &Canvas) -> Result<(), Malformed> {
        let what = control.letter(b'd')?.unwrap_or(b'a');
        let [x, y, id] = b"xyi".map(|key| control.number(key));
        let (x, y, id) = (x?, y?, id?);
        let (number, name) = (control.number(b'I')?, control.number(b'p')?);
        let z = control.signed(b'z')?;
        // Positions start at one, zero is none.
        let col = (x as usize).checked_sub(1);
        let line = u64::from(y).checked_sub(1).map(|row| canvas.top + row);
        let at = canvas.cursor;

        if what.eq_ignore_ascii_case(&b'f') {
            if let Some(index) = self.find(id, number) {
                self.images[index].film.remove(control.number(b'r')?);
            }
            return Ok(());
        }

        let name = if what.eq_ignore_ascii_case(&b'r') {
            0
        } else {
            name
        };

        // Images that are meant themselves, also if they are not displayed.
        let images: HashSet<u64> = match what.to_ascii_lowercase() {
            b'i' if id != 0 => self.find(id, 0).into_iter().collect(),
            b'n' if number != 0 => self.find(0, number).into_iter().collect(),
            b'r' => {
                let range = x.max(1)..=y;
                let images = self.images.iter().enumerate();
                images
                    .filter(|(_, image)| range.contains(&image.id))
                    .map(|(index, _)| index)
                    .collect()
            }
            _ => HashSet::new(),
        }
        .into_iter()
        .map(|index: usize| self.images[index].key)
        .collect();
        let chosen = |placement: &Placement| match what.to_ascii_lowercase() {
            // Also below the screen, where a smaller window left them.
            b'a' => placement.end() > canvas.top,
            b'i' | b'n' | b'r' => chosen_by_name(placement, &images, name),
            b'c' => {
                placement.covers_col(at.col) && placement.covers_line(canvas.top + at.row as u64)
            }
            b'p' | b'q' => {
                col.is_some_and(|col| placement.covers_col(col))
                    && line.is_some_and(|line| placement.covers_line(line))
                    && (what.eq_ignore_ascii_case(&b'p') || placement.z() == z)
            }
            b'x' => col.is_some_and(|col| placement.covers_col(col)),
            b'y' => line.is_some_and(|line| placement.covers_line(line)),
            b'z' => placement.z() == z,
            _ => false,
        };
        let mut unused = if name == 0 {
            images.clone()
        } else {
            HashSet::new()
        };
        self.keep(canvas.alternate, |placement| {
            let chosen = chosen(placement);
            if chosen {
                unused.insert(placement.image);
            }
            !chosen
        });
        if matches!(what.to_ascii_lowercase(), b'i' | b'n' | b'r') {
            self.virtuals.retain(|placement| {
                let chosen = chosen_by_name(placement, &images, name);
                if chosen {
                    unused.insert(placement.image);
                }
                !chosen
            });
        }
        if what.is_ascii_uppercase() {
            let used = self.used();
            self.images
                .retain(|image| used.contains(&image.key) || !unused.contains(&image.key));
        }
        Ok(())
    }

    /// Removes the placements on a screen that `keep` is false for.
    fn keep(&mut self, alternate: bool, keep: impl FnMut(&mut Placement) -> bool) {
        let placements = &mut self.placements[usize::from(alternate)];
        let before = placements.len();
        placements.retain_mut(keep);
        if placements.len() < before {
            self.sweep();
        }
    }

    /// Removes images that have no name and are not displayed: nothing can refer to them.
    fn sweep(&mut self) {
        let used = self.used();
        self.images
            .retain(|image| !image.is_nameless() || used.contains(&image.key));
    }

    /// Keys of the images that are displayed somewhere.
    fn used(&self) -> HashSet<u64> {
        let placements = self.placements.iter().flatten().chain(&self.virtuals);
        placements.map(|placement| placement.image).collect()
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

    /// Adds an image and replaces one with the same id.
    fn insert(&mut self, image: Image) {
        if image.id != 0
            && let Some(old) = self.find(image.id, 0)
        {
            let old = self.images.remove(old);
            self.forget(&HashSet::from([old.key]));
        }
        let key = image.key;
        self.images.push(image);
        self.trim(key);
    }

    /// If there are too many images, removes old ones, first those that are not displayed, but
    /// never the one with the key `new`.
    fn trim(&mut self, new: u64) {
        let sizes = self.images.iter().map(Image::bytes);
        let (mut count, mut total) = (self.images.len(), sizes.sum::<usize>());
        if count <= MAX_IMAGES && total <= MAX_TOTAL {
            return;
        }
        let used = self.used();
        let (shown, hidden): (Vec<_>, Vec<_>) = self
            .images
            .iter()
            .filter(|image| image.key != new)
            .partition(|image| used.contains(&image.key));
        let mut removed = HashSet::new();
        for image in hidden.into_iter().chain(shown) {
            if count <= MAX_IMAGES && total <= MAX_TOTAL {
                break;
            }
            count -= 1;
            total -= image.bytes();
            removed.insert(image.key);
        }
        self.images.retain(|image| !removed.contains(&image.key));
        self.forget(&removed);
    }

    /// Removes the placements of images that are gone.
    fn forget(&mut self, images: &HashSet<u64>) {
        let all = self.placements.iter_mut().chain([&mut self.virtuals]);
        for placements in all {
            placements.retain(|placement| !images.contains(&placement.image));
        }
    }

    /// Removes everything when the terminal is reset, but not what was learned about the
    /// program: it could reset the terminal after every command.
    pub fn clear(&mut self) {
        self.images.clear();
        self.placements = Default::default();
        self.virtuals.clear();
        self.upload = None;
    }

    pub fn images(&self) -> &[Image] {
        &self.images
    }

    // ----- Following the text --------------------------------------------------------------

    /// Removes what is on a screen from line `first` on.
    pub fn clear_from(&mut self, alternate: bool, first: u64) {
        self.keep(alternate, |placement| placement.end() <= first);
    }

    /// Forgets what is only in lines before `first`, which do not exist any more.
    pub fn forget_before(&mut self, alternate: bool, first: u64) {
        self.keep(alternate, |placement| placement.end() > first);
    }

    /// Lines before `end` entered the history, so that later ones have a larger number.
    pub fn renumber(&mut self, alternate: bool, end: u64, count: u64) {
        for placement in &mut self.placements[usize::from(alternate)] {
            if placement.end() > end {
                placement.line += count;
            }
        }
    }

    /// Scrolls what is entirely in `lines` up, and cuts off what leaves them.
    pub fn move_up(&mut self, alternate: bool, lines: Range<u64>, count: u64) {
        self.keep(alternate, |placement| {
            let inside = placement.line >= lines.start && placement.end() <= lines.end;
            !inside || placement.move_up(count, lines.start)
        });
    }

    /// Scrolls what is entirely in `lines` down, and cuts off what leaves them.
    pub fn move_down(&mut self, alternate: bool, lines: Range<u64>, count: u64) {
        self.keep(alternate, |placement| {
            let inside = placement.line >= lines.start && placement.end() <= lines.end;
            !inside || placement.move_down(count, lines.end)
        });
    }

    /// Scrolls the whole screen down.
    pub fn move_all_down(&mut self, alternate: bool, lines: Range<u64>, count: u64) {
        self.keep(alternate, |placement| {
            if placement.end() > lines.start {
                placement.line += count;
            }
            placement.line < lines.end
        });
    }

    /// Adapts to another size of the cells in pixels.
    pub fn rescale(&mut self, cell: (u32, u32)) {
        if cell.0 > 0 && cell.1 > 0 {
            for placement in self.placements.iter_mut().flatten() {
                placement.rescale(cell);
            }
        }
    }

    /// The cells that the placements on the primary screen are anchored to.
    pub fn anchors(&self) -> Vec<(u64, usize)> {
        let placements = self.placements[0].iter();
        placements
            .map(|placement| (placement.line, placement.col))
            .collect()
    }

    /// Moves the placements to where their anchors are after rewrapping the text. `is_blank`
    /// tells whether there is no text in some lines.
    pub fn follow(
        &mut self,
        anchors: &[(u64, usize)],
        (old_cols, cols): (usize, usize),
        is_blank: impl Fn(Range<u64>) -> bool,
    ) {
        for (placement, (line, col)) in self.placements[0].iter_mut().zip(anchors) {
            placement.line = *line;
            placement.fit(*col, old_cols, cols, |placement| {
                is_blank(placement.line..placement.end())
            });
        }
    }

    /// What is displayed in `lines`, in no particular order. `cell` is the size of a cell in
    /// pixels.
    pub fn pictures(
        &self,
        alternate: bool,
        lines: Range<u64>,
        cell: (u32, u32),
    ) -> impl Iterator<Item = Picture<'_>> {
        let placements = self.placements[usize::from(alternate)].iter();
        placements
            .filter(move |placement| placement.line < lines.end && placement.end() > lines.start)
            .filter_map(move |placement| {
                let mut images = self.images.iter();
                let image = images.find(|image| image.key == placement.image)?;
                Some(placement.picture(image, lines.start, cell))
            })
    }

    /// Whether an image shows several frames in turn.
    pub fn is_animated(&self) -> bool {
        self.images.iter().any(|image| image.film.is_animated())
    }

    /// Goes on with the animations of the images with these keys. Returns whether something
    /// looks different, and when the next frame is due.
    pub fn advance(&mut self, visible: &HashSet<u64>, now: Instant) -> (bool, Option<Instant>) {
        // Many images together may be too much for the computer, even if each alone is not.
        if let Some(rest) = self.resting_until.filter(|rest| now < *rest) {
            return (false, Some(rest));
        }
        let (mut changed, mut next) = (0, None);
        for image in &mut self.images {
            if visible.contains(&image.key) {
                let before = image.shown().key;
                let due = image.film.advance(now);
                if image.shown().key != before {
                    changed += image.shown().pixels.rgba.len();
                }
                next = [next, due].into_iter().flatten().min();
            }
        }
        let rest = now + film::display_time(changed);
        self.resting_until = Some(rest);
        (changed > 0, next.map(|next| next.max(rest)))
    }

    /// What placeholders can show, unless that is nothing.
    pub fn virtuals(&self) -> Option<Virtuals<'_>> {
        if self.virtuals.is_empty() {
            return None;
        }
        let images = self.images.iter().map(|image| (image.key, image));
        let images: HashMap<u64, &Image> = images.collect();
        let mut placements = HashMap::new();
        for placement in &self.virtuals {
            if let Some(image) = images.get(&placement.image) {
                // Zero stands for any, here the newest one.
                for name in [0, placement.id()] {
                    placements.insert((image.id, name), (*image, placement));
                }
            }
        }
        Some(Virtuals(placements))
    }

    #[cfg(test)]
    pub fn placement_count(&self) -> usize {
        self.placements.iter().map(Vec::len).sum()
    }

    /// Size of the unfinished upload.
    #[cfg(test)]
    fn pending_bytes(&self) -> usize {
        self.upload.as_ref().map_or(0, |upload| upload.data.len())
    }
}

/// Images and the virtual placements that placeholders can refer to, by id and placement id.
pub struct Virtuals<'a>(HashMap<(u32, u32), (&'a Image, &'a Placement)>);

impl<'a> Virtuals<'a> {
    /// What the placeholders in row `row` of the view show.
    pub fn show(
        &self,
        row: usize,
        tiles: impl Iterator<Item = Tile>,
        cell: (u32, u32),
    ) -> Vec<Picture<'a>> {
        // Neighbours that belong together are one picture.
        let mut runs: Vec<(Tile, u32)> = Vec::new();
        for tile in tiles {
            if let Some((first, count)) = runs.last_mut()
                && tile.at == first.at + *count as usize
                && tile.col == first.col.saturating_add(*count)
                && (tile.image, tile.placement, tile.row)
                    == (first.image, first.placement, first.row)
            {
                *count += 1;
            } else {
                runs.push((tile, 1));
            }
        }
        let show = |(tile, count): (Tile, u32)| {
            let (image, placement) = *self.0.get(&(tile.image, tile.placement))?;
            let cols = tile.col..tile.col.saturating_add(count).min(placement.cols);
            if tile.row >= placement.rows || cols.is_empty() {
                return None;
            }
            Some(placement.tiles(image, (row, tile.at), tile.row, cols, cell))
        };
        runs.into_iter().filter_map(show).collect()
    }
}

#[cfg(test)]
mod tests;
