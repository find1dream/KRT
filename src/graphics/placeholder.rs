//! Placeholder characters: text that stands for a part of an image, so that programs such as
//! tmux can move it around without knowing about images.

use crate::term::{Cell, Color};

/// Stands for one cell of an image.
pub const PLACEHOLDER: char = '\u{10EEEE}';

/// The part of an image that a placeholder stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    /// Where the placeholder is in its row of text.
    pub at: usize,
    pub image: u32,
    /// Zero for any placement of the image.
    pub placement: u32,
    pub row: u32,
    pub col: u32,
}

/// The placeholders in a row of text, from left to right. Values that a placeholder does not
/// have follow from the one to its left.
pub fn tiles(cells: &[Cell]) -> impl Iterator<Item = Tile> + '_ {
    let mut last: Option<(Tile, &Cell)> = None;
    let cells = cells.iter().enumerate();
    cells
        .filter(|(_, cell)| cell.c == PLACEHOLDER)
        .map(move |(at, cell)| {
            let mut marks = cell.marks().map_while(number);
            let (row, col, high) = match cell.tile() {
                Some([row, col, high]) => (Some(row), Some(col), Some(high)),
                None => (marks.next(), marks.next(), marks.next()),
            };
            let left = last.filter(|(tile, left)| {
                tile.at + 1 == at
                    && left.fg == cell.fg
                    && left.underline_color() == cell.underline_color()
                    && row.is_none_or(|row| row == tile.row)
                    && col.is_none_or(|col| col == tile.col + 1)
            });
            let left = left.map(|(tile, _)| tile);
            let high = high.or(left.map(|tile| tile.image >> 24)).unwrap_or(0);
            let tile = Tile {
                at,
                image: (high & 0xff) << 24 | color_number(cell.fg),
                placement: color_number(cell.underline_color()),
                row: row.or(left.map(|tile| tile.row)).unwrap_or(0),
                col: col.or(left.map(|tile| tile.col + 1)).unwrap_or(0),
            };
            last = Some((tile, cell));
            tile
        })
}

/// Gives every placeholder values of its own, before rewrapping separates it from the one it
/// takes them from.
pub fn detach(cells: &mut [Cell]) {
    let tiles: Vec<Tile> = tiles(cells).collect();
    for tile in tiles {
        cells[tile.at].set_tile([tile.row, tile.col, tile.image >> 24]);
    }
}

fn color_number(color: Color) -> u32 {
    match color {
        Color::Default => 0,
        Color::Indexed(index) => index.into(),
        Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
    }
}

fn number(mark: char) -> Option<u32> {
    let index = MARKS.binary_search(&mark).ok()?;
    u32::try_from(index).ok()
}

