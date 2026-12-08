//! [`AnimatedSize`]: a single-child box that animates its own width and/or
//! height between fixed extents, keeping its child mounted throughout.
//!
//! [`.width(..)`](AnimatedSizeView::width)/[`.height(..)`](AnimatedSizeView::height)
//! name a target extent per axis; an axis with none takes the child's size. The
//! first mount sits at the target; a later change animates from the current
//! extent, value-continuous mid-flight like [`AnimatedScale`](super::AnimatedScale),
//! on one `animated::ImplicitAnim` driver per animated axis.
//!
//! # Paint drives layout
//!
//! The extent advances in `paint` and is read in `layout`, so `paint` calls
//! [`PaintCtx::request_layout`] while an axis moves and whenever the extent
//! differs from the one `layout` last used: that catches the landing pass and
//! the `reduce_motion` snap, neither of which reports "animating". The child is
//! laid out tight to the extent (clamped into the incoming constraints) on
//! animated axes, so it reflows and the parent relayouts siblings every frame
//! (`docs/widgets/animation-and-time.md`).
//!
//! # Zero area
//!
//! At extent 0 the child stays mounted with its state, laid out at 0 and
//! clipped. While the box has zero area it takes no pointer input and is left
//! out of semantics and focus traversal.

use std::rc::Rc;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    InspectDetail, LayoutCtx, PaintCtx, PaintScene, PointerPhase, SemanticsCtx, View, Widget,
};
use frust_theme::Theme;
use kurbo::{Point, Rect, Size};

use super::animated::{ImplicitAnim, alignment_fraction, reduce_motion, resolve_spatial_timing};
use crate::authoring::ErasedCallback;
use crate::{Alignment, Timing};

/// A view-held `on_end` callback (erased to an [`ErasedCallback`] on build).
type OnEnd<State> = Rc<dyn Fn(&mut State)>;

/// A declarative animated-size box. See the [module docs](self).
pub struct AnimatedSizeView<State: 'static, V> {
    child: V,
    width: Option<f64>,
    height: Option<f64>,
    timing: Option<Timing>,
    clip: bool,
    alignment: Alignment,
    on_end: Option<OnEnd<State>>,
}

/// Wrap `child` in a box that animates toward the extents set with
/// [`.width(..)`](AnimatedSizeView::width)/[`.height(..)`](AnimatedSizeView::height)
/// — see the [module docs](self). With neither set it is a transparent wrapper.
pub fn animated_size<State: 'static, V: View<State>>(child: V) -> AnimatedSizeView<State, V> {
    AnimatedSizeView {
        child,
        width: None,
        height: None,
        timing: None,
        clip: true,
        alignment: Alignment::TOP_LEFT,
        on_end: None,
    }
}

/// PascalCase alias for [`animated_size`] (mirrors `AnimatedScale`/
/// `animated_scale`'s dual naming).
#[allow(non_snake_case)]
pub fn AnimatedSize<State: 'static, V: View<State>>(child: V) -> AnimatedSizeView<State, V> {
    animated_size(child)
}

/// A finite, non-negative extent; anything else reads as `0`.
fn sanitize(extent: f64) -> f64 {
    if extent.is_finite() {
        extent.max(0.0)
    } else {
        0.0
    }
}

impl<State: 'static, V: View<State>> AnimatedSizeView<State, V> {
    /// The target width in logical px. Unset, the width is the child's.
    pub fn width(mut self, width: f64) -> Self {
        self.width = Some(sanitize(width));
        self
    }

    /// The target height in logical px. Unset, the height is the child's.
    pub fn height(mut self, height: f64) -> Self {
        self.height = Some(sanitize(height));
        self
    }

    /// Override the default timing: the theme's `default_spatial` spring.
    /// Ignored under `reduce_motion`, which snaps.
    pub fn timing(mut self, timing: Timing) -> Self {
        self.timing = Some(timing);
        self
    }

    /// Clip the child to the animated box (default `true`).
    pub fn clip(mut self, clip: bool) -> Self {
        self.clip = clip;
        self
    }

    /// Where the child sits in the box when their sizes differ (default
    /// [`Alignment::TOP_LEFT`]).
    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Run `f` once each time a transition lands (a `reduce_motion` snap
    /// included). Delivered on the event pass after the landing paint, as
    /// `presence`'s `on_exited` is.
    ///
    /// A landed transition owes exactly one `on_end`, paid to the callback
    /// present when it is paid, and only from a pass that carries application
    /// state (the `Housekeeping` flush or a non-`Cancel` pointer event): a
    /// structural `Cancel` leaves it owed for a later pass.
    ///
    /// - A retarget before it is paid does not cancel it; the new transition
    ///   owes its own on landing.
    /// - A rebuild with a different `on_end` hands the owed one to the new
    ///   callback.
    /// - A rebuild with no `on_end` drops what is owed (there is no callback
    ///   to pay it to, and a later one must not receive a stale landing).
    /// - Removal delivers what is owed through a final callback.
    ///
    /// An axis that stops being animated mid-flight ends silently: no
    /// `on_end` for it, and the box takes the child's size there from the next
    /// layout. The other axis's `on_end` is unaffected.
    pub fn on_end(mut self, f: impl Fn(&mut State) + 'static) -> Self {
        self.on_end = Some(Rc::new(f));
        self
    }
}

