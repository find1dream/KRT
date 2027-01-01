//! Where images are displayed.

use std::ops::Range;

use super::control::{Control, Malformed};
use super::{Failure, Pixels};
use crate::term::{Point, Size};

/// Columns or rows of one placement.
const MAX_CELLS: u64 = 10_000;
/// Assumed until the window tells the size of its cells.
const USUAL_CELL: (u32, u32) = (10, 20);

/// The part of the terminal that commands refer to.
#[derive(Debug, Clone, Copy)]
pub struct Canvas {
    pub alternate: bool,
    /// Line number of the first row of the screen.
    pub top: u64,
    pub size: Size,
    pub cursor: Point,
    /// Size of a cell in pixels, zero while unknown.
    pub cell: (u32, u32),
}

/// How a program wants an image to be displayed.
#[derive(Debug, Clone, Copy)]
pub(super) struct Request {
    /// Zero for a placement without a name.
    pub id: u32,
    /// Left, top, width and height in pixels; zero means up to the edge.
    source: [u32; 4],
    /// Distance from the corner of the first cell in pixels.
    offset: (u32, u32),
    /// Columns and rows, zero to follow from the size of the image.
    extent: (u32, u32),
    z: i32,
    pub keeps_cursor: bool,
    supported: bool,
}

impl Request {
    pub fn parse(control: &Control<'_>) -> Result<Self, Malformed> {
        let number = |key| control.number(key);
        Ok(Self {
            id: number(b'p')?,
            source: [number(b'x')?, number(b'y')?, number(b'w')?, number(b'h')?],
            offset: (number(b'X')?, number(b'Y')?),
            extent: (number(b'c')?, number(b'r')?),
            z: control.signed(b'z')?,
            keeps_cursor: number(b'C')? == 1,
            supported: number(b'U')? == 0 && number(b'P')? == 0,
        })
    }

    pub fn check(&self) -> Result<(), Failure> {
        if self.supported {
            Ok(())
        } else {
            Err(Failure::invalid("unsupported kind of placement"))
        }
    }
}

/// An image at a place in the text.
#[derive(Debug, Clone)]
pub(super) struct Placement {
    /// [`Image::key`](super::Image) of the image.
    pub image: u64,
    request: Request,
    /// Line of the first row that is kept.
    pub line: u64,
    /// Column of the left edge, possibly behind the last column of the screen.
    pub col: usize,
    /// Columns it is moved to the left to stay in view.
    shift: usize,
    pub cols: u32,
    pub rows: u32,
    /// Rows that were not cut off at a margin.
    pub kept: Range<u32>,
    /// `kept` and `rows` when something was last cut off, as rounding would add up.
    cut: (Range<u32>, u32),
    /// Size of a cell when it was placed.
    created: (u32, u32),
}

impl Placement {
    pub fn new(
        image: u64,
        pixels: &Pixels,
        mut request: Request,
        canvas: &Canvas,
    ) -> Result<Self, Failure> {
        request.check()?;
        let [x, y, w, h] = request.source;
        let rest = |start: u32, length: u32, whole: u32| {
            let rest = whole.saturating_sub(start);
            if length == 0 { rest } else { length.min(rest) }
        };
        let (w, h) = (rest(x, w, pixels.width), rest(y, h, pixels.height));
        if w == 0 || h == 0 {
            return Err(Failure::invalid("nothing of the image is selected"));
        }
        request.source = [x, y, w, h];
        let cell = if canvas.cell.0 == 0 || canvas.cell.1 == 0 {
            USUAL_CELL
        } else {
            canvas.cell
        };
        request.offset = (
            request.offset.0.min(cell.0 - 1),
            request.offset.1.min(cell.1 - 1),
        );
        let (cols, rows) = extent(&request, cell, cell);
        if cols > MAX_CELLS || rows > MAX_CELLS {
            return Err(Failure::invalid("the image covers too many cells"));
        }
        let (cols, rows) = (cols as u32, rows as u32);
        Ok(Self {
            image,
            request,
            line: canvas.top + canvas.cursor.row as u64,
            col: canvas.cursor.col,
            shift: 0,
            cols,
            rows,
            kept: 0..rows,
            cut: (0..rows, rows),
            created: cell,
        })
    }

    pub fn id(&self) -> u32 {
        self.request.id
    }

    pub fn z(&self) -> i32 {
        self.request.z
    }

    /// Line behind the last row.
    pub fn end(&self) -> u64 {
        self.line + self.kept.len() as u64
    }

    /// Column it is displayed at.
    pub fn left(&self) -> usize {
        self.col - self.shift
    }

