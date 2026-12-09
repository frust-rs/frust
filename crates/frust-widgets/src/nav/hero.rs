//! Shared-element ("hero") transition wrapper: a transparent single-child
//! container that lets a [`navigator`](super::navigator) morph a tagged
//! element between two pages during a page transition.
//!
//! # How it works
//!
//! [`hero(tag, child)`](hero) wraps `child` and, on every paint, reports its
//! own absolute bounds under `tag` to whatever tagged-rect reporter the
//! navigator installed over the page
//! ([`PaintCtx::report_hero`](frust_core::PaintCtx::report_hero) — a no-op
//! returning [`HeroDirective::Normal`] the rest of the time, so a hero outside
//! a transition is a zero-cost transparent wrapper). When a transition is in
//! flight and the **same** tag is present on both the outgoing and incoming
//! page, the navigator hands one endpoint a [`HeroDirective::Morph`] (repaint
//! the child under a rect→rect transform onto the interpolated morph rect) and
//! the other a [`HeroDirective::Suppress`] (skip painting, so the element does
//! not also show at its rest position). The morph is painted by the hero on the
//! page drawn last (on top), keeping the overlay above both page layers whether
//! the transition is a push or a pop — see [`super::navigator`]'s
//! `paint_transition`.
//!
//! # Corner radius
//!
//! [`HeroView::corner_radius`] gives the hero a uniform corner radius. At rest
//! the child is clipped to a rounded rect of its own bounds. During a flight
//! the navigator interpolates the two endpoints' radii (an endpoint without
//! one counts as 0) alongside the rect, and the morph pushes the rounded clip
//! around the destination rect *outside* the rect→rect transform, so the
//! corners keep their logical size instead of stretching with the flight. A
//! radius of 0 paints exactly as an unrounded hero.
//!
//! `f64::INFINITY` is a capsule. Every radius is first resolved to its
//! *effective* radius for its own rect (capped at half the shorter side; 0 for
//! a non-positive or NaN value), so the scene only ever sees finite radii and a
//! flight interpolates what each endpoint actually renders.
//!
//! # Contract
//!
//! A hero is a *transparent* layout wrapper: it takes its child's size and
//! places it at the origin, forwards events and semantics to the child
//! unchanged, and never mutates app state. Heroes activate on any push/pop
//! transition where both pages carry the tag — no `Route`/`Router` change is
//! required.

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, HeroDirective,
    InputEvent, LayoutCtx, PaintCtx, PaintScene, SemanticsCtx, SliverConstraints, SliverGeometry,
    SliverWidget, View, Widget, any,
};
use kurbo::{Point, Rect, Size};

use super::transition::rect_to_rect;

/// A declarative shared-element wrapper. See the [module docs](self).
pub struct HeroView<State: 'static> {
    tag: String,
    radius: f64,
    child: AnyView<State>,
}

impl<State: 'static> HeroView<State> {
    /// Round the hero's corners by `radius` logical px (uniform; negative or
    /// NaN is 0; `f64::INFINITY` is a capsule): clipped at rest and
    /// interpolated across a flight.
    pub fn corner_radius(mut self, radius: f64) -> Self {
        self.radius = if radius > 0.0 { radius } else { 0.0 };
        self
    }
}

/// The radius `radius` renders with on `rect`: capped at half the shorter
/// side, 0 when non-positive, NaN or the rect is degenerate. Always finite.
pub(super) fn effective_radius(radius: f64, rect: Rect) -> f64 {
    let cap = rect.width().min(rect.height()) * 0.5;
    if radius > 0.0 && cap > 0.0 {
        radius.min(cap)
    } else {
        0.0
    }
}

/// Tag `child` as a shared element under `tag`, so a [`navigator`](super::navigator)
/// morphs it between two pages that both carry the same tag during a page
/// transition. Outside a transition this is a transparent wrapper.
pub fn hero<State: 'static, V: View<State>>(tag: impl Into<String>, child: V) -> HeroView<State> {
    HeroView {
        tag: tag.into(),
        radius: 0.0,
        child: any(child),
    }
}

