//! Which face a run's glyph ids are drawn from: the refusals and the open
//! faces. The face itself is opened and checked against the handle's bytes by
//! [`frust_coretext::Face::open`]; this module decides the key it is kept
//! under, counts and warns about each refusal, and remembers the refusals apart
//! from the open faces, oldest out.

use std::collections::VecDeque;

use frust_coretext::Refusal;
use frust_scene::FontHandle;

use super::outline::{Face, Lru};
use super::{MAX_OPEN_FACES, MAX_REFUSED_FACES};

/// What identifies one face the table has looked at: the PostScript name
/// CoreText is asked for, plus the blob and collection index the glyph ids
/// were shaped against. Two handles sharing a name but not a blob are two faces.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FaceKey {
    /// The handle's PostScript name; `None` for a nameless handle.
    name: Option<String>,
    /// The font blob's id.
    blob: u64,
    /// The face's index within the blob.
    index: u32,
}

impl FaceKey {
    /// The key for `handle`, owning a copy of its name. Built only when a face
    /// is first stored, never on a lookup.
    fn of(handle: &FontHandle) -> Self {
        let font = handle.font();
        Self {
            name: handle.postscript_name().map(str::to_owned),
            blob: font.data.id(),
            index: font.index,
        }
    }

    /// Whether this key names `handle`'s face, compared in place without
    /// allocating.
    fn matches(&self, handle: &FontHandle) -> bool {
        let font = handle.font();
        self.blob == font.data.id()
            && self.index == font.index
            && self.name.as_deref() == handle.postscript_name()
    }
}

