//! What is drawn from an open face: the engine's [`Face`] (a
//! [`frust_coretext::Face`] with the variation instances copied from it), the
//! bounded outline cache ([`OutlineCache`]), and the one bounded
//! least-recently-used map ([`Lru`]) both are kept in, as are the open faces
//! (`super::face`).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::Hash;

use frust_coretext::{Contradicted, Instance, Outline, Unverified, VariationKey};

use super::MAX_INSTANCES_PER_FACE;
use super::face::truncated;

/// One cached outline's identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct OutlineKey {
    /// The open face's process-unique id.
    pub(super) face: u64,
    /// The glyph.
    pub(super) glyph_id: u32,
    /// The variation instance the outline was fetched at.
    pub(super) variation: VariationKey,
}

/// A map of at most `capacity` entries that evicts its least recently used
/// entry to make room: the one bound the outline cache, each face's variation
/// instances and the open faces are kept under.
///
/// Each entry carries the tick it was last used at, and `order` maps ticks
/// back to keys, so the oldest entry is the first key of `order` — a lookup,
/// a touch and an eviction are each a hash lookup plus a `BTreeMap` step.
#[derive(Debug)]
pub(super) struct Lru<K, V> {
    /// The most entries kept.
    capacity: usize,
    /// Value and last-use tick per key.
    entries: HashMap<K, (V, u64)>,
    /// Last-use tick to key, oldest first.
    order: BTreeMap<u64, K>,
    /// The use counter ticks are drawn from.
    tick: u64,
}

impl<K: Clone + Eq + Hash, V> Lru<K, V> {
    /// An empty map keeping at most `capacity` entries (at least one).
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            order: BTreeMap::new(),
            tick: 0,
        }
    }

    /// How many entries are kept.
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no entry is kept.
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many entries are kept at most.
    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }

    /// Whether `key` has an entry, without marking it used.
    #[cfg(test)]
    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// Marks `key`'s entry the most recently used, answering whether there is
    /// one.
    pub(super) fn touch(&mut self, key: &K) -> bool {
        match self.entries.get_mut(key) {
            Some((_, used)) => {
                Self::retick(&mut self.order, &mut self.tick, used);
                true
            }
            None => false,
        }
    }

    /// Marks the entry whose key `matches` the most recently used, answering
    /// whether one does: a scan, for a key compared in place rather than built
    /// for a lookup. At most one key is expected to match.
    pub(super) fn touch_matching(&mut self, mut matches: impl FnMut(&K) -> bool) -> bool {
        match self.entries.iter_mut().find(|(key, _)| matches(key)) {
            Some((_, (_, used))) => {
                Self::retick(&mut self.order, &mut self.tick, used);
                true
            }
            None => false,
        }
    }

    /// The most recently used entry's value: the one just touched or
    /// inserted.
    pub(super) fn newest_mut(&mut self) -> Option<&mut V> {
        let (_, key) = self.order.last_key_value()?;
        self.entries.get_mut(key).map(|(value, _)| value)
    }

    /// Keeps `value` under `key` as the most recently used entry, evicting the
    /// least recently used entry first when the map is full, and answers it.
    pub(super) fn insert(&mut self, key: K, value: V) -> &mut V {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        if let Some((_, used)) = self.entries.remove(&key) {
            self.order.remove(&used);
        } else if self.entries.len() >= self.capacity
            && let Some((_, oldest)) = self.order.pop_first()
        {
            self.entries.remove(&oldest);
        }
        self.order.insert(tick, key.clone());
        &mut self.entries.entry(key).or_insert((value, tick)).0
    }

    /// Moves the entry last used at `used` to a fresh tick, the newest.
    fn retick(order: &mut BTreeMap<u64, K>, tick: &mut u64, used: &mut u64) {
        *tick = tick.wrapping_add(1);
        if let Some(key) = order.remove(used) {
            order.insert(*tick, key);
        }
        *used = *tick;
    }
}

/// A bounded least-recently-used map from glyph to outline ([`Lru`]),
/// counting the fetches it answered and the ones that asked CoreText.
#[derive(Debug)]
pub(super) struct OutlineCache {
    /// Outline per glyph, least recently used evicted first.
    entries: Lru<OutlineKey, Outline>,
    /// Fetch calls answered from the cache, saturating.
    pub(super) hits: u64,
    /// Fetch calls that asked CoreText and got an answer for the glyph — an
    /// outline, no ink, or none — saturating. A fetch at a refused instance
    /// is neither a hit nor a miss.
    pub(super) misses: u64,
}

