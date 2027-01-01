//! The power-on banner. KRT draws it itself; it never passes through the program's terminal,
//! so scrollback and output stay clean.

use std::time::{Duration, Instant};

use crate::term::{ReportedColors, Size, Terminal};

/// How long the banner stays unless a key is pressed.
pub const DURATION: Duration = Duration::from_millis(1200);

const LINES: [&str; 11] = [
    r" _  __  ____   _____ ",
    r"| |/ / |  _ \ |_   _|",
    r"| ' /  | |_) |  | |  ",
    r"| . \  |  _ <   | |  ",
    r"|_|\_\ |_| \_\  |_|  ",
    "",
    "Kinescope Retro Terminal",
    "Old glass, fast shell.",
    "",
    "HEATER ... OK",
    "BEAM ..... OK",
];

/// The banner as a screen of its own, or nothing if it does not fit.
pub fn screen(size: Size, colors: ReportedColors) -> Option<Terminal> {
    let width = LINES.iter().map(|line| line.len()).max()?;
    if size.cols() < width || size.rows() < LINES.len() {
        return None;
    }
    let mut terminal = Terminal::new(size, 0, colors);
    terminal.feed(b"\x1b[?25l\x1b[1m");
    let top = (size.rows() - LINES.len()) / 2;
    for (index, line) in LINES.iter().enumerate() {
        let left = (size.cols() - line.len()) / 2;
        let at = format!("\x1b[{};{}H{line}", top + index + 1, left + 1);
        terminal.feed(at.as_bytes());
    }
    Some(terminal)
}

/// Whether the banner is showing.
#[derive(Debug)]
pub struct Banner {
    until: Option<Instant>,
}

impl Banner {
    pub fn start(now: Instant) -> Self {
        Self {
            until: Some(now + DURATION),
        }
    }

    pub fn off() -> Self {
        Self { until: None }
    }

    /// When the banner disappears by itself, if it is showing.
    pub fn until(&self) -> Option<Instant> {
        self.until
    }

    /// Removes the banner if its time is over. Returns whether it just disappeared.
    pub fn expire(&mut self, now: Instant) -> bool {
        self.until.is_some_and(|until| now >= until) && self.dismiss()
    }

    /// Removes the banner. Returns whether it was showing.
    pub fn dismiss(&mut self) -> bool {
        self.until.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLORS: ReportedColors = ReportedColors {
        foreground: [255; 3],
        background: [0; 3],
    };

    #[test]
    fn logo_is_centred() {
        let screen = screen(Size::new(80, 24), COLORS).unwrap();
        let text = screen.screen_text();
        let lines: Vec<&str> = text.lines().collect();
        let logo = lines
            .iter()
            .position(|line| line.contains("| ' /  | |_) |"))
            .unwrap();
        assert!((5..14).contains(&logo));
        let used = lines.iter().filter(|line| !line.is_empty());
        let left = used
            .clone()
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap();
        let right = used.map(|line| 80 - line.len()).min().unwrap();
        assert!(left.abs_diff(right) <= 1, "{left} {right}");
        assert!(text.contains("Kinescope Retro Terminal"));
        assert!(!screen.modes().cursor_visible);
    }

    #[test]
    fn fits_exactly() {
        let (width, height) = (24, LINES.len());
        let text = screen(Size::new(width, height), COLORS)
            .unwrap()
            .screen_text();
        assert!(text.contains("Kinescope Retro Terminal"));
        assert!(screen(Size::new(width - 1, height), COLORS).is_none());
        assert!(screen(Size::new(width, height - 1), COLORS).is_none());
    }

    #[test]
    fn small_screens_have_no_banner() {
        assert!(screen(Size::new(20, 24), COLORS).is_none());
        assert!(screen(Size::new(80, 5), COLORS).is_none());
    }

    #[test]
    fn disappears_by_itself_or_on_request() {
        let now = Instant::now();
        let mut banner = Banner::start(now);
        assert_eq!(banner.until(), Some(now + DURATION));
        assert!(!banner.expire(now));
        assert!(banner.expire(now + DURATION));
        assert!(!banner.expire(now + DURATION));
        assert_eq!(banner.until(), None);

        let mut banner = Banner::start(now);
        assert!(banner.dismiss());
        assert!(!banner.dismiss());
        assert!(!Banner::off().dismiss());
    }
}
