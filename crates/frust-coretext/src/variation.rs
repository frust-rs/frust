//! What is drawn from an open [`Face`]: the variation instance CoreText copies
//! of it ([`Face::instance`]), checked by reading it back, and a glyph's
//! outline from that instance ([`Instance::outline`]). Also [`VariationKey`],
//! which a caller keys its own caches on.

use std::sync::Arc;

use kurbo::{BezPath, PathEl};

use crate::face::{Axis, Face, tag_list};
use crate::ffi::CtFace;
use crate::{F2DOT14_ONE, FIXED_ONE};

/// Which variation instance of a face an outline belongs to, derived from a
/// run's normalized coordinates.
///
/// Up to three coordinates — every face this module exists for: PingFang has
/// `WDTH`, `wght` and `HGHT` — are packed exactly, with their count, so two
/// distinct instances never share a key. A face with more axes keys on a
/// 64-bit hash of its coordinates, tagged by the top bit so it cannot collide
/// with a packed key. Coordinates that are all zero are [`Self::DEFAULT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct VariationKey(u64);

impl VariationKey {
    /// Zero or no coordinates: the instance the face's PostScript name opens,
    /// which need not be the `fvar` default (`PingFangSC-Light` draws Light).
    pub const DEFAULT: Self = Self(0);

    /// The coordinates packed exactly when there are at most this many.
    const PACKED_AXES: usize = 3;

    /// The key for `coords`, normalized F2Dot14 values in `fvar` axis order.
    pub fn of(coords: &[i16]) -> Self {
        let coords = match coords.iter().rposition(|coord| *coord != 0) {
            Some(last) => &coords[..=last],
            None => return Self::DEFAULT,
        };
        if coords.len() <= Self::PACKED_AXES {
            let packed = coords.iter().fold(0_u64, |packed, coord| {
                (packed << 16) | u64::from(coord.cast_unsigned())
            });
            // The count (1..=3) sits above the 48 coordinate bits, so the key
            // is never zero and never has the hash tag bit.
            return Self(((coords.len() as u64) << 48) | packed);
        }
        // FNV-1a over the coordinates' bytes.
        let hash = coords
            .iter()
            .flat_map(|coord| coord.to_be_bytes())
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            });
        Self(hash | (1 << 63))
    }
}

/// One glyph's outline, as [`Instance::outline`] answers it.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    /// Its outline, in font units with y up, beginning with a move.
    Path(BezPath),
    /// A glyph with no ink — a space. Nothing to draw, nothing missing.
    Empty,
    /// An inked glyph CoreText returned no outline for, or a glyph id outside
    /// the face.
    Missing,
}

/// A variation instance CoreText made no copy of, or whose copy reports an axis
/// at another value than asked. Drawing from it would draw another instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contradicted {
    /// The instance asked for, as `tag=value` pairs with the tags escaped.
    pub instance: String,
    /// What went wrong, with any tag escaped.
    pub why: String,
}

impl core::fmt::Display for Contradicted {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "instance [{}] refused: {}", self.instance, self.why)
    }
}

impl std::error::Error for Contradicted {}

/// An instance whose copy contradicts no value asked for but does not report an
/// axis asked off its default, so whether it carries that value is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unverified {
    /// The instance asked for, as `tag=value` pairs with the tags escaped.
    pub instance: String,
    /// The escaped tags of the axes the copy does not report.
    pub unreported: String,
}

/// One variation instance of a [`Face`] (the default included): owned, so it
/// outlives the borrow of its face, and `Send + Sync`.
pub struct Instance {
    /// The CoreText face the outlines are read from.
    ct: Arc<CtFace>,
    /// Set when the copy could not be confirmed.
    unverified: Option<Unverified>,
}

impl core::fmt::Debug for Instance {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Instance")
            .field("unverified", &self.unverified)
            .finish_non_exhaustive()
    }
}

impl Instance {
    /// Whether every axis asked for was read back from CoreText's copy. An
    /// unverified one is drawn as copied. Zero or empty coordinates copy
    /// nothing and report verified: that instance is the one the face's
    /// PostScript name opens.
    pub fn verified(&self) -> bool {
        self.unverified.is_none()
    }