impl OutlineCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            entries: Lru::new(capacity),
            hits: 0,
            misses: 0,
        }
    }

    /// How many outlines are cached.
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// How many outlines the cache keeps at most.
    pub(super) fn capacity(&self) -> usize {
        self.entries.capacity()
    }

    /// `key`'s entry, marked most recently used, or `fetch`'s answer inserted
    /// in its place — evicting the least recently used entry when full. A
    /// `fetch` answering `None` (a refused instance) inserts and evicts
    /// nothing.
    ///
    /// Counts a hit when the entry was cached, a miss when `fetch` answered
    /// (CoreText was asked for the glyph), and neither when `fetch` answered
    /// `None`: a remembered refusal asks CoreText nothing.
    pub(super) fn get_or_fetch(
        &mut self,
        key: OutlineKey,
        fetch: impl FnOnce() -> Option<Outline>,
    ) -> Option<&Outline> {
        if self.entries.touch(&key) {
            self.hits = self.hits.saturating_add(1);
            return self.entries.newest_mut().map(|fetched| &*fetched);
        }
        let fetched = fetch()?;
        self.misses = self.misses.saturating_add(1);
        Some(&*self.entries.insert(key, fetched))
    }
}

/// One face open in CoreText, with the variation instances copied from it.
pub(super) struct Face {
    /// A process-unique id, which the outline cache keys on. A face evicted
    /// and opened again is a new id; its old outlines age out of the cache.
    pub(super) id: u64,
    /// The CoreText face, checked against the bytes it stands for.
    pub(super) ct: frust_coretext::Face,
    /// The variation instances copied from `ct`, least recently used evicted
    /// first, at most [`MAX_INSTANCES_PER_FACE`].
    pub(super) instances: Lru<VariationKey, Instance>,
    /// The instances refused (CoreText made no copy, or its copy contradicts
    /// a value asked for), oldest first, at most [`MAX_INSTANCES_PER_FACE`].
    pub(super) refused: VecDeque<VariationKey>,
    /// Whether a refused instance of this face has been warned about: one
    /// warning per open face, however many instances are refused.
    pub(super) refusal_warned: bool,
    /// Whether an unverified instance of this face has been warned about: one
    /// warning per open face, however many instances draw unverified.
    pub(super) unverified_warned: bool,
}

/// What the read-back of variation instances has counted, since the provider
/// was built (saturating). Each counts events: an instance copied or refused
/// again after it left a face's remembered set counts again.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct VariationCounts {
    /// Instances refused: CoreText made no copy, or its copy reports an axis
    /// at another value than asked ([`Contradicted`]).
    pub(super) mismatches: u32,
    /// Instances drawn from a copy that contradicts nothing but does not
    /// report an axis asked off its default ([`Unverified`]).
    pub(super) unverified: u32,
}

impl Face {
    /// `ct` under `id`, with no instance copied yet.
    pub(super) fn new(id: u64, ct: frust_coretext::Face) -> Self {
        Self {
            id,
            ct,
            instances: Lru::new(MAX_INSTANCES_PER_FACE),
            refused: VecDeque::new(),
            refusal_warned: false,
            unverified_warned: false,
        }
    }

