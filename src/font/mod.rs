//! Fonts: cell metrics and glyph images.
//!
//! The main font is rasterized directly. Characters it lacks are looked up in the system
//! fonts by a background thread, because scanning them can take a while.

mod boxes;
mod fallback;
mod raster;
mod sequence;

use std::sync::Arc;

use swash::scale::ScaleContext;
use swash::{FontRef, GlyphId};
use tracing::{info, warn};

use crate::config::FontConfig;
use fallback::Fallback;

/// IBM 3270 by Ricardo Banffy and others, see `assets/fonts/3270-LICENSE.txt`.
static BUNDLED: &[u8] = include_bytes!("../../assets/fonts/3270-Regular.ttf");

#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("font family {0:?} is not installed")]
    UnknownFamily(String),
    #[error("cannot read font {path}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("font family {0:?} cannot be used")]
    Unusable(String),
}

/// Identifies a glyph image at the current size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub c: char,
    pub bold: bool,
    pub italic: bool,
    /// Two cells wide.
    pub wide: bool,
    /// Stands for an emoji of several characters that begins with this one. Zero for none.
    pub sequence: u32,
}

/// A glyph image: coverage from 0 to 255 per pixel. With colours, each row has all its red
/// values first, then green, blue and coverage.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Glyph {
    /// Position relative to the top left corner of the cell.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub colored: bool,
    pub coverage: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Ready(Glyph),
    /// Will be delivered by [`Fonts::take_delivered`].
    Pending,
}

/// Cell dimensions in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metrics {
    pub cell: (u32, u32),
    /// Distance of the baseline from the top of the cell.
    pub baseline: u32,
    /// Thickness of lines such as the underline.
    pub stroke: u32,
}

pub struct Fonts {
    main: Vec<u8>,
    main_index: usize,
    context: ScaleContext,
    pixels: f32,
    metrics: Metrics,
    fallback: Fallback,
}

