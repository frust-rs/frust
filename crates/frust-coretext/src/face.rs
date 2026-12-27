//! Which face glyph ids are drawn from: the face CoreText opens by a
//! PostScript name, checked against the font's bytes before its outlines are
//! used ([`FaceShape`], [`cmap_disagreement`]), and why one is refused
//! ([`Refusal`]). Also the `sfnt` tables those checks and the variation
//! instances rest on (`fvar`, `avar`, `maxp`, `cmap`).

use std::sync::{Arc, OnceLock};

use peniko::FontData;

use crate::ffi::{CtFace, UNAVAILABLE};
use crate::sfnt::{
    head_units_per_em, read_u16, read_u32, table_directory, table_record, table_start,
};
use crate::{F2DOT14_ONE, FIXED_ONE};

/// `fvar`, the face's variation axes.
const FVAR_TAG: [u8; 4] = *b"fvar";
/// `maxp`, whose `numGlyphs` is the face's glyph count.
const MAXP_TAG: [u8; 4] = *b"maxp";
/// Where `numGlyphs` sits in a `maxp` table (either version).
const MAXP_NUM_GLYPHS: usize = 4;
/// `avar`, the face's per-axis normalization remapping.
const AVAR_TAG: [u8; 4] = *b"avar";
/// An `fvar` header's fixed length, ahead of its axis records.
const FVAR_HEADER_LEN: usize = 16;
/// The shortest `fvar` axis record: tag, minimum, default, maximum, flags and
/// name id.
const FVAR_AXIS_MIN_LEN: usize = 20;
/// An `avar` header's fixed length, ahead of its segment maps.
const AVAR_HEADER_LEN: usize = 8;
/// `cmap`, the face's character map.
const CMAP_TAG: [u8; 4] = *b"cmap";
/// How many codepoints of the bytes' `cmap` are compared with CoreText's
/// character map when a face is opened.
const CMAP_SAMPLES: usize = 16;

/// `hvgl`, as a table record's tag reads.
const HVGL_TAG: [u8; 4] = *b"hvgl";
/// The outline tables the Rust font stack reads: a face carrying any of them is
/// one it can draw on its own.
const OUTLINE_TAGS: [[u8; 4]; 3] = [*b"glyf", *b"CFF ", *b"CFF2"];

/// Whether `font`'s face keeps its outlines only in an `hvgl` table, so its
/// glyphs must come from CoreText: `hvgl` is present and none of `glyf`,
/// `CFF ` and `CFF2` is. `false` for bytes with no readable table directory.
pub fn is_hvgl_only(font: &FontData) -> bool {
    let data = font.data.data();
    table_directory(data, font.index).is_some_and(|directory| {
        table_record(data, directory, HVGL_TAG).is_some()
            && OUTLINE_TAGS
                .iter()
                .all(|tag| table_record(data, directory, *tag).is_none())
    })
}

/// One `fvar` axis of a face, with its `avar` segment map.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    /// The axis tag as a big-endian integer — CoreText's axis identifier.
    pub tag: u32,
    /// The axis minimum, in user units.
    pub min: f64,
    /// The axis default, in user units.
    pub default: f64,
    /// The axis maximum, in user units.
    pub max: f64,
    /// The axis's `avar` map as `(from, to)` normalized pairs; empty when the
    /// face has no `avar` (the identity).
    pub(crate) avar: Vec<(f64, f64)>,
}

/// The face's `fvar` axes with their `avar` maps, or none when it has no
/// readable `fvar`. An `avar` whose axis count disagrees with `fvar`'s is
/// ignored (the identity), as is any part of one that does not fit the blob.
pub(crate) fn variation_axes(data: &[u8], directory: usize) -> Vec<Axis> {
    let Some(mut axes) = fvar_axes(data, directory) else {
        return Vec::new();
    };
    if let Some(maps) = avar_maps(data, directory).filter(|maps| maps.len() == axes.len()) {
        for (axis, map) in axes.iter_mut().zip(maps) {
            axis.avar = map;
        }
    }
    axes
}

/// The `fvar` axis records, without their `avar` maps.
fn fvar_axes(data: &[u8], directory: usize) -> Option<Vec<Axis>> {
    fvar_axes_at(data, table_start(data, directory, FVAR_TAG)?)
}

/// The axis records of the `fvar` table starting at `table` in `data` — a
/// face's, or a table CoreText copied out on its own (at 0).
fn fvar_axes_at(data: &[u8], table: usize) -> Option<Vec<Axis>> {
    if data.len() < table.checked_add(FVAR_HEADER_LEN)? {
        return None;
    }
    let first = table.checked_add(usize::from(read_u16(data, table.checked_add(4)?)?))?;
    let count = usize::from(read_u16(data, table.checked_add(8)?)?);
    let size = usize::from(read_u16(data, table.checked_add(10)?)?);
    if size < FVAR_AXIS_MIN_LEN {
        return None;
    }
    let fixed = |at: usize| -> Option<f64> {
        Some(f64::from(read_u32(data, at)?.cast_signed()) / FIXED_ONE)
    };
    (0..count)
        .map(|index| {
            let at = first.checked_add(index.checked_mul(size)?)?;
            Some(Axis {
                tag: read_u32(data, at)?,
                min: fixed(at.checked_add(4)?)?,
                default: fixed(at.checked_add(8)?)?,
                max: fixed(at.checked_add(12)?)?,
                avar: Vec::new(),
            })
        })
        .collect()
}

