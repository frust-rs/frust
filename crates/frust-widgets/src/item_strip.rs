//! `item_strip`: a scroll surface over keyed items of unequal main-axis
//! extent, horizontal by default — a carousel of chips, tabs or thumbnails.
//!
//! Every item is laid out at its own main-axis extent and placed back to
//! back with [`ItemStrip::gap`] between neighbours and [`ItemStrip::insets`]
//! at the ends. Each item carries a [`ChildKey`], so
//! [`ScrollController::scroll_to_item`] brings it into view at any
//! [`ItemAlignment`](crate::scroll_controller::ItemAlignment), and a keyed
//! reorder or insert keeps every surviving item's widget.
//!
//! [`ItemStrip::snap`] opts into [`SnapPoints`] physics over one offset per
//! item (the offset that aligns it, clamped to the range), so a release
//! settles with an item aligned. With snap on, a strip stays on its item
//! across a resize or a keyed reorder: the first layout at rest after the
//! change (one made mid-motion included) jumps back to that item's new
//! aligned offset. The item is the one an item command named, at the
//! command's alignment, until the user scrolls or an offset command moves
//! the strip; otherwise the item whose snap offset the strip rests on, at the
//! snap alignment. A rest off every snap offset — the tail of a long first or
//! last item, or a wheel stop — is kept where it is, clamped into the new
//! scroll range. [`ItemStrip::pad_ends`] pads the ends so
//! the first and last items can reach the snap alignment too.
//!
//! Like [`PageView`](crate::PageView), an [`ItemStrip`] composes
//! [`custom_scroll_view`] over one crate-private sliver rather than embedding
//! a bare scroll core, so the viewport's axis-aware nested-claim rule stays
//! intact: a horizontal strip inside a vertical list never holds a vertical
//! drag.
//!
//! v1 limits: eager children (no builder, no virtualisation), no settled-item
//! callback, no right-to-left reading order. The strip fills a finite cross
//! constraint and hugs its largest item under an unbounded one (a `Column`)
//! or, with [`ItemStrip::hug_cross`], a loose one.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, ScrollAxis, SemanticsCtx, SliverConstraints, SliverGeometry,
    SliverWidget, View, Widget, any,
};
use kurbo::{Point, Size};

use crate::ChildKey;
use crate::flex::CrossAxisAlignment;
use crate::physics::effect::OverscrollEffect;
use crate::physics::snap_points::{SnapOffsets, SnapPoints};
use crate::physics::{ScrollPhysics, default_overscroll_effect, default_physics};
use crate::scroll::ScrollInfo;
use crate::scroll_controller::{ItemAlignment, ScrollController};
use crate::scroll_core::{ITEM_SETTLE_TOLERANCE_PX, ScrollSurface, aligned_item_offset};
use crate::slivers::adapter::{axis_point, box_geometry, finite_extent, non_negative};
use crate::viewport::{CustomScrollView, ItemPlacement, ViewportWidget, custom_scroll_view};

/// Where [`ItemStrip::snap`] settles an item in the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemSnap {
    /// The item's leading edge on the viewport's leading edge.
    Start,
    /// The item's centre on the viewport's centre.
    Center,
    /// The item's trailing edge on the viewport's trailing edge.
    End,
}

impl ItemSnap {
    fn alignment(self) -> ItemAlignment {
        match self {
            ItemSnap::Start => ItemAlignment::Start,
            ItemSnap::Center => ItemAlignment::Center,
            ItemSnap::End => ItemAlignment::End,
        }
    }
}

/// What the strip sliver lays out with, written by the [`ItemStrip`]'s build
/// and rebuild before the sliver's own build or rebuild reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StripConfig {
    axis: ScrollAxis,
    gap: f64,
    leading: f64,
    trailing: f64,
    pad_ends: bool,
    snap: Option<ItemSnap>,
    hug_cross: bool,
    cross_alignment: CrossAxisAlignment,
}

/// Each item's key and content-space span from the last layout. The sliver is
/// the viewport's only child, so its space is the viewport's content space.
#[derive(Debug, Default)]
struct StripGeometry {
    keys: Vec<ChildKey>,
    starts: Vec<f64>,
    extents: Vec<f64>,
    /// Bumped whenever the keys, starts or extents change.
    generation: u64,
    /// The strip's cross extent the last sliver layout settled on.
    cross_extent: f64,
    /// How many times the sliver laid its items out.
    #[cfg(test)]
    layouts: usize,
}

impl StripGeometry {
    /// The `(start, extent)` of the first item keyed `key`.
    fn span_of(&self, key: ChildKey) -> Option<(f64, f64)> {
        let index = self.keys.iter().position(|k| *k == key)?;
        Some((self.starts[index], self.extents[index]))
    }
}

/// The channel between an [`ItemStrip`] and the sliver view inside its
/// viewport: the config flows down, the sliver widget's geometry handle up.
/// Both widgets hold the link of the view they were last built or rebuilt
/// from, so the wrapper's layout hands the sliver its cross bounds through it.
#[derive(Debug)]
struct StripLink {
    config: Cell<StripConfig>,
    geometry: RefCell<Option<Rc<RefCell<StripGeometry>>>>,
    /// The `(lo, hi)` cross extent the strip may settle on, written by every
    /// wrapper layout before the viewport lays the sliver out.
    cross_bounds: Cell<(f64, f64)>,
}

/// One keyed item of a strip.
struct StripChild<State: 'static> {
    key: ChildKey,
    // erasure: keep the sliver reconciles items of the caller's one view type as erased pods
    view: AnyView<State>,
}

/// A scroll surface over keyed items of unequal extent. See the
/// [module docs](self).
pub struct ItemStrip<State: 'static> {
    inner: CustomScrollView<State>,
    link: Rc<StripLink>,
    config: StripConfig,
    physics: Option<Rc<dyn ScrollPhysics>>,
    effect: OverscrollEffect,
}

/// A horizontal [`ItemStrip`] over `items`, each a `(key, view)` pair.
///
/// Keys must be unique within the strip: a duplicate `debug_assert!`s, and in
/// release the first item carrying a key is the one
/// [`ScrollController::scroll_to_item`] resolves. Every item is built eagerly.
///
/// ```
/// use frust_widgets::{ItemSnap, ItemStrip, item_strip, text};
/// let tags = ["rust", "ui", "mobile"];
/// let view: ItemStrip<()> = item_strip(tags.iter().map(|tag| (*tag, text(*tag))))
///     .gap(8.0)
///     .snap(ItemSnap::Center);
/// # let _ = view;
/// ```
pub fn item_strip<State: 'static, K: Into<ChildKey>, V: View<State>>(
    items: impl IntoIterator<Item = (K, V)>,
) -> ItemStrip<State> {
    let children: Vec<StripChild<State>> = items
        .into_iter()
        .map(|(key, view)| StripChild {
            key: key.into(),
            view: any(view),
        })
        .collect();
    debug_assert!(
        {
            let mut seen = std::collections::HashSet::new();
            children.iter().all(|child| seen.insert(child.key))
        },
        "item_strip keys must be unique; the first item carrying a key wins"
    );
    let config = StripConfig {
        axis: ScrollAxis::Horizontal,
        gap: 0.0,
        leading: 0.0,
        trailing: 0.0,
        pad_ends: false,
        snap: None,
        hug_cross: false,
        cross_alignment: CrossAxisAlignment::Stretch,
    };
    let link = Rc::new(StripLink {
        config: Cell::new(config),
        geometry: RefCell::new(None),
        cross_bounds: Cell::new((0.0, 0.0)),
    });
    let sliver = StripSliverView {
        children,
        link: Rc::clone(&link),
    };
    ItemStrip {
        inner: custom_scroll_view(sliver).axis(ScrollAxis::Horizontal),
        link,
        config,
        physics: None,
        effect: default_overscroll_effect(),
    }
}

