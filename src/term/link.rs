//! Addresses in the text that can be opened.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use super::cell::{Cell, Flags};
use super::grid::Grid;
use super::selection::Span;

/// Longer ones are not made by people or programs with good intentions.
const MAX_LENGTH: usize = 2048;
/// All addresses of a terminal together.
const MAX_BYTES: usize = 32 << 20;

/// What may be opened. Programs choose the address, so nothing that could start something on
/// this computer, such as files.
const SCHEMES: [&str; 3] = ["https://", "http://", "mailto:"];

/// An address and the cells that show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub address: Arc<str>,
    pub span: Span,
}

impl Link {
    /// The address in `cols` columns. If it is too long, the part that says whose it is stays.
    pub fn shown(&self, cols: usize) -> String {
        let (address, room) = (&*self.address, cols.saturating_sub(1));
        // All of them are ASCII.
        if address.len() <= cols {
            return address.to_owned();
        }
        let owner = owner(address).map_or(address.len(), |owner| owner.end);
        if owner <= room {
            format!("{}…", &address[..room])
        } else {
            format!("…{}", &address[owner - room..owner])
        }
    }
}

/// Where the address says who it belongs to: the host, or who gets a message.
fn owner(address: &str) -> Option<Range<usize>> {
    let start = address.find("://").map(|at| at + 3);
    let start = start.or_else(|| address.find(':').map(|at| at + 1))?;
    let end = address[start..].find(['/', '?', '#']);
    Some(start..end.map_or(address.len(), |end| start + end))
}

/// Whether an address can be opened without doing or pretending something else.
fn is_fine(address: &str) -> bool {
    if address.len() > MAX_LENGTH
        // Browsers read a backslash as a slash.
        || !address.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'\\')
    {
        return false;
    }
    let starts = |scheme: &&str| {
        let start = address.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    let Some(scheme) = SCHEMES.iter().find(|scheme| starts(scheme)) else {
        return false;
    };
    let Some(owner) = owner(address).filter(|owner| !owner.is_empty()) else {
        return false;
    };
    if *scheme != "mailto:" {
        // A name before the host looks as if it was the host.
        return !address[owner].contains('@');
    }
    // Nothing but who gets it: some mail programs attach files if the address says so, and the
    // programs in between have their own ideas of how it is separated.
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"@._+-".contains(&byte);
    address[owner.start..].bytes().all(plain)
}

/// The addresses that programs set for text. Equal ones are kept once.
#[derive(Debug, Default)]
pub(super) struct Store {
    known: HashSet<Arc<str>>,
    bytes: usize,
    /// How many new ones are refused before looking for unused ones again.
    pause: usize,
}

impl Store {
    /// The address for the following text. Nothing if it cannot be opened, or if the text that
    /// is still there has too many of them.
    pub fn add(&mut self, address: &str) -> Option<Arc<str>> {
        if let Some(known) = self.known.get(address) {
            return Some(Arc::clone(known));
        }
        if !is_fine(address) {
            return None;
        }
        if self.bytes >= MAX_BYTES {
            if self.pause > 0 {
                self.pause -= 1;
                return None;
            }
            self.known.retain(|address| Arc::strong_count(address) > 1);
            self.bytes = self.known.iter().map(|address| cost(address)).sum();
            if self.bytes > MAX_BYTES / 2 {
                // Looking takes time, so not for each of them.
                self.pause = self.known.len() / 16;
            }
            if self.bytes >= MAX_BYTES {
                return None;
            }
        }
        let address: Arc<str> = address.into();
        self.bytes += cost(&address);
        self.known.insert(Arc::clone(&address));
        Some(address)
    }
}

/// Memory for one address.
fn cost(address: &str) -> usize {
    address.len() + 64
}

/// The link at a cell: one that the program made, or an address in the text.
pub(super) fn at(grid: &Grid, line: u64, col: usize) -> Option<Link> {
    let cell = grid.line(line)?.cells.get(col)?;
    if let Some(address) = cell.link() {
        let same = |line: u64, col: usize| {
            let cell = grid.line(line).and_then(|row| row.cells.get(col));
            let link = cell.and_then(|cell| cell.link());
            link.is_some_and(|link| Arc::ptr_eq(link, address))
        };
        let (cells, _) = around(grid, (line, col), same);
        return Some(Link {
            address: Arc::clone(address),
            span: span(&cells)?,
        });
    }
    let in_address = |line: u64, col: usize| {
        let cell = grid.line(line).and_then(|row| row.cells.get(col));
        cell.is_some_and(is_part)
    };
    let (cells, here) = around(grid, (line, col), in_address);
    let text: String = cells
        .iter()
        .filter_map(|(line, col)| character(grid, *line, *col))
        .collect();
    // Every character is one byte, and one cell.
    let found = find(&text)
        .into_iter()
        .find(|range| range.contains(&here))?;
    let address = &text[found.clone()];
    Some(Link {
        address: is_fine(address).then(|| address.into())?,
        span: span(&cells[found])?,
    })
}

