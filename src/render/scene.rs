//! Turns a terminal into rectangles and glyphs.

use std::iter::once;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use unicode_normalization::char::compose;
use unicode_width::UnicodeWidthChar;

use super::atlas::{Glyphs, Placed, Sequence};
use super::text::linear;
use crate::font::GlyphKey;
use crate::geometry::Layout;
use crate::graphics::{PLACEHOLDER, Picture, Pixels, Sampling};
use crate::labels::Label;
use crate::term::{Cell, Color, CursorShape, Flags, Place, Point, Span, Terminal};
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

/// What a picture is drawn on top of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    /// Only the background of the screen.
    Background,
    /// Also cells with a background of their own.
    Cells,
    /// Everything.
    Text,
}

/// An image to draw.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ScenePicture<'a> {
    pub outline: Outline,
    pub pixels: &'a Pixels,
}

/// What is known about an image without looking at its pixels.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Outline {
    pub layer: Layer,
    /// Identifies the pixels between frames.
    pub image: u64,
    /// All in pixels of the surface.
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// Columns and rows of pixels it may cover.
    pub clip: (Range<u32>, Range<u32>),
    /// Position and size of the part that is shown, in pixels of the image.
    pub source: ([f32; 2], [f32; 2]),
    pub sampling: Sampling,
}

/// Everything needed to draw one frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene<'a> {
    pub(super) background: [u8; 3],
    /// How much of what is behind the window shows where nothing is drawn.
    pub(super) transparency: f32,
    pub(super) quads: Vec<Quad>,
    /// How many of the quads are backgrounds of cells. Some pictures are drawn between them
    /// and the rest.
    pub(super) areas: usize,
    /// Quads from this one on are drawn above all pictures.
    pub(super) top: usize,
    /// The row that the bar covers.
    pub bar_row: Option<usize>,
    /// In the order they are drawn.
    pub(super) pictures: Vec<ScenePicture<'a>>,
    /// What programs can display again at any time, also if it is out of view.
    pub(super) images: Vec<u64>,
    /// The colour of ordinary text.
    pub(super) light: [u8; 3],
    /// The only colour of pictures, if they do not keep their own.
    pub(super) only_color: Option<[u8; 3]>,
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
    /// A line of its own at the edge of the window, unless it is empty.
    pub bar: &'a str,
    /// Cells of a link the user may open.
    pub link: Option<Span>,
    /// The cursor for selecting, instead of the one of the program.
    pub cursor: Option<Place>,
    /// Names of what can be chosen, on top of it.
    pub labels: &'a [Label<'a>],
    /// What the keys do if they do not go to the program, for the upper right corner.
    pub sign: &'a str,
}

impl<'a> Scene<'a> {
    /// Light and alpha where nothing is drawn. Premultiplied: what is drawn on top is opaque,
    /// or light that adds to it.
    pub(super) fn clear_color(&self) -> [f64; 4] {
        let alpha = 1.0 - f64::from(self.transparency);
        let [r, g, b] = self.background.map(|channel| linear(channel) * alpha);
        [r, g, b, alpha]
    }

