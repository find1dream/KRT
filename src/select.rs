//! Moving around and selecting text with the keys of vim.

use std::cell::Cell;

use crate::graphics::PLACEHOLDER;
use crate::input::Modifiers;
use crate::input::keyboard::{Key, Special};
use crate::term::{Flags, Place, Row, SelectionKind, Terminal};

/// Larger numbers before a key count as this one.
const MAX_COUNT: usize = 99_999;
/// The same for what has to be done step by step.
const MAX_STEPS: usize = 999;
/// Characters that one key looks at, so that no line is too long.
const MAX_WALK: usize = 100_000;

/// What the window has to do after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The cursor or the selection may be different.
    Moved,
    Copy(String),
    /// Ask for text to search for.
    Search {
        up: bool,
    },
    /// Go to the next match, in the direction of the search or against it.
    Next {
        reverse: bool,
    },
    /// Open the address at the cursor.
    Open,
    /// Show labels to choose from, for copying if that is true and otherwise for opening.
    Labels {
        copy: bool,
    },
    Leave,
}

/// Looks for a character in the line, and stops before it.
#[derive(Debug, Clone, Copy)]
struct Find {
    back: bool,
}

/// What the next key completes.
#[derive(Debug, Clone, Copy)]
enum Pending {
    /// `g`
    Go(Option<usize>),
    Find(Find, Option<usize>),
}

/// The state while the keyboard moves the cursor instead of typing.
#[derive(Debug)]
pub struct Selecting {
    at: Place,
    /// Column that moving up and down returns to, `usize::MAX` for the end of the line.
    wanted: usize,
    /// Which of the two screens it is for.
    alternate: bool,
    /// The other end of the selection.
    from: Option<(SelectionKind, Place)>,
    /// Number typed before a key.
    count: Option<usize>,
    pending: Option<Pending>,
    found: Option<(Find, char)>,
}

impl Selecting {
    /// Starts at the cursor of the program, or in the view if that is scrolled away.
    pub fn new(terminal: &Terminal) -> Self {
        let at = whole(terminal, terminal.place_in_view());
        Self {
            at,
            wanted: at.col,
            alternate: terminal.on_alternate_screen(),
            from: None,
            count: None,
            pending: None,
            found: None,
        }
    }