    /// What could not be confirmed, when [`Self::verified`] is `false`; `None`
    /// for zero or empty coordinates, the instance the PostScript name opens.
    pub fn unverified(&self) -> Option<&Unverified> {
        self.unverified.as_ref()
    }

    /// `glyph_id`'s outline at this instance, asked of CoreText on every call.
    pub fn outline(&self, glyph_id: u32) -> Outline {
        fetch(&self.ct, glyph_id)
    }
}

impl Face {
    /// The instance `coords` names (normalized F2Dot14 values in `fvar` axis
    /// order, after `avar`). For zero or empty coordinates, the face as opened,
    /// reported verified: the instance its PostScript name opens, which need
    /// not be the `fvar` default (`PingFangSC-Light` draws Light). Else a new
    /// copy at the user values the coordinates map to.
    ///
    /// A copy is checked against the instance CoreText reads back from it.
    ///
    /// # Errors
    ///
    /// [`Contradicted`] when CoreText makes no copy, or its copy reports an
    /// axis at another value than asked.
    pub fn instance(&self, coords: &[i16]) -> Result<Instance, Contradicted> {
        if VariationKey::of(coords) == VariationKey::DEFAULT {
            return Ok(Instance {
                ct: Arc::clone(&self.ct),
                unverified: None,
            });
        }
        let values = user_values(&self.axes, coords);
        let refused = |why: String| Contradicted {
            instance: instance_list(&values),
            why,
        };
        let Some(varied) = self.ct.varied(&values, self.units_per_em) else {
            return Err(refused("CoreText made no copy".to_owned()));
        };
        let defaults = self
            .coretext_defaults
            .get_or_init(|| self.ct.axis_defaults());
        let reported = reported_variation(&varied);
        #[cfg(all(test, target_os = "macos"))]
        let reported = self.forced(reported);
        let unverified = match read_back(&self.axes, &values, defaults, &reported) {
            ReadBack::Applied => None,
            ReadBack::Unverified(unreported) => {
                let tags: Vec<u32> = unreported.iter().map(|(tag, _)| *tag).collect();
                Some(Unverified {
                    instance: instance_list(&values),
                    unreported: tag_list(&tags),
                })
            }
            ReadBack::Contradicted(axis) => return Err(refused(axis.to_string())),
        };
        Ok(Instance {
            ct: Arc::new(varied),
            unverified,
        })
    }
}

/// The axes CoreText reports for `varied` (`CTFontCopyVariation`), as `(axis
/// tag, user value)`. CoreText may leave out an axis it holds at its default.
fn reported_variation(varied: &CtFace) -> Vec<(u32, f64)> {
    varied.variation_values()
}

/// A read-back a test forces on one face's copies.
#[cfg(all(test, target_os = "macos"))]
#[derive(Debug, Clone, Copy)]
pub(crate) enum ForcedReadBack {
    /// Every value reported, with this added.
    Skewed(f64),
    /// No axis reported.
    Dropped,
}

#[cfg(all(test, target_os = "macos"))]
impl Face {
    /// Forces (or stops forcing) what this face's copies read back as.
    fn force_read_back(&self, forced: Option<ForcedReadBack>) {
        *self.forced_read_back.lock().expect("unpoisoned") = forced;
    }

    /// `reported`, as this face's forced read-back would have it.
    fn forced(&self, reported: Vec<(u32, f64)>) -> Vec<(u32, f64)> {
        match *self.forced_read_back.lock().expect("unpoisoned") {
            None => reported,
            Some(ForcedReadBack::Dropped) => Vec::new(),
            Some(ForcedReadBack::Skewed(skew)) => reported
                .into_iter()
                .map(|(tag, value)| (tag, value + skew))
                .collect(),
        }
    }
}

/// How CoreText's copy carries one axis asked for, read back from it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum AxisReadBack {
    /// Reported within the axis's precision of the value asked for, or not
    /// reported and asked at its default.
    Applied,
    /// Reported at the value held, outside the axis's precision of the one
    /// asked for — CoreText clamping an out-of-range request included.
    Contradicted(f64),
    /// Not reported, and asked off its default: the copy may carry it or not.
    Unreported,
}