    /// `glyph_id`'s outline at `variation`: from the face as opened for the
    /// default instance, else from a copy at the instance `coords` names,
    /// copied on first use — or `None` when that copy is refused.
    ///
    /// A copy CoreText refuses ([`frust_coretext::Face::instance`]) is counted
    /// in `counts.mismatches`, remembered while the face stays open, and warned
    /// about once per open face (the face's `name` escaped). One that is
    /// unverified is drawn as copied: counted in `counts.unverified` and warned
    /// about once per open face.
    pub(super) fn outline(
        &mut self,
        variation: VariationKey,
        coords: &[i16],
        glyph_id: u32,
        name: &str,
        counts: &mut VariationCounts,
    ) -> Option<Outline> {
        if variation == VariationKey::DEFAULT {
            // No coordinates: a face with no axes has none to vary, whatever
            // the run carries. The default instance is never refused.
            return Some(self.ct.instance(&[]).ok()?.outline(glyph_id));
        }
        if self.instances.touch(&variation) {
            return self
                .instances
                .newest_mut()
                .map(|instance| instance.outline(glyph_id));
        }
        if self.refused.contains(&variation) {
            return None;
        }
        let made = self.ct.instance(coords);
        #[cfg(test)]
        let made = tests::instance_hook(made);
        let instance = match made {
            Ok(instance) => instance,
            Err(contradicted) => {
                self.refuse(variation, name, &contradicted, counts);
                return None;
            }
        };
        let unverified = instance.unverified();
        #[cfg(test)]
        let unverified = tests::unverified_hook(unverified);
        if let Some(unverified) = unverified {
            Self::draw_unverified(&mut self.unverified_warned, name, unverified, counts);
        }
        Some(self.instances.insert(variation, instance).outline(glyph_id))
    }

    /// Remembers `variation` as refused (oldest refusal out at the cap),
    /// counting it in `counts.mismatches` and warning once per open face.
    fn refuse(
        &mut self,
        variation: VariationKey,
        name: &str,
        contradicted: &Contradicted,
        counts: &mut VariationCounts,
    ) {
        if self.refused.len() >= MAX_INSTANCES_PER_FACE {
            self.refused.pop_front();
        }
        self.refused.push_back(variation);
        counts.mismatches = counts.mismatches.saturating_add(1);
        if core::mem::replace(&mut self.refusal_warned, true) {
            return;
        }
        #[cfg(test)]
        tests::REFUSAL_WARNINGS.set(tests::REFUSAL_WARNINGS.get() + 1);
        log::warn!(
            "frust-engine: hvgl face {:?} at [{}] refused: CoreText's copy is another instance \
             ({}); its glyphs at that instance are counted as skipped (warned once per open \
             face)",
            truncated(name),
            contradicted.instance,
            contradicted.why,
        );
    }