    /// What the keys do now, in a few letters.
    pub fn sign(&self) -> &'static str {
        match self.from {
            None => "◆ VIM",
            Some((SelectionKind::Line, _)) => "≡ LINE",
            Some((SelectionKind::Block, _)) => "■ BLOCK",
            Some(_) => "► VISUAL",
        }
    }

    pub fn place(&self) -> Place {
        self.at
    }

    /// Puts the cursor somewhere else, for example on a match.
    pub fn go_to(&mut self, place: Place, terminal: &mut Terminal) {
        self.at = place;
        self.wanted = place.col;
        self.restore(terminal);
    }

    /// Keeps the cursor in the text and the view at the cursor. Call it after output.
    pub fn follow(&mut self, terminal: &mut Terminal) {
        let alternate = terminal.on_alternate_screen();
        if alternate != self.alternate {
            // Another text.
            self.alternate = alternate;
            self.deselect(terminal);
        }
        if !terminal.has_selection() {
            // The text in it was replaced.
            self.from = None;
        }
        self.restore(terminal);
    }

    /// What has to stay with its text when the size changes. [`Selecting::restore`] comes next.
    pub fn places(&mut self) -> impl Iterator<Item = &mut Place> {
        let from = self.from.as_mut().map(|(_, from)| from);
        std::iter::once(&mut self.at).chain(from)
    }

    /// Selects again what was selected, whatever is selected now.
    pub fn restore(&mut self, terminal: &mut Terminal) {
        let first = *terminal.lines().start();
        let is_block = matches!(self.from, Some((SelectionKind::Block, _)));
        for place in self.places() {
            if place.line < first && !is_block {
                // All of the next line follows it.
                place.col = 0;
            }
            *place = whole(terminal, *place);
        }
        if let Some((kind, from)) = self.from {
            terminal.select_between(kind, from, self.at);
        }
        terminal.show_line(self.at.line);
    }

    /// Takes the cursor along if the view was scrolled away from it.
    pub fn stay_in_view(&mut self, terminal: &mut Terminal) {
        let (top, bottom) = (
            terminal.view_line(0),
            terminal.view_line(terminal.size().rows() - 1),
        );
        self.at.line = self.at.line.clamp(top, bottom);
        self.restore(terminal);
    }

    pub fn press(&mut self, key: Key<'_>, mods: Modifiers, terminal: &mut Terminal) -> Outcome {
        if matches!(key, Key::Special(_)) && !matches!(key, Key::Special(Special::Escape)) {
            // Not a character to find.
            self.pending = None;
        }
        let c = match key {
            Key::Special(Special::Escape) => {
                // One thing after the other.
                if self.pending.take().is_some() | self.count.take().is_some() {
                    return Outcome::Moved;
                }
                if self.from.is_none() {
                    return Outcome::Leave;
                }
                self.deselect(terminal);
                return Outcome::Moved;
            }
            Key::Special(Special::Enter) => {
                self.count = None;
                return Outcome::Open;
            }
            Key::Special(special) => match special {
                Special::Left | Special::Backspace => 'h',
                Special::Down => 'j',
                Special::Up => 'k',
                Special::Right => 'l',
                Special::Home => '0',
                Special::End => '$',
                Special::PageUp => return self.scroll(terminal, self.count, 1, true),
                Special::PageDown => return self.scroll(terminal, self.count, 1, false),
                _ => return Outcome::Moved,
            },
            Key::Text(text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => c,
                    _ => return Outcome::Moved,
                }
            }
        };
        if mods.alt {
            return Outcome::Moved;
        }
        if self.from.is_none() {
            // A match that was found.
            terminal.clear_selection();
        }
        if mods.ctrl {
            self.pending = None;
            let count = self.count.take();
            return match c.to_ascii_lowercase() {
                'u' => self.scroll(terminal, count, 2, true),
                'd' => self.scroll(terminal, count, 2, false),
                'b' => self.scroll(terminal, count, 1, true),
                'f' => self.scroll(terminal, count, 1, false),
                'v' => self.select(SelectionKind::Block, terminal),
                'c' => Outcome::Leave,
                _ => Outcome::Moved,
            };
        }
        match self.pending.take() {
            Some(Pending::Find(find, count)) => {
                self.found = Some((find, c));
                self.find(find, c, count, false, terminal);
                return Outcome::Moved;
            }
            Some(Pending::Go(count)) => {
                if c == 'g' {
                    self.go_to_line(count.unwrap_or(1), terminal);
                }
                return Outcome::Moved;
            }
            None => {}
        }
        if let Some(digit) = c.to_digit(10)
            && matches!(key, Key::Text(_))
            && (digit > 0 || self.count.is_some())
        {
            let count = self.count.unwrap_or(0) * 10 + digit as usize;
            self.count = Some(count.min(MAX_COUNT));
            return Outcome::Moved;
        }
        self.command(c, terminal)
    }

    fn command(&mut self, c: char, terminal: &mut Terminal) -> Outcome {
        // Not all of them use it, but none leaves it for the next one.
        let number = self.count.take();
        let count = number.unwrap_or(1);
        let view = |row| terminal.view_line(row);
        let rows = terminal.size().rows();
        match c {
            'h' => self.sideways(terminal, count, true),
            'l' | ' ' => self.sideways(terminal, count, false),
            'j' => self.move_to_line(self.at.line.saturating_add(count as u64), terminal),
            'k' => self.move_to_line(self.at.line.saturating_sub(count as u64), terminal),
            '0' => self.move_to_col(0, terminal),
            '^' => {
                let row = terminal.line(self.at.line);
                let first = row.and_then(|row| row.cells.iter().position(|cell| cell.c != ' '));
                self.move_to_col(first.unwrap_or(0), terminal);
            }
            '$' => {
                self.wanted = usize::MAX;
                self.move_to_line(self.at.line, terminal);
            }
            'G' => self.go_to_line(number.unwrap_or(usize::MAX), terminal),
            'H' => self.move_to_line(view(0), terminal),
            'M' => self.move_to_line(view((rows - 1) / 2), terminal),
            'L' => self.move_to_line(view(rows - 1), terminal),
            'w' | 'W' => self.repeat(terminal, count, |text, at| text.next_word(at, c == 'W')),
            'e' | 'E' => self.repeat(terminal, count, |text, at| text.word_end(at, c == 'E')),
            'b' | 'B' => self.repeat(terminal, count, |text, at| text.word_start(at, c == 'B')),
            '}' => self.paragraph(terminal, count, false),
            '{' => self.paragraph(terminal, count, true),
            'f' => return Outcome::Labels { copy: true },
            'F' => return Outcome::Labels { copy: false },
            't' | 'T' => {
                let find = Find { back: c == 'T' };
                self.pending = Some(Pending::Find(find, number));
            }
            ';' | ',' => {
                if let Some((mut find, wanted)) = self.found {
                    find.back ^= c == ',';
                    self.find(find, wanted, number, true, terminal);
                }
            }
            'g' => self.pending = Some(Pending::Go(number)),
            'v' => return self.select(SelectionKind::Character, terminal),
            'V' => return self.select(SelectionKind::Line, terminal),
            'o' => {
                if let Some((_, from)) = &mut self.from {
                    std::mem::swap(from, &mut self.at);
                    self.wanted = self.at.col;
                    self.restore(terminal);
                }
            }
            'y' => {
                let text = self.from.and_then(|_| terminal.selected_text());
                self.deselect(terminal);
                return text.map_or(Outcome::Moved, Outcome::Copy);
            }
            '/' => return Outcome::Search { up: false },
            '?' => return Outcome::Search { up: true },
            'n' => return Outcome::Next { reverse: false },
            'N' => return Outcome::Next { reverse: true },
            'i' | 'q' => return Outcome::Leave,
            _ => {}
        }
        Outcome::Moved
    }

    fn select(&mut self, kind: SelectionKind, terminal: &mut Terminal) -> Outcome {
        match &mut self.from {
            Some((old, _)) if *old == kind => self.deselect(terminal),
            Some((old, _)) => *old = kind,
            None => self.from = Some((kind, self.at)),
        }
        self.restore(terminal);
        Outcome::Moved
    }

    fn deselect(&mut self, terminal: &mut Terminal) {
        self.from = None;
        terminal.clear_selection();
    }

    fn move_to_line(&mut self, line: u64, terminal: &mut Terminal) {
        let line = line.clamp(*terminal.lines().start(), *terminal.lines().end());
        let col = match self.wanted {
            usize::MAX => terminal.line(line).map_or(0, length).saturating_sub(1),
            col => col,
        };
        self.at = Place { line, col };
        self.restore(terminal);
    }

    /// Lines are counted from one.
    fn go_to_line(&mut self, number: usize, terminal: &mut Terminal) {
        let first = *terminal.lines().start();
        self.move_to_line(first.saturating_add(number as u64 - 1), terminal);
    }

    fn move_to_col(&mut self, col: usize, terminal: &mut Terminal) {
        let line = self.at.line;
        self.go_to(Place { line, col }, terminal);
    }

    fn sideways(&mut self, terminal: &mut Terminal, count: usize, back: bool) {
        let count = count.min(terminal.size().cols());
        let line = self.at.line;
        let mut col = self.at.col;
        for _ in 0..count {
            if back {
                col = whole(
                    terminal,
                    Place {
                        line,
                        col: col.saturating_sub(1),
                    },
                )
                .col;
            } else {
                let cells = terminal.line(line).map_or(&[][..], |row| &row.cells);
                let is_wide = |cell: &crate::term::Cell| cell.flags.contains(Flags::WIDE);
                let next = col + 1 + usize::from(cells.get(col).is_some_and(is_wide));
                if next >= terminal.size().cols() {
                    break;
                }
                col = next;
            }
        }
        self.move_to_col(col, terminal);
    }

    /// Moves by a part of the height of the view.
    fn scroll(
        &mut self,
        terminal: &mut Terminal,
        count: Option<usize>,
        part: usize,
        up: bool,
    ) -> Outcome {
        self.count = None;
        let rows = (terminal.size().rows() / part).max(1);
        let lines = (count.unwrap_or(1) * rows) as u64;
        let line = if up {
            self.at.line.saturating_sub(lines)
        } else {
            self.at.line.saturating_add(lines)
        };
        self.move_to_line(line, terminal);
        Outcome::Moved
    }

    /// Takes steps until there are enough or nothing moves any more.
    fn repeat(
        &mut self,
        terminal: &mut Terminal,
        count: usize,
        step: impl Fn(&Text<'_>, Place) -> Place,
    ) {
        let text = Text::new(terminal);
        let mut at = self.at;
        for _ in 0..count.min(MAX_STEPS) {
            let next = step(&text, at);
            if next == at {
                break;
            }
            at = next;
        }
        self.go_to(at, terminal);
    }

    fn paragraph(&mut self, terminal: &mut Terminal, count: usize, back: bool) {
        self.repeat(terminal, count, |text, at| {
            let (first, last) = text.terminal.lines().into_inner();
            let is_empty = |line| text.is_empty(line);
            let mut line = at.line;
            let mut text_seen = !is_empty(line);
            while line != if back { first } else { last } {
                line = if back { line - 1 } else { line + 1 };
                if !is_empty(line) {
                    text_seen = true;
                } else if text_seen {
                    break;
                }
            }
            Place { line, col: 0 }
        });
    }

    fn find(
        &mut self,
        find: Find,
        wanted: char,
        count: Option<usize>,
        again: bool,
        terminal: &mut Terminal,
    ) {
        let text = Text::new(terminal);
        let step = |at| match if find.back {
            text.back(at)
        } else {
            text.forward(at)
        } {
            Some((place, false)) => Some(place),
            _ => None,
        };
        let mut at = self.at;
        let mut count = count.unwrap_or(1).min(MAX_STEPS);
        if again && step(at).is_some_and(|next| text.char(next) == wanted) {
            // It is just before this one.
            count += 1;
        }
        while count > 0 {
            let Some(next) = step(at) else {
                return;
            };
            if text.char(next) == wanted {
                count -= 1;
                if count == 0 {
                    break;
                }
            }
            at = next;
        }
        self.go_to(at, terminal);
    }
}