/// Where addresses are in characters that can be part of one. Some may not be fine.
fn find(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        let Some(scheme) = SCHEMES.iter().find(|scheme| rest.starts_with(**scheme)) else {
            start += 1;
            continue;
        };
        // An address may contain another one.
        let end = before_bracket(rest);
        let address = without_punctuation(&rest[..end]);
        if address.starts_with(scheme) && address.len() > scheme.len() {
            found.push(start..start + address.len());
        }
        start += end.max(1);
    }
    found
}

/// The addresses in a line of text that can be opened, by the index of its cells.
pub(super) fn in_cells(cells: &[&Cell]) -> Vec<(Range<usize>, Arc<str>)> {
    let mut found = Vec::new();
    let mut start = 0;
    for run in cells.chunk_by(|a, b| is_part(a) == is_part(b)) {
        let text: String = run.iter().map(|cell| cell.c).collect();
        // Everything that is not part of an address may be longer than a byte.
        if is_part(run[0]) {
            let addresses = find(&text).into_iter();
            let addresses = addresses.filter(|range| is_fine(&text[range.clone()]));
            found.extend(addresses.map(|range| {
                let address = text[range.clone()].into();
                (start + range.start..start + range.end, address)
            }));
        }
        start += run.len();
    }
    found
}

fn character(grid: &Grid, line: u64, col: usize) -> Option<char> {
    Some(grid.line(line)?.cells.get(col)?.c)
}

/// Digits with two columns are emoji.
fn is_part(cell: &Cell) -> bool {
    is_address(cell.c) && !cell.flags.contains(Flags::WIDE)
}

/// Chinese and Japanese text follows addresses without a space, so only ASCII counts.
fn is_address(c: char) -> bool {
    c.is_ascii_graphic() && !"<>\"`{}|\\^".contains(c)
}

/// Length of the text before a bracket that closes one before the text, as in Markdown.
fn before_bracket(text: &str) -> usize {
    let (mut round, mut square) = (0, 0);
    for (index, byte) in text.bytes().enumerate() {
        let open = match byte {
            b'(' | b')' => &mut round,
            b'[' | b']' => &mut square,
            _ => continue,
        };
        *open += if matches!(byte, b'(' | b'[') { 1 } else { -1 };
        if *open < 0 {
            return index;
        }
    }
    text.len()
}

/// What ends a sentence or closes a bracket is not part of the address.
fn without_punctuation(mut text: &str) -> &str {
    while let Some(last) = text.chars().next_back() {
        let closes = |open: char| text.matches(last).count() > text.matches(open).count();
        let drop = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' => true,
            ')' => closes('('),
            ']' => closes('['),
            _ => false,
        };
        if !drop {
            break;
        }
        text = &text[..text.len() - 1];
    }
    text
}

fn span(cells: &[(u64, usize)]) -> Option<Span> {
    let (line, col) = *cells.last()?;
    Some(Span {
        start: *cells.first()?,
        end: (line, col + 1),
    })
}

