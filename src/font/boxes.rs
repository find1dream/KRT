//! Box drawing and block characters, drawn to fill the cell exactly so that lines and
//! areas join without gaps at every font size.

use super::{Glyph, Metrics};

/// Line style of one arm of a box drawing character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arm {
    None,
    Light,
    Heavy,
    Double,
}

/// Draws `c` if it is one of the supported characters.
pub(super) fn draw(c: char, metrics: Metrics) -> Option<Glyph> {
    let mut canvas = Canvas::new(metrics);
    match c {
        '\u{2580}'..='\u{259f}' => canvas.block(c),
        '╭' | '╮' | '╯' | '╰' => canvas.arc(c),
        _ => canvas.lines(arms(c)?),
    }
    Some(Glyph {
        colored: false,
        left: 0,
        top: 0,
        width: canvas.width as u32,
        height: canvas.height as u32,
        coverage: canvas.pixels,
    })
}

/// Arms to the left, right, top and bottom.
fn arms(c: char) -> Option<[Arm; 4]> {
    let table = |chars: &str, arm| {
        const SHAPES: [[bool; 4]; 11] = [
            [true, true, false, false],
            [false, false, true, true],
            [false, true, false, true],
            [true, false, false, true],
            [false, true, true, false],
            [true, false, true, false],
            [false, true, true, true],
            [true, false, true, true],
            [true, true, false, true],
            [true, true, true, false],
            [true, true, true, true],
        ];
        let index = chars.chars().position(|other| other == c)?;
        Some(SHAPES[index].map(|present| if present { arm } else { Arm::None }))
    };
    table("─│┌┐└┘├┤┬┴┼", Arm::Light)
        .or_else(|| table("━┃┏┓┗┛┣┫┳┻╋", Arm::Heavy))
        .or_else(|| table("═║╔╗╚╝╠╣╦╩╬", Arm::Double))
        .or(match c {
            '╴' => Some([Arm::Light, Arm::None, Arm::None, Arm::None]),
            '╶' => Some([Arm::None, Arm::Light, Arm::None, Arm::None]),
            '╵' => Some([Arm::None, Arm::None, Arm::Light, Arm::None]),
            '╷' => Some([Arm::None, Arm::None, Arm::None, Arm::Light]),
            _ => None,
        })
}

struct Canvas {
    width: usize,
    height: usize,
    stroke: usize,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(metrics: Metrics) -> Self {
        let (width, height) = (metrics.cell.0 as usize, metrics.cell.1 as usize);
        Self {
            width,
            height,
            stroke: metrics.stroke as usize,
            pixels: vec![0; width * height],
        }
    }

    fn fill(&mut self, x: std::ops::Range<usize>, y: std::ops::Range<usize>, value: u8) {
        let x = x.start.min(self.width)..x.end.min(self.width);
        for row in y.start..y.end.min(self.height) {
            self.pixels[row * self.width..][x.clone()].fill(value);
        }
    }

    fn lines(&mut self, [left, right, up, down]: [Arm; 4]) {
        let (w, h) = (self.width, self.height);
        if [left, right, up, down].contains(&Arm::Double) {
            return self.double_lines([left, right, up, down].map(|arm| arm != Arm::None));
        }
        let stroke = self.stroke;
        let thickness = |arm| match arm {
            Arm::None => 0,
            Arm::Heavy => 2 * stroke,
            Arm::Light | Arm::Double => stroke,
        };
        // Horizontal and vertical arms overlap in the middle, which closes corners.
        let joint = [left, right, up, down].map(thickness).into_iter().max();
        let joint = joint.unwrap_or(0);
        for (arm, x) in [
            (left, 0..(w + joint) / 2),
            (right, (w - joint.min(w)) / 2..w),
        ] {
            let t = thickness(arm);
            let y = (h - t.min(h)) / 2;
            self.fill(x, y..y + t, 255);
        }
        for (arm, y) in [(up, 0..(h + joint) / 2), (down, (h - joint.min(h)) / 2..h)] {
            let t = thickness(arm);
            let x = (w - t.min(w)) / 2;
            self.fill(x..x + t, y, 255);
        }
    }

