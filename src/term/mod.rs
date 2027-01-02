//! The terminal: applies parsed output to screens, modes and the cursor.
//!
//! Nothing here performs IO. Answers for the program are collected by
//! [`Terminal::take_replies`], everything the surrounding application has to act on by
//! [`Terminal::take_events`].

mod cell;
mod commands;
mod grid;
mod link;
#[cfg(test)]
mod picture_tests;
mod search;
mod selection;
#[cfg(test)]
mod tests;

use std::iter::once;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;
use std::time::Instant;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub use cell::{Cell, Color, Flags, Row};
use commands::Commands;
use grid::Insertion;
pub use grid::{Grid, Point};
pub use link::Link;
use search::Progress;
pub use search::{Search, Seek};
use selection::Selection;
pub use selection::{Anchor, Place, SelectionKind, Span};

use crate::graphics::{Canvas, Graphics, PLACEHOLDER, Picture, placeholder};
use crate::vt::{Action, Csi, Params, Parser};

/// Replies beyond this are dropped; a program that never reads them cannot use memory.
const MAX_REPLIES: usize = 64 * 1024;
const MAX_TITLE_CHARS: usize = 256;
const TAB_WIDTH: usize = 8;
/// Makes one emoji out of those around it.
const JOINER: char = '\u{200d}';
/// Asks for a picture instead of text.
const EMOJI_STYLE: char = '\u{fe0f}';
/// Rows that displaying one image can scroll at most.
const MAX_IMAGE_SCROLL: usize = 500;

/// Terminal dimensions in cells: at least one row, and at least two columns so that every
/// wide character fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    /// Largest accepted dimension; keeps a hostile or broken size from using all memory.
    pub const MAX: usize = 2000;

    pub fn new(cols: usize, rows: usize) -> Self {
        // In range for u16 after clamping.
        Self {
            cols: cols.clamp(2, Self::MAX) as u16,
            rows: rows.clamp(1, Self::MAX) as u16,
        }
    }

    pub fn cols(self) -> usize {
        usize::from(self.cols)
    }

    pub fn rows(self) -> usize {
        usize::from(self.rows)
    }
}

/// Something the application has to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Title(String),
    /// The program asked to put this text on the clipboard. Still base64-encoded.
    SetClipboard {
        /// For the primary selection instead of the clipboard.
        primary: bool,
        data: String,
    },
    /// The shell started a command.
    CommandStarted,
    /// The command is over and the shell is back.
    CommandEnded {
        failed: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// Which mouse events the program wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseMode {
    #[default]
    Off,
    /// Presses and releases.
    Click,
    /// Also motion while a button is held.
    Drag,
    /// All motion.
    Motion,
}

/// Modes that influence input or drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub focus_events: bool,
    pub mouse: MouseMode,
    pub mouse_sgr: bool,
    /// Wheel sends arrow keys on the alternate screen.
    pub alternate_scroll: bool,
    pub cursor_visible: bool,
    /// The program is in the middle of an update; drawing should wait.
    pub synchronized: bool,
    pub(crate) autowrap: bool,
    pub(crate) origin: bool,
    pub(crate) insert: bool,
    pub(crate) newline: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            app_cursor: false,
            bracketed_paste: false,
            focus_events: false,
            mouse: MouseMode::Off,
            mouse_sgr: false,
            alternate_scroll: true,
            cursor_visible: true,
            synchronized: false,
            autowrap: true,
            origin: false,
            insert: false,
            newline: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Pen {
    fg: Color,
    bg: Color,
    underline: Color,
    flags: Flags,
}

/// Cursor state, as saved and restored by DECSC and DECRC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Cursor {
    at: Point,
    pen: Pen,
    /// The last column was written; the next character wraps first.
    pending_wrap: bool,
    /// For G0 and G1: whether DEC line drawing is designated.
    line_drawing: [bool; 2],
    /// Whether G1 is active (SO) instead of G0 (SI).
    shifted: bool,
    origin: bool,
}

impl Cursor {
    fn insertion(&self) -> Insertion {
        Insertion {
            row: self.at.row,
            col: self.at.col + usize::from(self.pending_wrap),
        }
    }

    fn insert_at(&mut self, at: Insertion, size: Size) {
        let last = size.cols() - 1;
        self.at = Point {
            row: at.row,
            col: at.col.min(last),
        };
        self.pending_wrap = at.col > last;
    }
}

#[derive(Debug)]
struct Screen {
    grid: Grid,
    cursor: Cursor,
    saved: Cursor,
}

impl Screen {
    fn new(size: Size, history: usize) -> Self {
        Self {
            grid: Grid::new(size, history),
            cursor: Cursor::default(),
            saved: Cursor::default(),
        }
    }
}

/// Colours reported to programs that ask for them, as RGB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportedColors {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
}

#[derive(Debug)]
pub struct Terminal {
    parser: Parser,
    state: State,
}

#[derive(Debug)]
struct State {
    size: Size,
    history_limit: usize,
    primary: Screen,
    alternate: Screen,
    on_alternate: bool,
    /// Scrolling region.
    region: Range<usize>,
    tabs: Vec<bool>,
    modes: Modes,
    cursor_shape: CursorShape,
    last_printed: Option<char>,
    /// Nothing but text came since the last character, so the next one may belong to it.
    may_join: bool,
    /// Width and height in pixels, zero while unknown.
    cell: (u32, u32),
    graphics: Graphics,
    commands: Commands,
    /// The shell started a command that did not end yet.
    command_runs: bool,
    /// Belongs to the text that is printed next.
    link: Option<Arc<str>>,
    links: link::Store,
    colors: ReportedColors,
    replies: Vec<u8>,
    events: Vec<Event>,
    dirty: bool,
    /// Rows the view is scrolled back into history.
    view_offset: usize,
    selection: Option<Selection>,
}

impl Terminal {
    pub fn new(size: Size, history_limit: usize, colors: ReportedColors) -> Self {
        Self {
            parser: Parser::new(),
            state: State::new(size, history_limit, colors),
        }
    }

    /// Processes program output.
    pub fn feed(&mut self, bytes: &[u8]) {
        let state = &mut self.state;
        self.parser
            .advance(bytes, &mut |action| state.apply(action));
        state.dirty |= !bytes.is_empty();
    }

    pub fn resize(&mut self, size: Size) {
        self.resize_with(size, []);
    }

