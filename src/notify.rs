//! Tells that a long command ended while the user looked at something else.

use std::process::Command;
use std::time::{Duration, Instant};

use crate::config::NotifyAfter;

/// The command that the shell runs at the moment.
#[derive(Debug, Default)]
pub struct Running {
    since: Option<Instant>,
}

impl Running {
    pub fn start(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// The command ended. Returns how long it took if that is worth a notification.
    pub fn end(&mut self, now: Instant, after: NotifyAfter) -> Option<Duration> {
        let took = now.saturating_duration_since(self.since.take()?);
        (took >= after.get()?).then_some(took)
    }
}

/// Shows a notification. It never contains anything that programs wrote.
pub fn notify(took: Duration, failed: bool) {
    let mut command = Command::new("notify-send");
    command.args(["--app-name=KRT", "--icon=krt", "--"]);
    command.args([title(failed), &format!("It took {}.", duration(took))]);
    crate::open::run(command);
}

fn title(failed: bool) -> &'static str {
    if failed {
        "Command failed"
    } else {
        "Command finished"
    }
}

fn duration(took: Duration) -> String {
    let seconds = took.as_secs_f64().round() as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, _) => format!("{minutes} min {seconds} s"),
        _ => format!("{hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(seconds: u32) -> NotifyAfter {
        NotifyAfter::from(seconds)
    }

    #[test]
    fn only_long_commands_count() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut running = Running::default();
        assert_eq!(running.end(at(50), after(10)), None, "nothing ran");
        running.start(at(0));
        assert_eq!(running.end(at(9), after(10)), None);
        running.start(at(10));
        assert_eq!(
            running.end(at(20), after(10)),
            Some(Duration::from_secs(10))
        );
        assert_eq!(running.end(at(90), after(10)), None, "only once");
        running.start(at(100));
        assert_eq!(running.end(at(900), after(0)), None, "turned off");
    }

    #[test]
    fn durations_are_readable() {
        for (seconds, text) in [
            (12, "12 s"),
            (60, "1 min 0 s"),
            (754, "12 min 34 s"),
            (3600, "1 h 0 min"),
            (90_061, "25 h 1 min"),
        ] {
            assert_eq!(duration(Duration::from_secs(seconds)), text);
        }
        // The start can arrive a moment late.
        assert_eq!(duration(Duration::from_millis(2980)), "3 s");
    }
}
