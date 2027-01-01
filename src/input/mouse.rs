//! Mouse reports.

use super::Modifiers;
use super::keyboard::{self, Key, Special};
use crate::term::{Modes, MouseMode, Point};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Press(Button),
    Release(Button),
    /// Movement to another cell, with the button that is held.
    Move(Option<Button>),
    WheelUp,
    WheelDown,
}

/// Buttons that are held, and who was told when they were pressed. The release has to go to
/// the same place, whatever changed in between.
#[derive(Debug, Default)]
pub struct Buttons {
    held: Vec<(Button, bool)>,
}

impl Buttons {
    /// `reported` tells whether the press was sent to the program.
    pub fn press(&mut self, button: Button, reported: bool) {
        self.release(button);
        self.held.push((button, reported));
    }

    /// Returns whether the press was sent to the program.
    pub fn release(&mut self, button: Button) -> bool {
        let index = self.held.iter().position(|(held, _)| *held == button);
        index.is_some_and(|index| self.held.remove(index).1)
    }

    /// Whether the left button is held to select text.
    pub fn selecting(&self) -> bool {
        self.held.contains(&(Button::Left, false))
    }

    /// The button the program sees as held while the mouse moves.
    pub fn reported(&self) -> Option<Button> {
        let mut reported = self.held.iter().filter(|(_, reported)| *reported);
        reported.next_back().map(|(button, _)| *button)
    }
}

/// Report for a mouse action, or nothing if the program does not want it.
pub fn encode(action: Action, at: Point, mods: Modifiers, modes: &Modes) -> Option<Vec<u8>> {
    let wanted = match action {
        Action::Move(held) => match modes.mouse {
            MouseMode::Motion => true,
            MouseMode::Drag => held.is_some(),
            MouseMode::Off | MouseMode::Click => false,
        },
        _ => modes.mouse != MouseMode::Off,
    };
    if !wanted {
        return None;
    }
    let number = |button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    };
    let code = match action {
        Action::Press(button) => number(button),
        // Without SGR reports the released button cannot be expressed.
        Action::Release(button) if modes.mouse_sgr => number(button),
        Action::Release(_) => 3,
        Action::Move(held) => 32 + held.map_or(3, number),
        Action::WheelUp => 64,
        Action::WheelDown => 65,
    };
    let code = code + 4 * u8::from(mods.shift) + 8 * u8::from(mods.alt) + 16 * u8::from(mods.ctrl);
    let (x, y) = (at.col + 1, at.row + 1);
    if modes.mouse_sgr {
        let last = if matches!(action, Action::Release(_)) {
            'm'
        } else {
            'M'
        };
        return Some(format!("\x1b[<{code};{x};{y}{last}").into_bytes());
    }
    // The old form cannot express positions beyond 223.
    let coordinate = |n: usize| u8::try_from(n + 32).ok();
    Some(vec![
        0x1b,
        b'[',
        b'M',
        32 + code,
        coordinate(x)?,
        coordinate(y)?,
    ])
}

/// What the wheel does on the alternate screen when the program ignores the mouse: pagers
/// and editors scroll with the arrow keys.
pub fn wheel_as_keys(up: bool, lines: usize, modes: &Modes) -> Vec<u8> {
    let key = Key::Special(if up { Special::Up } else { Special::Down });
    keyboard::encode(key, Modifiers::default(), modes).repeat(lines)
}

/// Lines that one notch of a mouse wheel scrolls.
pub const WHEEL_LINES: f32 = 3.0;

/// Collects wheel movement until it makes up a whole step.
#[derive(Debug, Default)]
pub struct Wheel {
    lines: f32,
}

impl Wheel {
    /// Adds movement in lines and returns the complete lines, positive for up.
    pub fn lines(&mut self, moved: f32) -> isize {
        self.take(moved, 1.0)
    }

    /// Same, but returns notches: programs scroll several lines for each report.
    pub fn notches(&mut self, moved: f32) -> isize {
        self.take(moved, WHEEL_LINES)
    }