/// How the copy carries `asked` on `axis`: `reported` is the value CoreText
/// reports for the axis, if any, and `default` the axis's default — both
/// compared with `asked` within the axis's precision ([`axis_precision`]).
fn classify_axis(axis: &Axis, asked: f64, reported: Option<f64>, default: f64) -> AxisReadBack {
    let within = |value: f64| (value - asked).abs() <= axis_precision(axis, asked) + f64::EPSILON;
    match reported {
        Some(value) if within(value) => AxisReadBack::Applied,
        Some(value) => AxisReadBack::Contradicted(value),
        None if within(default) => AxisReadBack::Applied,
        None => AxisReadBack::Unreported,
    }
}

/// One axis CoreText's copy reports at another value than asked.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ContradictedAxis {
    /// The axis tag.
    tag: u32,
    /// The user value asked for.
    asked: f64,
    /// The user value CoreText reports.
    reported: f64,
}

impl core::fmt::Display for ContradictedAxis {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{} read back as {}, asked {}",
            tag_list(&[self.tag]),
            self.reported,
            self.asked
        )
    }
}

/// What the read-back of a copy says of the whole instance asked for.
#[derive(Debug, Clone, PartialEq)]
enum ReadBack {
    /// Every axis applied ([`AxisReadBack::Applied`]).
    Applied,
    /// No axis contradicted, but these (`(axis tag, user value asked)`) are
    /// unreported ([`AxisReadBack::Unreported`]).
    Unverified(Vec<(u32, f64)>),
    /// The first axis CoreText reports at another value than asked.
    Contradicted(ContradictedAxis),
}

/// How the copy whose read-back is `reported` carries `asked` (`(axis tag,
/// user value)`, every axis of `axes`). An axis's default is CoreText's own
/// (`defaults`, read from the face the copy was made from) when it lists the
/// axis, else the bytes' `fvar` default. Only what CoreText reports is
/// compared with the value asked: an axis it leaves out is never filled in.
fn read_back(
    axes: &[Axis],
    asked: &[(u32, f64)],
    defaults: &[(u32, f64)],
    reported: &[(u32, f64)],
) -> ReadBack {
    let value_of = |list: &[(u32, f64)], tag: u32| {
        list.iter()
            .find(|(listed, _)| *listed == tag)
            .map(|(_, value)| *value)
    };
    let mut unreported = Vec::new();
    for ((tag, asked), axis) in asked.iter().zip(axes) {
        let default = value_of(defaults, *tag).unwrap_or(axis.default);
        match classify_axis(axis, *asked, value_of(reported, *tag), default) {
            AxisReadBack::Applied => {}
            AxisReadBack::Contradicted(reported) => {
                return ReadBack::Contradicted(ContradictedAxis {
                    tag: *tag,
                    asked: *asked,
                    reported,
                });
            }
            AxisReadBack::Unreported => unreported.push((*tag, *asked)),
        }
    }
    if unreported.is_empty() {
        ReadBack::Applied
    } else {
        ReadBack::Unverified(unreported)
    }
}

/// The finest user-value distinction `axis` makes at `value`: one F2Dot14
/// step of the normalized range on that side of the default (the resolution
/// of a run's coordinates), and no finer than one 16.16 `Fixed` unit (the
/// resolution of `fvar` itself).
fn axis_precision(axis: &Axis, value: f64) -> f64 {
    let side = if value < axis.default {
        axis.default - axis.min
    } else {
        axis.max - axis.default
    };
    (side.abs() / F2DOT14_ONE).max(1.0 / FIXED_ONE)
}

