//! Text selected by the user.

use super::cell::{Flags, Row};
use super::grid::Grid;

/// How a selection grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    Character,
    Word,
    Line,
}

/// A mouse position in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchor {
    /// Stable line number, see [`super::Terminal::view_line`].
    pub line: u64,
    pub col: usize,
    /// In the right half of the cell, i.e. behind the character.
    pub right_half: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Selection {
    kind: SelectionKind,
    start: Anchor,
    end: Anchor,
    /// Kept because finding the ends of a long word or line is slow and output asks for it
    /// all the time. The selection is dropped when the text in it changes.
    span: Option<Span>,
}

/// Selected cells: from `start` up to but excluding `end`, each a line and a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: (u64, usize),
    pub end: (u64, usize),
}

impl Span {
    pub fn contains(&self, line: u64, col: usize) -> bool {
        self.start <= (line, col) && (line, col) < self.end
    }

    fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

impl Selection {
    pub fn new(kind: SelectionKind, start: Anchor, end: Anchor, grid: &Grid) -> Self {
        let mut selection = Self {
            kind,
            start,
            end,
            span: None,
        };
        selection.span = selection.find_span(grid);
        selection
    }

    /// The same selection with another end.
    pub fn extended(&self, end: Anchor, grid: &Grid) -> Self {
        Self::new(self.kind, self.start, end, grid)
    }

    /// The selected cells, or nothing if the selection is empty.
    pub fn span(&self) -> Option<Span> {
        self.span
    }

    fn find_span(&self, grid: &Grid) -> Option<Span> {
        let (mut first, mut last) = (self.start, self.end);
        if (last.line, last.col, last.right_half) < (first.line, first.col, first.right_half) {
            std::mem::swap(&mut first, &mut last);
        }
        let span = match self.kind {
            SelectionKind::Character => {
                let boundary = |anchor: Anchor| {
                    let cells = grid.line(anchor.line).map_or(&[][..], |row| &row.cells);
                    let has = |col: usize, flag| {
                        cells.get(col).is_some_and(|cell| cell.flags.contains(flag))
                    };
                    // The two cells of a wide character behave like one wide cell.
                    if has(anchor.col, Flags::WIDE) {
                        anchor.col
                    } else if has(anchor.col, Flags::WIDE_SPACER) {
                        anchor.col + 1
                    } else {
                        anchor.col + usize::from(anchor.right_half)
                    }
                };
                Span {
                    start: (first.line, boundary(first)),
                    end: (last.line, boundary(last)),
                }
            }
            SelectionKind::Word => Span {
                start: word_start(grid, first.line, first.col),
                end: word_end(grid, last.line, last.col),
            },
            SelectionKind::Line => {
                let mut start = first.line;
                while start > 0 && continues(grid, start - 1) {
                    start -= 1;
                }
                let mut end = last.line;
                while continues(grid, end) {
                    end += 1;
                }
                Span {
                    start: (start, 0),
                    end: (end + 1, 0),
                }
            }
        };
        (!span.is_empty()).then_some(span)
    }

    pub fn text(&self, grid: &Grid) -> Option<String> {
        let span = self.span?;
        let mut out = String::new();
        for line in span.start.0..=span.end.0 {
            let from = if line == span.start.0 {
                span.start.1
            } else {
                0
            };
            let to = if line == span.end.0 {
                span.end.1
            } else {
                usize::MAX
            };
            if to == 0 {
                break;
            }
            let Some(row) = grid.line(line) else {
                continue;
            };
            let to = to.min(row.cells.len());
            let start = out.len();
            super::push_text(&row.cells[from.min(to)..to], &mut out);
            if row.wrapped {
                continue;
            }
            let kept = out[start..].trim_end_matches(' ').len();
            out.truncate(start + kept);
            if line != span.end.0 {
                out.push('\n');
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

fn continues(grid: &Grid, line: u64) -> bool {
    grid.line(line).is_some_and(|row| row.wrapped)
}

fn is_word(row: &Row, col: usize) -> bool {
    row.cells.get(col).is_some_and(|cell| {
        // Includes what usually appears in paths and addresses.
        cell.flags.contains(Flags::WIDE_SPACER)
            || cell.flags.contains(Flags::WRAP_PAD)
            || cell.c.is_alphanumeric()
            || "_-./~:?&=%+#@".contains(cell.c)
    })
}

fn word_start(grid: &Grid, mut line: u64, mut col: usize) -> (u64, usize) {
    let Some(mut row) = grid.line(line) else {
        return (line, col);
    };
    if !is_word(row, col) {
        return (line, col);
    }
    loop {
        if col > 0 {
            if !is_word(row, col - 1) {
                return (line, col);
            }
            col -= 1;
        } else {
            let previous = line.checked_sub(1).and_then(|line| grid.line(line));
            match previous {
                Some(previous)
                    if previous.wrapped && is_word(previous, previous.cells.len() - 1) =>
                {
                    line -= 1;
                    row = previous;
                    col = previous.cells.len() - 1;
                }
                _ => return (line, col),
            }
        }
    }
}

fn word_end(grid: &Grid, mut line: u64, mut col: usize) -> (u64, usize) {
    let Some(mut row) = grid.line(line) else {
        return (line, col + 1);
    };
    if !is_word(row, col) {
        return (line, col + 1);
    }
    loop {
        if col + 1 < row.cells.len() {
            if !is_word(row, col + 1) {
                return (line, col + 1);
            }
            col += 1;
        } else {
            match grid.line(line + 1) {
                Some(next) if row.wrapped && is_word(next, 0) => {
                    line += 1;
                    row = next;
                    col = 0;
                }
                _ => return (line, col + 1),
            }
        }
    }
}