impl<State: 'static> ItemStrip<State> {
    /// Scroll along `axis` — [`ScrollAxis::Horizontal`] by default.
    pub fn axis(mut self, axis: ScrollAxis) -> Self {
        self.config.axis = axis;
        self.inner = self.inner.axis(axis);
        self
    }

    /// The space between neighbouring items, in logical px (`0.0` unless
    /// set). A negative, NaN or infinite value is treated as `0.0`.
    pub fn gap(mut self, gap: f64) -> Self {
        self.config.gap = finite_extent(gap);
        self
    }

    /// Space before the first item and after the last, in logical px. A
    /// negative, NaN or infinite value is treated as `0.0`.
    pub fn insets(mut self, leading: f64, trailing: f64) -> Self {
        self.config.leading = finite_extent(leading);
        self.config.trailing = finite_extent(trailing);
        self
    }

    /// Whether the ends are padded so the first and last items can reach the
    /// snap alignment (centred when no snap is set); an inset larger than that
    /// pad wins. `false` by default.
    pub fn pad_ends(mut self, pad_ends: bool) -> Self {
        self.config.pad_ends = pad_ends;
        self
    }

    /// Settle every release with an item at `snap` — [`SnapPoints`] over one
    /// offset per item, chained to [`ItemStrip::physics`]. Off by default.
    pub fn snap(mut self, snap: ItemSnap) -> Self {
        self.config.snap = Some(snap);
        self
    }

    /// Size the cross axis to the largest item when the cross constraint is
    /// loose. `false` by default: a finite cross constraint is filled. An
    /// unbounded cross constraint always hugs, whatever this is set to. The
    /// hugged extent is clamped into the constraint's minimum and maximum.
    pub fn hug_cross(mut self, hug: bool) -> Self {
        self.config.hug_cross = hug;
        self
    }

    /// Where an item smaller than the strip's cross extent sits.
    /// [`CrossAxisAlignment::Stretch`] by default: every item is laid out
    /// tight at the strip's cross extent. Prefer `Start` or `Center` for a
    /// hugging strip of mixed-size items — under `Stretch` it lays each
    /// smaller item out twice per layout (measured, then stretched).
    pub fn cross_alignment(mut self, alignment: CrossAxisAlignment) -> Self {
        self.config.cross_alignment = alignment;
        self
    }

    /// The physics the strip scrolls with: the parent of the snap when
    /// [`ItemStrip::snap`] is set, the physics itself otherwise. The platform
    /// default unless set.
    pub fn physics(mut self, physics: impl ScrollPhysics + 'static) -> Self {
        self.physics = Some(Rc::new(physics));
        self
    }

    /// Select how past-edge pull is visualized — the
    /// [`CustomScrollView::overscroll_effect`] contract.
    pub fn overscroll_effect(mut self, effect: OverscrollEffect) -> Self {
        self.effect = effect;
        self.inner = self.inner.overscroll_effect(effect);
        self
    }

    /// Attach a [`ScrollController`] — the [`CustomScrollView::controller`]
    /// contract, with [`ScrollController::scroll_to_item`] resolved against
    /// the strip's keys.
    pub fn controller(mut self, controller: ScrollController) -> Self {
        self.inner = self.inner.controller(controller);
        self
    }

    /// Observe scroll position changes — the
    /// [`CustomScrollView::on_scroll`] contract.
    pub fn on_scroll<F: Fn(&mut State, ScrollInfo) + 'static>(mut self, callback: F) -> Self {
        self.inner = self.inner.on_scroll(callback);
        self
    }
}

/// What the re-anchor reconciles: the geometry generation and the viewport
/// extent. The extent is held by its bits, so a NaN extent still equals
/// itself and a strip at rest never asks for a layout every frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Signature {
    generation: u64,
    extent_bits: u64,
}

impl Signature {
    fn new(generation: u64, extent: f64) -> Self {
        Self {
            generation,
            extent_bits: extent.to_bits(),
        }
    }
}

/// The retained widget for an [`ItemStrip`]: the viewport, held inline, plus
/// the snap offsets and the item the strip last rested on.
pub struct ItemStripWidget {
    viewport: ViewportWidget,
    link: Rc<StripLink>,
    /// The cross bounds the last layout wrote into the link.
    cross_bounds: Option<(f64, f64)>,
    geometry: Rc<RefCell<StripGeometry>>,
    snap: Option<ItemSnap>,
    offsets: SnapOffsets,
    /// Each item's key and aligned offset in the geometry the re-anchor last
    /// reconciled (empty without snap). A rest is judged against these, so a
    /// motion that ends after a change it has not reconciled is read against
    /// the offsets it was aimed at.
    rest_points: Vec<(ChildKey, f64)>,
    /// The geometry generation and viewport extent the re-anchor last
    /// reconciled. A change seen while the strip moves stays unreconciled
    /// until the first layout at rest.
    signature: Option<Signature>,
    /// The item the strip rests on: the commanded item while `anchor` holds,
    /// else the item whose snap offset the position at rest was on, and
    /// `None` for a rest off every snap offset (a tail rest), which the
    /// re-anchor keeps where it is.
    rest_key: Option<ChildKey>,
    /// The item and alignment the last item command placed the strip at,
    /// until an offset command or the user moves the strip.
    anchor: Option<(ChildKey, ItemAlignment)>,
}

impl ItemStripWidget {
    /// The live scroll offset.
    pub fn offset(&self) -> f64 {
        self.viewport.offset()
    }

    /// The largest in-range scroll offset.
    pub fn max_offset(&self) -> f64 {
        self.viewport.max_offset()
    }

    /// The content-space `(start, extent)` along the scroll axis of the item
    /// keyed `key` from the last layout, or `None` for a key no item carries.
    pub fn item_span(&self, key: ChildKey) -> Option<(f64, f64)> {
        self.geometry.borrow().span_of(key)
    }

    /// The snap offsets from the last layout, ascending and merged (empty
    /// without [`ItemStrip::snap`]).
    pub fn snap_offsets(&self) -> Vec<f64> {
        self.offsets.get()
    }

    /// Point the viewport's item resolver at the geometry and install the
    /// effective physics.
    fn attach(&mut self, physics: Option<&Rc<dyn ScrollPhysics>>, effect: OverscrollEffect) {
        let geometry = Rc::clone(&self.geometry);
        self.viewport
            .set_item_resolver(Some(Rc::new(move |key| geometry.borrow().span_of(key))));
        let parent = physics.cloned().unwrap_or_else(default_physics);
        let effective: Rc<dyn ScrollPhysics> = match self.snap {
            Some(_) => Rc::new(SnapPoints::new(self.offsets.clone()).chain_shared(parent)),
            None => parent,
        };
        self.viewport.core_mut().install(Some(&effective), effect);
    }

    /// Whether nothing moves the surface or can still move it.
    fn at_rest(&self) -> bool {
        let core = self.viewport.core();
        core.laid_out && !core.down_active && !core.scrolling && !self.in_motion()
    }

    /// Whether post-release motion — an edge settle or a simulation — is
    /// carrying the surface.
    fn in_motion(&self) -> bool {
        let core = self.viewport.core();
        core.settling || core.is_flinging()
    }

    /// Rewrite the snap list from the current geometry and return each item's
    /// key and aligned offset (empty without snap).
    fn refresh_offsets(&mut self) -> Vec<(ChildKey, f64)> {
        let mut points = Vec::new();
        if let Some(snap) = self.snap {
            let viewport = self.viewport.viewport_extent();
            let max = self.viewport.max_offset();
            let geometry = self.geometry.borrow();
            let align = |(&start, &extent): (&f64, &f64)| {
                aligned_item_offset(start, extent, viewport, max, snap.alignment())
            };
            let spans = geometry.starts.iter().zip(&geometry.extents);
            points.extend(geometry.keys.iter().copied().zip(spans.map(align)));
        }
        self.offsets.set(points.iter().map(|&(_, offset)| offset));
        points
    }

    /// The geometry generation and viewport extent right now.
    fn current_signature(&self) -> Signature {
        let generation = self.geometry.borrow().generation;
        Signature::new(generation, self.viewport.viewport_extent())
    }

    /// The rest item's new aligned offset, when the strip should jump back to
    /// it: at the commanded alignment while an item command's anchor holds,
    /// else at the snap alignment. `None` too for a strip resting on no item.
    fn re_anchor_target(&self) -> Option<f64> {
        let snap = self.snap?;
        let (key, alignment) = match self.anchor {
            Some(anchor) => anchor,
            None => (self.rest_key?, snap.alignment()),
        };
        let (start, extent) = self.geometry.borrow().span_of(key)?;
        let viewport = self.viewport.viewport_extent();
        let max = self.viewport.max_offset();
        let target = aligned_item_offset(start, extent, viewport, max, alignment);
        let off = (target - self.viewport.offset()).abs() > ITEM_SETTLE_TOLERANCE_PX;
        off.then_some(target)
    }

    /// Take what the viewport's last drained controller command decided: an
    /// item command anchors the strip on its item, an offset command frees it.
    fn take_placement(&mut self) {
        match self.viewport.take_placement() {
            Some(ItemPlacement::Item(key, alignment)) => self.anchor = Some((key, alignment)),
            Some(ItemPlacement::Offset) => self.anchor = None,
            None => {}
        }
    }

    /// At rest, remember the item the strip rests on: the anchored item while
    /// it is still in the strip, else the item whose reconciled snap offset
    /// the position is on (within [`ITEM_SETTLE_TOLERANCE_PX`]), else none — a
    /// tail rest past the last snap offset or before the first, or a wheel
    /// stop.
    fn observe_rest(&mut self) {
        if !self.at_rest() {
            return;
        }
        if let Some((key, _)) = self.anchor {
            if self.geometry.borrow().span_of(key).is_some() {
                self.rest_key = Some(key);
                return;
            }
            self.anchor = None;
        }
        let offset = self.viewport.offset();
        self.rest_key = self
            .rest_points
            .iter()
            .min_by(|a, b| (a.1 - offset).abs().total_cmp(&(b.1 - offset).abs()))
            .filter(|(_, at)| (at - offset).abs() <= ITEM_SETTLE_TOLERANCE_PX)
            .map(|&(key, _)| key);
    }

    /// Lay the viewport out at the strip's cross extent. A finite cross
    /// constraint is filled (unless [`ItemStrip::hug_cross`] and loose); an
    /// unbounded or hugged one gives the sliver `(lo, hi)` bounds to settle in.
    /// The viewport runs at the last settled extent and, only when the sliver
    /// settles elsewhere, once more at the new one — the sliver ignores the
    /// cross extent it is handed, so that second pass is a fixed point.
    fn layout_viewport(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let axis = self.link.config.get().axis;
        let c_min = finite_extent(axis.cross_extent(bc.min()));
        let c_max = non_negative(axis.cross_extent(bc.max()));
        let bounds = if c_max.is_finite() && (c_min == c_max || !self.link.config.get().hug_cross) {
            (c_max, c_max)
        } else {
            (c_min.min(c_max), c_max)
        };
        self.link.cross_bounds.set(bounds);
        if self.cross_bounds != Some(bounds) {
            // The bounds are not part of the sliver constraints: without this a
            // clean sliver pod skips its layout when only they changed.
            self.cross_bounds = Some(bounds);
            self.viewport.mark_slivers_layout_dirty();
        }
        let (lo, hi) = bounds;
        let guess = if lo == hi {
            hi
        } else {
            self.geometry.borrow().cross_extent.clamp(lo, hi)
        };
        let at = |cross: f64| {
            let (min, max) = (bc.min(), bc.max());
            BoxConstraints::new(
                axis.size(axis.main_extent(min), cross),
                axis.size(axis.main_extent(max), cross),
            )
        };
        let size = self.viewport.layout(ctx, &at(guess));
        let settled = self.geometry.borrow().cross_extent;
        if settled != guess {
            return self.viewport.layout(ctx, &at(settled));
        }
        size
    }
}

