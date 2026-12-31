//! The widget-authoring toolkit: the shared child plumbing, event routing and
//! callback erasure every container/interactive widget is assembled from — the
//! surface for authoring widgets, and whole design systems, **outside this
//! crate**.
//!
//! A container (a `View`/`Widget` pair owning children) or an interactive leaf
//! (one reporting a press back into application state) needs three things
//! `frust-core` deliberately does not provide:
//!
//! - **Child plumbing**: [`build_child`]/[`rebuild_child`]/[`teardown_child`] for
//!   a single child — stored as its concrete view type, or as an [`AnyView`]
//!   when its type varies at runtime — and [`rebuild_children`] for a `Vec` of
//!   [`AnyView`]s (positional or [`ChildKey`]-keyed reconciliation, with the
//!   focus/capture retention rules a hand-rolled diff gets wrong).
//! - **Event routing**: [`route_event`] (multi-child containers, reverse paint
//!   order + capture/focus fast paths) and [`route_event_single`] (one-child
//!   wrappers).
//! - **Callback erasure**: [`erase_callback`]/[`erase_callback_arg`], turning a
//!   view-held `Rc<dyn Fn(&mut State)>` into the [`ErasedCallback`]/
//!   [`ErasedArgCallback`] adapter a non-generic widget holds, so the retained
//!   widget never becomes generic over the application-state type.
//! - **Child visitation**: [`visit_children!`] over [`VisitPods`], writing a
//!   container's [`Widget::visit_children`] body from its child fields — the
//!   read-only seam that lets tooling walk into a container's retained subtree
//!   (`frust-core`'s `WidgetTree::inspect`). One line per container; a leaf
//!   needs nothing.
//! - **Themed text roles**: [`ThemeTextColor`] (re-exported here) and
//!   [`TextView::themed_role`](crate::TextView::themed_role) — how a widget labels
//!   a child [`text`](crate::text) run with the themed color role it should
//!   default to, instead of hardcoding a color; and [`ThemeTextType`]
//!   (re-exported here) with
//!   [`TextView::themed_family`](crate::TextView::themed_family) — how it opts
//!   the run's font family into the active theme's type-scale role, resolved
//!   at layout so a live theme swap re-shapes it, instead of shaping in
//!   `TextStyle::default()`'s system UI font.
//!
//! # Hover: claim it, latch it, then correct it at paint time
//!
//! There is no hover phase and no Enter/Leave event. A widget that wants hover
//! chrome opts in with three things, each covering a case the others cannot:
//!
//! - In its **uncaptured** [`PointerPhase::Move`] arm, hit-test the event position
//!   against its own bounds and call
//!   [`EventCtx::claim_hover`](frust_core::EventCtx::claim_hover) when it is
//!   inside — on *every* such move, not just on entry (the claim is per-pass, not
//!   sticky).
//! - Latch that same hit test into an internal hover flag, and gate
//!   `request_redraw` on the flag actually *changing*. This is the frame source
//!   for hover gain (and for the link moving from a sibling onto this widget):
//!   `claim_hover` asks for no redraw, and the pipeline manufactures one only when
//!   a hover ends with nothing taking it. Gating on the change is also what keeps
//!   a pointer wandering inside one widget from repainting per event.
//! - In `paint`, read
//!   [`PaintCtx::is_hovered`](frust_core::PaintCtx::is_hovered) as the
//!   authoritative value and self-correct the flag from it. This is not optional
//!   belt-and-braces: a pointer leaving the widget routes its next move onto
//!   whatever it moved *onto*, so the widget it left never gets an event saying so.
//!
//! Everything else is the pipeline's job. `frust-core` stamps the claim down the
//! pod chain and strands the previous claimant by advancing a hover epoch, so a
//! container needs no hover bookkeeping at all — [`route_event`] and
//! [`route_event_single`] carry it for free, and a hand-rolled router that
//! forwards through [`ChildPod::event_child`] does too. Because the claim is
//! recorded as a *path*, an enclosing container reads hovered while the pointer is
//! over a claiming child (CSS `:hover` semantics), and every off-path widget reads
//! `false`.
//!
//! A container that wants hover chrome of its **own** has one extra rule: it
//! claims *after* routing the move to its children, never before. Only one claim
//! per pass is recorded and the first one recorded wins, so an ancestor that claims
//! before it forwards makes every descendant ineligible for the pass — the child
//! under the pointer never reads hovered, while its latched flag keeps flipping and
//! asking for a frame on every move. Claiming after routing makes the container's
//! claim a fallback: a child's claim wins and the container still reads hovered
//! through the path, and when no child claims the container's own claim is what
//! records.
//!
//! A **captured** pointer can never create hover, so a drag never paints hover
//! under the finger and a widget that captures its own gesture is hover-free for
//! the length of it. Nothing distinguishes a touch contact from a mouse, though: a
//! touch drag that captured nothing is an ordinary hover pass, so a non-capturing
//! consumer can tint transiently under a finger — the `Up` at lift ends the link
//! (see `docs/LIMITATIONS.md`'s `hover-window-leave-standing`).
//!
//! **Application code should prefer `frust::authoring`**, which re-exports
//! everything below plus the `frust-core` trait vocabulary and `kurbo`/`peniko`
//! geometry — so an app depends on `frust` alone. The example spells its imports
//! the long way only because this crate cannot name `frust` without a
//! dev-dependency cycle; `frust::authoring`'s own module docs carry the
//! facade-spelled version.
//!
//! **Stability: pre-1.0, and a real supported public API** — not `#[doc(hidden)]`
//! plumbing, so a change to any signature here is a **breaking change**, released
//! as such. The three catalogs shipping with this crate (`material`, `cupertino`,
//! `glyph`) consume exactly this surface and nothing more, so a third-party design
//! system authored against it is at parity with the built-ins by construction.
//!
//! # Closing a bracket on removal
//!
//! A widget that brackets a gesture (`on_begin` / `on_change` / `on_end`) owes its `on_end` when
//! it is removed mid-gesture. [`teardown_child`] first synthesizes a `Cancel` for an active pod,
//! but that `Cancel` runs over a throwaway `()` state, so a `Cancel` arm still only records the
//! debt (it never reads app state). Deliver the end from `teardown` with
//! [`BuildCtx::defer_final`], which runs it once after the diff, against the state of the
//! enclosing `Component` (else the root):
//!
//! ```ignore
//! fn teardown(&self, element: &mut ScrubWidget, ctx: &mut BuildCtx<'_>) {
//!     // `open`: on_begin ran and on_end has not (covers drag, glide, and a Cancel-owed end).
//!     if std::mem::take(&mut element.open)
//!         && let Some(mut on_end) = element.on_end.take()
//!     {
//!         let last = element.value;
//!         ctx.defer_final::<State>(move |ectx| on_end(ectx, last));
//!     }
//!     teardown_child(&self.child, &mut element.child, ctx);
//! }
//! ```
//!
//! # Example: a one-child container widget
//!
//! A container that offsets its single child, wired through the full lifecycle —
//! build, rebuild, teardown, layout, paint, event routing, semantics forwarding:
//!
//! ```
//! use frust_core::{
//!     AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult,
//!     InputEvent, LayoutCtx, PaintCtx, PaintScene, SemanticsCtx, View, Widget, any,
//! };
//! use frust_widgets::authoring::{build_child, rebuild_child, route_event_single, teardown_child};
//! use kurbo::{Point, Size};
//!
//! /// The declarative half: a child plus the offset to apply to it.
//! struct OffsetView<State: 'static> {
//!     offset: Point,
//!     child: AnyView<State>,
//! }
//!
//! /// The view-fn app code calls; `any` erases the child so `OffsetView` is one
//! /// type whatever the child is. A view generic over its child
//! /// (`OffsetView<V>` holding `child: V`) stores it concrete instead — the
//! /// same three helpers take either (see `build_child`).
//! fn offset<State: 'static, V: View<State>>(offset: Point, child: V) -> OffsetView<State> {
//!     OffsetView { offset, child: any(child) }
//! }
//!
//! /// The retained half: the live child pod plus the applied offset.
//! struct OffsetWidget {
//!     offset: Point,
//!     child: ChildPod,
//! }
//!
//! impl<State: 'static> View<State> for OffsetView<State> {
//!     type Element = OffsetWidget;
//!
//!     fn build(&self, ctx: &mut BuildCtx<'_>) -> OffsetWidget {
//!         OffsetWidget { offset: self.offset, child: build_child(&self.child, ctx) }
//!     }
//!
//!     fn rebuild(
//!         &self,
//!         prev: &Self,
//!         element: &mut OffsetWidget,
//!         ctx: &mut BuildCtx<'_>,
//!     ) -> ChangeFlags {
//!         let mut flags = ChangeFlags::NONE;
//!         if prev.offset != self.offset {
//!             element.offset = self.offset;
//!             flags |= ChangeFlags::LAYOUT;
//!         }
//!         flags | rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
//!     }
//!
//!     fn teardown(&self, element: &mut OffsetWidget, ctx: &mut BuildCtx<'_>) {
//!         teardown_child(&self.child, &mut element.child, ctx);
//!     }
//! }
//!
//! impl Widget for OffsetWidget {
//!     fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
//!         let size = self.child.layout_child(ctx, bc);
//!         self.child.set_origin(self.offset);
//!         bc.constrain(size)
//!     }
//!
//!     fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
//!         self.child.paint_child(ctx, scene);
//!     }
//!
//!     fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
//!         // Never re-hit-test a captured child by hand — this helper owns the
//!         // capture/focus fast paths and the focus-link rule.
//!         route_event_single(&mut self.child, ctx, event)
//!     }
//!
//!     fn semantics(&self, ctx: &mut SemanticsCtx) {
//!         // A transparent wrapper still MUST forward, or the child's whole
//!         // subtree drops out of the accessibility tree.
//!         self.child.semantics_child(ctx);
//!     }
//!
//!     fn baseline(&self) -> Option<f64> {
//!         // Report the child's baseline in this widget's coordinates, so a
//!         // baseline-aligned row can line this wrapper up by its text.
//!         self.child.baseline_in_parent()
//!     }
//!
//!     // The read-only tooling seam: publish every pod this widget owns.
//!     frust_widgets::authoring::visit_children!(child);
//! }
//! # fn main() {}
//! ```

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use frust_core::{
    AnyView, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, PointerButton, PointerEvent,
    PointerPhase, View, Widget,
};
use kurbo::Point;

use crate::ChildKey;

/// The scroll surfaces a press's drag holds off, for a widget that handles a
/// drag itself: see the type's docs for the calls it owes.
pub use crate::gesture::DragHoldTrack;
pub use crate::image::ImageSource;
pub use crate::text::{ThemeTextColor, ThemeTextType};

/// The overlay-portal authoring surface: the slot a widget that floats its own
/// surface holds, what that surface is anchored to, and the placement geometry
/// every anchored pattern needs.
///
/// Promoted here rather than left to each design system because all three of
/// them had derived the same geometry independently: a design system's popover,
/// menu, tooltip and context menu place a surface through [`place`] and host it
/// through [`OverlaySlot`], reaching both through `frust::authoring` alone.
pub use crate::overlay::{
    OverlayAlign, OverlayAnchor, OverlayPlacement, OverlaySide, OverlaySlot, place, place_with_side,
};

/// The overlay registry's own vocabulary, re-exported from `frust-core` so a
/// design system naming a band, an input class, a light-dismiss policy or a
/// surface identity does it through this one module: an
/// [`OverlaySlot`]'s setters take exactly these types, and a widget that cannot
/// name them cannot configure one.
pub use frust_core::{OutsideTap, OverlayBand, OverlayInput, OverlayKey};

/// Pressed-state overlay opacity (source: androidx Compose Material3
/// `StateTokens` v0_210, retrieved 2026-07-17 — supersedes material-web
/// v0.192's 12%).
///
/// Lives here, not with the rest of the M3 state-layer table, because it is the
/// one interaction opacity a *language-neutral* widget needs: a press overlay is
/// a mechanism (how a control acknowledges a touch), not a Material design
/// decision. A design system's own state-layer table is free to differ; this is
/// the value the baseline widgets and the built-in catalogs share.
pub const PRESSED_OPACITY: f32 = 0.10;

/// A widget-held, `State`-erased app-state callback adapter (see
/// [`erase_callback`]).
pub type ErasedCallback = Box<dyn FnMut(&mut EventCtx)>;

/// A widget-held, `State`-erased callback adapter carrying one value argument
/// (see [`erase_callback_arg`]).
pub type ErasedArgCallback<A> = Box<dyn FnMut(&mut EventCtx, A)>;

/// A view-held, typed callback carrying one value argument (Checkbox's `bool`,
/// Slider's `f64`), erased to [`ErasedArgCallback`] on build.
pub type TypedArgCallback<State, A> = std::rc::Rc<dyn Fn(&mut State, A)>;

/// Erase a view-held `Rc<dyn Fn(&mut State)>` app-state callback into the
/// widget-held [`ErasedCallback`] adapter the interactive widgets invoke during
/// the event pass.
///
/// The closure recovers the concrete `State` from the type-erased [`EventCtx`]
/// with [`EventCtx::state_mut`] (the downcast happens *inside* the adapter), so
/// the widget itself stays non-generic over `State`. Closures aren't comparable,
/// so `build`/`rebuild` reinstall the adapter unconditionally — it's cheap.
pub fn erase_callback<State: 'static>(callback: &Rc<dyn Fn(&mut State)>) -> ErasedCallback {
    let callback = callback.clone();
    Box::new(move |ctx: &mut EventCtx| {
        let state = ctx.state_mut::<State>();
        callback(state);
    })
}

/// Like [`erase_callback`], but for callbacks that also carry a value argument
/// (Checkbox's `bool`, Slider's `f64`).
pub fn erase_callback_arg<State: 'static, A: 'static>(
    callback: &TypedArgCallback<State, A>,
) -> ErasedArgCallback<A> {
    let callback = callback.clone();
    Box::new(move |ctx: &mut EventCtx, arg: A| {
        let state = ctx.state_mut::<State>();
        callback(state, arg);
    })
}

/// Build a [`ChildPod`] wrapping a child view's element.
///
/// The pod stores whatever `V::Element` the view builds, boxed once as the
/// pod's `Box<dyn Widget>`, so a later [`rebuild_child`]/[`teardown_child`]
/// with the **same** `V` recovers it as `&mut V::Element`. Two shapes, one
/// function:
///
/// - **A concrete child** (`V` is the child's own view type, or an
///   [`Either`](crate::Either) / [`EitherOf3`](crate::EitherOf3) ..
///   [`EitherOf8`](crate::EitherOf8) of several): the element is stored once,
///   and the rebuild reconciles it in place with no erasure on the path. An
///   enum child's arm swap still counts as a swap for the pod's bookkeeping
///   (see [`rebuild_child`]). Choose this when the child's type is fixed by the
///   container view's own type parameters (`struct Wrap<V> { child: V }`).
/// - **An [`AnyView`] child**: the element is itself a `Box<dyn Widget>`, so the
///   pod holds it double-boxed and the rebuild recovers `&mut Box<dyn Widget>`
///   — the type `AnyView`'s `rebuild` needs to swap the widget on a
///   concrete-type change. Choose this when the child's type varies at runtime
///   (a stored view, more than eight arms) or the child sits in a mixed list.
///
/// Whichever `V` built the pod must be the `V` every later call on it names;
/// a mismatch is a programming error and panics on the downcast.
///
/// The build runs with the focus chain closed
/// ([`BuildCtx::with_focus_link`]`(false, …)`): the pod being built is brand new,
/// so by construction it holds no focus link — the same composition
/// [`rebuild_child`] performs, kept uniform so "descending into a pod always
/// recomputes the chain" has no exceptions.
pub fn build_child<State: 'static, V: View<State>>(view: &V, ctx: &mut BuildCtx<'_>) -> ChildPod {
    ChildPod::new(Box::new(ctx.with_focus_link(false, |ctx| view.build(ctx))))
}