    /// Two parallel strokes per arm. Each stroke ends where it meets the crossing strokes
    /// on its own side, which leaves the inside of corners open.
    fn double_lines(&mut self, [left, right, up, down]: [bool; 4]) {
        let (w, h, t) = (self.width, self.height, self.stroke);
        let x1 = (w / 2).saturating_sub(t + t / 2);
        let x2 = x1 + 2 * t;
        let y1 = (h / 2).saturating_sub(t + t / 2);
        let y2 = y1 + 2 * t;
        for (y, crossing) in [(y1, up), (y2, down)] {
            if left {
                let end = if crossing { x1 } else { x2 };
                self.fill(0..end + t, y..y + t, 255);
            }
            if right {
                let start = if crossing { x2 } else { x1 };
                self.fill(start..w, y..y + t, 255);
            }
        }
        for (x, crossing) in [(x1, left), (x2, right)] {
            if up {
                let end = if crossing { y1 } else { y2 };
                self.fill(x..x + t, 0..end + t, 255);
            }
            if down {
                let start = if crossing { y2 } else { y1 };
                self.fill(x..x + t, start..h, 255);
            }
        }
    }

    /// Rounded corner: a quarter circle continued by straight lines.
    fn arc(&mut self, c: char) {
        let (w, h, t) = (self.width as f32, self.height as f32, self.stroke as f32);
        // The same centre lines as straight strokes, so that they join.
        let middle = |length: usize| {
            ((length - self.stroke.min(length)) / 2) as f32 + self.stroke as f32 / 2.0
        };
        let (cx, cy) = (middle(self.width), middle(self.height));
        let to_right = matches!(c, '╭' | '╰');
        let to_bottom = matches!(c, '╭' | '╮');
        let radius = if to_right { w - cx } else { cx }.min(if to_bottom { h - cy } else { cy });
        for row in 0..self.height {
            for col in 0..self.width {
                // Distances from the corner point, positive in the direction of the arms.
                let x = (col as f32 + 0.5 - cx) * if to_right { 1.0 } else { -1.0 };
                let y = (row as f32 + 0.5 - cy) * if to_bottom { 1.0 } else { -1.0 };
                let distance = if x > radius {
                    y.abs()
                } else if y > radius {
                    x.abs()
                } else {
                    ((radius - x).hypot(radius - y) - radius).abs()
                };
                let coverage = (t / 2.0 + 0.5 - distance).clamp(0.0, 1.0);
                self.pixels[row * self.width + col] = (coverage * 255.0) as u8;
            }
        }
    }

