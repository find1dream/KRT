//! Finds text on the screen and in the history.

use std::collections::VecDeque;
use std::iter::once;
use std::time::Instant;

use unicode_normalization::UnicodeNormalization;

use super::cell::{Cell, Flags};
use super::grid::Grid;
use super::selection::Span;

/// More is not needed.
const MAX_CHARS: usize = 200;
/// Lines that are looked at between two looks at the clock.
const LINES_AT_ONCE: usize = 64;

/// Where to look first. After the end of the text it goes on at the other one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seek {
    /// At the current match, then further up.
    Here,
    Up,
    Down,
}

/// A search in progress. It is done in parts, because the history can be very long.
///
/// The text is compared character by character in the direction of the search (the method of
/// Knuth, Morris and Pratt), so the time does not depend on what the text looks like.
#[derive(Debug)]
pub struct Search {
    /// In the order in which the characters are met.
    needle: Vec<char>,
    /// For each length of a partial match, the next shorter one that fits as well.
    shorter: Vec<usize>,
    /// Capital letters only matter if there are some in the text.
    exact: bool,
    up: bool,
    /// Where the search began: matches further up start before this.
    limit: (u64, usize),
    /// Next line to look at, and from which cell on when going down.
    at: (u64, usize),
    /// The end of the text was passed.
    again: bool,
    matched: usize,
    /// The cells of the last characters, as many as the text has.
    cells: VecDeque<((u64, usize), (u64, usize))>,
}

pub(super) enum Progress {
    More,
    Done(Option<Span>),
}

impl Search {
    /// `from` is where the current match starts.
    pub(super) fn new(grid: &Grid, text: &str, from: (u64, usize), seek: Seek) -> Self {
        let exact = text.chars().any(char::is_uppercase);
        let up = seek != Seek::Down;
        let chars = text.chars().filter(|c| !c.is_control()).nfc();
        let chars = chars.map(|c| if exact { c } else { lower(c) });
        let mut needle: Vec<char> = chars.take(MAX_CHARS).collect();
        // Every line has at least one character, apart from the one with the limit.
        let reach = needle.len() as u64 + 1;
        if up {
            needle.reverse();
        }
        let line = from.0.clamp(grid.first_line(), grid.last_line());
        Self {
            shorter: shorter(&needle),
            needle,
            exact,
            up,
            limit: (line, from.1.saturating_add(usize::from(seek != Seek::Up))),
            at: if up {
                // A match may go on below the line where it starts.
                ((line + reach).min(grid.last_line()), 0)
            } else {
                (line, from.1.saturating_add(1))
            },
            again: false,
            matched: 0,
            cells: VecDeque::new(),
        }
    }

    /// Looks further until something is found, everything was seen or the time is over. Text
    /// may be added in between.
    pub(super) fn advance(&mut self, grid: &Grid, until: Instant) -> Progress {
        if self.needle.is_empty() {
            return Progress::Done(None);
        }
        loop {
            for _ in 0..LINES_AT_ONCE {
                let (line, from) = self.at;
                if let Some(span) = self.line(grid, line, from) {
                    return Progress::Done(Some(span));
                }
                if !self.next_line(grid) {
                    return Progress::Done(None);
                }
            }
            if Instant::now() >= until {
                return Progress::More;
            }
        }
    }

    /// Returns whether there is another line to look at.
    fn next_line(&mut self, grid: &Grid) -> bool {
        let (first, last) = (grid.first_line(), grid.last_line());
        let line = self.at.0;
        let reach = self.needle.len() as u64 + 1;
        let (end, other_end, next) = if self.up {
            (line <= first, last, line.saturating_sub(1).min(last))
        } else {
            (line >= last, first, (line + 1).max(first))
        };
        self.at = (next, 0);
        if self.again {
            return if self.up {
                line > self.limit.0.max(first)
            } else {
                line < (self.limit.0 + reach).min(last)
            };
        }
        if end {
            self.again = true;
            self.at = (other_end, 0);
            self.matched = 0;
        }
        true
    }

