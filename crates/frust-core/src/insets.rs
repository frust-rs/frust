//! Window insets: Flutter's `ViewportMetrics` inset model in the framework core.
//!
//! The shell converts the platform's per-edge occlusion to logical px and pushes a
//! [`WindowInsets`] onto the render root; widgets read it through
//! [`LayoutCtx::window_insets`](crate::widget::LayoutCtx::window_insets). Values
//! are window-global, not relative to any widget's origin.
//!
//! A widget that pads by the safe area installs [`WindowInsets::consuming`] for its
//! subtree (Flutter's `MediaQuery.removePadding`), so nested self-insetting widgets
//! do not inset twice; an overlay entry carries its owner's consumed value along.
//! [`CornerInsets`], [`DisplayFeatures`] and [`VerticalBarEdge`] are never consumed.

/// The footprint of a system window control at one corner, in logical px; see
/// [`CornerInsets`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerInset {
    pub width: f64,
    pub height: f64,
}

impl CornerInset {
    /// No window control at this corner.
    pub const ZERO: CornerInset = CornerInset {
        width: 0.0,
        height: 0.0,
    };

    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// Window-control footprints at the four window corners, in logical px.
///
/// * Corners are physical (frust has no RTL layout; the shell resolves direction).
/// * Each value is how far a control protrudes past the safe-area rectangle:
///   `width` inward from its vertical edge, `height` from its horizontal edge, so
///   content starting at the safe-area top overlaps the corner iff `height > 0.0`.
/// * Never consumed or part of [`WindowInsets::padding`]; only iOS reports them (iPadOS 26+).
/// * Accepted gap: a bar not consuming the horizontal insets under-shifts for a
///   control on a notched edge (no platform draws one there).
/// * Accepted gap: content not spanning the window's left/right edges (a detail
///   pane, sheet or dialog) still gets window-wide values and would over-shift;
///   shipped bars expose `corner_shift(false)` as the opt-out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerInsets {
    pub top_left: CornerInset,
    pub top_right: CornerInset,
    pub bottom_left: CornerInset,
    pub bottom_right: CornerInset,
}

impl CornerInsets {
    /// No window control at any corner (the default).
    pub const ZERO: CornerInsets = CornerInsets {
        top_left: CornerInset::ZERO,
        top_right: CornerInset::ZERO,
        bottom_left: CornerInset::ZERO,
        bottom_right: CornerInset::ZERO,
    };

    pub const fn new(
        top_left: CornerInset,
        top_right: CornerInset,
        bottom_left: CornerInset,
        bottom_right: CornerInset,
    ) -> Self {
        Self {
            top_left,
            top_right,
            bottom_left,
            bottom_right,
        }
    }
}

/// Non-negative per-edge distances from the window edges, in logical px. The
/// platform occlusion model, distinct from `frust-widgets`' layout `EdgeInsets`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeInsets {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl EdgeInsets {
    /// No occlusion on any edge.
    pub const ZERO: EdgeInsets = EdgeInsets {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    pub fn new(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Per-edge maximum: how a shell merges several platform inset sources, as
    /// Flutter's engine merges system bars with the display cutout.
    #[must_use]
    pub fn max(self, other: EdgeInsets) -> EdgeInsets {
        EdgeInsets {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Per-edge `max(0.0, self - other)`.
    #[must_use]
    pub fn saturating_sub(self, other: EdgeInsets) -> EdgeInsets {
        EdgeInsets {
            left: (self.left - other.left).max(0.0),
            top: (self.top - other.top).max(0.0),
            right: (self.right - other.right).max(0.0),
            bottom: (self.bottom - other.bottom).max(0.0),
        }
    }
}

/// What a [`DisplayFeature`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayFeatureKind {
    /// A region that divides the window: a folding display's hinge area.
    Fold,
    /// A region that a hardware element or a system status area covers.
    Cutout,
}

/// How a half-open folding device divides the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldPosture {
    /// The fold runs horizontally: the screen halves are above and below it.
    Tabletop,
    /// The fold runs vertically: the screen halves are left and right of it.
    Book,
}

/// A region of the display that content should account for (Flutter's
/// `DisplayFeature`): a fold or a cutout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayFeature {
    /// The feature's rectangle in logical px, in window coordinates; it may
    /// extend past the window. Non-finite values are rejected by the shell
    /// before they reach this type, and a hand-built feature should not carry
    /// them (equality is by value).
    pub bounds: kurbo::Rect,
    /// Extra space the platform asks interactive content to keep clear around
    /// `bounds`.
    pub margins: EdgeInsets,
    pub kind: DisplayFeatureKind,
    /// Whether the feature currently affects layout: a fold is active only
    /// while the device is partially open.
    pub active: bool,
}