    pub fn build(
        terminal: &'a Terminal,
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
        terminal: &'a Terminal,
        overlay: Overlay<'_>,
        theme: &Theme,
        layout: &Layout,
        glyphs: &mut Glyphs,
    ) -> Self {
        glyphs.begin_frame();
        let plain = theme.paint(Color::Default, Color::Default, Flags::default(), false);
        let background = plain.bg;
        let mut builder = Builder {
            theme,
            layout,
            glyphs,
            background,
            areas: Vec::new(),
            highlights: Vec::new(),
            marks: Vec::new(),
        };
        let size = terminal.size();
        let selection = terminal.selection();
        let mut bar_row = None;
        let mut bar = Vec::new();
        if !overlay.bar.is_empty() {
            // Not where the match or the link is.
            let last = size.rows().min(layout.size.rows()) - 1;
            let line = terminal.view_line(last);
            let hides = selection
                .into_iter()
                .chain(overlay.link)
                .any(|span| span.start.0 <= line && line <= span.end.0);
            let row = if hides { 0 } else { last };
            bar_row = Some(row);
            builder.bar(row, overlay.bar);
            // Programs fill the rest of the screen. They must not be able to remove letters
            // from an address, so the bar comes first.
            if builder.glyphs.is_incomplete() {
                builder.glyphs.clear();
                builder.marks.clear();
                builder.bar(row, overlay.bar);
            }
            bar.append(&mut builder.marks);
            builder.areas.clear();
        }
        let mut composed = Vec::new();
        // Composing needs to be seen even if the program hides the cursor.
        let (cursor, shape) = match overlay.cursor {
            Some(place) => (point_in_view(terminal, place), CursorShape::Block),
            None => {
                let shown = terminal.modes().cursor_visible || !overlay.preedit.is_empty();
                let cursor = cursor_in_view(terminal).filter(|_| shown);
                (cursor, terminal.cursor_shape())
            }
        };
        let block = shape == CursorShape::Block && overlay.focused;
        let keys = keys(terminal, &overlay, layout, cursor, bar_row);
        for row in 0..size.rows().min(layout.size.rows()) {
            let line = terminal.view_line(row);
            let here = keys.iter().filter(|key| key.at.row == row);
            let hidden: Vec<_> = here.map(Key::cols).collect();
            let labels = overlay.labels.iter();
            let named = labels.filter(|label| (label.at.line..=label.end.line).contains(&line));
            let named: Vec<_> = named.collect();
            let cells = &terminal.view_row(row).cells;
            for (col, cell) in cells.iter().enumerate().take(layout.size.cols()) {
                if cell.flags.contains(Flags::WIDE_SPACER) {
                    continue;
                }
                let end = col
                    + if cell.flags.contains(Flags::WIDE) {
                        2
                    } else {
                        1
                    };
                if hidden.iter().any(|key| key.start < end && col < key.end) {
                    continue;
                }
                let at = Point { row, col };
                let on_cursor = block && overlay.preedit.is_empty() && cursor == Some(at);
                let selected = terminal.is_selected(line, col);
                let mut flags = cell.flags;
                let place = Place { line, col };
                let names = |label: &&Label<'_>| label.at <= place && place < label.end;
                let named = named.iter().any(names);
                if overlay.link.is_some_and(|span| span.contains(line, col)) {
                    flags.insert(Flags::UNDERLINE);
                }
                builder.cell(Glyphic {
                    at,
                    c: cell.c,
                    marks: cell.marks(),
                    fg: cell.fg,
                    bg: cell.bg,
                    flags,
                    highlighted: on_cursor,
                    selected,
                    light: match named {
                        _ if overlay.labels.is_empty() => Light::Usual,
                        true => Light::Clear,
                        false => Light::Faint,
                    },
                });
            }
        }
        if let Some(at) = cursor {
            if overlay.preedit.is_empty() {
                if !block {
                    builder.cursor(at, shape, overlay.focused);
                } else if terminal.view_row(at.row).cells.len() <= at.col {
                    builder.filled_cursor(at);
                }
            } else {
                // Everything it consists of comes after the images.
                let marks = std::mem::take(&mut builder.marks);
                builder.preedit(at, overlay.preedit);
                composed.append(&mut builder.marks);
                builder.marks = marks;
            }
        }
        // Above everything, like composed text.
        let marks = std::mem::take(&mut builder.marks);
        for key in &keys {
            builder.key(key);
        }
        composed.append(&mut builder.marks);
        builder.marks = marks;
        let mut quads = builder.areas;
        let areas = quads.len();
        quads.append(&mut builder.highlights);
        quads.append(&mut builder.marks);
        let top = quads.len();
        quads.append(&mut composed);
        quads.append(&mut bar);
        Self {
            background,
            transparency: 1.0 - theme.opacity(),
            quads,
            areas,
            top,
            bar_row,
            pictures: pictures(terminal, layout),
            images: terminal.image_keys().collect(),
            light: plain.fg,
            only_color: theme.only_color(),
            scanline: (layout.cell.1 + 3) / 7,
        }
    }
}

/// Images in the visible view, lowest first.
fn pictures<'a>(terminal: &'a Terminal, layout: &Layout) -> Vec<ScenePicture<'a>> {
    let mut pictures: Vec<_> = terminal.pictures().collect();
    pictures.sort_by_key(|picture| (picture.z, picture.image.id));
    let (cols, rows) = (layout.size.cols() as i64, layout.size.rows() as i64);
    let (cell_w, cell_h) = (i64::from(layout.cell.0), i64::from(layout.cell.1));
    let (left, top) = (i64::from(layout.origin.0), i64::from(layout.origin.1));
    let to_scene = |picture: Picture<'a>| {
        let (col, row) = (picture.col as i64, picture.row as i64);
        // Whole cells within the grid. Nothing is negative after that.
        let edge =
            |origin: i64, cell: i64, at: i64, last: i64| (origin + cell * at.clamp(0, last)) as u32;
        let x = |col| edge(left, cell_w, col, cols);
        let y = |row| edge(top, cell_h, row, rows);
        let [source_x, source_y, source_w, source_h] = picture.source.map(|value| value as f32);
        let outline = Outline {
            // The limits are those of the protocol.
            layer: match picture.z {
                z if z < i32::MIN / 2 => Layer::Background,
                z if z < 0 => Layer::Cells,
                _ => Layer::Text,
            },
            image: picture.image.shown().key,
            position: [
                (left + cell_w * col) as f32 + picture.offset[0],
                (top + cell_h * row) as f32 + picture.offset[1],
            ],
            // Something of very flat images stays visible.
            size: picture.size.map(|side| side.max(1.0)),
            clip: (
                x(col + i64::from(picture.kept_cols.start))
                    ..x(col + i64::from(picture.kept_cols.end)),
                y(row + i64::from(picture.kept.start))..y(row + i64::from(picture.kept.end)),
            ),
            source: ([source_x, source_y], [source_w, source_h]),
            sampling: picture.sampling,
        };
        ScenePicture {
            outline,
            pixels: &picture.image.shown().pixels,
        }
    };
    pictures.into_iter().map(to_scene).collect()
}

