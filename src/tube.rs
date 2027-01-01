//! The picture opens when the tube is switched on and collapses when it is switched off.

use std::time::{Duration, Instant};

const OPENING: Duration = Duration::from_millis(400);
const CLOSING: Duration = Duration::from_millis(260);
/// Height of the bright line that is left of a collapsed picture, as a part of the window.
const LINE: f32 = 0.006;

/// How much of the glass the picture covers, from its middle, and how bright it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beam {
    pub width: f32,
    pub height: f32,
    pub brightness: f32,
}

impl Beam {
    /// The whole picture as usual.
    pub const FULL: Self = Self {
        width: 1.0,
        height: 1.0,
        brightness: 1.0,
    };
}

#[derive(Debug)]
enum State {
    Opening(Instant),
    On,
    Closing(Instant),
}

#[derive(Debug)]
pub struct Tube(State);

impl Tube {
    pub fn on() -> Self {
        Self(State::On)
    }

    pub fn open(now: Instant) -> Self {
        Self(State::Opening(now))
    }

    pub fn close(&mut self, now: Instant) {
        if !self.is_closing() {
            self.0 = State::Closing(now);
        }
    }

    pub fn is_closing(&self) -> bool {
        matches!(self.0, State::Closing(_))
    }

    /// When the movement is over, if there is one.
    pub fn until(&self) -> Option<Instant> {
        match self.0 {
            State::Opening(since) => Some(since + OPENING),
            State::On => None,
            State::Closing(since) => Some(since + CLOSING),
        }
    }

    /// Nothing is left to see.
    pub fn is_off(&self, now: Instant) -> bool {
        self.is_closing() && self.until().is_some_and(|until| now >= until)
    }

    /// The picture to draw now. Opening ends with the first full one.
    pub fn beam(&mut self, now: Instant) -> Beam {
        let passed = |since: Instant, total: Duration| {
            let passed = now.saturating_duration_since(since);
            (passed.as_secs_f32() / total.as_secs_f32()).min(1.0)
        };
        match self.0 {
            State::On => Beam::FULL,
            State::Opening(since) => {
                let time = passed(since, OPENING);
                if time >= 1.0 {
                    self.0 = State::On;
                    return Beam::FULL;
                }
                let left = (1.0 - time).powi(3);
                Beam {
                    width: (0.2 + 4.0 * time).min(1.0),
                    height: (1.0 - left).max(LINE),
                    brightness: 1.0 + left,
                }
            }
            State::Closing(since) => {
                // First to a line, then to a dot.
                let time = passed(since, CLOSING) / 0.6;
                let (down, aside) = (time.min(1.0), ((time - 1.0) * 1.5).clamp(0.0, 1.0));
                Beam {
                    width: (1.0 - aside).powi(2),
                    height: (1.0 - down).powi(2).max(LINE),
                    brightness: 1.0 + down - aside,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn is_close(beam: Beam, width: f32, height: f32, brightness: f32) -> bool {
        let wanted = [width, height, brightness];
        let pairs = [beam.width, beam.height, beam.brightness]
            .into_iter()
            .zip(wanted);
        pairs
            .into_iter()
            .all(|(is, wanted)| (is - wanted).abs() < 0.001)
    }

    #[test]
    fn the_shape_at_certain_times() {
        let start = Instant::now();
        let mut tube = Tube::open(start);
        assert_eq!(tube.until(), Some(start + ms(400)));
        assert!(is_close(tube.beam(start), 0.2, LINE, 2.0));
        assert!(is_close(tube.beam(start + ms(40)), 0.6, 0.271, 1.729));
        assert!(is_close(tube.beam(start + ms(200)), 1.0, 0.875, 1.125));
        tube.close(start);
        assert_eq!(tube.until(), Some(start + ms(260)));
        assert!(is_close(tube.beam(start), 1.0, 1.0, 1.0));
        // Half of the way to a line, then half of the way to a dot.
        assert!(is_close(tube.beam(start + ms(78)), 1.0, 0.25, 1.5));
        assert!(is_close(tube.beam(start + ms(208)), 0.25, LINE, 1.5));
        assert!(is_close(tube.beam(start + ms(260)), 0.0, LINE, 1.0));
    }

    #[test]
    fn the_picture_grows_and_then_stays() {
        let start = Instant::now();
        let mut tube = Tube::open(start);
        let mut height = 0.0;
        for time in (0..400).step_by(20) {
            assert!(tube.until().is_some());
            let beam = tube.beam(start + ms(time));
            assert!(beam.height > height && beam.height <= 1.0);
            assert!(beam.width > 0.0 && beam.width <= 1.0);
            height = beam.height;
        }
        assert_eq!(tube.beam(start + OPENING), Beam::FULL);
        assert_eq!(tube.until(), None);
        assert!(!tube.is_off(start + ms(10_000)));
    }

    #[test]
    fn closing_ends_without_a_picture() {
        let start = Instant::now();
        // Also while it still opens.
        let mut tube = Tube::open(start);
        tube.close(start);
        // Once more changes nothing.
        tube.close(start + ms(100));
        let mut last = Beam::FULL;
        for time in (0..=260).step_by(20) {
            let beam = tube.beam(start + ms(time));
            assert!(beam.height <= last.height && beam.width <= last.width);
            last = beam;
        }
        assert!(last.width < 1e-6);
        assert!(!tube.is_off(start + CLOSING - ms(1)));
        assert!(tube.is_off(start + CLOSING));
    }
}
