//! Keyboard encoding as in xterm, and the shortcuts KRT keeps for itself.

use super::Modifiers;
use crate::term::Modes;

/// Keys that do not produce text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Special {
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    /// F1 to F12.
    Function(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key<'a> {
    /// Text according to the keyboard layout, without the effect of Ctrl and Alt.
    Text(&'a str),
    Special(Special),
}

/// A key to be used later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    Text(String),
    Special(Special),
}

impl Typed {
    pub fn as_key(&self) -> Key<'_> {
        match self {
            Self::Text(text) => Key::Text(text),
            Self::Special(special) => Key::Special(*special),
        }
    }
}

impl From<Key<'_>> for Typed {
    fn from(key: Key<'_>) -> Self {
        match key {
            Key::Text(text) => Self::Text(text.to_owned()),
            Key::Special(special) => Self::Special(special),
        }
    }
}

/// Something KRT does itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Copy,
    Paste,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Search,
    /// Move and select with the keyboard, or stop that.
    Select,
    /// Choose something in the view by its label.
    Labels,
    PreviousPrompt,
    NextPrompt,
    /// Copy what the last command has written.
    CopyOutput,
    NewWindow,
}

impl Shortcut {
    /// Only makes sense where there is a history.
    pub fn scrolls(self) -> bool {
        matches!(
            self,
            Self::PageUp
                | Self::PageDown
                | Self::Top
                | Self::Bottom
                | Self::PreviousPrompt
                | Self::NextPrompt
        )
    }
}

/// Everything before this is Latin, including accented letters.
pub const OTHER_SCRIPTS: char = '\u{250}';

/// The character that counts while Ctrl is held: programs know only Latin letters, so other
/// scripts fall back to `physical`, the character the key has on a US keyboard.
pub fn latin_key(text: &str, physical: Option<char>) -> String {
    match physical {
        Some(physical) if text.starts_with(|c| c >= OTHER_SCRIPTS) => physical.to_string(),
        _ => text.to_owned(),
    }
}

/// The shortcut for a key, if it is one. `alternate` tells whether the alternate screen is
/// active, which has no scrollback to navigate.
pub fn shortcut(key: Key<'_>, mods: Modifiers, alternate: bool) -> Option<Shortcut> {
    let Modifiers { shift, alt, ctrl } = mods;
    if alt {
        return None;
    }
    match key {
        Key::Text(text) if ctrl => match text {
            "C" | "c" if shift => Some(Shortcut::Copy),
            "V" | "v" if shift => Some(Shortcut::Paste),
            "F" | "f" if shift => Some(Shortcut::Search),
            " " if shift => Some(Shortcut::Select),
            "O" | "o" if shift => Some(Shortcut::Labels),
            "Y" | "y" if shift => Some(Shortcut::CopyOutput),
            "N" | "n" if shift => Some(Shortcut::NewWindow),
            "+" | "=" => Some(Shortcut::ZoomIn),
            "-" if !shift => Some(Shortcut::ZoomOut),
            "0" => Some(Shortcut::ZoomReset),
            _ => None,
        },
        Key::Special(Special::Insert) if shift && !ctrl => Some(Shortcut::Paste),
        Key::Special(Special::Up) if shift && ctrl && !alternate => Some(Shortcut::PreviousPrompt),
        Key::Special(Special::Down) if shift && ctrl && !alternate => Some(Shortcut::NextPrompt),
        Key::Special(key) if shift && !ctrl && !alternate => match key {
            Special::PageUp => Some(Shortcut::PageUp),
            Special::PageDown => Some(Shortcut::PageDown),
            Special::Home => Some(Shortcut::Top),
            Special::End => Some(Shortcut::Bottom),
            _ => None,
        },
        _ => None,
    }
}

/// Bytes to send for a key press. Empty if the key means nothing to programs.
pub fn encode(key: Key<'_>, mods: Modifiers, modes: &Modes) -> Vec<u8> {
    match key {
        Key::Text(text) => encode_text(text, mods),
        Key::Special(special) => encode_special(special, mods, modes),
    }
}

fn encode_text(text: &str, mods: Modifiers) -> Vec<u8> {
    let mut out = Vec::new();
    if mods.alt {
        out.push(0x1b);
    }
    let mut chars = text.chars();
    match (mods.ctrl, chars.next(), chars.next()) {
        (true, Some(c), None) if let Some(byte) = control(c) => out.push(byte),
        _ => out.extend_from_slice(text.as_bytes()),
    }
    out
}