/// Reconcile one child in place through its `ChildPod` — `V` is the view type
/// the pod was built from by [`build_child`].
///
/// A plain concrete child (`V` = the child's own view type) is rebuilt in
/// place and never reports a swap: its element type cannot change between
/// frames. An [`Either`](crate::Either) / [`EitherOf3`](crate::EitherOf3) ..
/// [`EitherOf8`](crate::EitherOf8) child switching arms keeps its element type
/// but replaces the widget inside it, and reports that
/// ([`BuildCtx::mark_element_replaced`]), so it gets the same swap semantics as
/// an [`AnyView`] concrete-type change.
///
/// A swapped child (see `rebuild_child_tracked`) that still holds a recorded
/// capture has that capture dropped: `pod.set_active(false)`, no synthetic
/// `Cancel`. The old armed widget was torn down inside the child's own
/// `rebuild` (`AnyView`'s, or the enum's) — its state died with it — and the
/// fresh widget in its place never saw the original `Down`, so there is
/// nothing to unwind; this mirrors [`rebuild_children`]'s documented
/// type-swap semantics for the single-child wrappers (`Padding`/`Align`/
/// `SizedBox`, and the interactive widgets' own label/track children) that call
/// this instead of `rebuild_children`.
///
/// **A type swap severs the recorded focus path exactly like it severs the
/// capture path**, and is handled the same way the keyed reconciler handles its
/// own swap arm: the pod's `focused` flag is dropped (the fresh widget never
/// claimed focus — leaving the link set would route `Key`/`Ime` events into a
/// widget that ignores them) and
/// [`mark_focus_orphaned`](frust_core::mark_focus_orphaned) is raised *when the
/// severed link was on the live focus chain* ([`mark_orphan_if_live`]), so
/// `RenderRoot::rebuild` releases `focus_active`/`ime_state` before the frame
/// ends. This is the `Padding(if editing { text_input } else { text })` shape:
/// without the release the keyboard stays up over an idle screen and
/// `is_focus_active()` keeps reporting a session whose owner no longer exists. A
/// swap of a merely *stale* flag under an already-blurred ancestor marks
/// nothing — it owned no session.
pub fn rebuild_child<State: 'static, V: View<State>>(
    prev: &V,
    next: &V,
    pod: &mut ChildPod,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    // Read before the nested rebuild, exactly as `rebuild_child_tracked` reads
    // its own `link_focused`: the gate describes the link this pod held *going
    // into* the swap, and only a link on the live session counts (see
    // `mark_orphan_if_live`).
    let link_focused = pod.holds_live_focus();
    let (flags, swapped) = rebuild_child_tracked(prev, next, pod, ctx);
    if swapped {
        if pod.is_active() {
            pod.set_active(false);
        }
        if pod.is_focused() {
            pod.set_focused(false);
        }
        // `ctx` carries the chain down to *this wrapper*; the pod's own flag is
        // ANDed onto it inside, the same composition every other marking site
        // uses.
        mark_orphan_if_live(ctx, link_focused);
    }
    flags
}

/// [`rebuild_child_swap`] for [`rebuild_child`]'s single-child wrappers: one
/// flag, whether the rebuild replaced the widget, whichever kind of swap did it.
/// A lone child has no siblings for a swap to shift.
fn rebuild_child_tracked<State: 'static, V: View<State>>(
    prev: &V,
    next: &V,
    pod: &mut ChildPod,
    ctx: &mut BuildCtx<'_>,
) -> (ChangeFlags, bool) {
    let (flags, swap) = rebuild_child_swap(prev, next, pod, ctx);
    (flags, swap != SlotSwap::None)
}

/// What a rebuild did to the widget in one slot, for the sibling rule of
/// children matched by order (see `rebuild_children_positional`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SlotSwap {
    /// The same live widget, rebuilt in place.
    None,
    /// A fresh widget of the **same** element type: an
    /// [`Either`](crate::Either) / `EitherOfN` arm swap, reported through
    /// [`BuildCtx::mark_element_replaced`]. The slot still holds the same
    /// branch point, so no sibling moved.
    Arm,
    /// A fresh widget of a **different** type: an [`AnyView`] concrete-type
    /// change. Positional matching cannot tell a replacement from a removal
    /// that pulled every later child up one slot.
    Type,
}

/// Rebuild one child in place against its previous view, classifying whether
/// the rebuild *replaced* the underlying widget (an [`AnyView`] concrete-type
/// swap, or an enum view's arm swap) rather than mutating it (see
/// [`SlotSwap`]).
///
/// The answer drives both callers' capture bookkeeping: [`rebuild_children`]'s
/// (multi-child `Vec` containers — `Flex`/`Stack`, always `V` = [`AnyView`],
/// positional and keyed alike) and [`rebuild_child`]'s (single-child wrappers,
/// through [`rebuild_child_tracked`]). A fresh widget swapped in at a
/// still-captured index/pod never saw the original `Down`, so its stale `active`
/// path is dropped without a synthetic `Cancel` (there is nothing armed to
/// unwind). Detection has two halves:
///
/// - the element's widget [`TypeId`](std::any::TypeId) compared across the
///   rebuild (see `widget_type_id`): the *inner* widget's for an [`AnyView`]
///   element, so an `AnyView` child reports exactly the swaps it always has, and
///   `V::Element`'s own for a concrete child, which no rebuild can change;
/// - the element-replaced signal, collected by running the nested rebuild as a
///   [`BuildCtx::track_element_replaced`] scope: an
///   [`Either`](crate::Either) / `EitherOfN` child (or one nested inline inside
///   an `AnyView` or another enum) keeps its element type across an arm swap
///   and reports the swap through [`BuildCtx::mark_element_replaced`] instead.
///   This pod is the nearest scope, so it consumes the signal; a pod deeper in
///   the swapped subtree ran its own scope and consumed its own.
///
/// **This is the descent that extends the focus chain.** The nested rebuild runs
/// under [`BuildCtx::with_focus_link`]`(pod.holds_live_focus(), …)`, so a container
/// deeper in the tree sees `ctx.has_focus()` == "is the whole chain from the root
/// to me focused" — the value the orphan-marking sites gate on. Every route into
/// a child's `rebuild`/`teardown` funnels through here (or through
/// [`teardown_child`]), which is what makes the chain complete through arbitrary
/// nesting.
fn rebuild_child_swap<State: 'static, V: View<State>>(
    prev: &V,
    next: &V,
    pod: &mut ChildPod,
    ctx: &mut BuildCtx<'_>,
) -> (ChangeFlags, SlotSwap) {
    // Read before the `widget_mut` borrow below. The live link, never the raw
    // flag: a link the session stranded extends no chain (see
    // `mark_orphan_if_live`).
    let link_focused = pod.holds_live_focus();
    // The non-marking accessor: this function marks the pod itself, below, from
    // the rebuild's flags — `widget_mut` would dirty it on every rebuild.
    let element = pod
        .widget_mut_for_rebuild()
        .downcast_mut::<V::Element>()
        .expect("child pod element is the element type its view built (build_child)");
    let before = widget_type_id(element);
    let (flags, replaced) = ctx.track_element_replaced(|ctx| {
        ctx.with_focus_link(link_focused, |ctx| next.rebuild(prev, element, ctx))
    });
    let after = widget_type_id(element);
    let swap = if before != after {
        SlotSwap::Type
    } else if replaced {
        SlotSwap::Arm
    } else {
        SlotSwap::None
    };
    let swapped = swap != SlotSwap::None;
    // The layout-skip dirty source of the rebuild pass: a child whose rebuild
    // reports `LAYOUT` (or whose widget was replaced) is laid out again on the
    // next pass. PAINT-only does not dirty layout. Every reconciler route —
    // `rebuild_child`, both `rebuild_children` paths, and `OverlaySlot` through
    // `rebuild_child` — funnels through here, so this one mark covers them; the
    // pods above are marked by their own rebuild sites from the flags this
    // returns, which every container folds into its own. A PAINT-only rebuild
    // marks just the pod's paint dirtiness (layout stays skippable) so a
    // retained layer over it is repainted.
    if swapped || flags.contains(ChangeFlags::LAYOUT) {
        pod.mark_layout_dirty();
    } else if flags.contains(ChangeFlags::PAINT) {
        pod.mark_paint_dirty();
    }
    (flags, swap)
}

/// The [`TypeId`](std::any::TypeId) of the widget an element *is*, for swap
/// detection: the boxed widget's when the element is a `Box<dyn Widget>` (an
/// [`AnyView`]'s element, whose contents a rebuild can replace), else the
/// element's own static type — which no rebuild can change (an enum element's
/// arm swap is reported through [`BuildCtx::mark_element_replaced`] instead).
fn widget_type_id<E: Widget>(element: &E) -> std::any::TypeId {
    match (element as &dyn Any).downcast_ref::<Box<dyn Widget>>() {
        Some(boxed) => {
            let any: &dyn Any = &**boxed;
            any.type_id()
        }
        None => std::any::TypeId::of::<E>(),
    }
}

/// Tear down one child through its `ChildPod` — `V` is the view type the pod
/// was built from by [`build_child`], concrete or [`AnyView`].
///
/// A pod still holding an in-flight capture ([`ChildPod::is_active`]) is
/// cancelled (a synthetic `Cancel`, see `cancel_pod`) before teardown, so an
/// armed widget dropped mid-gesture (e.g. the active row truncated out of a
/// shrinking list) unwinds its state machine instead of vanishing with no
/// terminating `Up`/`Cancel`.
///
/// A pod still holding the recorded **focus** path on the live session
/// ([`ChildPod::holds_live_focus`]) *on the live focus chain*
/// ([`BuildCtx::has_focus`]) raises
/// [`mark_focus_orphaned`](frust_core::mark_focus_orphaned) instead: the focused
/// widget is about to stop existing, so the whole focus/IME session dies with it
/// and `RenderRoot::rebuild` releases it before the frame ends (see
/// [`cancel_active_children`]'s note for the full mechanism, and why the pod
/// cannot do it itself). A pod whose flag is stale — set, but under a link some
/// ancestor already cleared — is torn down silently: it owns no session to lose.
pub fn teardown_child<State: 'static, V: View<State>>(
    view: &V,
    pod: &mut ChildPod,
    ctx: &mut BuildCtx<'_>,
) {
    if pod.is_active() {
        cancel_pod(pod);
        pod.set_active(false);
    }
    let link_focused = pod.holds_live_focus();
    if pod.is_focused() {
        // The caller drops the pod right after this returns (or, in
        // `pattern_switcher`, keeps it only to paint its exit), so clearing the
        // flag is bookkeeping hygiene, not the load-bearing part — the mark is.
        pod.set_focused(false);
    }
    mark_orphan_if_live(ctx, link_focused);
    if let Some(element) = pod.widget_mut().downcast_mut::<V::Element>() {
        // Descend with the chain extended by the link this pod held *before* the
        // clear above: a focused pod's subtree is still on the live chain while it
        // is being torn down, so a focused descendant reports its own orphan.
        ctx.with_focus_link(link_focused, |ctx| view.teardown(element, ctx));
    }
}

/// Raise the orphan mark for a severed focus link, but **only when the link was
/// live** — the one gate every marking site in this module shares
/// ([`teardown_child`], [`cancel_active_children`], the keyed reconciler's
/// type-swap arm, and [`rebuild_child`]'s).
///
/// `link_focused` is the dying pod's own link **on the live session**
/// ([`ChildPod::holds_live_focus`]) and `ctx.has_focus()` is the chain above it,
/// so the mark means exactly one thing: **a LIVE session just lost its owner.**
/// Both halves are required. The raw flag is not evidence of a live session — a
/// container-routed blur clears the focus link at the nearest common ancestor
/// only, leaving flags deeper in the blurred branch legitimately set (see
/// [`route_event`]), and a container that claims focus itself leaves the link of
/// the child it routed through set until the next dispatch retires it — and
/// marking on the flag alone is what let a recycled list row, a filtered-out
/// item, a switched pattern, or the old field inside a sheet that just took the
/// session release the *currently live* session somewhere else in the tree. The
/// chain alone is not evidence either: a live chain running past an unfocused
/// sibling says nothing about that sibling. The descent that extends the chain
/// ([`rebuild_child`], [`teardown_child`]) reads the same live link, so a
/// stranded link closes the chain for its whole subtree.
fn mark_orphan_if_live(ctx: &BuildCtx<'_>, link_focused: bool) {
    if link_focused && ctx.has_focus() {
        frust_core::mark_focus_orphaned();
    }
}

/// Deliver a synthetic [`PointerPhase::Cancel`] to a captured child whose
/// in-flight gesture a structural rebuild has invalidated, so its state machine
/// unwinds instead of firing on a later `Up`.
///
/// # Cancel-during-rebuild contract
///
/// The rebuild pass runs over a [`BuildCtx`], not an [`EventCtx`] — there is no
/// application state in scope. This is sound *only because a `Cancel` handler
/// must never read application state* (`EventCtx::state_mut`): every
/// interactive widget's `Cancel` arm only clears internal flags. That invariant
/// lets this build a minimal [`EventCtx`] over a throwaway `()` state to drive
/// the unwind; a `Cancel` handler that reached for real state would panic here
/// on the `()` downcast — a deliberate tripwire, not a silent corruption.
pub(crate) fn cancel_pod(pod: &mut ChildPod) {
    let mut dummy_state = ();
    let mut ctx = EventCtx::new(&mut dummy_state, pod.origin(), pod.size());
    // Position is irrelevant to a `Cancel` (handlers never hit-test on it).
    let cancel = InputEvent::Pointer(PointerEvent {
        phase: PointerPhase::Cancel,
        position: Point::ZERO,
        button: PointerButton::Primary,
    });
    pod.event_child(&mut ctx, &cancel);
}

/// Cancel-and-clear the recorded interaction paths of the pods handed to it —
/// both the capture (`active`) path and the focus (`focused`) path — after a
/// structural change.
///
/// Called by [`rebuild_children_positional`] with the pods whose identity may
/// have changed. An enum arm swap in a list that kept its length shifts nothing,
/// so it hands in only its **own slot**, and every other pod keeps the same live
/// widget and its valid recorded paths (Flutter's focus/IME retention invariant).
/// A concrete-type change, or any swap when the length changed as well, hands in
/// every surviving pod **from that swap on**: an insert or removal at or before
/// that index may have shifted later same-typed pods onto other content. The
/// keyed reconciler calls this for the unkeyed children of a mixed list, by the
/// same rule. A key-matched pod never comes here: it relocates with its flags
/// intact, and only a torn-down or swapped one (identity broken) is cleared,
/// inline there.
///
/// For each pod handed in, any surviving armed widget is unwound via [`cancel_pod`]
/// and its `active` flag dropped, and any focused child has its `focused` flag
/// dropped. `ctx` carries the focus chain down to the *container*
/// ([`BuildCtx::has_focus`]), which each pod's own flag is ANDed onto to decide
/// whether the clear severed a live session (see [`mark_orphan_if_live`]).
///
/// # Focus vs. capture: why one synthesizes a `Cancel` and the other does not
///
/// Capture state lives *inside* the widget (an `armed`/`pressed` flag its own
/// event arms), so dropping the recorded path requires a synthetic [`Cancel`]
/// ([`cancel_pod`]) to unwind that internal machine — otherwise it would fire on
/// a later hit-tested `Up`. Focus state, by contrast, is *reflected* from the pod
/// flag into the widget each event (`EventCtx::has_focus`, threaded through
/// [`ChildPod::event_child`]) rather than latched internally, so clearing the pod
/// flag is enough — there is no widget-internal blur to drive, and a `Cancel`
/// handler must not touch app state anyway (`docs/CODE_STANDARDS.md`).
///
/// # RenderRoot notification: the orphan mark
///
/// Clearing `focused` here cannot notify [`RenderRoot`](frust_core::RenderRoot)
/// directly — the rebuild pass runs over a [`BuildCtx`], with no `RenderRoot` in
/// scope, exactly as the capture-cancel path above cannot reset
/// `RenderRoot::pointer_captured`. It instead raises the thread-local
/// [`mark_focus_orphaned`](frust_core::mark_focus_orphaned) flag, which
/// `RenderRoot::rebuild` drains at the end of the same rebuild and turns into a
/// full focus/IME session release (`focus_active` cleared, the shell-facing
/// surface dropped, one edge on the focus/IME generation).
///
/// **Why the mark and not convergence.** Leaving the root's
/// `focus_active`/`ime_state` stale for the next event pass to self-correct is
/// fine while the user keeps touching the screen and wrong the moment they
/// stop: on an idle screen no next event arrives, so the root
/// keeps reporting a live focus session for a widget that no longer exists —
/// which strands `ime_state()` at the shell and (measured on a Xiaomi 12) held
/// the mobile frame gate's focus input up permanently after a navigator pop.
/// A session must die with its owner, not with the next tap.
///
/// **Why a thread-local and not a tree walk.** Validating the root's mirror
/// against reality after the diff would need to ask "does any pod in the tree
/// still hold focus?", and there is no such iterator: `Widget` exposes no
/// children, so nothing can walk the retained tree generically. The mark is the
/// only channel available from inside a `BuildCtx` pass, and it mirrors
/// `mark_pending_result_flush`'s shape exactly (data-free, idempotent,
/// UI-thread-affine).
///
/// **A stale flag deep in a blurred branch is harmless by construction.** A
/// container-routed blur clears the focus link at the nearest common ancestor
/// only, so `focused` flags *below* that link stay set until focus next enters
/// the subtree (see [`route_event`]). Such a pod is not evidence of a session:
/// the mark is gated on the whole chain ([`mark_orphan_if_live`]), which a
/// cleared ancestor link forces to `false` for the entire subtree below it —
/// exactly as the same composition already hides those flags from paint
/// (`ChildPod::paint_child`'s `self.focused && ctx.has_focus()`) and as
/// focus-path routing already refuses to deliver into them. Tearing down a stale
/// branch — a recycled list row, a filtered-out item, a switched pattern —
/// therefore leaves the session of whatever field is *actually* focused
/// untouched, instead of dropping the keyboard mid-typing somewhere unrelated.
fn cancel_active_children(pods: &mut [ChildPod], ctx: &BuildCtx<'_>) {
    for pod in pods.iter_mut() {
        if pod.is_active() {
            cancel_pod(pod);
            pod.set_active(false);
        }
        let link_focused = pod.holds_live_focus();
        if pod.is_focused() {
            pod.set_focused(false);
        }
        mark_orphan_if_live(ctx, link_focused);
    }
}