    /// Also changes places so that they stay with their text.
    pub fn resize_with<'a>(&mut self, size: Size, places: impl IntoIterator<Item = &'a mut Place>) {
        let mut places: Vec<&mut Place> = places.into_iter().collect();
        self.state.resize(size, &mut places);
    }

    /// Tells programs that ask how many pixels a cell has.
    pub fn set_cell_size(&mut self, cell: (u32, u32)) {
        if cell != self.state.cell {
            self.state.cell = cell;
            self.state.graphics.rescale(cell);
            self.state.dirty = true;
        }
    }

    /// Images in the visible view, in no particular order.
    pub fn pictures(&self) -> impl Iterator<Item = Picture<'_>> {
        let first = self.view_line(0);
        let lines = first..first + self.size().rows() as u64;
        let graphics = &self.state.graphics;
        // Looking for placeholders in the whole view only makes sense if one can have a meaning.
        let virtuals = graphics.virtuals().into_iter();
        let tiles = virtuals.flat_map(move |virtuals| {
            (0..self.size().rows()).flat_map(move |row| {
                let tiles = placeholder::tiles(&self.view_row(row).cells);
                virtuals.show(row, tiles, self.state.cell)
            })
        });
        graphics
            .pictures(self.state.on_alternate, lines, self.state.cell)
            .chain(tiles)
    }

    /// Keys of the pixels that all images show now, also if they are out of view.
    pub fn image_keys(&self) -> impl Iterator<Item = u64> {
        let images = self.state.graphics.images().iter();
        images.map(|image| image.shown().key)
    }

    /// Goes on with the animations of visible images. Returns when the next frame is due.
    pub fn animate(&mut self, now: Instant) -> Option<Instant> {
        if !self.state.graphics.is_animated() {
            return None;
        }
        let visible = self.pictures().map(|picture| picture.image.key).collect();
        let (changed, next) = self.state.graphics.advance(&visible, now);
        self.state.dirty |= changed;
        next
    }

    #[cfg(test)]
    fn picture_count(&self) -> usize {
        self.state.graphics.placement_count()
    }

    #[cfg(test)]
    fn images(&self) -> &[crate::graphics::Image] {
        self.state.graphics.images()
    }

    pub fn size(&self) -> Size {
        self.state.size
    }

    pub fn modes(&self) -> &Modes {
        &self.state.modes
    }

    /// Gives up waiting for the end of a synchronized update.
    pub fn end_synchronized(&mut self) {
        self.state.modes.synchronized = false;
        self.state.dirty = true;
    }

    pub fn on_alternate_screen(&self) -> bool {
        self.state.on_alternate
    }

    /// Cursor position on the screen, ignoring how far the view is scrolled back.
    pub fn cursor(&self) -> Point {
        self.state.screen().cursor.at
    }

    pub fn cursor_shape(&self) -> CursorShape {
        self.state.cursor_shape
    }

    /// Screen row `row`, ignoring how far the view is scrolled back.
    pub fn row(&self, row: usize) -> &Row {
        self.state.screen().grid.row(row)
    }

    /// Row `row` of the visible view. Rows from history may be shorter than the screen.
    pub fn view_row(&self, row: usize) -> &Row {
        static EMPTY: Row = Row {
            cells: Vec::new(),
            wrapped: false,
        };
        self.state
            .screen()
            .grid
            .line(self.view_line(row))
            .unwrap_or(&EMPTY)
    }

    /// The stable numbers of all lines there are.
    pub fn lines(&self) -> RangeInclusive<u64> {
        let grid = &self.state.screen().grid;
        grid.first_line()..=grid.last_line()
    }

    /// The line with a stable number, if there is one.
    pub fn line(&self, number: u64) -> Option<&Row> {
        self.state.screen().grid.line(number)
    }

    /// Where the cursor is, or the nearest place that is in the view.
    pub fn place_in_view(&self) -> Place {
        let cursor = self.cursor();
        let row = cursor.row.saturating_add(self.view_offset());
        Place {
            line: self.view_line(row.min(self.size().rows() - 1)),
            col: cursor.col.min(self.size().cols() - 1),
        }
    }

    /// Scrolls to the last prompt above the first line of the view. Returns whether the shell
    /// told where one is.
    pub fn show_previous_prompt(&mut self) -> bool {
        let top = self.view_line(0);
        self.show_prompt(|commands| commands.before(top))
    }

    /// Scrolls to the next prompt below the first line of the view.
    pub fn show_next_prompt(&mut self) -> bool {
        let top = self.view_line(0);
        self.show_prompt(|commands| commands.after(top))
    }

    fn show_prompt(&mut self, find: impl FnOnce(&Commands) -> Option<u64>) -> bool {
        if self.state.on_alternate {
            return false;
        }
        let Some(line) = find(&self.state.commands) else {
            return false;
        };
        let rows = self.view_line(0) as i128 - i128::from(line);
        self.scroll_view(isize::try_from(rows).unwrap_or(0));
        true
    }

    /// What the last command that ended has written.
    pub fn last_output(&self) -> Option<String> {
        let (from, to) = self.state.commands.last_output()?;
        let anchor = |place: Place| Anchor {
            line: place.line,
            col: place.col,
            right_half: false,
        };
        let grid = &self.state.primary.grid;
        let output = Selection::new(SelectionKind::Character, anchor(from), anchor(to), grid);
        let mut text = output.text(grid)?;
        text.truncate(text.trim_end_matches('\n').len());
        (!text.is_empty()).then_some(text)
    }

    /// Scrolls no further than needed to have this line in the view.
    pub fn show_line(&mut self, line: u64) {
        let top = self.view_line(0);
        let bottom = self.view_line(self.size().rows() - 1);
        let rows = if line < top {
            isize::try_from(top - line).unwrap_or(isize::MAX)
        } else {
            isize::try_from(line.saturating_sub(bottom)).map_or(isize::MIN, |rows| -rows)
        };
        self.scroll_view(rows);
    }

    /// Stable line number of view row `row`.
    pub fn view_line(&self, row: usize) -> u64 {
        self.state.screen().grid.line_number(row) - self.state.view_offset as u64
    }

    /// How many rows the view is scrolled back.
    pub fn view_offset(&self) -> usize {
        self.state.view_offset
    }

    /// Scrolls the view: positive into history, negative towards the present.
    pub fn scroll_view(&mut self, rows: isize) {
        let state = &mut self.state;
        let offset = state
            .view_offset
            .saturating_add_signed(rows)
            .min(state.screen().grid.history_len());
        state.dirty |= offset != state.view_offset;
        state.view_offset = offset;
    }

    /// Starts a selection at `at`.
    pub fn select(&mut self, kind: SelectionKind, at: Anchor) {
        let grid = &self.state.screen().grid;
        self.state.selection = Some(Selection::new(kind, at, at, grid));
        self.state.dirty = true;
    }

    /// Moves the end of the selection, if there is one.
    pub fn extend_selection(&mut self, to: Anchor) {
        let grid = &self.state.screen().grid;
        if let Some(selection) = &self.state.selection {
            let extended = selection.extended(to, grid);
            self.state.dirty |= extended.span() != selection.span();
            self.state.selection = Some(extended);
        }
    }

    /// Selects everything between two places, including both.
    pub fn select_between(&mut self, kind: SelectionKind, from: Place, to: Place) {
        let (first, last) = if from <= to { (from, to) } else { (to, from) };
        // A mouse is never in the right half of a wide character, but here all of it counts.
        let wide = self.line(last.line).and_then(|row| row.cells.get(last.col));
        let wide = wide.is_some_and(|cell| cell.flags.contains(Flags::WIDE));
        let last = Place {
            col: last.col + usize::from(wide),
            ..last
        };
        let anchor = |place: Place, right_half| Anchor {
            line: place.line,
            col: place.col,
            right_half,
        };
        let grid = &self.state.screen().grid;
        let selection = Selection::new(kind, anchor(first, false), anchor(last, true), grid);
        let same = |old: &Selection| old.cells() == selection.cells();
        if !self.state.selection.as_ref().is_some_and(same) {
            self.state.selection = Some(selection);
            self.state.dirty = true;
        }
    }

    /// Programs end a selection by changing its text.
    pub fn has_selection(&self) -> bool {
        self.state.selection.is_some()
    }

    /// Whether the cell in this line is selected.
    pub fn is_selected(&self, line: u64, col: usize) -> bool {
        let selection = self.state.selection.as_ref();
        selection.is_some_and(|selection| selection.contains(line, col))
    }

    /// The address at a cell of the view that can be opened.
    pub fn link_at(&self, at: Point) -> Option<Link> {
        link::at(&self.state.screen().grid, self.view_line(at.row), at.col)
    }

    /// The addresses in cells that belong together, by their index. Those of programs, which may
    /// have another text, are not among them.
    pub fn addresses(cells: &[&Cell]) -> Vec<(Range<usize>, Arc<str>)> {
        link::in_cells(cells)
    }

    pub fn clear_selection(&mut self) {
        self.state.dirty |= self.state.selection.take().is_some();
    }

    /// Begins to look for the next place with `text`. The first one is looked for from the end
    /// of the view upwards.
    pub fn start_search(&self, text: &str, seek: Seek) -> Search {
        let from = match self.selection() {
            Some(span) => span.start,
            None => (self.view_line(self.size().rows() - 1), usize::MAX - 1),
        };
        Search::new(&self.state.screen().grid, text, from, seek)
    }

    /// Begins to look for the next place with `text` from a certain one on.
    pub fn start_search_at(&self, text: &str, from: Place, seek: Seek) -> Search {
        Search::new(&self.state.screen().grid, text, (from.line, from.col), seek)
    }

    /// Looks further, until `until` at the latest. Selects what was found and brings it into
    /// view, or selects nothing if there is none. Returns whether something was found once that
    /// is known.
    pub fn search(&mut self, search: &mut Search, until: Instant) -> Option<bool> {
        let span = match search.advance(&self.state.screen().grid, until) {
            Progress::More => return None,
            Progress::Done(Some(span)) => span,
            Progress::Done(None) => {
                self.clear_selection();
                return Some(false);
            }
        };
        let anchor = |(line, col), right_half| Anchor {
            line,
            col,
            right_half,
        };
        self.select(SelectionKind::Character, anchor(span.start, false));
        self.extend_selection(anchor((span.end.0, span.end.1 - 1), true));
        self.reveal(span.start.0);
        Some(true)
    }

    /// Scrolls the view to the line with this number if it is not in it.
    fn reveal(&mut self, line: u64) {
        let rows = self.size().rows();
        let top = self.view_line(0);
        if (top..top + rows as u64).contains(&line) {
            return;
        }
        // To the middle, for some context.
        let newest = self.state.screen().grid.line_number(0);
        let wanted = (newest + rows as u64 / 2).saturating_sub(line);
        let wanted = usize::try_from(wanted).unwrap_or(usize::MAX);
        self.scroll_view(isize::MIN);
        self.scroll_view(isize::try_from(wanted).unwrap_or(isize::MAX));
    }

    /// The selected cells.
    pub fn selection(&self) -> Option<Span> {
        self.state.selection.as_ref()?.span()
    }

    pub fn selected_text(&self) -> Option<String> {
        let selection = self.state.selection.as_ref()?;
        selection.text(&self.state.screen().grid)
    }

    /// Bytes to send back to the program.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.state.replies)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.state.events)
    }

    /// Changes the colours that are reported to programs.
    pub fn set_colors(&mut self, colors: ReportedColors) {
        self.state.colors = colors;
    }

    /// Whether anything visible may have changed since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.state.dirty)
    }

    /// Visible screen text, one line per row, without trailing blanks.
    pub fn screen_text(&self) -> String {
        let mut out = String::new();
        for row in 0..self.size().rows() {
            let cells = &self.row(row).cells;
            let mut line = String::new();
            push_text(cells, &mut line);
            out.push_str(line.trim_end_matches(' '));
            out.push('\n');
        }
        out.truncate(out.trim_end_matches('\n').len());
        out
    }
}

