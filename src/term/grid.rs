//! A screen of rows with optional scrollback.

use std::collections::VecDeque;
use std::ops::Range;

use super::Size;
use super::cell::{Cell, Color, Flags, Row};
use crate::graphics::placeholder;

/// Where the next character goes. Unlike a [`Point`] this can be behind the last column,
/// when the line is full but not wrapped yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Insertion {
    pub row: usize,
    pub col: usize,
}

/// A cell position on the screen, zero-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Point {
    pub row: usize,
    pub col: usize,
}

/// How many times more rows than the limit the history may have after rewrapping. They never
/// take more memory than the limit allows for full rows.
const MAX_REWRAP: usize = 4;

#[derive(Debug)]
pub struct Grid {
    size: Size,
    screen: VecDeque<Row>,
    history: VecDeque<Row>,
    history_limit: usize,
    /// More than the limit while long lines are wrapped into more rows, so that making the
    /// window narrow for a moment loses nothing.
    capacity: usize,
    /// Cells in the history.
    history_cells: usize,
    /// The widest this grid has been, which tells how many cells the limit stands for.
    widest: usize,
    /// Rows that ever left the history. Together with the position in history this gives
    /// every row a number that never changes while the row exists.
    evicted: u64,
}

impl Grid {
    pub fn new(size: Size, history_limit: usize) -> Self {
        Self {
            size,
            screen: (0..size.rows())
                .map(|_| Row::blank(size.cols(), Color::Default))
                .collect(),
            history: VecDeque::new(),
            history_limit,
            capacity: history_limit,
            history_cells: 0,
            widest: size.cols(),
            evicted: 0,
        }
    }

    pub fn row(&self, row: usize) -> &Row {
        &self.screen[row]
    }

    pub fn row_mut(&mut self, row: usize) -> &mut Row {
        &mut self.screen[row]
    }