impl<State: 'static> View<State> for ItemStrip<State> {
    type Element = ItemStripWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ItemStripWidget {
        self.link.config.set(self.config);
        let viewport = self.inner.build(ctx);
        let geometry = self.link.geometry.borrow_mut().take().unwrap_or_default();
        let mut widget = ItemStripWidget {
            viewport,
            link: Rc::clone(&self.link),
            cross_bounds: None,
            geometry,
            snap: self.config.snap,
            offsets: SnapOffsets::new(),
            rest_points: Vec::new(),
            signature: None,
            rest_key: None,
            anchor: None,
        };
        widget.attach(self.physics.as_ref(), self.effect);
        widget
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ItemStripWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        self.link.config.set(self.config);
        element.link = Rc::clone(&self.link);
        let mut flags = self.inner.rebuild(&prev.inner, &mut element.viewport, ctx);
        if let Some(geometry) = self.link.geometry.borrow_mut().take() {
            element.geometry = geometry;
        }
        if element.snap != self.config.snap {
            element.snap = self.config.snap;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        element.attach(self.physics.as_ref(), self.effect);
        flags
    }

    fn teardown(&self, element: &mut ItemStripWidget, ctx: &mut BuildCtx<'_>) {
        self.inner.teardown(&mut element.viewport, ctx);
    }

    fn message(&self, element: &mut ItemStripWidget, state: &mut State) {
        self.inner.message(&mut element.viewport, state);
    }
}

impl Widget for ItemStripWidget {
    /// [`frust_core::InspectDetail::Clip`] from the inner viewport, which clips its content.
    fn inspect_detail(&self) -> Option<frust_core::InspectDetail> {
        self.viewport.inspect_detail()
    }

    /// Lay the viewport out, rewrite the snap offsets, and re-anchor a strip
    /// on its item once it is at rest after the geometry or the viewport
    /// extent changed — a change seen mid-motion waits for the first layout at
    /// rest — unless a queued controller command decides the position. A strip
    /// resting off every snap offset and free of an item command is left where
    /// it is, which the viewport's layout clamps into the new range.
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let pending = self.viewport.core().has_pending_commands();
        let mut size = self.layout_viewport(ctx, bc);
        self.take_placement();
        let points = self.refresh_offsets();
        let signature = self.current_signature();
        let reconcile = !pending && self.at_rest();
        if self.signature != Some(signature) && (pending || reconcile) {
            if reconcile && let Some(target) = self.re_anchor_target() {
                self.viewport.apply_jump(target);
                size = self.layout_viewport(ctx, bc);
                self.take_placement();
            }
            self.signature = Some(signature);
        }
        if self.signature == Some(signature) {
            self.rest_points = points;
        }
        self.observe_rest();
        size
    }

    /// Paint, and ask for the layout that reconciles a change the strip saw
    /// while it moved, once the motion has ended.
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.viewport.paint(ctx, scene);
        self.take_placement();
        self.observe_rest();
        if self.at_rest() && self.signature != Some(self.current_signature()) {
            ctx.request_layout();
        }
    }

    /// Route the event; one that scrolls the strip, or stops its motion,
    /// frees it from the last item command's anchor.
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let (offset, was_moving) = (self.viewport.offset(), self.in_motion());
        let result = self.viewport.event(ctx, event);
        let caught = was_moving && !self.in_motion();
        if self.viewport.core().scrolling || self.viewport.offset() != offset || caught {
            self.anchor = None;
        }
        self.take_placement();
        self.observe_rest();
        result
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.viewport.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.viewport.visit_children(visitor);
    }

    fn is_focusable(&self) -> bool {
        self.viewport.is_focusable()
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.viewport.visit_focus_children(visitor);
    }
}

// --- The strip sliver --------------------------------------------------------

/// The sliver inside an [`ItemStrip`]'s viewport: the items, laid out at
/// their own extents with the gaps and end pads.
struct StripSliverView<State: 'static> {
    children: Vec<StripChild<State>>,
    link: Rc<StripLink>,
}

/// The retained widget for a [`StripSliverView`].
struct StripSliverWidget {
    children: Vec<ChildPod>,
    keys: Vec<ChildKey>,
    config: StripConfig,
    /// Where the cross bounds are read from at layout.
    link: Rc<StripLink>,
    geometry: Rc<RefCell<StripGeometry>>,
    /// The paint extent from the last layout — where item culling stops.
    paint_extent: f64,
    /// Whether the last layout cut the run, so paint clips it.
    clip: bool,
}

impl<State: 'static> View<State> for StripSliverView<State> {
    type Element = StripSliverWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> StripSliverWidget {
        let geometry = Rc::new(RefCell::new(StripGeometry::default()));
        *self.link.geometry.borrow_mut() = Some(Rc::clone(&geometry));
        StripSliverWidget {
            children: self
                .children
                .iter()
                .map(|child| crate::authoring::build_child(&child.view, ctx))
                .collect(),
            keys: self.children.iter().map(|child| child.key).collect(),
            config: self.link.config.get(),
            link: Rc::clone(&self.link),
            geometry,
            paint_extent: 0.0,
            clip: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut StripSliverWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        *self.link.geometry.borrow_mut() = Some(Rc::clone(&element.geometry));
        element.link = Rc::clone(&self.link);
        let mut flags = crate::authoring::rebuild_children(
            &prev.children,
            &self.children,
            &mut element.children,
            ctx,
            |child| &child.view,
            |child| Some(child.key),
        );
        let keys: Vec<ChildKey> = self.children.iter().map(|child| child.key).collect();
        let config = self.link.config.get();
        if element.keys != keys || element.config != config {
            element.keys = keys;
            element.config = config;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut StripSliverWidget, ctx: &mut BuildCtx<'_>) {
        for (child, pod) in self.children.iter().zip(element.children.iter_mut()) {
            crate::authoring::teardown_child(&child.view, pod, ctx);
        }
    }
}

impl StripSliverWidget {
    /// The leading and trailing pads for a `viewport`-long window, given the
    /// first and last items' extents.
    fn pads(&self, viewport: f64, first: f64, last: f64) -> (f64, f64) {
        let config = self.config;
        let (mut lead, mut trail) = (config.leading, config.trailing);
        if config.pad_ends && viewport.is_finite() && !self.children.is_empty() {
            match config.snap {
                None | Some(ItemSnap::Center) => {
                    lead = lead.max((viewport - first) / 2.0);
                    trail = trail.max((viewport - last) / 2.0);
                }
                Some(ItemSnap::Start) => trail = trail.max(viewport - last),
                Some(ItemSnap::End) => lead = lead.max(viewport - first),
            }
        }
        (lead.max(0.0), trail.max(0.0))
    }

    /// Lay every item out at its own main extent and settle the strip's cross
    /// extent `e` inside the link's `(lo, hi)` bounds: `hi` when they meet,
    /// else the largest item's cross extent clamped into them. Reads nothing
    /// of the incoming constraints across the axis, so a viewport pass at any
    /// cross extent settles the same.
    fn lay_cross(&mut self, ctx: &mut LayoutCtx, axis: ScrollAxis) -> f64 {
        let (lo, hi) = self.link.cross_bounds.get();
        let stretch = self.config.cross_alignment == CrossAxisAlignment::Stretch;
        let tight = |e: f64| BoxConstraints::new(axis.size(0.0, e), axis.size(f64::INFINITY, e));
        let loose = |e: f64| BoxConstraints::new(Size::ZERO, axis.size(f64::INFINITY, e));
        if lo == hi {
            let bc = if stretch { tight(hi) } else { loose(hi) };
            for pod in &mut self.children {
                pod.layout_child(ctx, &bc);
            }
            return hi;
        }
        let bc = loose(hi);
        let largest = self
            .children
            .iter_mut()
            .map(|pod| finite_extent(axis.cross_extent(pod.layout_child(ctx, &bc))))
            .fold(0.0, f64::max);
        let e = largest.clamp(lo, hi);
        if stretch {
            let bc = tight(e);
            for pod in &mut self.children {
                if finite_extent(axis.cross_extent(pod.size())) != e {
                    pod.layout_child(ctx, &bc);
                }
            }
        }
        e
    }

    /// Lay every item out (see [`StripSliverWidget::lay_cross`]), place it
    /// along `axis` scrolled back by `scroll_offset` and across per the cross
    /// alignment, and publish the geometry. Returns the run's total main-axis
    /// extent, pads included, and the cross extent.
    fn lay_items(
        &mut self,
        ctx: &mut LayoutCtx,
        axis: ScrollAxis,
        viewport: f64,
        scroll_offset: f64,
    ) -> (f64, f64) {
        let cross = self.lay_cross(ctx, axis);
        let extents: Vec<f64> = self
            .children
            .iter()
            .map(|pod| finite_extent(axis.main_extent(pod.size())))
            .collect();
        let first = extents.first().copied().unwrap_or(0.0);
        let last = extents.last().copied().unwrap_or(0.0);
        let (lead, trail) = self.pads(viewport, first, last);
        let gap = self.config.gap;
        let centre = self.config.cross_alignment == CrossAxisAlignment::Center;
        let mut starts = Vec::with_capacity(extents.len());
        let mut cursor = lead;
        for (pod, &extent) in self.children.iter_mut().zip(&extents) {
            starts.push(cursor);
            let across = if centre {
                (cross - finite_extent(axis.cross_extent(pod.size()))) / 2.0
            } else {
                0.0
            };
            pod.set_origin(axis_point(axis, cursor - scroll_offset, across));
            cursor += extent + gap;
        }
        let gaps = gap * extents.len().saturating_sub(1) as f64;
        let total = lead + extents.iter().sum::<f64>() + gaps + trail;
        let mut geometry = self.geometry.borrow_mut();
        if geometry.keys != self.keys || geometry.starts != starts || geometry.extents != extents {
            geometry.keys.clone_from(&self.keys);
            geometry.starts = starts;
            geometry.extents = extents;
            geometry.generation += 1;
        }
        geometry.cross_extent = cross;
        #[cfg(test)]
        {
            geometry.layouts += 1;
        }
        (total, cross)
    }
}

impl Widget for StripSliverWidget {
    /// [`frust_core::InspectDetail::Clip`] while the item run is cut and clips its content.
    fn inspect_detail(&self) -> Option<frust_core::InspectDetail> {
        self.clip.then_some(frust_core::InspectDetail::Clip)
    }

    /// Outside a viewport the run is laid out unscrolled, across as the link's
    /// cross bounds settle it.
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let axis = self.config.axis;
        let (total, cross) = self.lay_items(ctx, axis, axis.main_extent(bc.max()), 0.0);
        let size = bc.constrain(axis.size(total, cross));
        self.paint_extent = axis.main_extent(size);
        self.clip = total > self.paint_extent;
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        if self.clip {
            scene.push_clip(ctx.origin(), ctx.size());
        }
        let (axis, paint_extent) = (self.config.axis, self.paint_extent);
        for pod in &mut self.children {
            if overlaps(axis, pod, paint_extent) {
                pod.paint_child(ctx, scene);
            }
        }
        if self.clip {
            scene.pop_clip();
        }
    }

    /// The viewport only delivers a positional event inside this sliver's
    /// hit extent (or to a captured item), so the ordinary multi-child
    /// routing applies.
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        crate::authoring::route_event(&mut self.children, ctx, event)
    }

    /// The items on screen.
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        for pod in &self.children {
            if overlaps(self.config.axis, pod, self.paint_extent) {
                pod.semantics_child(ctx);
            }
        }
    }

    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        Some(self)
    }

    crate::authoring::visit_children!(children);
}