/// The `avar` segment maps, one per axis, as normalized `(from, to)` pairs.
/// Version 2's extra variation data is not read; its segment maps are.
fn avar_maps(data: &[u8], directory: usize) -> Option<Vec<Vec<(f64, f64)>>> {
    let table = table_start(data, directory, AVAR_TAG)?;
    let major = read_u16(data, table)?;
    if major != 1 && major != 2 {
        return None;
    }
    let count = usize::from(read_u16(data, table.checked_add(6)?)?);
    let f2dot14 = |at: usize| -> Option<f64> {
        Some(f64::from(read_u16(data, at)?.cast_signed()) / F2DOT14_ONE)
    };
    let mut at = table.checked_add(AVAR_HEADER_LEN)?;
    let mut maps = Vec::with_capacity(count);
    for _ in 0..count {
        let pairs = usize::from(read_u16(data, at)?);
        at = at.checked_add(2)?;
        let map = (0..pairs)
            .map(|pair| {
                let pair_at = at.checked_add(pair.checked_mul(4)?)?;
                Some((f2dot14(pair_at)?, f2dot14(pair_at.checked_add(2)?)?))
            })
            .collect::<Option<Vec<_>>>()?;
        at = at.checked_add(pairs.checked_mul(4)?)?;
        maps.push(map);
    }
    Some(maps)
}

/// `maxp.numGlyphs`: how many glyphs the face's bytes hold.
fn maxp_num_glyphs(data: &[u8], directory: usize) -> Option<usize> {
    let table = table_start(data, directory, MAXP_TAG)?;
    read_u16(data, table.checked_add(MAXP_NUM_GLYPHS)?).map(usize::from)
}

/// What a face's bytes and the CoreText face opened by its name must agree
/// on before the bytes' glyph ids are drawn from CoreText's outlines.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FaceShape {
    /// The glyph count; `None` when the bytes carry no readable `maxp`.
    glyph_count: Option<usize>,
    /// `unitsPerEm`; `None` when the bytes carry no usable `head`.
    units_per_em: Option<u32>,
    /// The `fvar` axis tags, in axis order; empty for a face that does not
    /// vary.
    axis_tags: Vec<u32>,
}

impl FaceShape {
    /// The shape `font`'s bytes declare.
    fn of_bytes(font: &FontData) -> Self {
        let data = font.data.data();
        let Some(directory) = table_directory(data, font.index) else {
            return Self {
                glyph_count: None,
                units_per_em: None,
                axis_tags: Vec::new(),
            };
        };
        Self {
            glyph_count: maxp_num_glyphs(data, directory),
            units_per_em: head_units_per_em(data, directory).map(u32::from),
            axis_tags: axis_tags(fvar_axes(data, directory)),
        }
    }

    /// The shape of the face CoreText opened.
    fn of_installed(face: &CtFace) -> Self {
        let fvar = face.table(FVAR_TAG);
        Self {
            glyph_count: Some(face.glyph_count()),
            units_per_em: Some(face.units_per_em()),
            axis_tags: axis_tags(fvar.as_deref().and_then(|table| fvar_axes_at(table, 0))),
        }
    }

    /// Where `installed` disagrees with these bytes, for the warning; `None`
    /// when the two agree on every field.
    fn disagreement(&self, installed: &Self) -> Option<String> {
        if self.glyph_count != installed.glyph_count {
            return Some(format!(
                "glyph count {} in the bytes, {} in CoreText's face",
                or_none(self.glyph_count),
                or_none(installed.glyph_count),
            ));
        }
        if self.units_per_em != installed.units_per_em {
            return Some(format!(
                "unitsPerEm {} in the bytes, {} in CoreText's face",
                or_none(self.units_per_em),
                or_none(installed.units_per_em),
            ));
        }
        if self.axis_tags.len() != installed.axis_tags.len() {
            return Some(format!(
                "fvar axis count {} in the bytes, {} in CoreText's face",
                self.axis_tags.len(),
                installed.axis_tags.len(),
            ));
        }
        if self.axis_tags != installed.axis_tags {
            return Some(format!(
                "fvar axes [{}] in the bytes, [{}] in CoreText's face",
                capped_tag_list(&self.axis_tags),
                capped_tag_list(&installed.axis_tags),
            ));
        }
        None
    }
}

/// How one range of a Unicode `cmap` subtable maps its codepoints to glyphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RangeMap {
    /// Format 12: the first codepoint's glyph, the rest following in order.
    Sequential(u32),
    /// Format 4 without an `idRangeOffset`: the codepoint plus a delta,
    /// modulo 65536.
    Delta(u16),
    /// Format 4 through its `glyphIdArray`: where the range's first entry
    /// sits in the blob, and the delta added to a non-zero entry.
    Indexed {
        /// The blob offset of the first codepoint's entry.
        at: usize,
        /// Added to a non-zero entry, modulo 65536.
        delta: u16,
    },
}

/// One run of consecutive codepoints of a Unicode `cmap` subtable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CmapRange {
    /// The first codepoint.
    first: u32,
    /// The last codepoint, inclusive.
    last: u32,
    /// How the range's codepoints map to glyphs.
    map: RangeMap,
}

impl CmapRange {
    /// `codepoint`'s glyph in `data`, or `None` when it falls outside the
    /// range or its entry does not fit the blob.
    fn glyph(&self, data: &[u8], codepoint: u32) -> Option<u16> {
        let offset = codepoint.checked_sub(self.first)?;
        match self.map {
            RangeMap::Sequential(first) => u16::try_from(first.checked_add(offset)?).ok(),
            RangeMap::Delta(delta) => Some(u16::try_from(codepoint).ok()?.wrapping_add(delta)),
            RangeMap::Indexed { at, delta } => {
                let entry = read_u16(data, at.checked_add(usize::try_from(offset).ok()? * 2)?)?;
                Some(if entry == 0 {
                    0
                } else {
                    entry.wrapping_add(delta)
                })
            }
        }
    }
}

/// A face's best Unicode `cmap` subtable: format 12 (full repertoire) over
/// format 4 (BMP), as a shaper prefers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UnicodeCmap {
    /// Where the subtable starts in the blob.
    at: usize,
    /// Its format, 4 or 12.
    format: u16,
    /// How many ranges (format 4 segments, format 12 groups) it declares.
    ranges: usize,
}