/// The nearest place there is, and never the second half of a wide character.
fn whole(terminal: &Terminal, at: Place) -> Place {
    let line = at
        .line
        .clamp(*terminal.lines().start(), *terminal.lines().end());
    let col = at.col.min(terminal.size().cols() - 1);
    let cells = terminal.line(line).map_or(&[][..], |row| &row.cells);
    let second = cells
        .get(col)
        .is_some_and(|cell| cell.flags.contains(Flags::WIDE_SPACER));
    Place {
        line,
        col: col - usize::from(second),
    }
}

/// Number of cells with text.
fn length(row: &Row) -> usize {
    if row.wrapped {
        row.cells.len()
    } else {
        row.used()
    }
}

/// What words consist of. Chinese and Japanese have no spaces between them, but changes of the
/// script are a good guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Blank,
    Punctuation,
    Word,
    Han,
    Hiragana,
    Katakana,
}

impl Class {
    fn of(c: char, any: bool) -> Self {
        match c {
            PLACEHOLDER => Self::Blank,
            c if c.is_whitespace() => Self::Blank,
            _ if any => Self::Word,
            '\u{3041}'..='\u{309f}' => Self::Hiragana,
            '\u{30a0}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}' => Self::Katakana,
            '\u{3005}'
            | '\u{3400}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}' => Self::Han,
            c if c == '_' || c.is_alphanumeric() => Self::Word,
            _ => Self::Punctuation,
        }
    }
}

