//! Turns font outlines and bitmaps into glyph images.

use std::sync::Arc;

use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Angle, Format, Transform};
use swash::{FontRef, GlyphId};

use super::{Glyph, GlyphKey, Metrics};

/// Part of the square above the baseline in Chinese, Japanese and Korean fonts.
const SQUARE_ASCENT: f32 = 0.88;

#[derive(Debug, Clone)]
pub(super) struct Request {
    pub key: GlyphKey,
    /// All characters of an emoji that has more than one.
    pub text: Option<Arc<str>>,
    pub pixels: f32,
    pub metrics: Metrics,
}

/// Draws glyph `id` of `font`; `cache` identifies the font within `context`.
pub(super) fn draw(
    context: &mut ScaleContext,
    font: FontRef<'_>,
    cache: [u64; 2],
    id: GlyphId,
    request: &Request,
) -> Glyph {
    let (cell_width, _) = request.metrics.cell;
    let available = (cell_width * if request.key.wide { 2 } else { 1 }) as f32;
    let advance = font
        .glyph_metrics(&[])
        .scale(request.pixels)
        .advance_width(id);
    // Glyphs of other fonts may be too wide for the cell.
    let shrink = if advance > available + 0.5 {
        available / advance
    } else {
        1.0
    };
    let pixels = request.pixels * shrink;

    let mut scaler = context
        .builder_with_id(font, cache)
        .size(pixels)
        .hint(false)
        .build();
    let sources = [
        Source::ColorOutline(0),
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Outline,
        Source::Bitmap(StrikeWith::BestFit),
    ];
    let mut render = Render::new(&sources);
    render.format(Format::Alpha);
    if request.key.bold {
        render.embolden(pixels / 40.0);
    }
    if request.key.italic {
        render.transform(Some(Transform::skew(
            Angle::from_degrees(12.0),
            Angle::from_degrees(0.0),
        )));
    }
    let Some(image) = render.render(&mut scaler, id) else {
        return Glyph::default();
    };
    let placement = image.placement;
    let (width, colored) = (placement.width as usize, image.content == Content::Color);
    let coverage = match image.content {
        Content::Mask => image.data,
        Content::SubpixelMask => return Glyph::default(),
        Content::Color => {
            let mut pixels = image.data;
            if let Source::ColorOutline(_) = image.source {
                undo_coverage(&mut pixels);
            }
            separate(&pixels, width)
        }
    };
    let values = if colored { 4 } else { 1 };
    if coverage.len() != values * width * placement.height as usize {
        return Glyph::default();
    }
    let advance = advance * shrink;
    let pen = if advance > 0.0 {
        ((available - advance) / 2.0).round()
    } else {
        // Combining marks are drawn relative to the end of the character before them.
        available
    };
    // Characters two cells wide are designed to fill a square. It is centred in the cell,
    // because the baseline of the main font would push it into the line above.
    let baseline = if request.key.wide {
        let (_, cell_height) = request.metrics.cell;
        ((cell_height as f32 - pixels) / 2.0 + SQUARE_ASCENT * pixels).round() as i32
    } else {
        request.metrics.baseline as i32
    };
    Glyph {
        left: pen as i32 + placement.left,
        top: baseline - placement.top,
        width: placement.width,
        height: placement.height,
        colored,
        coverage,
    }
}

/// Layered outlines come with colours that are darker where they cover a pixel only in part.
fn undo_coverage(rgba: &mut [u8]) {
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    for [r, g, b, a] in pixels {
        for channel in [r, g, b] {
            // At most 255.
            *channel = (u32::from(*channel) * 255 / u32::from((*a).max(1))).min(255) as u8;
        }
    }
}

/// Sorts the channels of each row: all red values first, and so on.
fn separate(rgba: &[u8], width: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for row in rgba.chunks_exact(4 * width.max(1)) {
        let (pixels, _) = row.as_chunks::<4>();
        for channel in 0..4 {
            out.extend(pixels.iter().map(|pixel| pixel[channel]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partly_covered_pixels_keep_their_colour() {
        let mut pixels = [[100, 50, 0, 128], [0; 4], [9, 8, 7, 255]];
        undo_coverage(pixels.as_flattened_mut());
        assert_eq!(pixels, [[199, 99, 0, 128], [0; 4], [9, 8, 7, 255]]);
    }

    #[test]
    fn channels_are_separated_by_row() {
        let pixels = [
            [1, 2, 3, 4],
            [5, 6, 7, 8],
            [9, 10, 11, 12],
            [13, 14, 15, 16],
        ];
        let sorted = separate(pixels.as_flattened(), 2);
        assert_eq!(
            sorted,
            [1, 5, 2, 6, 3, 7, 4, 8, 9, 13, 10, 14, 11, 15, 12, 16]
        );
        assert!(separate(&[], 0).is_empty());
    }
}