impl UnicodeCmap {
    /// The best Unicode subtable of the `cmap` table starting at `table`, or
    /// `None` when it has none this module reads.
    fn find(data: &[u8], table: usize) -> Option<Self> {
        let count = usize::from(read_u16(data, table.checked_add(2)?)?);
        let mut best: Option<(u8, usize, u16)> = None;
        for index in 0..count {
            let record = table.checked_add(4)?.checked_add(index.checked_mul(8)?)?;
            let platform = read_u16(data, record)?;
            let encoding = read_u16(data, record.checked_add(2)?)?;
            let offset = usize::try_from(read_u32(data, record.checked_add(4)?)?).ok()?;
            let at = table.checked_add(offset)?;
            let format = read_u16(data, at)?;
            let rank = match (platform, encoding, format) {
                (3, 10, 12) | (0, 4 | 6, 12) => 2,
                (3, 1, 4) | (0, 0..=3, 4) => 1,
                _ => continue,
            };
            if best.is_none_or(|(best_rank, ..)| rank > best_rank) {
                best = Some((rank, at, format));
            }
        }
        let (_, at, format) = best?;
        let ranges = if format == 12 {
            usize::try_from(read_u32(data, at.checked_add(12)?)?).ok()?
        } else {
            usize::from(read_u16(data, at.checked_add(6)?)? / 2)
        };
        Some(Self { at, format, ranges })
    }

    /// Range `index` (`< self.ranges`), or `None` when it does not fit the
    /// blob, is inverted, or is format 4's terminating `0xFFFF` segment.
    fn range(&self, data: &[u8], index: usize) -> Option<CmapRange> {
        if self.format == 12 {
            let group = self
                .at
                .checked_add(16)?
                .checked_add(index.checked_mul(12)?)?;
            let first = read_u32(data, group)?;
            let last = read_u32(data, group.checked_add(4)?)?;
            let map = RangeMap::Sequential(read_u32(data, group.checked_add(8)?)?);
            return (first <= last).then_some(CmapRange { first, last, map });
        }
        let segments_x2 = self.ranges.checked_mul(2)?;
        let segment = index.checked_mul(2)?;
        let ends = self.at.checked_add(14)?;
        let starts = ends.checked_add(segments_x2)?.checked_add(2)?;
        let deltas = starts.checked_add(segments_x2)?;
        let offsets = deltas.checked_add(segments_x2)?.checked_add(segment)?;
        let last = read_u16(data, ends.checked_add(segment)?)?;
        let first = read_u16(data, starts.checked_add(segment)?)?;
        let delta = read_u16(data, deltas.checked_add(segment)?)?;
        let range_offset = usize::from(read_u16(data, offsets)?);
        if first > last || first == 0xFFFF {
            return None;
        }
        let map = if range_offset == 0 {
            RangeMap::Delta(delta)
        } else {
            RangeMap::Indexed {
                at: offsets.checked_add(range_offset)?,
                delta,
            }
        };
        Some(CmapRange {
            first: u32::from(first),
            last: u32::from(last),
            map,
        })
    }
}

/// Up to `count` `(codepoint, glyph)` pairs of the face's Unicode `cmap`:
/// the middle codepoint of `count` ranges spread evenly over the subtable
/// (each the middle of an equal share of its ranges), so the cost is
/// `count` range reads however large the `cmap`. A pick that maps to glyph 0,
/// is not a scalar value or does not fit the blob is left out; none at all
/// when the face has no Unicode subtable.
fn cmap_sample(data: &[u8], directory: usize, count: usize) -> Vec<(char, u16)> {
    let Some(cmap) =
        table_start(data, directory, CMAP_TAG).and_then(|table| UnicodeCmap::find(data, table))
    else {
        return Vec::new();
    };
    let picks = count.min(cmap.ranges);
    (0..picks)
        .filter_map(|pick| {
            let index = (2 * pick + 1).checked_mul(cmap.ranges)? / (2 * picks);
            let range = cmap.range(data, index)?;
            let codepoint = range.first + (range.last - range.first) / 2;
            let glyph = range.glyph(data, codepoint).filter(|glyph| *glyph != 0)?;
            Some((char::from_u32(codepoint)?, glyph))
        })
        .collect()
}

/// Where CoreText's character map disagrees with `font`'s bytes on a sample
/// of their `cmap` ([`cmap_sample`], [`CMAP_SAMPLES`] codepoints), for the
/// warning; `None` when every sampled codepoint maps to the same glyph in
/// both. Bytes with no mapped Unicode codepoint never agree. Glyph
/// substitutions (`GSUB`) are not compared.
fn cmap_disagreement(font: &FontData, face: &CtFace) -> Option<String> {
    let data = font.data.data();
    let sample = table_directory(data, font.index)
        .map(|directory| cmap_sample(data, directory, CMAP_SAMPLES))
        .unwrap_or_default();
    if sample.is_empty() {
        return Some("no mapped Unicode codepoint in the bytes' cmap".to_owned());
    }
    let characters: Vec<char> = sample.iter().map(|(character, _)| *character).collect();
    let installed = face.glyphs_for(&characters);
    if installed.len() != sample.len() {
        return Some("CoreText mapped none of the sampled codepoints".to_owned());
    }
    sample
        .iter()
        .zip(installed)
        .find(|((_, bytes), installed)| bytes != installed)
        .map(|((character, bytes), installed)| {
            format!(
                "U+{:04X} is glyph {bytes} in the bytes, {installed} in CoreText's face",
                u32::from(*character),
            )
        })
}

/// `value` for a log line, `none` when absent.
fn or_none(value: Option<impl core::fmt::Display>) -> String {
    value.map_or_else(|| "none".to_owned(), |value| value.to_string())
}

/// The tags of `axes`, in axis order (none for a face without `fvar`).
fn axis_tags(axes: Option<Vec<Axis>>) -> Vec<u32> {
    axes.unwrap_or_default()
        .iter()
        .map(|axis| axis.tag)
        .collect()
}