/// Walks through the text character by character.
struct Text<'a> {
    terminal: &'a Terminal,
    /// Steps that are left.
    steps: Cell<usize>,
}

impl<'a> Text<'a> {
    fn new(terminal: &'a Terminal) -> Self {
        Self {
            terminal,
            steps: Cell::new(MAX_WALK),
        }
    }

    /// Returns nothing once it was too much.
    fn step(&self) -> Option<()> {
        self.steps.set(self.steps.get().checked_sub(1)?);
        Some(())
    }

    fn char(&self, at: Place) -> char {
        let cell = self
            .terminal
            .line(at.line)
            .and_then(|row| row.cells.get(at.col));
        cell.map_or(' ', |cell| cell.c)
    }

    fn is_empty(&self, line: u64) -> bool {
        self.terminal.line(line).is_none_or(|row| length(row) == 0)
    }

    /// The next character and whether it is in another line, apart from wrapped ones.
    fn forward(&self, at: Place) -> Option<(Place, bool)> {
        self.step()?;
        let mut at = at;
        let mut new_line = false;
        loop {
            let row = self.terminal.line(at.line)?;
            if at.col + 1 < length(row) {
                at.col += 1;
            } else {
                new_line |= !row.wrapped;
                at = Place {
                    line: at.line + 1,
                    col: 0,
                };
                self.terminal.line(at.line)?;
            }
            if !self.is_filler(at) {
                return Some((at, new_line));
            }
        }
    }