/// Appends the text of `cells`, skipping cells that only belong to a wide neighbour.
fn push_text(cells: &[Cell], out: &mut String) {
    for cell in cells {
        if cell.flags.contains(Flags::WIDE_SPACER) || cell.flags.contains(Flags::WRAP_PAD) {
            continue;
        }
        if cell.c == PLACEHOLDER {
            // Part of an image, not text.
            out.push(' ');
            continue;
        }
        out.push(cell.c);
        out.extend(cell.marks());
    }
}

fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|col| col % TAB_WIDTH == 0).collect()
}

impl State {
    fn new(size: Size, history_limit: usize, colors: ReportedColors) -> Self {
        Self {
            size,
            history_limit,
            primary: Screen::new(size, history_limit),
            alternate: Screen::new(size, 0),
            on_alternate: false,
            region: 0..size.rows(),
            tabs: default_tabs(size.cols()),
            modes: Modes::default(),
            cursor_shape: CursorShape::default(),
            last_printed: None,
            may_join: false,
            colors,
            cell: (0, 0),
            graphics: Graphics::default(),
            commands: Commands::default(),
            command_runs: false,
            link: None,
            links: link::Store::default(),
            replies: Vec::new(),
            events: Vec::new(),
            dirty: true,
            view_offset: 0,
            selection: None,
        }
    }

    fn screen(&self) -> &Screen {
        if self.on_alternate {
            &self.alternate
        } else {
            &self.primary
        }
    }

    fn screen_mut(&mut self) -> &mut Screen {
        if self.on_alternate {
            &mut self.alternate
        } else {
            &mut self.primary
        }
    }

    fn cursor(&mut self) -> &mut Cursor {
        &mut self.screen_mut().cursor
    }

    /// Forgets the selection if it includes text in `rows`, which is about to change.
    fn touch(&mut self, rows: Range<usize>) {
        let Some(selection) = &self.selection else {
            return;
        };
        let grid = &self.screen().grid;
        let changed = selection.span().is_some_and(|span| {
            span.start.0 < grid.line_number(rows.end) && grid.line_number(rows.start) <= span.end.0
        });
        if changed {
            self.selection = None;
        }
    }

    /// Row the cursor is on, for changing it.
    fn cursor_row(&mut self) -> &mut Row {
        let row = self.cursor().at.row;
        self.touch(row..row + 1);
        self.screen_mut().grid.row_mut(row)
    }

    fn resize(&mut self, size: Size, places: &mut [&mut Place]) {
        if size == self.size {
            return;
        }
        self.may_join = false;
        let primary = &mut self.primary;
        let mut anchors = self.graphics.anchors();
        let images = anchors.len();
        anchors.extend(self.commands.anchors());
        let marks = anchors.len();
        if !self.on_alternate {
            anchors.extend(places.iter().map(|place| (place.line, place.col)));
        }
        let at = primary
            .grid
            .reflow(size, primary.cursor.insertion(), &mut anchors);
        primary.cursor.insert_at(at, size);
        for (place, (line, col)) in places.iter_mut().zip(anchors.drain(marks..)) {
            **place = Place { line, col };
        }
        self.commands.follow(&anchors.split_off(images));
        let grid = &primary.grid;
        if !anchors.is_empty() {
            let text = grid.lines_with_text();
            self.graphics
                .follow(&anchors, (self.size.cols(), size.cols()), |lines| {
                    let next = text.partition_point(|line| *line < lines.start);
                    text.get(next).is_none_or(|line| *line >= lines.end)
                });
        }
        self.graphics.forget_before(false, grid.first_line());
        self.commands.forget_before(grid.first_line());
        let alternate = &mut self.alternate;
        let old = alternate.cursor.insertion();
        let at = alternate.grid.crop(size, old);
        if self.on_alternate {
            // Rows at the top are gone.
            let gone = (old.row - at.row) as u64;
            for place in places.iter_mut() {
                place.line = place.line.saturating_sub(gone);
            }
        }
        alternate.cursor.insert_at(at, size);
        for screen in [&mut self.primary, &mut self.alternate] {
            let mut at = screen.saved.insertion();
            at.row = at.row.min(size.rows() - 1);
            screen.saved.insert_at(at, size);
        }
        let old_cols = self.tabs.len();
        self.tabs.truncate(size.cols());
        self.tabs
            .extend((old_cols..size.cols()).map(|col| col % TAB_WIDTH == 0));
        self.size = size;
        self.region = 0..size.rows();
        self.view_offset = self.view_offset.min(self.screen().grid.history_len());
        // Line numbers mean something else now.
        self.selection = None;
        self.dirty = true;
    }