impl DisplayFeature {
    /// A feature with zero margins that is active.
    pub const fn new(bounds: kurbo::Rect, kind: DisplayFeatureKind) -> Self {
        Self {
            bounds,
            margins: EdgeInsets::ZERO,
            kind,
            active: true,
        }
    }

    /// This feature with `margins` as the space to keep clear around its bounds.
    #[must_use]
    pub fn with_margins(mut self, margins: EdgeInsets) -> Self {
        self.margins = margins;
        self
    }

    /// This feature with its `active` flag set to `active`.
    #[must_use]
    pub fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Whether `bounds` runs horizontally: at least as wide as it is tall, so a
    /// square counts as horizontal.
    ///
    /// A flat seamless fold may be zero-thick: a zero-height rect with positive
    /// width is horizontal, and a zero-width rect with positive height is
    /// vertical. A rect that is zero in both dimensions (a point) has no
    /// direction and returns `false`.
    pub fn is_horizontal(&self) -> bool {
        let (width, height) = (self.bounds.width(), self.bounds.height());
        width >= height && !(width == 0.0 && height == 0.0)
    }
}

/// Up to [`DisplayFeatures::MAX`] display features, stored inline (no heap
/// allocation) so [`WindowInsets`] stays `Copy`. Unused slots always hold one
/// canonical value, so equal contents compare equal.
#[derive(Clone, Copy, PartialEq)]
pub struct DisplayFeatures {
    items: [DisplayFeature; DisplayFeatures::MAX],
    len: usize,
}

impl DisplayFeatures {
    /// The most features kept; a platform reporting more is truncated.
    pub const MAX: usize = 4;

    const EMPTY_SLOT: DisplayFeature = DisplayFeature {
        bounds: kurbo::Rect::ZERO,
        margins: EdgeInsets::ZERO,
        kind: DisplayFeatureKind::Cutout,
        active: false,
    };

    /// No display features (the default).
    pub const EMPTY: DisplayFeatures = DisplayFeatures {
        items: [Self::EMPTY_SLOT; Self::MAX],
        len: 0,
    };

    /// The first [`MAX`](Self::MAX) of `features`; the rest are dropped.
    pub fn from_slice(features: &[DisplayFeature]) -> Self {
        let mut out = Self::EMPTY;
        let n = features.len().min(Self::MAX);
        out.items[..n].copy_from_slice(&features[..n]);
        out.len = n;
        out
    }

    /// How many features are held.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether no features are held.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The held features, in the order the platform reported them.
    pub fn as_slice(&self) -> &[DisplayFeature] {
        &self.items[..self.len]
    }

    /// An iterator over the held features.
    pub fn iter(&self) -> std::slice::Iter<'_, DisplayFeature> {
        self.as_slice().iter()
    }

    /// The first feature that is a [`Fold`](DisplayFeatureKind::Fold) and
    /// active.
    ///
    /// Values are passed through from the platform unchanged, including
    /// transitional values during a posture change, and `bounds` may lie partly
    /// or wholly outside the window: an app laying out around a fold should
    /// intersect the bounds with its own area.
    pub fn active_fold(&self) -> Option<DisplayFeature> {
        self.iter()
            .find(|f| f.kind == DisplayFeatureKind::Fold && f.active)
            .copied()
    }

    /// The first feature that is a [`Fold`](DisplayFeatureKind::Fold), active
    /// or not. Use [`active_fold`](Self::active_fold) to lay out around it.
    pub fn fold(&self) -> Option<DisplayFeature> {
        self.iter()
            .find(|f| f.kind == DisplayFeatureKind::Fold)
            .copied()
    }

    /// The posture of the [`active_fold`](Self::active_fold), or `None` without
    /// one: [`Tabletop`](FoldPosture::Tabletop) when that fold
    /// [is horizontal](DisplayFeature::is_horizontal), else
    /// [`Book`](FoldPosture::Book).
    pub fn posture(&self) -> Option<FoldPosture> {
        self.active_fold().map(|fold| {
            if fold.is_horizontal() {
                FoldPosture::Tabletop
            } else {
                FoldPosture::Book
            }
        })
    }

    /// The [`Cutout`](DisplayFeatureKind::Cutout) features, in the order the
    /// platform reported them.
    pub fn cutouts(&self) -> impl Iterator<Item = &DisplayFeature> {
        self.iter().filter(|f| f.kind == DisplayFeatureKind::Cutout)
    }
}

