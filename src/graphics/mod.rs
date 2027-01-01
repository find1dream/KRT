//! Images sent with the kitty graphics protocol.
//!
//! Programs are not trusted: sizes are checked before anything is allocated, and all images
//! together stay within a limit.

mod control;
mod decode;
mod placement;

use std::collections::HashSet;
use std::ops::Range;
use std::time::Instant;

pub use placement::{Canvas, Picture};

use control::{Control, Malformed};
use decode::Encoding;
use placement::{Placement, Request};

use crate::base64;

/// Images kept at the same time.
const MAX_IMAGES: usize = 1024;
/// Placements on one screen.
const MAX_PLACEMENTS: usize = 1024;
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
    /// On the primary and the alternate screen, oldest first.
    placements: [Vec<Placement>; 2],
    upload: Option<Upload>,
    /// The last id that was chosen for a program.
    last_id: u32,
    /// The key of the last image.
    last_key: u64,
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
    key: u64,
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
    placement: u32,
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
    /// Displays the image once it is complete.
    request: Option<Request>,
    /// What is wrong is reported at the end, when all chunks were skipped.
    encoding: Result<Encoding, Failure>,
    data: Vec<u8>,
}

impl Upload {
    fn new(
        control: &Control<'_>,
        recipient: Recipient,
        query: bool,
        request: Option<Request>,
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
            let supported = request.map_or(Ok(()), |request| request.check());
            supported.and_then(|()| Encoding::new(format, width, height, compression))
        };
        Ok(Self {
            recipient,
            query,
            request,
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
        let more = control.number(b'm')? != 0;

        let continues = control.only_has(b"maqiI") && matches!(action, None | Some(b'f'));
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
            quiet,
        };
        Ok(match action.unwrap_or(b't') {
            action @ (b't' | b'T' | b'q') => {
                let request = match action {
                    b'T' => Some(Request::parse(&control)?),
                    _ => None,
                };
                recipient.placement = request.map_or(0, |request| request.id);
                let mut upload = Upload::new(&control, recipient, action == b'q', request)?;
                upload.add(payload);
                self.proceed(upload, more, canvas, now)
            }
            b'p' => {
                let request = Request::parse(&control)?;
                recipient.placement = request.id;
                let image = self.find(recipient.id, recipient.number);
                let result = image
                    .ok_or(Failure {
                        code: "ENOENT",
                        message: "no such image",
                    })
                    .and_then(|index| {
                        recipient.id = self.images[index].id;
                        self.place(index, request, canvas)
                    });
                Outcome {
                    reply: recipient.reply(result.map(|_| ())),
                    covered: result.unwrap_or_default(),
                }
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

    /// Waits for more data or finishes an upload.
    fn proceed(&mut self, upload: Upload, more: bool, canvas: &Canvas, now: Instant) -> Outcome {
        if more {
            self.upload = Some(upload);
            return Outcome::default();
        }
        let Upload {
            mut recipient,
            query,
            request,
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
        let result = result.and_then(|pixels| {
            if query {
                return Ok(None);
            }
            if recipient.number != 0 {
                recipient.id = self.free_id();
            }
            self.last_key += 1;
            self.insert(Image {
                key: self.last_key,
                id: recipient.id,
                number: recipient.number,
                pixels,
            });
            match request {
                Some(request) => {
                    let result = self.place(self.images.len() - 1, request, canvas);
                    self.sweep();
                    result
                }
                None => Ok(None),
            }
        });
        Outcome {
            reply: recipient.reply(result.map(|_| ())),
            covered: result.unwrap_or_default(),
        }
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
        }
        let placement = Placement::new(image.key, &image.pixels, request, canvas)?;
        if request.id != 0 {
            let key = image.key;
            self.placements[usize::from(canvas.alternate)]
                .retain(|old| old.image != key || old.id() != request.id);
        }
        let covered = (placement.cols, placement.rows);
        let placements = &mut self.placements[usize::from(canvas.alternate)];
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
            b'i' | b'n' => {
                images.contains(&placement.image) && (name == 0 || placement.id() == name)
            }
            b'r' => images.contains(&placement.image),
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
            .retain(|image| image.id != 0 || image.number != 0 || used.contains(&image.key));
    }

    /// Keys of the images that are displayed somewhere.
    fn used(&self) -> HashSet<u64> {
        let placements = self.placements.iter().flatten();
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

    /// Adds an image and replaces one with the same id. If there are too many, removes old
    /// ones, first those that are not displayed.
    fn insert(&mut self, image: Image) {
        if image.id != 0
            && let Some(old) = self.find(image.id, 0)
        {
            let old = self.images.remove(old);
            self.forget(&HashSet::from([old.key]));
        }
        self.images.push(image);
        let sizes = self.images.iter().map(|image| image.pixels.rgba.len());
        let (mut count, mut total) = (self.images.len(), sizes.sum::<usize>());
        if count <= MAX_IMAGES && total <= MAX_TOTAL {
            return;
        }
        let used = self.used();
        let (shown, hidden): (Vec<_>, Vec<_>) = self.images[..count - 1]
            .iter()
            .partition(|image| used.contains(&image.key));
        let mut removed = HashSet::new();
        for image in hidden.into_iter().chain(shown) {
            if count <= MAX_IMAGES && total <= MAX_TOTAL {
                break;
            }
            count -= 1;
            total -= image.pixels.rgba.len();
            removed.insert(image.key);
        }
        self.images.retain(|image| !removed.contains(&image.key));
        self.forget(&removed);
    }

    /// Removes the placements of images that are gone.
    fn forget(&mut self, images: &HashSet<u64>) {
        for placements in &mut self.placements {
            placements.retain(|placement| !images.contains(&placement.image));
        }
    }

    /// Removes everything when the terminal is reset, but not what was learned about the
    /// program: it could reset the terminal after every command.
    pub fn clear(&mut self) {
        self.images.clear();
        self.placements = Default::default();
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

    /// What is displayed in `lines`, in no particular order.
    pub fn pictures(
        &self,
        alternate: bool,
        lines: Range<u64>,
    ) -> impl Iterator<Item = Picture<'_>> {
        let placements = self.placements[usize::from(alternate)].iter();
        placements
            .filter(move |placement| placement.line < lines.end && placement.end() > lines.start)
            .filter_map(move |placement| {
                let image = self
                    .images
                    .iter()
                    .find(|image| image.key == placement.image)?;
                let first = placement.line as i64 - lines.start as i64;
                Some(Picture {
                    image,
                    row: first as isize - placement.kept.start as isize,
                    col: placement.left(),
                    cols: placement.cols,
                    rows: placement.rows,
                    kept: placement.kept.clone(),
                    z: placement.z(),
                })
            })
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

#[cfg(test)]
mod tests;