    fn apply(&mut self, action: Action<'_>) {
        self.may_join &= matches!(action, Action::Print(_));
        match action {
            Action::Print(c) => self.print(c),
            Action::Execute(byte) => self.execute(byte),
            Action::Csi(csi) => self.csi(csi),
            Action::Esc {
                intermediates,
                last,
            } => self.esc(intermediates, last),
            Action::Osc(body) => self.osc(body),
            Action::Apc(body) => {
                if let Some(body) = body.strip_prefix(b"G") {
                    self.graphics_command(body);
                }
            }
        }
    }

    fn graphics_command(&mut self, body: &[u8]) {
        let canvas = Canvas {
            alternate: self.on_alternate,
            top: self.screen().grid.line_number(0),
            size: self.size,
            cursor: self.screen().cursor.at,
            cell: self.cell,
        };
        let outcome = self.graphics.execute(body, &canvas);
        if let Some(reply) = outcome.reply {
            self.reply(reply.as_bytes());
        }
        if let Some((cols, rows)) = outcome.covered {
            self.move_behind_image(cols as usize, rows as usize);
        }
    }

    /// To the right of the last row, or to the next row at the edge. Scrolls if needed.
    fn move_behind_image(&mut self, cols: usize, rows: usize) {
        let at = self.cursor().at;
        let (mut row, mut col) = (at.row + rows.min(MAX_IMAGE_SCROLL) - 1, at.col + cols);
        if col >= self.size.cols() {
            col = 0;
            row += 1;
        }
        let last = self.region.end - 1;
        if at.row <= last {
            let excess = row.saturating_sub(last);
            row = row.min(last);
            if excess > 0 {
                self.scroll_up(self.region.clone(), excess);
            }
        }
        let row = row.min(self.size.rows() - 1);
        let cursor = self.cursor();
        cursor.at = Point { row, col };
        cursor.pending_wrap = false;
    }

    /// Line numbers of rows on the screen.
    fn lines(&self, rows: Range<usize>) -> Range<u64> {
        let grid = &self.screen().grid;
        grid.line_number(rows.start)..grid.line_number(rows.end)
    }

    /// Removes the images on the screen, but not those in the history.
    fn clear_images(&mut self) {
        let top = self.screen().grid.line_number(0);
        self.graphics.clear_from(self.on_alternate, top);
    }

    // ----- Printing ------------------------------------------------------------------

    fn print(&mut self, c: char) {
        let cursor = self.cursor();
        let c = if cursor.line_drawing[usize::from(cursor.shifted)] {
            line_drawing(c)
        } else {
            c
        };
        // Programs count a column for the soft hyphen, and fonts draw it.
        let width = if c == '\u{ad}' { Some(1) } else { c.width() };
        match width {
            None => {}
            Some(0) => {
                self.add_mark(c);
                if c == EMOJI_STYLE && self.may_join && self.becomes_emoji() {
                    self.widen();
                }
            }
            Some(_) if self.may_join && self.joins(c) => {
                self.add_mark(c);
                self.widen();
            }
            Some(width) => self.put(c, width > 1),
        }
    }

    /// Attaches a character to the most recently written cell.
    fn add_mark(&mut self, mark: char) {
        if let Some(col) = self.last_col() {
            self.cursor_row().cells[col].add_mark(mark);
        }
    }

    /// Where the character before the cursor begins.
    fn last_col(&mut self) -> Option<usize> {
        let cursor = *self.cursor();
        let col = if cursor.pending_wrap {
            cursor.at.col
        } else {
            cursor.at.col.checked_sub(1)?
        };
        let spacer = self.cursor_row().cells[col]
            .flags
            .contains(Flags::WIDE_SPACER);
        Some(col - usize::from(spacer && col > 0))
    }

    /// Whether the last character and `c` are one emoji.
    fn joins(&mut self, c: char) -> bool {
        let is_letter = |c: char| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
        let is_skin = |c: char| ('\u{1f3fb}'..='\u{1f3ff}').contains(&c);
        // Most text ends here.
        if c < '\u{2000}' {
            return false;
        }
        let Some(col) = self.last_col() else {
            return false;
        };
        let cell = &self.cursor_row().cells[col];
        if is_letter(c) {
            // Two letters are a flag.
            return is_letter(cell.c) && cell.marks().next().is_none();
        }
        // Also those that are text by themselves, such as a heart.
        let is_emoji = |c: char| c > '\u{2000}' && format!("{c}{EMOJI_STYLE}").width() == 2;
        let continues = cell.marks().last() == Some(JOINER)
            && (cell.flags.contains(Flags::WIDE) || is_emoji(cell.c) && is_emoji(c));
        // What does not fit into the cell would be lost.
        if !(is_skin(c) || continues) || !cell.has_room() {
            return false;
        }
        // Only counts as one if the first part is a picture, which some programs leave out.
        let style = (continues && !cell.flags.contains(Flags::WIDE)).then_some(EMOJI_STYLE);
        let parts = once(cell.c).chain(style).chain(cell.marks()).chain(once(c));
        let mut text: String = parts.collect();
        // What asks for the picture of the last part may still come.
        text.width() <= 2 || {
            text.push(EMOJI_STYLE);
            text.width() <= 2
        }
    }

    /// Whether the last character is drawn as text and became a picture two columns wide.
    fn becomes_emoji(&mut self) -> bool {
        let Some(col) = self.last_col() else {
            return false;
        };
        let cell = &self.cursor_row().cells[col];
        let text: String = once(cell.c).chain(cell.marks()).collect();
        text.width() == 2
    }

    /// Gives the last character two columns.
    fn widen(&mut self) {
        let Some(col) = self.last_col() else {
            return;
        };
        let insert = self.modes.insert;
        let row = self.cursor_row();
        if row.cells[col].flags.contains(Flags::WIDE) {
            return;
        }
        let cell = row.cells[col].clone();
        if insert {
            // It makes room for both columns again.
            row.cells[col..].rotate_left(1);
            let last = row.cells.len() - 1;
            row.cells[last] = Cell::blank(cell.bg);
        }
        let cursor = self.cursor();
        cursor.at.col = col;
        cursor.pending_wrap = false;
        self.place(cell, true);
    }

    fn put(&mut self, c: char, wide: bool) {
        let pen = self.cursor().pen;
        let mut cell = Cell::new(c, pen.fg, pen.bg, pen.flags);
        if c == PLACEHOLDER && pen.underline != Color::Default {
            cell.set_underline_color(pen.underline);
        }
        if let Some(link) = &self.link {
            cell.set_link(Arc::clone(link));
        }
        self.place(cell, wide);
        self.last_printed = Some(c);
        self.may_join = true;
    }

