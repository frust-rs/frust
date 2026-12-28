//! CoreText glyph outlines for Apple fonts the Rust font stack cannot read.
//!
//! Apple ships some system faces — PingFang, the iOS Han fallback, is the one
//! that matters — with their outlines only in an `hvgl` table and no `glyf`,
//! `CFF ` or `CFF2` table at all. The Rust font stack cannot read `hvgl`, so it
//! finds no outline for any glyph of such a face and the text comes out blank.
//! CoreText can read it: each glyph's outline is asked of CoreText
//! (`CTFontCreatePathForGlyph`) and handed back as a [`kurbo::BezPath`] in font
//! units, for the caller to scale and fill.
//!
//! # Which faces
//!
//! [`is_hvgl_only`] answers per face, from its table directory: an `hvgl` table
//! and none of the three outline tables the Rust stack reads. A face carrying
//! both keeps the caller's ordinary route.
//!
//! # Opening the face in CoreText
//!
//! By the PostScript name the text tier resolved for the face: the face is not
//! re-derived from the blob. The two routes that would open the bytes
//! themselves do not work for the face this exists for:
//! `CTFontManagerCreateFontDescriptorsFromData` returns no descriptor at all
//! for `PingFangUI.ttc`, and the file-URL route expands named instances, so its
//! indices are not the collection's. A face with no name cannot be opened (the
//! caller, which holds the `Option`, counts that case), and neither can one
//! whose name CoreText does not honour.
//!
//! # Drawability
//!
//! A run's glyph ids index the face the shaper chose, so they are drawn only
//! from that face. The face CoreText hands back must carry exactly the
//! PostScript name asked for; a substitute (a hidden, dot-prefixed face
//! CoreText cannot resolve by name comes back as another font) is a
//! [`Refusal::Substituted`].
//!
//! A name is not enough on its own: an app can register its own copy of a face
//! under a system face's PostScript name, and a copy whose glyph ids differ
//! from the installed face's would pass by name and draw the installed outlines
//! under the wrong ids. So before a face opened by name is used, the font's
//! bytes and the CoreText face must agree on their glyph count
//! (`maxp.numGlyphs` against `CTFontGetGlyphCount`), their `unitsPerEm` and
//! their `fvar` axis tags, in order, and on the glyph each of a sample of the
//! bytes' `cmap` codepoints maps to (the middle codepoint of 16 ranges spread
//! over the best Unicode subtable, against `CTFontGetGlyphsForCharacters`). A
//! disagreement is a [`Refusal::BytesMismatch`]. Nothing says whether the bytes
//! are a registered copy or the installed file the name was resolved from, so
//! every face is checked when it is opened.
//!
//! # Variation instances
//!
//! PingFang's faces are variable (`wght`, plus Apple's `WDTH` and `HGHT`), and
//! a run carries the normalized coordinates its shaper chose. Those are F2Dot14
//! values after the face's `avar` mapping, one per `fvar` axis; CoreText wants
//! user values (`wght` 600). So each is mapped back through the inverse of the
//! axis's `avar` segment map, then denormalized against the axis's `fvar`
//! minimum, default and maximum, and the face is copied with a
//! `kCTFontVariationAttribute` dictionary naming every axis (axis tag to user
//! value). The copy carries no failure signal, so the instance is read back
//! from it (`CTFontCopyVariation`, which may leave out an axis CoreText holds
//! at its default) and each axis asked for is classified, within the axis's
//! precision: *applied* when CoreText reports the value asked, or reports
//! nothing for an axis asked at its default (CoreText's own,
//! `CTFontCopyVariationAxes`, else the bytes' `fvar` default); *contradicted*
//! when CoreText reports another value — a request it clamped included;
//! *unreported* otherwise. A contradicted axis, or a copy CoreText does not
//! make, refuses the instance ([`Contradicted`]). An instance with an
//! unreported axis and no contradicted one is drawn from the copy as made and
//! says so ([`Instance::verified`]).
//!
//! # What the caller keeps
//!
//! No cache and no logging live here. A caller keeps the [`Face`]s, instances
//! and outlines it wants (keyed with [`VariationKey`]), remembers refusals and
//! reports them from the values returned.
//!
//! # Targets
//!
//! `ffi` is every CoreText and CoreGraphics call and the crate's only `unsafe`.
//! `Send` and `Sync` for its face rest on Apple's documented Core Text thread
//! safety. On a target without CoreText it is uninhabited and every
//! [`Face::open`] answers [`Refusal::Unsupported`].

#![deny(unsafe_code)]

mod face;
mod ffi;
mod sfnt;
mod variation;

pub use face::{Axis, Face, Refusal, is_hvgl_only};
pub use variation::{Contradicted, Instance, Outline, Unverified, VariationKey};

/// One F2Dot14 unit: a normalized coordinate of 1.0.
const F2DOT14_ONE: f64 = 16384.0;
/// One 16.16 `Fixed` unit.
const FIXED_ONE: f64 = 65536.0;
