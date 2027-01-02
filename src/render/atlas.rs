//! Packs glyph images into one texture.

use std::collections::HashMap;
use std::sync::Arc;

use tracing::debug;

use crate::font::{Fonts, Glyph, GlyphKey, Lookup, Metrics};

/// Width and height of the atlas texture.
pub(super) const SIZE: u32 = 2048;
/// Rows for coloured glyphs, which take much room: ordinary text has the rest for itself.
const COLORED_END: u32 = SIZE / 4 * 3;
/// More emoji of several characters than one screen shows. Programs can make up any number.
const MAX_SEQUENCES: usize = 20_000;

/// A glyph in the atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Placed {
    /// Position relative to the top left corner of the cell.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// Followed by the other channels in the atlas.
    pub colored: bool,
    /// Position in the atlas.
    pub x: u32,
    pub y: u32,
}

/// The picture of an emoji of several characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sequence {
    Placed(Placed),
    /// It may come later.
    Pending,
    /// No font has it, or there is no room.
    Missing,
}

/// Pixels that still have to be copied to the texture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Upload {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub coverage: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    /// Nothing if there is nothing to draw: blank, not delivered yet or no room.
    placed: Option<Placed>,
    /// It did not fit.
    refused: bool,
    /// The font thread has not delivered it yet.
    pending: bool,
    /// Last frame that showed the character.
    used: u64,
}

/// Packs rectangles into shelves of equal height.
#[derive(Debug, Default)]
struct Shelves {
    x: u32,
    y: u32,
    height: u32,
}

impl Shelves {
    /// Uses only the rows before `end`.
    fn place(&mut self, width: u32, height: u32, end: u32) -> Option<(u32, u32)> {
        if width > SIZE || height > end {
            return None;
        }
        if self.x + width > SIZE {
            if self.y + self.height + height > end {
                return None;
            }
            self.y += self.height;
            self.x = 0;
            self.height = 0;
        }
        if self.y + height > end {
            return None;
        }
        let at = (self.x, self.y);
        self.x += width;
        self.height = self.height.max(height);
        Some(at)
    }
}

/// Glyph images by character. Combines [`Fonts`] with the atlas.
pub struct Glyphs {
    fonts: Fonts,
    slots: HashMap<GlyphKey, Slot>,
    /// Numbers of emoji that have several characters.
    sequences: HashMap<Arc<str>, u32>,
    shelves: Shelves,
    uploads: Vec<Upload>,
    /// A glyph found no room since the atlas was emptied.
    overflowed: bool,
    incomplete: bool,
    frame: u64,
    /// How often the atlas was emptied.
    emptied: u64,
}

impl Glyphs {
    pub fn new(fonts: Fonts) -> Self {
        Self {
            fonts,
            slots: HashMap::new(),
            sequences: HashMap::new(),
            shelves: Shelves::default(),
            uploads: Vec::new(),
            overflowed: false,
            incomplete: false,
            frame: 0,
            emptied: 0,
        }
    }

    pub fn metrics(&self) -> Metrics {
        self.fonts.metrics()
    }

    pub fn set_size(&mut self, pixels: f32) {
        self.fonts.set_size(pixels);
        self.clear();
    }

    /// Takes over glyphs that arrived from the font thread. Returns whether there were any.
    pub fn receive(&mut self) -> bool {
        let delivered = self.fonts.take_delivered();
        let any = !delivered.is_empty();
        for (key, glyph) in delivered {
            let Some(glyph) = glyph else {
                // The next picture with this character asks again.
                self.slots.remove(&key);
                continue;
            };
            let wanted = glyph.width > 0 && glyph.height > 0;
            let placed = self.place(glyph);
            let refused = wanted && placed.is_none();
            let used = self.slots.get(&key).map_or(0, |slot| slot.used);
            self.slots.insert(
                key,
                Slot {
                    placed,
                    refused,
                    pending: false,
                    used,
                },
            );
        }
        any
    }

    /// Call before looking up the glyphs of a picture.
    pub(super) fn begin_frame(&mut self) {
        self.frame += 1;
        self.incomplete = false;
    }

    /// Whether something in this frame so far did not fit.
    pub(super) fn is_incomplete(&self) -> bool {
        self.incomplete
    }

    pub(super) fn get(&mut self, key: GlyphKey) -> Option<Placed> {
        self.find(key, |fonts| fonts.glyph(key))
    }