/// Diff a child list against its live `ChildPod`s, extracting each child's
/// [`AnyView`] through `view_of` (identity for a plain `Vec<AnyView>`, `|c|
/// &c.view` for Flex's `FlexChild` wrapper) and its optional
/// [`ChildKey`] through `key_of` (`|_| None` for keyless containers, `|c| c.key`
/// for Flex) — the one shared reconciler for every multi-child container.
///
/// **Positional vs. keyed.** With *no* child carrying a key this is a positional
/// diff (see `rebuild_children_positional`); with a key on any child, old or new,
/// it matches old↔new by identity so reorders/inserts preserve widget state (see
/// `rebuild_children_keyed`). In such a list a keyed child matches the old child
/// with the same key, and an unkeyed child matches the old unkeyed child with the
/// same ordinal among the unkeyed children of its list (first with first, second
/// with second), whatever keyed children sit between them. Inserting or removing
/// an unkeyed child therefore shifts the unkeyed children after it onto each
/// other's widgets. Recorded capture and focus follow the positional rule below,
/// applied to the unkeyed children alone: a shift that shows as a swap drops them
/// from the swapped child on, and never touches a keyed child. Give a child a key
/// when its state must not move. A list that repeats a key trips a `debug_assert`
/// and falls back to the positional path (correct, just identity-blind).
///
/// **A structural change preserves focus/capture for unchanged siblings
/// (Flutter's invariant).** A structural edit among siblings only cancels the
/// recorded capture/focus paths of children whose own identity may have changed.
/// The positional path cancels every surviving pod from the first swap on when a
/// swap comes with a length change, and from the first concrete-type change on
/// when the length is unchanged (later pods may have shifted onto other content);
/// an enum arm swap before that point cancels only its own slot. The keyed path
/// relocates a key-matched child's paths intact and cancels only a torn-down or
/// type-swapped one; the unkeyed children of a mixed list follow the positional
/// rule among themselves. A structural-change-free rebuild leaves every recorded
/// path untouched, so an ordinary every-frame rebuild never breaks a captured
/// drag or dismisses the keyboard for an unchanged child. A "swap" here is
/// whatever `rebuild_child_swap` reports: an [`AnyView`] concrete-type change,
/// or an [`Either`](crate::Either) / `EitherOfN` arm swap inside the child
/// (reported through [`BuildCtx::mark_element_replaced`]) — both replace the
/// widget.
///
/// **A child that loses a LIVE focus path takes the root's session with it.**
/// Every route that severs a recorded focus path here — a torn-down child
/// ([`teardown_child`]), a cleared pod ([`cancel_active_children`]), a
/// key-reused type swap — raises
/// [`mark_focus_orphaned`](frust_core::mark_focus_orphaned) *when the severed
/// link was on the live focus chain* ([`mark_orphan_if_live`]), and
/// `RenderRoot::rebuild` releases `focus_active`/`ime_state` before the frame
/// ends rather than leaving them standing over a widget that no longer exists. A
/// severed link that was merely a stale flag deep in an already-blurred branch
/// marks nothing: it owned no session. See [`cancel_active_children`] for the
/// mechanism.
pub fn rebuild_children<State: 'static, C>(
    prev: &[C],
    next: &[C],
    pods: &mut Vec<ChildPod>,
    ctx: &mut BuildCtx<'_>,
    view_of: impl Fn(&C) -> &AnyView<State>,
    key_of: impl Fn(&C) -> Option<ChildKey>,
) -> ChangeFlags {
    let any_keyed = prev.iter().chain(next.iter()).any(|c| key_of(c).is_some());
    if !any_keyed {
        return rebuild_children_positional(prev, next, pods, ctx, view_of);
    }
    let prev_keys = slot_keys(prev, &key_of);
    let next_keys = slot_keys(next, &key_of);
    rebuild_children_keyed(prev, next, &prev_keys, &next_keys, pods, ctx, view_of)
}

/// A child's identity within a list that has at least one keyed child. The two
/// kinds are separate variants, so an ordinal can never equal a hashed user key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum SlotKey {
    /// The key the application gave the child.
    User(ChildKey),
    /// An unkeyed child's index among the unkeyed children of its own list.
    Ordinal(usize),
}

/// The [`SlotKey`] of every child in `children`, in order.
fn slot_keys<C>(children: &[C], key_of: impl Fn(&C) -> Option<ChildKey>) -> Vec<SlotKey> {
    let mut unkeyed = 0;
    children
        .iter()
        .map(|child| match key_of(child) {
            Some(key) => SlotKey::User(key),
            None => {
                unkeyed += 1;
                SlotKey::Ordinal(unkeyed - 1)
            }
        })
        .collect()
}

/// The cutoff for children matched by order: from this index on, a child's pod
/// may hold other content than before, so its recorded focus and capture are no
/// longer its own. `None` when nothing moved.
///
/// Matching by order cannot tell a replacement from a removal or insertion that
/// moved later children onto other widgets, so the rule reads the two signs:
///
/// - **The number of children matched by order changed:** from the first swap of
///   either kind (`first_swap`).
/// - **The number held:** from the first concrete-type change
///   (`first_type_change`). An enum arm swap leaves its slot the same branch
///   point, so it moves no sibling.
///
/// A swapped child before the cutoff clears only its own slot. A changed count
/// with no swap cuts nothing: the tail is fresh pods, or torn down.
fn shifted_from(
    count_changed: bool,
    first_swap: Option<usize>,
    first_type_change: Option<usize>,
) -> Option<usize> {
    if count_changed {
        first_swap
    } else {
        first_type_change
    }
}

/// The positional reconciler: common indices rebuild in place, a grown tail is
/// built, a shrunk tail is torn down and dropped. Length changes signal
/// `LAYOUT | PAINT`.
///
/// **Focus/capture survive a sibling structural change (Flutter's invariant).**
/// Each common index is rebuilt in place against the *same* live widget, so its
/// recorded focus/capture path stays valid unless the slot type-swapped (a fresh
/// widget that never saw `Down`). [`cancel_active_children`] then clears by rule:
///
/// - **An arm swap** ([`Either`](crate::Either) / `EitherOfN`, same element
///   type, list length unchanged): exactly that slot. The slot is still the same
///   branch point, so nothing moved and a held press on a later sibling survives.
/// - **A type change** (an [`AnyView`] slot whose concrete widget type
///   changed): every surviving pod from that slot on. A replacement and a
///   removal that pulled the later children up one slot look the same here
///   (`[a, b, c]` to `[b, c, d]` keeps the length), so a later same-typed pod
///   may now hold other content.
/// - **Length changed, at least one swap of either kind:** every surviving pod
///   from the first swap on (a banner inserted above held row 1 rebuilds that
///   pod with row 0's view and callbacks).
/// - **Length changed, no swap:** nothing. The grown tail is fresh pods and a
///   truncated active pod is cancelled in [`teardown_child`].
///
/// A structural-change-free rebuild leaves every path untouched. Positional
/// matching cannot tell a same-typed prepend from a content change plus append,
/// so such a shift keeps its recorded path (use `keyed` for identity).
fn rebuild_children_positional<State: 'static, C>(
    prev: &[C],
    next: &[C],
    pods: &mut Vec<ChildPod>,
    ctx: &mut BuildCtx<'_>,
    view_of: impl Fn(&C) -> &AnyView<State>,
) -> ChangeFlags {
    let mut flags = ChangeFlags::NONE;
    let common = prev.len().min(next.len());
    // Indices whose slot was an in-place type swap; which pods lose their
    // recorded focus/capture is decided after the length change, below.
    let mut swapped: Vec<usize> = Vec::new();
    // The first slot whose widget *type* changed: later pods may have shifted.
    let mut first_type_change: Option<usize> = None;
    for i in 0..common {
        let (child_flags, swap) =
            rebuild_child_swap(view_of(&prev[i]), view_of(&next[i]), &mut pods[i], ctx);
        flags |= child_flags;
        if swap != SlotSwap::None {
            // Fresh widget at this slot: drop the stale capture, nothing to cancel.
            pods[i].set_active(false);
            swapped.push(i);
            if swap == SlotSwap::Type && first_type_change.is_none() {
                first_type_change = Some(i);
            }
        }
    }
    let length_changed = prev.len() != next.len();
    if next.len() > prev.len() {
        for child in &next[prev.len()..] {
            pods.push(build_child(view_of(child), ctx));
        }
        flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
    } else if next.len() < prev.len() {
        for (offset, child) in prev[next.len()..].iter().enumerate() {
            teardown_child(view_of(child), &mut pods[next.len() + offset], ctx);
        }
        pods.truncate(next.len());
        flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
    }
    // Every swapped index is `< common <= pods.len()`. `ctx` carries the chain
    // down to *this container*; each pod's own flag is ANDed onto it inside.
    // Swapped pods before the cutoff (see `shifted_from`) clear their own slot
    // only; a truncated active pod was cancelled in `teardown_child`.
    let cut = shifted_from(length_changed, swapped.first().copied(), first_type_change)
        .unwrap_or(pods.len());
    for &i in swapped.iter().take_while(|&&i| i < cut) {
        cancel_active_children(std::slice::from_mut(&mut pods[i]), ctx);
    }
    if cut < pods.len() {
        cancel_active_children(&mut pods[cut..], ctx);
    }
    flags
}

/// The keyed reconciler: match old↔new children by [`SlotKey`] (`prev_keys` and
/// `next_keys` run parallel to `prev` and `next`) so reorders and inserts preserve
/// each surviving child's live widget (and thus its internal state) instead of
/// rebuilding whatever happens to sit at the same index.
///
/// Matched children are *relocated* into the new order — their `ChildPod` (boxed
/// widget + geometry) is moved, then rebuilt in place against its own previous
/// view. Unmatched new keys are built fresh; unmatched old keys are torn down
/// (with [`teardown_child`]'s cancel-if-active). A duplicate key (old or new)
/// trips a `debug_assert` and falls back to the positional path; only a user key
/// can repeat, since ordinals are unique by construction.
///
/// A matched child that changes order reports `LAYOUT | PAINT`, because its pod
/// needs a new origin. This holds for an all-keyed list as well as a mixed one.
///
/// **A key-matched child keeps its focus/capture across a move (Flutter's
/// invariant).** A reorder or insert relocates a matched child's whole
/// `ChildPod` — including its `focused`/`active` bookkeeping — so its recorded
/// path stays valid: focus/capture routing scans for the pod by its flag
/// ([`ChildPod::is_focused`]/[`is_active`](ChildPod::is_active)), so a `Key`/`Ime`
/// event (or a captured `Move`/`Up`) still reaches the relocated child at its new
/// index with nothing to update in a parent index. Only a child whose identity
/// actually breaks loses its path: a torn-down (removed) key is cancelled in
/// [`teardown_child`], and a key reused for a different concrete type (or whose
/// enum child switched arms) is a swap (the old widget died inside the child's
/// `rebuild`) whose stale `active`/`focused` flags are dropped inline below. A
/// same-keys, same-order rebuild is likewise a content-only rebuild that leaves
/// every path untouched.
///
/// **The unkeyed children of a mixed list follow the positional rule** of
/// [`rebuild_children_positional`], counted over the unkeyed children alone. When
/// their number changed, every one from the first swap on is cancelled; otherwise
/// every one from the first type change on. An earlier arm swap clears only its
/// own slot, and a changed number with no swap cancels nothing.
fn rebuild_children_keyed<State: 'static, C>(
    prev: &[C],
    next: &[C],
    prev_keys: &[SlotKey],
    next_keys: &[SlotKey],
    pods: &mut Vec<ChildPod>,
    ctx: &mut BuildCtx<'_>,
    view_of: impl Fn(&C) -> &AnyView<State>,
) -> ChangeFlags {
    // Old key -> old index, flagging any duplicate.
    let mut old_by_key: HashMap<SlotKey, usize> = HashMap::with_capacity(prev.len());
    let mut duplicate = false;
    for (i, &key) in prev_keys.iter().enumerate() {
        if old_by_key.insert(key, i).is_some() {
            duplicate = true;
        }
    }
    // Duplicate new keys are equally ambiguous (two children claim one identity).
    let mut seen_new: HashSet<SlotKey> = HashSet::with_capacity(next.len());
    for &key in next_keys {
        if !seen_new.insert(key) {
            duplicate = true;
        }
    }
    if duplicate {
        debug_assert!(
            false,
            "keyed child list has duplicate keys; falling back to positional reconciliation"
        );
        return rebuild_children_positional(prev, next, pods, ctx, view_of);
    }

    // Take ownership of the old pods so matched ones can be relocated by `take`.
    let mut old_pods: Vec<Option<ChildPod>> = pods.drain(..).map(Some).collect();
    let mut new_pods: Vec<ChildPod> = Vec::with_capacity(next.len());
    let mut flags = ChangeFlags::NONE;
    // The highest old index matched so far: a later match below it has moved.
    let mut furthest = 0;
    // The first ordinal-matched child (as an index into `next`) that swapped, and
    // the first whose widget *type* changed. Ordinals ascend along `next`, so
    // "from this index on" and "from this ordinal on" pick the same pods.
    let mut first_swap: Option<usize> = None;
    let mut first_type_change: Option<usize> = None;

    for (index, (child, key)) in next.iter().zip(next_keys).enumerate() {
        if let Some(&old_index) = old_by_key.get(key) {
            if old_index < furthest {
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
            furthest = furthest.max(old_index);
            let mut pod = old_pods[old_index]
                .take()
                .expect("each old key matches at most one new child (no duplicates)");
            let (child_flags, swap) =
                rebuild_child_swap(view_of(&prev[old_index]), view_of(child), &mut pod, ctx);
            flags |= child_flags;
            if swap != SlotSwap::None {
                if matches!(key, SlotKey::Ordinal(_)) {
                    first_swap.get_or_insert(index);
                    if swap == SlotSwap::Type {
                        first_type_change.get_or_insert(index);
                    }
                }
                // A key reused for a different concrete type (or an enum arm
                // swap): the old widget was torn down inside the child's
                // rebuild, so its identity broke — drop
                // the stale capture/focus paths (nothing armed to unwind). A
                // key-matched non-swap relocates its pod (and thus its recorded
                // focus/capture flags) intact, so no clearing happens there.
                pod.set_active(false);
                // The focused widget died inside the swap: the recorded focus
                // path is severed, so the root's session goes with it — but only
                // if this pod's link was on the LIVE chain; a stale flag under a
                // blurred ancestor owns no session (see `mark_orphan_if_live` and
                // `cancel_active_children`'s note).
                let link_focused = pod.holds_live_focus();
                if pod.is_focused() {
                    pod.set_focused(false);
                }
                mark_orphan_if_live(ctx, link_focused);
            }
            new_pods.push(pod);
        } else {
            // A brand-new key: build a fresh child.
            new_pods.push(build_child(view_of(child), ctx));
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
    }

    // Any old pod never taken is a removed key: tear it down (cancelling first if
    // it held an in-flight capture, and dropping its focus flag with it).
    for (old_index, slot) in old_pods.iter_mut().enumerate() {
        if let Some(mut pod) = slot.take() {
            teardown_child(view_of(&prev[old_index]), &mut pod, ctx);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
    }

    // The positional rule over the unkeyed children (see
    // `shifted_from`): from the cutoff on, one may hold other content than
    // before. A swapped pod was cleared above, so its fresh widget
    // sees no `Cancel`; a keyed pod in between kept its identity and is skipped.
    let unkeyed = |keys: &[SlotKey]| {
        keys.iter()
            .filter(|key| matches!(key, SlotKey::Ordinal(_)))
            .count()
    };
    let count_changed = unkeyed(prev_keys) != unkeyed(next_keys);
    if let Some(from) = shifted_from(count_changed, first_swap, first_type_change) {
        for (pod, key) in new_pods.iter_mut().zip(next_keys).skip(from) {
            if matches!(key, SlotKey::Ordinal(_)) {
                cancel_active_children(std::slice::from_mut(pod), ctx);
            }
        }
    }

    *pods = new_pods;
    flags
}

/// A field shape a container can hold children in, visitable in declaration
/// order — the traversal half of the [`visit_children!`] seam.
///
/// Implemented for [`ChildPod`] and, generically, for `Option<T>`/`Vec<T>`/
/// `[T]` over anything visitable, so the three shapes containers actually use
/// (`child: ChildPod`, `icon: Option<ChildPod>`, `children: Vec<ChildPod>`) are
/// covered by one impl each. A container holding pods inside its own row/slot
/// struct implements this for that struct and stays on the same seam.
pub trait VisitPods {
    /// Hand each pod this value holds to `visitor`, in declaration order.
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod));
}

impl VisitPods for ChildPod {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(self);
    }
}