/// The combining characters that stand for the numbers from zero on, as listed in the
/// specification.
#[rustfmt::skip]
const MARKS: [char; 297] = [
    '\u{305}', '\u{30D}', '\u{30E}', '\u{310}', '\u{312}', '\u{33D}', '\u{33E}', '\u{33F}',
    '\u{346}', '\u{34A}', '\u{34B}', '\u{34C}', '\u{350}', '\u{351}', '\u{352}', '\u{357}',
    '\u{35B}', '\u{363}', '\u{364}', '\u{365}', '\u{366}', '\u{367}', '\u{368}', '\u{369}',
    '\u{36A}', '\u{36B}', '\u{36C}', '\u{36D}', '\u{36E}', '\u{36F}', '\u{483}', '\u{484}',
    '\u{485}', '\u{486}', '\u{487}', '\u{592}', '\u{593}', '\u{594}', '\u{595}', '\u{597}',
    '\u{598}', '\u{599}', '\u{59C}', '\u{59D}', '\u{59E}', '\u{59F}', '\u{5A0}', '\u{5A1}',
    '\u{5A8}', '\u{5A9}', '\u{5AB}', '\u{5AC}', '\u{5AF}', '\u{5C4}', '\u{610}', '\u{611}',
    '\u{612}', '\u{613}', '\u{614}', '\u{615}', '\u{616}', '\u{617}', '\u{657}', '\u{658}',
    '\u{659}', '\u{65A}', '\u{65B}', '\u{65D}', '\u{65E}', '\u{6D6}', '\u{6D7}', '\u{6D8}',
    '\u{6D9}', '\u{6DA}', '\u{6DB}', '\u{6DC}', '\u{6DF}', '\u{6E0}', '\u{6E1}', '\u{6E2}',
    '\u{6E4}', '\u{6E7}', '\u{6E8}', '\u{6EB}', '\u{6EC}', '\u{730}', '\u{732}', '\u{733}',
    '\u{735}', '\u{736}', '\u{73A}', '\u{73D}', '\u{73F}', '\u{740}', '\u{741}', '\u{743}',
    '\u{745}', '\u{747}', '\u{749}', '\u{74A}', '\u{7EB}', '\u{7EC}', '\u{7ED}', '\u{7EE}',
    '\u{7EF}', '\u{7F0}', '\u{7F1}', '\u{7F3}', '\u{816}', '\u{817}', '\u{818}', '\u{819}',
    '\u{81B}', '\u{81C}', '\u{81D}', '\u{81E}', '\u{81F}', '\u{820}', '\u{821}', '\u{822}',
    '\u{823}', '\u{825}', '\u{826}', '\u{827}', '\u{829}', '\u{82A}', '\u{82B}', '\u{82C}',
    '\u{82D}', '\u{951}', '\u{953}', '\u{954}', '\u{F82}', '\u{F83}', '\u{F86}', '\u{F87}',
    '\u{135D}', '\u{135E}', '\u{135F}', '\u{17DD}', '\u{193A}', '\u{1A17}', '\u{1A75}',
    '\u{1A76}', '\u{1A77}', '\u{1A78}', '\u{1A79}', '\u{1A7A}', '\u{1A7B}', '\u{1A7C}',
    '\u{1B6B}', '\u{1B6D}', '\u{1B6E}', '\u{1B6F}', '\u{1B70}', '\u{1B71}', '\u{1B72}',
    '\u{1B73}', '\u{1CD0}', '\u{1CD1}', '\u{1CD2}', '\u{1CDA}', '\u{1CDB}', '\u{1CE0}',
    '\u{1DC0}', '\u{1DC1}', '\u{1DC3}', '\u{1DC4}', '\u{1DC5}', '\u{1DC6}', '\u{1DC7}',
    '\u{1DC8}', '\u{1DC9}', '\u{1DCB}', '\u{1DCC}', '\u{1DD1}', '\u{1DD2}', '\u{1DD3}',
    '\u{1DD4}', '\u{1DD5}', '\u{1DD6}', '\u{1DD7}', '\u{1DD8}', '\u{1DD9}', '\u{1DDA}',
    '\u{1DDB}', '\u{1DDC}', '\u{1DDD}', '\u{1DDE}', '\u{1DDF}', '\u{1DE0}', '\u{1DE1}',
    '\u{1DE2}', '\u{1DE3}', '\u{1DE4}', '\u{1DE5}', '\u{1DE6}', '\u{1DFE}', '\u{20D0}',
    '\u{20D1}', '\u{20D4}', '\u{20D5}', '\u{20D6}', '\u{20D7}', '\u{20DB}', '\u{20DC}',
    '\u{20E1}', '\u{20E7}', '\u{20E9}', '\u{20F0}', '\u{2CEF}', '\u{2CF0}', '\u{2CF1}',
    '\u{2DE0}', '\u{2DE1}', '\u{2DE2}', '\u{2DE3}', '\u{2DE4}', '\u{2DE5}', '\u{2DE6}',
    '\u{2DE7}', '\u{2DE8}', '\u{2DE9}', '\u{2DEA}', '\u{2DEB}', '\u{2DEC}', '\u{2DED}',
    '\u{2DEE}', '\u{2DEF}', '\u{2DF0}', '\u{2DF1}', '\u{2DF2}', '\u{2DF3}', '\u{2DF4}',
    '\u{2DF5}', '\u{2DF6}', '\u{2DF7}', '\u{2DF8}', '\u{2DF9}', '\u{2DFA}', '\u{2DFB}',
    '\u{2DFC}', '\u{2DFD}', '\u{2DFE}', '\u{2DFF}', '\u{A66F}', '\u{A67C}', '\u{A67D}',
    '\u{A6F0}', '\u{A6F1}', '\u{A8E0}', '\u{A8E1}', '\u{A8E2}', '\u{A8E3}', '\u{A8E4}',
    '\u{A8E5}', '\u{A8E6}', '\u{A8E7}', '\u{A8E8}', '\u{A8E9}', '\u{A8EA}', '\u{A8EB}',
    '\u{A8EC}', '\u{A8ED}', '\u{A8EE}', '\u{A8EF}', '\u{A8F0}', '\u{A8F1}', '\u{AAB0}',
    '\u{AAB2}', '\u{AAB3}', '\u{AAB7}', '\u{AAB8}', '\u{AABE}', '\u{AABF}', '\u{AAC1}',
    '\u{FE20}', '\u{FE21}', '\u{FE22}', '\u{FE23}', '\u{FE24}', '\u{FE25}', '\u{FE26}',
    '\u{10A0F}', '\u{10A38}', '\u{1D185}', '\u{1D186}', '\u{1D187}', '\u{1D188}', '\u{1D189}',
    '\u{1D1AA}', '\u{1D1AB}', '\u{1D1AC}', '\u{1D1AD}', '\u{1D242}', '\u{1D243}', '\u{1D244}',
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::Flags;

    /// A placeholder with these values.
    fn cell(image: u8, marks: &[usize]) -> Cell {
        let color = Color::Indexed(image);
        let mut cell = Cell::new(PLACEHOLDER, color, Color::Default, Flags::default());
        for mark in marks {
            cell.add_mark(MARKS[*mark]);
        }
        cell
    }

    fn values(cells: &[Cell]) -> Vec<(u32, u32, u32)> {
        tiles(cells)
            .map(|tile| (tile.image, tile.row, tile.col))
            .collect()
    }

    #[test]
    fn marks_are_sorted_and_start_as_specified() {
        assert!(MARKS.is_sorted());
        assert_eq!(number('\u{305}'), Some(0));
        assert_eq!(number('\u{30D}'), Some(1));
        assert_eq!(number('\u{30E}'), Some(2));
        assert_eq!(number('\u{301}'), None);
    }

    #[test]
    fn explicit_values() {
        let cells = [cell(42, &[3, 4, 2]), cell(42, &[0, 0])];
        assert_eq!(values(&cells), [(42 + (2 << 24), 3, 4), (42, 0, 0)]);
    }

    #[test]
    fn missing_values_follow_from_the_left() {
        // Nothing, only the row, and row and column given.
        let cells = [
            cell(1, &[2, 5, 1]),
            cell(1, &[]),
            cell(1, &[2]),
            cell(1, &[2, 8]),
        ];
        let id = 1 + (1 << 24);
        assert_eq!(
            values(&cells),
            [(id, 2, 5), (id, 2, 6), (id, 2, 7), (id, 2, 8)]
        );
    }

    #[test]
    fn values_do_not_follow_from_something_else() {
        let gap = Cell::default();
        for (left, right) in [
            (cell(1, &[2, 5, 1]), cell(2, &[])),
            (cell(1, &[2, 5, 1]), cell(1, &[0])),
            (gap, cell(1, &[])),
        ] {
            let values = values(&[left, right]);
            let (image, row, col) = values[values.len() - 1];
            assert_eq!((image >> 24, row, col), (0, 0, 0));
        }
        // Another column: only the high byte is unknown.
        let cells = [cell(1, &[2, 5, 1]), cell(1, &[2, 9])];
        assert_eq!(values(&cells)[1], (1, 2, 9));
    }

    #[test]
    fn detached_placeholders_keep_their_values() {
        let mut cells = vec![
            cell(1, &[2, 5, 1]),
            cell(1, &[]),
            cell(7, &[1]),
            cell(7, &[]),
        ];
        let before = values(&cells);
        detach(&mut cells);
        for (cell, before) in cells.into_iter().zip(before) {
            assert_eq!(values(&[cell]), [before]);
        }
    }
}
