//! Where cells are on the glass.

use std::ops::Range;

use crate::config::Level;
use crate::term::{Point, Size};

/// Curvature at full strength: how far the middle of an edge bulges beyond its corners,
/// relative to half the screen.
const MAX_BULGE: f32 = 0.2;

/// Arrangement of the cell grid within a surface. All values are physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub surface: (u32, u32),
    pub cell: (u32, u32),
    pub size: Size,
    /// Top left corner of the first cell.
    pub origin: (u32, u32),
}

impl Layout {
    /// Fits as many cells as possible, centred, leaving at least `margin` on each side.
    pub fn new(surface: (u32, u32), cell: (u32, u32), margin: u32) -> Self {
        let cell = (cell.0.max(1), cell.1.max(1));
        let fit = |surface: u32, cell: u32| (surface.saturating_sub(2 * margin) / cell) as usize;
        let size = Size::new(fit(surface.0, cell.0), fit(surface.1, cell.1));
        let used = Self::grid_pixels(cell, size);
        Self {
            surface,
            cell,
            size,
            origin: (
                surface.0.saturating_sub(used.0) / 2,
                surface.1.saturating_sub(used.1) / 2,
            ),
        }
    }

    /// Surface size that fits exactly `size` cells.
    pub fn surface_for(size: Size, cell: (u32, u32), margin: u32) -> (u32, u32) {
        let used = Self::grid_pixels(cell, size);
        (used.0 + 2 * margin, used.1 + 2 * margin)
    }

    fn grid_pixels(cell: (u32, u32), size: Size) -> (u32, u32) {
        // `Size` is at most 2000 in each direction.
        (cell.0 * size.cols() as u32, cell.1 * size.rows() as u32)
    }

    /// Top left corner of a cell.
    pub fn cell_origin(&self, at: Point) -> (u32, u32) {
        (
            self.origin.0 + self.cell.0 * at.col as u32,
            self.origin.1 + self.cell.1 * at.row as u32,
        )
    }

    /// The cell at a pixel position, or the nearest one. The flag tells whether the
    /// position is in the right half of the cell.
    pub fn cell_at(&self, x: f32, y: f32) -> (Point, bool) {
        let col = (x - self.origin.0 as f32) / self.cell.0 as f32;
        let row = (y - self.origin.1 as f32) / self.cell.1 as f32;
        let last_col = self.size.cols() - 1;
        // Casting saturates, so positions left of or above the grid become zero.
        let at = Point {
            row: (row as usize).min(self.size.rows() - 1),
            col: (col as usize).min(last_col),
        };
        let right = col >= (last_col + 1) as f32 || (col > 0.0 && col.fract() >= 0.5);
        (at, right)
    }
}

/// The bulge of the glass. Must match `to_picture` in `effects.wgsl`.
///
/// Positions are relative to the surface, from 0 to 1. The middle of each edge stays in
/// place and the corners are pulled inwards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curvature(f32);

impl Curvature {
    pub fn new(level: Level) -> Self {
        Self(level.get() * MAX_BULGE)
    }

    /// Strength as used by the shader.
    pub fn bulge(self) -> f32 {
        self.0
    }

    /// From a position in the window to the flat picture shown there. The result is
    /// outside `0..=1` where the window shows the bezel.
    pub fn to_picture(self, (x, y): (f32, f32)) -> (f32, f32) {
        let (x, y) = (2.0 * x - 1.0, 2.0 * y - 1.0);
        (
            (x * (1.0 + self.0 * y * y) + 1.0) / 2.0,
            (y * (1.0 + self.0 * x * x) + 1.0) / 2.0,
        )
    }

    /// Rows of pixels in the window, `height` pixels high, that show some rows of the picture.
    pub fn rows_in_window(self, rows: &Range<u32>, height: u32) -> Range<u32> {
        if rows.is_empty() {
            return 0..0;
        }
        let half = height as f32 / 2.0;
        let bulge = self.bulge();
        // The glass moves each row towards the middle, most of all at the left and right edge.
        let places = |row: u32| {
            let y = row as f32 / half - 1.0;
            [y, y / (1.0 + bulge)].map(|y| (y + 1.0) * half)
        };
        let [[a, b], [c, d]] = [places(rows.start), places(rows.end)];
        // What surrounds the picture reflects its edges. One pixel more for filtering.
        let first = if rows.start == 0 { 0.0 } else { a.min(b) - 1.0 };
        let last = if rows.end >= height {
            height
        } else {
            (c.max(d) + 1.0).ceil() as u32
        };
        first.floor() as u32..last.min(height)
    }

