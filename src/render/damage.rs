//! Finds out which rows of pixels differ from the last picture, so that the rest need not be
//! drawn again.

use std::ops::Range;
use std::time::Duration;

use super::scene::{Outline, Quad, Scene};

/// What the last picture was made of.
#[derive(Debug, Default)]
pub(super) struct Previous {
    areas: Vec<Quad>,
    marks: Vec<Quad>,
    /// Everything else, which hardly ever changes.
    rest: Option<Rest>,
}

#[derive(Debug, Clone, PartialEq)]
struct Rest {
    background: [u8; 3],
    transparency: f32,
    only_color: Option<[u8; 3]>,
    scanline: u32,
    /// The same quads can show other glyphs after the atlas was emptied.
    atlas: u64,
    top: usize,
    height: u32,
    pictures: Vec<Outline>,
}

impl Previous {
    /// Rows of pixels where `scene` may look different from the one before. `atlas` changes
    /// whenever the atlas is emptied.
    pub fn replace(&mut self, scene: &Scene<'_>, atlas: u64, height: u32) -> Range<u32> {
        let rest = Rest {
            background: scene.background,
            transparency: scene.transparency,
            only_color: scene.only_color,
            scanline: scene.scanline,
            atlas,
            // Only matters for what is above or below pictures.
            top: if scene.pictures.is_empty() {
                0
            } else {
                scene.quads.len() - scene.top
            },
            height,
            pictures: scene
                .pictures
                .iter()
                .map(|picture| picture.outline.clone())
                .collect(),
        };
        let (areas, marks) = scene.quads.split_at(scene.areas);
        let same = self.rest.as_ref() == Some(&rest);
        self.rest = Some(rest);
        let rows = if same {
            let changed = union(changed(&self.areas, areas), changed(&self.marks, marks));
            changed.start.min(height)..changed.end.min(height)
        } else {
            0..height
        };
        self.areas.clear();
        self.areas.extend_from_slice(areas);
        self.marks.clear();
        self.marks.extend_from_slice(marks);
        rows
    }
}

/// Rows that still change because of the afterglow, each for some time.
#[derive(Debug, Default)]
pub(super) struct Fading(Vec<(Range<u32>, Duration)>);

impl Fading {
    /// Lets time pass. Returns all rows that may be different since the last picture, where
    /// some `changed` and fade for the time `lasting` from now on.
    pub fn pass(
        &mut self,
        elapsed: Duration,
        changed: Range<u32>,
        lasting: Duration,
    ) -> Range<u32> {
        let old = self.0.iter().map(|(rows, _)| rows.clone());
        let rows = old.fold(changed.clone(), union);
        self.0.retain_mut(|(_, left)| {
            *left = left.saturating_sub(elapsed);
            !left.is_zero()
        });
        if !changed.is_empty() {
            self.0.push((changed, lasting));
        }
        rows
    }

    /// The same if all of the afterglow is removed.
    pub fn clear(&mut self, changed: Range<u32>) -> Range<u32> {
        let all = self.0.drain(..);
        all.fold(changed, |rows, (old, _)| union(rows, old))
    }
}

/// The smallest range with both.
pub(super) fn union(a: Range<u32>, b: Range<u32>) -> Range<u32> {
    if a.is_empty() {
        b
    } else if b.is_empty() {
        a
    } else {
        a.start.min(b.start)..a.end.max(b.end)
    }
}