/// `tags` as escaped four-character codes, for a log line: the bytes come
/// from a font, so nothing in them is trusted to be printable.
pub(crate) fn tag_list(tags: &[u32]) -> String {
    tags.iter()
        .map(|tag| tag.to_be_bytes().escape_ascii().to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The most tags [`capped_tag_list`] names.
const LISTED_TAGS: usize = 8;

/// [`tag_list`] of the first [`LISTED_TAGS`] tags, then how many more there
/// are: the font says how many axes it has.
fn capped_tag_list(tags: &[u32]) -> String {
    match tags.split_at_checked(LISTED_TAGS) {
        Some((listed, more)) if !more.is_empty() => {
            format!("{} and {} more", tag_list(listed), more.len())
        }
        _ => tag_list(tags),
    }
}

/// Why [`Face::open`] refuses a face. No glyph may be drawn from a refused one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not an Apple target: there is no CoreText to read outlines with.
    Unsupported,
    /// CoreText answered another face for the name.
    Substituted {
        /// The PostScript name CoreText resolved to, as it reports it
        /// (unescaped and uncut).
        resolved: String,
    },
    /// The font's bytes and the CoreText face its name opened disagree, so the
    /// bytes' glyph ids may not index that face.
    BytesMismatch {
        /// Where they disagree. Names and tags read from the font are escaped.
        detail: String,
    },
    /// The face could not be opened.
    OpenFailed(&'static str),
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unsupported => {
                f.write_str("this target has no CoreText to read hvgl outlines with")
            }
            Self::Substituted { resolved } => {
                write!(f, "CoreText resolved the name to {resolved:?}")
            }
            Self::BytesMismatch { detail } => write!(
                f,
                "the bytes do not match the face CoreText opens by that name ({detail})"
            ),
            Self::OpenFailed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Refusal {}

/// One face open in CoreText, checked against the bytes it stands for.
///
/// Holds no cache: each [`Face::instance`] call off the default copies the face
/// again, so a caller drawing repeatedly keeps the [`Instance`](crate::Instance)
/// it was given.
pub struct Face {
    /// The CoreText face, opened at `units_per_em` points so its outlines are
    /// in font units — the instance its PostScript name opens, which zero or
    /// empty coordinates draw.
    pub(crate) ct: Arc<CtFace>,
    /// The face's `head.unitsPerEm`.
    pub(crate) units_per_em: f64,
    /// The face's variation axes, in `fvar` order; empty for a face that does
    /// not vary.
    pub(crate) axes: Vec<Axis>,
    /// CoreText's own axis defaults for `ct`, read on the first instance
    /// copied: an axis a copy does not report is applied when it was asked
    /// at its default.
    pub(crate) coretext_defaults: OnceLock<Vec<(u32, f64)>>,
    /// What a test makes this face's copies read back as; per face, so tests
    /// need no thread-local.
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) forced_read_back: std::sync::Mutex<Option<crate::variation::ForcedReadBack>>,
}

impl core::fmt::Debug for Face {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Face")
            .field("units_per_em", &self.units_per_em)
            .field("axes", &self.axes)
            .finish_non_exhaustive()
    }
}

impl Face {
    /// `font`'s face opened in CoreText by `postscript_name`, the name the
    /// text tier resolved for it.
    ///
    /// The glyph ids of a run are indices into the face the shaper chose, so
    /// they may only be drawn from that face: the face CoreText hands back
    /// must carry exactly the PostScript name asked for. A substitute (a
    /// hidden, dot-prefixed face CoreText cannot resolve by name comes back as
    /// another font) is refused. So is a face whose bytes disagree with the
    /// face CoreText opened by that name (glyph count, `unitsPerEm`, `fvar`
    /// axis tags, or the glyph a sample of the bytes' `cmap` codepoints maps
    /// to): the name matched, the glyph ids may not.
    ///
    /// # Errors
    ///
    /// The [`Refusal`] that applies; [`Refusal::Unsupported`] for every call on
    /// a target without CoreText.
    pub fn open(font: &FontData, postscript_name: &str) -> Result<Self, Refusal> {
        if !cfg!(target_vendor = "apple") {
            return Err(Refusal::Unsupported);
        }
        let data = font.data.data();
        let directory =
            table_directory(data, font.index).ok_or(Refusal::OpenFailed("no table directory"))?;
        let units_per_em = head_units_per_em(data, directory)
            .filter(|units| *units > 0)
            .map(f64::from)
            .ok_or(Refusal::OpenFailed("no usable unitsPerEm"))?;
        let (ct, resolved) =
            CtFace::open(postscript_name, units_per_em).ok_or(Refusal::OpenFailed(UNAVAILABLE))?;
        if resolved != postscript_name {
            return Err(Refusal::Substituted { resolved });
        }
        let installed = FaceShape::of_installed(&ct);
        let disagreement = FaceShape::of_bytes(font)
            .disagreement(&installed)
            .or_else(|| cmap_disagreement(font, &ct));
        if let Some(detail) = disagreement {
            return Err(Refusal::BytesMismatch { detail });
        }
        Ok(Self {
            ct: Arc::new(ct),
            units_per_em,
            axes: variation_axes(data, directory),
            coretext_defaults: OnceLock::new(),
            #[cfg(all(test, target_os = "macos"))]
            forced_read_back: std::sync::Mutex::new(None),
        })
    }

    /// The face's `head.unitsPerEm`: the units its outlines are in.
    pub fn units_per_em(&self) -> f64 {
        self.units_per_em
    }

    /// The face's variation axes, in `fvar` order; empty for a face that does
    /// not vary.
    pub fn axes(&self) -> &[Axis] {
        &self.axes
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[cfg(target_os = "macos")]
    use std::sync::Arc;

    #[cfg(target_os = "macos")]
    use peniko::Blob;

    use super::*;
    #[cfg(target_os = "macos")]
    use crate::Outline;
    use crate::sfnt::tests::{font, head, sfnt};
    use crate::variation::user_value;

    #[test]
    fn only_an_hvgl_face_without_another_outline_table_is_hvgl_only() {
        let hvgl_only = font(sfnt(&[(*b"head", head(1000)), (HVGL_TAG, vec![0; 8])]));
        assert!(is_hvgl_only(&hvgl_only));
        for tag in OUTLINE_TAGS {
            let both = font(sfnt(&[
                (*b"head", head(1000)),
                (HVGL_TAG, vec![0; 8]),
                (tag, vec![0; 8]),
            ]));
            assert!(!is_hvgl_only(&both), "{tag:?}");
        }
        let plain = font(sfnt(&[(*b"head", head(1000)), (*b"glyf", vec![0; 8])]));
        assert!(!is_hvgl_only(&plain));
        assert!(!is_hvgl_only(&font(b"not a font".to_vec())));
    }

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn a_target_without_coretext_refuses_every_face_as_unsupported() {
        for bytes in [
            sfnt(&[(*b"head", head(1000)), (HVGL_TAG, vec![0; 8])]),
            b"not a font".to_vec(),
        ] {
            assert_eq!(
                Face::open(&font(bytes), "PingFangSC-Regular").err(),
                Some(Refusal::Unsupported)
            );
        }
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_blob_without_a_head_table_is_refused() {
        let broken = font(sfnt(&[(HVGL_TAG, vec![0; 8])]));
        assert_eq!(
            Face::open(&broken, "PingFangSC-Medium").err(),
            Some(Refusal::OpenFailed("no usable unitsPerEm"))
        );
        assert_eq!(
            Face::open(&font(b"not a font".to_vec()), "PingFangSC-Medium").err(),
            Some(Refusal::OpenFailed("no table directory"))
        );
    }

    /// An `fvar` table of `(tag, min, default, max)` axes.
    fn fvar(axes: &[(&[u8; 4], f64, f64, f64)]) -> Vec<u8> {
        let mut out = Vec::new();
        let count = u16::try_from(axes.len()).unwrap();
        for field in [1_u16, 0, 16, 2, count, 20, 0, 0] {
            out.extend(field.to_be_bytes());
        }
        for (tag, min, default, max) in axes {
            out.extend(*tag);
            for value in [min, default, max] {
                out.extend(((value * FIXED_ONE) as i32).to_be_bytes());
            }
            out.extend([0; 4]);
        }
        out
    }

    /// An `avar` table of one segment map of `(from, to)` pairs per axis.
    fn avar(maps: &[&[(f64, f64)]]) -> Vec<u8> {
        let mut out = Vec::new();
        let count = u16::try_from(maps.len()).unwrap();
        for field in [1_u16, 0, 0, count] {
            out.extend(field.to_be_bytes());
        }
        for map in maps {
            out.extend(u16::try_from(map.len()).unwrap().to_be_bytes());
            for (from, to) in *map {
                out.extend(((from * F2DOT14_ONE) as i16).to_be_bytes());
                out.extend(((to * F2DOT14_ONE) as i16).to_be_bytes());
            }
        }
        out
    }

    #[test]
    fn fvar_axes_and_their_avar_maps_are_read_from_the_face() {
        let tables = [
            (*b"head", head(1000)),
            (
                FVAR_TAG,
                fvar(&[
                    (b"WDTH", 1.0, 500.0, 1000.0),
                    (b"wght", 100.0, 500.0, 600.0),
                ]),
            ),
            (
                AVAR_TAG,
                avar(&[
                    &[(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)],
                    &[(-1.0, -1.0), (-0.5, -0.625), (0.0, 0.0), (1.0, 1.0)],
                ]),
            ),
        ];
        let data = sfnt(&tables);
        let axes = variation_axes(&data, table_directory(&data, 0).unwrap());
        assert_eq!(axes.len(), 2);
        assert_eq!(axes[1].tag, u32::from_be_bytes(*b"wght"));
        assert_eq!(
            (axes[1].min, axes[1].default, axes[1].max),
            (100.0, 500.0, 600.0)
        );
        assert_eq!(axes[1].avar[1], (-0.5, -0.625));
        assert_eq!(user_value(&axes[1], -0.625), 300.0);

        // An `avar` for the wrong number of axes is ignored, not misapplied.
        let short = sfnt(&[
            tables[0].clone(),
            tables[1].clone(),
            (AVAR_TAG, avar(&[&[(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)]])),
        ]);
        let axes = variation_axes(&short, table_directory(&short, 0).unwrap());
        assert!(axes.iter().all(|axis| axis.avar.is_empty()));

        // No `fvar`, or one that does not fit, reads as a face that does not
        // vary.
        let plain = sfnt(&[(*b"head", head(1000))]);
        assert!(variation_axes(&plain, table_directory(&plain, 0).unwrap()).is_empty());
        let mut truncated = fvar(&[(b"wght", 100.0, 500.0, 600.0)]);
        truncated.truncate(24);
        let broken = sfnt(&[(*b"head", head(1000)), (FVAR_TAG, truncated)]);
        assert!(variation_axes(&broken, table_directory(&broken, 0).unwrap()).is_empty());
    }

    /// The blob the macOS cases read: the variable `hvgl` face of the system
    /// PingFang collection that `PingFangSC-Medium` is (its bytes agree with
    /// the face CoreText opens by that name; else the first variable `hvgl`
    /// face), or `None`, saying so ([`skipped`]), when the collection is not
    /// installed or has no such face.
    #[cfg(target_os = "macos")]
    pub(crate) fn system_pingfang_sc() -> Option<FontData> {
        let font = pingfang_collection_face();
        if font.is_none() {
            skipped("PingFangUI.ttc is not installed");
        }
        font
    }

    /// Says that a case did not run; fails it instead where
    /// `FRUST_REQUIRE_SYSTEM_HAN` is `1`.
    #[cfg(target_os = "macos")]
    fn skipped(why: &str) {
        let required = std::env::var_os("FRUST_REQUIRE_SYSTEM_HAN").is_some_and(|set| set == "1");
        assert!(!required, "skipped: {why}, with FRUST_REQUIRE_SYSTEM_HAN=1");
        eprintln!("skipped: {why}");
    }

    #[cfg(target_os = "macos")]
    fn pingfang_collection_face() -> Option<FontData> {
        let data = [
            "/System/Library/PrivateFrameworks/FontServices.framework/Versions/A/Resources/Reserved/PingFangUI.ttc",
            "/System/Library/Fonts/PingFangUI.ttc",
        ]
        .iter()
        .find_map(|path| std::fs::read(path).ok())?;
        let count = read_u32(&data, 8)?;
        let blob = Blob::new(Arc::new(data));
        let variable: Vec<FontData> = (0..count)
            .filter_map(|index| {
                let font = FontData::new(blob.clone(), index);
                let data = font.data.data();
                let directory = table_directory(data, index)?;
                (is_hvgl_only(&font) && !variation_axes(data, directory).is_empty()).then_some(font)
            })
            .collect();
        let installed = CtFace::open("PingFangSC-Medium", 1000.0)
            .map(|(face, _)| FaceShape::of_installed(&face));
        variable
            .iter()
            .find(|font| {
                installed
                    .as_ref()
                    .is_some_and(|shape| FaceShape::of_bytes(font).disagreement(shape).is_none())
            })
            .or(variable.first())
            .cloned()
    }

    /// A copy of `font`'s blob with its `maxp.numGlyphs` lowered by one.
    #[cfg(target_os = "macos")]
    fn with_one_glyph_fewer(font: &FontData) -> FontData {
        let mut data = font.data.data().to_vec();
        let directory = table_directory(&data, font.index).expect("a directory");
        let at = table_start(&data, directory, MAXP_TAG).expect("a maxp") + MAXP_NUM_GLYPHS;
        let count = read_u16(&data, at).expect("numGlyphs");
        data[at..at + 2].copy_from_slice(&(count - 1).to_be_bytes());
        FontData::new(Blob::new(Arc::new(data)), font.index)
    }

    /// `name`'s glyph for U+4E2D, asked of CoreText's own character map.
    #[cfg(target_os = "macos")]
    fn zhong(face: &Face) -> u32 {
        u32::from(face.ct.glyphs_for(&['\u{4E2D}'])[0])
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pingfang_regular_opens_and_draws_its_zhong_within_the_em() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        assert!(is_hvgl_only(&font));
        let face = Face::open(&font, "PingFangSC-Regular").expect("the installed face");
        let glyph = zhong(&face);
        assert_ne!(glyph, 0, "the face maps U+4E2D");
        let instance = face.instance(&[]).expect("the default instance");
        assert!(instance.verified());
        let Outline::Path(path) = instance.outline(glyph) else {
            panic!("no outline for U+4E2D");
        };
        assert!(!path.elements().is_empty());
        let bounds = kurbo::Shape::bounding_box(&path);
        let upem = face.units_per_em();
        for edge in [bounds.x0, bounds.y0, bounds.x1, bounds.y1] {
            assert!((-upem..=2.0 * upem).contains(&edge), "{bounds:?} at {upem}");
        }
        assert!(bounds.width() > 0.0 && bounds.height() > 0.0, "{bounds:?}");
        assert!(matches!(instance.outline(u32::MAX), Outline::Missing));
    }

    /// PingFang's bytes under another face's name: CoreText opens exactly that
    /// face, and its glyph ids are not the bytes'.
    #[cfg(target_os = "macos")]
    #[test]
    fn pingfang_bytes_under_the_name_helvetica_are_refused_as_a_mismatch() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        let refusal = Face::open(&font, "Helvetica").expect_err("another face");
        assert!(
            matches!(refusal, Refusal::BytesMismatch { .. }),
            "{refusal}"
        );
    }

    /// A face whose bytes disagree with the CoreText face its name opens is
    /// refused. The unpatched bytes open.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_face_whose_bytes_disagree_with_coretext_is_refused() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        Face::open(&font, "PingFangSC-Medium").expect("the installed bytes agree");
        let refusal = Face::open(&with_one_glyph_fewer(&font), "PingFangSC-Medium")
            .expect_err("one glyph fewer");
        let Refusal::BytesMismatch { detail } = refusal else {
            panic!("{refusal}");
        };
        assert!(detail.starts_with("glyph count "), "{detail}");
    }

    /// A name CoreText substitutes another face for is refused, never drawn
    /// from the substitute.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_face_coretext_resolves_differently_is_refused() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        let name = ".FrustNoSuchHiddenFace-Regular";
        let refusal = Face::open(&font, name).expect_err("a substitute");
        assert!(
            matches!(&refusal, Refusal::Substituted { resolved } if resolved != name),
            "{refusal}"
        );
    }

    /// A `maxp` table (version 0.5) of `num_glyphs`.
    fn maxp(num_glyphs: u16) -> Vec<u8> {
        let mut maxp = vec![0x00, 0x00, 0x50, 0x00];
        maxp.extend(num_glyphs.to_be_bytes());
        maxp
    }

    #[test]
    fn a_face_shape_is_read_from_maxp_head_and_fvar() {
        let tables = [
            (*b"head", head(2048)),
            (
                FVAR_TAG,
                fvar(&[(b"wght", 100.0, 400.0, 900.0), (b"HGHT", 0.0, 0.0, 1.0)]),
            ),
            (HVGL_TAG, vec![0; 8]),
            (MAXP_TAG, maxp(300)),
        ];
        let shape = FaceShape::of_bytes(&font(sfnt(&tables)));
        assert_eq!(
            shape,
            FaceShape {
                glyph_count: Some(300),
                units_per_em: Some(2048),
                axis_tags: vec![u32::from_be_bytes(*b"wght"), u32::from_be_bytes(*b"HGHT")],
            }
        );
        // The `fvar` CoreText copies out on its own reads the same tags.
        let fvar_table = &tables[1].1;
        assert_eq!(
            axis_tags(fvar_axes_at(fvar_table, 0)),
            shape.axis_tags,
            "a standalone fvar parses like the face's"
        );
        let bare = FaceShape::of_bytes(&font(sfnt(&[
            (*b"head", head(1000)),
            (HVGL_TAG, vec![0; 8]),
        ])));
        assert_eq!(bare.glyph_count, None, "no maxp, no glyph count");
        assert!(bare.axis_tags.is_empty());
        assert_eq!(
            FaceShape::of_bytes(&font(b"not a font".to_vec())).units_per_em,
            None
        );
    }

    #[test]
    fn faces_agree_only_on_every_field() {
        let bytes = FaceShape {
            glyph_count: Some(300),
            units_per_em: Some(1000),
            axis_tags: vec![u32::from_be_bytes(*b"wght")],
        };
        assert_eq!(bytes.disagreement(&bytes.clone()), None);
        let fewer = FaceShape {
            glyph_count: Some(299),
            ..bytes.clone()
        };
        assert!(
            bytes
                .disagreement(&fewer)
                .is_some_and(|why| why.contains("glyph count 300") && why.contains("299")),
            "{:?}",
            bytes.disagreement(&fewer)
        );
        let unknown = FaceShape {
            glyph_count: None,
            ..bytes.clone()
        };
        assert!(
            unknown.disagreement(&bytes).is_some(),
            "a missing maxp never agrees"
        );
        let units = FaceShape {
            units_per_em: Some(2048),
            ..bytes.clone()
        };
        assert!(
            bytes
                .disagreement(&units)
                .is_some_and(|why| why.contains("unitsPerEm"))
        );
        let reordered = FaceShape {
            axis_tags: vec![u32::from_be_bytes(*b"wdth"), u32::from_be_bytes(*b"wght")],
            ..bytes.clone()
        };
        assert_eq!(
            bytes.disagreement(&reordered).as_deref(),
            Some("fvar axis count 1 in the bytes, 2 in CoreText's face")
        );
        let other = FaceShape {
            axis_tags: vec![u32::from_be_bytes(*b"wdth")],
            ..bytes.clone()
        };
        assert!(
            bytes
                .disagreement(&other)
                .is_some_and(|why| why.contains("[wght]") && why.contains("[wdth]"))
        );
        let flat = FaceShape {
            axis_tags: Vec::new(),
            ..bytes.clone()
        };
        assert!(bytes.disagreement(&flat).is_some(), "axis counts differ");
        // An unprintable tag is escaped, not written raw.
        assert_eq!(tag_list(&[0x0a00_6869]), "\\n\\x00hi");
    }

    #[test]
    fn a_mismatch_of_many_axes_is_cut_to_eight_tags_or_two_counts() {
        let shape = |tags: &[&[u8; 4]]| FaceShape {
            glyph_count: Some(1),
            units_per_em: Some(1000),
            axis_tags: tags.iter().map(|tag| u32::from_be_bytes(**tag)).collect(),
        };
        let ten = [
            b"ax00", b"ax01", b"ax02", b"ax03", b"ax04", b"ax05", b"ax06", b"ax07", b"ax08",
            b"ax09",
        ];
        let mut swapped = ten;
        swapped.swap(0, 1);
        assert_eq!(
            shape(&ten).disagreement(&shape(&swapped)).as_deref(),
            Some(
                "fvar axes [ax00 ax01 ax02 ax03 ax04 ax05 ax06 ax07 and 2 more] in the bytes, \
                 [ax01 ax00 ax02 ax03 ax04 ax05 ax06 ax07 and 2 more] in CoreText's face"
            )
        );
        assert_eq!(
            shape(&ten).disagreement(&shape(&ten[..9])).as_deref(),
            Some("fvar axis count 10 in the bytes, 9 in CoreText's face")
        );
        // Eight are all named.
        let tags = shape(&ten[..8]).axis_tags;
        assert_eq!(capped_tag_list(&tags), tag_list(&tags));
    }

    /// A `cmap` table of `(platform, encoding, subtable)` records.
    fn cmap(subtables: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let count = u16::try_from(subtables.len()).unwrap();
        let mut out = vec![0, 0];
        out.extend(count.to_be_bytes());
        let mut offset = 4 + 8 * subtables.len();
        for (platform, encoding, subtable) in subtables {
            out.extend(platform.to_be_bytes());
            out.extend(encoding.to_be_bytes());
            out.extend(u32::try_from(offset).unwrap().to_be_bytes());
            offset += subtable.len();
        }
        for (.., subtable) in subtables {
            out.extend(subtable);
        }
        out
    }

    /// A format 12 subtable of `(first, last, first glyph)` groups.
    fn cmap12(groups: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut out = vec![0, 12, 0, 0];
        out.extend(u32::try_from(16 + 12 * groups.len()).unwrap().to_be_bytes());
        out.extend([0; 4]);
        out.extend(u32::try_from(groups.len()).unwrap().to_be_bytes());
        for (first, last, glyph) in groups {
            for field in [first, last, glyph] {
                out.extend(field.to_be_bytes());
            }
        }
        out
    }

    /// One format 4 segment: first and last codepoint, delta, and the
    /// `glyphIdArray` entries (none for a delta-only segment).
    type Segment = (u16, u16, u16, Vec<u16>);

    /// A format 4 subtable of `(first, last, delta, glyphs)` segments, the
    /// terminating `0xFFFF` segment appended; a segment with `glyphs` maps
    /// through the `glyphIdArray`.
    fn cmap4(segments: &[Segment]) -> Vec<u8> {
        let count = segments.len() + 1;
        let x2 = u16::try_from(count * 2).unwrap();
        let mut out = vec![0, 4, 0, 0, 0, 0];
        out.extend(x2.to_be_bytes());
        out.extend([0; 6]);
        let field = |pick: &dyn Fn(&Segment) -> u16, last: u16| {
            segments
                .iter()
                .map(pick)
                .chain([last])
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<u8>>()
        };
        out.extend(field(&|segment| segment.1, 0xFFFF));
        out.extend([0; 2]);
        out.extend(field(&|segment| segment.0, 0xFFFF));
        out.extend(field(&|segment| segment.2, 1));
        // Each indexed segment's entries follow every earlier segment's.
        let mut array: Vec<u16> = Vec::new();
        let mut offsets: Vec<u16> = Vec::new();
        for (index, (.., glyphs)) in segments.iter().enumerate() {
            if glyphs.is_empty() {
                offsets.push(0);
            } else {
                let to_array = (count - index) * 2 + array.len() * 2;
                offsets.push(u16::try_from(to_array).unwrap());
                array.extend(glyphs);
            }
        }
        offsets.push(0);
        out.extend(offsets.iter().flat_map(|offset| offset.to_be_bytes()));
        out.extend(array.iter().flat_map(|glyph| glyph.to_be_bytes()));
        out
    }

    fn sample_of(tables: &[([u8; 4], Vec<u8>)], count: usize) -> Vec<(char, u16)> {
        let data = sfnt(tables);
        cmap_sample(&data, table_directory(&data, 0).unwrap(), count)
    }

    #[test]
    fn a_cmap_sample_reads_format_12_ahead_of_format_4() {
        let groups = cmap12(&[
            (0x41, 0x43, 10),
            (0x4E2D, 0x4E2D, 289),
            (0x20000, 0x20002, 500),
        ]);
        let bmp = cmap4(&[(0x41, 0x43, 100, Vec::new())]);
        let both = [(CMAP_TAG, cmap(&[(3, 1, bmp.clone()), (3, 10, groups)]))];
        assert_eq!(
            sample_of(&both, 16),
            vec![('B', 11), ('中', 289), ('\u{20001}', 501)],
            "one pick per range at most, each its middle codepoint"
        );
        // Format 4 alone: a delta segment, an indexed one (whose zero entry
        // is no glyph), and the terminating segment never picked.
        let indexed = cmap4(&[
            (0x41, 0x43, 100, Vec::new()),
            (0x61, 0x63, 5, vec![7, 0, 9]),
            (0x30, 0x30, 0xFFF0, Vec::new()),
        ]);
        let data = sfnt(&[(CMAP_TAG, cmap(&[(3, 1, indexed.clone())]))]);
        let table = table_start(&data, table_directory(&data, 0).unwrap(), CMAP_TAG).unwrap();
        let subtable = UnicodeCmap::find(&data, table).unwrap();
        assert_eq!((subtable.format, subtable.ranges), (4, 4));
        let glyphs: Vec<Option<u16>> = (0x61..=0x63)
            .map(|codepoint| subtable.range(&data, 1)?.glyph(&data, codepoint))
            .collect();
        assert_eq!(glyphs, vec![Some(12), Some(0), Some(14)]);
        assert_eq!(
            subtable.range(&data, 2).unwrap().glyph(&data, 0x30),
            Some(0x30_u16.wrapping_add(0xFFF0)),
            "a delta wraps modulo 65536"
        );
        assert_eq!(subtable.range(&data, 3), None, "the terminating segment");
        assert_eq!(
            sample_of(&[(CMAP_TAG, cmap(&[(3, 1, indexed)]))], 16),
            vec![('B', 166), ('0', 32)],
            "an unmapped middle codepoint is left out"
        );
        // A symbol subtable alone, or no cmap at all, samples nothing.
        assert!(sample_of(&[(CMAP_TAG, cmap(&[(3, 0, bmp)]))], 16).is_empty());
        assert!(sample_of(&[(*b"head", head(1000))], 16).is_empty());
    }

    #[test]
    fn a_cmap_sample_spreads_its_picks_over_the_ranges() {
        let groups: Vec<(u32, u32, u32)> = (0..64)
            .map(|index| (index * 4, index * 4, index + 1))
            .collect();
        let sample = sample_of(&[(CMAP_TAG, cmap(&[(3, 10, cmap12(&groups))]))], 4);
        assert_eq!(
            sample
                .iter()
                .map(|(character, _)| u32::from(*character))
                .collect::<Vec<_>>(),
            vec![32, 96, 160, 224],
            "the middle of each quarter"
        );
    }

    /// `font`'s blob with every format 12 group of its Unicode `cmap` mapped
    /// one glyph further on (wrapping inside the face): the glyph count, units
    /// and axes still agree with the installed face; the character map does
    /// not.
    #[cfg(target_os = "macos")]
    fn with_shifted_cmap(font: &FontData) -> FontData {
        let mut data = font.data.data().to_vec();
        let directory = table_directory(&data, font.index).expect("a directory");
        let glyphs = u32::try_from(maxp_num_glyphs(&data, directory).expect("a maxp")).unwrap();
        let table = table_start(&data, directory, CMAP_TAG).expect("a cmap");
        let cmap = UnicodeCmap::find(&data, table).expect("a Unicode cmap");
        assert_eq!(cmap.format, 12);
        for group in 0..cmap.ranges {
            let at = cmap.at + 16 + 12 * group + 8;
            let shifted = (read_u32(&data, at).unwrap() + 1) % glyphs;
            data[at..at + 4].copy_from_slice(&shifted.to_be_bytes());
        }
        FontData::new(Blob::new(Arc::new(data)), font.index)
    }

    /// The installed bytes agree with CoreText's character map on every
    /// sampled codepoint; bytes whose `cmap` maps elsewhere are refused as a
    /// bytes mismatch naming the first differing codepoint.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_face_whose_cmap_disagrees_with_coretext_is_refused() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        let (installed, _) = CtFace::open("PingFangSC-Medium", 1000.0).expect("installed");
        let data = font.data.data();
        let sample = cmap_sample(
            data,
            table_directory(data, font.index).unwrap(),
            CMAP_SAMPLES,
        );
        assert_eq!(sample.len(), CMAP_SAMPLES);
        assert_eq!(cmap_disagreement(&font, &installed), None);
        let shifted = with_shifted_cmap(&font);
        assert_eq!(
            FaceShape::of_bytes(&shifted).disagreement(&FaceShape::of_installed(&installed)),
            None,
            "only the character map differs"
        );
        let why = cmap_disagreement(&shifted, &installed).expect("refused");
        let first = u32::from(sample[0].0);
        assert!(
            why.starts_with(&format!("U+{first:04X} is glyph ")),
            "{why}"
        );
        assert!(matches!(
            Face::open(&shifted, "PingFangSC-Medium"),
            Err(Refusal::BytesMismatch { detail }) if detail == why
        ));
    }
}