    fn back(&self, at: Place) -> Option<(Place, bool)> {
        self.step()?;
        let mut at = at;
        let mut new_line = false;
        loop {
            if at.col > 0 {
                let end = self.terminal.line(at.line).map_or(0, length);
                at.col = (at.col - 1).min(end.saturating_sub(1));
            } else {
                at.line = at.line.checked_sub(1)?;
                let row = self.terminal.line(at.line)?;
                new_line |= !row.wrapped;
                at.col = length(row).saturating_sub(1);
            }
            if !self.is_filler(at) {
                return Some((at, new_line));
            }
        }
    }

    /// Part of the character before it, or nothing at all.
    fn is_filler(&self, at: Place) -> bool {
        let cell = self
            .terminal
            .line(at.line)
            .and_then(|row| row.cells.get(at.col));
        cell.is_some_and(|cell| {
            cell.flags.contains(Flags::WIDE_SPACER) || cell.flags.contains(Flags::WRAP_PAD)
        })
    }

    fn next_word(&self, from: Place, any: bool) -> Place {
        let mut at = from;
        let mut before = Class::of(self.char(at), any);
        while let Some((next, new_line)) = self.forward(at) {
            at = next;
            let class = Class::of(self.char(at), any);
            let starts = class != Class::Blank && (new_line || class != before);
            if starts || new_line && self.is_empty(at.line) {
                break;
            }
            before = class;
        }
        at
    }

    fn word_end(&self, from: Place, any: bool) -> Place {
        let mut at = from;
        loop {
            let Some((next, _)) = self.forward(at) else {
                return from;
            };
            at = next;
            if Class::of(self.char(at), any) != Class::Blank {
                break;
            }
        }
        let class = Class::of(self.char(at), any);
        while let Some((next, false)) = self.forward(at)
            && Class::of(self.char(next), any) == class
        {
            at = next;
        }
        at
    }

    fn word_start(&self, from: Place, any: bool) -> Place {
        let mut at = from;
        loop {
            let Some((next, new_line)) = self.back(at) else {
                return at;
            };
            at = next;
            if new_line && self.is_empty(at.line) {
                return at;
            }
            if Class::of(self.char(at), any) != Class::Blank {
                break;
            }
        }
        let class = Class::of(self.char(at), any);
        while let Some((next, false)) = self.back(at)
            && Class::of(self.char(next), any) == class
        {
            at = next;
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::input::keyboard::Special;
    use crate::term::{ReportedColors, Size};

    fn terminal(cols: usize, rows: usize, text: &str) -> Terminal {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(cols, rows), 1000, colors);
        terminal.feed(text.replace('\n', "\r\n").as_bytes());
        terminal
    }

    /// Presses keys: `^x` is Ctrl and x, `<` is Escape.
    fn press(selecting: &mut Selecting, terminal: &mut Terminal, keys: &str) -> Outcome {
        let mut outcome = Outcome::Moved;
        let mut ctrl = false;
        for key in keys.chars() {
            if key == '^' && !ctrl {
                ctrl = true;
                continue;
            }
            let mods = Modifiers {
                ctrl,
                ..Modifiers::default()
            };
            ctrl = false;
            let text = key.to_string();
            let key = match key {
                '<' => Key::Special(Special::Escape),
                _ => Key::Text(&text),
            };
            outcome = selecting.press(key, mods, terminal);
        }
        outcome
    }

    /// Line and column after these keys, from the top left corner.
    fn after(text: &str, keys: &str) -> (u64, usize) {
        let mut terminal = terminal(20, 6, text);
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "gg0");
        press(&mut selecting, &mut terminal, keys);
        (selecting.place().line, selecting.place().col)
    }