impl std::fmt::Debug for DisplayFeatures {
    /// Prints the used entries only, never the unused placeholder slots.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

impl Default for DisplayFeatures {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// The physical side on which the platform places its own vertical toolbars,
/// tab bars or status bar; [`None`](Self::None) when it uses horizontal bars
/// or has no such concept. A hint only: frust consumes nothing because of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerticalBarEdge {
    #[default]
    None,
    Left,
    Right,
}

/// The window's inset state, mirroring Flutter's `ViewportMetrics`; `Default` is
/// no occlusion.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowInsets {
    /// System-UI-occluded edges (status/navigation bars, cutout); never the IME.
    pub view_padding: EdgeInsets,
    /// Fully obscured edges: in practice the on-screen keyboard.
    pub view_insets: EdgeInsets,
    pub corner_insets: CornerInsets,
    /// Folds and cutouts, in window coordinates; never consumed. Values are
    /// passed through from the platform unchanged, including transitional values
    /// during a posture change, and a feature's `bounds` may lie partly or wholly
    /// outside the window: an app laying out around a fold should intersect the
    /// bounds with its own area.
    pub display_features: DisplayFeatures,
    /// Where the platform places its vertical bars; never consumed.
    pub vertical_bar_edge: VerticalBarEdge,
}

impl WindowInsets {
    /// From the two per-edge sets, with [`CornerInsets::ZERO`], no display
    /// features and [`VerticalBarEdge::None`].
    pub fn new(view_padding: EdgeInsets, view_insets: EdgeInsets) -> Self {
        Self {
            view_padding,
            view_insets,
            corner_insets: CornerInsets::ZERO,
            display_features: DisplayFeatures::EMPTY,
            vertical_bar_edge: VerticalBarEdge::None,
        }
    }

    #[must_use]
    pub fn with_corner_insets(mut self, corner_insets: CornerInsets) -> Self {
        self.corner_insets = corner_insets;
        self
    }

    /// These insets with `display_features` as the folds and cutouts.
    #[must_use]
    pub fn with_display_features(mut self, display_features: DisplayFeatures) -> Self {
        self.display_features = display_features;
        self
    }

    /// These insets with `vertical_bar_edge` as the platform's vertical-bar side.
    #[must_use]
    pub fn with_vertical_bar_edge(mut self, vertical_bar_edge: VerticalBarEdge) -> Self {
        self.vertical_bar_edge = vertical_bar_edge;
        self
    }

    /// The safe-area padding a `SafeArea` insets by: `view_padding - view_insets`
    /// per edge, saturating at zero (Flutter's formula). Never transported.
    pub fn padding(&self) -> EdgeInsets {
        self.view_padding.saturating_sub(self.view_insets)
    }

    /// These insets with [`padding`](Self::padding) consumed on each enabled edge:
    /// those edges then read zero padding, `view_insets` and corners are unchanged
    /// (the IME still reaches descendants), and repeating it is a no-op.
    #[must_use]
    pub fn consuming(self, left: bool, top: bool, right: bool, bottom: bool) -> WindowInsets {
        let padding = self.padding();
        let consume = |enabled: bool, view_padding: f64, padding: f64| {
            if enabled {
                (view_padding - padding).max(0.0)
            } else {
                view_padding
            }
        };
        WindowInsets {
            view_padding: EdgeInsets {
                left: consume(left, self.view_padding.left, padding.left),
                top: consume(top, self.view_padding.top, padding.top),
                right: consume(right, self.view_padding.right, padding.right),
                bottom: consume(bottom, self.view_padding.bottom, padding.bottom),
            },
            view_insets: self.view_insets,
            corner_insets: self.corner_insets,
            display_features: self.display_features,
            vertical_bar_edge: self.vertical_bar_edge,
        }
    }