impl<T: VisitPods> VisitPods for Option<T> {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        if let Some(inner) = self {
            inner.visit_pods(visitor);
        }
    }
}

impl<T: VisitPods> VisitPods for [T] {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for item in self {
            item.visit_pods(visitor);
        }
    }
}

impl<T: VisitPods> VisitPods for Vec<T> {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.as_slice().visit_pods(visitor);
    }
}

/// Implement [`Widget::visit_children`](frust_core::Widget::visit_children) for
/// the container whose `impl Widget` block this is written in, forwarding the
/// named fields in the order given.
///
/// The read-only introspection seam that makes a container's retained subtree
/// enumerable (`frust-core`'s `WidgetTree::inspect` is the consumer). One line
/// per container, so the traversal lives here rather than being re-hand-written
/// per widget:
///
/// ```
/// # use frust_core::{BoxConstraints, ChildPod, LayoutCtx, PaintCtx, PaintScene, Widget};
/// # use kurbo::Size;
/// use frust_widgets::authoring::visit_children;
///
/// struct RowWidget {
///     leading: Option<ChildPod>,
///     children: Vec<ChildPod>,
/// }
///
/// impl Widget for RowWidget {
///     # fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size { bc.max() }
///     # fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
///     // ...layout/paint/event/semantics as usual...
///     visit_children!(leading, children);
/// }
/// ```
///
/// Each field's type only has to implement [`VisitPods`] — `ChildPod`,
/// `Option<_>`, `Vec<_>`, or a container's own row struct. A widget whose
/// children are reached some other way (a slot list behind an enum, a
/// transition's stashed page) writes the method by hand instead; the contract is
/// the same either way — visit every pod you own, in paint order, and nothing
/// else.
#[macro_export]
macro_rules! visit_children {
    ($($field:ident),* $(,)?) => {
        fn visit_children(&self, visitor: &mut dyn FnMut(&$crate::authoring::ChildPod)) {
            $( $crate::authoring::VisitPods::visit_pods(&self.$field, visitor); )*
        }
    };
}

pub use crate::visit_children;
/// Re-exported so the [`visit_children!`] expansion can name the type without
/// the call site importing it.
pub use frust_core::ChildPod;

/// Whether `event` is the phase that auto-releases a recorded capture
/// (`Up`/`Cancel`) — shared by [`route_event`]/[`route_event_single`] and by
/// [`OverlaySlot`](crate::overlay::OverlaySlot), which dispatches into its pod
/// without going through either and owes the pod's `active` link the same
/// lifetime every other container gives a captured child.
///
/// `frust-core`'s `component::route_child` keeps a copy of its own: that crate
/// sits *below* this one, so it cannot name this function. It is the one
/// remaining duplicate of this predicate in the workspace.
pub(crate) fn releases_capture(event: &InputEvent) -> bool {
    matches!(
        event,
        InputEvent::Pointer(p)
            if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel)
    )
}

/// Whether `p` carries a button that may begin a press.
///
/// A press/activation machine — a `pressed` visual, a pointer capture, an
/// up-inside callback, a drag — starts on the **primary** button alone: the left
/// mouse button, or any touch/pen contact (which every shell reports as
/// [`PointerButton::Primary`] too). A secondary press is a context gesture: no
/// baseline widget does anything with it, so it is left for a context-menu
/// consumer instead of activating the control under the cursor.
///
/// Move/hover arms deliberately do **not** consult this: hover chrome and cursor
/// shapes are position-driven, and a move carries no meaningful button. Neither
/// do the focus-session arms — the routers' focus-link rule (see [`route_event`])
/// and a widget's own `request_focus`/IME publish — because the root reads *any*
/// tap that bubbles no claim as a blur, whatever button carried it.
///
/// `frust_shadcn`'s `hit::presses` is the same predicate for that catalog; each
/// catalog keeps its own copy rather than depending on a sibling crate.
pub(crate) fn presses(p: &PointerEvent) -> bool {
    p.button == PointerButton::Primary
}

/// A child's recorded focus link as it stood before one dispatch into it, so a
/// router can tell afterwards whether that dispatch recorded a focus claim
/// through the child.
///
/// A claim re-stamps every pod on the claimant's path with the dispatch's
/// candidate session ([`ChildPod::set_focused`]), so a claim shows as a link
/// that appeared or as a link whose stamp moved — a re-claim by the widget that
/// already held focus included. A link the dispatch left alone keeps its stamp.
#[derive(Clone, Copy)]
pub(crate) struct FocusMark {
    focused: bool,
    epoch: u64,
}

impl FocusMark {
    pub(crate) fn of(pod: &ChildPod) -> Self {
        Self {
            focused: pod.is_focused(),
            epoch: pod.focus_epoch(),
        }
    }

    /// Whether the dispatch since the mark recorded a focus claim through `pod`.
    pub(crate) fn claimed(self, pod: &ChildPod) -> bool {
        pod.is_focused() && (!self.focused || pod.focus_epoch() != self.epoch)
    }
}

/// Drop every link among `pods` that the live session already stranded
/// ([`ChildPod::retire_stale_focus_link`]); a live link is never touched.
///
/// The routers run this ahead of every dispatch, and a hand-rolled router owes
/// the same call. No router clears a focused child on a press that claims
/// nothing (the root ends that session at the tap's `Up`, by epoch, see
/// [`route_event`]), so a link can outlive its session with its raw flag still
/// set; retiring it here, before the child is dispatched, is what keeps that
/// flag from seeding the child's [`EventCtx::has_focus`] as if it were live.
pub fn retire_stale_focus_links<'a>(pods: impl IntoIterator<Item = &'a mut ChildPod>) {
    for pod in pods {
        pod.retire_stale_focus_link();
    }
}

/// Dispatch `event` into `pod` ([`ChildPod::event_child`]) and report whether
/// this dispatch recorded a **focus claim** through it, as `(result, claimed)`.
///
/// This is the half of [`route_event`]'s focus-link rule a hand-rolled router
/// (one that picks its target child itself instead of calling `route_event`)
/// needs: after a hit-tested dispatch, end every *other* child's link
/// (`set_focused(false)`) only when some child reports `claimed`, and leave every
/// link alone when none does — whether an unclaimed press blurs is the root's
/// call, made at the end of the gesture. A claim shows as a link that appeared
/// or whose session stamp moved, so a re-claim by the child that already held
/// focus counts too.
pub fn event_child_reporting_claim(
    pod: &mut ChildPod,
    ctx: &mut EventCtx<'_>,
    event: &InputEvent,
) -> (EventResult, bool) {
    let mark = FocusMark::of(pod);
    let result = pod.event_child(ctx, event);
    (result, mark.claimed(pod))
}

/// [`route_event`], also reporting whether the dispatch recorded a focus claim
/// through any of `children`, as `(result, claimed)`.
///
/// For a router that hands only part of its children to `route_event` (a
/// cascade that routes input to the revealed prefix alone): the rest saw no
/// event, so they follow the focus-link rule by hand — their links end when
/// `claimed`, and stay when it is not.
pub fn route_event_reporting_claim(
    children: &mut [ChildPod],
    ctx: &mut EventCtx<'_>,
    event: &InputEvent,
) -> (EventResult, bool) {
    let marks: Vec<FocusMark> = children.iter().map(FocusMark::of).collect();
    let result = route_event(children, ctx, event);
    let claimed = children
        .iter()
        .zip(marks)
        .any(|(pod, mark)| mark.claimed(pod));
    (result, claimed)
}

/// Route a pointer/scroll/keyboard/IME event — or a broadcast — to a
/// container's children.
///
/// **Broadcasts** ([`InputEvent::is_broadcast`], today
/// [`InputEvent::Housekeeping`]) are checked **first**, ahead of the capture,
/// focus, and hit-test branches: every child receives one unconditionally, in
/// order, and the container always reports [`EventResult::Ignored`] so no
/// first-handler-wins short-circuit can hide a subtree. This is what carries a
/// deferred, state-bearing callback flush (a navigator's queued `on_result`) to
/// wherever it was queued, on the frame that queued it, with no user input — see
/// [`InputEvent::Housekeeping`].
///
/// **Focus-routed events** ([`InputEvent::Key`]/[`InputEvent::Ime`]) bypass hit
/// testing entirely: they go straight to the child holding a focus link **on the
/// live session** ([`ChildPod::holds_live_focus`]), or are ignored if none does.
/// This is the focus mirror of the capture fast-path.
///
/// The liveness half is not a refinement, it is the question. Two children can
/// carry a recorded link at the same time — the sweep below runs only on a
/// hit-tested claim, and a claim made from a broadcast (an overlay surface's
/// own press, which reaches no container's hit test) never triggers it — so a
/// container that answered "which child is focused?" with the first flagged one
/// delivered the keyboard by child order rather than by who holds the session.
/// A stamp comparison answers it by who actually claimed it last.
///
/// For **pointer/scroll**: a captured gesture goes straight to the recorded
/// active child (capture auto-releases on `Up`/`Cancel`). Otherwise the children
/// are hit-tested in reverse paint order — topmost (last-painted) first — and the
/// first child that both contains the point and reports [`EventResult::Handled`]
/// consumes it. This is the z-order convention Flex establishes and Stack shares.
///
/// **Focus links follow the root's session.** A hit-tested dispatch that records
/// a focus claim through one child (a press on another field moves focus at its
/// `Down`) ends every other child's link in the same pass, which breaks the old
/// focus chain at the nearest common ancestor of the old and the new branch. The
/// root strands the old link by epoch as well (the claim commits a new session),
/// but the raw flag is cleared here too, because the rebuild pass's orphan check
/// reads it. A dispatch that records **no** claim leaves every link alone, even
/// on a `Down` outside the focused child: whether that press blurs is the root's
/// call, made at the end of the gesture. A tap ends the session at its `Up`,
/// advancing the focus epoch, which strands the link without touching it; a drag
/// or a cancelled press ends nothing, so the field keeps its caret, its IME
/// publication and its key routing. Clearing the link at the `Down` instead
/// would orphan a session the root still holds.
///
/// **A stranded link is never read as live.** Every routing decision here goes
/// through [`ChildPod::holds_live_focus`], and a link the session stranded is
/// retired before any dispatch into this container's children (see
/// [`retire_stale_focus_links`]), so its flag cannot seed a child's
/// [`EventCtx::has_focus`] either. Paint composes the link, its stamp and the
/// chain (`ChildPod::paint_child`), and the rebuild pass ANDs each pod's live
/// link onto the chain down from the root's session mirror
/// ([`BuildCtx::has_focus`]), so a stale branch torn down after a blur (or after
/// the container above it took the session itself) marks no orphan
/// ([`mark_orphan_if_live`]). A hand-rolled router follows the same rule with
/// [`retire_stale_focus_links`] and [`event_child_reporting_claim`] (or
/// [`route_event_reporting_claim`] over the part of its children it routes).
pub fn route_event(
    children: &mut [ChildPod],
    ctx: &mut EventCtx<'_>,
    event: &InputEvent,
) -> EventResult {
    retire_stale_focus_links(children.iter_mut());
    if event.is_broadcast() {
        for pod in children.iter_mut() {
            // Results are discarded on purpose: a broadcast is never consumed,
            // so every child gets it regardless of what an earlier one returned.
            pod.event_child(ctx, event);
        }
        return EventResult::Ignored;
    }
    if event.is_focus_routed() {
        if let Some(pod) = children.iter_mut().find(|p| p.holds_live_focus()) {
            return pod.event_child(ctx, event);
        }
        return EventResult::Ignored;
    }
    if let Some(pod) = children.iter_mut().find(|p| p.is_active()) {
        return route_event_single(pod, ctx, event);
    }
    let position = event.position();
    let mut handled = EventResult::Ignored;
    // The children this dispatch recorded a focus claim through: the links the
    // claim keeps, every other one ending with it.
    let mut claimants: Vec<usize> = Vec::new();
    let n = children.len();
    for i in (0..n).rev() {
        if !children[i].contains(position) {
            continue;
        }
        let mark = FocusMark::of(&children[i]);
        let result = children[i].event_child(ctx, event);
        if mark.claimed(&children[i]) {
            claimants.push(i);
        }
        if result == EventResult::Handled {
            handled = EventResult::Handled;
            break;
        }
    }
    if !claimants.is_empty() {
        for (i, pod) in children.iter_mut().enumerate() {
            if !claimants.contains(&i) && pod.is_focused() {
                pod.set_focused(false);
            }
        }
    }
    handled
}

/// Route a pointer/scroll event — or a broadcast — to a container's single
/// child.
///
/// Mirrors [`route_event`] for the one-child wrappers (`Padding`/`Align`/
/// `SizedBox`): a broadcast ([`InputEvent::is_broadcast`]) reaches the child
/// unconditionally and is never consumed (checked first, ahead of everything
/// else); a captured gesture is forwarded to `pod` unconditionally —
/// regardless of whether the event's position still falls within the child's
/// bounds — with the active path cleared on `Up`/`Cancel`; otherwise the child
/// only receives the event if it contains the point. Re-hit-testing
/// `pod.contains()` on every event instead of consulting [`ChildPod::is_active`]
/// is the bug this helper exists to prevent — see `ChildPod::contains`'s docs.
///
/// A `Down` outside the child leaves its focus link alone, under the same rule
/// as [`route_event`]: no claim can be recorded through a child the press never
/// reached, so the session either ends at the root (a tap's `Up` strands the
/// link by epoch) or moves to a claim elsewhere, whose own pass breaks the old
/// chain at the common ancestor and commits a session this link does not name.
/// A link the session stranded is retired before anything is dispatched.
pub fn route_event_single(
    pod: &mut ChildPod,
    ctx: &mut EventCtx<'_>,
    event: &InputEvent,
) -> EventResult {
    pod.retire_stale_focus_link();
    if event.is_broadcast() {
        // Never consumed: forward, discard the result.
        pod.event_child(ctx, event);
        return EventResult::Ignored;
    }
    if event.is_focus_routed() {
        // Focus-routed events go to the child only if its recorded link belongs
        // to the live session — see [`route_event`] for why the liveness half is
        // load-bearing rather than cosmetic.
        if pod.holds_live_focus() {
            return pod.event_child(ctx, event);
        }
        return EventResult::Ignored;
    }
    if pod.is_active() {
        let result = pod.event_child(ctx, event);
        if releases_capture(event) {
            pod.set_active(false);
        }
        return result;
    }
    if pod.contains(event.position()) {
        pod.event_child(ctx, event)
    } else {
        EventResult::Ignored
    }
}

/// Compile-time proof that the whole authoring toolkit is reachable through the
/// **public** `crate::authoring::` path, not just the crate-root re-export the
/// in-crate call sites use.
///
/// Every item is named through `crate::authoring::…` and bound to an explicit
/// type, so an accidental re-privatization (or a signature change) fails the
/// build here rather than silently breaking a downstream design-system crate.
/// The module doc's worked example is the companion check: rustdoc compiles it as
/// a genuinely external crate.
#[cfg(test)]
mod authoring_surface_tests {
    use frust_core::{AnyView, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent};

