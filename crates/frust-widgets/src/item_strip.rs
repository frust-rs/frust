//! `item_strip`: a scroll surface over keyed items of unequal main-axis
//! extent, horizontal by default — a carousel of chips, tabs or thumbnails.
//!
//! Every item is laid out at its own main-axis extent (tight to the cross
//! extent) and placed back to back with [`ItemStrip::gap`] between neighbours
//! and [`ItemStrip::insets`] at the ends. Each item carries a [`ChildKey`], so
//! [`ScrollController::scroll_to_item`] brings it into view at any
//! [`ItemAlignment`](crate::scroll_controller::ItemAlignment), and a keyed
//! reorder or insert keeps every surviving item's widget.
//!
//! [`ItemStrip::snap`] opts into [`SnapPoints`] physics over one offset per
//! item (the offset that aligns it, clamped to the range), so a release
//! settles with an item aligned. With snap on, a strip at rest stays on its
//! item across a resize or a keyed reorder: the layout jumps back to that
//! item's new aligned offset. [`ItemStrip::pad_ends`] pads the ends so the
//! first and last items can reach that alignment too.
//!
//! Like [`PageView`](crate::PageView), an [`ItemStrip`] composes
//! [`custom_scroll_view`] over one crate-private sliver rather than embedding
//! a bare scroll core, so the viewport's axis-aware nested-claim rule stays
//! intact: a horizontal strip inside a vertical list never holds a vertical
//! drag.
//!
//! v1 limits: eager children (no builder, no virtualisation), no settled-item
//! callback, no right-to-left reading order. Give the strip a bounded cross
//! extent: an unbounded one lays items out at zero cross extent, as the
//! viewport does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, ScrollAxis, SemanticsCtx, SliverConstraints, SliverGeometry,
    SliverWidget, View, Widget, any,
};
use kurbo::{Point, Size};