fn is_flag_letter(c: char) -> bool {
    ('\u{1f1e6}'..='\u{1f1ff}').contains(&c)
}

/// Whether a character changes an emoji before it, or joins it to the next one.
fn is_part_of_emoji(c: char) -> bool {
    matches!(c, '\u{200d}' | '\u{fe0f}' | '\u{e0020}'..='\u{e007f}')
        || c.width() == Some(2)
        || is_flag_letter(c)
}

/// Whether text in one colour can be read on the other one.
fn differ(a: [u8; 3], b: [u8; 3]) -> bool {
    let mut channels = a.into_iter().zip(b);
    channels.any(|(a, b)| a.abs_diff(b) >= MIN_DIFFERENCE)
}

/// A colour between two, closer to the second one the larger the share is.
fn mix(from: [u8; 3], to: [u8; 3], share: f32) -> [u8; 3] {
    std::array::from_fn(|index| {
        let (from, to) = (f32::from(from[index]), f32::from(to[index]));
        (from + (to - from) * share).round() as u8
    })
}

/// Letters that are not part of the text. It makes room for them.
struct Key<'a> {
    at: Point,
    text: &'a str,
    /// The first ones are less bright.
    pressed: usize,
}

impl Key<'_> {
    fn cols(&self) -> Range<usize> {
        self.at.col..self.at.col + self.text.chars().count()
    }
}

/// The labels, and the sign in the first row where it hides nothing important.
fn keys<'a>(
    terminal: &Terminal,
    overlay: &Overlay<'a>,
    layout: &Layout,
    cursor: Option<Point>,
    bar_row: Option<usize>,
) -> Vec<Key<'a>> {
    let cols = layout.size.cols();
    let labels = overlay.labels.iter().filter_map(|label| {
        let at = point_in_view(terminal, label.at)?;
        let length = label.text.chars().count();
        // Before what it names if there is room, and over its beginning otherwise.
        let free = |cell: &&Cell| cell.c == ' ' && !cell.flags.contains(Flags::WIDE_SPACER);
        let cells = &terminal.view_row(at.row).cells;
        let before = cells.get(..at.col).unwrap_or_default();
        let blank = before.iter().rev().take(length).take_while(free).count();
        let col = (at.col - blank).min(cols.saturating_sub(length));
        Some(Key {
            at: Point { col, ..at },
            text: label.text,
            pressed: label.typed,
        })
    });
    let mut keys: Vec<_> = labels.collect();

    let length = overlay.sign.chars().count();
    // One column stays free at the edge.
    let Some(col) = cols.checked_sub(length + 1).filter(|_| length > 0) else {
        return keys;
    };
    let taken = |row: usize| {
        let line = terminal.view_line(row);
        let named = |label: &Label<'_>| {
            let end = Place {
                line,
                col: usize::MAX,
            };
            label.at <= end && Place { line, col } < label.end
        };
        bar_row == Some(row)
            || cursor.is_some_and(|at| at.row == row && at.col + 1 >= col)
            || overlay.labels.iter().any(named)
    };
    let mut rows = 0..terminal.size().rows().min(layout.size.rows());
    if let Some(row) = rows.find(|row| !taken(*row)) {
        keys.push(Key {
            at: Point { row, col },
            text: overlay.sign,
            pressed: 0,
        });
    }
    keys
}

