//! Cells and rows.

/// A colour attribute as requested by a program, before any theme is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// A set of cell attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags(u16);

impl Flags {
    pub const BOLD: Self = Self(1);
    pub const DIM: Self = Self(1 << 1);
    pub const ITALIC: Self = Self(1 << 2);
    pub const UNDERLINE: Self = Self(1 << 3);
    pub const INVERSE: Self = Self(1 << 4);
    pub const HIDDEN: Self = Self(1 << 5);
    pub const STRIKE: Self = Self(1 << 6);
    /// The cell holds a character two columns wide.
    pub const WIDE: Self = Self(1 << 7);
    /// The cell is covered by the wide character to its left.
    pub const WIDE_SPACER: Self = Self(1 << 8);
    /// The cell was left empty because a wide character did not fit at the line end.
    pub const WRAP_PAD: Self = Self(1 << 9);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    pub fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Zero-width characters attached to a cell. The number is capped so that hostile output
/// cannot grow a cell without bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Marks([Option<char>; 4]);

impl Marks {
    pub fn iter(&self) -> impl Iterator<Item = char> + '_ {
        self.0.iter().copied().flatten()
    }

    fn push(&mut self, mark: char) {
        if let Some(slot) = self.0.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(mark);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: Flags,
    /// Boxed because almost no cell has marks.
    marks: Option<Box<Marks>>,
}

impl Default for Cell {
    fn default() -> Self {
        Self::blank(Color::Default)
    }
}

impl Cell {
    pub fn blank(bg: Color) -> Self {
        Self::new(' ', Color::Default, bg, Flags::default())
    }

    pub fn new(c: char, fg: Color, bg: Color, flags: Flags) -> Self {
        Self {
            c,
            fg,
            bg,
            flags,
            marks: None,
        }
    }

    pub fn add_mark(&mut self, mark: char) {
        self.marks.get_or_insert_default().push(mark);
    }

    pub fn marks(&self) -> impl Iterator<Item = char> + '_ {
        self.marks.iter().flat_map(|marks| marks.iter())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// The logical line continues on the next row.
    pub wrapped: bool,
}

impl Row {
    pub fn blank(cols: usize, bg: Color) -> Self {
        Self {
            cells: vec![Cell::blank(bg); cols],
            wrapped: false,
        }
    }

    /// Number of cells up to the last one that is not an untouched blank.
    pub fn used(&self) -> usize {
        let blank = Cell::default();
        self.cells
            .iter()
            .rposition(|cell| *cell != blank)
            .map_or(0, |index| index + 1)
    }

    /// Turns padding at the end of the row into an ordinary blank. Needed before cells
    /// move, because padding only makes sense in the last column.
    pub fn clear_pad(&mut self) {
        if let Some(last) = self.cells.last_mut() {
            last.flags.remove(Flags::WRAP_PAD);
        }
    }

    /// Blanks out the other half of any wide character that is cut at column `col`, i.e.
    /// between `col - 1` and `col`.
    pub fn split_wide_at(&mut self, col: usize) {
        if col == 0 || col >= self.cells.len() {
            return;
        }
        if self.cells[col].flags.contains(Flags::WIDE_SPACER) {
            for cell in &mut self.cells[col - 1..=col] {
                *cell = Cell::blank(cell.bg);
            }
        }
    }
}
