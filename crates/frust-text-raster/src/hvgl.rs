//! The outlines of `hvgl`-only faces, read from CoreText and kept for one call.

use std::collections::HashMap;

use frust_coretext::{Face, Instance, Outline};
use frust_scene::{Glyph, GlyphRun};
use kurbo::Affine;

/// What one call has opened and fetched, so that measuring and drawing use the
/// same paths. A refusal is kept too, so it is asked for once.
#[derive(Default)]
pub(crate) struct Hvgl {
    /// By blob id, face index and PostScript name.
    faces: Vec<((u64, u32, String), Option<Face>)>,
    /// By face (an index into `faces`) and normalized coordinates.
    instances: Vec<(usize, Vec<i16>, Option<Instance>)>,
    /// By instance (an index into `instances`) and glyph.
    outlines: HashMap<(usize, u32), Outline>,
}

impl Hvgl {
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

    /// `glyph`'s outline at `instance`, fetched once.
    pub(crate) fn outline(&mut self, instance: usize, glyph: u32) -> &Outline {
        let instances = &self.instances;
        self.outlines.entry((instance, glyph)).or_insert_with(|| {
            let copy = instances[instance].2.as_ref();
            copy.map_or(Outline::Missing, |copy| copy.outline(glyph))
        })
    }

    /// Whether any face was asked of the system.
    #[cfg(test)]
    pub(crate) fn opened_none(&self) -> bool {
        self.faces.is_empty()
    }
}

/// Where `glyph`'s outline, in font units with y up, lies in its run.
pub(crate) fn placement(glyph: &Glyph, font_size: f32, units_per_em: f64) -> Affine {
    let size = f64::from(font_size) / units_per_em;
    Affine::translate((f64::from(glyph.x), f64::from(glyph.y)))
        * Affine::scale_non_uniform(size, -size)
}