    /// The inverse of [`Curvature::to_picture`] for positions within the picture.
    pub fn to_window(self, (x, y): (f32, f32)) -> (f32, f32) {
        let (px, py) = (2.0 * x - 1.0, 2.0 * y - 1.0);
        let (mut x, mut y) = (px, py);
        // A contraction for every allowed strength, so this converges quickly.
        for _ in 0..16 {
            (x, y) = (px / (1.0 + self.0 * y * y), py / (1.0 + self.0 * x * x));
        }
        ((x + 1.0) / 2.0, (y + 1.0) / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn grid_is_centred() {
        let layout = Layout::new((105, 64), (10, 20), 2);
        assert_eq!(layout.size, Size::new(10, 3));
        assert_eq!(layout.origin, (2, 2));
        let exact = Layout::surface_for(Size::new(80, 24), (9, 18), 7);
        let layout = Layout::new(exact, (9, 18), 7);
        assert_eq!(layout.size, Size::new(80, 24));
        assert_eq!(layout.origin, (7, 7));
    }

    #[test]
    fn tiny_surfaces_are_fine() {
        let layout = Layout::new((1, 1), (10, 20), 50);
        assert_eq!(layout.size, Size::new(1, 1));
        assert_eq!(layout.cell_at(0.0, 0.0).0, Point { row: 0, col: 0 });
    }

    #[test]
    fn positions_outside_are_clamped() {
        let layout = Layout::new((100, 60), (10, 20), 0);
        assert_eq!(
            layout.cell_at(-50.0, -1.0),
            (Point { row: 0, col: 0 }, false)
        );
        assert_eq!(layout.cell_at(1e9, 1e9), (Point { row: 2, col: 9 }, true));
        assert_eq!(layout.cell_at(f32::NAN, 0.0).0, Point { row: 0, col: 0 });
        assert!(layout.cell_at(16.0, 0.0).1);
        assert!(!layout.cell_at(14.0, 0.0).1);
    }

    #[test]
    fn halves_of_cells() {
        let layout = Layout::new((100, 60), (10, 20), 0);
        for (x, col, right) in [
            (0.0, 0, false),
            (4.9, 0, false),
            (5.0, 0, true),
            (90.0, 9, false),
            (94.0, 9, false),
            (96.0, 9, true),
            // Beyond the last cell counts as behind it, before the first as in front.
            (100.0, 9, true),
            (102.0, 9, true),
            (-3.0, 0, false),
        ] {
            let (at, half) = layout.cell_at(x, 5.0);
            assert_eq!((at.col, half), (col, right), "{x}");
        }
    }

    #[test]
    fn flat_glass_changes_nothing() {
        let flat = Curvature::new(Level::OFF);
        assert_eq!(flat.to_picture((0.25, 0.75)), (0.25, 0.75));
    }

    proptest! {
        #[test]
        fn rows_are_found_in_the_window(
            bulge in 0.0f32..=1.0,
            x in 0.0f32..=1.0,
            y in 0u32..500,
            start in 0u32..500,
            length in 1u32..100,
        ) {
            let curvature = Curvature::new(Level::try_from(bulge).unwrap());
            let rows = start..(start + length).min(500);
            let (_, seen) = curvature.to_picture((x, (y as f32 + 0.5) / 500.0));
            // Filtering mixes neighbouring rows.
            let seen = seen * 500.0 - 0.5;
            let needed = seen.ceil() >= rows.start as f32 && seen.floor() < rows.end as f32;
            if needed {
                prop_assert!(curvature.rows_in_window(&rows, 500).contains(&y));
            }
        }

        #[test]
        fn cells_contain_their_own_pixels(
            w in 1u32..3000, h in 1u32..3000, cw in 1u32..60, ch in 1u32..60,
            margin in 0u32..40, row in any::<prop::sample::Index>(),
            col in any::<prop::sample::Index>(),
        ) {
            let layout = Layout::new((w, h), (cw, ch), margin);
            let at = Point {
                row: row.index(layout.size.rows()),
                col: col.index(layout.size.cols()),
            };
            let (x, y) = layout.cell_origin(at);
            prop_assert_eq!(layout.cell_at(x as f32 + 0.5, y as f32 + 0.5).0, at);
        }

        #[test]
        fn curvature_round_trips(
            level in 0f32..=1.0, x in 0f32..=1.0, y in 0f32..=1.0,
        ) {
            let curvature = Curvature::new(Level::try_from(level).unwrap());
            let window = curvature.to_window((x, y));
            prop_assert!((0.0..=1.0).contains(&window.0) && (0.0..=1.0).contains(&window.1));
            let back = curvature.to_picture(window);
            prop_assert!((back.0 - x).abs() < 1e-3 && (back.1 - y).abs() < 1e-3);
        }
    }
}
