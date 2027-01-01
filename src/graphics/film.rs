//! The frames of an image, and which of them is shown when.

use std::time::{Duration, Instant};

use super::{Failure, Pixels, new_key};

/// Time a frame is shown for if the program does not say.
const DEFAULT_GAP: u32 = 40;
/// Frames are only skipped to keep up if they are late by less than this. Otherwise nobody
/// was watching, or the next frame had yet to arrive.
const MAX_LATE: Duration = Duration::from_millis(100);
/// Memory of a frame besides its pixels, so that tiny ones are not free.
const OVERHEAD: usize = 128;
/// Frames of one image.
const MAX_FRAMES: usize = 4096;
/// Showing a megabyte of pixels takes at least this long, so that large frames without a
/// pause do not keep the computer busy. 1920x1080 is still possible 60 times per second.
const TIME_PER_MB: Duration = Duration::from_millis(2);

/// See [`TIME_PER_MB`].
pub fn display_time(bytes: usize) -> Duration {
    // Whole microseconds: a few pixels take no time.
    Duration::from_micros((TIME_PER_MB.as_micros() as u64 * bytes as u64) >> 20)
}

const NO_FRAME: Failure = Failure {
    code: "ENOENT",
    message: "no such frame",
};
const OUTSIDE: Failure = Failure::invalid("the rectangle is not inside the image");

/// A picture that is shown for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Changes with the pixels. Never used twice, not even by another terminal.
    pub key: u64,
    pub pixels: Pixels,
    /// Milliseconds until the next frame. Without any, it is skipped.
    gap: u32,
}

impl Frame {
    fn new(pixels: Pixels, gap: u32) -> Self {
        Self {
            key: new_key(),
            pixels,
            gap,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Playback {
    Stopped,
    /// Waits at the end for more frames.
    Loading,
    Running,
}

/// How new pixels are combined with those that are already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Blend {
    Over,
    Replace,
}

/// Data for a frame, next to the pixels themselves.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drawing {
    /// Number of the frame to change. If there is none with it, the frame is new.
    pub frame: u32,
    /// Number of the frame that a new one starts from, or zero.
    pub base: u32,
    /// Where a new frame is not covered by anything else.
    pub background: [u8; 4],
    pub at: (u32, u32),
    /// As sent by the program: negative for none, zero if it is not given.
    pub gap: i32,
    pub blend: Blend,
}

/// A rectangle to copy from one frame to another.
#[derive(Debug, Clone, Copy)]
pub(super) struct Patch {
    pub from: u32,
    pub to: u32,
    pub source: (u32, u32),
    pub target: (u32, u32),
    /// Zero for all of the image.
    pub size: (u32, u32),
    pub blend: Blend,
}

/// Changes to how an animation is played. Zero leaves things as they are.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Controls {
    pub state: u32,
    pub loops: u32,
    /// The frame to show.
    pub show: u32,
    /// The frame that gets another gap.
    pub frame: u32,
    pub gap: i32,
}

/// One or more frames of the same size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Film {
    root: Frame,
    /// What follows the root frame.
    more: Vec<Frame>,
    /// Index of the frame that is shown, where zero is the root frame.
    shown: usize,
    playback: Playback,
    /// How often the animation is played, zero for ever.
    loops: u32,
    /// How often the end was reached.
    finished: u32,
    /// When the current frame was shown first.
    since: Option<Instant>,
    /// Sum of all gaps.
    duration: u64,
}

impl Film {
    pub fn new(pixels: Pixels) -> Self {
        Self {
            root: Frame::new(pixels, 0),
            more: Vec::new(),
            shown: 0,
            playback: Playback::Stopped,
            loops: 0,
            finished: 0,
            since: None,
            duration: 0,
        }
    }

    pub fn shown(&self) -> &Frame {
        match self.shown.checked_sub(1) {
            Some(index) => self.more.get(index).unwrap_or(&self.root),
            None => &self.root,
        }
    }

    pub fn is_animated(&self) -> bool {
        !self.more.is_empty() && self.playback != Playback::Stopped && self.duration > 0
    }