/// `values` as `tag=value` pairs, for a log line.
fn instance_list(values: &[(u32, f64)]) -> String {
    values
        .iter()
        .map(|(tag, value)| format!("{}={value}", tag_list(&[*tag])))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every axis of `coords`'s instance as `(axis tag, user value)`: each
/// coordinate mapped back through its axis's `avar`, then denormalized
/// against the axis's range. An axis `coords` stops short of sits at its
/// default, so the instance is absolute rather than relative to the face's
/// own named instance.
fn user_values(axes: &[Axis], coords: &[i16]) -> Vec<(u32, f64)> {
    axes.iter()
        .enumerate()
        .map(|(index, axis)| {
            let coord = coords.get(index).copied().unwrap_or(0);
            (axis.tag, user_value(axis, f64::from(coord) / F2DOT14_ONE))
        })
        .collect()
}

/// The user value an `avar`-mapped normalized coordinate stands for on `axis`.
pub(super) fn user_value(axis: &Axis, normalized: f64) -> f64 {
    let normalized = unmap_avar(&axis.avar, normalized.clamp(-1.0, 1.0));
    if normalized < 0.0 {
        axis.default + normalized * (axis.default - axis.min)
    } else {
        axis.default + normalized * (axis.max - axis.default)
    }
}

/// The pre-`avar` coordinate `mapped` came from, through the inverse of the
/// segment map `map` (`(from, to)` pairs, ascending in both): linear between
/// the two pairs whose `to` values bracket it. A map with fewer than two
/// pairs is the identity, as the `avar` spec treats it. Where several `from`
/// values share a `to` (a flat segment), the first is answered.
fn unmap_avar(map: &[(f64, f64)], mapped: f64) -> f64 {
    if map.len() < 2 {
        return mapped;
    }
    for pair in map.windows(2) {
        let [(from0, to0), (from1, to1)] = [pair[0], pair[1]];
        if mapped >= to0 && mapped <= to1 {
            if to1 - to0 <= f64::EPSILON {
                return from0;
            }
            return from0 + (mapped - to0) * (from1 - from0) / (to1 - to0);
        }
    }
    mapped
}

/// What CoreText supplies for `glyph_id` of `face`.
fn fetch(face: &CtFace, glyph_id: u32) -> Outline {
    if !face.contains(glyph_id) {
        return Outline::Missing;
    }
    match face.path(glyph_id) {
        Some(elements) => checked_path(elements),
        // CoreText answers no path both for a glyph with no outline (a space)
        // and for one it cannot draw; the glyph's bounding box tells them
        // apart.
        None if face.has_ink(glyph_id) => Outline::Missing,
        None => Outline::Empty,
    }
}

/// A CoreText path, from the path elements it applied: missing when it does
/// not begin with a move (which `kurbo` requires of a path), empty when it
/// applied none.
fn checked_path(mut elements: Vec<PathEl>) -> Outline {
    match elements.first() {
        None => Outline::Empty,
        Some(PathEl::MoveTo(_)) => {
            elements.shrink_to_fit();
            Outline::Path(BezPath::from_vec(elements))
        }
        Some(_) => Outline::Missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::face::tests::system_pingfang_sc;
    #[cfg(target_os = "macos")]
    use crate::face::variation_axes;
    #[cfg(target_os = "macos")]
    use crate::sfnt::table_directory;

    #[test]
    fn a_face_and_its_instances_can_cross_threads() {
        fn send_and_sync<T: Send + Sync>() {}
        send_and_sync::<Face>();
        send_and_sync::<Instance>();
    }

    #[test]
    fn variation_keys_separate_every_instance_and_fold_the_default() {
        assert_eq!(VariationKey::of(&[]), VariationKey::DEFAULT);
        assert_eq!(VariationKey::of(&[0, 0, 0]), VariationKey::DEFAULT);
        // Trailing zeros are default axes: the same instance.
        assert_eq!(VariationKey::of(&[0, 100]), VariationKey::of(&[0, 100, 0]));
        let keys = [
            VariationKey::of(&[100]),
            VariationKey::of(&[0, 100]),
            VariationKey::of(&[0, 0, 100]),
            VariationKey::of(&[-100]),
            VariationKey::of(&[0, -9830, 0]),
            VariationKey::of(&[0, 16384, 0]),
            VariationKey::of(&[1, 2, 3, 4]),
            VariationKey::of(&[1, 2, 3, 5]),
        ];
        for (index, key) in keys.iter().enumerate() {
            assert_ne!(*key, VariationKey::DEFAULT, "{index}");
            for other in &keys[index + 1..] {
                assert_ne!(key, other);
            }
        }
        // Packed keys never carry the hashed keys' tag bit.
        assert_eq!(VariationKey::of(&[-1, -1, -1]).0 >> 63, 0);
        assert_eq!(VariationKey::of(&[1, 2, 3, 4]).0 >> 63, 1);
    }

    #[test]
    fn a_coretext_path_must_begin_with_a_move() {
        assert!(matches!(checked_path(Vec::new()), Outline::Empty));
        assert!(matches!(
            checked_path(vec![PathEl::LineTo((1.0, 1.0).into())]),
            Outline::Missing
        ));
        assert!(matches!(
            checked_path(vec![
                PathEl::MoveTo((0.0, 0.0).into()),
                PathEl::LineTo((1.0, 1.0).into()),
                PathEl::ClosePath,
            ]),
            Outline::Path(_)
        ));
    }

    fn axis(tag: &[u8; 4], min: f64, default: f64, max: f64) -> Axis {
        Axis {
            tag: u32::from_be_bytes(*tag),
            min,
            default,
            max,
            avar: Vec::new(),
        }
    }

    #[test]
    fn a_normalized_coordinate_denormalizes_against_its_axis_range() {
        let wght = axis(b"wght", 100.0, 500.0, 600.0);
        assert_eq!(user_value(&wght, 0.0), 500.0);
        assert_eq!(user_value(&wght, -1.0), 100.0);
        assert_eq!(user_value(&wght, -0.5), 300.0);
        assert_eq!(user_value(&wght, 1.0), 600.0);
        assert_eq!(user_value(&wght, 2.0), 600.0, "clamped to the axis");
        let values = user_values(&[axis(b"WDTH", 1.0, 500.0, 1000.0), wght], &[0]);
        assert_eq!(
            values,
            vec![
                (u32::from_be_bytes(*b"WDTH"), 500.0),
                (u32::from_be_bytes(*b"wght"), 500.0)
            ],
            "an axis past the coordinates sits at its default"
        );
    }

    #[test]
    fn an_avar_mapped_coordinate_is_mapped_back_before_denormalizing() {
        // PingFang SC's `wght` map (macOS 27): the light half is bent, and
        // the heavy half maps 0..1 onto 0..0.2 with a jump to 1.0 at the end.
        let map = [
            (-1.0, -1.0),
            (-0.5, -0.6),
            (0.0, 0.0),
            (1.0, 0.2),
            (1.0, 1.0),
        ];
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(close(unmap_avar(&map, -0.6), -0.5));
        assert!(close(unmap_avar(&map, -0.8), -0.75));
        assert!(close(unmap_avar(&map, 0.1), 0.5));
        assert!(close(unmap_avar(&map, 0.2), 1.0));
        assert!(close(unmap_avar(&map, 0.6), 1.0), "the flat top is the max");
        assert!(close(unmap_avar(&map, 1.0), 1.0));
        assert!(close(unmap_avar(&[], 0.3), 0.3), "no map is the identity");
        let mut wght = axis(b"wght", 100.0, 500.0, 600.0);
        wght.avar = map.to_vec();
        assert!(close(user_value(&wght, -0.6), 300.0));
        assert!(close(user_value(&wght, 0.2), 600.0));
    }

    /// PingFang SC's `wght` axis index, and coordinates holding `normalized`
    /// on it.
    #[cfg(target_os = "macos")]
    fn at_weight(face: &Face, normalized: i16) -> Vec<i16> {
        let wght = face
            .axes()
            .iter()
            .position(|axis| axis.tag == u32::from_be_bytes(*b"wght"))
            .expect("PingFang SC varies its weight");
        let mut coords = vec![0_i16; wght + 1];
        coords[wght] = normalized;
        coords
    }

    /// The installed `PingFangSC-Medium`, or `None` when the collection is not
    /// installed.
    #[cfg(target_os = "macos")]
    fn pingfang_medium() -> Option<Face> {
        let font = system_pingfang_sc()?;
        Some(Face::open(&font, "PingFangSC-Medium").expect("the installed face"))
    }

    /// The light and semibold instances of PingFang SC's `中` have different
    /// outline bounds: the coordinates reach CoreText.
    #[cfg(target_os = "macos")]
    #[test]
    fn pingfang_outlines_follow_the_requested_weight() {
        let Some(face) = pingfang_medium() else {
            return;
        };
        // Glyph 289 is `中` in this face (CoreText's own character map); any
        // inked glyph shows the same.
        let glyph = 289;
        let bounds_at = |normalized: i16| {
            let instance = face
                .instance(&at_weight(&face, normalized))
                .expect("an instance");
            assert!(instance.verified(), "{:?}", instance.unverified());
            match instance.outline(glyph) {
                Outline::Path(path) => kurbo::Shape::bounding_box(&path),
                other => panic!("no outline at {normalized}: {other:?}"),
            }
        };
        let light = bounds_at(-16384);
        let heavy = bounds_at(16384);
        let default = bounds_at(0);
        assert_ne!(light, heavy);
        assert_ne!(light, default);
        assert!(heavy.width() > light.width(), "{light:?} vs {heavy:?}");
    }

    #[test]
    fn an_instance_is_applied_only_within_each_axis_precision() {
        let axes = [
            axis(b"wght", 100.0, 500.0, 600.0),
            axis(b"WDTH", 1.0, 500.0, 1000.0),
        ];
        let [wght, wdth] = [axes[0].tag, axes[1].tag];
        let asked = [(wght, 300.0), (wdth, 500.0)];
        let defaults = [(wght, 500.0), (wdth, 500.0)];
        assert_eq!(
            read_back(&axes, &asked, &defaults, &asked),
            ReadBack::Applied
        );
        // One F2Dot14 step below the default is 400 / 16384 user units.
        let step = 400.0 / F2DOT14_ONE;
        assert_eq!(axis_precision(&axes[0], 300.0), step);
        assert_eq!(axis_precision(&axes[0], 550.0), 100.0 / F2DOT14_ONE);
        let close = [(wght, 300.0 + step), (wdth, 500.0)];
        assert_eq!(
            read_back(&axes, &asked, &defaults, &close),
            ReadBack::Applied,
            "within a step"
        );
        let off = [(wdth, 500.0), (wght, 300.0 + 2.0 * step)];
        assert_eq!(
            read_back(&axes, &asked, &defaults, &off),
            ReadBack::Contradicted(ContradictedAxis {
                tag: wght,
                asked: 300.0,
                reported: 300.0 + 2.0 * step
            }),
            "matched by tag, not by position"
        );
        let ReadBack::Contradicted(contradicted) =
            read_back(&axes, &asked, &defaults, &[(wght, 500.0), (wdth, 500.0)])
        else {
            panic!("the default weight contradicts 300");
        };
        assert_eq!(contradicted.to_string(), "wght read back as 500, asked 300");
        // A degenerate axis still allows one `Fixed` unit.
        assert_eq!(
            axis_precision(&axis(b"flat", 5.0, 5.0, 5.0), 5.0),
            1.0 / FIXED_ONE
        );
        assert_eq!(instance_list(&asked), "wght=300 WDTH=500");
    }

    #[test]
    fn each_axis_reads_back_applied_contradicted_or_unreported() {
        let wght = axis(b"wght", 100.0, 500.0, 600.0);
        let step = 400.0 / F2DOT14_ONE;
        let classify = |reported, default| classify_axis(&wght, 300.0, reported, default);
        assert_eq!(classify(Some(300.0), 500.0), AxisReadBack::Applied);
        assert_eq!(classify(Some(300.0 + step), 500.0), AxisReadBack::Applied);
        assert_eq!(
            classify(Some(300.0 + 2.0 * step), 500.0),
            AxisReadBack::Contradicted(300.0 + 2.0 * step)
        );
        assert_eq!(classify(None, 500.0), AxisReadBack::Unreported);
        assert_eq!(
            classify(None, 300.0),
            AxisReadBack::Applied,
            "not reported, asked at the default"
        );
        // CoreText clamping a request past the axis is a contradiction.
        assert_eq!(
            classify_axis(&wght, 700.0, Some(600.0), 500.0),
            AxisReadBack::Contradicted(600.0)
        );
    }

    #[test]
    fn an_axis_coretext_leaves_out_is_compared_with_nothing_but_its_default() {
        let axes = [
            axis(b"wght", 100.0, 500.0, 600.0),
            axis(b"WDTH", 1.0, 500.0, 1000.0),
            axis(b"HGHT", 1.0, 500.0, 1000.0),
        ];
        let [wght, wdth, hght] = [axes[0].tag, axes[1].tag, axes[2].tag];
        let defaults = [(wght, 500.0), (wdth, 500.0), (hght, 500.0)];
        let asked = [(wght, 300.0), (wdth, 500.0), (hght, 500.0)];
        // CoreText reports only the axis off its default.
        assert_eq!(
            read_back(&axes, &asked, &defaults, &[(wght, 300.0)]),
            ReadBack::Applied,
            "an omitted default-valued axis is applied"
        );
        assert_eq!(
            read_back(&axes, &asked, &defaults, &[]),
            ReadBack::Unverified(vec![(wght, 300.0)]),
            "an omitted axis asked off its default is unreported, not a mismatch"
        );
        // With no CoreText defaults, the bytes' `fvar` default stands in.
        assert_eq!(
            read_back(&axes, &asked, &[], &[(wght, 300.0)]),
            ReadBack::Applied
        );
        assert_eq!(
            read_back(&axes, &asked, &[], &[]),
            ReadBack::Unverified(vec![(wght, 300.0)])
        );
        // CoreText's own default wins over the bytes' where it lists the axis.
        assert_eq!(
            read_back(&axes, &asked, &[(wdth, 400.0)], &[(wght, 300.0)]),
            ReadBack::Unverified(vec![(wdth, 500.0)])
        );
        // One contradicted axis refuses, whatever else is unreported.
        let wide = [(wght, 300.0), (wdth, 800.0), (hght, 500.0)];
        assert_eq!(
            read_back(&axes, &wide, &defaults, &[(wdth, 800.0)]),
            ReadBack::Unverified(vec![(wght, 300.0)])
        );
        assert_eq!(
            read_back(&axes, &wide, &defaults, &[(wdth, 700.0)]),
            ReadBack::Contradicted(ContradictedAxis {
                tag: wdth,
                asked: 800.0,
                reported: 700.0
            })
        );
    }

    /// The F2Dot14 coordinate a shaper hands a run of `axis` at the user
    /// value `user`: normalized against the axis range, then through its
    /// `avar` map (the first segment holding the value, as a shaper reads it).
    #[cfg(target_os = "macos")]
    fn normalized(axis: &Axis, user: f64) -> i16 {
        let user = user.clamp(axis.min, axis.max);
        let mut normalized = if user < axis.default {
            (user - axis.default) / (axis.default - axis.min)
        } else if axis.max > axis.default {
            (user - axis.default) / (axis.max - axis.default)
        } else {
            0.0
        };
        if let Some(pair) = axis
            .avar
            .windows(2)
            .find(|pair| normalized >= pair[0].0 && normalized <= pair[1].0)
        {
            let [(from0, to0), (from1, to1)] = [pair[0], pair[1]];
            normalized = to0 + (normalized - from0) * (to1 - to0) / (from1 - from0);
        }
        (normalized * F2DOT14_ONE).round() as i16
    }

    /// A known answer from CoreText itself: PingFang SC's named instances
    /// (`PingFangSC-Light`, `-Semibold`) report their user values through
    /// `CTFontCopyVariation`. Those values, turned into the coordinates a
    /// shaper hands a run, map back to the same user values, and the outline
    /// drawn at them from `PingFangSC-Medium` is the named instance's own.
    #[cfg(target_os = "macos")]
    #[test]
    fn pingfang_coordinates_draw_coretexts_named_instance() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        let data = font.data.data();
        let axes = variation_axes(data, table_directory(data, font.index).unwrap());
        let glyph = 289;
        let face = Face::open(&font, "PingFangSC-Medium").expect("the installed face");
        for named in ["PingFangSC-Light", "PingFangSC-Semibold"] {
            let (instance, resolved) = CtFace::open(named, 1000.0).expect("installed");
            assert_eq!(resolved, named);
            // CoreText lists the axes off their defaults; the rest are at
            // CoreText's own defaults.
            let reported = instance.variation_values();
            let defaults = instance.axis_defaults();
            let user = |tag: u32| {
                reported
                    .iter()
                    .chain(&defaults)
                    .find(|(reported, _)| *reported == tag)
                    .map(|(_, value)| *value)
                    .expect("CoreText knows every axis")
            };
            let coords: Vec<i16> = axes
                .iter()
                .map(|axis| normalized(axis, user(axis.tag)))
                .collect();
            assert!(
                coords.iter().any(|coord| *coord != 0),
                "{named} is not the default"
            );
            for (axis, (tag, value)) in axes.iter().zip(user_values(&axes, &coords)) {
                let expected = user(tag);
                assert!(
                    (value - expected).abs() <= axis_precision(axis, expected),
                    "{named}: {value} for {expected}"
                );
            }
            let drawn = face.instance(&coords).expect("an instance");
            let Outline::Path(path) = drawn.outline(glyph) else {
                panic!("{named}: no outline");
            };
            let expected = instance.path(glyph).expect("the named instance's outline");
            assert_eq!(path.elements().len(), expected.len(), "{named}");
            let farthest = path
                .elements()
                .iter()
                .zip(&expected)
                .flat_map(|(drawn, named)| {
                    let points = |el: &PathEl| match *el {
                        PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
                        PathEl::QuadTo(a, b) => vec![a, b],
                        PathEl::CurveTo(a, b, c) => vec![a, b, c],
                        PathEl::ClosePath => Vec::new(),
                    };
                    assert_eq!(points(drawn).len(), points(named).len());
                    points(drawn)
                        .into_iter()
                        .zip(points(named))
                        .map(|(a, b)| (a - b).hypot())
                        .collect::<Vec<_>>()
                })
                .fold(0.0_f64, f64::max);
            assert!(
                farthest < 0.01,
                "{named}: a point {farthest} font units off"
            );
        }
    }

    /// A read-back that contradicts the values asked for refuses the instance,
    /// and the default instance is still drawn.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_forced_read_back_mismatch_refuses_the_instance() {
        let Some(face) = pingfang_medium() else {
            return;
        };
        let heavy = at_weight(&face, 3276);
        face.force_read_back(Some(ForcedReadBack::Skewed(1.0)));
        let refused = face.instance(&heavy);
        face.force_read_back(None);
        let refused = refused.expect_err("the read-back contradicts");
        assert!(refused.why.contains("read back as"), "{refused}");
        assert!(refused.instance.contains("wght="), "{refused}");
        let default = face.instance(&[]).expect("the default instance");
        assert!(matches!(default.outline(289), Outline::Path(_)));
        // Without the forced skew the same instance draws.
        let instance = face.instance(&heavy).expect("an instance");
        assert!(matches!(instance.outline(289), Outline::Path(_)));
    }

    /// A copy whose read-back reports none of its axes contradicts nothing:
    /// the instance is drawn from it and says it is unverified.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_read_back_reporting_no_axis_draws_the_instance_unverified() {
        let Some(face) = pingfang_medium() else {
            return;
        };
        let heavy = at_weight(&face, 3276);
        face.force_read_back(Some(ForcedReadBack::Dropped));
        let instance = face.instance(&heavy);
        face.force_read_back(None);
        let instance = instance.expect("nothing contradicted");
        assert!(!instance.verified());
        let unverified = instance.unverified().expect("unverified");
        assert_eq!(unverified.unreported, "wght");
        assert!(matches!(instance.outline(289), Outline::Path(_)));
    }
}
