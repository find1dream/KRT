//! Decides when to draw. Nothing is drawn while the picture stays the same.

use std::time::{Duration, Instant};

use crate::config::{Effects, Level};

/// Time between frames of animated effects and of a fading afterglow. More would cost power
/// without looking better.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

/// When the next frame is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// Not before something changes.
    Idle,
    At(Instant),
    Now,
}

/// What happens to the afterglow in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Afterglow {
    /// It fades as it does in this much time.
    Fade(Duration),
    /// It is gone.
    Clear,
}

/// Tracks what the next frame is needed for.
#[derive(Debug)]
pub struct FrameClock {
    /// How long the afterglow stays visible; zero without persistence.
    glow_time: Duration,
    animated: bool,
    limited: bool,
    changed: bool,
    /// When the current afterglow is gone.
    fading_until: Option<Instant>,
    last_frame: Option<Instant>,
}

impl FrameClock {
    pub fn new(effects: &Effects) -> Self {
        Self {
            glow_time: glow_time(effects.persistence),
            animated: effects.noise.is_on() || effects.flicker.is_on(),
            limited: false,
            changed: true,
            fading_until: None,
            last_frame: None,
        }
    }

    /// Limits the frames after changes as well.
    pub fn limited(self, limited: bool) -> Self {
        Self { limited, ..self }
    }

    /// The picture is different from the last frame.
    pub fn changed(&mut self) {
        self.changed = true;
    }

    /// Starts a frame.
    pub fn begin(&mut self, now: Instant) -> Afterglow {
        let previous = self.last_frame.replace(now).unwrap_or(now);
        // Without a fade in progress the old picture was lit until now.
        let elapsed = match self.fading_until {
            Some(_) => now.saturating_duration_since(previous),
            None => Duration::ZERO,
        };
        if std::mem::take(&mut self.changed) && !self.glow_time.is_zero() {
            self.fading_until = Some(now + self.glow_time);
        }
        match self.fading_until {
            Some(until) if now < until => Afterglow::Fade(elapsed),
            _ => {
                self.fading_until = None;
                Afterglow::Clear
            }
        }
    }

    /// When to look again, if a picture that moves needs another frame at `next`. Nothing if a
    /// frame is needed now or nothing happens.
    pub fn next_look(&self, next: Option<Instant>) -> Option<Instant> {
        match self.wake() {
            Wake::Idle => next,
            // What changes until then is in that frame as well.
            Wake::At(at) if self.changed => Some(at),
            Wake::At(at) => Some(next.map_or(at, |next| next.min(at))),
            Wake::Now => None,
        }
    }

    pub fn wake(&self) -> Wake {
        let Some(last) = self.last_frame else {
            return Wake::Now;
        };
        if self.changed && !self.limited {
            Wake::Now
        } else if self.changed || self.fading_until.is_some() || self.animated {
            Wake::At(last + FRAME_INTERVAL)
        } else {
            Wake::Idle
        }
    }
}

/// Time after which nothing is left of the afterglow: less than one step of brightness.
pub fn glow_time(persistence: Level) -> Duration {
    6 * fade_time(persistence)
}