/// The retained widget for a [`HeroView`].
pub struct HeroWidget {
    tag: String,
    radius: f64,
    child: ChildPod,
}

impl<State: 'static> View<State> for HeroView<State> {
    type Element = HeroWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> HeroWidget {
        HeroWidget {
            tag: self.tag.clone(),
            radius: self.radius,
            child: crate::authoring::build_child(&self.child, ctx),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut HeroWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.tag != self.tag {
            element.tag = self.tag.clone();
            // A tag change only affects which heroes match during a transition —
            // no relayout, just a repaint.
            flags |= ChangeFlags::PAINT;
        }
        if prev.radius.to_bits() != self.radius.to_bits() {
            element.radius = self.radius;
            // The radius is a paint-time clip only: repaint, no relayout.
            flags |= ChangeFlags::PAINT;
        }
        flags |= crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx);
        flags
    }

    fn teardown(&self, element: &mut HeroWidget, ctx: &mut BuildCtx<'_>) {
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for HeroWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Transparent wrapper: the hero is exactly its child, placed at the
        // origin — so the bounds it reports on paint are the child's own.
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let bounds = Rect::from_origin_size(ctx.origin(), ctx.size());
        let radius = effective_radius(self.radius, bounds);
        match ctx.report_hero_rounded(&self.tag, bounds, radius) {
            // Common case (no flight, or a tag on one side only): paint normally,
            // clipped to the hero's own rounded bounds when it has a radius.
            HeroDirective::Normal if radius > 0.0 => {
                scene.push_clip_rounded(bounds.origin(), bounds.size(), radius);
                self.child.paint_child(ctx, scene);
                scene.pop_clip();
            }
            HeroDirective::Normal => self.child.paint_child(ctx, scene),
            // This endpoint is being morphed by its counterpart on the other
            // page — do not also paint it at its rest position.
            HeroDirective::Suppress => {}
            // Paint the morph overlay: repaint the retained child subtree under
            // a transform mapping our own paint bounds onto the interpolated
            // destination rect (position + scale). A rounded clip goes around
            // `dest` first, outside the transform, so its radius is not scaled.
            HeroDirective::Morph { dest, radius, .. } => {
                let clipped = radius > 0.0;
                if clipped {
                    scene.push_clip_rounded(dest.origin(), dest.size(), radius);
                }
                scene.push_transform(rect_to_rect(bounds, dest));
                self.child.paint_child(ctx, scene);
                scene.pop_transform();
                if clipped {
                    scene.pop_clip();
                }
            }
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        crate::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Transparent wrapper: forward to the single child.
        self.child.semantics_child(ctx);
    }

    /// A hero is a sliver exactly when its child is. The sliver face is the hero
    /// itself, so the layout runs through the child pod and leaves it sized for
    /// this wrapper's own paint (the [`ComponentWidget`](frust_core::ComponentWidget)
    /// pattern).
    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        if self.child.is_sliver() {
            Some(self)
        } else {
            None
        }
    }

    // Reports and morphs its child and paints nothing of its own.
    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(child);
}

impl SliverWidget for HeroWidget {
    /// Pass-through, like [`Widget::layout`]: the child sits at the origin and
    /// receives `sc` unchanged, under the child pod's layout skip.
    fn layout_sliver(&mut self, ctx: &mut LayoutCtx, sc: &SliverConstraints) -> SliverGeometry {
        self.child.set_origin(Point::ZERO);
        // A viewport reaches this only through `ChildPod::layout_sliver_child`,
        // which asks `as_sliver` first, so `None` here means a caller invoked
        // `layout_sliver` on a wrapper whose `as_sliver` answered `None`: a
        // contract breach that fails in debug builds; release builds fall back
        // to an empty sliver.
        self.child.layout_sliver_child(ctx, sc).unwrap_or_else(|| {
            debug_assert!(
                false,
                "HeroWidget::layout_sliver called on a wrapper whose as_sliver answered None"
            );
            SliverGeometry::ZERO
        })
    }
}