use crate::ChildKey;
use crate::physics::effect::OverscrollEffect;
use crate::physics::snap_points::{SnapOffsets, SnapPoints};
use crate::physics::{ScrollPhysics, default_overscroll_effect, default_physics};
use crate::scroll::ScrollInfo;
use crate::scroll_controller::{ItemAlignment, ScrollController};
use crate::scroll_core::{ScrollSurface, aligned_item_offset};
use crate::slivers::adapter::{axis_point, box_geometry, finite_extent};
use crate::viewport::{CustomScrollView, ViewportWidget, custom_scroll_view};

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
#[derive(Debug)]
struct StripLink {
    config: Cell<StripConfig>,
    geometry: RefCell<Option<Rc<RefCell<StripGeometry>>>>,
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
    };
    let link = Rc::new(StripLink {
        config: Cell::new(config),
        geometry: RefCell::new(None),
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

/// The retained widget for an [`ItemStrip`]: the viewport, held inline, plus
/// the snap offsets and the item the strip last rested on.
pub struct ItemStripWidget {
    viewport: ViewportWidget,
    geometry: Rc<RefCell<StripGeometry>>,
    snap: Option<ItemSnap>,
    offsets: SnapOffsets,
    /// Each item's aligned offset from the last layout (empty without snap).
    item_offsets: Vec<f64>,
    /// The geometry generation and viewport extent of the last layout.
    signature: Option<(u64, f64)>,
    /// The item whose snap offset was nearest the position at rest.
    rest_key: Option<ChildKey>,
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
        core.laid_out
            && !core.down_active
            && !core.scrolling
            && !core.settling
            && !core.is_flinging()
    }

    /// Recompute each item's aligned offset and rewrite the snap list.
    fn refresh_offsets(&mut self) {
        self.item_offsets.clear();
        if let Some(snap) = self.snap {
            let viewport = self.viewport.viewport_extent();
            let max = self.viewport.max_offset();
            let geometry = self.geometry.borrow();
            let align = |(&start, &extent): (&f64, &f64)| {
                aligned_item_offset(start, extent, viewport, max, snap.alignment())
            };
            let spans = geometry.starts.iter().zip(&geometry.extents);
            self.item_offsets.extend(spans.map(align));
        }
        self.offsets.set(self.item_offsets.iter().copied());
    }

    /// The rest item's new aligned offset, when the strip should jump back to
    /// it.
    fn re_anchor_target(&self) -> Option<f64> {
        self.snap?;
        let key = self.rest_key?;
        let index = self.geometry.borrow().keys.iter().position(|k| *k == key)?;
        let target = *self.item_offsets.get(index)?;
        ((target - self.viewport.offset()).abs() > 0.5).then_some(target)
    }

    /// At rest, remember the item whose snap offset is nearest the position.
    fn observe_rest(&mut self) {
        if !self.at_rest() {
            return;
        }
        let offset = self.viewport.offset();
        let nearest = self
            .item_offsets
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - offset).abs().total_cmp(&(b.1 - offset).abs()))
            .map(|(index, _)| index);
        self.rest_key = nearest.and_then(|index| self.geometry.borrow().keys.get(index).copied());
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
            geometry,
            snap: self.config.snap,
            offsets: SnapOffsets::new(),
            item_offsets: Vec::new(),
            signature: None,
            rest_key: None,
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
    /// at rest on its item when the geometry or the viewport extent changed —
    /// unless a queued controller command is about to decide the position.
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let pending = self.viewport.core().has_pending_commands();
        let mut size = self.viewport.layout(ctx, bc);
        self.refresh_offsets();
        let signature = (
            self.geometry.borrow().generation,
            self.viewport.viewport_extent(),
        );
        if self.signature != Some(signature)
            && !pending
            && self.at_rest()
            && let Some(target) = self.re_anchor_target()
        {
            self.viewport.apply_jump(target);
            size = self.viewport.layout(ctx, bc);
        }
        self.signature = Some(signature);
        self.observe_rest();
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.viewport.paint(ctx, scene);
        self.observe_rest();
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let result = self.viewport.event(ctx, event);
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

    /// Lay every item out at its own extent and `cross` across, place it along
    /// `axis` scrolled back by `scroll_offset`, and publish the geometry.
    /// Returns the run's total main-axis extent, pads included.
    fn lay_items(
        &mut self,
        ctx: &mut LayoutCtx,
        axis: ScrollAxis,
        viewport: f64,
        cross: f64,
        scroll_offset: f64,
    ) -> f64 {
        let bc = BoxConstraints::new(axis.size(0.0, cross), axis.size(f64::INFINITY, cross));
        let extents: Vec<f64> = self
            .children
            .iter_mut()
            .map(|pod| finite_extent(axis.main_extent(pod.layout_child(ctx, &bc))))
            .collect();
        let first = extents.first().copied().unwrap_or(0.0);
        let last = extents.last().copied().unwrap_or(0.0);
        let (lead, trail) = self.pads(viewport, first, last);
        let gap = self.config.gap;
        let mut starts = Vec::with_capacity(extents.len());
        let mut cursor = lead;
        for (pod, &extent) in self.children.iter_mut().zip(&extents) {
            starts.push(cursor);
            pod.set_origin(axis_point(axis, cursor - scroll_offset, 0.0));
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
        total
    }
}

impl Widget for StripSliverWidget {
    /// [`frust_core::InspectDetail::Clip`] while the item run is cut and clips its content.
    fn inspect_detail(&self) -> Option<frust_core::InspectDetail> {
        self.clip.then_some(frust_core::InspectDetail::Clip)
    }

    /// Outside a viewport the run is laid out unscrolled.
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let axis = self.config.axis;
        let max = bc.max();
        let cross = finite_extent(axis.cross_extent(max));
        let total = self.lay_items(ctx, axis, axis.main_extent(max), cross, 0.0);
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
    fn layout_sliver(&mut self, ctx: &mut LayoutCtx, sc: &SliverConstraints) -> SliverGeometry {
        let cross = finite_extent(sc.cross_axis_extent);
        self.config.axis = sc.axis;
        let total = self.lay_items(
            ctx,
            sc.axis,
            sc.viewport_main_axis_extent,
            cross,
            sc.scroll_offset,
        );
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

    use crate::test_support::{RecordingScene, leaf};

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
                controller: ScrollController::new(),
            }
        }

        fn view(&self) -> ItemStrip<()> {
            let axis = self.axis;
            let items: Vec<_> = self
                .order
                .borrow()
                .iter()
                .map(|&i| {
                    let size = axis.size(WIDTHS[i], 10.0);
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
            let w = self.widget();
            let axis = w.viewport.axis();
            let mut out = Vec::new();
            w.viewport.visit_children(&mut |sliver| {
                let boxed = (sliver.widget() as &dyn Any)
                    .downcast_ref::<Box<dyn Widget>>()
                    .expect("AnyView-erased sliver");
                let strip = (boxed.as_ref() as &dyn Any)
                    .downcast_ref::<StripSliverWidget>()
                    .expect("the strip sliver");
                for pod in &strip.children {
                    let at = along(axis, sliver.origin()) + along(axis, pod.origin());
                    out.push((at, pod.size()));
                }
            });
            out
        }
    }

    impl<V: View<()>> Rig<V> {
        fn new(
            logic: Box<dyn FnMut(&mut ()) -> V>,
            axis: ScrollAxis,
            theme: Option<frust_theme::Theme>,
        ) -> Self {
            let mut root = RenderRoot::new();
            if let Some(theme) = theme {
                root.set_theme(Box::new(theme));
            }
            let mut rig = Self {
                root,
                logic,
                axis,
                viewport: VIEWPORT,
                t: 0.0,
            };
            rig.frame(0.0);
            rig
        }

        fn frame(&mut self, dt_ms: f64) {
            self.t += dt_ms;
            self.root.rebuild(&mut self.logic, &mut ());
            self.root.layout(self.axis.size(self.viewport, CROSS));
            self.root.paint(&mut RecordingScene::default(), ft(self.t));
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
}