    #[test]
    // The point of every binding below is the spelled-out type: it is what makes
    // a re-privatization or a signature change fail the build here.
    #[allow(clippy::type_complexity)]
    fn every_promoted_item_is_reachable_through_the_authoring_path() {
        // Callback erasure: the two adapters, the typed input, the two erasers.
        let _erased: Option<crate::authoring::ErasedCallback> = None;
        let _erased_arg: Option<crate::authoring::ErasedArgCallback<f64>> = None;
        let _typed: Option<crate::authoring::TypedArgCallback<(), f64>> = None;
        let _erase: fn(&std::rc::Rc<dyn Fn(&mut ())>) -> crate::authoring::ErasedCallback =
            crate::authoring::erase_callback::<()>;
        let _erase_arg: fn(
            &crate::authoring::TypedArgCallback<(), f64>,
        ) -> crate::authoring::ErasedArgCallback<f64> =
            crate::authoring::erase_callback_arg::<(), f64>;

        // Child plumbing: build/rebuild/teardown one child, reconcile many.
        let _build: fn(&AnyView<()>, &mut BuildCtx<'_>) -> ChildPod =
            crate::authoring::build_child::<(), AnyView<()>>;
        let _rebuild: fn(
            &AnyView<()>,
            &AnyView<()>,
            &mut ChildPod,
            &mut BuildCtx<'_>,
        ) -> ChangeFlags = crate::authoring::rebuild_child::<(), AnyView<()>>;
        let _teardown: fn(&AnyView<()>, &mut ChildPod, &mut BuildCtx<'_>) =
            crate::authoring::teardown_child::<(), AnyView<()>>;
        // `rebuild_children` takes `impl Fn` closures, which cannot be
        // turbofished into a `fn` pointer like the others — call it instead
        // (empty lists: the point is the path, not the reconciliation).
        let mut counter = 0u64;
        let mut build_ctx = BuildCtx::new(&mut counter);
        let mut pods: Vec<ChildPod> = Vec::new();
        let empty: Vec<AnyView<()>> = Vec::new();
        crate::authoring::rebuild_children(
            &empty,
            &empty,
            &mut pods,
            &mut build_ctx,
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<crate::ChildKey>,
        );
        assert!(pods.is_empty());

        // Event routing: multi-child and single-child.
        let _route: fn(&mut [ChildPod], &mut EventCtx<'_>, &InputEvent) -> EventResult =
            crate::authoring::route_event;
        let _route_single: fn(&mut ChildPod, &mut EventCtx<'_>, &InputEvent) -> EventResult =
            crate::authoring::route_event_single;
        // The focus-link rule's two halves, for a hand-rolled router.
        // (`impl IntoIterator` cannot be turbofished either: call it.)
        crate::authoring::retire_stale_focus_links(pods.iter_mut());
        let _claiming: fn(&mut ChildPod, &mut EventCtx<'_>, &InputEvent) -> (EventResult, bool) =
            crate::authoring::event_child_reporting_claim;
        let _route_claiming: fn(
            &mut [ChildPod],
            &mut EventCtx<'_>,
            &InputEvent,
        ) -> (EventResult, bool) = crate::authoring::route_event_reporting_claim;

        // Themed text roles (color and family): each enum here, each builder
        // method on `TextView`.
        let _role: crate::authoring::ThemeTextColor = crate::authoring::ThemeTextColor::OnSurface;
        let _themed_role: fn(crate::TextView, crate::authoring::ThemeTextColor) -> crate::TextView =
            crate::TextView::themed_role;
        let _type: crate::authoring::ThemeTextType = crate::authoring::ThemeTextType::BodyLarge;
        let _themed_family: fn(
            crate::TextView,
            crate::authoring::ThemeTextType,
        ) -> crate::TextView = crate::TextView::themed_family;
        let _themed_mono_family: fn(crate::TextView) -> crate::TextView =
            crate::TextView::themed_mono_family;

        // The shared press-overlay opacity.
        let _pressed: f32 = crate::authoring::PRESSED_OPACITY;

        // The overlay portal: the placement math, the request it takes, the
        // slot an owner hosts its floated surface in, and the registry
        // vocabulary that slot is configured with.
        let _place: fn(
            kurbo::Rect,
            kurbo::Size,
            kurbo::Rect,
            crate::authoring::OverlayPlacement,
        ) -> kurbo::Rect = crate::authoring::place;
        let _place_with_side: fn(
            kurbo::Rect,
            kurbo::Size,
            kurbo::Rect,
            crate::authoring::OverlayPlacement,
        ) -> (kurbo::Rect, crate::authoring::OverlaySide) = crate::authoring::place_with_side;
        let _side: crate::authoring::OverlaySide = crate::authoring::OverlaySide::Top;
        let _align: crate::authoring::OverlayAlign = crate::authoring::OverlayAlign::Center;
        let _anchor: crate::authoring::OverlayAnchor = crate::authoring::OverlayAnchor::Owner;
        let slot: crate::authoring::OverlaySlot<()> = crate::authoring::OverlaySlot::new();
        let _key: crate::authoring::OverlayKey = slot.key();
        let _band: crate::authoring::OverlayBand = crate::authoring::OverlayBand::Floating;
        let _input: crate::authoring::OverlayInput = crate::authoring::OverlayInput::Interactive;
        let _tap: crate::authoring::OutsideTap =
            crate::authoring::OutsideTap::Notify { consume: true };

        // Child visitation: the trait, its three shape impls, and the macro
        // that writes the `Widget::visit_children` body from them.
        let _visit: fn(&ChildPod, &mut dyn FnMut(&ChildPod)) =
            <ChildPod as crate::authoring::VisitPods>::visit_pods;
        let _visit_opt: fn(&Option<ChildPod>, &mut dyn FnMut(&ChildPod)) =
            <Option<ChildPod> as crate::authoring::VisitPods>::visit_pods;
        let _visit_vec: fn(&Vec<ChildPod>, &mut dyn FnMut(&ChildPod)) =
            <Vec<ChildPod> as crate::authoring::VisitPods>::visit_pods;
        // The macro's own reachability is proven by its doc example, which
        // rustdoc compiles as a genuinely external crate.
    }
}

/// Mechanism-level tests for [`rebuild_child`]'s type-swap capture *and focus*
/// handling, plus the orphan-marking sites of the multi-child reconcilers:
/// every single-child container (`Padding`/`Align`/
/// `SizedBox`, interactive widgets' labels) reconciles its child through this
/// helper, so the clear-on-swap behavior is proven once here at the shared
/// substrate, and each container's own test module (see `padding`/`align`/
/// `sized`) proves it end to end through real event routing/geometry.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{leaf, leaf_any, swap_leaf};
    use frust_core::{BoxConstraints, BuildCtx, LayoutCtx, PaintCtx, PaintScene, any};
    use kurbo::Size;

    /// A context on the **live** focus chain — what a diff under a real focused
    /// root sees (`BuildCtx::new`'s "unknown, assume live" default).
    fn ctx(counter: &mut u64) -> BuildCtx<'_> {
        BuildCtx::new(counter)
    }

    /// A context whose focus chain was broken by an ancestor: the diff of a
    /// subtree hanging below a link a container-routed blur already cleared.
    fn blurred_ctx(counter: &mut u64) -> BuildCtx<'_> {
        let mut ctx = BuildCtx::new(counter);
        ctx.set_has_focus(false);
        ctx
    }

    /// A minimal multi-child container **view/widget pair** — the smallest thing
    /// that reconciles a child list through [`rebuild_children`] — so the focus
    /// chain can be exercised through genuine nesting (outer container → inner
    /// container → leaf) rather than one level of pods.
    struct NestView {
        children: Vec<AnyView<()>>,
    }

    struct NestWidget {
        children: Vec<ChildPod>,
    }

    impl View<()> for NestView {
        type Element = NestWidget;

        fn build(&self, ctx: &mut BuildCtx<'_>) -> NestWidget {
            NestWidget {
                children: self.children.iter().map(|c| build_child(c, ctx)).collect(),
            }
        }

        fn rebuild(
            &self,
            prev: &Self,
            element: &mut NestWidget,
            ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            rebuild_children(
                &prev.children,
                &self.children,
                &mut element.children,
                ctx,
                |v: &AnyView<()>| v,
                |_: &AnyView<()>| None::<ChildKey>,
            )
        }

        fn teardown(&self, element: &mut NestWidget, ctx: &mut BuildCtx<'_>) {
            for (view, pod) in self.children.iter().zip(element.children.iter_mut()) {
                teardown_child(view, pod, ctx);
            }
        }
    }

    impl Widget for NestWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(10.0, 10.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    /// Reach the [`NestWidget`] inside a pod built from a [`NestView`] (double-boxed
    /// by [`build_child`]), so a test can set a pod flag deep in the tree.
    fn nest_in(pod: &mut ChildPod) -> &mut NestWidget {
        let boxed = pod
            .widget_mut()
            .downcast_mut::<Box<dyn Widget>>()
            .expect("pod holds a boxed AnyView widget");
        (**boxed)
            .downcast_mut::<NestWidget>()
            .expect("the boxed widget is the NestWidget")
    }

    #[test]
    fn rebuild_child_clears_active_on_type_swap() {
        // A type swap (Leaf -> SwapLeaf, different concrete types) tears down
        // the old widget inside AnyView::rebuild and builds a fresh one in its
        // place; a still-active pod must have its stale capture dropped so a
        // later event isn't misrouted into the fresh widget.
        let mut counter = 0u64;
        let prev: AnyView<()> = leaf_any(10.0, 10.0);
        let mut pod = build_child(&prev, &mut ctx(&mut counter));
        pod.set_active(true);

        let next: AnyView<()> = swap_leaf().into_any();
        rebuild_child::<(), _>(&prev, &next, &mut pod, &mut ctx(&mut counter));

        assert!(
            !pod.is_active(),
            "a type-swapped child's stale capture must be dropped"
        );
    }

    #[test]
    fn rebuild_child_preserves_active_on_same_type_rebuild() {
        // Negative guard against over-clearing: a same-type, content-only
        // rebuild (no AnyView type swap) must NOT touch an in-flight capture —
        // mirrors rebuild_children's content_only_rebuild_preserves_captured_drag.
        let mut counter = 0u64;
        let prev: AnyView<()> = leaf_any(10.0, 10.0);
        let mut pod = build_child(&prev, &mut ctx(&mut counter));
        pod.set_active(true);

        let next: AnyView<()> = leaf_any(20.0, 20.0);
        rebuild_child::<(), _>(&prev, &next, &mut pod, &mut ctx(&mut counter));

        assert!(
            pod.is_active(),
            "a content-only rebuild must not clear an in-flight capture"
        );
    }

    /// [`rebuild_child`]'s type-swap marking site — the single-child wrappers
    /// (`Padding`/`Align`/`SizedBox`/`GestureDetector`/`Scroll`, the card/dialog
    /// slot helpers, `ListView`'s surviving rows) — pinned in both directions.
    /// `Padding(if editing { text_input } else { text })` is the shipped shape:
    /// the focused widget dies inside the swap, so a live session dies with it,
    /// while the same swap over a stale flag under a blurred ancestor owns no
    /// session to lose.
    #[test]
    fn a_wrapper_type_swap_marks_only_on_a_live_chain() {
        fn swap_wrapped_child(build: &mut dyn FnMut(&mut u64) -> BuildCtx<'_>) -> bool {
            let _ = frust_core::take_focus_orphaned();
            let mut counter = 0u64;
            let prev: AnyView<()> = leaf_any(10.0, 10.0);
            let mut pod = build_child(&prev, &mut ctx(&mut counter));
            // The wrapper's single child holds the recorded focus path.
            pod.set_focused(true);

            // Leaf -> SwapLeaf: a concrete-type change, so the old widget dies
            // inside `AnyView::rebuild` and a fresh one takes its pod.
            let next: AnyView<()> = swap_leaf().into_any();
            rebuild_child::<(), _>(&prev, &next, &mut pod, &mut build(&mut counter));
            assert!(
                !pod.is_focused(),
                "a swapped-in widget must not inherit the old focus link"
            );
            frust_core::take_focus_orphaned()
        }

        assert!(
            swap_wrapped_child(&mut ctx),
            "a live focus path dying inside a wrapper's type swap releases the session"
        );
        assert!(
            !swap_wrapped_child(&mut blurred_ctx),
            "the same swap over a stale flag below a cleared link marks nothing"
        );
    }

    /// The negative guard for the site above: a same-type, content-only rebuild
    /// through a wrapper keeps the focus path (Flutter's retention invariant),
    /// so it must neither clear the flag nor mark — a mark here would drop the
    /// keyboard on every frame a padded field re-renders.
    #[test]
    fn a_wrapper_content_only_rebuild_keeps_focus_and_marks_nothing() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: AnyView<()> = leaf_any(10.0, 10.0);
        let mut pod = build_child(&prev, &mut ctx(&mut counter));
        pod.set_focused(true);

        let next: AnyView<()> = leaf_any(20.0, 20.0);
        rebuild_child::<(), _>(&prev, &next, &mut pod, &mut ctx(&mut counter));

        assert!(
            pod.is_focused(),
            "a content-only rebuild must not clear the recorded focus path"
        );
        assert!(
            !frust_core::take_focus_orphaned(),
            "an unchanged wrapper child must not orphan the focus session"
        );
    }

    /// The producer half of the generic-unmount focus release: a reconciler that
    /// severs a recorded focus path raises the orphan mark, which
    /// `RenderRoot::rebuild` drains into a full session release (the consumer
    /// half is pinned in `frust-core`'s
    /// `generic_unmount_orphan_releases_the_whole_session`).
    #[test]
    fn a_truncated_focused_child_marks_the_focus_orphan() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0), leaf_any(10.0, 10.0)];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        // The second child holds the recorded focus path.
        pods[1].set_focused(true);
        assert!(
            !frust_core::take_focus_orphaned(),
            "building a list orphans nothing"
        );