/// Where a place is in the view, if it is.
fn point_in_view(terminal: &Terminal, place: Place) -> Option<Point> {
    let row = place.line.checked_sub(terminal.view_line(0))?;
    let row = usize::try_from(row).ok()?;
    (row < terminal.size().rows()).then_some(Point {
        row,
        col: place.col,
    })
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

/// Kinds of quads. Must match `fragment` in `text.wgsl`.
const GLYPH: u8 = 0;
/// A glyph with its own colours.
const COLORED: u8 = 85;
/// A glyph whose colours become brightness.
const SHADED: u8 = 170;
const FILLED: u8 = 255;

/// How much of its light everything without a label keeps while something has one.
const FAINT: f32 = 0.45;
/// How much light is behind selected text.
const SELECTED: f32 = 0.14;
/// Less difference between text and its background is hard to see.
const MIN_DIFFERENCE: u8 = 70;

/// How a cell looks while something has a label.
enum Light {
    Usual,
    /// It has none.
    Faint,
    /// It has one, so it must be possible to read it.
    Clear,
}

/// One cell to draw.
struct Glyphic<M> {
    at: Point,
    c: char,
    marks: M,
    fg: Color,
    bg: Color,
    flags: Flags,
    /// At the cursor.
    highlighted: bool,
    selected: bool,
    light: Light,
}

struct Builder<'a> {
    theme: &'a Theme,
    layout: &'a Layout,
    glyphs: &'a mut Glyphs,
    background: [u8; 3],
    /// Cell backgrounds, drawn below everything else.
    areas: Vec<Quad>,
    /// Backgrounds of the cursor and of selected text, which no image below the text hides.
    highlights: Vec<Quad>,
    marks: Vec<Quad>,
}

