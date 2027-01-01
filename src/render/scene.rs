//! Turns a terminal into rectangles and glyphs.

use bytemuck::{Pod, Zeroable};
use unicode_normalization::char::compose;
use unicode_width::UnicodeWidthChar;

use super::atlas::Glyphs;
use crate::font::GlyphKey;
use crate::geometry::Layout;
use crate::term::{Color, CursorShape, Flags, Point, Terminal};
use crate::theme::Theme;

/// A rectangle as the GPU sees it. Must match `Quad` in `text.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(super) struct Quad {
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// Top left corner in the atlas, for glyphs.
    pub atlas: [f32; 2],
    pub color: [u8; 3],
    /// 255 for a filled rectangle, 0 for a glyph.
    pub solid: u8,
}

/// Everything needed to draw one frame of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    pub(super) background: [u8; 3],
    /// How much of what is behind the window shows where nothing is drawn.
    pub(super) transparency: f32,
    pub(super) quads: Vec<Quad>,
    /// Height of a scanline in pixels; grows with the text so it looks the same on
    /// high-resolution monitors.
    pub(super) scanline: u32,
}

/// What to draw besides the terminal contents.
#[derive(Debug, Clone, Copy, Default)]
pub struct Overlay<'a> {
    /// The window has the keyboard focus.
    pub focused: bool,
    /// Text being composed by the input method, shown at the cursor.
    pub preedit: &'a str,
}

impl Scene {
    pub fn build(
        terminal: &Terminal,
        overlay: Overlay<'_>,
        theme: &Theme,
        layout: &Layout,
        glyphs: &mut Glyphs,
    ) -> Self {
        let scene = Self::build_once(terminal, overlay, theme, layout, glyphs);
        if !glyphs.recover_from_overflow() {
            return scene;
        }
        Self::build_once(terminal, overlay, theme, layout, glyphs)
    }

    fn build_once(
        terminal: &Terminal,
        overlay: Overlay<'_>,
        theme: &Theme,
        layout: &Layout,
        glyphs: &mut Glyphs,
    ) -> Self {
        glyphs.begin_frame();
        let background = theme
            .paint(Color::Default, Color::Default, Flags::default(), false)
            .bg;
        let mut builder = Builder {
            theme,
            layout,
            glyphs,
            background,
            areas: Vec::new(),
            marks: Vec::new(),
        };
        let size = terminal.size();
        let selection = terminal.selection();
        // Composing needs to be seen even if the program hides the cursor.
        let cursor = cursor_in_view(terminal)
            .filter(|_| terminal.modes().cursor_visible || !overlay.preedit.is_empty());
        let block = terminal.cursor_shape() == CursorShape::Block && overlay.focused;
        for row in 0..size.rows().min(layout.size.rows()) {
            let line = terminal.view_line(row);
            let cells = &terminal.view_row(row).cells;
            for (col, cell) in cells.iter().enumerate().take(layout.size.cols()) {
                if cell.flags.contains(Flags::WIDE_SPACER) {
                    continue;
                }
                let at = Point { row, col };
                let on_cursor = block && overlay.preedit.is_empty() && cursor == Some(at);
                let selected = selection.is_some_and(|span| span.contains(line, col));
                builder.cell(Glyphic {
                    at,
                    c: cell.c,
                    marks: cell.marks(),
                    fg: cell.fg,
                    bg: cell.bg,
                    flags: cell.flags,
                    highlighted: on_cursor != selected,
                });
            }
        }
        if let Some(at) = cursor {
            if overlay.preedit.is_empty() {
                if !block {
                    builder.cursor(at, terminal.cursor_shape(), overlay.focused);
                } else if terminal.view_row(at.row).cells.len() <= at.col {
                    builder.filled_cursor(at);
                }
            } else {
                builder.preedit(at, overlay.preedit);
            }
        }
        let mut quads = builder.areas;
        quads.append(&mut builder.marks);
        Self {
            background,
            transparency: 1.0 - theme.opacity(),
            quads,
            scanline: (layout.cell.1 + 3) / 7,
        }
    }
}

/// Cursor cell within the view, unless it is scrolled out.
fn cursor_in_view(terminal: &Terminal) -> Option<Point> {
    let mut at = terminal.cursor();
    at.row += terminal.view_offset();
    (at.row < terminal.size().rows()).then(|| {
        let cells = &terminal.view_row(at.row).cells;
        let on_spacer = cells
            .get(at.col)
            .is_some_and(|cell| cell.flags.contains(Flags::WIDE_SPACER));
        at.col -= usize::from(on_spacer);
        at
    })
}

/// One cell to draw.
struct Glyphic<M> {
    at: Point,
    c: char,
    marks: M,
    fg: Color,
    bg: Color,
    flags: Flags,
    highlighted: bool,
}

struct Builder<'a> {
    theme: &'a Theme,
    layout: &'a Layout,
    glyphs: &'a mut Glyphs,
    background: [u8; 3],
    /// Cell backgrounds, drawn below everything else.
    areas: Vec<Quad>,
    marks: Vec<Quad>,
}