    /// Counts an instance drawn from a copy whose read-back leaves an axis
    /// unconfirmed, warning once per open face (`warned`).
    fn draw_unverified(
        warned: &mut bool,
        name: &str,
        unverified: &Unverified,
        counts: &mut VariationCounts,
    ) {
        counts.unverified = counts.unverified.saturating_add(1);
        if core::mem::replace(warned, true) {
            return;
        }
        #[cfg(test)]
        tests::UNVERIFIED_WARNINGS.set(tests::UNVERIFIED_WARNINGS.get() + 1);
        log::warn!(
            "frust-engine: hvgl face {:?} at [{}] drawn unverified: CoreText's copy does not \
             report {}; its glyphs at that instance are drawn from the copy as made (warned \
             once per open face)",
            truncated(name),
            unverified.instance,
            unverified.unreported,
        );
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use std::sync::Arc;

    #[cfg(target_os = "macos")]
    use frust_scene::FontHandle;

    #[cfg(target_os = "macos")]
    use super::super::face::tests::system_pingfang_sc;
    #[cfg(target_os = "macos")]
    use super::super::{GlyphOutline, HvglOutlines};
    use super::*;

    /// The index of PingFang SC's `wght` axis among its `fvar` axes, and how
    /// many axes it has.
    #[cfg(target_os = "macos")]
    fn weight_axis(font: &peniko::FontData) -> (usize, usize) {
        let face = frust_coretext::Face::open(font, "PingFangSC-Medium").expect("installed");
        let wght = face
            .axes()
            .iter()
            .position(|axis| axis.tag == u32::from_be_bytes(*b"wght"))
            .expect("PingFang SC varies its weight");
        (wght, face.axes().len())
    }

    thread_local! {
        /// Whether every instance asked for on this thread comes back
        /// contradicted, as from a skewed read-back.
        static READ_BACK_SKEW: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
        /// Whether every instance copied on this thread comes back unverified,
        /// as from a read-back reporting no axis.
        static READ_BACK_DROPPED: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
        /// How many refusal warnings were logged on this thread.
        pub(super) static REFUSAL_WARNINGS: core::cell::Cell<u32> =
            const { core::cell::Cell::new(0) };
        /// How many unverified-instance warnings were logged on this thread.
        pub(super) static UNVERIFIED_WARNINGS: core::cell::Cell<u32> =
            const { core::cell::Cell::new(0) };
    }

    /// `made`, or a refusal when this thread forces one. The read-back that
    /// decides it is `frust-coretext`'s and tested there; these cases are about
    /// what the engine does with its answer.
    pub(super) fn instance_hook(
        made: Result<Instance, Contradicted>,
    ) -> Result<Instance, Contradicted> {
        if READ_BACK_SKEW.get() {
            return Err(Contradicted {
                instance: "forced".to_owned(),
                why: "forced".to_owned(),
            });
        }
        made
    }

    /// `unverified`, or a forced one when this thread asks for it.
    pub(super) fn unverified_hook(unverified: Option<&Unverified>) -> Option<&Unverified> {
        static FORCED: std::sync::LazyLock<Unverified> = std::sync::LazyLock::new(|| Unverified {
            instance: "forced".to_owned(),
            unreported: "wght".to_owned(),
        });
        if READ_BACK_DROPPED.get() {
            return Some(&FORCED);
        }
        unverified
    }

    fn key(glyph_id: u32) -> OutlineKey {
        OutlineKey {
            face: 1,
            glyph_id,
            variation: VariationKey::DEFAULT,
        }
    }

    #[test]
    fn the_outline_cache_evicts_the_least_recently_used_entry_at_its_cap() {
        let mut cache = OutlineCache::new(3);
        for glyph in 0..3 {
            cache.get_or_fetch(key(glyph), || Some(Outline::Empty));
        }
        assert_eq!((cache.hits, cache.misses), (0, 3));
        // Touch glyph 0, so glyph 1 is now the oldest.
        let mut fetched = false;
        cache.get_or_fetch(key(0), || {
            fetched = true;
            Some(Outline::Missing)
        });
        assert!(!fetched, "a cached glyph is not fetched again");
        assert_eq!((cache.hits, cache.misses), (1, 3));
        cache.get_or_fetch(key(3), || Some(Outline::Empty));
        assert_eq!((cache.hits, cache.misses), (1, 4));
        assert_eq!(cache.entries.len(), 3);
        assert_eq!(cache.entries.order.len(), 3);
        assert!(cache.entries.contains_key(&key(0)));
        assert!(
            !cache.entries.contains_key(&key(1)),
            "the oldest entry is evicted"
        );
        assert!(cache.entries.contains_key(&key(2)));
        assert!(cache.entries.contains_key(&key(3)));
        assert!(matches!(OutlineCache::new(0).capacity(), 1));
    }

    #[test]
    fn cycling_one_more_glyph_than_the_capacity_never_hits() {
        let mut cache = OutlineCache::new(3);
        for _ in 0..5 {
            for glyph in 0..4 {
                cache.get_or_fetch(key(glyph), || Some(Outline::Empty));
            }
        }
        assert_eq!((cache.hits, cache.misses), (0, 20), "every fetch thrashes");
        // A working set within the capacity settles to hits.
        let mut cache = OutlineCache::new(3);
        for _ in 0..5 {
            for glyph in 0..3 {
                cache.get_or_fetch(key(glyph), || Some(Outline::Empty));
            }
        }
        assert_eq!((cache.hits, cache.misses), (12, 3));
    }

    #[test]
    fn the_outline_counters_saturate() {
        let mut cache = OutlineCache::new(2);
        cache.hits = u64::MAX;
        cache.misses = u64::MAX;
        cache.get_or_fetch(key(0), || Some(Outline::Empty));
        cache.get_or_fetch(key(0), || Some(Outline::Empty));
        assert_eq!((cache.hits, cache.misses), (u64::MAX, u64::MAX));
    }

    /// The light and semibold instances of PingFang SC's `中` have different
    /// outline bounds: the coordinates reach CoreText.
    #[cfg(target_os = "macos")]
    #[test]
    fn pingfang_outlines_follow_the_requested_weight() {
        let Some(font) = system_pingfang_sc() else {
            println!("skipped: PingFangUI.ttc is not installed");
            return;
        };
        let (wght, axes) = weight_axis(&font);
        // Glyph 289 is `中` in this face (CoreText's own character map, as in
        // the integration tests); any inked glyph shows the same.
        let glyph = 289;
        let mut outlines = HvglOutlines::default();
        let mut bounds_at = |normalized: i16| {
            let mut coords = vec![0_i16; axes];
            coords[wght] = normalized;
            let handle = FontHandle::new(font.clone())
                .with_normalized_coords(&coords)
                .with_identity(Some(Arc::from("PingFangSC-Medium")), false);
            match outlines.outline(&handle, glyph) {
                GlyphOutline::Path { path, .. } => kurbo::Shape::bounding_box(path),
                other => panic!("no outline at {normalized}: {other:?}"),
            }
        };
        let light = bounds_at(-16384);
        let heavy = bounds_at(16384);
        let default = bounds_at(0);
        assert_ne!(light, heavy);
        assert_ne!(light, default);
        assert!(heavy.width() > light.width(), "{light:?} vs {heavy:?}");
        assert_eq!(outlines.cached_outlines(), 3, "one entry per instance");
        assert_eq!(
            outlines.identity_mismatches(),
            0,
            "the name resolved as asked"
        );
    }

    #[test]
    fn a_refused_fetch_caches_nothing_and_evicts_nothing() {
        let mut cache = OutlineCache::new(1);
        cache.get_or_fetch(key(0), || Some(Outline::Empty));
        assert!(cache.get_or_fetch(key(1), || None).is_none());
        assert_eq!(cache.entries.len(), 1);
        assert!(cache.entries.contains_key(&key(0)), "nothing evicted");
        assert!(!cache.entries.contains_key(&key(1)), "nothing cached");
        assert_eq!(cache.entries.order.len(), 1);
        assert_eq!(
            (cache.hits, cache.misses),
            (0, 1),
            "a refused fetch is neither a hit nor a miss"
        );
        let mut asked = false;
        assert!(
            cache
                .get_or_fetch(key(1), || {
                    asked = true;
                    None
                })
                .is_none()
        );
        assert!(asked, "an uncached key is fetched again");
        assert_eq!((cache.hits, cache.misses), (0, 1));
        cache.get_or_fetch(key(0), || Some(Outline::Missing));
        assert_eq!((cache.hits, cache.misses), (1, 1));
    }

    /// PingFang SC's `wght` axis index, and a handle on its `PingFangSC-Medium`
    /// face at `wght`'s normalized coordinate `normalized`.
    #[cfg(target_os = "macos")]
    fn pingfang_at(font: &peniko::FontData, normalized: i16) -> FontHandle {
        let (wght, _) = weight_axis(font);
        let mut coords = vec![0_i16; wght + 1];
        coords[wght] = normalized;
        FontHandle::new(font.clone())
            .with_normalized_coords(&coords)
            .with_identity(Some(Arc::from("PingFangSC-Medium")), false)
    }

    /// A read-back that contradicts the values asked for refuses the
    /// instance: counted once, warned once, its glyphs unavailable, nothing
    /// cached under its key, and the default instance still drawn.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_forced_read_back_mismatch_refuses_the_instance_without_caching() {
        let Some(font) = system_pingfang_sc() else {
            println!("skipped: PingFangUI.ttc is not installed");
            return;
        };
        let name = Some(Arc::from("PingFangSC-Medium"));
        let heavy = pingfang_at(&font, 3276);
        let mut outlines = HvglOutlines::default();
        let warned = REFUSAL_WARNINGS.get();
        READ_BACK_SKEW.set(true);
        for _ in 0..3 {
            assert!(matches!(
                outlines.outline(&heavy, 289),
                GlyphOutline::Unavailable
            ));
        }
        READ_BACK_SKEW.set(false);
        assert_eq!(outlines.variation_mismatches(), 1, "counted once");
        assert_eq!(REFUSAL_WARNINGS.get() - warned, 1, "warned once");
        assert_eq!(outlines.variation_unverified(), 0);
        assert_eq!(
            (outlines.outline_hits(), outlines.outline_misses()),
            (0, 0),
            "a refused fetch is neither a hit nor a miss"
        );
        assert_eq!(outlines.cached_outlines(), 0, "nothing cached");
        let face = outlines.faces.open.newest_mut().expect("the face is open");
        assert!(face.instances.is_empty(), "no instance kept");
        assert_eq!(face.refused.len(), 1);
        assert_eq!(
            outlines.bytes_mismatches() + outlines.identity_mismatches(),
            0
        );
        let default = FontHandle::new(font.clone()).with_identity(name, false);
        assert!(matches!(
            outlines.outline(&default, 289),
            GlyphOutline::Path { .. }
        ));
        assert!(
            matches!(outlines.outline(&heavy, 289), GlyphOutline::Unavailable),
            "the refusal is remembered while the face is open"
        );
        assert_eq!(outlines.variation_mismatches(), 1);
        assert_eq!(outlines.cached_outlines(), 1, "the default instance only");
        // Without the forced refusal the same instance draws on a fresh provider.
        let mut fresh = HvglOutlines::default();
        assert!(matches!(
            fresh.outline(&heavy, 289),
            GlyphOutline::Path { .. }
        ));
        assert_eq!(fresh.variation_mismatches(), 0);
    }