        // Shrink the list: the focused child is torn down and dropped.
        let next: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0)];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert_eq!(pods.len(), 1);
        assert!(
            frust_core::take_focus_orphaned(),
            "the focused child's unmount must be reported to the render root"
        );
    }

    /// The cross-branch guard for the [`teardown_child`] marking site: the same
    /// truncation as above, but with the container's own link to the root already
    /// cleared (a blur moved focus to another branch, leaving this pod's flag
    /// stale). The stale pod owns no session, so its unmount must mark nothing —
    /// marking here is what dropped the keyboard out of an unrelated, still-live
    /// field when a list recycled a row.
    #[test]
    fn a_truncated_stale_focused_child_under_a_blurred_link_marks_nothing() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0), leaf_any(10.0, 10.0)];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        // Stale: the flag is set, but the chain above this container is broken.
        pods[1].set_focused(true);

        let next: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0)];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut blurred_ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert_eq!(pods.len(), 1);
        assert!(
            !frust_core::take_focus_orphaned(),
            "a stale flag below a cleared link owns no session — releasing here \
             would kill the focus of whatever field really is focused"
        );
    }

    /// The [`cancel_active_children`] marking site (a swapped slot), pinned in
    /// both directions: it marks on a live chain and stays silent under a
    /// blurred one.
    #[test]
    fn a_swapped_slot_marks_only_on_a_live_chain() {
        // Index 0 type-swaps (Leaf -> SwapLeaf) and holds the focus flag, so its
        // recorded path is cleared.
        fn swap_focused_slot(build: &mut dyn FnMut(&mut u64) -> BuildCtx<'_>) -> bool {
            let _ = frust_core::take_focus_orphaned();
            let mut counter = 0u64;
            let prev: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0), leaf_any(10.0, 10.0)];
            let mut pods: Vec<ChildPod> = prev
                .iter()
                .map(|v| build_child(v, &mut ctx(&mut counter)))
                .collect();
            pods[0].set_focused(true);
            let next: Vec<AnyView<()>> = vec![swap_leaf().into_any(), leaf_any(10.0, 10.0)];
            rebuild_children(
                &prev,
                &next,
                &mut pods,
                &mut build(&mut counter),
                |v: &AnyView<()>| v,
                |_: &AnyView<()>| None::<ChildKey>,
            );
            assert!(!pods[0].is_focused(), "the swapped slot drops the flag");
            frust_core::take_focus_orphaned()
        }

        assert!(
            swap_focused_slot(&mut ctx),
            "a live focus link cleared in a swapped slot releases the session"
        );
        assert!(
            !swap_focused_slot(&mut blurred_ctx),
            "the same clear over a stale flag below a cleared link marks nothing"
        );
    }

    /// The keyed reconciler's type-swap marking site, pinned in both directions:
    /// a key reused for a different concrete type breaks identity, so a *live*
    /// focus link dies with it — but a stale one under a blurred ancestor does
    /// not.
    #[test]
    fn a_keyed_type_swap_marks_only_on_a_live_chain() {
        fn swap_keyed(build: &mut dyn FnMut(&mut u64) -> BuildCtx<'_>) -> bool {
            let _ = frust_core::take_focus_orphaned();
            let mut counter = 0u64;
            let key = ChildKey::new(1u32);
            let prev: Vec<(AnyView<()>, ChildKey)> = vec![(leaf_any(10.0, 10.0), key)];
            let mut pods: Vec<ChildPod> = prev
                .iter()
                .map(|c| build_child(&c.0, &mut ctx(&mut counter)))
                .collect();
            pods[0].set_focused(true);
            // Same key, different concrete view type: a swap, not a relocation.
            let next: Vec<(AnyView<()>, ChildKey)> = vec![(swap_leaf().into_any(), key)];
            rebuild_children(
                &prev,
                &next,
                &mut pods,
                &mut build(&mut counter),
                |c: &(AnyView<()>, ChildKey)| &c.0,
                |c: &(AnyView<()>, ChildKey)| Some(c.1),
            );
            assert!(!pods[0].is_focused(), "a swapped-away pod drops the flag");
            frust_core::take_focus_orphaned()
        }

        assert!(
            swap_keyed(&mut ctx),
            "a live focus path dying inside a keyed swap releases the session"
        );
        assert!(
            !swap_keyed(&mut blurred_ctx),
            "a stale flag dying inside a keyed swap releases nothing"
        );
    }

    /// The chain must compose through **nesting**, root → container → child: the
    /// blur clears the link at the nearest common ancestor (the outer container's
    /// pod), and the leaf's own flag two levels down stays stale. Tearing that
    /// leaf out must mark nothing — while the identical teardown with the outer
    /// link intact must still mark.
    #[test]
    fn the_focus_chain_composes_through_nested_containers() {
        fn drop_inner_leaf(outer_link_focused: bool) -> bool {
            let _ = frust_core::take_focus_orphaned();
            let mut counter = 0u64;
            let prev: Vec<AnyView<()>> = vec![any(NestView {
                children: vec![leaf_any(10.0, 10.0)],
            })];
            let mut pods: Vec<ChildPod> = prev
                .iter()
                .map(|v| build_child(v, &mut ctx(&mut counter)))
                .collect();
            // The leaf deep inside holds the focus flag either way; only the
            // OUTER link differs — that is the whole experiment.
            nest_in(&mut pods[0]).children[0].set_focused(true);
            pods[0].set_focused(outer_link_focused);

            // The inner container loses its only child (a filtered/recycled row).
            let next: Vec<AnyView<()>> = vec![any(NestView { children: vec![] })];
            rebuild_children(
                &prev,
                &next,
                &mut pods,
                &mut ctx(&mut counter),
                |v: &AnyView<()>| v,
                |_: &AnyView<()>| None::<ChildKey>,
            );
            assert!(
                nest_in(&mut pods[0]).children.is_empty(),
                "the inner child was torn down"
            );
            frust_core::take_focus_orphaned()
        }

        assert!(
            drop_inner_leaf(true),
            "an unbroken chain root→container→leaf is a live session; its unmount releases it"
        );
        assert!(
            !drop_inner_leaf(false),
            "a cleared link at the nearest common ancestor makes every flag below it inert"
        );
    }

    /// The negative guard: an ordinary content-only rebuild keeps the focus path
    /// (Flutter's retention invariant) and must therefore orphan nothing — a mark
    /// raised here would drop the keyboard on every frame.
    #[test]
    fn a_content_only_rebuild_marks_no_focus_orphan() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0), leaf_any(10.0, 10.0)];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        pods[1].set_focused(true);

        let next: Vec<AnyView<()>> = vec![leaf_any(20.0, 20.0), leaf_any(20.0, 20.0)];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert!(pods[1].is_focused(), "the focus path survives intact");
        assert!(
            !frust_core::take_focus_orphaned(),
            "an unchanged child must not orphan the focus session"
        );
    }

    /// An erased two-arm child for the list tests: `Leaf` on the left,
    /// `SwapLeaf` on the right. The `AnyView`'s concrete type is the same
    /// `Either` on both arms, so only the enum's own report reveals a swap.
    fn either_any(right: bool) -> AnyView<()> {
        type Arms = crate::Either<crate::test_support::Leaf, crate::test_support::SwapLeaf>;
        if right {
            any(Arms::Right(swap_leaf()))
        } else {
            any(Arms::Left(leaf(10.0, 10.0)))
        }
    }

    /// The positional reconciler treats an `Either` arm swap at index `i` like an
    /// `AnyView` type swap there: the swapped slot's capture is dropped and its
    /// focus cleared, while every other pod (before or after it) keeps its
    /// recorded capture and focus.
    #[test]
    fn a_positional_either_arm_swap_clears_only_the_swapped_slot() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![
            leaf_any(10.0, 10.0),
            either_any(false),
            leaf_any(10.0, 10.0),
        ];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        pods[0].set_focused(true);
        pods[1].set_active(true);
        pods[1].set_focused(true);
        pods[2].set_active(true);
        pods[2].set_focused(true);

        let next: Vec<AnyView<()>> =
            vec![leaf_any(10.0, 10.0), either_any(true), leaf_any(10.0, 10.0)];
        let flags = rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert!(flags.needs_layout());
        assert!(pods[0].is_focused(), "an earlier sibling keeps its focus");
        assert!(
            !pods[1].is_active(),
            "the swapped slot's capture is dropped"
        );
        assert!(!pods[1].is_focused(), "the swapped slot's focus is cleared");
        assert!(pods[2].is_active(), "a later sibling keeps its capture");
        assert!(pods[2].is_focused(), "a later sibling keeps its focus");
        assert!(
            frust_core::take_focus_orphaned(),
            "the swapped slot held live focus"
        );
    }

    /// The orphan mark is raised only when the swapped slot itself held live
    /// focus: a focused sibling elsewhere does not raise it.
    #[test]
    fn a_swap_marks_orphan_only_when_the_swapped_slot_held_focus() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![either_any(false), leaf_any(10.0, 10.0)];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        pods[1].set_focused(true);
        let next: Vec<AnyView<()>> = vec![either_any(true), leaf_any(10.0, 10.0)];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert!(pods[1].is_focused(), "the later focused sibling is intact");
        assert!(
            !frust_core::take_focus_orphaned(),
            "a swap elsewhere must not release the focus session"
        );
    }

    /// Two swaps at indices 0 and 2 of four leave indices 1 and 3 untouched.
    #[test]
    fn two_swaps_leave_the_siblings_between_and_after_untouched() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![
            either_any(false),
            leaf_any(10.0, 10.0),
            either_any(false),
            leaf_any(10.0, 10.0),
        ];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        for pod in pods.iter_mut() {
            pod.set_active(true);
            pod.set_focused(true);
        }
        let next: Vec<AnyView<()>> = vec![
            either_any(true),
            leaf_any(10.0, 10.0),
            either_any(true),
            leaf_any(10.0, 10.0),
        ];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        for i in [0, 2] {
            assert!(!pods[i].is_active() && !pods[i].is_focused(), "slot {i}");
        }
        for i in [1, 3] {
            assert!(pods[i].is_active() && pods[i].is_focused(), "slot {i}");
        }
        let _ = frust_core::take_focus_orphaned();
    }

    /// A swap at index 0 that comes with a grow (`[A, B] -> [X, A, B]`, an item
    /// inserted on top): pod 1 keeps its type but now holds `A`'s content, so its
    /// capture and focus are cleared rather than handed to the shifted content.
    #[test]
    fn a_swap_with_a_grow_clears_the_shifted_pods() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0), leaf_any(20.0, 20.0)];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        pods[1].set_active(true);
        pods[1].set_focused(true);

        let next: Vec<AnyView<()>> = vec![
            swap_leaf().into_any(),
            leaf_any(10.0, 10.0),
            leaf_any(20.0, 20.0),
        ];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert_eq!(pods.len(), 3);
        assert!(
            !pods[1].is_active(),
            "the shifted pod's capture is cancelled"
        );
        assert!(!pods[1].is_focused(), "the shifted pod's focus is cleared");
        assert!(
            frust_core::take_focus_orphaned(),
            "the shifted pod held live focus, so the session is released"
        );
    }

    /// A swap at index 0 that comes with a shrink (`[X, B, B] -> [B, B]`, an
    /// item removed from the top) clears every surviving pod from the swap on.
    #[test]
    fn a_swap_with_a_shrink_clears_the_survivors_from_the_swap_on() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![
            swap_leaf().into_any(),
            leaf_any(10.0, 10.0),
            leaf_any(10.0, 10.0),
        ];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        pods[1].set_active(true);
        pods[1].set_focused(true);
        pods[2].set_active(true);

        let next: Vec<AnyView<()>> = vec![leaf_any(10.0, 10.0), leaf_any(10.0, 10.0)];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert_eq!(pods.len(), 2);
        for (i, pod) in pods.iter().enumerate() {
            assert!(!pod.is_active() && !pod.is_focused(), "slot {i}");
        }
        assert!(
            frust_core::take_focus_orphaned(),
            "a surviving pod held live focus, so the session is released"
        );
    }

    /// The keyed reconciler treats a key-matched `Either` arm swap like a key
    /// reused for a different concrete type: identity broke, so the pod's
    /// capture and focus links are dropped.
    #[test]
    fn a_keyed_either_arm_swap_clears_the_pod() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let key = ChildKey::new(1u32);
        let prev: Vec<(AnyView<()>, ChildKey)> = vec![(either_any(false), key)];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|c| build_child(&c.0, &mut ctx(&mut counter)))
            .collect();
        pods[0].set_active(true);
        pods[0].set_focused(true);

        let next: Vec<(AnyView<()>, ChildKey)> = vec![(either_any(true), key)];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |c: &(AnyView<()>, ChildKey)| &c.0,
            |c: &(AnyView<()>, ChildKey)| Some(c.1),
        );
        assert!(
            !pods[0].is_active(),
            "the arm-swapped pod's capture is dropped"
        );
        assert!(
            !pods[0].is_focused(),
            "the arm-swapped pod's focus is dropped"
        );
        assert!(frust_core::take_focus_orphaned());

        // The same key on the same arm is a relocation-free content rebuild.
        pods[0].set_active(true);
        pods[0].set_focused(true);
        let again: Vec<(AnyView<()>, ChildKey)> = vec![(either_any(true), key)];
        rebuild_children(
            &next,
            &again,
            &mut pods,
            &mut ctx(&mut counter),
            |c: &(AnyView<()>, ChildKey)| &c.0,
            |c: &(AnyView<()>, ChildKey)| Some(c.1),
        );
        assert!(pods[0].is_active() && pods[0].is_focused());
        assert!(!frust_core::take_focus_orphaned());
    }

    /// An `Either` swap inside a column-like container's child, inside an outer
    /// pod: the container's own reconciler consumes the report and clears the
    /// inner pod; the outer pod (whose widget, the container, survived) keeps
    /// its capture and focus.
    #[test]
    fn an_either_swap_inside_a_container_child_clears_only_the_inner_pod() {
        let _ = frust_core::take_focus_orphaned();
        let mut counter = 0u64;
        let prev: Vec<AnyView<()>> = vec![any(NestView {
            children: vec![either_any(false)],
        })];
        let mut pods: Vec<ChildPod> = prev
            .iter()
            .map(|v| build_child(v, &mut ctx(&mut counter)))
            .collect();
        pods[0].set_active(true);
        pods[0].set_focused(true);
        let inner = &mut nest_in(&mut pods[0]).children[0];
        inner.set_active(true);
        inner.set_focused(true);

        let next: Vec<AnyView<()>> = vec![any(NestView {
            children: vec![either_any(true)],
        })];
        rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx(&mut counter),
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert!(pods[0].is_active(), "the outer pod keeps its capture");
        assert!(pods[0].is_focused(), "the outer pod keeps its focus");
        let inner = &nest_in(&mut pods[0]).children[0];
        assert!(
            !inner.is_active(),
            "the inner swapped pod's capture is dropped"
        );
        assert!(
            !inner.is_focused(),
            "the inner swapped pod's focus is dropped"
        );
        assert!(frust_core::take_focus_orphaned());
    }
}