/// Time in which the afterglow fades to about a third.
pub fn fade_time(persistence: Level) -> Duration {
    Duration::from_secs_f32(0.2 * persistence.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(persistence: f32, noise: f32) -> FrameClock {
        let level = |value| Level::try_from(value).unwrap();
        FrameClock::new(&Effects {
            persistence: level(persistence),
            noise: level(noise),
            ..Effects::NONE
        })
    }

    const FRAME: Duration = Duration::from_millis(16);

    #[test]
    fn nothing_else_matters_once_a_frame_is_due() {
        let mut clock = self::clock(0.0, 0.0).limited(true);
        let now = Instant::now();
        clock.begin(now);
        let (soon, due) = (now + Duration::from_millis(1), now + FRAME_INTERVAL);
        assert_eq!(clock.next_look(None), None);
        assert_eq!(clock.next_look(Some(soon)), Some(soon));
        clock.changed();
        assert_eq!(clock.next_look(Some(soon)), Some(due));

        let mut clock = self::clock(0.3, 0.0);
        clock.begin(due);
        // It fades, but another picture may come first.
        assert_eq!(clock.next_look(Some(due)), Some(due));
        assert_eq!(clock.next_look(None), Some(due + FRAME_INTERVAL));
    }

    #[test]
    fn the_first_frame_is_always_needed() {
        let mut clock = clock(0.0, 0.0);
        assert_eq!(clock.wake(), Wake::Now);
        clock.begin(Instant::now());
        assert_eq!(clock.wake(), Wake::Idle);
    }

    #[test]
    fn a_change_needs_exactly_one_frame_without_persistence() {
        let mut clock = clock(0.0, 0.0);
        let now = Instant::now();
        clock.begin(now);
        clock.changed();
        clock.changed();
        assert_eq!(clock.wake(), Wake::Now);
        assert_eq!(clock.begin(now + FRAME), Afterglow::Clear);
        assert_eq!(clock.wake(), Wake::Idle);
    }

    /// Draws until nothing more is due and returns what happened to the afterglow.
    fn rest(clock: &mut FrameClock, now: &mut Instant) -> Vec<Afterglow> {
        let mut frames = Vec::new();
        loop {
            match clock.wake() {
                Wake::Idle => return frames,
                Wake::At(at) => *now = (*now).max(at),
                Wake::Now => *now += FRAME,
            }
            frames.push(clock.begin(*now));
            assert!(frames.len() < 200, "the afterglow never ends");
        }
    }

    #[test]
    fn afterglow_fades_then_clears_then_rests() {
        let mut clock = clock(1.0, 0.0);
        let mut now = Instant::now();
        clock.begin(now);
        let mut frames = rest(&mut clock, &mut now);
        assert_eq!(frames.pop(), Some(Afterglow::Clear));
        assert!(frames.len() > 10);
        // The eye does not need more than about 30 steps per second.
        assert!(
            frames
                .iter()
                .all(|frame| *frame == Afterglow::Fade(FRAME_INTERVAL))
        );
    }

    #[test]
    fn old_text_glows_from_the_moment_it_changes() {
        let mut clock = clock(1.0, 0.0);
        let mut now = Instant::now();
        clock.begin(now);
        rest(&mut clock, &mut now);
        // Much later: the old picture was lit all that time, so it has not faded yet.
        clock.changed();
        now += Duration::from_secs(60);
        assert_eq!(clock.begin(now), Afterglow::Fade(Duration::ZERO));
        assert_eq!(clock.wake(), Wake::At(now + FRAME_INTERVAL));
    }

    #[test]
    fn changes_do_not_wait_for_the_fade() {
        let mut clock = clock(1.0, 0.0);
        let now = Instant::now();
        clock.begin(now);
        clock.changed();
        assert_eq!(clock.wake(), Wake::Now);
    }

    #[test]
    fn limited_frames_keep_their_distance() {
        let mut clock = clock(0.0, 0.0).limited(true);
        assert_eq!(clock.wake(), Wake::Now, "the first frame does not wait");
        let now = Instant::now();
        clock.begin(now);
        assert_eq!(clock.wake(), Wake::Idle);
        clock.changed();
        // In the past after a pause, so a key press still shows at once.
        assert_eq!(clock.wake(), Wake::At(now + FRAME_INTERVAL));
    }

    #[test]
    fn animation_keeps_a_steady_slow_pace() {
        let mut clock = clock(0.0, 0.5);
        let now = Instant::now();
        clock.begin(now);
        assert_eq!(clock.wake(), Wake::At(now + FRAME_INTERVAL));
        clock.changed();
        assert_eq!(clock.wake(), Wake::Now);
    }
}