    pub fn keeps_history(&self) -> bool {
        self.history_limit > 0
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Stable number of screen row `row`.
    pub fn line_number(&self, row: usize) -> u64 {
        self.evicted + (self.history.len() + row) as u64
    }

    /// Looks a row up by its stable number, in history or on the screen.
    pub fn line(&self, number: u64) -> Option<&Row> {
        let index = usize::try_from(number.checked_sub(self.evicted)?).ok()?;
        match index.checked_sub(self.history.len()) {
            None => self.history.get(index),
            Some(row) => self.screen.get(row),
        }
    }

    /// Number of the oldest line there is.
    pub fn first_line(&self) -> u64 {
        self.evicted
    }

    /// Number of the newest line, at the bottom of the screen.
    pub fn last_line(&self) -> u64 {
        self.line_number(self.screen.len() - 1)
    }

    /// Number of every line with text, in order.
    pub fn lines_with_text(&self) -> Vec<u64> {
        let rows = self.history.iter().chain(&self.screen);
        (self.evicted..)
            .zip(rows)
            .filter(|(_, row)| row.cells.iter().any(|cell| cell.c != ' '))
            .map(|(number, _)| number)
            .collect()
    }

    pub fn clear_history(&mut self) {
        self.evicted += self.history.len() as u64;
        self.history.clear();
        self.capacity = self.history_limit;
        self.history_cells = 0;
    }

    /// Moves `region` up by `count` rows, filling with blanks. Rows leaving the top of the
    /// screen enter the history. Returns how many did.
    pub fn scroll_up(&mut self, region: Range<usize>, count: usize, bg: Color) -> usize {
        let count = count.min(region.len());
        let keep = region.start == 0 && self.keeps_history();
        for _ in 0..count {
            let Some(mut row) = self.screen.remove(region.start) else {
                break;
            };
            if keep {
                // Wrapped rows keep their width so that reflow can join them. A copy has exactly
                // the size it needs; what is left of a shortened one could hardly be used again.
                let len = if row.wrapped {
                    row.cells.len()
                } else {
                    row.used()
                };
                self.push_history(Row {
                    cells: row.cells.drain(..len).collect(),
                    wrapped: row.wrapped,
                });
            }
            row.cells.clear();
            row.cells.resize(self.size.cols(), Cell::blank(bg));
            row.wrapped = false;
            self.screen.insert(region.end - 1, row);
        }
        if region.start == 0 && !self.keeps_history() {
            // Gone at once, so that lines keep their numbers here too.
            self.evicted += count as u64;
        }
        if keep { count } else { 0 }
    }

    /// Moves `region` down by `count` rows, filling with blanks.
    pub fn scroll_down(&mut self, region: Range<usize>, count: usize, bg: Color) {
        for _ in 0..count.min(region.len()) {
            let Some(mut row) = self.screen.remove(region.end - 1) else {
                break;
            };
            row.cells.fill(Cell::blank(bg));
            row.wrapped = false;
            self.screen.insert(region.start, row);
        }
    }

    fn push_history(&mut self, row: Row) {
        self.history_cells += row.cells.len();
        self.history.push_back(row);
        // One screen more, because rewrapping may push some of it into the history.
        let max_cells = (self.history_limit + self.size.rows()).saturating_mul(self.widest);
        while self.history.len() > self.capacity
            || (self.history.len() > self.history_limit && self.history_cells > max_cells)
        {
            let Some(old) = self.history.pop_front() else {
                break;
            };
            self.history_cells -= old.cells.len();
            self.evicted += 1;
        }
    }

    /// Changes the size by cropping or padding, without moving text between rows.
    /// Keeps row `cursor` visible and returns its new position.
    pub(super) fn crop(&mut self, size: Size, cursor: Insertion) -> Insertion {
        let drop_top = (cursor.row + 1).saturating_sub(size.rows());
        self.screen.drain(..drop_top);
        self.size = size;
        self.screen
            .resize_with(size.rows(), || Row::blank(size.cols(), Color::Default));
        for row in &mut self.screen {
            row.split_wide_at(size.cols());
            row.clear_pad();
            row.cells.resize(size.cols(), Cell::default());
        }
        Insertion {
            row: cursor.row - drop_top,
            col: cursor.col.min(size.cols()),
        }
    }

    /// Changes the size and rewraps long lines. Returns the new cursor position. `anchors`, a
    /// line number and a column each, move with the text they are in or behind.
    pub(super) fn reflow(
        &mut self,
        size: Size,
        cursor: Insertion,
        anchors: &mut [(u64, usize)],
    ) -> Insertion {
        let numbered_from = self.evicted;
        // Sorted by line, to go through them along with the rows.
        let mut order: Vec<usize> = (0..anchors.len()).collect();
        order.sort_unstable_by_key(|index| anchors[*index].0);
        let mut order = order.into_iter().peekable();
        // Anchors in the line that is being joined: index, offset, columns behind the text.
        let mut pending: Vec<(usize, usize, usize)> = Vec::new();
        let old_rows = self.size.rows();
        let old_top = self.history.len();
        let cursor_row = old_top + cursor.row;

        let mut rows: Vec<Row> = self
            .history
            .drain(..)
            .chain(self.screen.drain(..))
            .collect();
        // Blank rows below the cursor are padding, not content.
        while rows.len() > cursor_row + 1 && rows.last().is_some_and(|row| row.used() == 0) {
            rows.pop();
        }

        let mut out: Vec<Row> = Vec::with_capacity(rows.len());
        let mut new_cursor = Insertion { row: 0, col: 0 };
        let mut new_top = 0;
        let mut line: Vec<Cell> = Vec::new();
        // Positions within `line` that must be located after wrapping.
        let mut cursor_offset = None;
        let mut top_offset = None;
        let last = rows.len() - 1;
        for (index, mut row) in rows.into_iter().enumerate() {
            placeholder::detach(&mut row.cells);
            if index == old_top {
                top_offset = Some(line.len());
            }
            let wrapped = row.wrapped && index != last;
            if wrapped {
                row.cells
                    .retain(|cell| !cell.flags.contains(Flags::WRAP_PAD));
            } else {
                // Blanks before the cursor count as text, e.g. the end of a prompt.
                let typed = if index == cursor_row { cursor.col } else { 0 };
                row.cells.truncate(row.used().max(typed));
            }
            if index == cursor_row {
                cursor_offset = Some(line.len() + cursor.col.min(row.cells.len()));
            }
            while let Some(anchor) =
                order.next_if(|anchor| anchors[*anchor].0 <= numbered_from + index as u64)
            {
                let (number, col) = anchors[anchor];
                // The row of one that is partly gone is the first that is left.
                anchors[anchor].0 = (numbered_from + index as u64) - number;
                let within = col.min(row.cells.len());
                pending.push((anchor, line.len() + within, col - within));
            }
            line.append(&mut row.cells);
            if wrapped {
                continue;
            }
            let first = out.len();
            let starts = wrap_line(std::mem::take(&mut line), size.cols(), &mut out);
            let locate = |offset: usize| {
                let piece = starts.partition_point(|start| *start <= offset) - 1;
                (first + piece, offset - starts[piece])
            };
            if let Some(offset) = cursor_offset.take() {
                let (row, col) = locate(offset);
                new_cursor = Insertion { row, col };
            }
            for (anchor, offset, behind) in pending.drain(..) {
                let (row, col) = locate(offset);
                let number = numbered_from + row as u64;
                anchors[anchor] = (number.saturating_sub(anchors[anchor].0), col + behind);
            }
            if let Some(offset) = top_offset.take() {
                new_top = locate(offset).0;
            }
        }

        // Those below the text keep their distance from it.
        for anchor in order {
            let number = anchors[anchor].0 + out.len() as u64;
            anchors[anchor].0 = number - (last + 1) as u64;
        }

        // Keep the top row in place, pull rows from history when the window grew, and
        // push rows into history when the content no longer fits.
        let grown = size.rows().saturating_sub(old_rows);
        let top = new_top
            .saturating_sub(grown)
            .max(out.len().saturating_sub(size.rows()))
            .min(new_cursor.row);
        let top = top.max((new_cursor.row + 1).saturating_sub(size.rows()));

        let screen = out.split_off(top);
        self.size = size;
        self.screen = screen.into();
        self.screen
            .resize_with(size.rows(), || Row::blank(size.cols(), Color::Default));
        for row in &mut self.screen {
            row.cells.resize(size.cols(), Cell::default());
        }
        self.history_cells = 0;
        self.widest = self.widest.max(size.cols());
        self.capacity = out.len().clamp(
            self.history_limit,
            self.history_limit.saturating_mul(MAX_REWRAP),
        );
        if self.history_limit == 0 {
            self.evicted += out.len() as u64;
        } else {
            for row in out {
                self.push_history(row);
            }
        }
        new_cursor.row -= top;
        new_cursor
    }
}

/// Splits a logical line into rows of at most `cols` cells and appends them to `out`.
/// Returns the offset within the line at which each row starts; there is at least one.
fn wrap_line(line: Vec<Cell>, cols: usize, out: &mut Vec<Row>) -> Vec<usize> {
    let mut starts = vec![0];
    let mut row = Row::default();
    for (offset, cell) in line.into_iter().enumerate() {
        let wide = cell.flags.contains(Flags::WIDE);
        let full = row.cells.len() == cols;
        let wide_at_edge = wide && row.cells.len() == cols - 1;
        if full || wide_at_edge {
            if wide_at_edge {
                let mut pad = Cell::default();
                pad.flags.insert(Flags::WRAP_PAD);
                row.cells.push(pad);
            }
            row.wrapped = true;
            out.push(std::mem::take(&mut row));
            starts.push(offset);
        }
        row.cells.push(cell);
    }
    out.push(row);
    starts
}
