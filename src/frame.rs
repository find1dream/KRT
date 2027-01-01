//! Decides when to draw. Nothing is drawn while the picture stays the same.

use std::time::{Duration, Instant};

use crate::config::{Effects, Level};

/// Time between frames of animated effects.
const ANIMATION_INTERVAL: Duration = Duration::from_millis(33);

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
    changed: bool,
    /// When the current afterglow is gone.
    fading_until: Option<Instant>,
    last_frame: Option<Instant>,
}

impl FrameClock {
    pub fn new(effects: &Effects) -> Self {
        Self {
            // After six times the fade time less than one brightness step is left.
            glow_time: 6 * fade_time(effects.persistence),
            animated: effects.noise.is_on() || effects.flicker.is_on(),
            changed: true,
            fading_until: None,
            last_frame: None,
        }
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

    pub fn wake(&self) -> Wake {
        match self.last_frame {
            Some(last) if !self.changed && self.fading_until.is_none() => {
                if self.animated {
                    Wake::At(last + ANIMATION_INTERVAL)
                } else {
                    Wake::Idle
                }
            }
            _ => Wake::Now,
        }
    }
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

    #[test]
    fn afterglow_fades_then_clears_then_rests() {
        let mut clock = clock(1.0, 0.0);
        let mut now = Instant::now();
        clock.begin(now);
        let mut frames = 0;
        while clock.wake() == Wake::Now {
            now += FRAME;
            let afterglow = clock.begin(now);
            frames += 1;
            assert!(frames < 200, "the afterglow never ends");
            let last = clock.wake() == Wake::Idle;
            let expected = if last {
                Afterglow::Clear
            } else {
                Afterglow::Fade(FRAME)
            };
            assert_eq!(afterglow, expected);
        }
        assert!(frames > 10);
    }

    #[test]
    fn old_text_glows_from_the_moment_it_changes() {
        let mut clock = clock(1.0, 0.0);
        let mut now = Instant::now();
        clock.begin(now);
        while clock.wake() == Wake::Now {
            now += FRAME;
            clock.begin(now);
        }
        // Much later: the old picture was lit all that time, so it has not faded yet.
        clock.changed();
        now += Duration::from_secs(60);
        assert_eq!(clock.begin(now), Afterglow::Fade(Duration::ZERO));
        assert_eq!(clock.wake(), Wake::Now);
    }

    #[test]
    fn animation_keeps_a_steady_slow_pace() {
        let mut clock = clock(0.0, 0.5);
        let now = Instant::now();
        clock.begin(now);
        assert_eq!(clock.wake(), Wake::At(now + ANIMATION_INTERVAL));
        clock.changed();
        assert_eq!(clock.wake(), Wake::Now);
    }
}
