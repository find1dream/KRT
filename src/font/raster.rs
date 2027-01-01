//! Turns font outlines and bitmaps into glyph images.

use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Angle, Format, Transform};
use swash::{FontRef, GlyphId};

use super::{Glyph, GlyphKey, Metrics};

/// Part of the square above the baseline in Chinese, Japanese and Korean fonts.
const SQUARE_ASCENT: f32 = 0.88;

#[derive(Debug, Clone, Copy)]
pub(super) struct Request {
    pub key: GlyphKey,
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
    let coverage = match image.content {
        Content::Mask => image.data,
        Content::Color | Content::SubpixelMask => {
            let (pixels, _) = image.data.as_chunks::<4>();
            pixels.iter().map(color_coverage).collect()
        }
    };
    if coverage.len() != placement.width as usize * placement.height as usize {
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
        coverage,
    }
}

/// Emoji are drawn in the text colour: bright parts glow more than dark ones.
fn color_coverage(rgba: &[u8; 4]) -> u8 {
    let [r, g, b, a] = rgba.map(u32::from);
    let luma = (54 * r + 183 * g + 19 * b) / 256;
    // At most 255 * 255 / 255.
    (a * (64 + luma * 191 / 255) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_becomes_coverage() {
        assert_eq!(color_coverage(&[255, 255, 255, 255]), 255);
        assert_eq!(color_coverage(&[255, 255, 255, 0]), 0);
        assert_eq!(color_coverage(&[0, 0, 0, 255]), 64);
    }
}