    fn take(&mut self, moved: f32, step: f32) -> isize {
        self.lines += moved;
        let steps = (self.lines / step).trunc();
        self.lines -= steps * step;
        steps as isize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Point = Point { row: 4, col: 9 };

    fn report(action: Action, at: Point, mouse: MouseMode, sgr: bool) -> Option<Vec<u8>> {
        let modes = Modes {
            mouse,
            mouse_sgr: sgr,
            ..Modes::default()
        };
        encode(action, at, Modifiers::default(), &modes)
    }

    #[test]
    fn sgr_reports() {
        let sgr = |action| report(action, AT, MouseMode::Motion, true).unwrap();
        assert_eq!(sgr(Action::Press(Button::Left)), b"\x1b[<0;10;5M");
        assert_eq!(sgr(Action::Release(Button::Right)), b"\x1b[<2;10;5m");
        assert_eq!(sgr(Action::Move(Some(Button::Left))), b"\x1b[<32;10;5M");
        assert_eq!(sgr(Action::Move(None)), b"\x1b[<35;10;5M");
        assert_eq!(sgr(Action::WheelDown), b"\x1b[<65;10;5M");
    }

    #[test]
    fn old_reports() {
        let old = |action, at| report(action, at, MouseMode::Click, false);
        assert_eq!(old(Action::Press(Button::Left), AT).unwrap(), b"\x1b[M *%");
        assert_eq!(
            old(Action::Release(Button::Left), AT).unwrap(),
            b"\x1b[M#*%"
        );
        assert_eq!(
            old(Action::Press(Button::Left), Point { row: 0, col: 223 }),
            None
        );
    }

    #[test]
    fn modes_filter_events() {
        let wanted = |action, mode| report(action, AT, mode, true).is_some();
        let press = Action::Press(Button::Left);
        assert!(!wanted(press, MouseMode::Off));
        assert!(wanted(press, MouseMode::Click));
        assert!(!wanted(Action::Move(Some(Button::Left)), MouseMode::Click));
        assert!(wanted(Action::Move(Some(Button::Left)), MouseMode::Drag));
        assert!(!wanted(Action::Move(None), MouseMode::Drag));
    }

    #[test]
    fn modifiers_are_included() {
        let modes = Modes {
            mouse: MouseMode::Click,
            mouse_sgr: true,
            ..Modes::default()
        };
        let mods = Modifiers {
            ctrl: true,
            alt: true,
            shift: false,
        };
        let report = encode(Action::Press(Button::Left), AT, mods, &modes).unwrap();
        assert_eq!(report, b"\x1b[<24;10;5M");
    }

    #[test]
    fn selecting_ends_with_the_next_press() {
        let mut buttons = Buttons::default();
        buttons.press(Button::Left, false);
        buttons.press(Button::Right, true);
        assert!(buttons.selecting());
        // The release never arrived, and now the program uses the mouse.
        buttons.press(Button::Left, true);
        assert!(!buttons.selecting());
        buttons.press(Button::Left, false);
        buttons.release(Button::Left);
        assert!(!buttons.selecting());
    }

    #[test]
    fn releases_go_where_the_press_went() {
        let mut buttons = Buttons::default();
        buttons.press(Button::Left, true);
        buttons.press(Button::Right, false);
        assert_eq!(buttons.reported(), Some(Button::Left));
        buttons.press(Button::Middle, true);
        assert_eq!(buttons.reported(), Some(Button::Middle));
        assert!(buttons.release(Button::Middle));
        assert_eq!(buttons.reported(), Some(Button::Left));
        assert!(!buttons.release(Button::Right));
        assert!(buttons.release(Button::Left));
        assert!(!buttons.release(Button::Left), "already released");
        assert_eq!(buttons.reported(), None);
    }

    #[test]
    fn small_wheel_movements_add_up() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.lines(0.5), 0);
        assert_eq!(wheel.lines(0.75), 1);
        assert_eq!(wheel.lines(-1.5), -1);
        let mut wheel = Wheel::default();
        let touchpad: isize = (0..9).map(|_| wheel.notches(1.0)).sum();
        assert_eq!(touchpad, 3);
        assert_eq!(wheel.notches(-2.0 * WHEEL_LINES), -2);
    }

    #[test]
    fn wheel_keys() {
        assert_eq!(wheel_as_keys(true, 2, &Modes::default()), b"\x1b[A\x1b[A");
    }
}