/// `name` cut to at most [`LOGGED_NAME_BYTES`] bytes on a character boundary,
/// for a log line (a name can come from the on-disk fallback cache).
pub(super) fn truncated(name: &str) -> &str {
    let mut end = name.len().min(LOGGED_NAME_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

/// The longest name a log line carries.
const LOGGED_NAME_BYTES: usize = 63;

/// The faces looked at most recently. Open faces and refusals are kept apart:
/// the open faces are an [`Lru`] bounded by `MAX_OPEN_FACES`, the refusals a
/// bounded set of their own, so churn among refusals never evicts a live face.
pub(super) struct FaceTable {
    /// The open faces, least recently used evicted first.
    pub(super) open: Lru<FaceKey, Face>,
    /// The keys of refused faces, oldest first, at most `MAX_REFUSED_FACES`.
    pub(super) refused: VecDeque<FaceKey>,
    /// The next face id.
    next_id: u64,
    /// Faces whose CoreText PostScript name differed from the one asked for;
    /// each was refused.
    pub(super) mismatches: u32,
    /// Faces whose handle carried no PostScript name; each was refused.
    pub(super) nameless: u32,
    /// Faces whose bytes disagreed with the CoreText face their name opened;
    /// each was refused.
    pub(super) bytes_mismatches: u32,
}

impl Default for FaceTable {
    fn default() -> Self {
        Self {
            open: Lru::new(MAX_OPEN_FACES),
            refused: VecDeque::new(),
            next_id: 0,
            mismatches: 0,
            nameless: 0,
            bytes_mismatches: 0,
        }
    }
}

impl FaceTable {
    /// `handle`'s face open in CoreText, opening it on first sight, or `None`
    /// when the face was refused (no name, a name CoreText does not honour
    /// exactly, or one it could not open). A refusal is remembered until it
    /// ages out of the refused set.
    ///
    /// A lookup allocates nothing: keys are compared in place.
    pub(super) fn open(&mut self, handle: &FontHandle) -> Option<&mut Face> {
        if self.open.touch_matching(|key| key.matches(handle)) {
            return self.open.newest_mut();
        }
        if self.refused.iter().any(|key| key.matches(handle)) {
            return None;
        }
        self.next_id = self.next_id.wrapping_add(1);
        let Some(face) = self.open_face(handle) else {
            self.refuse(FaceKey::of(handle));
            return None;
        };
        Some(self.open.insert(FaceKey::of(handle), face))
    }

    /// Remembers `key` as refused, dropping the oldest refusal when the set is
    /// full.
    fn refuse(&mut self, key: FaceKey) {
        if self.refused.len() >= MAX_REFUSED_FACES {
            self.refused.pop_front();
        }
        self.refused.push_back(key);
    }

    /// `handle`'s face opened in CoreText, or `None` with one warning.
    ///
    /// The glyph ids of a run are indices into the face the shaper chose, so
    /// they may only be drawn from that face. A substitute for the name asked
    /// for is a counted refusal, never drawn; so is a face whose bytes disagree
    /// with the face CoreText opened by that name.
    fn open_face(&mut self, handle: &FontHandle) -> Option<Face> {
        let Some(name) = handle.postscript_name() else {
            self.nameless = self.nameless.saturating_add(1);
            log::warn!(
                "frust-engine: hvgl face {} carries no PostScript name; its glyphs are counted \
                 as skipped",
                handle.font().index,
            );
            return None;
        };
        let shown = truncated(name);
        match frust_coretext::Face::open(handle.font(), name) {
            Ok(face) => Some(Face::new(self.next_id, face)),
            Err(Refusal::Substituted { resolved }) => {
                self.mismatches = self.mismatches.saturating_add(1);
                log::warn!(
                    "frust-engine: hvgl face {shown:?} (hidden: {}) resolved by CoreText to \
                     {:?}; its glyphs are counted as skipped",
                    handle.is_hidden(),
                    truncated(&resolved),
                );
                None
            }
            Err(Refusal::BytesMismatch { detail }) => {
                self.bytes_mismatches = self.bytes_mismatches.saturating_add(1);
                log::warn!(
                    "frust-engine: hvgl face {shown:?} does not match the face CoreText opens \
                     by that name ({detail}); its glyphs are counted as skipped",
                );
                None
            }
            Err(reason @ (Refusal::Unsupported | Refusal::OpenFailed(_))) => {
                log::warn!(
                    "frust-engine: hvgl face {shown:?} refused ({reason}); its glyphs are \
                     counted as skipped",
                );
                None
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use peniko::{Blob, FontData};

    #[cfg(target_os = "macos")]
    use super::super::font_needs_hvgl_provider;
    use super::super::{GlyphOutline, HvglOutlines};
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::text::{read_u16, read_u32, table_directory, table_record};

    /// `hvgl`, as a table record's tag reads.
    const HVGL_TAG: [u8; 4] = *b"hvgl";

    /// A single-face sfnt holding `tables` (tag, bytes), table data 4-aligned.
    pub(in super::super) fn sfnt(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        let count = u16::try_from(tables.len()).unwrap();
        let mut out = vec![0x00, 0x01, 0x00, 0x00];
        out.extend(count.to_be_bytes());
        out.extend([0; 6]);
        let mut offset = 12 + 16 * tables.len();
        let mut data = Vec::new();
        for (tag, bytes) in tables {
            out.extend(tag);
            out.extend([0; 4]);
            out.extend(u32::try_from(offset).unwrap().to_be_bytes());
            out.extend(u32::try_from(bytes.len()).unwrap().to_be_bytes());
            let padded = bytes.len().div_ceil(4) * 4;
            data.extend(bytes);
            data.resize(data.len() + padded - bytes.len(), 0);
            offset += padded;
        }
        out.extend(data);
        out
    }

    pub(in super::super) fn head(units_per_em: u16) -> Vec<u8> {
        let mut head = vec![0; 54];
        head[18..20].copy_from_slice(&units_per_em.to_be_bytes());
        head
    }

    pub(in super::super) fn font(bytes: Vec<u8>) -> FontData {
        FontData::new(Blob::new(Arc::new(bytes)), 0)
    }

    fn handle(bytes: Vec<u8>, name: Option<&str>) -> FontHandle {
        FontHandle::new(font(bytes)).with_identity(name.map(Arc::from), false)
    }

    #[test]
    fn a_handle_with_no_name_is_not_opened_and_a_name_is_not_derived_from_the_blob() {
        // The blob carries no `name` table, and none is looked for.
        let nameless = handle(
            sfnt(&[(*b"head", head(1000)), (HVGL_TAG, vec![0; 8])]),
            None,
        );
        let mut outlines = HvglOutlines::default();
        assert!(matches!(
            outlines.outline(&nameless, 1),
            GlyphOutline::Unavailable
        ));
        assert_eq!(outlines.cached_outlines(), 0);
        assert_eq!(outlines.identity_mismatches(), 0);
    }

    /// A nameless handle is one cached refusal however often it is asked.
    #[test]
    fn a_nameless_handle_is_one_cached_refusal_with_stable_counters() {
        let nameless = handle(
            sfnt(&[(*b"head", head(1000)), (HVGL_TAG, vec![0; 8])]),
            None,
        );
        let mut outlines = HvglOutlines::default();
        for _ in 0..3 {
            assert!(matches!(
                outlines.outline(&nameless, 1),
                GlyphOutline::Unavailable
            ));
        }
        assert!(outlines.faces.open.is_empty());
        assert_eq!(outlines.faces.refused.len(), 1);
        assert_eq!(outlines.nameless_faces(), 1);
        assert_eq!(outlines.identity_mismatches(), 0);
    }

    /// Two blobs under one name are two faces.
    #[test]
    fn two_blobs_under_one_name_are_two_faces() {
        let one = handle(sfnt(&[(HVGL_TAG, vec![0; 8])]), Some("SameName-Regular"));
        let two = handle(sfnt(&[(HVGL_TAG, vec![1; 8])]), Some("SameName-Regular"));
        let mut outlines = HvglOutlines::default();
        outlines.outline(&one, 1);
        outlines.outline(&two, 1);
        outlines.outline(&one, 1);
        assert_eq!(outlines.faces.refused.len(), 2);
    }

    #[test]
    fn a_logged_name_is_cut_on_a_character_boundary() {
        let long = "é".repeat(100);
        let cut = truncated(&long);
        assert!(cut.len() <= LOGGED_NAME_BYTES);
        assert!(long.starts_with(cut));
        assert_eq!(truncated("short"), "short");
    }

    /// Off Apple the refusal is the unsupported target, before any table is
    /// read.
    #[test]
    fn a_blob_without_a_head_table_is_refused_once_per_name() {
        let broken = handle(sfnt(&[(HVGL_TAG, vec![0; 8])]), Some("PingFangSC-Medium"));
        let mut outlines = HvglOutlines::default();
        for _ in 0..2 {
            assert!(matches!(
                outlines.outline(&broken, 1),
                GlyphOutline::Unavailable
            ));
        }
        assert_eq!(outlines.faces.refused.len(), 1);
    }

    /// Refusals sit outside the open-face LRU and are bounded: each refused
    /// face is counted once while the set remembers it, and the set never
    /// grows past its cap.
    #[test]
    fn refusals_are_remembered_outside_the_open_faces_and_bounded() {
        let refused_face = || {
            handle(
                sfnt(&[(*b"head", head(1000)), (HVGL_TAG, vec![0; 8])]),
                None,
            )
        };
        let faces: Vec<FontHandle> = (0..MAX_REFUSED_FACES + 8).map(|_| refused_face()).collect();
        let mut outlines = HvglOutlines::default();
        for face in &faces[..MAX_REFUSED_FACES] {
            outlines.outline(face, 1);
        }
        let remembered = u32::try_from(MAX_REFUSED_FACES).expect("small");
        assert_eq!(outlines.nameless_faces(), remembered);
        for face in &faces[..MAX_REFUSED_FACES] {
            outlines.outline(face, 1);
        }
        assert_eq!(
            outlines.nameless_faces(),
            remembered,
            "asked again, counted again"
        );
        assert_eq!(outlines.faces.refused.len(), MAX_REFUSED_FACES);
        assert!(outlines.faces.open.is_empty());
        for face in &faces[MAX_REFUSED_FACES..] {
            outlines.outline(face, 1);
        }
        assert_eq!(outlines.faces.refused.len(), MAX_REFUSED_FACES);
        assert_eq!(
            outlines.nameless_faces(),
            u32::try_from(faces.len()).expect("small"),
            "each face past the cap is one new refusal"
        );
    }

    /// An open face survives a churn of refusals: the refusals never evict it,
    /// so it is not opened again and the counters do not move for it.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_churn_of_refusals_never_evicts_an_open_face() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        let live = FontHandle::new(font).with_identity(Some(Arc::from("PingFangSC-Medium")), false);
        let mut outlines = HvglOutlines::default();
        assert!(matches!(
            outlines.outline(&live, 289),
            GlyphOutline::Path { .. }
        ));
        let live_id = outlines.faces.open.newest_mut().expect("open").id;
        for _ in 0..MAX_REFUSED_FACES + MAX_OPEN_FACES {
            let refused = handle(
                sfnt(&[(*b"head", head(1000)), (HVGL_TAG, vec![0; 8])]),
                None,
            );
            outlines.outline(&refused, 1);
        }
        assert!(matches!(
            outlines.outline(&live, 289),
            GlyphOutline::Path { .. }
        ));
        assert_eq!(outlines.faces.open.len(), 1, "the live face is still open");
        assert_eq!(
            outlines.faces.open.newest_mut().expect("open").id,
            live_id,
            "and was not opened again"
        );
        assert_eq!(outlines.identity_mismatches(), 0);
    }

    /// The blob the macOS cases read: the variable `hvgl` face of the system
    /// PingFang collection that `PingFangSC-Medium` is (it opens under that
    /// name; else the first variable `hvgl` face), or `None`, printing that the
    /// case is skipped, when the collection is not installed or has no such
    /// face. `FRUST_REQUIRE_SYSTEM_HAN=1` fails the case instead.
    #[cfg(target_os = "macos")]
    pub(in super::super) fn system_pingfang_sc() -> Option<FontData> {
        let font = pingfang_collection_face();
        if font.is_none() {
            let required =
                std::env::var_os("FRUST_REQUIRE_SYSTEM_HAN").is_some_and(|set| set == "1");
            assert!(
                !required,
                "skipped: PingFangUI.ttc is not installed, with FRUST_REQUIRE_SYSTEM_HAN=1"
            );
            eprintln!("skipped: PingFangUI.ttc is not installed");
        }
        font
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
                (font_needs_hvgl_provider(&font)
                    && table_record(data, directory, *b"fvar").is_some())
                .then_some(font)
            })
            .collect();
        variable
            .iter()
            .find(|font| frust_coretext::Face::open(font, "PingFangSC-Medium").is_ok())
            .or(variable.first())
            .cloned()
    }

    /// A copy of `font`'s blob with its `maxp.numGlyphs` lowered by one.
    #[cfg(target_os = "macos")]
    fn with_one_glyph_fewer(font: &FontData) -> FontData {
        let mut data = font.data.data().to_vec();
        let directory = table_directory(&data, font.index).expect("a directory");
        let record = table_record(&data, directory, *b"maxp").expect("a maxp");
        // `numGlyphs` sits 4 bytes into the table (either `maxp` version).
        let at = read_u32(&data, record + 8).expect("a table offset") as usize + 4;
        let count = read_u16(&data, at).expect("numGlyphs");
        data[at..at + 2].copy_from_slice(&(count - 1).to_be_bytes());
        FontData::new(Blob::new(Arc::new(data)), font.index)
    }

    /// A face whose bytes disagree with the CoreText face its name opens is
    /// refused: counted once as a bytes mismatch, not as an identity one,
    /// and never drawn. The unpatched bytes draw.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_face_whose_bytes_disagree_with_coretext_is_counted_once_and_refused() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        let name = Some(Arc::from("PingFangSC-Medium"));
        let mut outlines = HvglOutlines::default();
        let genuine = FontHandle::new(font.clone()).with_identity(name.clone(), false);
        assert!(matches!(
            outlines.outline(&genuine, 289),
            GlyphOutline::Path { .. }
        ));
        assert_eq!(outlines.bytes_mismatches(), 0, "the installed bytes agree");
        let patched = FontHandle::new(with_one_glyph_fewer(&font)).with_identity(name, false);
        for _ in 0..3 {
            assert!(matches!(
                outlines.outline(&patched, 289),
                GlyphOutline::Unavailable
            ));
        }
        assert_eq!(outlines.bytes_mismatches(), 1);
        assert_eq!(outlines.identity_mismatches(), 0);
    }

    /// A name CoreText substitutes another face for is refused: counted once
    /// per face, never drawn from the substitute.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_face_coretext_resolves_differently_is_counted_once_and_refused() {
        let Some(font) = system_pingfang_sc() else {
            return;
        };
        let handle = FontHandle::new(font)
            .with_identity(Some(Arc::from(".FrustNoSuchHiddenFace-Regular")), true);
        let mut outlines = HvglOutlines::default();
        for _ in 0..3 {
            assert!(
                matches!(outlines.outline(&handle, 1), GlyphOutline::Unavailable),
                "a substituted face is refused, not drawn"
            );
        }
        assert_eq!(outlines.identity_mismatches(), 1);
    }
}