    fn block(&mut self, c: char) {
        let (w, h) = (self.width, self.height);
        let eighths = |length: usize, n: u32| (length * n as usize + 4) / 8;
        let n = c as u32;
        match c {
            '▀' => self.fill(0..w, 0..eighths(h, 4), 255),
            '▁'..='█' => self.fill(0..w, eighths(h, 0x2588 - n)..h, 255),
            '▉'..='▏' => self.fill(0..eighths(w, 0x2590 - n), 0..h, 255),
            '▐' => self.fill(eighths(w, 4)..w, 0..h, 255),
            '░' => self.fill(0..w, 0..h, 64),
            '▒' => self.fill(0..w, 0..h, 128),
            '▓' => self.fill(0..w, 0..h, 192),
            '▔' => self.fill(0..w, 0..eighths(h, 1), 255),
            '▕' => self.fill(eighths(w, 7)..w, 0..h, 255),
            _ => {
                // Quadrants: upper left, upper right, lower left, lower right.
                let quadrants: [bool; 4] = match c {
                    '▖' => [false, false, true, false],
                    '▗' => [false, false, false, true],
                    '▘' => [true, false, false, false],
                    '▙' => [true, false, true, true],
                    '▚' => [true, false, false, true],
                    '▛' => [true, true, true, false],
                    '▜' => [true, true, false, true],
                    '▝' => [false, true, false, false],
                    '▞' => [false, true, true, false],
                    _ => [false, true, true, true],
                };
                let (x, y) = (eighths(w, 4), eighths(h, 4));
                let areas = [(0..x, 0..y), (x..w, 0..y), (0..x, y..h), (x..w, y..h)];
                for (filled, (x, y)) in quadrants.into_iter().zip(areas) {
                    if filled {
                        self.fill(x, y, 255);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [(u32, u32, u32); 5] =
        [(1, 1, 1), (7, 15, 1), (10, 20, 2), (13, 27, 2), (30, 61, 4)];

    fn glyph(c: char, (w, h, stroke): (u32, u32, u32)) -> Glyph {
        let metrics = Metrics {
            cell: (w, h),
            baseline: h,
            stroke,
        };
        draw(c, metrics).unwrap()
    }

    /// Coverage along one edge: left, right, top, bottom.
    fn edges(glyph: &Glyph) -> [Vec<u8>; 4] {
        let (w, h) = (glyph.width as usize, glyph.height as usize);
        let at = |x: usize, y: usize| glyph.coverage[y * w + x];
        [
            (0..h).map(|y| at(0, y)).collect(),
            (0..h).map(|y| at(w - 1, y)).collect(),
            (0..w).map(|x| at(x, 0)).collect(),
            (0..w).map(|x| at(x, h - 1)).collect(),
        ]
    }

    #[test]
    fn lines_reach_exactly_the_right_edges_and_join() {
        for size in &SIZES[1..] {
            for (chars, horizontal, vertical) in [
                ("┌┐└┘├┤┬┴┼", '─', '│'),
                ("┏┓┗┛┣┫┳┻╋", '━', '┃'),
                ("╔╗╚╝╠╣╦╩╬", '═', '║'),
            ] {
                let [side, ..] = edges(&glyph(horizontal, *size));
                let [_, _, end, _] = edges(&glyph(vertical, *size));
                for c in chars.chars() {
                    let arms = arms(c).unwrap();
                    let expected = [&side, &side, &end, &end];
                    for ((edge, arm), expected) in
                        edges(&glyph(c, *size)).iter().zip(arms).zip(expected)
                    {
                        if arm == Arm::None {
                            // Crossing strokes may touch this edge only in tiny cells.
                            assert_ne!(edge, expected, "{c} {size:?}");
                        } else {
                            assert_eq!(edge, expected, "{c} {size:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rounded_corners_join_straight_lines() {
        for size in &SIZES[1..] {
            let [side, ..] = edges(&glyph('─', *size));
            let [_, right, _, bottom] = edges(&glyph('╭', *size));
            let [_, _, end, _] = edges(&glyph('│', *size));
            let close = |a: &[u8], b: &[u8]| a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) < 90);
            assert!(close(&right, &side) && close(&bottom, &end), "{size:?}");
        }
    }

    #[test]
    fn blocks_tile_the_cell() {
        for size in SIZES {
            let full = glyph('█', size);
            assert!(full.coverage.iter().all(|value| *value == 255));
            for (a, b) in [('▀', '▄'), ('▌', '▐'), ('▘', '▟'), ('▚', '▞'), ('▛', '▗')]
            {
                let (a, b) = (glyph(a, size), glyph(b, size));
                let sum = a.coverage.iter().zip(&b.coverage);
                assert!(
                    sum.clone()
                        .all(|(a, b)| u16::from(*a) + u16::from(*b) == 255)
                );
            }
        }
    }

    #[test]
    fn every_supported_character_survives_tiny_cells() {
        for c in '\u{2500}'..='\u{259f}' {
            for (w, h, stroke) in [(1, 1, 1), (2, 3, 1), (3, 2, 9)] {
                let metrics = Metrics {
                    cell: (w, h),
                    baseline: 1,
                    stroke,
                };
                if let Some(glyph) = draw(c, metrics) {
                    assert_eq!(glyph.coverage.len(), (w * h) as usize);
                }
            }
        }
        assert!(
            draw(
                'a',
                Metrics {
                    cell: (9, 9),
                    baseline: 7,
                    stroke: 1
                }
            )
            .is_none()
        );
    }
}