    /// Goes through the characters of one line.
    fn line(&mut self, grid: &Grid, line: u64, from: usize) -> Option<Span> {
        let row = grid.line(line)?;
        // What is not connected to the line before does not belong to the same text.
        let connected = if self.up {
            row.wrapped
        } else {
            let before = line.checked_sub(1).and_then(|line| grid.line(line));
            before.is_some_and(|row| row.wrapped)
        };
        if !connected {
            self.matched = 0;
        }
        for index in from.min(row.cells.len())..row.cells.len() {
            let col = if self.up {
                row.cells.len() - 1 - index
            } else {
                index
            };
            let cell = &row.cells[col];
            // Not characters of their own.
            if cell.flags.contains(Flags::WIDE_SPACER) || cell.flags.contains(Flags::WRAP_PAD) {
                continue;
            }
            let width = 1 + usize::from(cell.flags.contains(Flags::WIDE));
            let cells = ((line, col), (line, col + width));
            let found = if cell.c.is_ascii() && cell.marks().next().is_none() {
                self.character(cell.c, cells)
            } else {
                let mut chars = characters(cell);
                if self.up {
                    chars.reverse();
                }
                // All of them, as the next cell continues after the last one.
                chars
                    .into_iter()
                    .fold(None, |found, c| self.character(c, cells).or(found))
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }

    fn character(&mut self, c: char, cells: ((u64, usize), (u64, usize))) -> Option<Span> {
        self.cells.push_back(cells);
        if self.cells.len() > self.needle.len() {
            self.cells.pop_front();
        }
        let c = if self.exact { c } else { lower(c) };
        while self.matched > 0 && self.needle[self.matched] != c {
            self.matched = self.shorter[self.matched - 1];
        }
        self.matched += usize::from(self.needle[self.matched] == c);
        if self.matched < self.needle.len() {
            return None;
        }
        self.matched = self.shorter[self.matched - 1];
        let (one, other) = (*self.cells.front()?, *self.cells.back()?);
        let (start, end) = if self.up {
            (other.0, one.1)
        } else {
            (one.0, other.1)
        };
        // Those after the limit come last.
        let skip = self.up && !self.again && start >= self.limit;
        (!skip).then_some(Span { start, end })
    }
}

/// What a cell shows, composed like the text that is looked for.
fn characters(cell: &Cell) -> Vec<char> {
    once(cell.c).chain(cell.marks()).nfc().collect()
}

fn shorter(needle: &[char]) -> Vec<usize> {
    let mut lengths = vec![0; needle.len()];
    let mut length = 0;
    for at in 1..needle.len() {
        while length > 0 && needle[at] != needle[length] {
            length = lengths[length - 1];
        }
        length += usize::from(needle[at] == needle[length]);
        lengths[at] = length;
    }
    lengths
}

fn lower(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    c.to_lowercase().next().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::{ReportedColors, Size, Terminal};
    use super::*;

    fn terminal(cols: usize, rows: usize, text: &str) -> Terminal {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(cols, rows), 1000, colors);
        terminal.feed(text.as_bytes());
        terminal
    }

    fn finish(terminal: &mut Terminal, mut search: Search) -> bool {
        // Always out of time.
        let past = Instant::now();
        loop {
            if let Some(found) = terminal.search(&mut search, past) {
                return found;
            }
        }
    }

    /// Line and column of the match.
    fn search(terminal: &mut Terminal, text: &str, seek: Seek) -> Option<(u64, usize)> {
        let search = terminal.start_search(text, seek);
        let found = finish(terminal, search);
        let selection = terminal.selection().map(|span| span.start);
        assert_eq!(found, selection.is_some());
        selection
    }

    #[test]
    fn walks_through_all_matches_and_starts_again() {
        let mut term = terminal(20, 3, "one two\r\none one\r\nthree\r\nfour");
        assert_eq!(search(&mut term, "one", Seek::Here), Some((1, 4)));
        assert_eq!(search(&mut term, "one", Seek::Here), Some((1, 4)));
        assert_eq!(search(&mut term, "one", Seek::Up), Some((1, 0)));
        assert_eq!(search(&mut term, "one", Seek::Up), Some((0, 0)));
        assert_eq!(term.view_offset(), 1, "it can be seen");
        assert_eq!(search(&mut term, "one", Seek::Up), Some((1, 4)));
        assert_eq!(search(&mut term, "one", Seek::Down), Some((0, 0)));
        assert_eq!(search(&mut term, "one", Seek::Down), Some((1, 0)));
        assert_eq!(search(&mut term, "none", Seek::Up), None);
        assert_eq!(search(&mut term, "", Seek::Up), None);
    }

    #[test]
    fn capital_letters_matter_if_there_are_some() {
        let mut term = terminal(20, 3, "Error\r\nerror");
        assert_eq!(search(&mut term, "error", Seek::Here), Some((1, 0)));
        assert_eq!(search(&mut term, "error", Seek::Up), Some((0, 0)));
        assert_eq!(search(&mut term, "Error", Seek::Here), Some((0, 0)));
        assert_eq!(search(&mut term, "Error", Seek::Up), Some((0, 0)));
    }

    #[test]
    fn finds_wrapped_and_wide_text() {
        let mut term = terminal(5, 4, "ab中文字cd\r\nxyz");
        assert_eq!(search(&mut term, "文字c", Seek::Here), Some((1, 0)));
        assert_eq!(term.selected_text().as_deref(), Some("文字c"));
        assert_eq!(search(&mut term, "中文", Seek::Here), Some((0, 2)));
        assert_eq!(term.selected_text().as_deref(), Some("中文"));
        // Separate lines do not belong together.
        assert_eq!(search(&mut term, "dx", Seek::Here), None);
    }

    #[test]
    fn accents_are_found_however_they_are_written() {
        for shown in ["un caf\u{e9} noir", "un cafe\u{301} noir"] {
            for wanted in ["caf\u{e9}", "cafe\u{301} n", "CAF\u{c9}", "\u{e9}"] {
                let mut term = terminal(20, 3, shown);
                let found = search(&mut term, &wanted.to_lowercase(), Seek::Here);
                assert!(found.is_some(), "{shown} {wanted}");
            }
            assert_eq!(
                search(&mut terminal(20, 3, shown), "cafe", Seek::Here),
                None
            );
        }
    }

    #[test]
    fn text_may_be_added_while_searching() {
        for seek in [Seek::Here, Seek::Down] {
            let mut term = terminal(10, 3, &["", "needle\r\n", ""].join(&"x\r\n".repeat(250)));
            let mut search = term.start_search("needle", seek);
            assert_eq!(term.search(&mut search, Instant::now()), None, "{seek:?}");
            // More than the history keeps, so that even the needle is gone.
            term.feed("y\r\n".repeat(2000).as_bytes());
            assert!(!finish(&mut term, search));
            let mut search = term.start_search("absent", seek);
            assert_eq!(term.search(&mut search, Instant::now()), None);
            term.resize(Size::new(4, 2));
            term.feed(b"\x1bc");
            assert!(!finish(&mut term, search));
        }
    }

    #[test]
    fn repetitive_text_is_not_slower() {
        let mut term = terminal(100, 3, &"a".repeat(90_000));
        let needle = "a".repeat(150) + "b";
        let start = Instant::now();
        for seek in [Seek::Here, Seek::Down] {
            assert_eq!(search(&mut term, &needle, seek), None);
        }
        // It took more than ten times as long when everything was compared again.
        assert!(start.elapsed().as_secs_f32() < 2.0, "{:?}", start.elapsed());
    }

    proptest! {
        /// Like the obvious way to do it.
        #[test]
        fn goes_to_the_next_one(
            text in "[ab\n]{0,60}",
            needle in "[ab]{1,4}",
            cols in 2usize..9,
            steps in prop::collection::vec(any::<bool>(), 1..12),
        ) {
            let mut term = terminal(cols, 4, &text.replace('\n', "\r\n"));
            let mut places = Vec::new();
            let mut first = 0;
            for line in text.split('\n') {
                let starts = (0..line.len()).filter(|at| line[*at..].starts_with(&needle));
                places.extend(starts.map(|at| (first + (at / cols) as u64, at % cols)));
                first += (line.len().max(1)).div_ceil(cols) as u64;
            }
            let mut at = places.last().copied();
            prop_assert_eq!(search(&mut term, &needle, Seek::Here), at);
            for down in steps {
                let Some(now) = at else { break };
                at = if down {
                    places.iter().find(|place| **place > now).or(places.first()).copied()
                } else {
                    places.iter().rfind(|place| **place < now).or(places.last()).copied()
                };
                let seek = if down { Seek::Down } else { Seek::Up };
                prop_assert_eq!(search(&mut term, &needle, seek), at);
                let here = search(&mut term, &needle, Seek::Here);
                prop_assert_eq!(here, at, "stays");
            }
        }

        /// Going up finds each place once, whatever the width of the window is.
        #[test]
        fn finds_everything(text in "[ab \n]{0,80}", needle in "[ab]{1,3}", cols in 2usize..12) {
            let mut term = terminal(cols, 4, &text.replace('\n', "\r\n"));
            let expected: usize = text
                .split('\n')
                .map(|line| (0..line.len()).filter(|at| line[*at..].starts_with(&needle)).count())
                .sum();
            let mut found = std::collections::HashSet::new();
            let mut seek = Seek::Here;
            while let Some(at) = search(&mut term, &needle, seek) {
                prop_assert_eq!(term.selected_text(), Some(needle.clone()));
                seek = Seek::Up;
                if !found.insert(at) {
                    break;
                }
            }
            prop_assert_eq!(found.len(), expected);
        }
    }
}
