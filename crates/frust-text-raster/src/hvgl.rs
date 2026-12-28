//! The outlines of `hvgl`-only faces, read from CoreText and kept for one call.

use std::collections::HashMap;

use frust_coretext::{Face, Instance, Outline, is_hvgl_only};
use frust_scene::{Glyph, GlyphRun};
use kurbo::Affine;
use peniko::FontData;

/// The most outlines kept at once, as in `frust-engine`. A full map is emptied:
/// a fetch is deterministic, so a glyph asked again draws the same.
const MAX_CACHED_OUTLINES: usize = 1024;

/// What one call has opened and fetched, so that measuring and drawing use the
/// same paths. A refusal is kept too, so it is asked for once.
pub(crate) struct Hvgl {
    /// Whether a face is `hvgl`-only, by blob id and face index.
    hvgl_only: HashMap<(u64, u32), bool>,
    /// By blob id, face index and PostScript name.
    faces: Vec<((u64, u32, String), Option<Face>)>,
    /// By face (an index into `faces`) and normalized coordinates.
    instances: Vec<(usize, Vec<i16>, Option<Instance>)>,
    /// By instance (an index into `instances`) and glyph.
    outlines: HashMap<(usize, u32), Outline>,
    /// The most entries `outlines` holds.
    capacity: usize,
}

impl Default for Hvgl {
    fn default() -> Self {
        Self::with_capacity(MAX_CACHED_OUTLINES)
    }
}

impl Hvgl {
    /// A table keeping at most `capacity` outlines (at least one).
    fn with_capacity(capacity: usize) -> Self {
        Self {
            hvgl_only: HashMap::new(),
            faces: Vec::new(),
            instances: Vec::new(),
            outlines: HashMap::new(),
            capacity: capacity.max(1),
        }
    }

    /// [`is_hvgl_only`], reading the face's table directory once.
    pub(crate) fn is_hvgl_only(&mut self, font: &FontData) -> bool {
        let key = (font.data.id(), font.index);
        let known = self.hvgl_only.entry(key);
        *known.or_insert_with(|| is_hvgl_only(font))
    }

    /// The instance `run` draws from, to pass to [`Self::outline`], and its
    /// face's units per em; `None` when the run cannot be drawn.
    pub(crate) fn instance(&mut self, run: &GlyphRun) -> Option<(usize, f64)> {
        let name = run.font.postscript_name()?;
        let font = run.font.font();
        let (blob, index) = (font.data.id(), font.index);
        let known = |key: &(u64, u32, String)| key.0 == blob && key.1 == index && key.2 == name;
        let face = self.faces.iter().position(|(key, _)| known(key));
        let face = face.unwrap_or_else(|| {
            let opened = Face::open(font, name).ok();
            self.faces.push(((blob, index, name.to_owned()), opened));
            self.faces.len() - 1
        });
        let open = self.faces[face].1.as_ref()?;
        let coords = run.font.normalized_coords();
        let instance = self
            .instances
            .iter()
            .position(|(of, at, _)| *of == face && at == coords);
        let instance = instance.unwrap_or_else(|| {
            let copy = open.instance(coords).ok();
            self.instances.push((face, coords.to_vec(), copy));
            self.instances.len() - 1
        });
        self.instances[instance].2.as_ref()?;
        Some((instance, open.units_per_em()))
    }

    /// `glyph`'s outline at `instance`, fetched again only after the map filled.
    pub(crate) fn outline(&mut self, instance: usize, glyph: u32) -> &Outline {
        if self.outlines.len() >= self.capacity && !self.outlines.contains_key(&(instance, glyph)) {
            self.outlines.clear();
        }
        let instances = &self.instances;
        self.outlines.entry((instance, glyph)).or_insert_with(|| {
            let copy = instances[instance].2.as_ref();
            copy.map_or(Outline::Missing, |copy| copy.outline(glyph))
        })
    }

    /// How many faces the system was asked for.
    #[cfg(test)]
    pub(crate) fn faces_asked(&self) -> usize {
        self.faces.len()
    }
}

/// Where `glyph`'s outline, in font units with y up, lies in its run.
pub(crate) fn placement(glyph: &Glyph, font_size: f32, units_per_em: f64) -> Affine {
    let size = f64::from(font_size) / units_per_em;
    Affine::translate((f64::from(glyph.x), f64::from(glyph.y)))
        * Affine::scale_non_uniform(size, -size)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table with one refused instance: its glyphs are all missing, which is
    /// enough to fill the map without CoreText.
    fn without_coretext(capacity: usize) -> Hvgl {
        let mut hvgl = Hvgl::with_capacity(capacity);
        hvgl.instances.push((0, Vec::new(), None));
        hvgl
    }

    #[test]
    fn the_outline_map_never_exceeds_its_capacity() {
        let mut hvgl = without_coretext(3);
        for glyph in 0..10 {
            assert_eq!(*hvgl.outline(0, glyph), Outline::Missing);
            assert!(hvgl.outlines.len() <= 3, "{glyph}");
            assert!(hvgl.outlines.contains_key(&(0, glyph)));
        }
        // A glyph already held empties nothing, even in a full map.
        let mut hvgl = without_coretext(3);
        for glyph in [0, 1, 2, 0, 2, 1] {
            hvgl.outline(0, glyph);
        }
        assert_eq!(hvgl.outlines.len(), 3);
        hvgl.outline(0, 3);
        assert_eq!(hvgl.outlines.len(), 1);
        assert_eq!(Hvgl::default().capacity, MAX_CACHED_OUTLINES);
        assert_eq!(Hvgl::with_capacity(0).capacity, 1);
    }

    /// More glyphs than the map holds: measured and drawn as with no cap.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_small_capacity_measures_and_draws_the_same() {
        use crate::{Level, draw_runs, ink_bounds, transparent_pixels};
        let text = "\u{6837}\u{7247}\u{9648}\u{96c5}\u{4e2d}\u{6587}\u{5b57}\u{4f53}";
        let Some(runs) = crate::tests::system_han_runs(text) else {
            return;
        };
        let glyphs: usize = runs.iter().map(|run| run.glyphs.len()).sum();
        assert_eq!(glyphs, 8);
        let draw = |capacity| {
            let mut hvgl = Hvgl::with_capacity(capacity);
            let ink = ink_bounds(&runs, &mut hvgl, Affine::IDENTITY);
            let mut rgba = transparent_pixels(320, 64).expect("allocates");
            let (level, to) = (Level::baseline(), Affine::IDENTITY);
            let skipped = draw_runs(&runs, &mut hvgl, to, 320, 64, level, &mut rgba);
            (ink, skipped.expect("draws"), rgba, hvgl.outlines.len())
        };
        let (ink, skipped, rgba, held) = draw(usize::MAX);
        assert_eq!((skipped, held), (0, 8));
        assert!(rgba.iter().any(|byte| *byte != 0));
        let capped = draw(3);
        assert!(capped.3 <= 3, "{}", capped.3);
        assert_eq!((capped.0, capped.1), (ink, 0));
        assert!(capped.2 == rgba, "another image");
    }
}