    /// These insets as their scoped part (what [`consuming`](Self::consuming) may
    /// narrow) and their never-consumed part. The destructuring is exhaustive, so a
    /// new field must be sorted into one of the two before this compiles.
    pub(crate) fn split(&self) -> (ScopedInsets, UnscopedInsets) {
        let WindowInsets {
            view_padding,
            view_insets,
            corner_insets,
            display_features,
            vertical_bar_edge,
        } = *self;
        (
            ScopedInsets {
                view_padding,
                view_insets,
                corner_insets,
            },
            UnscopedInsets {
                display_features,
                vertical_bar_edge,
            },
        )
    }

    /// The scoped part alone (see [`WindowInsets::split`]).
    pub(crate) fn scoped(&self) -> ScopedInsets {
        ScopedInsets {
            view_padding: self.view_padding,
            view_insets: self.view_insets,
            corner_insets: self.corner_insets,
        }
    }

    /// Whether `other` carries the same never-consumed part as these insets.
    pub(crate) fn same_unscoped(&self, other: &WindowInsets) -> bool {
        self.vertical_bar_edge == other.vertical_bar_edge
            && self.display_features == other.display_features
    }

    /// Reassemble insets from the two parts [`WindowInsets::split`] returns.
    pub(crate) fn from_parts(scoped: ScopedInsets, unscoped: UnscopedInsets) -> Self {
        WindowInsets {
            view_padding: scoped.view_padding,
            view_insets: scoped.view_insets,
            corner_insets: scoped.corner_insets,
            display_features: unscoped.display_features,
            vertical_bar_edge: unscoped.vertical_bar_edge,
        }
    }
}

/// The part of [`WindowInsets`] a scope may narrow: the three fields
/// [`WindowInsets::consuming`] reads or rewrites (corners ride along unchanged
/// but have always been part of the per-pod skip key).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScopedInsets {
    pub(crate) view_padding: EdgeInsets,
    pub(crate) view_insets: EdgeInsets,
    pub(crate) corner_insets: CornerInsets,
}