    fn find(&mut self, key: GlyphKey, ask: impl FnOnce(&mut Fonts) -> Lookup) -> Option<Placed> {
        if let Some(slot) = self.slots.get_mut(&key) {
            slot.used = self.frame;
            self.incomplete |= slot.refused;
            return slot.placed;
        }
        let (placed, refused, pending) = match ask(&mut self.fonts) {
            Lookup::Ready(glyph) => {
                let wanted = glyph.width > 0 && glyph.height > 0;
                let placed = self.place(glyph);
                (placed, wanted && placed.is_none(), false)
            }
            Lookup::Pending => (None, false, true),
        };
        let used = self.frame;
        self.incomplete |= refused;
        self.slots.insert(
            key,
            Slot {
                placed,
                refused,
                pending,
                used,
            },
        );
        placed
    }

    /// The picture of an emoji of several characters.
    pub(super) fn sequence(&mut self, text: &str) -> Sequence {
        let Some(first) = text.chars().next() else {
            return Sequence::Missing;
        };
        let number = match self.sequences.get(text) {
            Some(number) => *number,
            None if self.sequences.len() >= MAX_SEQUENCES => {
                // Makes room if most of them are not needed any more.
                self.overflowed = true;
                return Sequence::Missing;
            }
            None => {
                let number = self.sequences.len() as u32 + 1;
                self.sequences.insert(text.into(), number);
                number
            }
        };
        let key = GlyphKey {
            c: first,
            bold: false,
            italic: false,
            wide: true,
            sequence: number,
        };
        let placed = self.find(key, |fonts| fonts.sequence(key, text.into()));
        match placed {
            Some(placed) => Sequence::Placed(placed),
            None if self.slots.get(&key).is_some_and(|slot| slot.pending) => Sequence::Pending,
            None => Sequence::Missing,
        }
    }

    /// Finds room for a glyph. Returns nothing for blank glyphs and if the atlas is full.
    fn place(&mut self, glyph: Glyph) -> Option<Placed> {
        if glyph.width == 0 || glyph.height == 0 {
            return None;
        }
        let width = if glyph.colored {
            4 * glyph.width
        } else {
            glyph.width
        };
        let end = if glyph.colored { COLORED_END } else { SIZE };
        let Some((x, y)) = self.shelves.place(width, glyph.height, end) else {
            self.overflowed = true;
            return None;
        };
        self.uploads.push(Upload {
            x,
            y,
            width,
            height: glyph.height,
            coverage: glyph.coverage,
        });
        Some(Placed {
            left: glyph.left,
            top: glyph.top,
            width: glyph.width,
            height: glyph.height,
            colored: glyph.colored,
            x,
            y,
        })
    }

    /// Empties the atlas if a glyph did not fit and there are others that the current frame
    /// does not need. Returns whether that happened; the frame must be built again then.
    /// If the frame alone needs more room than there is, some glyphs stay missing.
    pub(super) fn recover_from_overflow(&mut self) -> bool {
        let stale = |slot: &Slot| slot.used != self.frame;
        if !self.overflowed || !self.slots.values().any(stale) {
            return false;
        }
        debug!(
            glyphs = self.slots.len(),
            "glyph atlas is full, starting over"
        );
        self.clear();
        true
    }

    pub(super) fn take_uploads(&mut self) -> Vec<Upload> {
        std::mem::take(&mut self.uploads)
    }

    /// Starts with an empty atlas, which is needed after the texture was created again.
    pub fn clear(&mut self) {
        // Otherwise they would be delivered twice, as they are requested again.
        self.fonts.forget_pending();
        self.slots.clear();
        self.sequences.clear();
        self.shelves = Shelves::default();
        self.uploads.clear();
        self.overflowed = false;
        self.emptied += 1;
    }

    /// Changes whenever the atlas is emptied: places in it mean something else then.
    pub(super) fn generation(&self) -> u64 {
        self.emptied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn placed_rectangles_never_overlap(
            sizes in prop::collection::vec((1u32..400, 1u32..400), 1..80),
        ) {
            let mut shelves = Shelves::default();
            let mut placed: Vec<(u32, u32, u32, u32)> = Vec::new();
            for (w, h) in sizes {
                let Some((x, y)) = shelves.place(w, h, SIZE) else { continue };
                prop_assert!(x + w <= SIZE && y + h <= SIZE);
                for (ox, oy, ow, oh) in &placed {
                    let apart = x + w <= *ox || ox + ow <= x || y + h <= *oy || oy + oh <= y;
                    prop_assert!(apart);
                }
                placed.push((x, y, w, h));
            }
        }
    }