    fn place(&mut self, mut cell: Cell, wide: bool) {
        let cols = self.size.cols();
        let width = if wide { 2 } else { 1 };
        let autowrap = self.modes.autowrap;
        if self.cursor().pending_wrap && autowrap {
            self.wrap();
        }
        if self.cursor().at.col + width > cols {
            // Only a wide character in the last column gets here.
            if autowrap {
                let pen = self.cursor().pen;
                let row = self.cursor_row();
                row.split_wide_at(cols - 1);
                row.cells[cols - 1] = Cell::blank(pen.bg);
                row.cells[cols - 1].flags.insert(Flags::WRAP_PAD);
                self.wrap();
            } else {
                self.cursor().at.col = cols - width;
            }
        }
        let Cursor { at, pen, .. } = *self.cursor();
        let insert = self.modes.insert;
        let link = self.link.clone();
        let row = self.cursor_row();
        row.split_wide_at(at.col);
        if insert {
            insert_cells(row, at.col, width, pen.bg);
        }
        row.split_wide_at(at.col + width);
        if wide {
            cell.flags.insert(Flags::WIDE);
        }
        row.cells[at.col] = cell;
        if wide {
            let flags = pen.flags.with(Flags::WIDE_SPACER);
            let mut spacer = Cell::new(' ', pen.fg, pen.bg, flags);
            if let Some(link) = link {
                spacer.set_link(link);
            }
            row.cells[at.col + 1] = spacer;
        }
        let cursor = self.cursor();
        if at.col + width >= cols {
            cursor.at.col = cols - 1;
            cursor.pending_wrap = true;
        } else {
            cursor.at.col = at.col + width;
            cursor.pending_wrap = false;
        }
    }

    /// Continues the current logical line on the next row.
    fn wrap(&mut self) {
        self.cursor_row().wrapped = true;
        self.cursor().at.col = 0;
        self.line_feed();
    }

    // ----- Movement ------------------------------------------------------------------

    fn line_feed(&mut self) {
        self.cursor().pending_wrap = false;
        let row = self.cursor().at.row;
        if row + 1 == self.region.end {
            self.scroll_up(self.region.clone(), 1);
        } else if row + 1 < self.size.rows() {
            self.cursor().at.row += 1;
        }
    }

    fn reverse_line_feed(&mut self) {
        self.cursor().pending_wrap = false;
        let row = self.cursor().at.row;
        if row == self.region.start {
            self.scroll_down(self.region.clone(), 1);
        } else {
            self.cursor().at.row = row.saturating_sub(1);
        }
    }

    /// `count` may be larger than the region: then everything that leaves it enters the history,
    /// followed by blank lines.
    fn scroll_up(&mut self, region: Range<usize>, count: usize) {
        // When the whole screen scrolls into the history, lines keep their numbers.
        if region != (0..self.size.rows()) || !self.screen().grid.keeps_history() {
            self.touch(0..self.size.rows());
        }
        let bg = self.cursor().pen.bg;
        let lines = self.lines(region.clone());
        let grid = &mut self.screen_mut().grid;
        let mut added = 0;
        let mut left = count;
        while left > 0 {
            let step = left.min(region.len());
            added += grid.scroll_up(region.clone(), step, bg);
            left -= step;
        }
        if region.start > 0 {
            self.graphics
                .move_up(self.on_alternate, lines.clone(), count as u64);
            if !self.on_alternate {
                self.commands.shift(lines, -(count as i64));
            }
        } else {
            if region.end < self.size.rows() {
                self.graphics
                    .renumber(self.on_alternate, lines.end, count as u64);
                if !self.on_alternate {
                    self.commands.renumber(lines.end, count as u64);
                }
            }
            self.forget_old_lines();
        }
        if self.view_offset > 0 {
            // Keep showing the same text while new output arrives.
            self.view_offset = (self.view_offset + added).min(self.screen().grid.history_len());
        }
    }

    fn scroll_down(&mut self, region: Range<usize>, count: usize) {
        self.touch(region.clone());
        let bg = self.cursor().pen.bg;
        let count = count.min(region.len());
        let lines = self.lines(region.clone());
        if !self.on_alternate {
            self.commands.shift(lines.clone(), count as i64);
        }
        if region == (0..self.size.rows()) {
            self.graphics
                .move_all_down(self.on_alternate, lines, count as u64);
        } else {
            self.graphics
                .move_down(self.on_alternate, lines, count as u64);
        }
        self.screen_mut().grid.scroll_down(region, count, bg);
    }

    /// Moves the cursor to an absolute position, honouring origin mode.
    fn move_to(&mut self, row: usize, col: usize) {
        let rows = if self.modes.origin {
            self.region.clone()
        } else {
            0..self.size.rows()
        };
        let at = Point {
            row: (rows.start + row).min(rows.end - 1),
            col: col.min(self.size.cols() - 1),
        };
        let cursor = self.cursor();
        cursor.at = at;
        cursor.pending_wrap = false;
    }

    fn move_to_col(&mut self, col: usize) {
        let last = self.size.cols() - 1;
        let cursor = self.cursor();
        cursor.at.col = col.min(last);
        cursor.pending_wrap = false;
    }

    /// Moves vertically, stopping at the margin if the cursor starts inside the region.
    fn move_rows(&mut self, delta: isize) {
        let row = self.cursor().at.row;
        let top = if row >= self.region.start {
            self.region.start
        } else {
            0
        };
        let bottom = if row < self.region.end {
            self.region.end - 1
        } else {
            self.size.rows() - 1
        };
        let cursor = self.cursor();
        cursor.at.row = row.saturating_add_signed(delta).clamp(top, bottom);
        cursor.pending_wrap = false;
    }

    fn tab_forward(&mut self, count: usize) {
        let mut col = self.cursor().at.col;
        for _ in 0..count.min(self.size.cols()) {
            col = (col + 1..self.size.cols())
                .find(|col| self.tabs[*col])
                .unwrap_or(self.size.cols() - 1);
        }
        self.cursor().at.col = col;
    }

    fn tab_backward(&mut self, count: usize) {
        let mut col = self.cursor().at.col;
        for _ in 0..count.min(self.size.cols()) {
            col = (0..col).rev().find(|col| self.tabs[*col]).unwrap_or(0);
        }
        self.move_to_col(col);
    }

    // ----- Controls ------------------------------------------------------------------

    fn execute(&mut self, byte: u8) {
        match byte {
            0x08 => {
                let col = self.cursor().at.col;
                self.move_to_col(col.saturating_sub(1));
            }
            b'\t' => self.tab_forward(1),
            b'\n' | 0x0b | 0x0c => {
                self.line_feed();
                if self.modes.newline {
                    self.move_to_col(0);
                }
            }
            b'\r' => self.move_to_col(0),
            0x0e => self.cursor().shifted = true,
            0x0f => self.cursor().shifted = false,
            _ => {}
        }
    }

