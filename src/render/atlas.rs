//! Packs glyph images into one texture.

use std::collections::HashMap;

use tracing::debug;

use crate::font::{Fonts, Glyph, GlyphKey, Lookup, Metrics};

/// Width and height of the atlas texture.
pub(super) const SIZE: u32 = 2048;

/// A glyph in the atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Placed {
    /// Position relative to the top left corner of the cell.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// Position in the atlas.
    pub x: u32,
    pub y: u32,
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
    fn place(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width > SIZE || height > SIZE {
            return None;
        }
        if self.x + width > SIZE {
            self.y += self.height;
            self.x = 0;
            self.height = 0;
        }
        if self.y + height > SIZE {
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
    shelves: Shelves,
    uploads: Vec<Upload>,
    /// A glyph found no room since the atlas was emptied.
    overflowed: bool,
    frame: u64,
}

impl Glyphs {
    pub fn new(fonts: Fonts) -> Self {
        Self {
            fonts,
            slots: HashMap::new(),
            shelves: Shelves::default(),
            uploads: Vec::new(),
            overflowed: false,
            frame: 0,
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
            let placed = self.place(glyph);
            let used = self.slots.get(&key).map_or(0, |slot| slot.used);
            self.slots.insert(key, Slot { placed, used });
        }
        any
    }

    /// Call before looking up the glyphs of a picture.
    pub(super) fn begin_frame(&mut self) {
        self.frame += 1;
    }

    pub(super) fn get(&mut self, key: GlyphKey) -> Option<Placed> {
        if let Some(slot) = self.slots.get_mut(&key) {
            slot.used = self.frame;
            return slot.placed;
        }
        let placed = match self.fonts.glyph(key) {
            Lookup::Ready(glyph) => self.place(glyph),
            Lookup::Pending => None,
        };
        let used = self.frame;
        self.slots.insert(key, Slot { placed, used });
        placed
    }

    /// Finds room for a glyph. Returns nothing for blank glyphs and if the atlas is full.
    fn place(&mut self, glyph: Glyph) -> Option<Placed> {
        if glyph.width == 0 || glyph.height == 0 {
            return None;
        }
        let Some((x, y)) = self.shelves.place(glyph.width, glyph.height) else {
            self.overflowed = true;
            return None;
        };
        self.uploads.push(Upload {
            x,
            y,
            width: glyph.width,
            height: glyph.height,
            coverage: glyph.coverage,
        });
        Some(Placed {
            left: glyph.left,
            top: glyph.top,
            width: glyph.width,
            height: glyph.height,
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
        self.shelves = Shelves::default();
        self.uploads.clear();
        self.overflowed = false;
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
                let Some((x, y)) = shelves.place(w, h) else { continue };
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
        assert_eq!(shelves.place(SIZE, SIZE), Some((0, 0)));
        assert_eq!(shelves.place(1, 1), None);
        assert_eq!(Shelves::default().place(SIZE + 1, 1), None);
    }
}