    /// Size of the pixels of each frame.
    pub fn pixel_bytes(&self) -> usize {
        self.root.pixels.rgba.len()
    }

    /// Memory of the frames after the first one.
    pub fn extra_bytes(&self) -> usize {
        self.frame_bytes() * self.more.len()
    }

    pub fn is_full(&self) -> bool {
        self.more.len() + 1 >= MAX_FRAMES
    }

    /// Time the current frame is shown for.
    fn gap(&self) -> Duration {
        let frame = self.shown();
        Duration::from_millis(frame.gap.into()).max(display_time(frame.pixels.rgba.len()))
    }

    /// Memory of each frame after the first one.
    pub fn frame_bytes(&self) -> usize {
        self.pixel_bytes() + OVERHEAD
    }

    /// Index of the frame with a number, which start at one.
    fn index(&self, number: u32) -> Option<usize> {
        let index = (number as usize).checked_sub(1)?;
        (index <= self.more.len()).then_some(index)
    }

    /// Whether a drawing for this number makes a new frame.
    pub fn adds(&self, number: u32) -> bool {
        self.index(number).is_none()
    }

    fn frame(&self, number: u32) -> Option<&Frame> {
        match self.index(number)? {
            0 => Some(&self.root),
            index => self.more.get(index - 1),
        }
    }

    fn frame_mut(&mut self, number: u32) -> Option<&mut Frame> {
        match self.index(number)? {
            0 => Some(&mut self.root),
            index => self.more.get_mut(index - 1),
        }
    }

    /// Whether the frame with this number is the visible one.
    pub fn shows(&self, number: u32) -> bool {
        self.frame(number)
            .is_some_and(|frame| frame.key == self.shown().key)
    }

    /// Adds or changes a frame. Returns its number.
    pub fn draw(&mut self, pixels: Pixels, drawing: &Drawing) -> Result<u32, Failure> {
        let (width, height) = (self.root.pixels.width, self.root.pixels.height);
        if pixels.width > width || pixels.height > height {
            return Err(Failure::invalid("the frame is larger than the image"));
        }
        // What hangs over the edge is cut off.
        let size = (
            pixels.width.min(width.saturating_sub(drawing.at.0)),
            pixels.height.min(height.saturating_sub(drawing.at.1)),
        );
        let base = match drawing.base {
            0 => None,
            number => Some(self.frame(number).ok_or(NO_FRAME)?),
        };
        let covers_all = size == (width, height);
        let plain = drawing.blend == Blend::Replace || pixels.opaque;
        if self.adds(drawing.frame) {
            let pixels = if covers_all && plain {
                pixels
            } else {
                let count = width as usize * height as usize;
                let mut canvas = base.map_or_else(
                    || Pixels::new(width, height, drawing.background.repeat(count)),
                    |frame| frame.pixels.clone(),
                );
                blit(&pixels, &mut canvas, drawing.at, size, drawing.blend);
                canvas
            };
            let gap = match drawing.gap {
                0 => DEFAULT_GAP,
                gap => gap.max(0).unsigned_abs(),
            };
            self.more.push(Frame::new(pixels, gap));
            self.duration += u64::from(gap);
            return Ok(self.more.len() as u32 + 1);
        }
        if let Some(frame) = self.frame_mut(drawing.frame) {
            blit(&pixels, &mut frame.pixels, drawing.at, size, drawing.blend);
            frame.key = new_key();
            self.set_gap(drawing.frame, drawing.gap);
        }
        Ok(drawing.frame)
    }