/// Typed child slots: [`build_child`]/[`rebuild_child`]/[`teardown_child`]
/// driven with a concrete `V` through the hand-written `Wrap<V> { child: V }`
/// container — a concrete leaf (stored once, reconciled in place), an
/// [`Either`](crate::Either) / `EitherOf3` (an arm swap reported to the pod, so
/// it gets the `AnyView` swap semantics), and an [`AnyView`] (the documented
/// swap semantics, unchanged).
#[cfg(test)]
mod typed_child_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::test_support::{leaf_any, swap_leaf};
    use crate::{Either, EitherOf3};
    use frust_core::{
        BoxConstraints, DiscardScene, FrameTime, LayoutCtx, PaintCtx, PaintScene, RenderRoot,
        take_focus_orphaned,
    };
    use kurbo::Size;

    type Log = Rc<RefCell<Vec<String>>>;

    /// A one-child container generic over its child's view type — the shape a
    /// typed child slot exists for: no erasure anywhere on the child's path.
    struct Wrap<V> {
        child: V,
    }

    struct WrapWidget {
        child: ChildPod,
    }

    impl<State: 'static, V: View<State>> View<State> for Wrap<V> {
        type Element = WrapWidget;

        fn build(&self, ctx: &mut BuildCtx<'_>) -> WrapWidget {
            WrapWidget {
                child: build_child(&self.child, ctx),
            }
        }

        fn rebuild(
            &self,
            prev: &Self,
            element: &mut WrapWidget,
            ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
        }

        fn teardown(&self, element: &mut WrapWidget, ctx: &mut BuildCtx<'_>) {
            teardown_child(&self.child, &mut element.child, ctx);
        }
    }

    impl Widget for WrapWidget {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            self.child.layout_child(ctx, bc)
        }

        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            self.child.paint_child(ctx, scene);
        }

        crate::authoring::visit_children!(child);
    }

    /// A fixed-size leaf that logs build / teardown / drop / paint under its tag,
    /// with a paint counter that only survives an in-place rebuild.
    struct Probe {
        tag: &'static str,
        log: Log,
    }

    struct ProbeWidget {
        tag: &'static str,
        log: Log,
        painted: u32,
    }

    impl Drop for ProbeWidget {
        fn drop(&mut self) {
            self.log.borrow_mut().push(format!("drop {}", self.tag));
        }
    }

    impl View<()> for Probe {
        type Element = ProbeWidget;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
            self.log.borrow_mut().push(format!("build {}", self.tag));
            ProbeWidget {
                tag: self.tag,
                log: Rc::clone(&self.log),
                painted: 0,
            }
        }

        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut ProbeWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }

        fn teardown(&self, _element: &mut ProbeWidget, _ctx: &mut BuildCtx<'_>) {
            self.log.borrow_mut().push(format!("teardown {}", self.tag));
        }
    }

    impl Widget for ProbeWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(10.0, 10.0))
        }

        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            self.painted += 1;
            self.log
                .borrow_mut()
                .push(format!("paint {} #{}", self.tag, self.painted));
        }
    }

    fn probe(tag: &'static str, log: &Log) -> Probe {
        Probe {
            tag,
            log: Rc::clone(log),
        }
    }

    fn new_log() -> Log {
        Rc::new(RefCell::new(Vec::new()))
    }

    fn drain(log: &Log) -> Vec<String> {
        std::mem::take(&mut *log.borrow_mut())
    }

    /// Reach the [`WrapWidget`] inside a pod built from a `Wrap<_>` — a concrete
    /// view, so the pod holds it boxed **once**.
    fn wrap_in(pod: &mut ChildPod) -> &mut WrapWidget {
        pod.widget_mut()
            .downcast_mut::<WrapWidget>()
            .expect("a concrete view's element is stored single-boxed")
    }

    #[test]
    fn a_concrete_child_is_stored_once_and_rebuilt_in_place() {
        let log = new_log();
        let mut root: RenderRoot<(), Wrap<Probe>> = RenderRoot::new();
        let mut state = ();
        let mut logic = |_: &mut ()| Wrap {
            child: probe("a", &log),
        };
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root.paint(&mut DiscardScene, FrameTime::from_nanos(0));
        root.paint(&mut DiscardScene, FrameTime::from_nanos(1));
        assert_eq!(drain(&log), ["build a", "paint a #1", "paint a #2"]);

        // Same concrete child: reconciled in place, the paint counter survives.
        root.rebuild(&mut logic, &mut state);
        root.layout(Size::new(100.0, 100.0));
        root.paint(&mut DiscardScene, FrameTime::from_nanos(2));
        assert_eq!(drain(&log), ["paint a #3"]);

        // Tooling sees the leaf's own type under the wrapper.
        let nodes = root.inspect();
        let child = nodes
            .iter()
            .find(|n| n.depth == 1)
            .expect("the wrapper publishes its child pod");
        assert!(
            child.type_name.ends_with("ProbeWidget"),
            "inspect reports the leaf's own type, got {}",
            child.type_name
        );
    }

    #[test]
    fn a_concrete_child_pod_holds_the_element_single_boxed_and_tears_it_down() {
        let log = new_log();
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let view = Wrap {
            child: probe("a", &log),
        };
        let mut pod = build_child(&view, &mut ctx);
        let wrap = wrap_in(&mut pod);
        assert!(
            wrap.child
                .widget_mut()
                .downcast_mut::<ProbeWidget>()
                .is_some(),
            "the leaf's element sits directly in its pod, not behind a second box"
        );
        assert!(wrap.child.type_name().ends_with("ProbeWidget"));

        // A concrete rebuild never reports a swap.
        let next = Wrap {
            child: probe("a", &log),
        };
        let (flags, swapped) = rebuild_child_tracked(&view, &next, &mut pod, &mut ctx);
        assert_eq!(flags, ChangeFlags::NONE);
        assert!(!swapped, "a concrete child's element type cannot change");

        teardown_child(&next, &mut pod, &mut ctx);
        assert_eq!(drain(&log), ["build a", "teardown a"]);
    }

    #[test]
    fn an_either_child_swaps_arms_through_either() {
        let log = new_log();
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let _ = take_focus_orphaned();

        // A pod whose typed child is the `Either` itself.
        let a: Either<Probe, Probe> = Either::Left(probe("a", &log));
        let mut pod = build_child(&a, &mut ctx);
        assert_eq!(drain(&log), ["build a"]);
        // The pod holds the recorded focus path, so the chain into `Either`'s
        // rebuild is live.
        pod.set_focused(true);

        let b: Either<Probe, Probe> = Either::Right(probe("b", &log));
        let (flags, swapped) = rebuild_child_tracked(&a, &b, &mut pod, &mut ctx);
        assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
        assert!(
            swapped,
            "both arms share one element type, but Either reports the arm swap \
             (BuildCtx::mark_element_replaced), so the pod sees a swap like an AnyView one"
        );
        assert_eq!(drain(&log), ["teardown a", "build b", "drop a"]);
        assert!(
            take_focus_orphaned(),
            "Either raises the focus orphan itself on a live chain"
        );

        teardown_child(&b, &mut pod, &mut ctx);
        assert_eq!(drain(&log), ["teardown b"]);
    }

    /// What `rebuild_child` left on a `Wrap<V>` after one rebuild of its typed
    /// child: the wrapper pod's own focus link, the child pod's capture and focus
    /// links, and whether the focus orphan was raised.
    struct WrapOutcome {
        flags: ChangeFlags,
        outer_focused: bool,
        child_active: bool,
        child_focused: bool,
        orphaned: bool,
    }

    /// Rebuild `Wrap { child: prev }` into `Wrap { child: next }` through
    /// `rebuild_child`, with the child pod holding a capture and the focus path;
    /// `outer_focused` decides whether the wrapper's own link (and so the chain
    /// into the child) is live.
    fn rebuild_wrapped<V: View<()>>(prev: V, next: V, outer_focused: bool) -> WrapOutcome {
        let _ = take_focus_orphaned();
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev = Wrap { child: prev };
        let next = Wrap { child: next };
        let mut pod = build_child(&prev, &mut ctx);
        pod.set_focused(outer_focused);
        let child = &mut wrap_in(&mut pod).child;
        child.set_active(true);
        child.set_focused(true);

        let flags = rebuild_child(&prev, &next, &mut pod, &mut ctx);
        let orphaned = take_focus_orphaned();
        let outer_focused = pod.is_focused();
        let child = &wrap_in(&mut pod).child;
        WrapOutcome {
            flags,
            outer_focused,
            child_active: child.is_active(),
            child_focused: child.is_focused(),
            orphaned,
        }
    }

    /// Assert the swap semantics an `AnyView` concrete-type swap gets
    /// (`an_erased_child_keeps_the_swap_semantics`), on both chains.
    fn assert_swap_semantics(live: WrapOutcome, blurred: WrapOutcome, what: &str) {
        assert_eq!(
            live.flags,
            ChangeFlags::LAYOUT | ChangeFlags::PAINT,
            "{what}"
        );
        assert!(
            live.outer_focused,
            "{what}: the wrapper itself was not swapped, so its own link stands"
        );
        assert!(
            !live.child_active,
            "{what}: the fresh arm never saw the Down, so the capture is dropped"
        );
        assert!(
            !live.child_focused,
            "{what}: the fresh arm never claimed focus, so the link is dropped"
        );
        assert!(
            live.orphaned,
            "{what}: a live focus path died inside the swap"
        );

        assert!(
            !blurred.child_active,
            "{what}: dropped on a blurred chain too"
        );
        assert!(
            !blurred.child_focused,
            "{what}: dropped on a blurred chain too"
        );
        assert!(
            !blurred.orphaned,
            "{what}: the same swap below a cleared link owns no session to lose"
        );
    }

    /// Assert a same-arm rebuild kept every recorded path and marked nothing.
    fn assert_kept(outcome: WrapOutcome, what: &str) {
        assert!(
            outcome.child_active,
            "{what}: the in-flight capture survives"
        );
        assert!(outcome.child_focused, "{what}: the focus path survives");
        assert!(outcome.outer_focused, "{what}: the wrapper's link survives");
        assert!(
            !outcome.orphaned,
            "{what}: an in-place rebuild orphans nothing"
        );
    }

    #[test]
    fn an_either_arm_swap_drops_the_child_pod_capture_and_focus() {
        let log = new_log();
        let swap = |outer_focused| {
            rebuild_wrapped::<Either<Probe, Probe>>(
                Either::Left(probe("a", &log)),
                Either::Right(probe("b", &log)),
                outer_focused,
            )
        };
        assert_swap_semantics(swap(true), swap(false), "Either Left -> Right");
    }

    #[test]
    fn an_either_of_3_arm_swap_drops_the_child_pod_capture_and_focus() {
        let log = new_log();
        let swap = |outer_focused| {
            rebuild_wrapped::<EitherOf3<Probe, Probe, Probe>>(
                EitherOf3::A(probe("a", &log)),
                EitherOf3::C(probe("c", &log)),
                outer_focused,
            )
        };
        assert_swap_semantics(swap(true), swap(false), "EitherOf3 A -> C");
    }

    #[test]
    fn a_same_arm_rebuild_keeps_the_child_pod_capture_and_focus() {
        let log = new_log();
        let kept = rebuild_wrapped::<Either<Probe, Probe>>(
            Either::Left(probe("a", &log)),
            Either::Left(probe("a", &log)),
            true,
        );
        assert_eq!(kept.flags, ChangeFlags::NONE);
        assert_kept(kept, "Either Left -> Left");

        let kept = rebuild_wrapped::<EitherOf3<Probe, Probe, Probe>>(
            EitherOf3::B(probe("b", &log)),
            EitherOf3::B(probe("b", &log)),
            true,
        );
        assert_eq!(kept.flags, ChangeFlags::NONE);
        assert_kept(kept, "EitherOf3 B -> B");

        // The tracked rebuild itself reports no swap for a same-arm rebuild.
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let a: Either<Probe, Probe> = Either::Left(probe("a", &log));
        let mut pod = build_child(&a, &mut ctx);
        let (_, swapped) = rebuild_child_tracked(&a, &a, &mut pod, &mut ctx);
        assert!(!swapped, "a same-arm rebuild keeps the widget");
    }

    #[test]
    fn an_inline_nested_either_swap_reaches_the_enclosing_pod() {
        // `Either<Either<A, B>, C>`: the outer enum stays on `Left` and the inner
        // one swaps. No pod sits between them, so the inner report propagates
        // through the outer enum's same-arm rebuild to the pod holding both.
        let log = new_log();
        type Nested = Either<Either<Probe, Probe>, Probe>;
        let swap = |outer_focused| {
            rebuild_wrapped::<Nested>(
                Either::Left(Either::Left(probe("a", &log))),
                Either::Left(Either::Right(probe("b", &log))),
                outer_focused,
            )
        };
        assert_swap_semantics(swap(true), swap(false), "inline inner arm swap");
    }

    #[test]
    fn an_either_swap_inside_a_nested_pod_clears_only_that_pod() {
        // `Wrap<Wrap<Either>>`: the Either sits in the INNER wrapper's pod, which
        // consumes its own report; the outer wrapper's child pod (holding the
        // inner wrapper, whose widget survived) keeps its flags.
        let log = new_log();
        let _ = take_focus_orphaned();
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev: Wrap<Wrap<Either<Probe, Probe>>> = Wrap {
            child: Wrap {
                child: Either::Left(probe("a", &log)),
            },
        };
        let next: Wrap<Wrap<Either<Probe, Probe>>> = Wrap {
            child: Wrap {
                child: Either::Right(probe("b", &log)),
            },
        };
        let mut pod = build_child(&prev, &mut ctx);
        pod.set_focused(true);
        let outer_child = &mut wrap_in(&mut pod).child;
        outer_child.set_active(true);
        outer_child.set_focused(true);
        let inner_child = &mut wrap_in(outer_child).child;
        inner_child.set_active(true);
        inner_child.set_focused(true);

        let (flags, swapped) = rebuild_child_tracked(&prev, &next, &mut pod, &mut ctx);
        assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
        assert!(
            !swapped,
            "the inner pod consumed the report; the outermost widget survived"
        );
        assert!(pod.is_focused());
        let outer_child = &mut wrap_in(&mut pod).child;
        assert!(
            outer_child.is_active(),
            "the outer child pod keeps its capture"
        );
        assert!(
            outer_child.is_focused(),
            "the outer child pod keeps its focus"
        );
        let inner_child = &wrap_in(outer_child).child;
        assert!(
            !inner_child.is_active(),
            "the swapped pod's capture is dropped"
        );
        assert!(
            !inner_child.is_focused(),
            "the swapped pod's focus is dropped"
        );
        assert!(
            take_focus_orphaned(),
            "a live focus path died inside the swap"
        );
    }

    /// Swap `Wrap<AnyView<()>>`'s child Leaf -> SwapLeaf with a capture and the
    /// focus path recorded on the child pod; `outer_focused` decides whether the
    /// wrapper's own link (and so the chain into the child) is live.
    fn swap_an_erased_child(outer_focused: bool) -> (ChangeFlags, ChildPod, bool) {
        let _ = take_focus_orphaned();
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev: Wrap<AnyView<()>> = Wrap {
            child: leaf_any(10.0, 10.0),
        };
        let mut pod = build_child(&prev, &mut ctx);
        pod.set_focused(outer_focused);
        let inner = &mut wrap_in(&mut pod).child;
        inner.set_active(true);
        inner.set_focused(true);

        let next: Wrap<AnyView<()>> = Wrap {
            child: swap_leaf().into_any(),
        };
        let flags = rebuild_child(&prev, &next, &mut pod, &mut ctx);
        (flags, pod, take_focus_orphaned())
    }

    #[test]
    fn an_erased_child_keeps_the_swap_semantics() {
        let (flags, mut pod, orphaned) = swap_an_erased_child(true);
        assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
        assert!(
            pod.is_focused(),
            "the wrapper itself was not swapped, so its own link stands"
        );
        let inner = &wrap_in(&mut pod).child;
        assert!(!inner.is_active(), "the swapped child's capture is dropped");
        assert!(
            !inner.is_focused(),
            "the swapped child's focus link is dropped"
        );
        assert!(orphaned, "a live focus path died inside the swap");

        let (flags, mut pod, orphaned) = swap_an_erased_child(false);
        assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
        assert!(!wrap_in(&mut pod).child.is_active());
        assert!(
            !orphaned,
            "the same swap below a cleared link owns no session to lose"
        );
    }
}

/// Focus-path routing tests for [`route_event`]/[`route_event_single`]: Key/IME
/// events reach only the focused child (including through a nested container),
/// an unclaimed press leaves the chain to the root, a second focus request moves focus,
/// `ApplyEditingState` routes to the focused child, a published IME surface
/// bubbles up, and the capture and focus paths stay independent.
#[cfg(test)]
mod focus_tests {
    use super::*;
    use frust_core::{
        BoxConstraints, EditingState, EventCtx, ImeEvent, ImeState, Key, KeyEvent, LayoutCtx,
        Modifiers, PaintCtx, PaintScene,
    };
    use kurbo::{Point, Rect, Size};

    /// A leaf that: on a pointer `Down` optionally requests focus and records
    /// `id + 100`; on a `Move` (capture path) records `id + 200`; on a Key/IME
    /// event records `id` and optionally publishes an IME surface. All state is a
    /// shared `Vec<u32>` so tests can assert *which* leaf saw *what*.
    struct KeyLeaf {
        id: u32,
        takes_focus: bool,
        publish_ime: bool,
    }

