//! Finds the glyph that a font has for an emoji of several characters.
//!
//! Emoji fonts list them as ligatures. Their other rules, for example for flags that do not
//! exist, are left out: then there is no glyph, and the parts are drawn one by one.

use skrifa::raw::tables::gsub::{LigatureSubst, SubstitutionSubtables};
use skrifa::raw::{FontRef, TableProvider};
use skrifa::{GlyphId, GlyphId16, MetadataProvider};

/// Asks for a picture instead of text, and fonts do not list it.
const EMOJI_STYLE: char = '\u{fe0f}';

/// The only glyph for all of `text`, if there is one.
pub(super) fn glyph(data: &[u8], index: u32, text: &str) -> Option<u16> {
    let font = FontRef::from_index(data, index).ok()?;
    let charmap = font.charmap();
    let characters = text.chars().filter(|c| *c != EMOJI_STYLE);
    let glyph = |c| GlyphId16::try_from(charmap.map(c)?).ok();
    let mut glyphs: Vec<GlyphId16> = characters.map(glyph).collect::<Option<_>>()?;
    if glyphs.len() > 1 {
        join(&font, &mut glyphs);
    }
    match glyphs[..] {
        [glyph] if GlyphId::from(glyph) != GlyphId::NOTDEF => Some(glyph.to_u16()),
        _ => None,
    }
}

/// Replaces glyphs by ligatures. Rules come in the order in which they apply.
fn join(font: &FontRef<'_>, glyphs: &mut Vec<GlyphId16>) {
    let Ok(lookups) = font.gsub().and_then(|table| table.lookup_list()) else {
        return;
    };
    for lookup in lookups.lookups().iter().flatten() {
        let Ok(SubstitutionSubtables::Ligature(rules)) = lookup.subtables() else {
            continue;
        };
        let mut at = 0;
        while at < glyphs.len() {
            let mut rules = rules.iter().flatten();
            if let Some((count, ligature)) = rules.find_map(|rules| find(&rules, &glyphs[at..])) {
                glyphs.splice(at..at + count, [ligature]);
            }
            at += 1;
        }
    }
}

/// How many of the first glyphs are replaced, and by what.
fn find(rules: &LigatureSubst<'_>, glyphs: &[GlyphId16]) -> Option<(usize, GlyphId16)> {
    // The other format is for fonts with more than 65,535 glyphs.
    let LigatureSubst::Format1(rules) = rules else {
        return None;
    };
    let (first, rest) = glyphs.split_first()?;
    let index = rules.coverage().ok()?.get(*first)?;
    let ligatures = rules
        .ligature_sets()
        .get(usize::try_from(index).ok()?)
        .ok()?;
    ligatures.ligatures().iter().flatten().find_map(|ligature| {
        let others = ligature.component_glyph_ids();
        let fits = rest.len() >= others.len()
            && others
                .iter()
                .zip(rest)
                .all(|(other, glyph)| other.get() == *glyph);
        fits.then(|| (others.len() + 1, ligature.ligature_glyph()))
    })
}