impl Builder<'_> {
    fn cell(&mut self, cell: Glyphic<impl Iterator<Item = char>>) {
        let paint = self
            .theme
            .paint(cell.fg, cell.bg, cell.flags, cell.highlighted);
        let (x, y) = self.layout.cell_origin(cell.at);
        let wide = cell.flags.contains(Flags::WIDE);
        let width = self.layout.cell.0 * if wide { 2 } else { 1 };
        // On transparent glass black is a colour too, if the program asked for it.
        let swapped = cell.flags.contains(Flags::INVERSE) != cell.highlighted;
        let chosen = swapped || cell.bg != Color::Default;
        if paint.bg != self.background || (chosen && self.theme.opacity() < 1.0) {
            self.area(x, y, width, paint.bg);
        }
        if cell.flags.contains(Flags::HIDDEN) {
            return;
        }

        let mut key = GlyphKey {
            c: cell.c,
            bold: cell.flags.contains(Flags::BOLD),
            italic: cell.flags.contains(Flags::ITALIC),
            wide,
        };
        // Programs may send a base character and its mark separately where a combined
        // character exists, e.g. kana in file names from macOS.
        let mut separate = Vec::new();
        for mark in cell.marks {
            match compose(key.c, mark) {
                Some(composed) if separate.is_empty() => key.c = composed,
                _ => separate.push(mark),
            }
        }
        if key.c != ' ' {
            self.glyph(x, y, key, paint.fg);
        }
        for c in separate {
            self.glyph(x, y, GlyphKey { c, ..key }, paint.fg);
        }

        let metrics = self.glyphs.metrics();
        let stroke = metrics.stroke;
        if cell.flags.contains(Flags::UNDERLINE) {
            let top = (metrics.baseline + stroke).min(metrics.cell.1.saturating_sub(stroke));
            self.rect(x, y + top, width, stroke, paint.fg);
        }
        if cell.flags.contains(Flags::STRIKE) {
            self.rect(x, y + metrics.baseline * 2 / 3, width, stroke, paint.fg);
        }
    }

    fn glyph(&mut self, x: u32, y: u32, key: GlyphKey, color: [u8; 3]) {
        if let Some(placed) = self.glyphs.get(key) {
            self.marks.push(Quad {
                position: [
                    (x as i32 + placed.left) as f32,
                    (y as i32 + placed.top) as f32,
                ],
                size: [placed.width as f32, placed.height as f32],
                atlas: [placed.x as f32, placed.y as f32],
                color,
                solid: 0,
            });
        }
    }

    /// Cell background; extends the previous one where possible.
    fn area(&mut self, x: u32, y: u32, width: u32, color: [u8; 3]) {
        if let Some(last) = self.areas.last_mut()
            && last.color == color
            && last.position[1] == y as f32
            && last.position[0] + last.size[0] == x as f32
        {
            last.size[0] += width as f32;
            return;
        }
        self.areas
            .push(filled(x, y, width, self.layout.cell.1, color));
    }

    fn rect(&mut self, x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) {
        self.marks.push(filled(x, y, width, height, color));
    }

    fn cursor_color(&self) -> [u8; 3] {
        self.theme
            .paint(Color::Default, Color::Default, Flags::default(), false)
            .fg
    }

    /// Block cursor where the row has no cell to highlight.
    fn filled_cursor(&mut self, at: Point) {
        let (x, y) = self.layout.cell_origin(at);
        let (w, h) = self.layout.cell;
        self.rect(x, y, w, h, self.cursor_color());
    }

    fn cursor(&mut self, at: Point, shape: CursorShape, focused: bool) {
        let (x, y) = self.layout.cell_origin(at);
        let (w, h) = self.layout.cell;
        let stroke = self.glyphs.metrics().stroke.min(w).min(h);
        let color = self.cursor_color();
        match (focused, shape) {
            (true, CursorShape::Underline) => {
                let thick = (2 * stroke).min(h);
                self.rect(x, y + h - thick, w, thick, color);
            }
            (true, CursorShape::Bar) => self.rect(x, y, (2 * stroke).min(w), h, color),
            (false, _) | (true, CursorShape::Block) => {
                self.rect(x, y, w, stroke, color);
                self.rect(x, y + h - stroke, w, stroke, color);
                self.rect(x, y, stroke, h, color);
                self.rect(x + w - stroke, y, stroke, h, color);
            }
        }
    }

    /// Composed text over the cells at the cursor, moved left if it would not fit.
    fn preedit(&mut self, at: Point, text: &str) {
        let cols = self.layout.size.cols();
        let total: usize = text.chars().filter_map(char::width).sum();
        let mut col = at.col.min(cols.saturating_sub(total));
        for c in text.chars() {
            let width = c.width().unwrap_or(0);
            if width == 0 {
                continue;
            }
            if col + width > cols {
                break;
            }
            let mut flags = Flags::UNDERLINE;
            if width > 1 {
                flags.insert(Flags::WIDE);
            }
            let cell_at = Point { row: at.row, col };
            // Hides the text below.
            let (x, y) = self.layout.cell_origin(cell_at);
            let (w, h) = (self.layout.cell.0 * width as u32, self.layout.cell.1);
            self.rect(x, y, w, h, self.background);
            self.cell(Glyphic {
                at: cell_at,
                c,
                marks: std::iter::empty(),
                fg: Color::Default,
                bg: Color::Default,
                flags,
                highlighted: false,
            });
            col += width;
        }
    }
}

fn filled(x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) -> Quad {
    Quad {
        position: [x as f32, y as f32],
        size: [width as f32, height as f32],
        atlas: [0.0; 2],
        color,
        solid: 255,
    }
}
