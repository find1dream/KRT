//! Cells and rows.

use std::sync::Arc;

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

/// Further characters of a cell: zero-width ones, and what belongs to the same emoji. That is
/// enough for two people of different colours with a heart and a kiss between them. The number
/// is capped so that hostile output cannot grow a cell without bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Marks([Option<char>; 10]);

impl Marks {
    pub fn iter(&self) -> impl Iterator<Item = char> + '_ {
        self.0.iter().copied().flatten()
    }

    fn push(&mut self, mark: char, limit: usize) {
        let mut slots = self.0.iter_mut().take(limit);
        if let Some(slot) = slots.find(|slot| slot.is_none()) {
            *slot = Some(mark);
        }
    }
}

/// What hardly any cell has.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Extra {
    marks: Marks,
    /// Only kept for placeholders of images, where it has a meaning.
    underline_color: Color,
    /// The row, column and highest byte of the id of an image that a placeholder stands for,
    /// if they do not follow from its marks and neighbours.
    tile: Option<[u32; 3]>,
    /// What a program wants to open from here.
    link: Option<Arc<str>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub fg: Color,
    pub bg: Color,
    pub flags: Flags,
    extra: Option<Box<Extra>>,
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
            extra: None,
        }
    }

    /// How many marks fit. Only emoji need many.
    fn limit(&self) -> usize {
        if self.c >= '\u{2190}' { 10 } else { 4 }
    }

    /// Whether another mark would be kept.
    pub fn has_room(&self) -> bool {
        self.marks().count() < self.limit()
    }

    pub fn add_mark(&mut self, mark: char) {
        let limit = self.limit();
        let extra = self.extra.get_or_insert_default();
        extra.marks.push(mark, limit);
        // They say something else now.
        extra.tile = None;
    }

    pub fn tile(&self) -> Option<[u32; 3]> {
        self.extra.as_ref()?.tile
    }

    pub fn set_tile(&mut self, tile: [u32; 3]) {
        self.extra.get_or_insert_default().tile = Some(tile);
    }

    pub fn link(&self) -> Option<&Arc<str>> {
        self.extra.as_ref()?.link.as_ref()
    }

    pub fn set_link(&mut self, link: Arc<str>) {
        self.extra.get_or_insert_default().link = Some(link);
    }

    pub fn underline_color(&self) -> Color {
        self.extra
            .as_ref()
            .map_or(Color::Default, |extra| extra.underline_color)
    }

    pub fn set_underline_color(&mut self, color: Color) {
        self.extra.get_or_insert_default().underline_color = color;
    }

    pub fn marks(&self) -> impl Iterator<Item = char> + '_ {
        self.extra.iter().flat_map(|extra| extra.marks.iter())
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