    /// A copy whose read-back reports none of its axes contradicts nothing:
    /// the instance is drawn from it as before the read-back existed, counted
    /// once as unverified and warned about once, not refused.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_read_back_reporting_no_axis_draws_the_instance_unverified() {
        let Some(font) = system_pingfang_sc() else {
            println!("skipped: PingFangUI.ttc is not installed");
            return;
        };
        let heavy = pingfang_at(&font, 3276);
        let semibold = pingfang_at(&font, 2000);
        let mut outlines = HvglOutlines::default();
        let warned = UNVERIFIED_WARNINGS.get();
        READ_BACK_DROPPED.set(true);
        let drawn = (0..3)
            .map(|_| matches!(outlines.outline(&heavy, 289), GlyphOutline::Path { .. }))
            .collect::<Vec<_>>();
        let other = matches!(outlines.outline(&semibold, 289), GlyphOutline::Path { .. });
        READ_BACK_DROPPED.set(false);
        assert_eq!(drawn, [true; 3], "drawn from the copy");
        assert!(other, "a second unverified instance draws too");
        assert_eq!(
            outlines.variation_unverified(),
            2,
            "counted once per instance copied"
        );
        assert_eq!(
            UNVERIFIED_WARNINGS.get() - warned,
            1,
            "warned once per open face"
        );
        assert_eq!(outlines.variation_mismatches(), 0, "nothing refused");
        assert_eq!(outlines.cached_outlines(), 2, "one outline per instance");
        assert_eq!((outlines.outline_hits(), outlines.outline_misses()), (2, 2));
        let face = outlines.faces.open.newest_mut().expect("the face is open");
        assert_eq!(face.instances.len(), 2, "both copies kept");
        assert!(face.refused.is_empty());
    }

    /// More refused instances of one face than the face remembers warn once:
    /// a refusal the remembered set evicted is counted again when it is asked
    /// for again, but not warned about again.
    #[cfg(target_os = "macos")]
    #[test]
    fn many_refused_instances_of_one_face_warn_once() {
        let Some(font) = system_pingfang_sc() else {
            println!("skipped: PingFangUI.ttc is not installed");
            return;
        };
        let refused = MAX_INSTANCES_PER_FACE as u32 + 2;
        let instances: Vec<FontHandle> = (1..=refused)
            .map(|step| pingfang_at(&font, (step * 1000) as i16))
            .collect();
        let mut outlines = HvglOutlines::default();
        let warned = REFUSAL_WARNINGS.get();
        READ_BACK_SKEW.set(true);
        let unavailable = instances
            .iter()
            .chain(instances.first())
            .filter(|handle| matches!(outlines.outline(handle, 289), GlyphOutline::Unavailable))
            .count();
        READ_BACK_SKEW.set(false);
        assert_eq!(unavailable, instances.len() + 1);
        assert_eq!(
            outlines.variation_mismatches(),
            refused + 1,
            "the evicted first refusal counts again"
        );
        assert_eq!(
            REFUSAL_WARNINGS.get() - warned,
            1,
            "warned once per open face"
        );
        let face = outlines.faces.open.newest_mut().expect("the face is open");
        assert_eq!(face.refused.len(), MAX_INSTANCES_PER_FACE);
        assert!(face.refusal_warned);
    }
}