    /// Copies a part of a frame to another one.
    pub fn compose(&mut self, patch: &Patch) -> Result<(), Failure> {
        let (width, height) = (self.root.pixels.width, self.root.pixels.height);
        let whole = |size: u32, all: u32| if size == 0 { all } else { size };
        let (w, h) = (whole(patch.size.0, width), whole(patch.size.1, height));
        let fits = |(x, y): (u32, u32)| {
            x.checked_add(w).is_some_and(|right| right <= width)
                && y.checked_add(h).is_some_and(|bottom| bottom <= height)
        };
        let source = self.frame(patch.from).ok_or(NO_FRAME)?;
        self.frame(patch.to).ok_or(NO_FRAME)?;
        if !fits(patch.source) || !fits(patch.target) {
            return Err(OUTSIDE);
        }
        let (from, to) = (patch.source, patch.target);
        let overlaps = from.0.abs_diff(to.0) < w && from.1.abs_diff(to.1) < h;
        if patch.from == patch.to && overlaps {
            return Err(Failure::invalid("the rectangles overlap"));
        }
        let piece = source.pixels.part(from, (w, h));
        let target = self.frame_mut(patch.to).ok_or(NO_FRAME)?;
        blit(&piece, &mut target.pixels, to, (w, h), patch.blend);
        target.key = new_key();
        Ok(())
    }

    pub fn control(&mut self, controls: &Controls) {
        self.set_gap(controls.frame, controls.gap);
        if let Some(index) = self.index(controls.show) {
            self.shown = index;
            self.since = None;
        }
        let playback = match controls.state {
            1 => Some(Playback::Stopped),
            2 => Some(Playback::Loading),
            3 => Some(Playback::Running),
            _ => None,
        };
        if let Some(playback) = playback {
            if self.playback == Playback::Stopped {
                self.since = None;
            }
            self.playback = playback;
            self.finished = 0;
        }
        if controls.loops > 0 {
            self.loops = controls.loops - 1;
        }
    }

    fn set_gap(&mut self, number: u32, gap: i32) {
        if gap == 0 {
            return;
        }
        if let Some(frame) = self.frame_mut(number) {
            let old = std::mem::replace(&mut frame.gap, gap.max(0).unsigned_abs());
            let new = frame.gap;
            self.duration = self.duration - u64::from(old) + u64::from(new);
        }
    }

    /// Removes a frame, the last one if the number is too large, but not the only one.
    pub fn remove(&mut self, number: u32) {
        if self.more.is_empty() {
            return;
        }
        let index = (number.max(1) as usize - 1).min(self.more.len());
        let removed = self.more.remove(index.saturating_sub(1));
        let removed = if index == 0 {
            std::mem::replace(&mut self.root, removed)
        } else {
            removed
        };
        self.duration -= u64::from(removed.gap);
        if self.shown > index || self.shown > self.more.len() {
            self.shown -= 1;
        }
    }

    /// Goes on to the frame for this time. Returns when the next one is due.
    pub fn advance(&mut self, now: Instant) -> Option<Instant> {
        if !self.is_animated() {
            return None;
        }
        let mut due = *self.since.get_or_insert(now) + self.gap();
        if now.saturating_duration_since(due) > MAX_LATE {
            due = now;
        }
        // At most once through all frames.
        for _ in 0..=self.more.len() {
            if now < due {
                break;
            }
            if self.shown < self.more.len() {
                self.shown += 1;
            } else if self.playback == Playback::Loading {
                return None;
            } else {
                self.finished = self.finished.saturating_add(1);
                if self.loops > 0 && self.finished >= self.loops {
                    self.playback = Playback::Stopped;
                    return None;
                }
                self.shown = 0;
            }
            if self.shown().gap > 0 {
                self.since = Some(due);
                due += self.gap();
            }
        }
        // Gaps too short to keep up with.
        Some(due.max(now))
    }
}

/// Copies the top left part of `source` to `at` in `target`. Both must be large enough.
fn blit(source: &Pixels, target: &mut Pixels, at: (u32, u32), size: (u32, u32), blend: Blend) {
    if size.0 == 0 || size.1 == 0 {
        return;
    }
    let bytes = size.0 as usize * 4;
    for row in 0..size.1 {
        let over = &source.rgba[source.offset(0, row)..][..bytes];
        let start = target.offset(at.0, at.1 + row);
        let under = &mut target.rgba[start..][..bytes];
        if blend == Blend::Replace || source.opaque {
            under.copy_from_slice(over);
        } else {
            let (over, _) = over.as_chunks::<4>();
            let (under, _) = under.as_chunks_mut::<4>();
            for (over, under) in over.iter().zip(under) {
                *under = mix(*over, *under);
            }
        }
    }
    if !(source.opaque && target.opaque) {
        target.opaque = is_opaque(&target.rgba);
    }
}