impl SliverWidget for StripSliverWidget {
    /// The cross extent comes from the link's bounds, never from
    /// `sc.cross_axis_extent`: the wrapper's settle pass relies on it.
    fn layout_sliver(&mut self, ctx: &mut LayoutCtx, sc: &SliverConstraints) -> SliverGeometry {
        self.config.axis = sc.axis;
        let (total, _) =
            self.lay_items(ctx, sc.axis, sc.viewport_main_axis_extent, sc.scroll_offset);
        let geometry = box_geometry(total, sc);
        self.paint_extent = geometry.paint_extent;
        self.clip = geometry.has_visual_overflow;
        geometry
    }
}

/// `point`'s component along `axis`.
fn along(axis: ScrollAxis, point: Point) -> f64 {
    match axis {
        ScrollAxis::Vertical => point.y,
        ScrollAxis::Horizontal => point.x,
    }
}

/// Whether `pod`, at its own extent, overlaps the painted region
/// `[0, paint_extent)` along `axis`.
fn overlaps(axis: ScrollAxis, pod: &ChildPod, paint_extent: f64) -> bool {
    let start = along(axis, pod.origin());
    start < paint_extent && start + axis.main_extent(pod.size()) > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::Any;

    use frust_core::{FrameTime, PointerButton, PointerEvent, PointerPhase, RenderRoot};

    use crate::test_support::{Leaf, RecordingScene, leaf};

    const WIDTHS: [f64; 6] = [60.0, 140.0, 90.0, 200.0, 50.0, 120.0];
    const VIEWPORT: f64 = 300.0;
    const CROSS: f64 = 48.0;

    fn ft(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    fn key(index: usize) -> ChildKey {
        ChildKey::new(index)
    }

    /// What a rig's strip is built with; `order` lists the items by index.
    #[derive(Clone)]
    struct Setup {
        axis: ScrollAxis,
        gap: f64,
        insets: (f64, f64),
        pad_ends: bool,
        snap: Option<ItemSnap>,
        order: Rc<RefCell<Vec<usize>>>,
        /// Each item's main-axis extent, by index; [`WIDTHS`] unless changed.
        widths: Rc<RefCell<Vec<f64>>>,
        controller: ScrollController,
    }

    impl Setup {
        /// Gap 10, no insets or end pads, centre snap, the six items in order.
        fn new() -> Self {
            Self {
                axis: ScrollAxis::Horizontal,
                gap: 10.0,
                insets: (0.0, 0.0),
                pad_ends: false,
                snap: Some(ItemSnap::Center),
                order: Rc::new(RefCell::new((0..WIDTHS.len()).collect())),
                widths: Rc::new(RefCell::new(WIDTHS.to_vec())),
                controller: ScrollController::new(),
            }
        }

        fn view(&self) -> ItemStrip<()> {
            let axis = self.axis;
            let widths = self.widths.borrow();
            let items: Vec<_> = self
                .order
                .borrow()
                .iter()
                .map(|&i| {
                    let size = axis.size(widths[i], 10.0);
                    (i, leaf(size.width, size.height))
                })
                .collect();
            let strip = item_strip(items)
                .axis(axis)
                .gap(self.gap)
                .insets(self.insets.0, self.insets.1)
                .pad_ends(self.pad_ends)
                .controller(self.controller.clone());
            match self.snap {
                Some(snap) => strip.snap(snap),
                None => strip,
            }
        }
    }

    /// A shell driving any root view through rebuild, layout and paint.
    struct Rig<V: View<()>> {
        root: RenderRoot<(), V>,
        logic: Box<dyn FnMut(&mut ()) -> V>,
        axis: ScrollAxis,
        viewport: f64,
        cross: f64,
        t: f64,
    }

    impl Rig<ItemStrip<()>> {
        fn strip(setup: &Setup) -> Self {
            Self::strip_themed(setup, None)
        }

        fn strip_themed(setup: &Setup, theme: Option<frust_theme::Theme>) -> Self {
            let s = setup.clone();
            Rig::new(Box::new(move |_: &mut ()| s.view()), setup.axis, theme)
        }

        fn widget(&self) -> &ItemStripWidget {
            let id = self.root.root_id().expect("root built");
            (self.root.tree().pod(id).expect("root pod").widget() as &dyn Any)
                .downcast_ref::<ItemStripWidget>()
                .expect("root is an ItemStripWidget")
        }

        fn offset(&self) -> f64 {
            self.widget().offset()
        }

        /// Item `index`'s centre along the axis, in viewport space.
        fn centre(&self, index: usize) -> f64 {
            let (start, extent) = self.widget().item_span(key(index)).expect("item");
            start - self.offset() + extent / 2.0
        }

        /// Each item's `(viewport-space start, size)`, in strip order.
        fn pods(&self) -> Vec<(f64, Size)> {
            let axis = self.widget().viewport.axis();
            let items = strip_items(self.widget());
            items
                .into_iter()
                .map(|(at, size)| (along(axis, at), size))
                .collect()
        }
    }

    /// Each item's `(viewport-space origin, size)` in `strip`, in strip order.
    fn strip_items(strip: &ItemStripWidget) -> Vec<(Point, Size)> {
        let mut out = Vec::new();
        strip.viewport.visit_children(&mut |sliver| {
            let boxed = (sliver.widget() as &dyn Any)
                .downcast_ref::<Box<dyn Widget>>()
                .expect("AnyView-erased sliver");
            let run = (boxed.as_ref() as &dyn Any)
                .downcast_ref::<StripSliverWidget>()
                .expect("the strip sliver");
            for pod in &run.children {
                out.push((sliver.origin() + pod.origin().to_vec2(), pod.size()));
            }
        });
        out
    }

    /// Call `f` on every [`ItemStripWidget`] in `widget`'s subtree.
    fn visit_strips(widget: &dyn Widget, f: &mut dyn FnMut(&ItemStripWidget)) {
        let any = widget as &dyn Any;
        if let Some(strip) = any.downcast_ref::<ItemStripWidget>() {
            f(strip);
        } else if let Some(boxed) = any.downcast_ref::<Box<dyn Widget>>() {
            visit_strips(boxed.as_ref(), f);
        } else {
            widget.visit_children(&mut |pod| visit_strips(pod.widget(), f));
        }
    }

    /// Whether `FRUST_LAYOUT_AUDIT` asks every rig to run the layout audit.
    fn audit_from_env() -> bool {
        std::env::var_os("FRUST_LAYOUT_AUDIT").is_some_and(|value| value != "0")
    }

    impl<V: View<()>> Rig<V> {
        fn new(
            logic: Box<dyn FnMut(&mut ()) -> V>,
            axis: ScrollAxis,
            theme: Option<frust_theme::Theme>,
        ) -> Self {
            Self::sized(logic, axis, theme, Size::new(VIEWPORT, CROSS))
        }

        /// A rig whose window is `window.width` along `axis` and
        /// `window.height` across it.
        fn sized(
            logic: Box<dyn FnMut(&mut ()) -> V>,
            axis: ScrollAxis,
            theme: Option<frust_theme::Theme>,
            window: Size,
        ) -> Self {
            let mut root = RenderRoot::new();
            if let Some(theme) = theme {
                root.set_theme(Box::new(theme));
            }
            root.set_layout_audit(audit_from_env());
            let mut rig = Self {
                root,
                logic,
                axis,
                viewport: window.width,
                cross: window.height,
                t: 0.0,
            };
            rig.frame(0.0);
            rig
        }

        fn frame(&mut self, dt_ms: f64) {
            self.t += dt_ms;
            self.root.rebuild(&mut self.logic, &mut ());
            self.root.layout(self.axis.size(self.viewport, self.cross));
            assert_eq!(self.root.layout_audit_mismatches(), 0, "layout audit");
            self.root.paint(&mut RecordingScene::default(), ft(self.t));
        }

        /// `f` applied to the first strip in the tree.
        fn with_strip<R>(&self, f: impl FnOnce(&ItemStripWidget) -> R) -> R {
            let id = self.root.root_id().expect("root built");
            let root = self.root.tree().pod(id).expect("root pod").widget();
            let (mut f, mut out) = (Some(f), None);
            visit_strips(root, &mut |strip| {
                if let Some(f) = f.take() {
                    out = Some(f(strip));
                }
            });
            out.expect("a strip in the tree")
        }

        /// The first strip's items, as [`strip_items`] reports them.
        fn items(&self) -> Vec<(Point, Size)> {
            self.with_strip(strip_items)
        }

        /// The window-space bounds of every node whose type name contains
        /// `needle`, in tree order.
        fn bounds(&self, needle: &str) -> Vec<kurbo::Rect> {
            let nodes = self.root.inspect();
            let found = nodes.iter().filter(|n| n.type_name.contains(needle));
            found.map(|n| n.bounds).collect()
        }

        /// The first strip's size.
        fn strip_size(&self) -> Size {
            self.bounds("ItemStripWidget")[0].size()
        }

        /// How many times the first strip's sliver laid its items out.
        fn sliver_layouts(&self) -> usize {
            self.with_strip(|strip| strip.geometry.borrow().layouts)
        }

        fn settle(&mut self) {
            for _ in 0..600 {
                self.frame(16.0);
            }
        }

        fn pointer(&mut self, phase: PointerPhase, main: f64) {
            self.root.event(
                &mut (),
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position: axis_point(self.axis, main, CROSS / 2.0),
                    button: PointerButton::Primary,
                }),
            );
        }

        /// Press at `from`, take the drag over past the slop, then move the
        /// finger back by `travel` px with `gap_ms` between samples, and
        /// release there.
        fn fling(&mut self, from: f64, travel: f64, gap_ms: f64) {
            self.pointer(PointerPhase::Down, from);
            self.frame(gap_ms);
            let taken = from - 20.0;
            self.pointer(PointerPhase::Move, taken);
            self.frame(gap_ms);
            for step in 1..=4 {
                self.pointer(PointerPhase::Move, taken - travel * step as f64 / 4.0);
                self.frame(gap_ms);
            }
            self.pointer(PointerPhase::Up, taken - travel);
        }

        fn root_offset(&self) -> f64 {
            let id = self.root.root_id().expect("root built");
            let widget = self.root.tree().pod(id).expect("root pod").widget() as &dyn Any;
            if let Some(strip) = widget.downcast_ref::<ItemStripWidget>() {
                strip.offset()
            } else {
                widget
                    .downcast_ref::<ViewportWidget>()
                    .expect("a strip or a viewport")
                    .offset()
            }
        }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.5
    }

    #[test]
    fn items_keep_their_own_extents_and_gaps() {
        let rig = Rig::strip(&Setup::new());
        let starts = [0.0, 70.0, 220.0, 320.0, 530.0, 590.0];
        for (i, (&start, &width)) in starts.iter().zip(&WIDTHS).enumerate() {
            assert_eq!(rig.widget().item_span(key(i)), Some((start, width)));
        }
        let pods = rig.pods();
        assert_eq!(pods.iter().map(|p| p.0).collect::<Vec<_>>(), starts);
        for (pod, &width) in pods.iter().zip(&WIDTHS) {
            assert_eq!(pod.1, Size::new(width, CROSS));
        }
        assert_eq!(rig.widget().max_offset(), 710.0 - VIEWPORT);
        assert_eq!(rig.widget().item_span(key(99)), None);
        assert_eq!(
            rig.widget().snap_offsets(),
            [0.0, 115.0, 270.0, 405.0, 410.0]
        );
    }

    #[test]
    fn scroll_to_item_center_centres_an_unequal_item() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        for (index, offset) in [(3, 270.0), (2, 115.0)] {
            setup
                .controller
                .scroll_to_item(key(index), ItemAlignment::Center, false);
            rig.frame(16.0);
            assert_eq!(rig.offset(), offset);
            assert!(near(rig.centre(index), VIEWPORT / 2.0), "item {index}");
            let pod = rig.pods()[index];
            assert!(near(pod.0 + pod.1.width / 2.0, VIEWPORT / 2.0));
        }
    }

    #[test]
    fn end_items_clamp_without_pad_ends_and_centre_with_it() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        setup
            .controller
            .scroll_to_item(key(5), ItemAlignment::Center, false);
        rig.frame(16.0);
        assert_eq!(rig.offset(), rig.widget().max_offset());
        assert!(rig.centre(5) > VIEWPORT / 2.0 + 50.0, "clamped at the end");
        setup
            .controller
            .scroll_to_item(key(0), ItemAlignment::Center, false);
        rig.frame(16.0);
        assert_eq!(rig.offset(), 0.0);
        assert!(
            rig.centre(0) < VIEWPORT / 2.0 - 50.0,
            "clamped at the start"
        );

        let padded = Setup {
            pad_ends: true,
            ..Setup::new()
        };
        let mut rig = Rig::strip(&padded);
        assert_eq!(rig.widget().item_span(key(0)), Some((120.0, 60.0)));
        assert_eq!(rig.widget().max_offset(), 620.0);
        for index in [5, 0] {
            padded
                .controller
                .scroll_to_item(key(index), ItemAlignment::Center, false);
            rig.frame(16.0);
            assert!(near(rig.centre(index), VIEWPORT / 2.0), "item {index}");
        }
    }

    #[test]
    fn insets_and_pad_ends_take_the_larger() {
        let span = |setup: Setup| {
            let rig = Rig::strip(&setup);
            let (first, _) = rig.widget().item_span(key(0)).expect("first");
            let (last, extent) = rig.widget().item_span(key(5)).expect("last");
            let total = rig.widget().max_offset() + VIEWPORT;
            (first, total - last - extent)
        };
        let with = |insets, pad_ends, snap| Setup {
            insets,
            pad_ends,
            snap,
            ..Setup::new()
        };
        let centre = Some(ItemSnap::Center);
        assert_eq!(span(with((200.0, 10.0), true, centre)), (200.0, 90.0));
        assert_eq!(span(with((50.0, 150.0), true, centre)), (120.0, 150.0));
        assert_eq!(span(with((50.0, 150.0), false, centre)), (50.0, 150.0));
        assert_eq!(span(with((0.0, 0.0), true, None)), (120.0, 90.0));
        assert_eq!(
            span(with((10.0, 0.0), true, Some(ItemSnap::Start))),
            (10.0, 180.0)
        );
        assert_eq!(
            span(with((0.0, 20.0), true, Some(ItemSnap::End))),
            (240.0, 20.0)
        );
        assert_eq!(span(with((-5.0, f64::NAN), true, None)), (120.0, 90.0));
    }

    #[test]
    fn a_slow_release_settles_on_the_nearest_item_centre() {
        let mut rig = Rig::strip(&Setup::new());
        rig.fling(250.0, 100.0, 2000.0);
        assert!(near(rig.offset(), 100.0), "dragged to {}", rig.offset());
        rig.settle();
        assert!(near(rig.offset(), 115.0), "settled at {}", rig.offset());
        assert!(near(rig.centre(2), VIEWPORT / 2.0));
    }

    #[test]
    fn a_fling_settles_centred_ahead_of_the_release() {
        let setup = Setup {
            pad_ends: true,
            ..Setup::new()
        };
        let mut rig = Rig::strip(&setup);
        rig.fling(250.0, 60.0, 8.0);
        let released = rig.offset();
        rig.settle();
        let rest = rig.offset();
        assert!(
            rest > released + 1.0,
            "released at {released}, rested at {rest}"
        );
        assert!(rig.widget().snap_offsets().iter().any(|&o| near(o, rest)));
        let centred = (0..WIDTHS.len()).any(|i| near(rig.centre(i), VIEWPORT / 2.0));
        assert!(centred, "an item sits centred at {rest}");
    }

    #[test]
    fn no_snap_leaves_the_parent_fling_untouched() {
        let setup = Setup {
            gap: 0.0,
            snap: None,
            ..Setup::new()
        };
        let mut strip = Rig::strip(&setup);
        assert!(strip.widget().snap_offsets().is_empty());
        let mut plain = Rig::new(
            Box::new(|_: &mut ()| {
                let leaves: Vec<_> = WIDTHS.iter().map(|&w| leaf(w, 10.0)).collect();
                custom_scroll_view(leaves).axis(ScrollAxis::Horizontal)
            }),
            ScrollAxis::Horizontal,
            None,
        );
        strip.fling(250.0, 40.0, 8.0);
        strip.settle();
        plain.fling(250.0, 40.0, 8.0);
        plain.settle();
        assert!(strip.root_offset() > 40.0, "the fling carried on");
        assert_eq!(strip.root_offset(), plain.root_offset());
    }

    #[test]
    fn an_animated_scroll_to_item_lands_on_a_snap_point() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        setup
            .controller
            .scroll_to_item(key(3), ItemAlignment::Center, true);
        rig.frame(16.0);
        rig.frame(16.0);
        assert!(setup.controller.is_animating());
        assert!(rig.offset() < 270.0);
        rig.settle();
        assert_eq!(rig.offset(), 270.0);
        assert!(rig.widget().snap_offsets().contains(&270.0));
        rig.settle();
        assert_eq!(rig.offset(), 270.0, "nothing re-settles it");
    }

    #[test]
    fn reduce_motion_jumps_scroll_to_item_but_not_the_release_settle() {
        let setup = Setup::new();
        let mut theme = frust_theme::Theme::neutral();
        theme.motion.reduce_motion = true;
        let mut rig = Rig::strip_themed(&setup, Some(theme));
        setup
            .controller
            .scroll_to_item(key(2), ItemAlignment::Center, true);
        rig.frame(16.0);
        assert_eq!(rig.offset(), 115.0);
        assert!(!setup.controller.is_animating());
        rig.fling(250.0, 140.0, 2000.0);
        rig.frame(16.0);
        rig.frame(16.0);
        assert!(rig.widget().viewport.is_flinging(), "the settle springs");
        assert!(!near(rig.offset(), 270.0));
        rig.settle();
        assert!(near(rig.offset(), 270.0), "settled at {}", rig.offset());
    }

    #[test]
    fn a_resize_at_rest_keeps_the_rest_item_centred() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        setup
            .controller
            .scroll_to_item(key(3), ItemAlignment::Center, false);
        rig.frame(16.0);
        assert_eq!(rig.offset(), 270.0);
        for viewport in [200.0, 400.0, 300.0] {
            rig.viewport = viewport;
            rig.frame(16.0);
            assert!(near(rig.centre(3), viewport / 2.0), "at {viewport}");
        }
        assert_eq!(rig.offset(), 270.0);
    }

    /// Start snap over one 400 px item: in the 300 px window the range is
    /// `[0, 100]` and the only snap offset is 0.
    fn one_long_item() -> Setup {
        Setup {
            gap: 0.0,
            snap: Some(ItemSnap::Start),
            order: Rc::new(RefCell::new(vec![0])),
            widths: Rc::new(RefCell::new(vec![400.0])),
            ..Setup::new()
        }
    }

    #[test]
    fn a_tail_rest_survives_a_resize() {
        let mut rig = Rig::strip(&one_long_item());
        assert_eq!(rig.widget().snap_offsets(), [0.0]);
        rig.fling(250.0, 80.0, 2000.0);
        rig.settle();
        assert!(near(rig.offset(), 80.0), "rested at {}", rig.offset());
        let rest = rig.offset();
        // The range grows to [0, 150]: the tail rest is kept as it is.
        rig.viewport = 250.0;
        rig.frame(16.0);
        assert_eq!(rig.offset(), rest, "viewport 250");
        // The range shrinks to [0, 50]: the rest is clamped into it, not
        // jumped back to the snap offset.
        rig.viewport = 350.0;
        rig.frame(16.0);
        assert_eq!(rig.offset(), 50.0, "viewport 350");
        rig.viewport = 300.0;
        rig.settle();
        assert_eq!(rig.offset(), 50.0, "viewport 300");
    }

    #[test]
    fn a_tail_rest_survives_a_resize_under_a_resting_finger() {
        let mut rig = Rig::strip(&one_long_item());
        rig.fling(250.0, 80.0, 2000.0);
        rig.settle();
        let rest = rig.offset();
        // The resize lands while a finger holds the strip, so the rest seen
        // at the lift is judged against the offsets from before it.
        rig.pointer(PointerPhase::Down, 150.0);
        rig.frame(16.0);
        rig.viewport = 250.0;
        rig.frame(16.0);
        rig.pointer(PointerPhase::Up, 150.0);
        rig.settle();
        assert_eq!(rig.offset(), rest);
    }

    #[test]
    fn a_snapped_rest_still_re_anchors_after_a_resize() {
        let mut rig = Rig::strip(&Setup::new());
        rig.fling(250.0, 100.0, 2000.0);
        rig.settle();
        assert!(near(rig.offset(), 115.0), "settled at {}", rig.offset());
        assert_eq!(rig.widget().anchor, None, "a release, not an item command");
        for viewport in [200.0, 400.0, 300.0] {
            rig.viewport = viewport;
            rig.frame(16.0);
            assert!(near(rig.centre(2), viewport / 2.0), "at {viewport}");
        }
        assert!(near(rig.offset(), 115.0));
    }

    #[test]
    fn a_wheel_scroll_clears_the_item_command_anchor() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        setup
            .controller
            .scroll_to_item(key(2), ItemAlignment::Start, false);
        rig.frame(16.0);
        assert_eq!(rig.offset(), 220.0);
        assert_eq!(rig.widget().anchor, Some((key(2), ItemAlignment::Start)));
        // 30 px on, between the snap offsets 115 and 270: a wheel step never
        // settles, so the strip rests where the wheel left it.
        rig.root.event(
            &mut (),
            &InputEvent::Scroll {
                position: Point::new(150.0, CROSS / 2.0),
                delta: frust_core::ScrollDelta::Pixels(30.0, 0.0),
            },
        );
        rig.frame(16.0);
        assert_eq!(rig.offset(), 250.0);
        assert_eq!(rig.widget().anchor, None);
        rig.viewport = 200.0;
        rig.frame(16.0);
        assert_eq!(rig.offset(), 250.0, "viewport resize");
        setup.widths.borrow_mut()[0] = 100.0;
        rig.settle();
        assert_eq!(rig.offset(), 250.0, "item resize");
    }

    #[test]
    fn a_non_finite_extent_signature_equals_itself() {
        // The viewport keeps its extent finite, so this pins the comparison
        // paint makes at rest: a NaN extent must not read as a change.
        assert_eq!(Signature::new(3, f64::NAN), Signature::new(3, f64::NAN));
        assert_eq!(
            Signature::new(3, f64::INFINITY),
            Signature::new(3, f64::INFINITY)
        );
        assert_ne!(Signature::new(3, 300.0), Signature::new(3, 200.0));
        assert_ne!(Signature::new(3, 300.0), Signature::new(4, 300.0));
    }

    #[test]
    fn a_keyed_reorder_follows_the_rest_item() {
        let setup = Setup {
            pad_ends: true,
            ..Setup::new()
        };
        let mut rig = Rig::strip(&setup);
        setup
            .controller
            .scroll_to_item(key(3), ItemAlignment::Center, false);
        rig.frame(16.0);
        assert_eq!(rig.offset(), 390.0);
        *setup.order.borrow_mut() = vec![2, 3, 0, 1, 4, 5];
        rig.frame(16.0);
        assert_eq!(rig.widget().item_span(key(3)), Some((205.0, 200.0)));
        assert_eq!(rig.offset(), 155.0);
        assert!(near(rig.centre(3), VIEWPORT / 2.0));
    }

    #[test]
    fn a_queued_scroll_to_item_wins_over_the_re_anchor() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        setup
            .controller
            .scroll_to_item(key(3), ItemAlignment::Center, false);
        rig.frame(16.0);
        rig.viewport = 200.0;
        setup
            .controller
            .scroll_to_item(key(2), ItemAlignment::Center, false);
        rig.frame(16.0);
        assert_eq!(rig.offset(), 165.0);
        assert!(near(rig.centre(2), 100.0));
        rig.settle();
        assert_eq!(rig.offset(), 165.0, "and item 2 is the rest item now");
        rig.viewport = 300.0;
        rig.frame(16.0);
        assert!(near(rig.centre(2), VIEWPORT / 2.0));
    }

    #[test]
    fn a_command_recorded_before_the_first_layout_centres_on_open() {
        let setup = Setup::new();
        setup
            .controller
            .scroll_to_item(key(3), ItemAlignment::Center, false);
        let rig = Rig::strip(&setup);
        assert_eq!(rig.offset(), 270.0);
        assert!(near(rig.centre(3), VIEWPORT / 2.0));
    }

    #[test]
    fn a_resize_during_a_fling_still_ends_on_a_snap_offset() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        rig.fling(250.0, 60.0, 8.0);
        rig.frame(16.0);
        rig.frame(16.0);
        assert!(
            rig.widget().viewport.is_flinging(),
            "the fling is in flight"
        );
        let before = rig.widget().snap_offsets();
        // Item 0 grows: every later item's snap offset moves on by 40 px.
        setup.widths.borrow_mut()[0] = 100.0;
        rig.frame(16.0);
        assert!(
            rig.widget().viewport.is_flinging(),
            "the change landed mid-flight"
        );
        let after = rig.widget().snap_offsets();
        assert_ne!(before, after);
        rig.settle();
        let rest = rig.offset();
        assert!(
            after.iter().any(|&o| near(o, rest)),
            "rested at {rest}, current offsets {after:?}"
        );
    }

    #[test]
    fn an_item_command_with_another_alignment_keeps_its_item_across_a_resize() {
        let setup = Setup::new();
        let mut rig = Rig::strip(&setup);
        // Item 2 at the start, 220: item 3's centre offset, 270, is nearer.
        setup
            .controller
            .scroll_to_item(key(2), ItemAlignment::Start, false);
        rig.frame(16.0);
        assert_eq!(rig.offset(), 220.0);
        rig.settle();
        assert_eq!(rig.offset(), 220.0, "nothing re-settles it");
        assert_eq!(rig.widget().rest_key, Some(key(2)));
        let lead = |rig: &Rig<ItemStrip<()>>| {
            let (start, _) = rig.widget().item_span(key(2)).expect("item 2");
            start - rig.offset()
        };
        rig.viewport = 200.0;
        rig.frame(16.0);
        assert!(
            near(lead(&rig), 0.0),
            "viewport resize: lead {}",
            lead(&rig)
        );
        setup.widths.borrow_mut()[0] = 100.0;
        rig.frame(16.0);
        assert_eq!(rig.offset(), 260.0);
        assert!(near(lead(&rig), 0.0), "item resize: lead {}", lead(&rig));
        assert_eq!(rig.widget().rest_key, Some(key(2)));
        // Once the user scrolls the strip, a release snaps it again.
        rig.fling(150.0, 30.0, 2000.0);
        rig.settle();
        let rest = rig.offset();
        let offsets = rig.widget().snap_offsets();
        assert!(offsets.iter().any(|&o| near(o, rest)), "rested at {rest}");
        assert_ne!(rig.widget().rest_key, Some(key(2)));
    }

    #[test]
    fn a_vertical_strip_snaps_along_y() {
        let setup = Setup {
            axis: ScrollAxis::Vertical,
            ..Setup::new()
        };
        let mut rig = Rig::strip(&setup);
        assert_eq!(rig.widget().viewport.axis(), ScrollAxis::Vertical);
        assert_eq!(rig.pods()[3].1, Size::new(CROSS, 200.0));
        rig.fling(250.0, 100.0, 2000.0);
        rig.settle();
        assert!(near(rig.offset(), 115.0), "settled at {}", rig.offset());
        assert!(near(rig.centre(2), VIEWPORT / 2.0));
    }

    /// A leaf that logs its tag each time it is built fresh.
    struct Tagged {
        tag: usize,
        builds: Rc<RefCell<Vec<usize>>>,
    }

    struct TaggedWidget;

    impl View<()> for Tagged {
        type Element = TaggedWidget;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> TaggedWidget {
            self.builds.borrow_mut().push(self.tag);
            TaggedWidget
        }

        fn rebuild(&self, _: &Self, _: &mut TaggedWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    impl Widget for TaggedWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(50.0, 10.0))
        }

        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    #[test]
    fn a_keyed_insert_preserves_child_state() {
        let builds = Rc::new(RefCell::new(Vec::new()));
        let order = Rc::new(RefCell::new(vec![0usize, 1, 2]));
        let mut rig = {
            let (builds, order) = (Rc::clone(&builds), Rc::clone(&order));
            Rig::new(
                Box::new(move |_: &mut ()| {
                    let items: Vec<_> = order
                        .borrow()
                        .iter()
                        .map(|&tag| {
                            let builds = Rc::clone(&builds);
                            (tag, Tagged { tag, builds })
                        })
                        .collect();
                    item_strip(items)
                }),
                ScrollAxis::Horizontal,
                None,
            )
        };
        assert_eq!(*builds.borrow(), [0, 1, 2]);
        *order.borrow_mut() = vec![9, 0, 1, 2];
        rig.frame(16.0);
        assert_eq!(*builds.borrow(), [0, 1, 2, 9], "only the new item is built");
        assert_eq!(rig.widget().item_span(key(9)), Some((0.0, 50.0)));
        assert_eq!(rig.widget().item_span(key(2)), Some((150.0, 50.0)));
    }

    // --- Cross-axis sizing ----------------------------------------------------

    /// Leaves 40 px along a horizontal strip at `heights`, keyed by index.
    fn tall(heights: &[f64]) -> Vec<(usize, Leaf)> {
        let leaves = heights.iter().enumerate();
        leaves.map(|(i, &h)| (i, leaf(40.0, h))).collect()
    }

    /// A rig over a horizontal root in a `width` x `height` window.
    fn window<V: View<()>>(
        width: f64,
        height: f64,
        logic: impl FnMut(&mut ()) -> V + 'static,
    ) -> Rig<V> {
        let window = Size::new(width, height);
        Rig::sized(Box::new(logic), ScrollAxis::Horizontal, None, window)
    }

    /// Each item's size, in strip order.
    fn sizes<V: View<()>>(rig: &Rig<V>) -> Vec<Size> {
        rig.items().into_iter().map(|(_, size)| size).collect()
    }

    /// Lays its child out under its own constraints, whatever it is given.
    struct Bounded<V> {
        min: Size,
        max: Size,
        child: V,
    }

    struct BoundedWidget {
        bc: BoxConstraints,
        child: ChildPod,
    }

    impl<V: View<()>> View<()> for Bounded<V> {
        type Element = BoundedWidget;

        fn build(&self, ctx: &mut BuildCtx<'_>) -> BoundedWidget {
            BoundedWidget {
                bc: BoxConstraints::new(self.min, self.max),
                child: crate::authoring::build_child(&self.child, ctx),
            }
        }

        fn rebuild(
            &self,
            prev: &Self,
            el: &mut BoundedWidget,
            ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            let mut flags =
                crate::authoring::rebuild_child(&prev.child, &self.child, &mut el.child, ctx);
            let bc = BoxConstraints::new(self.min, self.max);
            if el.bc != bc {
                el.bc = bc;
                flags |= ChangeFlags::LAYOUT;
            }
            flags
        }

        fn teardown(&self, el: &mut BoundedWidget, ctx: &mut BuildCtx<'_>) {
            crate::authoring::teardown_child(&self.child, &mut el.child, ctx);
        }
    }

    impl Widget for BoundedWidget {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            self.child.set_origin(Point::ZERO);
            bc.constrain(self.child.layout_child(ctx, &self.bc))
        }

        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            self.child.paint_child(ctx, scene);
        }

        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            crate::authoring::route_event_single(&mut self.child, ctx, event)
        }

        crate::authoring::visit_children!(child);
    }

    /// Text-like: as wide as allowed up to 400 px, as tall as `area` needs.
    struct Wrapping {
        area: f64,
    }

    struct WrappingWidget {
        area: f64,
    }

    impl View<()> for Wrapping {
        type Element = WrappingWidget;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> WrappingWidget {
            WrappingWidget { area: self.area }
        }

        fn rebuild(&self, _: &Self, _: &mut WrappingWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    impl Widget for WrappingWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            let width = bc.max().width.min(400.0);
            bc.constrain(Size::new(width, self.area / width))
        }

        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    /// A fixed-size leaf counting the pointer downs it receives.
    struct Tapper {
        size: Size,
        downs: Rc<Cell<u32>>,
    }

    struct TapperWidget {
        size: Size,
        downs: Rc<Cell<u32>>,
    }

    impl View<()> for Tapper {
        type Element = TapperWidget;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> TapperWidget {
            let downs = Rc::clone(&self.downs);
            TapperWidget {
                size: self.size,
                downs,
            }
        }

        fn rebuild(&self, _: &Self, _: &mut TapperWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    impl Widget for TapperWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(self.size)
        }

        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match event {
                InputEvent::Pointer(p) if matches!(p.phase, PointerPhase::Down) => {
                    self.downs.set(self.downs.get() + 1);
                    EventResult::Handled
                }
                _ => EventResult::Ignored,
            }
        }
    }

    #[test]
    fn loose_cross_fills_by_default() {
        let rig = window(300.0, 200.0, |_: &mut ()| item_strip(tall(&[30.0, 50.0])));
        assert_eq!(rig.strip_size(), Size::new(300.0, 200.0));
        assert_eq!(sizes(&rig), [Size::new(40.0, 200.0); 2]);
    }

    #[test]
    fn hug_cross_true_hugs_under_loose_cross() {
        let rig = window(300.0, 200.0, |_: &mut ()| {
            item_strip(tall(&[30.0, 50.0])).hug_cross(true)
        });
        assert_eq!(rig.strip_size(), Size::new(300.0, 50.0));
        assert_eq!(rig.with_strip(|s| s.geometry.borrow().cross_extent), 50.0);
    }

    #[test]
    fn hug_is_capped_at_loose_max() {
        let rig = window(300.0, 200.0, |_: &mut ()| {
            item_strip(tall(&[30.0, 250.0])).hug_cross(true)
        });
        assert_eq!(rig.strip_size(), Size::new(300.0, 200.0));
        assert_eq!(sizes(&rig), [Size::new(40.0, 200.0); 2]);
    }

    #[test]
    fn hug_respects_min_cross() {
        let rig = window(300.0, 200.0, |_: &mut ()| Bounded {
            min: Size::new(0.0, 80.0),
            max: Size::new(300.0, 200.0),
            child: item_strip(tall(&[30.0, 50.0])).hug_cross(true),
        });
        assert_eq!(rig.strip_size(), Size::new(300.0, 80.0));
        assert_eq!(sizes(&rig), [Size::new(40.0, 80.0); 2]);
    }

    #[test]
    fn empty_strip_hugs_to_zero() {
        let rig = window(300.0, 600.0, |_: &mut ()| {
            crate::Column((
                item_strip(Vec::<(usize, Leaf)>::new()),
                crate::SizedBox(Some(100.0), Some(20.0)),
            ))
        });
        assert_eq!(rig.strip_size(), Size::new(300.0, 0.0));
        assert_eq!(rig.with_strip(|s| s.max_offset()), 0.0);
        assert_eq!(rig.bounds("SizedBoxWidget")[0].y0, 0.0);
        let hugged = window(300.0, 200.0, |_: &mut ()| {
            item_strip(Vec::<(usize, Leaf)>::new()).hug_cross(true)
        });
        assert_eq!(hugged.strip_size(), Size::new(300.0, 0.0));
    }

    #[test]
    fn stretch_under_hug_tightens_shorter_children() {
        let rig = window(300.0, 200.0, |_: &mut ()| {
            item_strip(tall(&[30.0, 50.0, 20.0])).hug_cross(true)
        });
        assert_eq!(rig.strip_size().height, 50.0);
        assert_eq!(sizes(&rig), [Size::new(40.0, 50.0); 3]);
    }

    #[test]
    fn start_and_center_place_shorter_children() {
        let placed = |hug: bool, alignment: CrossAxisAlignment| {
            let rig = window(300.0, 200.0, move |_: &mut ()| {
                item_strip(tall(&[30.0, 50.0]))
                    .hug_cross(hug)
                    .cross_alignment(alignment)
            });
            let items = rig.items();
            let placed: Vec<(f64, f64)> = items.iter().map(|(at, s)| (at.y, s.height)).collect();
            (rig.strip_size().height, placed)
        };
        use CrossAxisAlignment::{Center, Start};
        assert_eq!(placed(true, Start), (50.0, vec![(0.0, 30.0), (0.0, 50.0)]));
        assert_eq!(
            placed(true, Center),
            (50.0, vec![(10.0, 30.0), (0.0, 50.0)])
        );
        assert_eq!(
            placed(false, Start),
            (200.0, vec![(0.0, 30.0), (0.0, 50.0)])
        );
        assert_eq!(
            placed(false, Center),
            (200.0, vec![(85.0, 30.0), (75.0, 50.0)])
        );
    }

    #[test]
    fn a_cross_alignment_rebuild_relays_the_items() {
        let alignment = Rc::new(Cell::new(CrossAxisAlignment::Start));
        let a = Rc::clone(&alignment);
        let mut rig = window(300.0, 200.0, move |_: &mut ()| {
            item_strip(tall(&[30.0, 50.0]))
                .hug_cross(true)
                .cross_alignment(a.get())
        });
        assert_eq!(rig.items()[0].0.y, 0.0);
        alignment.set(CrossAxisAlignment::Center);
        rig.frame(16.0);
        assert_eq!(rig.items()[0].0.y, 10.0);
    }

    /// A hugging strip over `heights` above a 20 px sibling, in a column.
    fn strip_over_sibling(
        heights: &Rc<RefCell<Vec<f64>>>,
        controller: &ScrollController,
    ) -> Rig<impl View<()>> {
        let (heights, controller) = (Rc::clone(heights), controller.clone());
        window(300.0, 600.0, move |_: &mut ()| {
            let items: Vec<_> = heights
                .borrow()
                .iter()
                .enumerate()
                .map(|(i, &h)| (i, leaf(WIDTHS[i], h)))
                .collect();
            crate::Column((
                item_strip(items).controller(controller.clone()),
                crate::SizedBox(Some(100.0), Some(20.0)),
            ))
        })
    }

    #[test]
    fn child_shrink_on_rebuild_shrinks_strip() {
        let heights = Rc::new(RefCell::new(vec![30.0, 70.0]));
        let mut rig = strip_over_sibling(&heights, &ScrollController::new());
        assert_eq!(rig.strip_size(), Size::new(300.0, 70.0));
        assert_eq!(rig.bounds("SizedBoxWidget")[0].y0, 70.0);
        heights.borrow_mut()[1] = 40.0;
        rig.frame(16.0);
        assert_eq!(rig.strip_size(), Size::new(300.0, 40.0));
        assert_eq!(rig.bounds("SizedBoxWidget")[0].y0, 40.0);
        assert_eq!(sizes(&rig), [Size::new(60.0, 40.0), Size::new(140.0, 40.0)]);
    }

    #[test]
    fn a_settle_pass_publishes_to_listeners_once() {
        let heights = Rc::new(RefCell::new(WIDTHS.iter().map(|_| 30.0).collect()));
        let controller = ScrollController::new();
        let mut rig = strip_over_sibling(&heights, &controller);
        let published = Rc::new(Cell::new(0u32));
        let count = Rc::clone(&published);
        let _subscription = controller.on_change(move |_| count.set(count.get() + 1));
        let before = rig.sliver_layouts();
        heights.borrow_mut()[2] = 60.0;
        controller.jump_to(50.0);
        rig.frame(16.0);
        assert!(rig.sliver_layouts() - before >= 2, "a settle frame");
        assert_eq!(rig.strip_size().height, 60.0);
        assert_eq!(controller.offset(), 50.0);
        assert_eq!(
            published.get(),
            1,
            "the settle pass republishes nothing new"
        );
    }

    #[test]
    fn hug_change_keeps_scroll_offset() {
        let hug = Rc::new(Cell::new(false));
        let controller = ScrollController::new();
        let (h, c) = (Rc::clone(&hug), controller.clone());
        let mut rig = window(300.0, 200.0, move |_: &mut ()| {
            let items = WIDTHS.iter().enumerate().map(|(i, &w)| (i, leaf(w, 30.0)));
            item_strip(items.collect::<Vec<_>>())
                .gap(10.0)
                .hug_cross(h.get())
                .controller(c.clone())
        });
        controller.jump_to(100.0);
        rig.frame(16.0);
        assert_eq!(rig.root_offset(), 100.0);
        for (hugging, height) in [(true, 30.0), (false, 200.0)] {
            hug.set(hugging);
            rig.frame(16.0);
            assert_eq!(rig.strip_size().height, height);
            assert_eq!(rig.root_offset(), 100.0, "hug {hugging}");
        }
    }

    #[test]
    fn bounds_change_remeasures_with_same_guess() {
        let max_width = Rc::new(Cell::new(200.0));
        let m = Rc::clone(&max_width);
        let mut rig = Rig::sized(
            Box::new(move |_: &mut ()| Bounded {
                min: Size::ZERO,
                max: Size::new(m.get(), 600.0),
                child: item_strip([
                    (0usize, Wrapping { area: 6000.0 }),
                    (1, Wrapping { area: 3000.0 }),
                ])
                .axis(ScrollAxis::Vertical)
                .hug_cross(true),
            }),
            ScrollAxis::Vertical,
            None,
            Size::new(600.0, 400.0),
        );
        assert_eq!(rig.strip_size(), Size::new(200.0, 600.0));
        let spans = |rig: &Rig<Bounded<ItemStrip<()>>>| {
            rig.with_strip(|s| [s.item_span(key(0)), s.item_span(key(1))])
        };
        assert_eq!(spans(&rig), [Some((0.0, 30.0)), Some((30.0, 15.0))]);
        // The last settled width, 200, is still inside the new bounds, so the
        // first viewport pass runs at an unchanged cross extent.
        max_width.set(300.0);
        rig.frame(16.0);
        assert_eq!(rig.strip_size(), Size::new(300.0, 600.0));
        assert_eq!(spans(&rig), [Some((0.0, 20.0)), Some((20.0, 10.0))]);
    }

    #[test]
    fn steady_state_lays_viewport_out_once() {
        let heights = Rc::new(RefCell::new(vec![30.0, 50.0]));
        let mut rig = strip_over_sibling(&heights, &ScrollController::new());
        rig.frame(16.0);
        let before = rig.sliver_layouts();
        rig.frame(16.0);
        assert!(
            rig.sliver_layouts() - before <= 1,
            "skipped (or audited once)"
        );
        rig.root.set_layout_skip(false);
        let before = rig.sliver_layouts();
        rig.frame(16.0);
        assert_eq!(
            rig.sliver_layouts() - before,
            1,
            "one viewport pass, forced"
        );
        assert_eq!(rig.strip_size(), Size::new(300.0, 50.0));
    }

    #[test]
    fn hit_test_covers_hugged_extent() {
        let downs = [Rc::new(Cell::new(0u32)), Rc::new(Cell::new(0u32))];
        let d = downs.clone();
        let mut rig = window(300.0, 600.0, move |_: &mut ()| {
            let tapper = |i: usize| Tapper {
                size: Size::new(40.0, 40.0),
                downs: Rc::clone(&d[i]),
            };
            crate::Column((
                item_strip([(0usize, tapper(0)), (1, tapper(1))]),
                crate::SizedBox(Some(100.0), Some(20.0)),
            ))
        });
        assert_eq!(rig.strip_size(), Size::new(300.0, 40.0));
        let mut tap = |at: Point| {
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                let event = PointerEvent {
                    phase,
                    position: at,
                    button: PointerButton::Primary,
                };
                rig.root.event(&mut (), &InputEvent::Pointer(event));
            }
            rig.frame(16.0);
        };
        tap(Point::new(20.0, 35.0));
        tap(Point::new(60.0, 5.0));
        tap(Point::new(20.0, 45.0));
        assert_eq!(downs.each_ref().map(|d| d.get()), [1, 1]);
    }
}