    /// What is copied after these keys, from the top left corner.
    fn copied(text: &str, keys: &str) -> String {
        let mut terminal = terminal(20, 6, text);
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "gg0");
        match press(&mut selecting, &mut terminal, keys) {
            Outcome::Copy(text) => text,
            other => panic!("nothing copied but {other:?}"),
        }
    }

    #[test]
    fn it_starts_at_the_cursor() {
        let terminal = terminal(20, 6, "one\ntwo");
        let place = Selecting::new(&terminal).place();
        assert_eq!((place.line, place.col), (1, 3));
    }

    #[test]
    fn single_steps() {
        let text = "abc\nde\nfghij";
        for (keys, place) in [
            ("l", (0, 1)),
            ("3l", (0, 3)),
            ("99l", (0, 19)),
            ("h", (0, 0)),
            ("j", (1, 0)),
            ("lljj", (2, 2)),
            ("2j", (2, 0)),
            ("2jk", (1, 0)),
            ("99k", (0, 0)),
            ("$", (0, 2)),
            ("$j", (1, 1)),
            ("$jj", (2, 4)),
            ("$0", (0, 0)),
            ("G", (5, 0)),
            ("2G", (1, 0)),
            ("Ggg", (0, 0)),
            ("5gg", (4, 0)),
            ("3vj", (1, 0)),
            ("3nj", (1, 0)),
            ("3ll0", (0, 0)),
            ("2v0", (0, 0)),
            ("3t<j", (1, 0)),
            ("L", (5, 0)),
            ("LH", (0, 0)),
            ("M", (2, 0)),
        ] {
            assert_eq!(after(text, keys), place, "{keys}");
        }
        assert_eq!(after("   x y", "$^^"), (0, 5), "Ctrl+^ is nothing");
    }

    #[test]
    fn the_first_character_of_a_line() {
        let mut terminal = terminal(20, 6, "   x y");
        let mut selecting = Selecting::new(&terminal);
        selecting.press(Key::Text("^"), Modifiers::default(), &mut terminal);
        assert_eq!(selecting.place().col, 3);
    }

    #[test]
    fn words() {
        let text = "ab cd.ef  /g-h\n\nnext";
        for (keys, place) in [
            ("w", (0, 3)),
            ("ww", (0, 5)),
            ("3w", (0, 6)),
            ("4w", (0, 10)),
            ("8w", (1, 0)),
            ("9w", (2, 0)),
            ("W", (0, 3)),
            ("WW", (0, 10)),
            ("3W", (1, 0)),
            ("e", (0, 1)),
            ("ee", (0, 4)),
            ("E", (0, 1)),
            ("EE", (0, 7)),
            ("$b", (0, 12)),
            ("$B", (0, 10)),
            ("9wb", (1, 0)),
            ("9wbb", (0, 13)),
            ("b", (0, 0)),
        ] {
            assert_eq!(after(text, keys), place, "{keys}");
        }
    }

    #[test]
    fn words_go_on_in_wrapped_lines() {
        let text = format!("{}cd next", "a".repeat(20));
        assert_eq!(after(&text, "e"), (1, 1));
        assert_eq!(after(&text, "w"), (1, 3));
        assert_eq!(after(&text, "wb"), (0, 0));
    }

    /// There are no spaces between words, but the scripts differ.
    #[test]
    fn words_of_chinese_and_japanese() {
        let text = "漢字かなカナabc";
        assert_eq!(after(text, "w"), (0, 4));
        assert_eq!(after(text, "ww"), (0, 8));
        assert_eq!(after(text, "www"), (0, 12));
        assert_eq!(after(text, "e"), (0, 2));
        assert_eq!(after(text, "l"), (0, 2), "never inside of a character");
        assert_eq!(after(text, "llh"), (0, 2));
        assert_eq!(copied(text, "vwhy"), "漢字");
    }

    #[test]
    fn finding_a_character() {
        let text = "a.b.c.d";
        for (keys, place) in [
            ("t.", (0, 0)),
            ("tb", (0, 1)),
            ("2t.", (0, 2)),
            ("t.;", (0, 2)),
            ("t.;;", (0, 4)),
            ("$Tb", (0, 3)),
            ("$T.", (0, 6)),
            ("$T.;", (0, 4)),
            ("tx", (0, 0)),
            ("9t.", (0, 0)),
            ("t<l", (0, 1)),
        ] {
            assert_eq!(after(text, keys), place, "{keys}");
        }
    }

    #[test]
    fn paragraphs() {
        let text = "a\nb\n\nc\n\nd";
        assert_eq!(after(text, "}"), (2, 0));
        assert_eq!(after(text, "}}"), (4, 0));
        assert_eq!(after(text, "2}{"), (2, 0));
        assert_eq!(after(text, "9{"), (0, 0));
    }

    #[test]
    fn copying() {
        let text = "one two\nthree\n  four";
        for (keys, copy) in [
            ("vey", "one"),
            ("v$y", "one two"),
            ("wvjy", "two\nthree"),
            ("jvky", "one two\nt"),
            ("Vy", "one two"),
            ("jVky", "one two\nthree"),
            ("lVjy", "one two\nthree"),
            ("^vjly", "on\nth"),
            ("ll^vjhhy", "one\nthr"),
            ("vVy", "one two"),
            ("vlloly", "ne"),
        ] {
            assert_eq!(copied(text, keys).trim_end(), copy, "{keys}");
        }
    }

    #[test]
    fn copying_ends_the_selection_but_not_the_mode() {
        let mut terminal = terminal(20, 3, "word");
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "0ve");
        assert_eq!(terminal.selected_text().as_deref(), Some("word"));
        let outcome = press(&mut selecting, &mut terminal, "y");
        assert_eq!(outcome, Outcome::Copy("word".into()));
        assert_eq!(terminal.selection(), None);
        let outcome = press(&mut selecting, &mut terminal, "y");
        assert_eq!(outcome, Outcome::Moved, "nothing is selected");
    }

    #[test]
    fn leaving() {
        let mut terminal = terminal(20, 3, "word");
        let mut selecting = Selecting::new(&terminal);
        assert_eq!(press(&mut selecting, &mut terminal, "v<"), Outcome::Moved);
        assert_eq!(terminal.selection(), None, "first only the selection ends");
        for keys in ["<", "q", "i", "^c"] {
            assert_eq!(press(&mut selecting, &mut terminal, keys), Outcome::Leave);
        }
        assert_eq!(press(&mut selecting, &mut terminal, "2<"), Outcome::Moved);
        assert_eq!(press(&mut selecting, &mut terminal, "vv"), Outcome::Moved);
        assert_eq!(terminal.selection(), None, "the same key ends it too");
    }

    #[test]
    fn what_the_window_does() {
        let mut terminal = terminal(40, 3, "see https://example.org/a now");
        let mut selecting = Selecting::new(&terminal);
        for (keys, outcome) in [
            ("/", Outcome::Search { up: false }),
            ("?", Outcome::Search { up: true }),
            ("n", Outcome::Next { reverse: false }),
            ("N", Outcome::Next { reverse: true }),
            ("f", Outcome::Labels { copy: true }),
            ("F", Outcome::Labels { copy: false }),
            ("0o", Outcome::Moved),
            ("0w\r", Outcome::Moved),
        ] {
            assert_eq!(press(&mut selecting, &mut terminal, keys), outcome);
        }
        let enter = Key::Special(Special::Enter);
        let outcome = selecting.press(enter, Modifiers::default(), &mut terminal);
        assert_eq!(outcome, Outcome::Open);
    }

    #[test]
    fn the_view_follows() {
        let text: Vec<String> = (0..30).map(|line| line.to_string()).collect();
        let mut terminal = terminal(20, 10, &text.join("\n"));
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "9k");
        assert_eq!(terminal.view_line(0), 20);
        press(&mut selecting, &mut terminal, "k");
        assert_eq!(terminal.view_line(0), 19, "only as far as needed");
        press(&mut selecting, &mut terminal, "^u");
        assert_eq!((selecting.place().line, terminal.view_line(0)), (14, 14));
        press(&mut selecting, &mut terminal, "^f");
        assert_eq!((selecting.place().line, terminal.view_line(0)), (24, 15));
        press(&mut selecting, &mut terminal, "gg");
        assert_eq!(terminal.view_line(0), 0);
        press(&mut selecting, &mut terminal, "G");
        assert_eq!(terminal.view_offset(), 0);
    }

    #[test]
    fn scrolling_takes_the_cursor_along() {
        let text: Vec<String> = (0..30).map(|line| line.to_string()).collect();
        let mut terminal = terminal(20, 10, &text.join("\n"));
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "v");
        terminal.scroll_view(5);
        selecting.stay_in_view(&mut terminal);
        assert_eq!((selecting.place().line, terminal.view_line(0)), (24, 15));
        assert!(terminal.is_selected(25, 0));
        // Output does not move the text away.
        terminal.feed(b"\r\nmore\r\nmore");
        selecting.follow(&mut terminal);
        assert_eq!((selecting.place().line, terminal.view_line(0)), (24, 15));
    }

    /// Shortened to a place in the text, when the size changes.
    fn resize(selecting: &mut Selecting, terminal: &mut Terminal, cols: usize, rows: usize) {
        terminal.resize_with(Size::new(cols, rows), selecting.places());
        selecting.restore(terminal);
    }

    #[test]
    fn another_width_keeps_the_selected_text() {
        let text = format!("{}\n{}\ntarget", "x".repeat(35), "y".repeat(35));
        let mut terminal = terminal(20, 6, &text);
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "0ve");
        for (cols, rows) in [(10, 6), (50, 6), (7, 3), (20, 6)] {
            resize(&mut selecting, &mut terminal, cols, rows);
            assert_eq!(terminal.selected_text().as_deref(), Some("target"));
        }
    }

    #[test]
    fn another_height_keeps_the_place_on_the_alternate_screen() {
        let mut terminal = terminal(20, 6, "\x1b[?1049h\x1b[Ha\nb\nc\nd\ntarget");
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "0ve");
        resize(&mut selecting, &mut terminal, 20, 3);
        assert_eq!(terminal.selected_text().as_deref(), Some("target"));
    }

    #[test]
    fn replaced_text_is_not_selected() {
        let mut terminal = terminal(20, 3, "good");
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "0ve");
        terminal.feed(b"\revil");
        selecting.follow(&mut terminal);
        assert_eq!(press(&mut selecting, &mut terminal, "y"), Outcome::Moved);
    }

    #[test]
    fn what_is_left_of_the_text_stays_selected() {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(20, 2), 2, colors);
        terminal.feed(b"1\r\nfirst\r\nsecond\r\nthird");
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "gg0jllvjll");
        assert_eq!(terminal.selected_text().as_deref(), Some("rst\nsecon"));
        terminal.feed(b"\r\n5\r\n6");
        selecting.follow(&mut terminal);
        assert_eq!(terminal.selected_text().as_deref(), Some("secon"));
    }

    #[test]
    fn special_keys_are_not_characters_to_find() {
        let mut terminal = terminal(20, 3, "a h h");
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "0llt");
        let left = Key::Special(Special::Left);
        selecting.press(left, Modifiers::default(), &mut terminal);
        assert_eq!(selecting.place().col, 1);
    }

    /// A program can prepare a line like this.
    #[test]
    fn an_endless_line_does_not_stop_the_window() {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(100, 3), 10_000, colors);
        terminal.feed("x".repeat(1_000_000).as_bytes());
        let mut selecting = Selecting::new(&terminal);
        for keys in ["ggtz", "gge", "ggw", "G99999b"] {
            press(&mut selecting, &mut terminal, keys);
        }
        // The walk itself is limited.
        let text = Text::new(&terminal);
        let mut at = Place {
            line: terminal.lines().start() + 1,
            col: 0,
        };
        let steps = std::iter::from_fn(|| {
            at = text.forward(at)?.0;
            Some(())
        });
        assert_eq!(steps.count(), MAX_WALK);
    }

    #[test]
    fn another_screen_ends_the_selection() {
        let mut terminal = terminal(20, 3, "word");
        let mut selecting = Selecting::new(&terminal);
        press(&mut selecting, &mut terminal, "0ve");
        terminal.feed(b"\x1b[?1049h");
        selecting.follow(&mut terminal);
        assert_eq!(terminal.selection(), None);
    }

    #[test]
    fn following_without_a_change_is_no_change() {
        let mut terminal = terminal(20, 3, "a word\nb");
        let mut selecting = Selecting::new(&terminal);
        for keys in ["ggv", "l", "^v", "V"] {
            press(&mut selecting, &mut terminal, keys);
            terminal.take_dirty();
            selecting.follow(&mut terminal);
            assert!(!terminal.take_dirty(), "it would be drawn for ever");
        }
    }

    proptest! {
        #[test]
        fn the_cursor_stays_in_the_text(
            text in "[ab .漢か\n]{0,80}",
            steps in prop::collection::vec(
                ("([hjklwbeWBE0$GHMLvVoyfFtT;,{}a1-9漢]|gg|\\^[udfbv]|<){1,6}", 1..30usize, 1..8usize,
                    "[a漢\n]{0,40}"),
                1..8,
            ),
        ) {
            let mut terminal = terminal(20, 5, &text);
            let mut selecting = Selecting::new(&terminal);
            for (keys, cols, rows, output) in steps {
                press(&mut selecting, &mut terminal, &keys);
                let place = selecting.place();
                prop_assert!(terminal.lines().contains(&place.line));
                prop_assert!(place.col < terminal.size().cols());
                terminal.resize(Size::new(cols, rows));
                terminal.feed(output.as_bytes());
                selecting.follow(&mut terminal);
                let place = selecting.place();
                let top = terminal.view_line(0);
                prop_assert!((top..top + rows as u64).contains(&place.line));
                prop_assert!(place.col < terminal.size().cols());
            }
        }
    }
}