impl Fonts {
    /// `notify` is called from another thread when a pending glyph was delivered.
    pub fn new(
        config: &FontConfig,
        pixels: f32,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, FontError> {
        let mut database = None;
        let (main, main_index) = match &config.family {
            None => (BUNDLED.to_vec(), 0),
            Some(family) => {
                let scanned = fallback::scan();
                let main = fallback::load_family(&scanned, family)?;
                database = Some(scanned);
                main
            }
        };
        let font = FontRef::from_index(&main, main_index)
            .ok_or_else(|| FontError::Unusable(config.family.clone().unwrap_or_default()))?;
        let metrics = measure(&font, pixels);
        info!(?metrics, "main font");
        Ok(Self {
            context: ScaleContext::new(),
            pixels,
            metrics,
            fallback: Fallback::new(config.fallback.clone(), database, Arc::new(notify)),
            main,
            main_index,
        })
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// Changes the size. Pending glyphs of the old size are never delivered.
    pub fn set_size(&mut self, pixels: f32) {
        self.pixels = pixels;
        if let Some(font) = FontRef::from_index(&self.main, self.main_index) {
            self.metrics = measure(&font, pixels);
        }
        self.fallback.forget_pending();
    }

    /// Glyphs that are still pending will not be delivered any more.
    pub fn forget_pending(&mut self) {
        self.fallback.forget_pending();
    }

    pub fn glyph(&mut self, key: GlyphKey) -> Lookup {
        if let Some(glyph) = boxes::draw(key.c, self.metrics) {
            return Lookup::Ready(glyph);
        }
        let request = raster::Request {
            key,
            text: None,
            pixels: self.pixels,
            metrics: self.metrics,
        };
        if let Some(font) = FontRef::from_index(&self.main, self.main_index)
            && let Some(id) = glyph_id(&font, key.c)
        {
            // The bundled and configured font share an id no system font can have.
            let glyph = raster::draw(&mut self.context, font, [u64::MAX; 2], id, &request);
            return Lookup::Ready(glyph);
        }
        if self.fallback.request(request) {
            Lookup::Pending
        } else {
            warn!("system fonts are unavailable");
            Lookup::Ready(Glyph::default())
        }
    }

    /// The picture of an emoji of several characters. It is blank if no font has it.
    pub fn sequence(&mut self, key: GlyphKey, text: Arc<str>) -> Lookup {
        let request = raster::Request {
            key,
            text: Some(text),
            pixels: self.pixels,
            metrics: self.metrics,
        };
        if self.fallback.request(request) {
            Lookup::Pending
        } else {
            Lookup::Ready(Glyph::default())
        }
    }

    /// Glyphs that were pending and are now ready. Those without a picture were given up
    /// because too many were waiting; look them up again if they are still needed.
    pub fn take_delivered(&mut self) -> Vec<(GlyphKey, Option<Glyph>)> {
        self.fallback.take_delivered()
    }
}

fn glyph_id(font: &FontRef<'_>, c: char) -> Option<GlyphId> {
    Some(font.charmap().map(c)).filter(|id| *id != 0)
}

fn measure(font: &FontRef<'_>, pixels: f32) -> Metrics {
    let metrics = font.metrics(&[]).scale(pixels);
    let advance = font
        .glyph_metrics(&[])
        .scale(pixels)
        .advance_width(font.charmap().map('M'));
    let advance = if advance > 0.0 { advance } else { pixels / 2.0 };
    let height = metrics.ascent + metrics.descent.abs() + metrics.leading;
    // Casts saturate, so broken fonts give odd but valid sizes.
    let cell = (
        (advance.round() as u32).clamp(1, 512),
        (height.ceil() as u32).clamp(1, 512),
    );
    Metrics {
        cell,
        baseline: ((metrics.ascent + metrics.leading / 2.0).round() as u32).min(cell.1),
        stroke: ((pixels / 14.0).round() as u32).max(1),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    fn key(c: char) -> GlyphKey {
        GlyphKey {
            c,
            bold: false,
            italic: false,
            wide: false,
            sequence: 0,
        }
    }

    fn fonts(pixels: f32) -> (Fonts, mpsc::Receiver<()>) {
        let (sender, receiver) = mpsc::channel();
        let notify = move || {
            let _ = sender.send(());
        };
        let fonts = Fonts::new(&FontConfig::default(), pixels, notify).unwrap();
        (fonts, receiver)
    }

    fn ready(lookup: Lookup) -> Glyph {
        match lookup {
            Lookup::Ready(glyph) => glyph,
            Lookup::Pending => panic!("glyph is pending"),
        }
    }

    fn ink(glyph: &Glyph) -> u64 {
        glyph.coverage.iter().map(|value| u64::from(*value)).sum()
    }

    fn deliver(fonts: &mut Fonts, receiver: &mpsc::Receiver<()>) -> Vec<(GlyphKey, Glyph)> {
        receiver.recv_timeout(Duration::from_secs(60)).unwrap();
        fonts
            .take_delivered()
            .into_iter()
            .map(|(key, glyph)| (key, glyph.expect("not given up")))
            .collect()
    }

    #[test]
    fn latin_comes_from_the_bundled_font() {
        let (mut fonts, _) = fonts(20.0);
        let cell = fonts.metrics().cell;
        let glyph = ready(fonts.glyph(key('A')));
        assert!(ink(&glyph) > 0);
        assert_eq!(glyph.coverage.len(), (glyph.width * glyph.height) as usize);
        assert!(glyph.left >= 0 && glyph.left as u32 + glyph.width <= cell.0);
        assert!(glyph.top >= 0 && glyph.top as u32 + glyph.height <= fonts.metrics().baseline + 1);
        assert_eq!(ink(&ready(fonts.glyph(key(' ')))), 0);
        let bold = ready(fonts.glyph(GlyphKey {
            bold: true,
            ..key('A')
        }));
        assert!(ink(&bold) > ink(&glyph));
    }

    #[test]
    fn size_changes_the_cell() {
        let (mut fonts, _) = fonts(16.0);
        let small = fonts.metrics().cell;
        fonts.set_size(32.0);
        let large = fonts.metrics().cell;
        assert!(large.0.abs_diff(2 * small.0) <= 1 && large.1.abs_diff(2 * small.1) <= 2);
    }

    #[test]
    fn chinese_and_japanese_come_from_system_fonts() {
        let (mut fonts, receiver) = fonts(20.0);
        let cell = fonts.metrics().cell;
        for c in ['中', 'か', '語'] {
            let key = GlyphKey {
                wide: true,
                ..key(c)
            };
            assert_eq!(fonts.glyph(key), Lookup::Pending);
            let delivered = deliver(&mut fonts, &receiver);
            assert_eq!(delivered.len(), 1);
            let (got, glyph) = &delivered[0];
            assert_eq!(*got, key);
            assert!(ink(glyph) > 0);
            assert!(glyph.width <= 2 * cell.0 + 1, "{} {}", glyph.width, cell.0);
            assert!(glyph.top >= 0, "{c} reaches into the line above");
            assert!(glyph.top as u32 + glyph.height <= cell.1, "{c} is too low");
        }
    }

    #[test]
    fn emoji_of_several_characters_have_one_picture() {
        let (mut fonts, receiver) = fonts(20.0);
        let (width, height) = fonts.metrics().cell;
        let texts = [
            "👨\u{200d}👩\u{200d}👧\u{200d}👦",
            "🇯🇵",
            "🇫🇷",
            "👍🏽",
            "👍🏿",
            "1\u{fe0f}\u{20e3}",
            "❤\u{fe0f}",
            "🏴\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
        ];
        let mut pictures: Vec<Glyph> = Vec::new();
        for (index, text) in texts.iter().enumerate() {
            let key = GlyphKey {
                wide: true,
                sequence: index as u32 + 1,
                ..key(text.chars().next().unwrap())
            };
            assert_eq!(fonts.sequence(key, (*text).into()), Lookup::Pending);
            let (got, glyph) = deliver(&mut fonts, &receiver).remove(0);
            assert_eq!(got, key);
            assert!(glyph.colored && ink(&glyph) > 0, "{text}");
            assert!(
                glyph.width <= 2 * width + 1 && glyph.height <= height + 1,
                "{text}"
            );
            assert!(!pictures.contains(&glyph), "{text} looks like another one");
            pictures.push(glyph);
        }
        // There is no such country, and no such family.
        for text in ["🇽🇽", "🍎\u{200d}🍏", "\u{fe0f}", "👨\u{200d}"] {
            let key = GlyphKey {
                sequence: 99,
                ..key('x')
            };
            fonts.sequence(key, text.into());
            assert_eq!(
                deliver(&mut fonts, &receiver)[0].1,
                Glyph::default(),
                "{text}"
            );
        }
    }

    #[test]
    fn unknown_characters_are_delivered_empty() {
        let (mut fonts, receiver) = fonts(20.0);
        let key = key('\u{10fffd}');
        assert_eq!(fonts.glyph(key), Lookup::Pending);
        assert_eq!(deliver(&mut fonts, &receiver), [(key, Glyph::default())]);
    }

    #[test]
    fn glyphs_of_an_old_size_are_not_delivered() {
        let (mut fonts, receiver) = fonts(20.0);
        fonts.glyph(key('中'));
        fonts.set_size(40.0);
        fonts.glyph(key('字'));
        let mut keys = Vec::new();
        while !keys.contains(&'字') {
            receiver.recv_timeout(Duration::from_secs(60)).unwrap();
            keys.extend(fonts.take_delivered().iter().map(|(key, _)| key.c));
        }
        assert_eq!(keys, ['字']);
    }

    #[test]
    fn configured_family() {
        let config = |family: &str| FontConfig {
            family: Some(family.into()),
            ..FontConfig::default()
        };
        let mut fonts = Fonts::new(&config("DejaVu Sans Mono"), 20.0, || {}).unwrap();
        assert!(ink(&ready(fonts.glyph(key('A')))) > 0);
        let error = Fonts::new(&config("No Such Font"), 20.0, || {})
            .err()
            .unwrap();
        assert!(error.to_string().contains("No Such Font"));
    }
}