    fn esc(&mut self, intermediates: &[u8], last: u8) {
        match (intermediates, last) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'D') => self.line_feed(),
            ([], b'E') => {
                self.line_feed();
                self.move_to_col(0);
            }
            ([], b'H') => {
                let col = self.cursor().at.col;
                self.tabs[col] = true;
            }
            ([], b'M') => self.reverse_line_feed(),
            ([], b'Z') => self.reply(b"\x1b[?62;22c"),
            ([], b'c') => self.reset(),
            (b"(", set) => self.cursor().line_drawing[0] = set == b'0',
            (b")", set) => self.cursor().line_drawing[1] = set == b'0',
            (b"#", b'8') => self.alignment_pattern(),
            _ => {}
        }
    }

    fn save_cursor(&mut self) {
        let origin = self.modes.origin;
        let screen = self.screen_mut();
        screen.saved = screen.cursor;
        screen.saved.origin = origin;
    }

    fn restore_cursor(&mut self) {
        let screen = self.screen_mut();
        screen.cursor = screen.saved;
        self.modes.origin = self.cursor().origin;
    }

    /// Answers `CSI 14 t`, `16 t` and `18 t`.
    fn report_size(&mut self, what: u16) {
        let (rows, cols) = (self.size.rows(), self.size.cols());
        let (width, height) = (self.cell.0 as usize, self.cell.1 as usize);
        let report = match what {
            14 if width > 0 => format!("\x1b[4;{};{}t", rows * height, cols * width),
            16 if width > 0 => format!("\x1b[6;{height};{width}t"),
            18 => format!("\x1b[8;{rows};{cols}t"),
            _ => return,
        };
        self.reply(report.as_bytes());
    }

    /// Full reset. Scrollback survives, as it is the user's rather than the program's.
    fn reset(&mut self) {
        let fresh = Self {
            cell: self.cell,
            ..Self::new(self.size, self.history_limit, self.colors)
        };
        self.on_alternate = false;
        self.cursor().pen = Pen::default();
        self.erase_rows(0..self.size.rows());
        let Self {
            primary,
            replies,
            events,
            mut graphics,
            commands,
            command_runs,
            links,
            ..
        } = std::mem::replace(self, fresh);
        self.primary.grid = primary.grid;
        self.replies = replies;
        graphics.clear();
        self.graphics = graphics;
        self.commands = commands;
        self.command_runs = command_runs;
        // The scrollback still has some of them.
        self.links = links;
        self.events = events;
    }

    fn soft_reset(&mut self) {
        self.modes.app_cursor = false;
        self.modes.cursor_visible = true;
        self.modes.autowrap = true;
        self.modes.origin = false;
        self.modes.insert = false;
        self.region = 0..self.size.rows();
        self.cursor_shape = CursorShape::default();
        let screen = self.screen_mut();
        screen.saved = Cursor::default();
        screen.cursor = Cursor {
            at: screen.cursor.at,
            ..Cursor::default()
        };
    }

    fn alignment_pattern(&mut self) {
        self.touch(0..self.size.rows());
        self.region = 0..self.size.rows();
        for row in 0..self.size.rows() {
            let row = self.screen_mut().grid.row_mut(row);
            row.cells.fill(Cell::new(
                'E',
                Color::Default,
                Color::Default,
                Flags::default(),
            ));
            row.wrapped = false;
        }
        self.move_to(0, 0);
    }

    // ----- Control sequences ---------------------------------------------------------

    fn csi(&mut self, csi: Csi<'_>) {
        let p = csi.params;
        // Repeat counts are clamped: nothing useful happens beyond the screen size.
        let count = usize::from(p.get_or(0, 1)).min(Size::MAX);
        let first = usize::from(p.get_or(0, 1)) - 1;
        let at = self.cursor().at;
        match (csi.private, csi.intermediates, csi.last) {
            (None, [], b'@') => {
                let bg = self.cursor().pen.bg;
                let row = self.cursor_row();
                row.split_wide_at(at.col);
                insert_cells(row, at.col, count, bg);
                self.cursor().pending_wrap = false;
            }
            (None, [], b'A') => self.move_rows(-(count as isize)),
            (None, [], b'B' | b'e') => self.move_rows(count as isize),
            (None, [], b'C' | b'a') => self.move_to_col(at.col + count),
            (None, [], b'D') => self.move_to_col(at.col.saturating_sub(count)),
            (None, [], b'E') => {
                self.move_rows(count as isize);
                self.move_to_col(0);
            }
            (None, [], b'F') => {
                self.move_rows(-(count as isize));
                self.move_to_col(0);
            }
            (None, [], b'G' | b'`') => self.move_to_col(first),
            (None, [], b'H' | b'f') => {
                self.move_to(first, usize::from(p.get_or(1, 1)) - 1);
            }
            (None, [], b'I') => self.tab_forward(count),
            (None | Some(b'?'), [], b'J') => self.erase_display(p.get_or(0, 0)),
            (None | Some(b'?'), [], b'K') => match p.get_or(0, 0) {
                0 => self.erase_cells(at.col..self.size.cols()),
                1 => self.erase_cells(0..at.col + 1),
                2 => self.erase_cells(0..self.size.cols()),
                _ => {}
            },
            (None, [], b'L') if self.region.contains(&at.row) => {
                self.scroll_down(at.row..self.region.end, count);
                self.move_to_col(0);
            }
            (None, [], b'M') if self.region.contains(&at.row) => {
                self.delete_lines(at.row, count);
                self.move_to_col(0);
            }
            (None, [], b'P') => {
                let bg = self.cursor().pen.bg;
                let row = self.cursor_row();
                row.clear_pad();
                row.split_wide_at(at.col);
                row.split_wide_at(at.col + count);
                let count = count.min(row.cells.len() - at.col);
                row.cells[at.col..].rotate_left(count);
                let kept = row.cells.len() - count;
                row.cells[kept..].fill(Cell::blank(bg));
                row.wrapped = false;
                self.cursor().pending_wrap = false;
            }
            (None, [], b'S') => {
                let count = count.min(self.region.len());
                self.scroll_up(self.region.clone(), count);
            }
            (None, [], b'T') => self.scroll_down(self.region.clone(), count),
            (None, [], b'X') => {
                self.erase_cells(at.col..(at.col + count).min(self.size.cols()));
            }
            (None, [], b'Z') => self.tab_backward(count),
            (None, [], b'b') => {
                if let Some(c) = self.last_printed {
                    for _ in 0..count {
                        self.print(c);
                    }
                }
            }
            (None, [], b'c') if p.get_or(0, 0) == 0 => self.reply(b"\x1b[?62;22c"),
            (Some(b'>'), [], b'c') if p.get_or(0, 0) == 0 => self.reply(b"\x1b[>0;100;0c"),
            (None, [], b'd') => {
                self.move_to(first, at.col);
            }
            (None, [], b'g') => match p.get_or(0, 0) {
                0 => self.tabs[at.col] = false,
                3 => self.tabs.fill(false),
                _ => {}
            },
            (None | Some(b'?'), [], b'h' | b'l') => {
                let private = csi.private.is_some();
                for group in p.groups() {
                    self.set_mode(private, group[0], csi.last == b'h');
                }
            }
            (None | Some(b'?'), b"$", b'p') => {
                let private = csi.private.is_some();
                let mode = p.get_or(0, 0);
                let value = match self.mode(private, mode) {
                    // Emoji of several characters are always one.
                    _ if private && mode == 2027 => 3,
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                };
                let marker = if private { "?" } else { "" };
                self.reply(format!("\x1b[{marker}{mode};{value}$y").as_bytes());
            }
            (None, [], b'm') => self.select_graphics(p),
            (None | Some(b'?'), [], b'n') => self.report_status(csi.private, p.get_or(0, 0)),
            (None, b"!", b'p') => self.soft_reset(),
            (None, b" ", b'q') => {
                // Blinking variants are drawn steady.
                self.cursor_shape = match p.get_or(0, 1) {
                    3 | 4 => CursorShape::Underline,
                    5 | 6 => CursorShape::Bar,
                    _ => CursorShape::Block,
                };
            }
            (Some(b'>'), [], b'q') => {
                let version = env!("CARGO_PKG_VERSION");
                self.reply(format!("\x1bP>|KRT {version}\x1b\\").as_bytes());
            }
            (None, [], b'r') => {
                let bottom = usize::from(p.get_or(1, u16::MAX)).min(self.size.rows());
                if first + 1 < bottom {
                    self.region = first..bottom;
                    self.move_to(0, 0);
                }
            }
            (None, [], b's') => self.save_cursor(),
            (None, [], b'u') => self.restore_cursor(),
            (None, [], b't') => self.report_size(p.get_or(0, 0)),
            // Everything else, including the kitty keyboard protocol (`CSI = 5 u`), is
            // ignored. It must never show up as text.
            _ => {}
        }
    }

    /// DL: like scrolling, but never feeds the scrollback.
    fn delete_lines(&mut self, row: usize, count: usize) {
        let region = row..self.region.end;
        self.touch(region.clone());
        let bg = self.cursor().pen.bg;
        let count = count.min(region.len());
        let lines = self.lines(region.clone());
        self.graphics
            .move_up(self.on_alternate, lines.clone(), count as u64);
        if !self.on_alternate {
            self.commands.shift(lines, -(count as i64));
        }
        let cols = self.size.cols();
        let grid = &mut self.screen_mut().grid;
        for target in region.clone() {
            if target + count < region.end {
                let moved = std::mem::take(grid.row_mut(target + count));
                *grid.row_mut(target) = moved;
            } else {
                *grid.row_mut(target) = Row::blank(cols, bg);
            }
        }
    }

    fn report_status(&mut self, private: Option<u8>, request: u16) {
        match request {
            5 if private.is_none() => self.reply(b"\x1b[0n"),
            6 => {
                let at = self.cursor().at;
                let top = if self.modes.origin {
                    self.region.start
                } else {
                    0
                };
                let row = at.row.saturating_sub(top) + 1;
                let col = at.col + 1;
                let marker = if private.is_some() { "?" } else { "" };
                self.reply(format!("\x1b[{marker}{row};{col}R").as_bytes());
            }
            _ => {}
        }
    }

    // ----- Erasing -------------------------------------------------------------------

    /// Erases columns of the cursor row.
    fn erase_cells(&mut self, cols: Range<usize>) {
        let bg = self.cursor().pen.bg;
        let row = self.cursor_row();
        row.split_wide_at(cols.start);
        row.split_wide_at(cols.end);
        if cols.end == row.cells.len() {
            row.wrapped = false;
        }
        row.cells[cols].fill(Cell::blank(bg));
        self.cursor().pending_wrap = false;
    }

    /// Call after lines left the history.
    fn forget_old_lines(&mut self) {
        let first = self.screen().grid.first_line();
        self.graphics.forget_before(self.on_alternate, first);
        if !self.on_alternate {
            self.commands.forget_before(first);
        }
    }

    fn erase_rows(&mut self, rows: Range<usize>) {
        self.touch(rows.clone());
        if !self.on_alternate {
            let lines = self.lines(rows.clone());
            self.commands.erase(lines);
        }
        let bg = self.cursor().pen.bg;
        for row in rows {
            let row = self.screen_mut().grid.row_mut(row);
            row.cells.fill(Cell::blank(bg));
            row.wrapped = false;
        }
    }

    fn erase_display(&mut self, kind: u16) {
        let at = self.cursor().at;
        match kind {
            0 => {
                self.erase_cells(at.col..self.size.cols());
                self.erase_rows(at.row + 1..self.size.rows());
            }
            1 => {
                self.erase_rows(0..at.row);
                self.erase_cells(0..at.col + 1);
            }
            2 => {
                self.erase_rows(0..self.size.rows());
                self.clear_images();
                self.cursor().pending_wrap = false;
            }
            3 => {
                self.screen_mut().grid.clear_history();
                self.forget_old_lines();
                self.selection = None;
                self.view_offset = 0;
            }
            _ => {}
        }
    }

    // ----- Modes ---------------------------------------------------------------------

    /// The flag behind a mode number, for modes that are a plain flag.
    fn mode_flag(&mut self, private: bool, mode: u16) -> Option<&mut bool> {
        let modes = &mut self.modes;
        Some(match (private, mode) {
            (false, 4) => &mut modes.insert,
            (false, 20) => &mut modes.newline,
            (true, 1) => &mut modes.app_cursor,
            (true, 6) => &mut modes.origin,
            (true, 7) => &mut modes.autowrap,
            (true, 25) => &mut modes.cursor_visible,
            (true, 1004) => &mut modes.focus_events,
            (true, 1006) => &mut modes.mouse_sgr,
            (true, 1007) => &mut modes.alternate_scroll,
            (true, 2004) => &mut modes.bracketed_paste,
            (true, 2026) => &mut modes.synchronized,
            _ => return None,
        })
    }

    fn mode(&mut self, private: bool, mode: u16) -> Option<bool> {
        if let Some(flag) = self.mode_flag(private, mode) {
            return Some(*flag);
        }
        match (private, mode) {
            (true, 47 | 1047 | 1049) => Some(self.on_alternate),
            (true, 1000 | 1002 | 1003) => Some(self.modes.mouse == mouse_mode(mode)),
            _ => None,
        }
    }

    fn set_mode(&mut self, private: bool, mode: u16, on: bool) {
        if let Some(flag) = self.mode_flag(private, mode) {
            *flag = on;
            match (private, mode) {
                (true, 6) => self.move_to(0, 0),
                (true, 7) => self.cursor().pending_wrap = false,
                _ => {}
            }
            return;
        }
        match (private, mode) {
            (true, 47 | 1047) => self.switch_screen(on, false),
            (true, 1049) => {
                self.switch_screen(on, true);
                if on {
                    self.erase_rows(0..self.size.rows());
                    self.clear_images();
                }
            }
            (true, 1048) if on => self.save_cursor(),
            (true, 1048) => self.restore_cursor(),
            (true, 1000 | 1002 | 1003) => {
                self.modes.mouse = if on { mouse_mode(mode) } else { MouseMode::Off };
            }
            _ => {}
        }
    }

    /// Enters or leaves the alternate screen, which always starts empty.
    fn switch_screen(&mut self, alternate: bool, restore_cursor: bool) {
        if alternate == self.on_alternate {
            return;
        }
        if alternate {
            self.primary.cursor.origin = self.modes.origin;
            self.alternate.cursor = self.primary.cursor;
            self.on_alternate = true;
            self.erase_rows(0..self.size.rows());
            self.graphics.clear_from(true, 0);
        } else {
            self.on_alternate = false;
            self.graphics.clear_from(true, 0);
            if restore_cursor {
                // Not taken from the DECSC slot: this one follows its text on resize.
                self.modes.origin = self.primary.cursor.origin;
            } else {
                self.primary.cursor = self.alternate.cursor;
            }
        }
        self.view_offset = 0;
        self.selection = None;
    }

    fn select_graphics(&mut self, params: &Params) {
        let mut pen = self.cursor().pen;
        let mut groups = params.groups().peekable();
        if groups.peek().is_none() {
            pen = Pen::default();
        }
        while let Some(group) = groups.next() {
            let flags = &mut pen.flags;
            match group[0] {
                0 => pen = Pen::default(),
                1 => flags.insert(Flags::BOLD),
                2 => flags.insert(Flags::DIM),
                3 => flags.insert(Flags::ITALIC),
                4 if group.get(1) == Some(&0) => flags.remove(Flags::UNDERLINE),
                4 | 21 => flags.insert(Flags::UNDERLINE),
                7 => flags.insert(Flags::INVERSE),
                8 => flags.insert(Flags::HIDDEN),
                9 => flags.insert(Flags::STRIKE),
                22 => flags.remove(Flags::BOLD.with(Flags::DIM)),
                23 => flags.remove(Flags::ITALIC),
                24 => flags.remove(Flags::UNDERLINE),
                27 => flags.remove(Flags::INVERSE),
                28 => flags.remove(Flags::HIDDEN),
                29 => flags.remove(Flags::STRIKE),
                n @ 30..=37 => pen.fg = Color::Indexed((n - 30) as u8),
                n @ 40..=47 => pen.bg = Color::Indexed((n - 40) as u8),
                n @ 90..=97 => pen.fg = Color::Indexed((n - 90 + 8) as u8),
                n @ 100..=107 => pen.bg = Color::Indexed((n - 100 + 8) as u8),
                39 => pen.fg = Color::Default,
                49 => pen.bg = Color::Default,
                59 => pen.underline = Color::Default,
                target @ (38 | 48 | 58) => {
                    let color = if group.len() > 1 {
                        grouped_color(&group[1..])
                    } else {
                        // Legacy form: the colour is spread over following parameters.
                        let mut next = || groups.next().map(|group| group[0]);
                        match next() {
                            Some(5) => next().and_then(indexed),
                            Some(2) => match (next(), next(), next()) {
                                (Some(r), Some(g), Some(b)) => rgb(r, g, b),
                                _ => None,
                            },
                            _ => None,
                        }
                    };
                    match (target, color) {
                        (38, Some(color)) => pen.fg = color,
                        (48, Some(color)) => pen.bg = color,
                        // Not drawn.
                        (58, Some(color)) => pen.underline = color,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        self.cursor().pen = pen;
    }

    // ----- Operating system commands -------------------------------------------------

    fn osc(&mut self, body: &[u8]) {
        let text = String::from_utf8_lossy(body);
        let (command, rest) = text.split_once(';').unwrap_or((&text, ""));
        match command {
            "0" | "2" => {
                let title = rest
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_TITLE_CHARS)
                    .collect();
                self.event(Event::Title(title));
            }
            "4" => {
                let mut fields = rest.split(';');
                while let (Some(index), Some(spec)) = (fields.next(), fields.next()) {
                    if let (Ok(index), "?") = (index.parse::<u8>(), spec) {
                        self.reply_color(&format!("4;{index}"), crate::theme::xterm_color(index));
                    }
                }
            }
            "10" if rest == "?" => self.reply_color("10", self.colors.foreground),
            "11" if rest == "?" => self.reply_color("11", self.colors.background),
            "12" if rest == "?" => self.reply_color("12", self.colors.foreground),
            "8" => {
                let address = rest.split_once(';').map(|(_, address)| address);
                self.link = address.and_then(|address| self.links.add(address));
            }
            "133" if !self.on_alternate => self.command_mark(rest),
            // Reading the clipboard ("?") is deliberately unsupported.
            "52" => {
                if let Some((target, data)) = rest.split_once(';')
                    && data != "?"
                {
                    self.event(Event::SetClipboard {
                        primary: target == "p",
                        data: data.to_owned(),
                    });
                }
            }
            _ => {}
        }
    }

    /// The shell says where the cursor is now: at a prompt or at the output of a command.
    fn command_mark(&mut self, mark: &str) {
        let cursor = self.screen().cursor.insertion();
        let at = Place {
            line: self.screen().grid.line_number(cursor.row),
            col: cursor.col,
        };
        let mut fields = mark.split(';');
        match fields.next() {
            // The other kinds are for the right side and for further lines.
            Some("A") if !fields.any(|field| matches!(field, "k=s" | "k=c" | "k=r")) => {
                self.commands.prompt(at);
            }
            Some("C") => {
                self.commands.output(at);
                self.command_runs = true;
                self.event(Event::CommandStarted);
            }
            Some("D") => {
                self.commands.end(at);
                let failed = fields
                    .next()
                    .is_some_and(|status| !matches!(status, "" | "0"));
                // Some shells say it twice.
                if std::mem::take(&mut self.command_runs) {
                    self.event(Event::CommandEnded { failed });
                }
            }
            _ => {}
        }
    }

    fn reply_color(&mut self, command: &str, [r, g, b]: [u8; 3]) {
        let reply =
            format!("\x1b]{command};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x1b\\");
        self.reply(reply.as_bytes());
    }

    fn reply(&mut self, bytes: &[u8]) {
        if self.replies.len() + bytes.len() <= MAX_REPLIES {
            self.replies.extend_from_slice(bytes);
        }
    }

    /// Queues an event, replacing an older one of the same kind.
    fn event(&mut self, event: Event) {
        let is_start = |event: &Event| matches!(event, Event::CommandStarted);
        let is_end = |event: &Event| matches!(event, Event::CommandEnded { .. });
        // At most the end of a command and then the start of another one. What starts and ends
        // in between takes no time, and must not hide the end of one that did.
        let started = self.events.iter().any(is_start);
        if is_start(&event) || is_end(&event) {
            self.events.retain(|old| !is_start(old));
            if is_end(&event) && (started || self.events.iter().any(is_end)) {
                return;
            }
        }
        // Only the last one of the others matters.
        let replaces = |old: &Event| match (old, &event) {
            (Event::SetClipboard { primary: old, .. }, Event::SetClipboard { primary, .. }) => {
                old == primary
            }
            (Event::Title(_), Event::Title(_)) => true,
            _ => false,
        };
        self.events.retain(|old| !replaces(old));
        self.events.push(event);
    }
}

fn mouse_mode(mode: u16) -> MouseMode {
    match mode {
        1000 => MouseMode::Click,
        1002 => MouseMode::Drag,
        _ => MouseMode::Motion,
    }
}

fn indexed(value: u16) -> Option<Color> {
    u8::try_from(value).ok().map(Color::Indexed)
}

fn rgb(r: u16, g: u16, b: u16) -> Option<Color> {
    let channel = |value| u8::try_from(value).ok();
    Some(Color::Rgb(channel(r)?, channel(g)?, channel(b)?))
}

/// Colour from the colon form: `5:n`, `2:r:g:b` or `2:colourspace:r:g:b`.
fn grouped_color(values: &[u16]) -> Option<Color> {
    match *values {
        [5, n, ..] => indexed(n),
        [2, r, g, b] | [2, _, r, g, b, ..] => rgb(r, g, b),
        _ => None,
    }
}

/// Opens a gap of `count` blanks at `col`, pushing cells off the right edge.
fn insert_cells(row: &mut Row, col: usize, count: usize, bg: Color) {
    let count = count.min(row.cells.len() - col);
    row.clear_pad();
    row.split_wide_at(row.cells.len() - count);
    row.cells[col..].rotate_right(count);
    row.cells[col..col + count].fill(Cell::blank(bg));
    row.wrapped = false;
}

/// DEC special graphics character set.
fn line_drawing(c: char) -> char {
    match c {
        '`' => '◆',
        'a' => '▒',
        'b' => '␉',
        'c' => '␌',
        'd' => '␍',
        'e' => '␊',
        'f' => '°',
        'g' => '±',
        'h' => '␤',
        'i' => '␋',
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'o' => '⎺',
        'p' => '⎻',
        'q' => '─',
        'r' => '⎼',
        's' => '⎽',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'y' => '≤',
        'z' => '≥',
        '{' => 'π',
        '|' => '≠',
        '}' => '£',
        '~' => '·',
        _ => c,
    }
}