/// Rows covered by what is not the same at the start and at the end of both lists. As the
/// order of everything else is the same too, all other rows look the same.
fn changed(old: &[Quad], new: &[Quad]) -> Range<u32> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[start..], &new[start..]);
    let pairs = old.iter().rev().zip(new.iter().rev());
    let end = pairs.take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[..old.len() - end], &new[..new.len() - end]);
    old.iter().chain(new).fold(0..0, |rows, quad| {
        let top = quad.position[1];
        // Negative values become zero.
        let covered = top.floor() as u32..(top + quad.size[1]).ceil() as u32;
        union(rows, covered)
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn quad(x: f32, y: f32) -> Quad {
        Quad {
            position: [x, y],
            size: [10.0, 20.0],
            atlas: [0.0; 2],
            color: [1, 2, 3],
            solid: 0,
        }
    }

    fn scene(quads: &[Quad], areas: usize) -> Scene<'static> {
        Scene {
            quads: quads.to_vec(),
            areas,
            ..Scene::default()
        }
    }

    #[test]
    fn only_changed_rows_are_reported() {
        let mut previous = Previous::default();
        let quads = [quad(0.0, 0.0), quad(0.0, 20.0), quad(0.0, 40.0)];
        assert_eq!(previous.replace(&scene(&quads, 1), 0, 100), 0..100);
        assert_eq!(previous.replace(&scene(&quads, 1), 0, 100), 0..0);
        // One is added, moved and removed.
        let more = [quads[0], quads[1], quad(10.0, 20.0), quads[2]];
        assert_eq!(previous.replace(&scene(&more, 1), 0, 100), 20..40);
        let moved = [quads[0], quads[1], quad(10.0, -5.0), quads[2]];
        assert_eq!(previous.replace(&scene(&moved, 1), 0, 100), 0..40);
        assert_eq!(previous.replace(&scene(&quads, 1), 0, 100), 0..15);
        // A background and text, at once.
        let both = [quad(0.0, 60.0), quads[1], quad(0.0, 95.0)];
        assert_eq!(previous.replace(&scene(&both, 1), 0, 100), 0..100);
    }

    #[test]
    fn rows_fade_for_a_while_each() {
        let ms = Duration::from_millis;
        let mut fading = Fading::default();
        assert_eq!(fading.pass(ms(0), 0..100, ms(50)), 0..100);
        assert_eq!(fading.pass(ms(30), 40..50, ms(50)), 0..100);
        assert_eq!(fading.pass(ms(30), 0..0, ms(50)), 0..100, "the last step");
        assert_eq!(fading.pass(ms(10), 20..30, ms(50)), 20..50);
        assert_eq!(fading.clear(60..70), 20..70);
        assert_eq!(fading.pass(ms(10), 0..0, ms(50)), 0..0);
    }

    #[test]
    fn everything_is_drawn_when_anything_else_changes() {
        let mut previous = Previous::default();
        let quads = [quad(0.0, 0.0)];
        let scene = scene(&quads, 0);
        previous.replace(&scene, 0, 100);
        assert_eq!(previous.replace(&scene, 1, 100), 0..100, "the atlas");
        assert_eq!(previous.replace(&scene, 1, 90), 0..90, "the size");
        let green = Scene {
            background: [0, 9, 0],
            ..scene.clone()
        };
        assert_eq!(previous.replace(&green, 1, 90), 0..90);
        assert_eq!(previous.replace(&green, 1, 90), 0..0);
    }

    proptest! {
        /// Rows that are not reported have the same quads in the same order.
        #[test]
        fn other_rows_are_the_same(
            old in prop::collection::vec((0..3u8, 0..8u8), 0..12),
            new in prop::collection::vec((0..3u8, 0..8u8), 0..12),
        ) {
            let quads = |list: &[(u8, u8)]| -> Vec<Quad> {
                let quads = list.iter();
                quads.map(|(x, y)| quad((*x).into(), f32::from(*y) * 10.0)).collect()
            };
            let (old, new) = (quads(&old), quads(&new));
            let rows = changed(&old, &new);
            for row in (0..100).filter(|row| !rows.contains(row)) {
                let here = |quads: &[Quad]| -> Vec<Quad> {
                    let top = |quad: &Quad| quad.position[1] as u32;
                    let quads = quads.iter().copied();
                    quads.filter(|quad| (top(quad)..top(quad) + 20).contains(&row)).collect()
                };
                prop_assert_eq!(here(&old), here(&new));
            }
        }
    }
}