/// The never-consumed part of [`WindowInsets`]: identical in every scope unless a
/// widget hands [`with_window_insets`](crate::widget::LayoutCtx::with_window_insets)
/// a value that changes it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct UnscopedInsets {
    pub(crate) display_features: DisplayFeatures,
    pub(crate) vertical_bar_edge: VerticalBarEdge,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_corners() -> CornerInsets {
        CornerInsets::new(
            CornerInset::new(0.0, 0.0),
            CornerInset::new(72.0, 24.0),
            CornerInset::new(1.0, 2.0),
            CornerInset::new(3.0, 4.0),
        )
    }

    #[test]
    fn corner_insets_default_is_zero() {
        assert_eq!(CornerInsets::default(), CornerInsets::ZERO);
        assert_eq!(CornerInset::default(), CornerInset::ZERO);
        assert_eq!(CornerInset::ZERO, CornerInset::new(0.0, 0.0));
    }

    #[test]
    fn window_insets_new_has_zero_corners() {
        let w = WindowInsets::new(EdgeInsets::new(0.0, 24.0, 0.0, 0.0), EdgeInsets::ZERO);
        assert_eq!(w.corner_insets, CornerInsets::ZERO);
        assert_eq!(WindowInsets::default().corner_insets, CornerInsets::ZERO);
    }

    #[test]
    fn with_corner_insets_sets_corners_and_keeps_padding() {
        let base = WindowInsets::new(
            EdgeInsets::new(0.0, 24.0, 0.0, 34.0),
            EdgeInsets::new(0.0, 0.0, 0.0, 10.0),
        );
        let with = base.with_corner_insets(sample_corners());
        assert_eq!(with.corner_insets, sample_corners());
        assert_eq!(with.padding(), base.padding());
        assert_eq!(with.view_padding, base.view_padding);
        assert_eq!(with.view_insets, base.view_insets);
    }

    #[test]
    fn consuming_leaves_corner_insets_untouched() {
        let w = WindowInsets::new(EdgeInsets::new(5.0, 24.0, 6.0, 34.0), EdgeInsets::ZERO)
            .with_corner_insets(sample_corners());
        let c = w.consuming(true, true, true, true);
        assert_eq!(c.corner_insets, sample_corners());
        assert_eq!(c.padding(), EdgeInsets::ZERO);
    }

    #[test]
    fn edge_insets_zero_is_all_zero() {
        assert_eq!(EdgeInsets::ZERO, EdgeInsets::new(0.0, 0.0, 0.0, 0.0));
        assert_eq!(EdgeInsets::ZERO, EdgeInsets::default());
    }

    #[test]
    fn edge_insets_max_is_per_edge() {
        let a = EdgeInsets::new(10.0, 0.0, 5.0, 30.0);
        let b = EdgeInsets::new(0.0, 24.0, 8.0, 20.0);
        assert_eq!(a.max(b), EdgeInsets::new(10.0, 24.0, 8.0, 30.0));
    }

    #[test]
    fn edge_insets_saturating_sub_clamps_to_zero() {
        let padding = EdgeInsets::new(10.0, 24.0, 10.0, 34.0);
        // The IME covers the whole bottom (and then some) but no other edge.
        let ime = EdgeInsets::new(0.0, 0.0, 0.0, 300.0);
        assert_eq!(
            padding.saturating_sub(ime),
            EdgeInsets::new(10.0, 24.0, 10.0, 0.0),
            "bottom clamps to 0, others untouched"
        );
    }

    #[test]
    fn window_insets_padding_is_flutter_formula() {
        // A phone with a 24px status bar / 34px home indicator and a keyboard up.
        let insets = WindowInsets::new(
            EdgeInsets::new(0.0, 24.0, 0.0, 34.0),
            EdgeInsets::new(0.0, 0.0, 0.0, 340.0),
        );
        // Bottom safe-area padding collapses to 0 while the IME is up (its 340px
        // overlaps the 34px home-indicator inset); the top status bar is intact.
        assert_eq!(insets.padding(), EdgeInsets::new(0.0, 24.0, 0.0, 0.0));
    }

    #[test]
    fn window_insets_default_is_zero_padding() {
        assert_eq!(WindowInsets::default().padding(), EdgeInsets::ZERO);
    }

    #[test]
    fn consuming_all_edges_zeroes_padding_and_keeps_view_insets() {
        let insets = WindowInsets::new(
            EdgeInsets::new(10.0, 20.0, 30.0, 40.0),
            EdgeInsets::new(0.0, 0.0, 0.0, 15.0),
        );
        let consumed = insets.consuming(true, true, true, true);
        assert_eq!(consumed.padding(), EdgeInsets::ZERO);
        // Bottom: padding was 40 - 15 = 25, so view_padding drops to 15 (the
        // part the IME already covers); the other edges drop to 0.
        assert_eq!(consumed.view_padding, EdgeInsets::new(0.0, 0.0, 0.0, 15.0));
        assert_eq!(consumed.view_insets, insets.view_insets);
    }

    #[test]
    fn consuming_bottom_only_leaves_other_edges_visible() {
        let insets = WindowInsets::new(EdgeInsets::new(10.0, 20.0, 30.0, 40.0), EdgeInsets::ZERO);
        let consumed = insets.consuming(false, false, false, true);
        assert_eq!(consumed.padding(), EdgeInsets::new(10.0, 20.0, 30.0, 0.0));
        assert_eq!(
            consumed.view_padding,
            EdgeInsets::new(10.0, 20.0, 30.0, 0.0)
        );
        assert_eq!(consumed.view_insets, EdgeInsets::ZERO);
    }

    #[test]
    fn consuming_an_ime_covered_edge_changes_nothing() {
        // The IME (300) fully covers the 40px bottom system inset, so that
        // edge's padding is already 0: consuming it leaves view_padding intact.
        let insets = WindowInsets::new(
            EdgeInsets::new(0.0, 24.0, 0.0, 40.0),
            EdgeInsets::new(0.0, 0.0, 0.0, 300.0),
        );
        assert_eq!(insets.padding().bottom, 0.0);
        let consumed = insets.consuming(false, false, false, true);
        assert_eq!(consumed, insets);
        assert_eq!(consumed.padding().bottom, 0.0);
        assert_eq!(consumed.view_insets.bottom, 300.0);
    }

    #[test]
    fn consuming_is_idempotent() {
        let insets = WindowInsets::new(
            EdgeInsets::new(10.0, 20.0, 30.0, 40.0),
            EdgeInsets::new(5.0, 0.0, 0.0, 60.0),
        );
        for edges in [
            (true, true, true, true),
            (true, false, true, false),
            (false, true, false, true),
            (false, false, false, false),
        ] {
            let (l, t, r, b) = edges;
            let once = insets.consuming(l, t, r, b);
            assert_eq!(once.consuming(l, t, r, b), once, "edges {edges:?}");
        }
        assert_eq!(insets.consuming(false, false, false, false), insets);
    }

    fn fold(active: bool) -> DisplayFeature {
        DisplayFeature::new(
            kurbo::Rect::new(400.0, 0.0, 412.0, 800.0),
            DisplayFeatureKind::Fold,
        )
        .with_active(active)
    }

    fn cutout() -> DisplayFeature {
        DisplayFeature::new(
            kurbo::Rect::new(0.0, 0.0, 100.0, 30.0),
            DisplayFeatureKind::Cutout,
        )
        .with_margins(EdgeInsets::new(1.0, 2.0, 3.0, 4.0))
    }

    #[test]
    fn display_features_default_is_empty_and_bar_edge_none() {
        let w = WindowInsets::default();
        assert!(w.display_features.is_empty());
        assert_eq!(w.display_features, DisplayFeatures::EMPTY);
        assert_eq!(w.vertical_bar_edge, VerticalBarEdge::None);
        let n = WindowInsets::new(EdgeInsets::ZERO, EdgeInsets::ZERO);
        assert_eq!(n, w);
    }

    #[test]
    fn from_slice_truncates_at_max_and_compares_equal() {
        let many = [fold(true); 6];
        let a = DisplayFeatures::from_slice(&many);
        assert_eq!(a.len(), DisplayFeatures::MAX);
        assert_eq!(a, DisplayFeatures::from_slice(&many));
        assert_eq!(
            a,
            DisplayFeatures::from_slice(&many[..DisplayFeatures::MAX])
        );
        let one = DisplayFeatures::from_slice(&[cutout()]);
        assert_eq!(one, DisplayFeatures::from_slice(&[cutout()]));
        assert_ne!(one, DisplayFeatures::EMPTY);
    }

    #[test]
    fn as_slice_round_trips() {
        let list = [cutout(), fold(false), fold(true)];
        let f = DisplayFeatures::from_slice(&list);
        assert_eq!(f.as_slice(), &list);
        assert_eq!(f.iter().count(), 3);
        assert_eq!(DisplayFeatures::EMPTY.as_slice(), &[]);
    }

    #[test]
    fn active_fold_ignores_inactive_folds_and_cutouts() {
        assert_eq!(DisplayFeatures::EMPTY.active_fold(), None);
        let none = DisplayFeatures::from_slice(&[cutout(), fold(false)]);
        assert_eq!(none.active_fold(), None);
        let some = DisplayFeatures::from_slice(&[cutout(), fold(false), fold(true)]);
        assert_eq!(some.active_fold(), Some(fold(true)));
    }

    #[test]
    fn display_features_debug_prints_used_entries_only() {
        assert_eq!(format!("{:?}", DisplayFeatures::EMPTY), "[]");
        let one = DisplayFeatures::from_slice(&[fold(true)]);
        assert_eq!(format!("{one:?}"), format!("[{:?}]", fold(true)));
        assert_eq!(format!("{one:?}").matches("DisplayFeature").count(), 1);
    }

    #[test]
    fn display_feature_builders_set_fields() {
        let f = DisplayFeature::new(kurbo::Rect::ZERO, DisplayFeatureKind::Fold);
        assert!(f.active);
        assert_eq!(f.margins, EdgeInsets::ZERO);
        assert!(!f.with_active(false).active);
    }

    #[test]
    fn display_builders_keep_padding_insets_and_corners() {
        let base = WindowInsets::new(
            EdgeInsets::new(0.0, 24.0, 0.0, 34.0),
            EdgeInsets::new(0.0, 0.0, 0.0, 10.0),
        )
        .with_corner_insets(sample_corners());
        let with = base
            .with_display_features(DisplayFeatures::from_slice(&[fold(true)]))
            .with_vertical_bar_edge(VerticalBarEdge::Left);
        assert_eq!(with.view_padding, base.view_padding);
        assert_eq!(with.view_insets, base.view_insets);
        assert_eq!(with.corner_insets, base.corner_insets);
        assert_eq!(with.vertical_bar_edge, VerticalBarEdge::Left);
        assert_eq!(with.display_features.len(), 1);
    }

    #[test]
    fn consuming_leaves_display_features_and_bar_edge_untouched() {
        let w = WindowInsets::new(EdgeInsets::new(5.0, 24.0, 6.0, 34.0), EdgeInsets::ZERO)
            .with_display_features(DisplayFeatures::from_slice(&[fold(true), cutout()]))
            .with_vertical_bar_edge(VerticalBarEdge::Right);
        let c = w.consuming(true, true, true, true);
        assert_eq!(c.display_features, w.display_features);
        assert_eq!(c.vertical_bar_edge, VerticalBarEdge::Right);
    }

    #[test]
    fn split_round_trips_and_same_unscoped_ignores_the_scoped_part() {
        let w = WindowInsets::new(EdgeInsets::new(5.0, 24.0, 6.0, 34.0), EdgeInsets::ZERO)
            .with_corner_insets(sample_corners())
            .with_display_features(DisplayFeatures::from_slice(&[fold(true)]))
            .with_vertical_bar_edge(VerticalBarEdge::Left);
        let (scoped, unscoped) = w.split();
        assert_eq!(scoped, w.scoped());
        assert_eq!(WindowInsets::from_parts(scoped, unscoped), w);
        assert_eq!(WindowInsets::default().split(), Default::default());

        assert!(w.same_unscoped(&w.consuming(true, true, true, true)));
        assert!(!w.same_unscoped(&w.with_vertical_bar_edge(VerticalBarEdge::Right)));
        assert!(!w.same_unscoped(&w.with_display_features(DisplayFeatures::EMPTY)));
    }

    fn fold_with(x1: f64, y1: f64) -> DisplayFeature {
        DisplayFeature::new(kurbo::Rect::new(0.0, 0.0, x1, y1), DisplayFeatureKind::Fold)
    }

    #[test]
    fn is_horizontal_covers_wide_tall_square_and_zero_thickness() {
        assert!(fold_with(800.0, 12.0).is_horizontal());
        assert!(!fold_with(12.0, 800.0).is_horizontal());
        assert!(fold_with(10.0, 10.0).is_horizontal());
        assert!(fold_with(800.0, 0.0).is_horizontal());
        assert!(!fold_with(0.0, 800.0).is_horizontal());
        assert!(!fold_with(0.0, 0.0).is_horizontal());
    }

    #[test]
    fn posture_is_none_without_an_active_fold() {
        assert_eq!(DisplayFeatures::EMPTY.posture(), None);
        let cutout_only = DisplayFeatures::from_slice(&[cutout()]);
        assert_eq!(cutout_only.posture(), None);
        let inactive = DisplayFeatures::from_slice(&[fold(false)]);
        assert_eq!(inactive.posture(), None);
    }

    #[test]
    fn posture_follows_the_active_fold_direction() {
        for (feature, posture) in [
            (fold_with(800.0, 12.0), FoldPosture::Tabletop),
            (fold_with(800.0, 0.0), FoldPosture::Tabletop),
            (fold_with(12.0, 800.0), FoldPosture::Book),
            (fold_with(0.0, 800.0), FoldPosture::Book),
        ] {
            let features = DisplayFeatures::from_slice(&[cutout(), feature]);
            assert_eq!(features.posture(), Some(posture), "{feature:?}");
        }
    }

    #[test]
    fn fold_returns_the_first_fold_even_when_inactive() {
        assert_eq!(DisplayFeatures::EMPTY.fold(), None);
        assert_eq!(DisplayFeatures::from_slice(&[cutout()]).fold(), None);
        let features = DisplayFeatures::from_slice(&[cutout(), fold(false), fold(true)]);
        assert_eq!(features.fold(), Some(fold(false)));
    }

    #[test]
    fn cutouts_skips_folds() {
        let features = DisplayFeatures::from_slice(&[fold(true), cutout(), fold(false), cutout()]);
        let cutouts: Vec<_> = features.cutouts().copied().collect();
        assert_eq!(cutouts, [cutout(), cutout()]);
        assert_eq!(DisplayFeatures::EMPTY.cutouts().count(), 0);
    }
}