/// Control byte for Ctrl plus a character, including the traditional digit aliases.
fn control(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        ' ' | '@' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '~' | '6' => 0x1e,
        '_' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

fn encode_special(key: Special, mods: Modifiers, modes: &Modes) -> Vec<u8> {
    let simple = |bytes: &[u8]| {
        let mut out = if mods.alt { vec![0x1b] } else { Vec::new() };
        out.extend_from_slice(bytes);
        out
    };
    let modifier = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let letter = |last: char, application: bool| {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{last}").into_bytes()
        } else if application {
            format!("\x1bO{last}").into_bytes()
        } else {
            format!("\x1b[{last}").into_bytes()
        }
    };
    let number = |n: u8| {
        if modifier > 1 {
            format!("\x1b[{n};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    match key {
        Special::Enter => simple(b"\r"),
        Special::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Special::Tab => simple(b"\t"),
        Special::Backspace if mods.ctrl => simple(b"\x08"),
        Special::Backspace => simple(b"\x7f"),
        Special::Escape => simple(b"\x1b"),
        Special::Up => letter('A', modes.app_cursor),
        Special::Down => letter('B', modes.app_cursor),
        Special::Right => letter('C', modes.app_cursor),
        Special::Left => letter('D', modes.app_cursor),
        Special::Home => letter('H', modes.app_cursor),
        Special::End => letter('F', modes.app_cursor),
        Special::Insert => number(2),
        Special::Delete => number(3),
        Special::PageUp => number(5),
        Special::PageDown => number(6),
        Special::Function(n @ 1..=4) => letter(char::from(b'P' + n - 1), true),
        Special::Function(n) => match n {
            5 => number(15),
            6..=10 => number(17 + n - 6),
            11 | 12 => number(23 + n - 11),
            _ => Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers {
        shift: false,
        alt: false,
        ctrl: false,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..NONE
    };
    const ALT: Modifiers = Modifiers { alt: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
    const CTRL_SHIFT: Modifiers = Modifiers {
        shift: true,
        ..CTRL
    };

    fn text(text: &str, mods: Modifiers) -> Vec<u8> {
        encode(Key::Text(text), mods, &Modes::default())
    }

    fn special(key: Special, mods: Modifiers) -> String {
        String::from_utf8(encode(Key::Special(key), mods, &Modes::default())).unwrap()
    }

    #[test]
    fn text_keys() {
        assert_eq!(text("a", NONE), b"a");
        assert_eq!(text("é", NONE), "é".as_bytes());
        assert_eq!(text("c", CTRL), [3]);
        assert_eq!(text("C", CTRL_SHIFT), [3]);
        assert_eq!(text(" ", CTRL), [0]);
        assert_eq!(text("[", CTRL), [0x1b]);
        assert_eq!(text("x", ALT), b"\x1bx");
        assert_eq!(text("x", Modifiers { ctrl: true, ..ALT }), b"\x1b\x18");
        assert_eq!(text("é", CTRL), "é".as_bytes());
    }

    #[test]
    fn special_keys() {
        assert_eq!(special(Special::Enter, NONE), "\r");
        assert_eq!(special(Special::Enter, ALT), "\x1b\r");
        assert_eq!(special(Special::Tab, SHIFT), "\x1b[Z");
        assert_eq!(special(Special::Backspace, NONE), "\x7f");
        assert_eq!(special(Special::Backspace, CTRL), "\x08");
        assert_eq!(special(Special::Up, NONE), "\x1b[A");
        assert_eq!(special(Special::Left, CTRL), "\x1b[1;5D");
        assert_eq!(special(Special::Delete, CTRL_SHIFT), "\x1b[3;6~");
        let keys = (1..=13).map(|n| special(Special::Function(n), NONE));
        assert_eq!(
            keys.collect::<Vec<_>>(),
            [
                "\x1bOP", "\x1bOQ", "\x1bOR", "\x1bOS", "\x1b[15~", "\x1b[17~", "\x1b[18~",
                "\x1b[19~", "\x1b[20~", "\x1b[21~", "\x1b[23~", "\x1b[24~", ""
            ]
        );
        assert_eq!(special(Special::Function(1), SHIFT), "\x1b[1;2P");
    }

    #[test]
    fn application_cursor_keys() {
        let modes = Modes {
            app_cursor: true,
            ..Modes::default()
        };
        let encode = |key, mods| encode(Key::Special(key), mods, &modes);
        assert_eq!(encode(Special::Up, NONE), b"\x1bOA");
        assert_eq!(encode(Special::Home, NONE), b"\x1bOH");
        assert_eq!(encode(Special::Up, SHIFT), b"\x1b[1;2A");
    }

    #[test]
    fn ctrl_works_on_layouts_without_latin_letters() {
        assert_eq!(latin_key("с", Some('c')), "c");
        assert_eq!(latin_key("С", Some('c')), "c");
        assert_eq!(latin_key("х", Some('[')), "[");
        // Latin layouts decide themselves, e.g. AZERTY and Dvorak.
        assert_eq!(latin_key("a", Some('q')), "a");
        assert_eq!(latin_key("é", Some('2')), "é");
        assert_eq!(latin_key("ж", None), "ж");
    }

    #[test]
    fn shortcuts() {
        let text = |text, mods| shortcut(Key::Text(text), mods, false);
        assert_eq!(text("C", CTRL_SHIFT), Some(Shortcut::Copy));
        assert_eq!(text("c", CTRL), None);
        assert_eq!(text("F", CTRL_SHIFT), Some(Shortcut::Search));
        assert_eq!(text("f", CTRL), None);
        assert_eq!(text(" ", CTRL_SHIFT), Some(Shortcut::Select));
        assert_eq!(text(" ", CTRL), None);
        assert_eq!(text("O", CTRL_SHIFT), Some(Shortcut::Labels));
        assert_eq!(text("o", CTRL), None);
        assert_eq!(text("Y", CTRL_SHIFT), Some(Shortcut::CopyOutput));
        assert_eq!(text("y", CTRL), None);
        assert_eq!(text("N", CTRL_SHIFT), Some(Shortcut::NewWindow));
        assert_eq!(text("n", CTRL), None);
        let up = |mods, alternate| shortcut(Key::Special(Special::Up), mods, alternate);
        assert_eq!(up(CTRL_SHIFT, false), Some(Shortcut::PreviousPrompt));
        assert_eq!(up(CTRL_SHIFT, true), None);
        assert_eq!(up(SHIFT, false), None);
        assert_eq!(text("+", CTRL_SHIFT), Some(Shortcut::ZoomIn));
        assert_eq!(text("_", CTRL_SHIFT), None);
        assert_eq!(text("0", NONE), None);
        let page = |alternate| shortcut(Key::Special(Special::PageUp), SHIFT, alternate);
        assert_eq!(page(false), Some(Shortcut::PageUp));
        assert_eq!(page(true), None);
    }
}