    impl Widget for KeyLeaf {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match event {
                InputEvent::Pointer(p) => match p.phase {
                    PointerPhase::Down => {
                        if self.takes_focus {
                            ctx.request_focus();
                        }
                        ctx.state_mut::<Vec<u32>>().push(self.id + 100);
                        EventResult::Handled
                    }
                    PointerPhase::Move => {
                        ctx.state_mut::<Vec<u32>>().push(self.id + 200);
                        EventResult::Handled
                    }
                    _ => EventResult::Handled,
                },
                InputEvent::Key(_) | InputEvent::Ime(_) => {
                    ctx.state_mut::<Vec<u32>>().push(self.id);
                    if self.publish_ime {
                        ctx.publish_ime_state(ImeState {
                            active: true,
                            editing: EditingState {
                                text: format!("leaf{}", self.id),
                                selection_base: 1,
                                selection_extent: 1,
                                composing_base: -1,
                                composing_extent: -1,
                            },
                            caret: Some(Rect::new(0.0, 0.0, 1.0, 10.0)),
                            hints: Default::default(),
                            suppress_soft_keyboard: false,
                            keyboard_type: frust_core::KeyboardType::Text,
                        });
                    }
                    EventResult::Handled
                }
                _ => EventResult::Ignored,
            }
        }
    }

    /// A minimal multi-child container: stacks its children vertically (each 10
    /// tall at the given width) and routes events through [`route_event`] — the
    /// same helper the real `Flex`/`Stack` use — so focus routing is exercised
    /// through a nested container.
    struct Nest {
        children: Vec<ChildPod>,
    }

    impl Widget for Nest {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            let w = bc.max().width;
            for (i, pod) in self.children.iter_mut().enumerate() {
                pod.set_origin(Point::new(0.0, i as f64 * 10.0));
                pod.layout_child(ctx, &BoxConstraints::tight(Size::new(w, 10.0)));
            }
            Size::new(w, self.children.len() as f64 * 10.0)
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            route_event(&mut self.children, ctx, event)
        }
    }

    fn leaf_pod(id: u32, takes_focus: bool, publish_ime: bool) -> ChildPod {
        ChildPod::new(Box::new(KeyLeaf {
            id,
            takes_focus,
            publish_ime,
        }))
    }

    /// Lay out a slice of pods vertically (10 tall each at width 100) so hit
    /// testing distinguishes them: child `i` occupies `y ∈ [i*10, i*10+10)`.
    fn lay_out_vertically(pods: &mut [ChildPod]) {
        let mut lctx = LayoutCtx::new();
        for (i, pod) in pods.iter_mut().enumerate() {
            pod.set_origin(Point::new(0.0, i as f64 * 10.0));
            pod.layout_child(&mut lctx, &BoxConstraints::tight(Size::new(100.0, 10.0)));
        }
    }

    fn down(y: f64) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: Point::new(5.0, y),
            button: PointerButton::Primary,
        })
    }

    fn mv(y: f64) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Move,
            position: Point::new(5.0, y),
            button: PointerButton::Primary,
        })
    }

    fn key() -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Character("a".to_string()),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn ime_apply() -> InputEvent {
        InputEvent::Ime(ImeEvent::ApplyEditingState(EditingState {
            text: "sync".to_string(),
            selection_base: 4,
            selection_extent: 4,
            composing_base: -1,
            composing_extent: -1,
        }))
    }

    // `state` must be a concrete `&mut Vec<u32>`: it is erased to `&mut dyn Any`
    // and the leaves recover it with `state_mut::<Vec<u32>>()`, so a slice would
    // fail the downcast.
    #[allow(clippy::ptr_arg)]
    fn route(children: &mut [ChildPod], state: &mut Vec<u32>, event: &InputEvent) -> EventResult {
        let mut ctx = EventCtx::new(state, Point::ZERO, Size::new(100.0, 100.0));
        route_event(children, &mut ctx, event)
    }

    #[test]
    fn key_routes_only_to_focused_child() {
        let mut children = vec![leaf_pod(1, true, false), leaf_pod(2, true, false)];
        lay_out_vertically(&mut children);
        let mut state = Vec::new();

        // Tap child 2 (y in [10,20)) → it requests focus.
        route(&mut children, &mut state, &down(15.0));
        assert!(children[1].is_focused());
        assert!(!children[0].is_focused());
        state.clear();

        // A Key event reaches ONLY the focused child (id 2), never child 1.
        route(&mut children, &mut state, &key());
        assert_eq!(state, vec![2]);
    }

    #[test]
    fn key_reaches_focused_leaf_through_nested_container() {
        // Outer container holds one Nest; the Nest holds two leaves.
        let inner = vec![leaf_pod(1, true, false), leaf_pod(2, true, false)];
        let mut nest = Nest { children: inner };
        // Lay out the nest so its inner children get real geometry.
        {
            let mut lctx = LayoutCtx::new();
            nest.layout(&mut lctx, &BoxConstraints::tight(Size::new(100.0, 20.0)));
        }
        let mut outer = vec![ChildPod::new(Box::new(nest))];
        outer[0].set_origin(Point::ZERO);
        {
            let mut lctx = LayoutCtx::new();
            outer[0].layout_child(&mut lctx, &BoxConstraints::tight(Size::new(100.0, 20.0)));
        }
        let mut state = Vec::new();

        // Tap the second inner leaf (y in [10,20)) → focus chain nest→leaf2.
        route(&mut outer, &mut state, &down(15.0));
        assert!(outer[0].is_focused(), "the nest records the focus path");
        state.clear();

        // Key routes outer→nest→leaf2 only.
        route(&mut outer, &mut state, &key());
        assert_eq!(state, vec![2]);
    }

    #[test]
    fn an_unclaimed_press_leaves_the_focus_chain_to_the_root() {
        // Child 1 takes focus; child 2 does NOT (a non-editable widget).
        let mut children = vec![leaf_pod(1, true, false), leaf_pod(2, false, false)];
        lay_out_vertically(&mut children);
        let mut state = Vec::new();

        route(&mut children, &mut state, &down(5.0)); // focus child 1
        assert!(children[0].is_focused());

        // A press on child 2 claims nothing, so the router keeps the link: only
        // the root knows whether the gesture ends as a tap (a blur, applied at
        // its `Up` by epoch) or as a drag (no blur). With no root here, nothing
        // ends the session.
        route(&mut children, &mut state, &down(15.0));
        assert!(
            children[0].is_focused(),
            "an unclaimed press does not clear the focused child's link"
        );
        assert!(!children[1].is_focused());
        state.clear();

        // The focused child still takes the keyboard.
        route(&mut children, &mut state, &key());
        assert_eq!(state, vec![1]);
    }

    #[test]
    fn tap_inside_focused_widget_keeps_focus() {
        // A focused widget re-tapped keeps focus (Down inside focused widget).
        let mut children = vec![leaf_pod(1, true, false), leaf_pod(2, false, false)];
        lay_out_vertically(&mut children);
        let mut state = Vec::new();

        route(&mut children, &mut state, &down(5.0)); // focus child 1
        route(&mut children, &mut state, &down(5.0)); // tap child 1 again
        assert!(
            children[0].is_focused(),
            "a tap inside the focused widget keeps focus"
        );
        state.clear();
        route(&mut children, &mut state, &key());
        assert_eq!(state, vec![1]);
    }

    #[test]
    fn second_focus_request_moves_focus() {
        let mut children = vec![leaf_pod(1, true, false), leaf_pod(2, true, false)];
        lay_out_vertically(&mut children);
        let mut state = Vec::new();

        route(&mut children, &mut state, &down(5.0)); // focus child 1
        assert!(children[0].is_focused());
        route(&mut children, &mut state, &down(15.0)); // focus child 2
        assert!(children[1].is_focused());
        assert!(!children[0].is_focused(), "focus moved off child 1");
        state.clear();

        route(&mut children, &mut state, &key());
        assert_eq!(
            state,
            vec![2],
            "key now reaches only the newly focused child"
        );
    }

    #[test]
    fn ime_apply_routes_to_focused_child() {
        let mut children = vec![leaf_pod(1, true, false), leaf_pod(2, true, false)];
        lay_out_vertically(&mut children);
        let mut state = Vec::new();

        route(&mut children, &mut state, &down(15.0)); // focus child 2
        state.clear();
        route(&mut children, &mut state, &ime_apply());
        assert_eq!(state, vec![2]);
    }

    #[test]
    fn capture_and_focus_paths_are_independent() {
        // Child 1 holds the capture (active) path; child 2 holds the focus path.
        let mut children = vec![leaf_pod(1, false, false), leaf_pod(2, false, false)];
        lay_out_vertically(&mut children);
        children[0].set_active(true);
        children[1].set_focused(true);
        let mut state = Vec::new();

        // A Move routes down the capture path → child 1 only (id+200).
        route(&mut children, &mut state, &mv(999.0));
        assert_eq!(state, vec![201]);
        state.clear();

        // A Key routes down the focus path → child 2 only (id).
        route(&mut children, &mut state, &key());
        assert_eq!(state, vec![2]);

        // Both paths survive intact.
        assert!(children[0].is_active());
        assert!(children[1].is_focused());
    }
}

/// The layout-skip dirty source of the reconcilers: a child whose rebuild
/// reports `LAYOUT` (or swaps its widget) leaves its pod layout-dirty; a
/// `PAINT`-only or no-op rebuild leaves it clean.
#[cfg(test)]
mod layout_skip_tests {
    use super::*;
    use frust_core::{BoxConstraints, BuildCtx, LayoutCtx, PaintCtx, PaintScene, any};
    use kurbo::Size;

    /// A leaf whose rebuild reports exactly the flags its view carries.
    struct FlagView(ChangeFlags);

    struct FlagWidget;

    impl View<()> for FlagView {
        type Element = FlagWidget;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> FlagWidget {
            FlagWidget
        }

        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut FlagWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            self.0
        }
    }

    impl Widget for FlagWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(10.0, 10.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    /// A different concrete type, for a swap.
    struct OtherView;

    impl View<()> for OtherView {
        type Element = FlagWidget;

        fn build(&self, _ctx: &mut BuildCtx<'_>) -> FlagWidget {
            FlagWidget
        }

        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut FlagWidget,
            _ctx: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    /// Lay `pod` out once through a plain context, which clears its dirty flag.
    fn clean(pod: &mut ChildPod) {
        pod.layout_child(
            &mut LayoutCtx::new(),
            &BoxConstraints::loose(Size::new(50.0, 50.0)),
        );
        assert!(!pod.is_layout_dirty());
    }

    #[test]
    fn rebuild_child_marks_the_pod_on_layout_only() {
        let mut counter = 0;
        let mut ctx = BuildCtx::new(&mut counter);
        let mut pod = build_child(&FlagView(ChangeFlags::NONE), &mut ctx);
        assert!(pod.is_layout_dirty(), "a freshly built pod starts dirty");
        clean(&mut pod);

        let none = FlagView(ChangeFlags::NONE);
        let paint = FlagView(ChangeFlags::PAINT);
        let layout = FlagView(ChangeFlags::LAYOUT);
        rebuild_child(&none, &none, &mut pod, &mut ctx);
        assert!(!pod.is_layout_dirty(), "a no-op rebuild leaves it clean");
        rebuild_child(&none, &paint, &mut pod, &mut ctx);
        assert!(!pod.is_layout_dirty(), "PAINT alone leaves it clean");
        rebuild_child(&paint, &layout, &mut pod, &mut ctx);
        assert!(pod.is_layout_dirty(), "LAYOUT dirties the pod");
    }

    #[test]
    fn rebuild_child_marks_paint_only_on_a_paint_rebuild() {
        use frust_core::DiscardScene;
        let mut counter = 0;
        let mut ctx = BuildCtx::new(&mut counter);
        let mut pod = build_child(&FlagView(ChangeFlags::NONE), &mut ctx);
        clean(&mut pod);
        pod.paint_child(
            &mut PaintCtx::new(kurbo::Point::ZERO, Size::new(50.0, 50.0)),
            &mut DiscardScene,
        );
        assert!(!pod.is_paint_dirty(), "a painted pod is paint-clean");

        let none = FlagView(ChangeFlags::NONE);
        let paint = FlagView(ChangeFlags::PAINT);
        let layout = FlagView(ChangeFlags::LAYOUT);
        rebuild_child(&none, &none, &mut pod, &mut ctx);
        assert!(!pod.is_paint_dirty(), "a no-op rebuild leaves paint clean");
        rebuild_child(&none, &paint, &mut pod, &mut ctx);
        assert!(pod.is_paint_dirty(), "PAINT dirties paint");
        assert!(!pod.is_layout_dirty(), "PAINT leaves layout clean");

        clean(&mut pod);
        pod.paint_child(
            &mut PaintCtx::new(kurbo::Point::ZERO, Size::new(50.0, 50.0)),
            &mut DiscardScene,
        );
        rebuild_child(&paint, &layout, &mut pod, &mut ctx);
        assert!(pod.is_layout_dirty() && pod.is_paint_dirty());
    }

    #[test]
    fn rebuild_children_marks_only_the_children_reporting_layout() {
        let mut counter = 0;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev: Vec<AnyView<()>> = vec![
            any(FlagView(ChangeFlags::NONE)),
            any(FlagView(ChangeFlags::NONE)),
            any(FlagView(ChangeFlags::NONE)),
        ];
        let mut pods: Vec<ChildPod> = prev.iter().map(|v| build_child(v, &mut ctx)).collect();
        pods.iter_mut().for_each(clean);

        let next: Vec<AnyView<()>> = vec![
            any(FlagView(ChangeFlags::PAINT)),
            any(FlagView(ChangeFlags::LAYOUT)),
            // A concrete-type swap: a fresh widget, laid out from scratch.
            any(OtherView),
        ];
        let flags = rebuild_children(
            &prev,
            &next,
            &mut pods,
            &mut ctx,
            |v: &AnyView<()>| v,
            |_: &AnyView<()>| None::<ChildKey>,
        );
        assert!(flags.contains(ChangeFlags::LAYOUT));
        let dirty: Vec<bool> = pods.iter().map(ChildPod::is_layout_dirty).collect();
        assert_eq!(dirty, [false, true, true]);
    }
}

/// The focus-link rule across a component boundary, driven through a real
/// `RenderRoot` over the real routers: a text field built inside its own
/// [`Component`](frust_core::Component), in `scroll_view(column(caption,
/// component))`, keeps typing through a drag that starts on the caption, and a
/// tap on the caption still blurs it at the tap's `Up`.
#[cfg(test)]
mod component_field_focus_tests {
    use std::any::Any;
    use std::cell::RefCell;
    use std::rc::Rc;

    use frust_core::{
        ChildPod, Component, DiscardScene, FrameTime, ImeEvent, InputEvent, PointerButton,
        PointerEvent, PointerPhase, RenderRoot, View, component,
    };
    use frust_text::TextContext;
    use kurbo::{Point, Size};

    use crate::{ScrollView, SizedBox, column, scroll_view, text, text_input};

    const W: f64 = 400.0;
    const H: f64 = 300.0;
    /// Inside the caption's box (the first 40 px of the page).
    const CAPTION: (f64, f64) = (10.0, 20.0);

    thread_local! {
        /// The caption is a real text run, so layout needs a text context.
        static TEXT: RefCell<TextContext> = RefCell::new(TextContext::new());
    }

    /// A field over the component's own state; every change is mirrored into
    /// `sink`, which is how the test reads what the field received.
    struct FieldComponent {
        sink: Rc<RefCell<String>>,
    }

    impl Component for FieldComponent {
        type State = String;
        fn init(&self) -> String {
            String::new()
        }
        fn build(&self, state: &mut String) -> impl View<String> {
            let sink = self.sink.clone();
            text_input(state.clone(), move |s: &mut String, v: String| {
                sink.borrow_mut().clone_from(&v);
                *s = v;
            })
        }
    }

    struct Page {
        sink: Rc<RefCell<String>>,
        clock_ms: f64,
    }

    fn page(state: &mut Page) -> ScrollView<Page> {
        let caption = SizedBox(Some(W), Some(40.0)).child(text("Caption"));
        let field = component(FieldComponent {
            sink: state.sink.clone(),
        });
        // The spacer makes the page scroll, so a drag from the caption is a
        // real scroll.
        scroll_view(
            column()
                .child(caption)
                .child(field)
                .child(SizedBox(Some(W), Some(1000.0))),
        )
    }

    type Root = RenderRoot<Page, ScrollView<Page>>;

    fn frame(root: &mut Root, state: &mut Page) {
        state.clock_ms += 16.0;
        root.rebuild(&mut page, state);
        TEXT.with_borrow_mut(|tcx| root.layout_with_text(Size::new(W, H), tcx as &mut dyn Any));
        let t = FrameTime::from_nanos((state.clock_ms * 1_000_000.0) as u64);
        root.paint(&mut DiscardScene, t);
    }

    fn touch(phase: PointerPhase, (x, y): (f64, f64)) -> InputEvent {
        InputEvent::PointerContact {
            pointer_id: frust_core::event::PointerId::touch(0),
            event: PointerEvent {
                phase,
                position: Point::new(x, y),
                button: PointerButton::Primary,
            },
        }
    }

    fn commit(text: &str) -> InputEvent {
        InputEvent::Ime(ImeEvent::Commit(text.to_string()))
    }

    /// Whether the field holds a live focus link all the way down from the root.
    fn field_link(root: &Root) -> bool {
        fn walk(pod: &ChildPod, chain: bool, out: &mut Option<bool>) {
            let chain = chain && pod.holds_live_focus();
            let widget = pod.widget();
            // By name: an erased child is boxed twice, so a downcast misses it.
            if widget.type_name().ends_with("TextInputWidget") {
                *out = Some(chain);
                return;
            }
            widget.visit_children(&mut |child| walk(child, chain, out));
        }
        let id = root.root_id().expect("root built");
        let mut out = None;
        let live = root.is_focus_active();
        root.tree()
            .pod(id)
            .expect("root pod")
            .widget()
            .visit_children(&mut |child| walk(child, live, &mut out));
        out.expect("the field is in the tree")
    }

    fn field_centre(root: &Root) -> (f64, f64) {
        let bounds = root
            .inspect()
            .into_iter()
            .find(|node| node.type_name.ends_with("TextInputWidget"))
            .expect("the field is in the tree")
            .bounds;
        (bounds.center().x, bounds.center().y)
    }

    /// Mount the page and focus the field with a tap on it; it types "a".
    fn focused() -> (Root, Page) {
        let mut state = Page {
            sink: Rc::new(RefCell::new(String::new())),
            clock_ms: 0.0,
        };
        let mut root = RenderRoot::new();
        frame(&mut root, &mut state);
        let at = field_centre(&root);
        root.event(&mut state, &touch(PointerPhase::Down, at));
        root.event(&mut state, &touch(PointerPhase::Up, at));
        frame(&mut root, &mut state);
        assert!(root.is_focus_active(), "the tap focused the field");
        assert!(field_link(&root), "the field holds the link");
        root.event(&mut state, &commit("a"));
        frame(&mut root, &mut state);
        assert_eq!(*state.sink.borrow(), "a", "the focused field types");
        (root, state)
    }

    #[test]
    fn a_drag_from_a_caption_keeps_a_component_wrapped_field_typing() {
        let (mut root, mut state) = focused();
        root.event(&mut state, &touch(PointerPhase::Down, CAPTION));
        for step in 1..=4 {
            let y = CAPTION.1 - 10.0 * f64::from(step);
            root.event(&mut state, &touch(PointerPhase::Move, (CAPTION.0, y)));
            frame(&mut root, &mut state);
        }
        root.event(
            &mut state,
            &touch(PointerPhase::Up, (CAPTION.0, CAPTION.1 - 40.0)),
        );
        frame(&mut root, &mut state);

        root.event(&mut state, &commit("bc"));
        frame(&mut root, &mut state);
        assert_eq!(
            *state.sink.borrow(),
            "abc",
            "the commit landed in the field"
        );
        assert!(root.is_focus_active(), "the session stands");
        assert!(field_link(&root), "the field holds the live link");
        let ime = root.ime_state().expect("the field publishes its surface");
        assert_eq!(ime.editing.text, "abc", "republished after the commit");
        assert!(ime.caret.is_some(), "with a caret: the field paints it");
    }

    #[test]
    fn a_tap_on_the_caption_blurs_a_component_wrapped_field() {
        let (mut root, mut state) = focused();
        root.event(&mut state, &touch(PointerPhase::Down, CAPTION));
        root.event(&mut state, &touch(PointerPhase::Up, CAPTION));
        frame(&mut root, &mut state);
        assert!(!root.is_focus_active(), "the tap ended the session");
        assert!(!field_link(&root), "no live link remains");
        root.event(&mut state, &commit("bc"));
        frame(&mut root, &mut state);
        assert_eq!(
            *state.sink.borrow(),
            "a",
            "a commit after the blur changes nothing"
        );
    }
}