    pub fn covers_line(&self, line: u64) -> bool {
        (self.line..self.end()).contains(&line)
    }

    pub fn covers_col(&self, col: usize) -> bool {
        (self.left()..self.left() + self.cols as usize).contains(&col)
    }

    /// Moves it up between margins. Returns whether something is left.
    pub fn move_up(&mut self, count: u64, margin: u64) -> bool {
        let cut = count.saturating_sub(self.line - margin);
        self.line = (self.line - margin).saturating_sub(count) + margin;
        self.kept.start = (u64::from(self.kept.start) + cut).min(self.kept.end.into()) as u32;
        if cut > 0 {
            self.cut = (self.kept.clone(), self.rows);
        }
        !self.kept.is_empty()
    }

    /// Moves it down between margins. Returns whether something is left.
    pub fn move_down(&mut self, count: u64, margin: u64) -> bool {
        self.line += count;
        let cut = self.end().saturating_sub(margin);
        self.kept.end = u64::from(self.kept.end)
            .saturating_sub(cut)
            .max(self.kept.start.into()) as u32;
        if cut > 0 {
            self.cut = (self.kept.clone(), self.rows);
        }
        !self.kept.is_empty()
    }

    /// Adapts to another size of the cells.
    pub fn rescale(&mut self, cell: (u32, u32)) {
        let (cols, rows) = extent(&self.request, self.created, cell);
        self.cols = cols.min(MAX_CELLS) as u32;
        self.rows = rows.min(MAX_CELLS) as u32;
        let (kept, rows) = &self.cut;
        let scaled = |row: u32| {
            let (row, rows) = (u64::from(row), u64::from(*rows));
            ((row * u64::from(self.rows) + rows / 2) / rows) as u32
        };
        let start = scaled(kept.start).min(self.rows - 1);
        self.kept = start..scaled(kept.end).max(start + 1);
    }

    /// After a change from `old_cols` columns and a move to `col`: an image that does not fit
    /// any more is moved to the left if no text is in its rows.
    pub fn fit(&mut self, col: usize, old_cols: usize, cols: usize, alone: impl Fn(&Self) -> bool) {
        let width = self.cols as usize;
        let was_cut = self.left() + width > old_cols;
        let was_moved = self.shift > 0;
        self.col = col;
        self.shift = 0;
        let excess = (col + width).saturating_sub(cols);
        if excess > 0 && (was_moved || (!was_cut && alone(self))) {
            self.shift = excess.min(col);
        }
    }
}

/// Columns and rows that a placement takes when the size of a cell changed since it was
/// created.
fn extent(request: &Request, created: (u32, u32), cell: (u32, u32)) -> (u64, u64) {
    let wide = |value: u32| u64::from(value);
    let [_, _, w, h] = request.source.map(wide);
    let (cell_w, cell_h) = (wide(cell.0), wide(cell.1));
    match (wide(request.extent.0), wide(request.extent.1)) {
        (0, 0) => {
            // Shrinks or grows by the smaller ratio of the two directions.
            let (old_w, old_h) = (wide(created.0), wide(created.1));
            let (new, old) = if cell_w * old_h <= cell_h * old_w {
                (cell_w, old_w)
            } else {
                (cell_h, old_h)
            };
            let cells = |offset: u32, length: u64, old_cell: u64, new_cell: u64| {
                // offset * new_cell / old_cell + length * new / old, in cells
                let pixels = wide(offset) * new_cell * old + length * new * old_cell;
                pixels.div_ceil(old_cell * old * new_cell).max(1)
            };
            (
                cells(request.offset.0, w, old_w, cell_w),
                cells(request.offset.1, h, old_h, cell_h),
            )
        }
        (cols, 0) => {
            let rows = (u128::from(cols * cell_w) * u128::from(h)).div_ceil((w * cell_h).into());
            (cols, u64::try_from(rows).unwrap_or(u64::MAX))
        }
        (0, rows) => {
            let cols = (u128::from(rows * cell_h) * u128::from(w)).div_ceil((h * cell_w).into());
            (u64::try_from(cols).unwrap_or(u64::MAX), rows)
        }
        extent => extent,
    }
}

/// A placement as it is displayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture<'a> {
    pub image: &'a super::Image,
    /// Row of the top edge relative to the view, also if that row is not visible.
    pub row: isize,
    pub col: usize,
    pub cols: u32,
    pub rows: u32,
    /// Rows of the picture that may be drawn.
    pub kept: Range<u32>,
    /// Drawn above pictures with a smaller number, and below the text if negative.
    pub z: i32,
}