pub(super) fn is_opaque(rgba: &[u8]) -> bool {
    let (pixels, _) = rgba.as_chunks::<4>();
    pixels.iter().all(|pixel| pixel[3] == 255)
}

/// Lays a pixel over another one. Neither is premultiplied.
fn mix(over: [u8; 4], under: [u8; 4]) -> [u8; 4] {
    let [front, back] = [over[3], under[3]].map(u32::from);
    // Both weights and their sum are 255 times as large as an alpha value.
    let (front, back) = (front * 255, back * (255 - front));
    let total = front + back;
    if total == 0 {
        return [0; 4];
    }
    let mut out = [0; 4];
    for (out, (over, under)) in out.iter_mut().zip(over.iter().zip(under)) {
        *out = ((u32::from(*over) * front + u32::from(under) * back + total / 2) / total) as u8;
    }
    out[3] = ((total + 127) / 255) as u8;
    out
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const CLEAR: [u8; 4] = [0; 4];

    fn pixels(width: u32, colors: &[[u8; 4]]) -> Pixels {
        Pixels::new(width, colors.len() as u32 / width, colors.concat())
    }

    const PLAIN: Drawing = Drawing {
        frame: 0,
        base: 0,
        background: CLEAR,
        at: (0, 0),
        gap: 0,
        blend: Blend::Over,
    };

    /// One pixel per frame, with these gaps.
    fn film(gaps: &[i32]) -> Film {
        let mut film = Film::new(pixels(1, &[RED]));
        film.set_gap(1, gaps[0]);
        for gap in &gaps[1..] {
            let drawing = Drawing { gap: *gap, ..PLAIN };
            film.draw(pixels(1, &[BLUE]), &drawing).unwrap();
        }
        film
    }

    fn run(film: &mut Film, state: u32, loops: u32) {
        film.control(&Controls {
            state,
            loops,
            ..Controls::default()
        });
    }

    fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    #[test]
    fn frames_follow_their_gaps() {
        let mut film = film(&[10, 20, 0]);
        let start = Instant::now();
        assert_eq!(film.advance(start), None, "not started");
        run(&mut film, 3, 0);
        assert_eq!(film.advance(start), Some(start + ms(10)));
        assert_eq!(film.shown, 0);
        assert_eq!(film.advance(start + ms(9)), Some(start + ms(10)));
        assert_eq!(film.shown, 0);
        assert_eq!(film.advance(start + ms(12)), Some(start + ms(30)));
        assert_eq!(film.shown, 1);
        // The default is 40.
        assert_eq!(film.advance(start + ms(30)), Some(start + ms(70)));
        assert_eq!(film.shown, 2);
        assert_eq!(film.advance(start + ms(70)), Some(start + ms(80)));
        assert_eq!(film.shown, 0);
        run(&mut film, 1, 0);
        assert_eq!(film.advance(start + ms(90)), None);
    }

    #[test]
    fn late_frames_are_skipped_but_not_after_a_break() {
        let mut film = film(&[10, 10, 10, 10]);
        let start = Instant::now();
        run(&mut film, 3, 0);
        film.advance(start);
        assert_eq!(film.advance(start + ms(35)), Some(start + ms(40)));
        assert_eq!(film.shown, 3);
        let later = start + ms(60_000);
        assert_eq!(film.advance(later), Some(later + ms(10)));
        assert_eq!(film.shown, 0);
    }

    #[test]
    fn frames_without_a_gap_are_skipped() {
        let mut film = film(&[-1, 10, -1, 10]);
        let start = Instant::now();
        run(&mut film, 3, 0);
        assert_eq!(film.advance(start), Some(start + ms(10)));
        assert_eq!(film.shown, 1);
        film.advance(start + ms(10));
        assert_eq!(film.shown, 3);
        film.advance(start + ms(20));
        assert_eq!(film.shown, 1);
        let mut film = self::film(&[-1, -1]);
        run(&mut film, 3, 0);
        assert_eq!(film.advance(start), None, "nothing to wait for");
    }

    #[test]
    fn loops_are_counted() {
        for (loops, plays) in [(2, 1), (4, 3)] {
            let mut film = film(&[10, 10]);
            run(&mut film, 3, loops);
            let start = Instant::now();
            let mut now = start;
            while let Some(next) = film.advance(now) {
                now = next;
            }
            assert_eq!(now, start + ms(20 * plays));
            assert_eq!(film.shown, 1, "the last frame stays");
        }
    }

    #[test]
    fn a_limit_below_what_was_played_already_ends_it() {
        let mut film = film(&[10, 10]);
        run(&mut film, 3, 0);
        let mut now = Instant::now();
        for _ in 0..11 {
            now = film.advance(now).unwrap();
        }
        film.control(&Controls {
            loops: 3,
            ..Controls::default()
        });
        let steps = (0..9).take_while(|_| {
            let next = film.advance(now);
            now = next.unwrap_or(now);
            next.is_some()
        });
        assert!(steps.count() <= 2);
    }

    /// Programs repeat it with each frame that they send.
    #[test]
    fn starting_again_does_not_delay_the_next_frame() {
        let mut film = film(&[10, 10]);
        let start = Instant::now();
        run(&mut film, 3, 0);
        film.advance(start);
        run(&mut film, 3, 0);
        assert_eq!(film.advance(start + ms(5)), Some(start + ms(10)));
        // After a stop the frame gets all of its time.
        run(&mut film, 1, 0);
        run(&mut film, 3, 0);
        assert_eq!(film.advance(start + ms(8)), Some(start + ms(18)));
    }

    #[test]
    fn large_frames_take_their_time() {
        let mut film = Film::new(Pixels::new(4096, 1024, vec![0; 16 << 20]));
        let frame = Pixels::new(4096, 1024, vec![0; 16 << 20]);
        film.draw(frame, &Drawing { gap: 1, ..PLAIN }).unwrap();
        film.control(&Controls {
            frame: 1,
            gap: 1,
            state: 3,
            ..Controls::default()
        });
        let start = Instant::now();
        assert_eq!(film.advance(start), Some(start + ms(32)));
    }

    #[test]
    fn loading_waits_for_more_frames() {
        let mut film = film(&[10, 10]);
        run(&mut film, 2, 0);
        let start = Instant::now();
        film.advance(start);
        film.advance(start + ms(10));
        assert_eq!(film.advance(start + ms(20)), None);
        assert_eq!(film.shown, 1);
        for _ in 0..2 {
            film.draw(pixels(1, &[RED]), &PLAIN).unwrap();
        }
        let later = start + ms(5000);
        assert_eq!(film.advance(later), Some(later + ms(40)));
        assert_eq!(film.shown, 2, "no frame is missed");
    }

    #[test]
    fn a_frame_can_be_chosen() {
        let mut film = film(&[10, 10, 10]);
        let show = |show| Controls {
            show,
            ..Controls::default()
        };
        film.control(&show(3));
        assert_eq!(film.shown, 2);
        assert!(film.shows(3) && !film.shows(1) && !film.shows(4));
        film.control(&show(4));
        assert_eq!(film.shown, 2, "there is no such frame");
        film.control(&show(1));
        assert_eq!(film.shown, 0);
    }

    #[test]
    fn frames_start_from_a_color_or_another_frame() {
        let mut film = Film::new(pixels(2, &[RED, RED]));
        let at = |x| Drawing {
            at: (x, 0),
            ..PLAIN
        };
        let dot = || pixels(1, &[BLUE]);
        assert_eq!(film.draw(dot(), &at(1)), Ok(2));
        assert_eq!(film.more[0].pixels, pixels(2, &[CLEAR, BLUE]));
        let background = RED;
        assert_eq!(
            film.draw(
                dot(),
                &Drawing {
                    background,
                    ..at(0)
                }
            ),
            Ok(3)
        );
        assert_eq!(film.more[1].pixels, pixels(2, &[BLUE, RED]));
        assert_eq!(film.draw(dot(), &Drawing { base: 1, ..at(1) }), Ok(4));
        assert_eq!(film.more[2].pixels, pixels(2, &[RED, BLUE]));
        // Cut off at the edge, or completely outside.
        let wide = pixels(2, &[BLUE, BLUE]);
        assert_eq!(film.draw(wide, &Drawing { base: 1, ..at(1) }), Ok(5));
        assert_eq!(film.more[3].pixels, pixels(2, &[RED, BLUE]));
        assert_eq!(
            film.draw(
                dot(),
                &Drawing {
                    base: 1,
                    ..at(u32::MAX)
                }
            ),
            Ok(6)
        );
        assert_eq!(film.more[4].pixels, pixels(2, &[RED, RED]));

        let failure = film.draw(dot(), &Drawing { base: 9, ..at(0) });
        assert_eq!(failure, Err(NO_FRAME));
        let large = pixels(3, &[RED; 3]);
        assert!(film.draw(large, &PLAIN).is_err());
        assert_eq!(film.more.len(), 5);
    }

    #[test]
    fn a_frame_can_be_smaller_than_the_image_but_not_larger() {
        let mut film = Film::new(pixels(2, &[RED; 4]));
        assert_eq!(film.draw(pixels(1, &[BLUE]), &PLAIN), Ok(2));
        assert!(film.draw(pixels(1, &[BLUE; 3]), &PLAIN).is_err());
        assert!(film.draw(pixels(3, &[BLUE; 3]), &PLAIN).is_err());
    }

    #[test]
    fn a_clear_frame_shows_what_it_starts_from() {
        let mut film = Film::new(pixels(1, &[RED]));
        let drawing = Drawing { base: 1, ..PLAIN };
        film.draw(pixels(1, &[CLEAR]), &drawing).unwrap();
        assert_eq!(film.more[0].pixels, pixels(1, &[RED]));
        let replace = Drawing {
            blend: Blend::Replace,
            ..drawing
        };
        film.draw(pixels(1, &[CLEAR]), &replace).unwrap();
        assert_eq!(film.more[1].pixels, pixels(1, &[CLEAR]));
    }

    #[test]
    fn a_frame_can_be_changed() {
        let mut film = Film::new(pixels(2, &[RED, RED]));
        let key = film.shown().key;
        let drawing = Drawing {
            frame: 1,
            at: (1, 0),
            ..PLAIN
        };
        assert_eq!(film.draw(pixels(1, &[BLUE]), &drawing), Ok(1));
        assert_eq!(film.shown().pixels, pixels(2, &[RED, BLUE]));
        assert_ne!(film.shown().key, key, "the texture is outdated");
        let replace = Drawing {
            blend: Blend::Replace,
            ..drawing
        };
        film.draw(pixels(1, &[CLEAR]), &drawing).unwrap();
        assert_eq!(film.shown().pixels, pixels(2, &[RED, BLUE]), "blended");
        film.draw(pixels(1, &[CLEAR]), &replace).unwrap();
        assert_eq!(film.shown().pixels, pixels(2, &[RED, CLEAR]));
    }

    #[test]
    fn parts_are_copied_between_frames() {
        let mut film = Film::new(pixels(3, &[RED, BLUE, CLEAR]));
        film.draw(pixels(3, &[BLUE; 3]), &PLAIN).unwrap();
        let patch = Patch {
            from: 1,
            to: 2,
            source: (1, 0),
            target: (0, 0),
            size: (2, 0),
            blend: Blend::Replace,
        };
        assert_eq!(film.compose(&patch), Ok(()));
        assert_eq!(film.more[0].pixels, pixels(3, &[BLUE, CLEAR, BLUE]));
        let same = |source, target| Patch {
            from: 2,
            source: (source, 0),
            target: (target, 0),
            size: (1, 1),
            ..patch
        };
        assert_eq!(film.compose(&same(1, 2)), Ok(()));
        assert_eq!(film.more[0].pixels, pixels(3, &[BLUE, CLEAR, CLEAR]));
        assert!(film.compose(&same(1, 1)).is_err(), "they overlap");
        assert_eq!(film.compose(&same(3, 0)), Err(OUTSIDE));
        assert_eq!(film.compose(&same(0, u32::MAX)), Err(OUTSIDE));
        assert_eq!(film.compose(&Patch { from: 3, ..patch }), Err(NO_FRAME));
        assert_eq!(film.compose(&Patch { to: 0, ..patch }), Err(NO_FRAME));
    }

    #[test]
    fn rectangles_can_touch() {
        let mut film = Film::new(pixels(1, &[RED, BLUE]));
        let patch = Patch {
            from: 1,
            to: 1,
            source: (0, 0),
            target: (0, 1),
            size: (1, 1),
            blend: Blend::Replace,
        };
        assert_eq!(film.compose(&patch), Ok(()));
        assert_eq!(film.root.pixels, pixels(1, &[RED, RED]));
    }

    #[test]
    fn removing_frames_keeps_what_is_shown() {
        let keys = |film: &Film| -> Vec<u64> {
            let all = [&film.root].into_iter().chain(&film.more);
            all.map(|frame| frame.key).collect()
        };
        let mut film = film(&[10, 20, 30, 40]);
        let before = keys(&film);
        film.shown = 2;
        film.remove(1);
        assert_eq!(keys(&film), before[1..]);
        assert_eq!(film.shown().key, before[2]);
        film.remove(99);
        assert_eq!(film.shown().key, before[2]);
        film.remove(2);
        assert_eq!(film.shown().key, before[1]);
        assert_eq!(film.duration, 20);
        film.remove(1);
        assert_eq!(keys(&film), before[1..2], "the only one stays");
    }

    #[test]
    fn blending() {
        let white = [255; 4];
        assert_eq!(mix([0, 0, 0, 128], white), [127, 127, 127, 255]);
        assert_eq!(mix([10, 20, 30, 128], CLEAR), [10, 20, 30, 128]);
        assert_eq!(mix(CLEAR, CLEAR), CLEAR);
    }

    proptest! {
        #[test]
        fn blending_has_fixed_points(over: [u8; 4], under: [u8; 4]) {
            let [r, g, b, _] = over;
            prop_assert_eq!(mix([r, g, b, 255], under), [r, g, b, 255]);
            if under[3] > 0 {
                prop_assert_eq!(mix([r, g, b, 0], under), under);
            }
            let alpha = mix(over, under)[3];
            prop_assert!(alpha >= over[3].max(under[3]));
        }

        /// Whatever happens, something exists that can be shown, and the sums are right.
        #[test]
        fn frames_stay_consistent(
            steps in prop::collection::vec((0..4, 0..6u32, -5..30i32, 0..4u32), 0..40)
        ) {
            let mut film = film(&[5]);
            let mut now = Instant::now();
            for (step, number, gap, state) in steps {
                match step {
                    0 => {
                        let drawing = Drawing { frame: number, gap, ..PLAIN };
                        film.draw(pixels(1, &[BLUE]), &drawing).unwrap();
                    }
                    1 => {
                        film.remove(number);
                    }
                    2 => film.control(&Controls {
                        state, loops: number, show: number, frame: number, gap,
                    }),
                    _ => {
                        now += ms(number.into());
                        if let Some(next) = film.advance(now) {
                            prop_assert!(next >= now);
                        }
                    }
                }
                prop_assert!(film.shown <= film.more.len());
                let all = [&film.root].into_iter().chain(&film.more);
                prop_assert_eq!(film.duration, all.map(|f| u64::from(f.gap)).sum::<u64>());
            }
        }
    }
}