/// The cells around one that belong to it, over the ends of lines that continue, and the index
/// of that one.
fn around(
    grid: &Grid,
    at: (u64, usize),
    belongs: impl Fn(u64, usize) -> bool,
) -> (Vec<(u64, usize)>, usize) {
    if !belongs(at.0, at.1) {
        return (Vec::new(), 0);
    }
    let before = |(line, col): (u64, usize)| match col.checked_sub(1) {
        Some(col) => Some((line, col)),
        None => {
            let previous = line.checked_sub(1)?;
            let row = grid.line(previous).filter(|row| row.wrapped)?;
            Some((previous, row.cells.len().checked_sub(1)?))
        }
    };
    let after = |(line, col): (u64, usize)| {
        let row = grid.line(line)?;
        if col + 1 < row.cells.len() {
            Some((line, col + 1))
        } else {
            row.wrapped.then_some((line + 1, 0))
        }
    };
    let pad = |(line, col): &(u64, usize)| {
        let cell = grid.line(*line).and_then(|row| row.cells.get(*col));
        cell.is_some_and(|cell| cell.flags.contains(Flags::WRAP_PAD))
    };
    let walk = |step: &dyn Fn((u64, usize)) -> Option<(u64, usize)>| {
        let steps = std::iter::successors(step(at), |at| step(*at));
        let steps = steps.filter(|at| !pad(at)).take(MAX_LENGTH);
        steps
            .take_while(|(line, col)| belongs(*line, *col))
            .collect::<Vec<_>>()
    };
    let mut cells = walk(&before);
    cells.reverse();
    let here = cells.len();
    cells.push(at);
    cells.extend(walk(&after));
    (cells, here)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::{Point, ReportedColors, Size, Terminal};

    fn terminal(cols: usize, text: &str) -> Terminal {
        let colors = ReportedColors {
            foreground: [255; 3],
            background: [0; 3],
        };
        let mut terminal = Terminal::new(Size::new(cols, 6), 100, colors);
        terminal.feed(text.as_bytes());
        terminal
    }

    /// The link at a column of the first row: its address and the columns it covers there.
    fn link(text: &str, col: usize) -> Option<(String, usize, usize)> {
        let link = terminal(80, text).link_at(Point { row: 0, col })?;
        Some((link.address.to_string(), link.span.start.1, link.span.end.1))
    }

    #[test]
    fn addresses_in_text() {
        let found = |address: &str, from, to| Some((address.to_owned(), from, to));
        let text = "see https://a.org/x?y=1#z, or";
        for col in [4, 10, 24] {
            assert_eq!(link(text, col), found("https://a.org/x?y=1#z", 4, 25));
        }
        for col in [0, 3, 25, 27, 79] {
            assert_eq!(link(text, col), None, "{col}");
        }
        assert_eq!(
            link("(http://a.b/c_(d)).", 5),
            found("http://a.b/c_(d)", 1, 17)
        );
        assert_eq!(
            link("见https://a.b/c更多", 5),
            found("https://a.b/c", 2, 15)
        );
        assert_eq!(link("mailto:a@b.c", 0), found("mailto:a@b.c", 0, 12));
        assert_eq!(
            link("x=http://a.b,http://c.d", 5),
            found("http://a.b,http://c.d", 2, 23)
        );
        for other in [
            "https://",
            "file:///etc/passwd",
            "a.org",
            "javascript:alert(1)",
        ] {
            assert_eq!(link(other, 2), None, "{other}");
        }
    }

    #[test]
    fn addresses_in_addresses_belong_to_them() {
        let text = "https://web.example/2020/https://a.org/x?mailto:b";
        for col in [0, 10, 26, 30, 42, 48] {
            assert_eq!(link(text, col), Some((text.into(), 0, text.len())), "{col}");
        }
    }

    #[test]
    fn markdown_has_two_addresses() {
        let text = "[https://a.org/x](https://b.org/y(1)).";
        for (col, from, to) in [(1, 1, 16), (15, 1, 16), (18, 18, 36), (35, 18, 36)] {
            assert_eq!(link(text, col), Some((text[from..to].into(), from, to)));
        }
        for col in [0, 16, 17, 36, 37] {
            assert_eq!(link(text, col), None, "{col}");
        }
    }

    /// Some look as if they lead somewhere else, others do more than opening a page.
    #[test]
    fn deceptive_addresses_are_refused() {
        let set = |address: &str| link(&format!("\x1b]8;;{address}\x1b\\a"), 0).is_some();
        for bad in [
            "https://good.example@evil.example/",
            "https://evil.example\\@good.example/",
            "https:///evil.example",
            "https://",
            "https://?x",
            "mailto:",
            "mailto:a@b?attach=/etc/passwd",
            "mailto:a@b?subject=x&Attachment=/etc/passwd",
            "mailto:a@b?subject=x;attach=/etc/passwd",
            "mailto:a@b?%61ttach=/etc/passwd",
            "mailto:a@b&attach=/etc/passwd",
            "mailto:a@b?body=x,attachment=/etc/passwd",
            "mailto:a@b'",
        ] {
            assert!(!set(bad), "{bad}");
        }
        for good in [
            "https://blog.example/@somebody",
            "https://a.example?q=@",
            "https://a.example:8080/",
            "mailto:a@b",
            "mailto:First.Last+tag@b-c.d",
        ] {
            assert!(set(good), "{good}");
        }
    }

    #[test]
    fn long_addresses_show_whose_they_are() {
        let shown = |address: &str, cols| {
            let span = crate::term::Span {
                start: (0, 0),
                end: (0, 1),
            };
            let address = address.into();
            super::Link { address, span }.shown(cols)
        };
        assert_eq!(shown("https://a.b/c", 13), "https://a.b/c");
        assert_eq!(shown("https://a.b/c", 12), "https://a.b…");
        assert_eq!(
            shown("https://a.b/?https://good.example/", 15),
            "https://a.b/?h…"
        );
        assert_eq!(
            shown("https://good.example.evil.example/x", 16),
            "…le.evil.example"
        );
        assert_eq!(
            shown("https://good.example.evil.example", 14),
            "….evil.example"
        );
        assert_eq!(shown("https://a.b/c", 1), "…");
        assert_eq!(shown("https://a.b/c", 0), "…");
    }

    /// The history keeps its addresses when a program resets the terminal.
    #[test]
    fn resets_do_not_lift_the_limit() {
        let mut term = terminal(2, "");
        term.state.links.bytes = super::MAX_BYTES - 10;
        term.state
            .links
            .known
            .insert("kept".repeat(super::MAX_BYTES / 4).as_str().into());
        let kept = term.state.links.known.iter().next().cloned();
        term.feed(b"\x1bc\x1b]8;;https://a.b\x1b\\1\x1b]8;;https://c.d\x1b\\2");
        assert!(kept.is_some());
        assert!(term.link_at(Point { row: 0, col: 0 }).is_some());
        assert_eq!(term.link_at(Point { row: 0, col: 1 }), None);
    }

    #[test]
    fn addresses_cannot_use_endless_memory() {
        let mut store = super::Store::default();
        let address = |n: usize| format!("https://a.b/{n:0>2000}");
        let count = 2 * super::MAX_BYTES / 2000;
        let mut kept: Vec<_> = (0..count).filter_map(|n| store.add(&address(n))).collect();
        assert!(kept.len() < count * 6 / 10, "{}", kept.len());
        assert!(kept.len() > count * 4 / 10, "{}", kept.len());
        // Known ones cost nothing.
        assert!(store.add(&address(0)).is_some());
        // There is room again when the text is gone.
        kept.clear();
        let again = (0..count).filter(|n| store.add(&address(count + n)).is_some());
        assert!(again.count() > count * 9 / 10);
    }

    #[test]
    fn addresses_continue_on_the_next_row() {
        let mut term = terminal(10, "https://example.org/long x");
        let address = "https://example.org/long";
        for (row, col) in [(0, 0), (1, 5), (2, 3)] {
            let link = term.link_at(Point { row, col }).unwrap();
            assert_eq!(&*link.address, address);
            assert_eq!((link.span.start, link.span.end), ((0, 0), (2, 4)));
        }
        term.feed(b"\x1b[2J\x1b[Hhttp://a.b\r\n/c");
        let link = term.link_at(Point { row: 0, col: 4 }).unwrap();
        assert_eq!(&*link.address, "http://a.b", "separate lines");
    }

    #[test]
    fn links_made_by_programs() {
        let set = |address: &str| format!("\x1b]8;id=1;{address}\x1b\\");
        let text = format!("a {}中 doc{} b", set("https://x.y/z"), set(""));
        assert_eq!(link(&text, 3), Some(("https://x.y/z".into(), 2, 8)));
        assert_eq!(link(&text, 0), None);
        assert_eq!(link(&text, 9), None);
        // Colours are independent of it.
        let text = format!("{}a\x1b[0mb", set("HTTPS://x.y"));
        assert_eq!(link(&text, 0), Some(("HTTPS://x.y".into(), 0, 2)));
        for other in [
            "file:///bin/sh",
            "x",
            "https://a b",
            "https://中",
            "-https://a",
        ] {
            assert_eq!(link(&format!("{}a", set(other)), 0), None, "{other}");
        }
        let long = format!("https://{}", "a".repeat(3000));
        assert_eq!(link(&format!("{}a", set(&long)), 0), None);
        // A reset ends it.
        assert_eq!(link(&format!("{}\x1bcb", set("https://x.y")), 0), None);
    }

    proptest! {
        #[test]
        fn any_text_is_fine(text in "[a:/. h(中\r\n]{0,60}(https://)?[a-z).中]{0,30}", cols in 2usize..30) {
            let term = terminal(cols, &text);
            for row in 0..6 {
                for col in 0..cols {
                    if let Some(link) = term.link_at(Point { row, col }) {
                        prop_assert!(link.address.starts_with("http"));
                        prop_assert!(link.span.contains(term.view_line(row), col));
                    }
                }
            }
        }
    }
}