impl Builder<'_> {
    fn cell(&mut self, cell: Glyphic<impl Iterator<Item = char>>) {
        let theme = self.theme;
        let mut paint = theme.paint(cell.fg, cell.bg, cell.flags, cell.highlighted);
        match cell.light {
            Light::Usual => {}
            Light::Faint => {
                paint.fg = mix(self.background, paint.fg, FAINT);
                paint.bg = mix(self.background, paint.bg, FAINT);
            }
            Light::Clear => {
                if !differ(paint.fg, paint.bg) {
                    let plain = Flags::default();
                    paint = theme.paint(Color::Default, Color::Default, plain, false);
                }
            }
        }
        let selected = cell.selected && !cell.highlighted;
        if selected {
            // Many lines in reverse would be too bright.
            let light = self.cursor_color();
            paint.bg = mix(self.background, light, SELECTED);
            if !differ(paint.fg, paint.bg) {
                paint.fg = light;
            }
        }
        let above = cell.highlighted || selected;
        let (x, y) = self.layout.cell_origin(cell.at);
        let wide = cell.flags.contains(Flags::WIDE);
        let width = self.layout.cell.0 * if wide { 2 } else { 1 };
        // On transparent glass black is a colour too, if the program asked for it.
        let swapped = cell.flags.contains(Flags::INVERSE) != cell.highlighted;
        let chosen = swapped || cell.bg != Color::Default;
        if paint.bg != self.background || above || (chosen && self.theme.opacity() < 1.0) {
            self.area(x, y, width, paint.bg, above);
        }
        if cell.flags.contains(Flags::HIDDEN) || cell.c == PLACEHOLDER {
            return;
        }

        let mut key = GlyphKey {
            c: cell.c,
            bold: cell.flags.contains(Flags::BOLD),
            italic: cell.flags.contains(Flags::ITALIC),
            wide,
            sequence: 0,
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
        let text = || {
            once(key.c)
                .chain(separate.iter().copied())
                .collect::<String>()
        };
        let emoji = match separate.iter().any(|mark| is_part_of_emoji(*mark)) && wide {
            true => self.glyphs.sequence(&text()),
            false => Sequence::Missing,
        };
        match emoji {
            Sequence::Placed(placed) => self.placed(x, y, placed, paint.fg),
            Sequence::Pending => {}
            Sequence::Missing => {
                // The letters of an unknown flag are next to each other.
                key.wide &= !separate.iter().copied().any(is_flag_letter);
                if key.c != ' ' {
                    self.glyph(x, y, key, paint.fg);
                }
                for c in separate {
                    if is_flag_letter(c) {
                        self.glyph(x + self.layout.cell.0, y, GlyphKey { c, ..key }, paint.fg);
                    } else if !is_part_of_emoji(c) {
                        self.glyph(x, y, GlyphKey { c, ..key }, paint.fg);
                    }
                }
            }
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
            self.placed(x, y, placed, color);
        }
    }

    fn placed(&mut self, x: u32, y: u32, placed: Placed, color: [u8; 3]) {
        self.marks.push(Quad {
            position: [
                (x as i32 + placed.left) as f32,
                (y as i32 + placed.top) as f32,
            ],
            size: [placed.width as f32, placed.height as f32],
            atlas: [placed.x as f32, placed.y as f32],
            color,
            solid: match (placed.colored, self.theme.only_color()) {
                (false, _) => GLYPH,
                (true, None) => COLORED,
                (true, Some(_)) => SHADED,
            },
        });
    }

    /// Cell background; extends the previous one where possible.
    fn area(&mut self, x: u32, y: u32, width: u32, color: [u8; 3], highlighted: bool) {
        let areas = if highlighted {
            &mut self.highlights
        } else {
            &mut self.areas
        };
        if let Some(last) = areas.last_mut()
            && last.color == color
            && last.position[1] == y as f32
            && last.position[0] + last.size[0] == x as f32
        {
            last.size[0] += width as f32;
            return;
        }
        areas.push(filled(x, y, width, self.layout.cell.1, color));
    }

    fn rect(&mut self, x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) {
        self.marks.push(filled(x, y, width, height, color));
    }

    /// Letters that shine more than others.
    fn key(&mut self, key: &Key<'_>) {
        let cell_w = self.layout.cell.0;
        let (x, y) = self.layout.cell_origin(key.at);
        let light = self.cursor_color();
        // Phosphor that gets much more than usual looks almost white.
        let hot = mix(light, [255; 3], 0.55);
        for (index, c) in key.text.chars().enumerate() {
            let glyph = GlyphKey {
                c: c.to_ascii_uppercase(),
                bold: true,
                italic: false,
                wide: false,
                sequence: 0,
            };
            let color = if index < key.pressed { light } else { hot };
            let x = x + index as u32 * cell_w;
            self.glyph(x, y, glyph, color);
        }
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

    /// A whole row in reverse. If the text is too long, its end is what matters.
    fn bar(&mut self, row: usize, text: &str) {
        let cols = self.layout.size.cols();
        let (x, y) = self.layout.cell_origin(Point { row, col: 0 });
        let width = self.layout.cell.0 * cols as u32;
        self.rect(x, y, width, self.layout.cell.1, self.cursor_color());
        let mut left: usize = text.chars().filter_map(char::width).sum();
        let mut col = 0;
        for c in text.chars() {
            let width = c.width().unwrap_or(0);
            if width == 0 {
                continue;
            }
            if left <= cols {
                let mut flags = Flags::INVERSE;
                if width > 1 {
                    flags.insert(Flags::WIDE);
                }
                self.cell(Glyphic {
                    light: Light::Usual,
                    at: Point { row, col },
                    c,
                    marks: std::iter::empty(),
                    fg: Color::Default,
                    bg: Color::Default,
                    flags,
                    highlighted: false,
                    selected: false,
                });
                col += width;
            } else {
                left -= width;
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
                light: Light::Usual,
                at: cell_at,
                c,
                marks: std::iter::empty(),
                fg: Color::Default,
                bg: Color::Default,
                flags,
                highlighted: false,
                selected: false,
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
        solid: FILLED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FontConfig, ScreenConfig};
    use crate::font::Fonts;
    use crate::term::Size;

    /// Programs can fill the texture for glyphs with what is on the screen.
    #[test]
    fn letters_of_the_bar_have_room_before_anything_else() {
        // So large that few glyphs fit.
        let fonts = Fonts::new(&FontConfig::default(), 600.0, || {}).unwrap();
        let cell = fonts.metrics().cell;
        let size = Size::new(40, 6);
        let layout = Layout::new(Layout::surface_for(size, cell, 0), cell, 0);
        let theme = Theme::new(&ScreenConfig::default());
        let mut glyphs = Glyphs::new(fonts);
        let bar = Overlay {
            bar: "evil.zkq",
            ..Overlay::default()
        };
        let mut letters = |text: &str, overlay: Overlay<'_>| {
            let mut terminal = Terminal::new(size, 0, theme.reported_colors());
            terminal.feed(text.as_bytes());
            let scene = Scene::build(&terminal, overlay, &theme, &layout, &mut glyphs);
            let count = |quads: &[Quad]| quads.iter().filter(|quad| quad.solid == GLYPH).count();
            (count(&scene.quads), count(&scene.quads[scene.top..]))
        };
        let crowd = "ABCDEFGHIJLMN\x1b[1mABCDEFGHIJLMN\x1b[3mABCDEFGHIJLMN";
        let (crowded, _) = letters(crowd, Overlay::default());
        assert!(crowded < 39, "everything fits");
        assert_eq!(letters(crowd, bar).1, bar.bar.len());
        // They stay there.
        assert_eq!(letters(crowd, bar).1, bar.bar.len());
    }
}