/// One animated axis: its target, its driver and the extent `layout` last used.
struct AxisAnim {
    target: f64,
    anim: ImplicitAnim,
    laid: f64,
}

impl AxisAnim {
    /// Settled at `extent`: no animation on first mount.
    fn at(extent: f64) -> Self {
        Self {
            target: extent,
            anim: ImplicitAnim::new(extent),
            laid: extent,
        }
    }

    /// The extent right now: exactly the target once settled (the driver's
    /// lerp may leave residue), never negative (a spring may overshoot 0).
    fn extent(&self) -> f64 {
        let value = if self.anim.settled() {
            self.target
        } else {
            self.anim.value()
        };
        value.max(0.0)
    }

    fn retarget(&mut self, target: f64) {
        self.target = target;
        self.anim.set_target(target);
    }
}

/// Reconcile one axis with the view's new target; `current` is the box's
/// laid-out extent on that axis, where a newly animated axis starts from.
fn sync_axis(axis: &mut Option<AxisAnim>, target: Option<f64>, current: f64) -> ChangeFlags {
    match (axis.as_mut(), target) {
        (Some(state), Some(target)) if state.target != target => {
            state.retarget(target);
            ChangeFlags::PAINT
        }
        (Some(_), Some(_)) | (None, None) => ChangeFlags::NONE,
        (None, Some(target)) => {
            let mut state = AxisAnim::at(current);
            state.retarget(target);
            *axis = Some(state);
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (Some(_), None) => {
            *axis = None;
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
    }
}

/// The retained widget for an [`AnimatedSizeView`].
pub struct AnimatedSizeWidget {
    child: ChildPod,
    width: Option<AxisAnim>,
    height: Option<AxisAnim>,
    explicit_timing: Option<Timing>,
    clip: bool,
    alignment: Alignment,
    on_end: Option<ErasedCallback>,
    /// A transition has started and not yet landed.
    in_flight: bool,
    /// Landed transitions owing `on_end` to the next pass that carries state.
    end_owed: u32,
    /// The box size the last layout reported.
    size: Size,
}

impl AnimatedSizeWidget {
    /// The box's size as of the last layout.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Whether the box has no area, so nothing of the child is reachable.
    fn collapsed(&self) -> bool {
        self.size.width <= 0.0 || self.size.height <= 0.0
    }

    fn axes_mut(&mut self) -> impl Iterator<Item = &mut AxisAnim> {
        self.width.iter_mut().chain(self.height.iter_mut())
    }
}

impl<State: 'static, V: View<State>> View<State> for AnimatedSizeView<State, V> {
    type Element = AnimatedSizeWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> AnimatedSizeWidget {
        AnimatedSizeWidget {
            child: crate::authoring::build_child(&self.child, ctx),
            width: self.width.map(AxisAnim::at),
            height: self.height.map(AxisAnim::at),
            explicit_timing: self.timing,
            clip: self.clip,
            alignment: self.alignment,
            on_end: self.on_end.as_ref().map(crate::authoring::erase_callback),
            in_flight: false,
            end_owed: 0,
            size: Size::ZERO,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AnimatedSizeWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let current = element.size;
        let mut flags = sync_axis(&mut element.width, self.width, current.width);
        flags |= sync_axis(&mut element.height, self.height, current.height);
        if prev.timing != self.timing {
            element.explicit_timing = self.timing;
            flags |= ChangeFlags::PAINT;
        }
        if element.clip != self.clip {
            element.clip = self.clip;
            flags |= ChangeFlags::PAINT;
        }
        if element.alignment != self.alignment {
            element.alignment = self.alignment;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        element.on_end = self.on_end.as_ref().map(crate::authoring::erase_callback);
        if element.on_end.is_none() {
            element.end_owed = 0;
        }
        // An axis dropped mid-flight ends silently: nothing landed.
        if element.in_flight && element.axes_mut().all(|axis| axis.anim.settled()) {
            element.in_flight = false;
        }
        flags |= crate::authoring::rebuild_child(&prev.child, &self.child, &mut element.child, ctx);
        flags
    }

    fn teardown(&self, element: &mut AnimatedSizeWidget, ctx: &mut BuildCtx<'_>) {
        // Removal while `on_end` is owed: no application state is in scope
        // here, so it rides a final callback run after the diff.
        let owed = std::mem::take(&mut element.end_owed);
        if owed > 0
            && let Some(mut on_end) = element.on_end.take()
        {
            ctx.defer_final::<State>(move |e| {
                for _ in 0..owed {
                    on_end(e);
                }
                e.request_redraw();
            });
        }
        crate::authoring::teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for AnimatedSizeWidget {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    fn inspect_detail(&self) -> Option<InspectDetail> {
        self.clip.then_some(InspectDetail::Clip)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Each animated axis: the extent clamped into `bc`, which the child
        // is then laid out tight to.
        let fix = |axis: &mut AxisAnim, min: f64, max: f64| {
            axis.laid = axis.extent();
            axis.laid.max(min).min(max)
        };
        let (mut min, mut max) = (bc.min(), bc.max());
        let width = self.width.as_mut().map(|a| fix(a, min.width, max.width));
        let height = self.height.as_mut().map(|a| fix(a, min.height, max.height));
        if let Some(width) = width {
            (min.width, max.width) = (width, width);
        }
        if let Some(height) = height {
            (min.height, max.height) = (height, height);
        }
        let child = self.child.layout_child(ctx, &BoxConstraints::new(min, max));
        let size = bc.constrain(Size::new(
            width.unwrap_or(child.width),
            height.unwrap_or(child.height),
        ));
        self.child.set_origin(Point::new(
            (size.width - child.width) * alignment_fraction(self.alignment.x),
            (size.height - child.height) * alignment_fraction(self.alignment.y),
        ));
        self.size = size;
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let reduced = reduce_motion(theme);
        let timing = resolve_spatial_timing(theme, self.explicit_timing);
        let now = ctx.frame_time();
        let (mut animating, mut moved, mut started) = (false, false, false);
        for axis in self.axes_mut() {
            started |= !axis.anim.settled();
            if reduced {
                // Reduced motion snaps: no spatial ramp, no frame of its own.
                axis.anim.snap();
            } else {
                animating |= axis.anim.advance(now, timing);
            }
            moved |= axis.extent() != axis.laid;
        }
        // The extent is read in `layout`: a bare frame request would leave it
        // frozen on the intra-frame layout skip (module docs).
        if animating || moved {
            ctx.request_layout();
        }
        self.in_flight |= started;
        if self.in_flight && !animating && self.axes_mut().all(|axis| axis.anim.settled()) {
            self.in_flight = false;
            if self.on_end.is_some() {
                // Paint has no `&mut State`: owe `on_end` to the next frame's
                // Housekeeping flush, whose event pass delivers it.
                self.end_owed += 1;
                frust_core::mark_pending_result_flush();
                ctx.request_frame();
            }
        }

        let origin = ctx.origin();
        let size = ctx.size();
        if !self.clip {
            self.child.paint_child(ctx, scene);
            return;
        }
        if size.width <= 0.0 || size.height <= 0.0 {
            return;
        }
        scene.push_clip(origin, size);
        self.child.paint_child(ctx, scene);
        scene.pop_clip();
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if self.end_owed > 0 {
            // `on_end` recovers the application state, which a structural
            // `Cancel` (delivered over `()` by `cancel_pod`) does not carry:
            // pay only from `Housekeeping` or a non-`Cancel` pointer event.
            let carries_state = match event {
                InputEvent::Housekeeping => true,
                InputEvent::Pointer(p) => p.phase != PointerPhase::Cancel,
                _ => false,
            };
            if carries_state {
                let owed = std::mem::take(&mut self.end_owed);
                if let Some(on_end) = &mut self.on_end {
                    for _ in 0..owed {
                        on_end(ctx);
                    }
                    // The Housekeeping flush re-diffs right after its
                    // broadcast; any other event needs the redraw to rebuild
                    // what `on_end` changed.
                    if !matches!(event, InputEvent::Housekeeping) {
                        ctx.request_redraw();
                    }
                }
            } else {
                // Still owed: make sure a later pass comes to pay it.
                frust_core::mark_pending_result_flush();
                ctx.request_redraw();
            }
        }
        if !event.is_broadcast() && !event.is_focus_routed() {
            if self.collapsed() {
                // Nothing is reachable at zero area: end a capture the
                // collapse cut short, and route nothing.
                if self.child.is_active() {
                    crate::authoring::cancel_pod(&mut self.child);
                    self.child.set_active(false);
                }
                return EventResult::Ignored;
            }
            // A clipped box bounds a fresh contact, as `clip` does.
            if self.clip
                && !self.child.is_active()
                && !Rect::from_origin_size(Point::ZERO, self.size).contains(event.position())
            {
                return EventResult::Ignored;
            }
        }
        crate::authoring::route_event_single(&mut self.child, ctx, event)
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        if !self.collapsed() {
            visitor(&self.child);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Input parity: a zero-area child takes no input, so it publishes nothing.
        if !self.collapsed() {
            self.child.semantics_child(ctx);
        }
    }

    // Sizes and clips its child and paints nothing of its own.
    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(child);
}