    /// More glyphs than the font thread keeps waiting: the first one is given up.
    #[test]
    fn given_up_glyphs_are_asked_for_again() {
        let (sender, ready) = std::sync::mpsc::channel();
        let notify = move || {
            let _ = sender.send(());
        };
        let config = crate::config::FontConfig::default();
        let mut glyphs = Glyphs::new(Fonts::new(&config, 20.0, notify).unwrap());
        let key = |c| GlyphKey {
            c,
            bold: false,
            italic: false,
            wide: true,
            sequence: 0,
        };
        glyphs.begin_frame();
        for c in ['中'].into_iter().chain(('\u{f0000}'..).take(20_000)) {
            glyphs.get(key(c));
        }
        let start = std::time::Instant::now();
        while glyphs.get(key('中')).is_none() {
            assert!(start.elapsed().as_secs() < 60, "never drawn");
            let _ = ready.recv_timeout(std::time::Duration::from_secs(1));
            glyphs.receive();
        }
    }

    #[test]
    fn coloured_glyphs_leave_room_for_text() {
        let config = crate::config::FontConfig::default();
        let mut glyphs = Glyphs::new(Fonts::new(&config, 20.0, || {}).unwrap());
        let glyph = |colored: bool| Glyph {
            left: 0,
            top: 0,
            width: 30,
            height: 30,
            colored,
            coverage: vec![0; if colored { 3600 } else { 900 }],
        };
        let colored = (0..2000).filter(|_| glyphs.place(glyph(true)).is_some());
        let colored = colored.count();
        assert!((700..1000).contains(&colored), "{colored}");
        let text = (0..3000).filter(|_| glyphs.place(glyph(false)).is_some());
        assert!(text.count() > 1000);
    }

    #[test]
    fn overflow_starts_over_only_if_that_helps() {
        let config = crate::config::FontConfig::default();
        // So large that fewer than 26 glyphs fit.
        let mut glyphs = Glyphs::new(Fonts::new(&config, 600.0, || {}).unwrap());
        let draw = |glyphs: &mut Glyphs, text: &str| {
            glyphs.begin_frame();
            let key = |c| GlyphKey {
                c,
                bold: false,
                italic: false,
                wide: false,
                sequence: 0,
            };
            text.chars()
                .filter(|c| glyphs.get(key(*c)).is_some())
                .count()
        };
        assert_eq!(draw(&mut glyphs, "abcdefgh"), 8);
        assert!(!glyphs.recover_from_overflow());
        let all: String = ('A'..='Z').chain('a'..='z').collect();
        assert!(draw(&mut glyphs, &all) < 52);
        assert!(!glyphs.recover_from_overflow(), "everything is in use");
        // The next screen needs room that old glyphs take.
        draw(&mut glyphs, "XYZxyz");
        assert!(glyphs.recover_from_overflow());
        assert_eq!(draw(&mut glyphs, "XYZxyz"), 6);
        assert!(!glyphs.recover_from_overflow());
    }

    /// Fills the atlas while glyphs are still on their way from the font thread.
    #[test]
    fn nothing_is_missing_after_an_overflow() {
        let (sender, ready) = std::sync::mpsc::channel();
        let notify = move || {
            let _ = sender.send(());
        };
        let config = crate::config::FontConfig::default();
        let mut glyphs = Glyphs::new(Fonts::new(&config, 200.0, notify).unwrap());
        let mut draw = |first: u32| loop {
            glyphs.begin_frame();
            let chars = (first..first + 100).filter_map(char::from_u32);
            let drawn = chars.filter(|c| {
                let key = GlyphKey {
                    c: *c,
                    bold: false,
                    italic: false,
                    wide: true,
                    sequence: 0,
                };
                glyphs.get(key).is_some()
            });
            let drawn = drawn.count();
            if glyphs.recover_from_overflow() {
                continue;
            }
            return (drawn, glyphs.receive());
        };
        let wait = std::time::Duration::from_secs(3);
        let mut drawn = 0;
        for (first, patience) in [(0x4e00, 100), (0x5200, 1), (0x4e00, usize::MAX)] {
            draw(first);
            let arrivals = (0..patience).take_while(|_| ready.recv_timeout(wait).is_ok());
            for _ in arrivals {
                draw(first);
                drawn = draw(first).0;
            }
        }
        assert_eq!(drawn, 100);
    }

    #[test]
    fn full_atlas_refuses() {
        let mut shelves = Shelves::default();
        assert_eq!(shelves.place(SIZE, SIZE, SIZE), Some((0, 0)));
        assert_eq!(shelves.place(1, 1, SIZE), None);
        assert_eq!(Shelves::default().place(SIZE + 1, 1, SIZE), None);
    }
}
