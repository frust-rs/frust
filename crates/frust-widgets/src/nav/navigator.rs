//! The navigator core: a retained page stack with imperative
//! push/pop/replace, per-page result callbacks, opaque-page paint culling, and
//! test-pinned capture/focus/IME page-switch semantics.
//!
//! # Shape
//!
//! [`navigator`] is the app-facing view fn: `navigator(controller,
//! initial_page_builder)` produces a [`NavigatorView`] whose retained
//! [`NavigatorWidget`] owns a `Vec` of page entries. The
//! **[`NavigatorController`]** is the app-state handle the app keeps in its
//! `Component::State` (a cloneable `Rc<RefCell<…>>`): it *records requested ops*
//! (`push`/`pop`/`replace`), which the widget *applies at rebuild*, never
//! self-mutating mid-event (`docs/CODE_STANDARDS.md`, "Controlled components
//! never self-mutate").
//!
//! # Op application is view-driven (at rebuild), which enqueue guarantees runs
//!
//! Structural ops are drained and applied in [`NavigatorView::rebuild`] (a
//! `BuildCtx` pass), *not* inside `NavigatorWidget::event`: building a new page
//! pod ([`crate::authoring::build_child`]) and tearing a popped one down
//! ([`crate::authoring::teardown_child`]) both need a `BuildCtx`. A rebuild runs
//! every frame only on desktop; the mobile shells gate a frame behind a run/skip
//! decision (`frust-shell-common`'s `FrameGate`) that a bare queued op does not
//! by itself satisfy, so a *programmatic* push/pop (from a background task, with
//! no triggering event) is otherwise invisible to it. [`NavigatorController::enqueue`]
//! closes that gap unconditionally: every recorded op also raises
//! [`frust_core::mark_pending_result_flush`], which the mobile frame gate peeks
//! (`FrameInputs::deferred_callbacks_pending`) as a run-forcing input independent
//! of anything else dirty — the same flag [`finalize_transition`](NavigatorWidget::finalize_transition)
//! already raises for a pop-result callback (below), reused here for a queued op
//! rather than a callback needing `&mut State`. Left ungated, a programmatic push
//! measured on device as a page mounted but painted nothing for 15+ seconds,
//! until whatever input arrived next forced a frame. On every stack mutation the
//! widget then applies the page-switch contract the structural-rebuild machinery
//! does not cover for a hand-managed stack, in that order: (a) cancel an
//! in-flight capture on the outgoing page ([`crate::authoring::cancel_pod`]'s
//! synthetic `Cancel`), (b) clear its focus flag, (c) publish a *cleared* IME
//! surface on the next paint so the platform keyboard hides deterministically
//! rather than waiting for the lazy event-pass convergence `RenderRoot`
//! otherwise relies on. On a push the outgoing page is the one being
//! **covered**.
//!
//! A [`pop`](NavigatorController::pop_with_result) result destined for a
//! pusher-registered `on_result` callback needs `&mut State` — which a rebuild
//! (`BuildCtx`) does not carry — so the callback is queued at rebuild and flushed
//! at the start of the next [`NavigatorWidget::event`] pass, where the erased
//! app state is in scope. The mark already raised at `enqueue` time is what makes
//! the *same* rebuild dispatch a non-input [`InputEvent::Housekeeping`] broadcast
//! and flush the callback before the frame ends, so a result lands on the frame
//! that produced it, not just on some later frame the gate happens to run — the
//! [`apply_pop`](NavigatorWidget::apply_pop) call site that queues the callback
//! marks it again regardless, a defensive second raise (idempotent, so free) in
//! case a future caller ever reaches it outside the op queue. Waiting on the
//! next touch instead measured on device as a sheet opening seconds after its
//! menu row — or never, when that touch went to chrome outside the navigator. An
//! eager `NavOp::Pop` delivers on the pop's own frame; an interactive edge-swipe
//! pop delivers on its settle frame, since that is where it queues (via
//! `finalize_transition`, not `enqueue` — an interactive pop is driven from
//! `NavigatorWidget::event` directly, never through the op queue, so it still
//! needs its own explicit mark). See [`NavigatorController::push_for_result`].
//!
//! A navigator torn down (a nested one leaving with its host page, or one the app
//! unmounts) has no app state to flush against, so it hands every result it still
//! holds to [`BuildCtx::defer_final`](frust_core::BuildCtx::defer_final): queued pop
//! results first, with their payloads, then an empty result for each remaining
//! page, top to bottom. They run against the enclosing state after that diff. A
//! navigator torn down by a structural change (its host page or shell removed,
//! including a router `go` that leaves a shell, such as a redirect) delivers an empty
//! result to every page still open, so an `on_result` handler must treat an empty
//! result as a dismissal. A queued push that never became a page has no callback to
//! deliver.
//!
//! # Declarative stack op
//!
//! Besides the imperative ops, the crate-internal `NavOp::SetPages` makes the stack
//! exactly a given page list. A new page with the same key as an old one retains it;
//! every other old page is removed, its result callback firing empty on the op's
//! frame. The stack commits on that frame too, whatever flight `apply_set_pages`
//! chooses.
//!
//! # Paint culling (Flutter opaque-route parity)
//!
//! Only the topmost **settled opaque** page (and any transparent pages stacked
//! above it) is laid out and painted; pages fully covered by an opaque page keep
//! their retained widgets (so their state survives) but are neither laid out nor
//! painted while covered. Layout runs unconditionally every frame, so a page
//! revealed by a pop is re-laid-out and correct on the very next frame.
//!
//! # Root overlay host
//!
//! [`overlay_host`] is the same widget wearing a different hat: a navigator whose
//! root page is the *whole app* and whose pushed pages are app-level modals, so an
//! overlay dims and blocks chrome an inner navigator's overlay cannot reach. A
//! constructor, not a second widget — everything below (input routing, R23,
//! `BackPolicy`, dismiss signals, `on_result`) applies to it unchanged.
//!
//! # Accessibility reach (R23)
//!
//! The accessibility tree follows **input routing**, not painting:
//! [`NavigatorWidget::semantics`](Widget::semantics) forwards exactly the pages
//! [`NavigatorWidget::input_routed_pages`] says an event could reach — today the
//! top page alone — and omits every other page's main-tree nodes outright: a
//! deliberate, documented exception to the forward-to-every-child container rule
//! in `docs/CODE_STANDARDS.md`, whose derivation the `semantics` doc comment
//! carries. A covered page that is still painted contributes only the floats it
//! keeps shown, which do take input (`keep_when_covered`).
//!
//! # Observation seams (reactive-free, by construction)
//!
//! Nothing outside a page's own subtree can reach into the navigator, so every
//! observation is *published* or *pushed* — never polled through the widget, and
//! never through a signal (`frust-widgets` carries no reactive dependency; signal
//! mirroring is the facade's job, as `back_glue`/`router_glue` do it). The seams
//! themselves are catalogued in `docs/WIDGETS_ARCHITECTURE.md`; what is fixed here
//! is *where* each lives and why:
//!
//! * **Transition** — a published [`TransitionState`] snapshot, on the
//!   **controller** ([`NavigatorController::transition`]) because the chrome
//!   matching page motion is a *sibling* of the navigator, not a descendant. Its
//!   own doc carries the read-timing contract.
//! * **Page visibility** — a **callback** ([`PushOptions::on_visibility`],
//!   [`NavigatorView::on_root_visibility`]) rather than a published cell, because
//!   a covered page has no pass in which to poll one. Single derivation:
//!   [`NavigatorWidget::visibility_of`], from the same `base_visible_index`
//!   layout and paint cull against.
//!
//! Neither seam changes disposal: a covering push still does **not** run a
//! page's `on_cleanup`, so its widget state survives the cover.
//!
//! # Back reach follows input routing too (R23)
//!
//! Back arbitration obeys the same reach as input and semantics: a navigator
//! whose **hosting page** is not one of its host navigator's
//! [`input_routed_pages`](NavigatorWidget::input_routed_pages) reports **no**
//! [`back_interest`](NavigatorController::back_interest), whatever its own stack
//! looks like. Otherwise a nested navigator sitting on a covered page — a
//! section stack with a detail page pushed over it — would claim the press and
//! pop a stack nobody can see, leaving the visible page put.
//!
//! The mechanism is a third published seam, and the only one that flows
//! *downward*: each [`PageEntry::reach`] is an `Rc<Cell<bool>>` its navigator
//! sets to `own_reachability && page is input-routed`, installed as an ambient
//! scope ([`with_page_reach`]) around that page's builder and subtree reconcile.
//! A navigator built anywhere under it captures the scope
//! ([`PageReach::capture`]) as its own [`NavigatorWidget::host_reach`] and ANDs
//! the host cell into what it publishes — so the invariant composes to any
//! depth with no tree walk, and holds even for a page frozen by
//! [`cull_covered_builds`](NavigatorView::cull_covered_builds) (the cell is shared
//! and live, not a per-wire snapshot).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, DiscardScene, EditingState, EventCtx,
    EventResult, HeroDirective, HeroFrames, ImeState, InputEvent, KeyboardType, LayoutCtx,
    PaintCtx, PaintScene, PointerPhase, SemanticsCtx, Spring, SpringDesc, TOUCH_SLOP, View, Widget,
};
use frust_theme::{MotionExtras, Theme};
use kurbo::{Affine, Point, Rect, Size, Vec2};
use peniko::{Brush, Color, Gradient};

use crate::repaint_boundary::{RetainedBoundary, within};

use super::ambient::{ambient_swipe_claim, host_reachable, with_page_reach, with_swipe_claim};
use super::edge_swipe::{EDGE_SWIPE_ZONE_DP, EdgeSwipe};
use super::options::{HeldToken, NavOp, PageKey, PageSpec, ReplaceExtras, ResultSlot, stack_id};
use super::path::Location;
use super::route_state::RouteStack;
use super::transition::{
    IOS_SCRIM_MAX_ALPHA, IOS_SHADOW_MAX_ALPHA, IOS_SHADOW_WIDTH_FRACTION, Layer, PageTransition,
    Timing, TransitionDriver, TransitionSpec, TransitionState, ios_cover, lerp_rect, make_driver,
    resolve_layers, resolve_spec_with, settle_driver,
};

pub use super::ambient::PageReach;
pub use super::controller::NavigatorController;
pub use super::options::{
    BackPolicy, NavigatorId, PageBuilder, PageToken, PageVisibility, PopResult, PushOptions,
    ReplaceOptions, ResultCallback, RouteChangeCallback, VisibilityCallback,
};
pub use super::view::{NavigatorView, navigator, overlay_host};

/// One retained page in the [`NavigatorWidget`]'s stack: its builder (re-run each
/// rebuild), the last view it produced (for reconciliation), the retained child
/// pod, its opacity, and the pusher's result callback (fired when this page pops).
pub(super) struct PageEntry<State: 'static> {
    builder: PageBuilder<State>,
    view: AnyView<State>,
    pod: ChildPod,
    opaque: bool,
    on_result: Option<ResultCallback<State>>,
    /// The transition this page was pushed/replaced with — *reversed* when the
    /// page is later popped (a pop animates the popped page's own transition
    /// backwards, Flutter-parity: a route carries its transition).
    pub(super) transition: TransitionSpec,
    /// How a back press routed through
    /// [`request_back`](NavigatorController::request_back) treats this page.
    /// Pushed pages set it via [`PushOptions::back`]; the root and
    /// replaced pages default to [`BackPolicy::Pop`].
    pub(super) back: BackPolicy,
    /// The shared generation cell a
    /// [`DismissAnimated`](BackPolicy::DismissAnimated) back press increments so
    /// the page's own widget subtree observes it (see [`BackPolicy`]'s seam).
    /// `None` for any page that did not supply one.
    dismiss_signal: Option<Rc<Cell<u64>>>,
    /// This page's [`PageVisibility`] as of the last
    /// [`publish_visibility`](NavigatorWidget::publish_visibility) pass.
    /// `None` until the *first* publish, so a freshly pushed page's opening
    /// [`Current`](PageVisibility::Current) always fires (there is no
    /// "unknown" enum variant to model that with).
    visibility: Option<PageVisibility>,
    /// The page-visibility observer from [`PushOptions::on_visibility`] (or, for
    /// the root page, [`NavigatorView::on_root_visibility`]). `None` for a page
    /// that registered none.
    on_visibility: Option<VisibilityCallback>,
    /// Whether the *previous* per-page reconcile pass saw this page as
    /// [`Covered`](PageVisibility::Covered). Only read when
    /// [`NavigatorView::cull_covered_builds`] is on, and it is what implements
    /// that switch's "the frame a page becomes covered still rebuilds it" rule:
    /// a page is skipped only once it has *already* been reconciled while
    /// covered.
    reconciled_covered: bool,
    /// This page's route identity, stamped at push time from
    /// [`PushOptions::route`]/[`NavigatorView::root_route`]/
    /// [`ReplaceOptions::route`]. `None` for a bare-builder overlay/dialog
    /// push — see `route_state`'s module docs.
    route: Option<Location>,
    /// This page's edge-swipe override from [`PushOptions::pop_swipe`] —
    /// the highest-ranked slot in [`NavigatorWidget::swipe_armable`]'s
    /// resolution. `None` for the root page and for any page pushed/replaced
    /// without one, deferring to the navigator's own resolved default
    /// (`pop_swipe_enabled`).
    pub(super) pop_swipe: Option<bool>,
    /// This page's live pop gate from [`PushOptions::can_pop`], read at every
    /// back press, swipe arm and swipe steal (see
    /// [`pop_blocked`](Self::pop_blocked)). `None` for the root page and
    /// any page pushed or replaced without one; a replaced page carries the
    /// [`ReplaceOptions::can_pop`] cell when one was given.
    pub(super) can_pop: Option<Rc<Cell<bool>>>,
    /// Whether an input event can reach **this page**, all the way up: this
    /// navigator is itself reachable AND this page is in
    /// [`input_routed_pages`](NavigatorWidget::input_routed_pages). Republished
    /// by [`publish_reach`](NavigatorWidget::publish_reach) on every stack
    /// mutation and rebuild.
    ///
    /// Installed as the ambient `WidgetLocals::page_reach` scope while this page's builder
    /// and subtree reconcile run, so a *nested* navigator on this page can read
    /// it — the seam that makes back arbitration follow input routing (R23) even
    /// though a nested navigator has no idea what the navigator hosting it is
    /// doing. Shared with every such descendant, so it stays a live read rather
    /// than a snapshot: a page frozen by
    /// [`cull_covered_builds`](NavigatorView::cull_covered_builds) still reports
    /// truthfully.
    pub(super) reach: Rc<Cell<bool>>,
    /// Whether a transition that has not finished is revealing this page: set
    /// on the page a pop leaves on top (a programmatic pop, a
    /// [`NavOp::SetPages`] pop flight, or an interactive edge-swipe for its
    /// whole drag and settle), and cleared by
    /// [`finalize_transition`](NavigatorWidget::finalize_transition).
    ///
    /// Invariant: outside a live transition every page's flag is `false`.
    /// Only a pop that starts a transition sets one, and every way a
    /// transition ends goes through `finalize_transition`, which clears every
    /// stacked page's, including when a newer op supersedes the transition
    /// mid-flight (the superseding op's own leaving page is cleared as it is
    /// stashed).
    ///
    /// Carried in the page's [`PageReach`] link beside
    /// [`reach`](Self::reach), so a float gated on the page, or on a page of a
    /// navigator nested in it, waits for the reveal to finish. Reach itself
    /// waits only for an undecided swipe (see
    /// [`publish_reach`](NavigatorWidget::publish_reach)); otherwise back
    /// arbitration and input routing follow the stack.
    pub(super) revealing: Rc<Cell<bool>>,
    /// This page's retained-page boundary: every paint of [`pod`](Self::pod)
    /// goes through it. Its key is minted once when the page is constructed and
    /// is stable for the page's whole lifetime — including a pop/replace stash,
    /// since the same `PageEntry` moves into [`ActiveTransition::stashed`]
    /// rather than being rebuilt. A key that changed frame to frame (or page to
    /// page) would give the renderer nothing to hit.
    pub(super) boundary: RetainedBoundary,
    /// The route-owned barrier colour from [`PushOptions::barrier`], painted
    /// over the whole navigator area immediately under this page (see
    /// [`paint_barrier`]). `None` for the root page, a replaced page, and any
    /// page pushed without one.
    pub(super) barrier: Option<Color>,
    /// Whether an unhandled tap on [`barrier`](Self::barrier) dismisses this
    /// page through its [`back`](Self::back) policy
    /// ([`PushOptions::barrier_dismissible`]).
    pub(super) barrier_dismissible: bool,
    /// What a [`NavOp::SetPages`] retains this page by. `None` for the root page,
    /// a bare push or replace: such a page is never retained.
    key: Option<PageKey>,
    /// The [`PageToken`] marking this page ([`PushOptions::token`]). Taken the
    /// moment the page leaves the stack, even while a transition still paints
    /// it, so [`NavigatorController::has_page`] follows the stack.
    token: Option<HeldToken>,
}

impl<State: 'static> PageEntry<State> {
    /// Whether `token` marks this page.
    fn holds(&self, token: &PageToken) -> bool {
        self.token.as_ref().is_some_and(|held| held.is(token))
    }

    /// Whether this page refuses to be popped by the user right now: a
    /// [`Pop`](BackPolicy::Pop) page whose [`can_pop`](Self::can_pop) cell
    /// reads `false`. Always `false` for the other policies, which ignore the
    /// cell.
    pub(super) fn pop_blocked(&self) -> bool {
        self.back == BackPolicy::Pop && self.can_pop.as_ref().is_some_and(|cell| !cell.get())
    }
}

/// A primary press the top page left unhandled over its dismissible barrier,
/// waiting for its release (see [`NavigatorWidget::event_at`]).
pub(super) struct BarrierPress {
    /// The pressed page's [`PageEntry::reach`] cell, compared by identity
    /// only: the release dismisses only if the same page is still on top.
    page: Rc<Cell<bool>>,
    /// Where the press landed; a move past [`TOUCH_SLOP`] from here is a drag,
    /// not a tap.
    down: Point,
}

/// The single in-flight page transition a [`NavigatorWidget`] owns (Flutter
/// parity: created per push/pop, disposed on settle). Pairs the progress
/// [`TransitionDriver`] with the retained *leaving* page, when the op removed it
/// from the stack (pop/replace); a push's leaving page stays in the stack below
/// the new top, so `stashed` is `None` there.
pub(super) struct ActiveTransition<State: 'static> {
    /// Drives `0.0..=1.0`; advanced from `PaintCtx::frame_time` during paint.
    pub(super) driver: TransitionDriver,
    /// The visual preset (slide/fade/parallax geometry).
    pub(super) preset: PageTransition,
    /// Direction: `true` reverses the horizontal motion + paint order (a pop).
    pub(super) is_pop: bool,
    /// The removed page retained until settle (pop/replace). `None` for a push,
    /// whose leaving page is still in the stack at `len - 2` (or at
    /// [`HeldFlight::leaving_index`] for a [`NavOp::SetPages`] push).
    pub(super) stashed: Option<PageEntry<State>>,
    /// The spring a manual [`settle`](NavigatorWidget::settle_transition) uses
    /// when the timing mode is duration-based (a duration has no spring).
    pub(super) settle_spring: SpringDesc,
    /// Set by paint when the driver reaches rest; the next rebuild finalizes the
    /// transition (tears down `stashed`, resumes culling).
    pub(super) settled: bool,
    /// This transition is being driven by an interactive edge-swipe: its
    /// progress is `Held` by the drag, then settled on release. An
    /// interactive pop stashed the top page *without* queuing its result
    /// callback (a swipe may still cancel), so finalize does the completion
    /// bookkeeping the [`NavOp::Pop`] path did eagerly.
    pub(super) interactive: bool,
    /// Set when an interactive pop was *cancelled* (settled toward `0.0`): finalize
    /// pushes the stashed page back onto the stack instead of tearing it down (the
    /// page was never really popped). See [`NavigatorWidget::finalize_transition`].
    pub(super) restore_on_finalize: bool,
    /// Shared-element ("hero") state. Page-local rects of the tagged
    /// heroes discovered on the **leaving** page during the previous transition
    /// paint, keyed by tag. `layout`/`paint` capture these each frame; the next
    /// frame reads them to place the morph overlay. Empty until the first paint
    /// discovers any (so the morph starts a frame into the flight — the rects
    /// are static page layout, so the delay is invisible). Each rect carries
    /// the corner radius its hero reported with it.
    pub(super) hero_leaving: HashMap<String, (Rect, f64)>,
    /// Page-local hero rects discovered on the **entering** page — the morph
    /// target endpoint. See [`hero_leaving`](ActiveTransition::hero_leaving).
    pub(super) hero_entering: HashMap<String, (Rect, f64)>,
    /// The unresolved [`TransitionSpec`] awaiting theme resolution on the first
    /// paint — the LAZY driver seam mirroring [`motion::switcher`](crate::motion).
    /// A programmatic transition is staged in a `BuildCtx`
    /// ([`start_transition`](NavigatorWidget::start_transition)), which carries
    /// no theme, so [`Timing::ThemeDefault`](super::transition::Timing) and
    /// `reduce_motion` cannot resolve there. `Some` until the first
    /// [`paint_transition`](NavigatorWidget::paint_transition) resolves it
    /// against the active [`MotionScheme`](frust_theme::MotionScheme) — via
    /// [`resolve_spec`] — and rebuilds `driver`/`preset`/`settle_spring` before
    /// any frame is staged; `None` thereafter (and always `None` for the
    /// interactive edge-swipe path, whose progress is drag-held, not
    /// theme-timed). With no theme threaded the `make_driver` fallback built at
    /// `start_transition` (M3 defaults) stands — the unthemed behavior
    /// `docs/CODE_STANDARDS.md` mandates.
    pub(super) pending_spec: Option<TransitionSpec>,
    /// Set by an interactive edge-swipe pop, which stages its preset in the
    /// event pass where no theme is reachable. The first
    /// [`paint_transition`](NavigatorWidget::paint_transition) reads the active
    /// `reduce_motion` flag and, when set, collapses an animated `preset` to
    /// [`PageTransition::ReducedCrossfade`] before any layer is resolved, then
    /// clears the flag. The drag keeps driving progress, so the crossfade alpha
    /// tracks the finger. Always `false` for a programmatic transition, which
    /// resolves through `pending_spec`.
    pub(super) pending_interactive_reduce: bool,
}

/// Where a [`HeldFlight`] backdrop page lives during the flight.
#[derive(Clone, Copy)]
enum BackdropPage {
    /// Removed by the op: an index into [`HeldFlight::held`].
    Held(usize),
    /// Retained by the op: an index into [`NavigatorWidget::pages`].
    Stack(usize),
}

/// What a [`NavOp::SetPages`] push flight carries beyond its
/// [`ActiveTransition`]. `Some` on [`NavigatorWidget::held_flight`] only alongside
/// the transition it belongs to; [`finalize_transition`](NavigatorWidget::finalize_transition)
/// disposes both together.
struct HeldFlight<State: 'static> {
    /// The removed pages other than the leaving page, top to bottom, kept alive
    /// until settle. They receive no events and take part in no rebuild.
    held: Vec<PageEntry<State>>,
    /// The old pages that were visible below a non-opaque old top, bottom to top.
    /// They paint as a static backdrop under the leaving layer.
    backdrop: Vec<BackdropPage>,
    /// The stack index of the old top when the op retained it, which is the
    /// leaving page wherever the new list put it. `None` when the old top was
    /// removed, so [`ActiveTransition::stashed`] holds it.
    leaving_index: Option<usize>,
}

/// The [`HeldFlight::backdrop`] page `slot` names.
fn backdrop_entry<'a, State: 'static>(
    slot: BackdropPage,
    held: &'a mut [PageEntry<State>],
    pages: &'a mut [PageEntry<State>],
) -> &'a mut PageEntry<State> {
    match slot {
        BackdropPage::Held(index) => &mut held[index],
        BackdropPage::Stack(index) => &mut pages[index],
    }
}

/// Which pass is applying a batch of ops, passed down to the
/// [`NavOp::SetPages`] arm's flight choice.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OpsPass {
    /// [`NavigatorView::build`]: nothing has been painted, so nothing can animate
    /// away.
    FirstBuild,
    /// [`NavigatorView::rebuild`].
    Rebuild,
}

/// For each page of a [`NavOp::SetPages`] list, the index of the old page it
/// retains: the topmost old page with the same key. A page without a key, or
/// whose key an earlier page in the list already used, retains nothing.
fn match_retained<State: 'static>(
    specs: &[PageSpec<State>],
    old: &[PageEntry<State>],
) -> Vec<Option<usize>> {
    specs
        .iter()
        .enumerate()
        .map(|(index, spec)| {
            let key = spec.key.as_ref()?;
            let repeated = specs[..index]
                .iter()
                .any(|earlier| earlier.key.as_ref() == Some(key));
            if repeated {
                return None;
            }
            old.iter()
                .rposition(|entry| entry.key.as_ref() == Some(key))
        })
        .collect()
}

impl<State: 'static> crate::authoring::VisitPods for PageEntry<State> {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.pod);
    }
}

impl<State: 'static> crate::authoring::VisitPods for ActiveTransition<State> {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        // Only the stashed (removed-but-still-animating) page: a transition's
        // other participants are still in `pages`.
        crate::authoring::VisitPods::visit_pods(&self.stashed, visitor);
    }
}

impl<State: 'static> crate::authoring::VisitPods for HeldFlight<State> {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        // A retained backdrop page is still in `pages`.
        crate::authoring::VisitPods::visit_pods(&self.held, visitor);
    }
}

/// The retained widget for a [`NavigatorView`]: owns the page stack and applies
/// the [`NavigatorController`]'s queued ops at rebuild. See the [module docs](self).
///
/// Broadcasts reach every page, except [`InputEvent::Shortcut`], which reaches
/// only the input-routed page(s): a covered page still paints and declares its
/// shortcuts, but never answers one, so the root falls through past it.
/// [`InputEvent::Key`] routes to the input-routed page(s) only, and nothing is
/// routed while a transition runs.
///
/// A page pushed with [`PushOptions::barrier`] gets a route-owned barrier fill
/// painted under it; with [`PushOptions::barrier_dismissible`] a primary tap
/// the top page leaves unhandled, landing outside its smaller-than-the-area
/// content, dismisses it through its [`BackPolicy`].
pub struct NavigatorWidget<State: 'static> {
    pub(super) pages: Vec<PageEntry<State>>,
    /// Pop-result callbacks awaiting `&mut State` — flushed at the start of the
    /// next [`event`](NavigatorWidget::event) pass, which the queuing rebuild
    /// guarantees itself by raising
    /// [`frust_core::mark_pending_result_flush`] (see the [module docs](self)).
    pending_results: Vec<(ResultCallback<State>, PopResult)>,
    /// Set on every stack mutation; the next paint publishes a cleared IME surface
    /// and clears this, so the platform keyboard hides deterministically.
    pub(super) needs_ime_clear: bool,
    /// The navigator's default transition (per-op overrides win). Refreshed from
    /// the view on rebuild so an app can change it live.
    default_transition: TransitionSpec,
    /// The single in-flight transition, if any. `None` between
    /// transitions — the common case, where paint/layout cull normally.
    pub(super) transition: Option<ActiveTransition<State>>,
    /// The extra pages of an in-flight [`NavOp::SetPages`] push; see [`HeldFlight`].
    held_flight: Option<HeldFlight<State>>,
    /// Whether the interactive edge-swipe back gesture is enabled.
    /// Resolved from the view each rebuild — default-on for the iOS-push preset,
    /// or explicitly via [`NavigatorView::pop_swipe`].
    pub(super) pop_swipe_enabled: bool,
    /// The in-progress edge-swipe gesture state.
    pub(super) edge: EdgeSwipe,
    /// The shared depth slot published to the [`NavigatorController`] every
    /// `build`/`rebuild`. A clone of the controller's
    /// `Rc<Cell<usize>>`, updated by [`publish_state`](Self::publish_state)
    /// after every stack mutation so `NavigatorController::can_pop` reads the
    /// authoritative page count.
    depth: Rc<Cell<usize>>,
    /// The shared back-interest slot published to the [`NavigatorController`]
    /// alongside `depth`. A clone of the controller's
    /// `Rc<Cell<bool>>`, recomputed by [`publish_state`](Self::publish_state)
    /// from the current depth + top-page [`BackPolicy`] after every stack
    /// mutation so `NavigatorController::back_interest` is authoritative.
    back_interest: Rc<Cell<bool>>,
    /// The shared top-page `can_pop` slot published to the
    /// [`NavigatorController`] beside `back_interest`: a clone of the
    /// controller's slot, set by [`publish_state`](Self::publish_state) to the
    /// top [`Pop`](BackPolicy::Pop) page's [`PageEntry::can_pop`] cell (or
    /// `None`), which `NavigatorController::back_interest` reads live.
    top_can_pop: Rc<RefCell<Option<Rc<Cell<bool>>>>>,
    /// The shared [`TransitionState`] slot published to the
    /// [`NavigatorController`]. A clone of the controller's
    /// `Rc<Cell<TransitionState>>`, written at every transition edge
    /// (start/interactive-start/hold/settle/finalize) *and* on every paint frame
    /// that advances the driver — see
    /// [`NavigatorController::transition`]'s timing contract.
    transition_state: Rc<Cell<TransitionState>>,
    /// The shared liveness slot [`mount`](NavigatorController::mount)
    /// increments and [`unmount_cell`] decrements, cloned from whichever
    /// controller's cells this widget is currently bound to (`build`, or the
    /// last controller-swap `rebuild`). Stored on the *widget* — not read back
    /// off `self.controller` — so `teardown`'s decrement always pairs with
    /// whichever cell the widget last incremented, even if a later rebuild
    /// swapped `NavigatorView::controller` again in between: pairing is
    /// structural (same field written and read), never a lookup by identity
    /// that could drift. See [`NavigatorView::rebuild`]'s controller-swap
    /// handling for how this field gets re-bound.
    mounted: Rc<Cell<usize>>,
    /// Whether a [`Covered`](PageVisibility::Covered) page skips its per-frame
    /// reconcile. Refreshed from the view each rebuild (live-configurable, like
    /// `pop_swipe_enabled`); default `false`.
    cull_covered_builds: bool,
    /// The [`PageReach`] of the page **hosting this navigator**, or
    /// `None` for a navigator at the top level (a root navigator / a root
    /// [`overlay_host`], whose reach is unconditional).
    ///
    /// Captured from the ambient `WidgetLocals::page_reach` scope at `build` and re-captured
    /// at every `rebuild`, so it always names whichever page this navigator is
    /// currently reconciled under. Read through
    /// [`reachable`](Self::reachable) — the one input this navigator has into
    /// "can a back press legitimately reach me?".
    host_reach: Option<PageReach>,
    /// The shared route-state slot published to the [`NavigatorController`] —
    /// a clone of the controller's `Rc<RefCell<RouteStack>>`, refreshed
    /// by [`publish_route_stack`](Self::publish_route_stack) — called from
    /// [`publish_state`](Self::publish_state) — after every committed stack
    /// mutation.
    route_stack: Rc<RefCell<RouteStack>>,
    /// The navigator-wide route-change observer from
    /// [`NavigatorView::on_route_change`], refreshed every `build`/`rebuild`
    /// (unlike per-page `on_visibility`, since this observes the whole
    /// navigator).
    route_change: Option<RouteChangeCallback>,
    /// The in-progress barrier tap, if the top page left a primary press over
    /// its dismissible barrier unhandled. Cleared by the release, a cancel, a
    /// move past [`TOUCH_SLOP`], or any later press.
    pub(super) barrier_press: Option<BarrierPress>,
    /// A completed barrier tap waiting for the next rebuild, which routes it
    /// through the top page's [`BackPolicy`] (a pop needs a `BuildCtx`). Holds
    /// the tapped page's [`PageEntry::reach`] cell, so a tap whose page is no
    /// longer on top by then (an op popped or covered it) is dropped.
    pub(super) pending_barrier_dismiss: Option<Rc<Cell<bool>>>,
}

/// The rest threshold [`TransitionDriver::Settle`] applies to position and
/// velocity.
const SETTLE_REST_EPSILON: f64 = 1e-3;

/// The relative shortfall from the navigator's area a hit-testing pod may have
/// and still count as the barrier for a press: a full-size hit-testing pod (a
/// page layer, a full-area scrim with a fill) reports exactly the navigator's
/// area up to float rounding, while any painted content smaller than the
/// navigator falls short by far more than this. Layout wrappers record nothing
/// at any size (see [`Widget::hit_test_self`]).
const BARRIER_FULL_AREA_EPSILON: f64 = 1e-6;

/// Whether a primary press whose smallest receiving hit-testing pod had
/// `smallest_hit` area (see [`EventCtx::track_pointer_hits`]) landed on the
/// barrier rather than on page content: no hit-testing pod smaller than the
/// navigator's `area` received it.
fn lands_on_barrier(smallest_hit: Option<f64>, area: f64) -> bool {
    smallest_hit.is_none_or(|hit| hit >= area * (1.0 - BARRIER_FULL_AREA_EPSILON))
}

/// The settle spring that honours a resolved duration `timing`: the softest
/// critically damped spring at rest (within [`SETTLE_REST_EPSILON`]) from full
/// travel by the end of the duration. [`make_driver`] pairs every duration with
/// one fixed spring, which outlasts the reduce-motion duration, so a
/// reduced-motion pop derives its own. A spring `timing` keeps `make_driver`'s.
fn settle_spring_within(timing: Timing) -> SpringDesc {
    let Timing::Duration(duration, _) = timing else {
        return make_driver(timing).1;
    };
    let secs = duration.as_secs_f64().max(1e-3);
    let critical = |omega: f64| SpringDesc {
        mass: 1.0,
        stiffness: omega * omega,
        damping_ratio: 1.0,
    };
    let rests =
        |omega: f64| Spring::new(critical(omega), 1.0, 0.0).is_at_rest(secs, SETTLE_REST_EPSILON);
    let (mut soft, mut stiff) = (1.0_f64, 1.0e5_f64);
    for _ in 0..64 {
        let mid = 0.5 * (soft + stiff);
        if rests(mid) {
            stiff = mid;
        } else {
            soft = mid;
        }
    }
    critical(stiff)
}

/// Whether the navigator's **own stack** wants a back press ahead-of-time: it is
/// poppable (`depth > 1`) **or** the top page's [`BackPolicy`] is not
/// [`Pop`](BackPolicy::Pop). Pure so it is unit-testable directly, including the
/// depth-1-with-overlay case a raw `can_pop` cannot express.
///
/// This is only half the answer [`NavigatorController::back_interest`] gives:
/// the R23 reach gate (is the page hosting this navigator input-routed at all?)
/// is ANDed on at *read* time, deliberately not baked in here — see
/// [`NavigatorController::host_reach`].
fn compute_back_interest(depth: usize, top_policy: BackPolicy) -> bool {
    depth > 1 || top_policy != BackPolicy::Pop
}

/// Decrement a [`NavigatorController`]'s `mounted` cell, saturating so an
/// already-zero cell can never wrap. The one place a mounted count is ever
/// decremented — [`NavigatorView::teardown`] and [`NavigatorView::rebuild`]'s
/// controller-swap handling both call this against the cell
/// [`NavigatorWidget`] itself owns (never by looking `NavigatorController`
/// back up), which is what makes the mount/unmount pairing structural rather
/// than an identity lookup that could drift after a swap.
fn unmount_cell(mounted: &Cell<usize>) {
    mounted.set(mounted.get().saturating_sub(1));
}

impl<State: 'static> NavigatorWidget<State> {
    /// Whether an interactive edge-swipe pop is in flight and undecided: from
    /// the steal until [`finalize_transition`](Self::finalize_transition), the
    /// release's settle included. Its page is out of `pages` but may still be
    /// restored, so every published read treats it as still on top.
    fn swipe_undecided(&self) -> bool {
        self.transition.as_ref().is_some_and(|t| t.interactive)
    }

    /// The page an undecided swipe drags (see
    /// [`swipe_undecided`](Self::swipe_undecided)), `None` otherwise.
    fn swiped_page(&self) -> Option<&PageEntry<State>> {
        self.transition
            .as_ref()
            .filter(|t| t.interactive)
            .and_then(|t| t.stashed.as_ref())
    }

    /// The page a back press or pop applies to: the dragged page while a swipe
    /// is undecided, else the top of the stack.
    fn back_top(&self) -> Option<&PageEntry<State>> {
        self.swiped_page().or(self.pages.last())
    }

    /// Publish depth, back interest and the top page's `can_pop` cell,
    /// refresh the published [`TransitionState`]'s depths, fire page-visibility
    /// changes, and republish the route stack. Called after every stack
    /// mutation, after a finalize, and at the end of `build`/`rebuild`, but
    /// not from [`begin_interactive_pop`](Self::begin_interactive_pop).
    ///
    /// While a swipe is undecided, depth, back interest and `can_pop` count
    /// the dragged page, the values they had before the swipe: a commit moves
    /// them at its finalize, a cancel never moves them. So a back press made
    /// while the finger holds the swipe is claimed, not sent to the platform.
    /// The route stack waits on the same condition (see `route_state`'s
    /// staleness contract); the published transition holds the destination.
    fn publish_state(&mut self) {
        let top = self.back_top();
        let depth = self.pages.len() + usize::from(self.swiped_page().is_some());
        let top_policy = top.map(|p| p.back).unwrap_or(BackPolicy::Pop);
        // The cell, not its value: the controller reads it live, so a flip
        // from an event handler claims the next press with no rebuild.
        let top_can_pop = top
            .filter(|top| top.back == BackPolicy::Pop)
            .and_then(|top| top.can_pop.clone());
        self.depth.set(depth);
        // Reach first: every page's cell must be current before a nested
        // navigator on one of them reconciles below (R23).
        self.publish_reach();
        self.back_interest
            .set(compute_back_interest(depth, top_policy));
        *self.top_can_pop.borrow_mut() = top_can_pop;
        // Keep the published transition's depths coherent even for a stack
        // mutation that started no transition at all (an instant push/pop): the
        // stack is always the transition's *destination*, and with nothing in
        // flight it is both endpoints.
        let mut t = self.transition_state.get();
        t.to_depth = self.pages.len();
        if !t.active {
            t.from_depth = t.to_depth;
        }
        self.transition_state.set(t);
        self.publish_visibility();
        self.publish_route_stack();
    }

    /// Recompute the route-state snapshot from the current page stack and
    /// publish it iff it changed; an unchanged stack costs only the O(depth)
    /// comparison below, no allocation. Called only from
    /// [`publish_state`](Self::publish_state).
    ///
    /// While a swipe is undecided ([`swipe_undecided`](Self::swipe_undecided))
    /// this returns without touching the snapshot, so the stack the drag
    /// started from stays published through the drag and the release's
    /// settle. The publish after [`finalize_transition`](Self::finalize_transition)
    /// sees the real diff in one step, whichever way the swipe resolved.
    fn publish_route_stack(&mut self) {
        if self.swipe_undecided() {
            return;
        }
        let unchanged = {
            let published = self.route_stack.borrow();
            let entries = published.entries();
            entries.len() == self.pages.len()
                && entries
                    .iter()
                    .zip(self.pages.iter())
                    .all(|(prev, page)| *prev == page.route)
        };
        if unchanged {
            return;
        }
        let entries: Vec<Option<Location>> = self.pages.iter().map(|p| p.route.clone()).collect();
        self.route_stack.borrow_mut().set(entries);
        if let Some(observer) = self.route_change.clone() {
            // Clone the `Rc` out before firing, like `publish_visibility`: the
            // callback is app code and may reach back into the controller.
            observer(&self.route_stack.borrow());
        }
    }

    /// Whether **this navigator** is reachable by input at all — `true` unless
    /// the page hosting it is not the page its own host navigator routes input
    /// to (see [`host_reach`](Self::host_reach)).
    ///
    /// Always `true` for a top-level navigator, which is why every
    /// single-navigator app is unaffected by the R23 back gate.
    fn reachable(&self) -> bool {
        host_reachable(self.host_reach.as_ref().map(PageReach::page_cell))
    }

    /// The ambient scope for one of this navigator's pages: the page's reach
    /// cell and revealing flag linked to [`host_reach`](Self::host_reach), so
    /// a [`PageReach`] captured on the page walks the whole host chain live.
    fn page_scope(&self, cell: &Rc<Cell<bool>>, revealing: &Rc<Cell<bool>>) -> PageReach {
        PageReach::revealed_by(
            Rc::clone(cell),
            Rc::clone(revealing),
            self.host_reach.clone(),
        )
    }

    /// Mark the page a pop leaves on top as being revealed until the
    /// transition finalizes (see [`PageEntry::revealing`]).
    pub(super) fn reveal_top(&self) {
        if let Some(top) = self.pages.last() {
            top.revealing.set(true);
        }
    }

    /// Republish every page's [`PageEntry::reach`] cell: a page is reachable iff
    /// this navigator is reachable AND the page is in
    /// [`input_routed_pages`](Self::input_routed_pages).
    ///
    /// **This is the whole propagation mechanism.** The AND folds this
    /// navigator's own reachability into what it publishes to its pages, so the
    /// invariant composes to any nesting depth without anyone walking the tree:
    /// a navigator three levels down reads one cell and gets the answer for the
    /// entire chain above it. Called from
    /// [`publish_state`](Self::publish_state), i.e. after every stack mutation
    /// and at the end of every `build`/`rebuild`, and always *before* the
    /// per-page reconcile loop that re-runs page builders — so a nested
    /// navigator reconciling this pass reads the value for the stack it is
    /// actually being reconciled into.
    ///
    /// Reach is derived from `input_routed_pages`, not from
    /// [`PageVisibility`](crate::PageVisibility): a page under a *transparent*
    /// overlay is still `Visible` but is routed no input, and R23 tracks input
    /// routing exactly (the same divergence [`semantics`](Widget::semantics)
    /// documents).
    ///
    /// An undecided swipe routes no page: the dragged page left input at the
    /// steal, and the page it reveals stays unreachable, as before the swipe,
    /// until the commit. So a nested navigator on either claims no back press
    /// while this navigator's published state still counts the dragged page.
    ///
    /// **This differs from [`input_routed_pages`](Self::input_routed_pages) in
    /// that window.** Input routing is a function of the stack alone, so it
    /// still names the revealed page, and a stray pointer event reaches it;
    /// reach is a back-press claim and must follow the published depth, which
    /// still counts the dragged page. Reading routing here would let a nested
    /// navigator on the revealed page claim a press the dragged page owns.
    fn publish_reach(&mut self) {
        let own = self.reachable();
        let routed = if self.swipe_undecided() {
            0..0
        } else {
            self.input_routed_pages()
        };
        for (index, page) in self.pages.iter().enumerate() {
            page.reach.set(own && routed.contains(&index));
        }
    }

    /// Fire every page's [`PushOptions::on_visibility`] observer whose
    /// [`PageVisibility`] changed since the last pass (and no others — a value is
    /// never reported twice in a row).
    ///
    /// Called only from [`publish_state`](Self::publish_state), so it runs at
    /// build, at the end of `apply_ops`, after a transition finalize, and at the
    /// end of `rebuild` — in every case *before* the per-page reconcile loop
    /// gets to decide anything, which is what lets a revealed page rebuild in the
    /// same pass that revealed it.
    ///
    /// Re-entrancy is safe by construction: a callback that calls
    /// `controller.push()`/`pop()` only records a [`NavOp`], drained at the next
    /// rebuild — it cannot re-enter the widget.
    fn publish_visibility(&mut self) {
        for i in 0..self.pages.len() {
            let next = self.visibility_of(i);
            if self.pages[i].visibility == Some(next) {
                continue;
            }
            self.pages[i].visibility = Some(next);
            // Clone the `Rc` out before firing: the callback is app code and may
            // reach back into the controller.
            if let Some(observer) = self.pages[i].on_visibility.clone() {
                observer(next);
            }
        }
    }

    /// Where the page at `index` sits in the stack right now.
    ///
    /// **The single derivation of "visible" in the navigator**, computed from the
    /// same [`base_visible_index`](Self::base_visible_index) that `layout` and
    /// `paint` already cull against — the visibility seam, the covered-build cull
    /// and the semantics rule all read this one function rather than
    /// recomputing it.
    ///
    /// [`Current`](PageVisibility::Current) iff `index` is the top of the stack;
    /// [`Covered`](PageVisibility::Covered) iff it is below the topmost opaque
    /// page; [`Visible`](PageVisibility::Visible) otherwise (a page under a
    /// transparent overlay).
    ///
    /// # During a transition
    ///
    /// Layout/paint culling is *suspended* mid-transition, but visibility is
    /// computed against the settled stack regardless: a pop/replace stashes the
    /// leaving page out of `self.pages` and a push already has the new page on
    /// top, so `self.pages` **is** the destination stack from the transition's
    /// first frame. A page therefore learns it is about to be covered when the
    /// push is applied, not 340ms later — which is the point, since the
    /// observation exists to let it release resources.
    fn visibility_of(&self, index: usize) -> PageVisibility {
        if index + 1 >= self.pages.len() {
            PageVisibility::Current
        } else if index < self.base_visible_index() {
            PageVisibility::Covered
        } else {
            PageVisibility::Visible
        }
    }

    /// The index of the topmost **opaque** page — the bottom of the visible
    /// (laid-out + painted) range. Pages below it are culled. With no opaque page
    /// at all (an all-transparent stack), everything is visible.
    fn base_visible_index(&self) -> usize {
        for i in (0..self.pages.len()).rev() {
            if self.pages[i].opaque {
                return i;
            }
        }
        0
    }

    /// Publish a fresh [`TransitionState`] for a transition that is *starting*,
    /// bumping the generation. The stack has already been mutated to the
    /// destination when this runs, so `to_depth` is simply the current page
    /// count; `from_depth` is the pre-op depth the caller knows.
    ///
    /// Shared by the programmatic
    /// [`start_transition`](Self::start_transition) and the interactive
    /// edge-swipe [`begin_interactive_pop`](Self::begin_interactive_pop) — the
    /// first two of the publication points listed on
    /// [`NavigatorController::transition`].
    pub(super) fn publish_transition_start(
        &self,
        from_depth: usize,
        progress: f64,
        is_pop: bool,
        interactive: bool,
    ) {
        let to_depth = self.pages.len();
        let generation = self.transition_state.get().generation.wrapping_add(1);
        self.transition_state.set(TransitionState {
            active: true,
            progress,
            is_pop,
            interactive,
            from_depth,
            to_depth,
            generation,
        });
    }

    /// Update the published progress of the in-flight transition, leaving every
    /// other field alone. `interactive` is set alongside it (a drag holds the
    /// progress; a release hands it back to a spring).
    pub(super) fn publish_transition_progress(&self, progress: f64, interactive: Option<bool>) {
        let mut t = self.transition_state.get();
        t.progress = progress;
        if let Some(interactive) = interactive {
            t.interactive = interactive;
        }
        self.transition_state.set(t);
    }

    /// Cancel any in-flight capture and clear the focus flag on the *current* top
    /// page — the page being covered/replaced/popped by a stack mutation.
    ///
    /// Capture unwinds via [`crate::authoring::cancel_pod`]'s synthetic `Cancel` (the outgoing
    /// widget's state machine must not fire on a later `Up`); focus is a reflected
    /// pod flag, so clearing it is enough (no widget-internal blur to drive) — the
    /// same asymmetry the container reconcilers document.
    ///
    /// A covered page holding a floated surface's gesture
    /// ([`covered_captor`](Self::covered_captor)) is unwound the same way: the
    /// mutation would otherwise strand that press, since its follow-ups can be
    /// swallowed by the transition it starts.
    pub(super) fn cancel_top(&mut self) {
        if let Some(covered) = self.covered_captor() {
            let pod = &mut self.pages[covered].pod;
            crate::authoring::cancel_pod(pod);
            pod.set_active(false);
        }
        if let Some(top) = self.pages.last_mut() {
            if top.pod.is_active() {
                crate::authoring::cancel_pod(&mut top.pod);
                top.pod.set_active(false);
            }
            if top.pod.is_focused() {
                top.pod.set_focused(false);
            }
        }
    }

    /// The covered page whose pod holds the live pointer capture, if any.
    ///
    /// Rule R23 routes no pointer input to a covered page, so the only gesture
    /// that can capture through one is a floated surface's: its owner sits on
    /// that page, the root routes the press to it as a window-space
    /// [`InputEvent::Overlay`] broadcast, and the broadcast reaches every page
    /// (see [`Widget::event`]). The capture records the page pod's `active`
    /// link like any other; this reads it back.
    fn covered_captor(&self) -> Option<usize> {
        let covered = 0..self.input_routed_pages().start;
        covered.rev().find(|&i| self.pages[i].pod.is_active())
    }

    /// Whether the page currently on top holds the recorded focus path
    /// ([`ChildPod::is_focused`](frust_core::ChildPod::is_focused)) — the
    /// outgoing/covered page's own half of the gate every
    /// [`needs_ime_clear`](Self::needs_ime_clear) producer in this widget shares.
    ///
    /// # Why every producer is gated
    ///
    /// Raising `needs_ime_clear` makes the next [`paint`](Widget::paint) publish
    /// [`cleared_ime_state`], and an **inactive** publish is not a value update:
    /// `RenderRoot` reads it as a full focus/IME **session release** at the root
    /// (see `docs/CORE_ARCHITECTURE.md`'s Focus/IME Lifecycle). The published
    /// surface bubbles last-write-wins, so a navigator that mutates its stack
    /// while the live session belongs to an *unrelated* subtree — a search field
    /// sitting above the navigator, painted earlier in the same frame — would
    /// otherwise kill that field's session every push/pop, deterministically and
    /// with no self-heal (the next paint re-seeds `has_focus == false` for the
    /// blurred field, so its own republish never fires; only a user tap recovers).
    ///
    /// So a producer clears only when the outgoing/covered subtree is the one
    /// that actually owns the session: `ctx.has_focus()` ANDed with the outgoing
    /// pod's own `is_focused()` — the same composition `frust-widgets`'
    /// `mark_orphan_if_live` applies to the orphan mark, ANDing the rebuild-pass
    /// chain down to *this navigator* onto the page's own link. Neither half
    /// alone is evidence: a page-pod flag can be stale under an already-blurred
    /// ancestor, and a live chain running past an unfocused navigator says
    /// nothing about it.
    ///
    /// # Read it before [`cancel_top`](Self::cancel_top)
    ///
    /// `cancel_top` clears this very flag, so every caller reads it *first*;
    /// reading after would report `false` unconditionally and suppress a clear
    /// that was genuinely owed.
    pub(super) fn top_pod_focused(&self) -> bool {
        self.pages.last().is_some_and(|p| p.pod.is_focused())
    }

    /// The effective transition for an op, resolving a `None` per-op override to
    /// the navigator's default.
    fn effective_spec(&self, over: Option<TransitionSpec>) -> TransitionSpec {
        over.unwrap_or(self.default_transition)
    }

    /// Begin a new transition, finalizing any in-flight one first (a new op
    /// supersedes a running transition — snap it to its end and tear down its
    /// retained page). `stashed` is the removed leaving page (pop/replace) or
    /// `None` for a push (leaving stays in the stack).
    ///
    /// # Interactive supersede
    ///
    /// If the superseded transition is an *unreleased* interactive edge-swipe
    /// pop, the [`finalize_transition`](Self::finalize_transition) call here
    /// **completes** it (tears down the stashed page and queues its result
    /// callback) rather than cancelling it — a programmatic op wins over an
    /// in-flight drag, and the drag's page does not spring back. A pop or a
    /// back press never gets here mid-swipe: it pops the dragged page itself
    /// ([`complete_swipe`](Self::complete_swipe)).
    fn start_transition(
        &mut self,
        spec: TransitionSpec,
        is_pop: bool,
        stashed: Option<PageEntry<State>>,
        ctx: &mut BuildCtx<'_>,
    ) {
        self.finalize_transition(ctx);
        // A stashed (leaving) page is out of `self.pages`, so `publish_reach`
        // will never see it again — mark it unreachable HERE or a nested
        // navigator riding it out would keep claiming back presses for the whole
        // flight (input is fully suppressed mid-transition anyway). A cancelled
        // interactive pop pushes the page back onto the stack, and the finalize
        // that does so is followed by an explicit `publish_state` that restores
        // this.
        //
        // A leaving page is not being revealed either, whatever an earlier pop
        // said: `finalize_transition` above only cleared the pages still
        // stacked.
        if let Some(leaving) = stashed.as_ref() {
            leaving.reach.set(false);
            leaving.revealing.set(false);
        }
        // The stack is already at its destination here (the op mutated it before
        // staging the animation), so the *pre-op* depth is derived from the op
        // shape: a pop removed a page (now in `stashed`), a replace swapped one
        // in place, a push added one.
        let to_depth = self.pages.len();
        let from_depth = if is_pop {
            to_depth + 1
        } else if stashed.is_some() {
            to_depth
        } else {
            to_depth.saturating_sub(1)
        };
        self.stage_transition(spec, is_pop, stashed, from_depth);
    }

    /// Install and publish a programmatic transition with no transition in flight.
    /// `from_depth` is the pre-op depth: [`start_transition`](Self::start_transition)
    /// derives it from the op's shape, and [`apply_set_pages`](Self::apply_set_pages)
    /// passes the depth it recorded, since one op can drop any number of pages.
    fn stage_transition(
        &mut self,
        spec: TransitionSpec,
        is_pop: bool,
        stashed: Option<PageEntry<State>>,
        from_depth: usize,
    ) {
        // A pop runs on its page's pop timing; every later read sees one timing.
        let spec = if is_pop {
            TransitionSpec {
                timing: spec.pop_timing.unwrap_or(spec.timing),
                pop_timing: None,
                ..spec
            }
        } else {
            spec
        };
        // Build a fallback driver eagerly (the unthemed M3 default — current
        // behavior), and stash the *unresolved* spec so the first paint can
        // re-resolve `ThemeDefault` timing + `reduce_motion` against the live
        // theme (a `BuildCtx` carries none). See `pending_spec`.
        let (driver, settle_spring) = make_driver(spec.timing);
        self.transition = Some(ActiveTransition {
            driver,
            preset: spec.preset,
            is_pop,
            stashed,
            settle_spring,
            settled: false,
            interactive: false,
            restore_on_finalize: false,
            hero_leaving: HashMap::new(),
            hero_entering: HashMap::new(),
            pending_spec: Some(spec),
            pending_interactive_reduce: false,
        });
        // A pop reveals the page it leaves on top, which was covered until this
        // op. A push or replace reveals nothing: its new top animates in, and
        // its leaving page is being covered or removed.
        if is_pop {
            self.reveal_top();
        }
        // Publication point: a programmatic transition starts at progress 0, not
        // interactive, with a fresh generation. This runs in a `BuildCtx` pass,
        // so a build-time observer sees `active` flip on this very frame.
        self.publish_transition_start(from_depth, 0.0, is_pop, false);
    }

    /// Dispose the active transition: tear down its retained (leaving) page, if
    /// any, and drop it. Called on settle (from rebuild) and when a new op
    /// supersedes a running transition.
    ///
    /// # Interactive-pop finalization
    ///
    /// A *cancelled* interactive edge-swipe pop
    /// ([`restore_on_finalize`](ActiveTransition)) never really removed its page —
    /// the stashed page is pushed back onto the stack (origin reset, so it lands
    /// at exact resting geometry) instead of torn down. A *completing* interactive
    /// pop, conversely, is where its result callback is queued (the swipe path
    /// defers this since the pop may still cancel — unlike the eager
    /// [`NavOp::Pop`] path). Also clears the edge-swipe drive flags: the
    /// transition ending means no interactive drive continues.
    fn finalize_transition(&mut self, ctx: &mut BuildCtx<'_>) {
        if let Some(mut t) = self.transition.take() {
            self.edge.active = false;
            self.edge.armed = false;
            self.edge.inner_claimed = false;
            self.edge.drop_scroll_vetoes();
            if let Some(mut stashed) = t.stashed.take() {
                if t.restore_on_finalize {
                    // Cancelled interactive pop: the page was never popped — restore
                    // it at exact resting geometry.
                    stashed.pod.set_origin(Point::ZERO);
                    self.pages.push(stashed);
                } else {
                    // A completing interactive pop is the point where its pusher's
                    // result callback fires (the non-interactive pop queued it up
                    // front; the swipe defers until it commits).
                    if t.interactive
                        && let Some(callback) = stashed.on_result.take()
                    {
                        self.pending_results.push((callback, PopResult::empty()));
                        // Ask this frame's rebuild for a housekeeping pass so the
                        // callback runs on the settle frame instead of waiting for
                        // whatever input happens to arrive next.
                        frust_core::mark_pending_result_flush();
                    }
                    crate::authoring::teardown_child(&stashed.view, &mut stashed.pod, ctx);
                }
            }
            // Every page a `SetPages` push kept alive for the flight goes now, top
            // to bottom. Its result callback already fired at the op.
            if let Some(flight) = self.held_flight.take() {
                for mut held in flight.held {
                    held.reach.set(false);
                    crate::authoring::teardown_child(&held.view, &mut held.pod, ctx);
                }
            }
            // The reveal is over, completed or cancelled. Every page, the
            // restored one included, so none is left flagged outside a live
            // transition (see `PageEntry::revealing`). A float gated on the
            // revealed page shows at the paint of this same frame: the settle
            // finalize in `rebuild` flags `PAINT`, as does every op that
            // supersedes a transition.
            for page in &self.pages {
                page.revealing.set(false);
            }
            // Publication point: the transition is over. Publish an at-rest
            // snapshot for the (possibly just-restored) stack, keeping the
            // generation so an observer can still tell which transition ended.
            // Like `start_transition` this runs in a `BuildCtx` pass, so the
            // `active` falling edge is visible to a build-time observer on the
            // frame it happens.
            let generation = self.transition_state.get().generation;
            self.transition_state
                .set(TransitionState::settled(self.pages.len(), generation));
        }
    }

    /// Interactive-edge-swipe seam: pin the active transition's progress to `p`
    /// (an edge-swipe drag holds it here between frames). No-op if no
    /// transition is active.
    ///
    /// The gesture that drives this lives in `event`; the navigator supplies the
    /// held-progress driver state a swipe manipulates.
    pub fn set_transition_progress(&mut self, p: f64) {
        let Some(t) = self.transition.as_mut() else {
            return;
        };
        t.driver = TransitionDriver::Held { value: p };
        t.settled = false;
        // Publication point: a drag is holding the progress.
        self.publish_transition_progress(p, Some(true));
    }

    /// Interactive-edge-swipe seam: release the active transition into a spring
    /// settle toward `1.0` (non-negative `velocity`) or `0.0` (negative). No-op
    /// if no transition.
    ///
    /// Note: a settle toward `0.0` runs the *visual* reversal, but restoring the
    /// stack (un-popping the retained page on a cancelled pop) is the
    /// finalize path's responsibility — this seam only drives the progress
    /// driver.
    pub fn settle_transition(&mut self, velocity: f64) {
        let Some(t) = self.transition.as_mut() else {
            return;
        };
        let from = t.driver.value();
        let target = if velocity >= 0.0 { 1.0 } else { 0.0 };
        t.driver = settle_driver(t.settle_spring, from, velocity, target);
        t.settled = false;
        // Publication point: the drag released — progress is unchanged this
        // instant, but a spring (not a finger) drives it from here.
        self.publish_transition_progress(from, Some(false));
    }

    /// The set of pages an input event can reach, as an index range into
    /// `self.pages` (ascending = bottom-to-top).
    ///
    /// **The single derivation of "reachable"**, read by both
    /// [`route_top`](Self::route_top) and
    /// [`semantics`](Widget::semantics) so input reach and the accessibility
    /// tree can never drift apart (rule R23 — *navigator semantics forwarding
    /// follows input routing, exactly*). Today the set is exactly
    /// `{ pages.last() }`; if non-modal overlays ever start passing input
    /// through, both sides widen together by construction.
    ///
    /// This is deliberately **narrower** than the painted range
    /// [`base_visible_index`](Self::base_visible_index) yields: a page under a
    /// transparent overlay is [`PageVisibility::Visible`] — painted, but routed
    /// no input — and is therefore *not* in this set. Such a page's main tree
    /// stays out of both reaches; only the floats it keeps shown, which do take
    /// input, are published ([`painted_unrouted_pods`](Self::painted_unrouted_pods)).
    ///
    /// While a swipe is undecided this still names the page the swipe reveals,
    /// because the dragged page is already out of `pages`. It is the set of
    /// pages events are delivered to, and
    /// [`publish_reach`](Self::publish_reach) deliberately reads `false` for
    /// every page in that window: reach claims back presses, which the
    /// dragged page still owns until the swipe is decided.
    fn input_routed_pages(&self) -> std::ops::Range<usize> {
        self.pages.len().saturating_sub(1)..self.pages.len()
    }

    /// The pages `paint` draws other than the input-routed ones, bottom to top:
    /// at rest the visible range below the top; mid-transition the held
    /// backdrop, then the leaving page (stashed or still in the stack).
    fn painted_unrouted_pods(&self) -> Vec<&ChildPod> {
        let routed = self.input_routed_pages();
        let in_stack = |index: usize| (!routed.contains(&index)).then(|| &self.pages[index].pod);
        let Some(transition) = &self.transition else {
            return (self.base_visible_index()..routed.start)
                .map(|index| &self.pages[index].pod)
                .collect();
        };
        let mut pods = Vec::new();
        if let Some(flight) = &self.held_flight {
            for slot in &flight.backdrop {
                pods.extend(match *slot {
                    BackdropPage::Held(index) => Some(&flight.held[index].pod),
                    BackdropPage::Stack(index) => in_stack(index),
                });
            }
        }
        match &transition.stashed {
            Some(stashed) => pods.push(&stashed.pod),
            None => pods.extend(self.stack_leaving_index().and_then(in_stack)),
        }
        pods
    }

    /// Route an event to the top page via the shared single-child router.
    ///
    /// Walks [`input_routed_pages`](Self::input_routed_pages) top-first,
    /// stopping at the first page that consumes the event — one page today.
    fn route_top(&mut self, ctx: &mut EventCtx<'_>, event: &InputEvent) -> EventResult {
        for i in self.input_routed_pages().rev() {
            if crate::authoring::route_event_single(&mut self.pages[i].pod, ctx, event)
                == EventResult::Handled
            {
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }

    /// The event body with an explicit timestamp so velocity math is deterministic
    /// in tests ([`Widget::event`] supplies the event pass's input clock).
    ///
    /// Ordering: an active interactive swipe is driven first (it bypasses the
    /// mid-transition input block); then a pointer gesture a floated surface
    /// took on a covered page goes to that page alone
    /// ([`covered_captor`](Self::covered_captor)); otherwise a running
    /// transition suppresses all page routing; otherwise pointer events run
    /// the edge-swipe arm/steal machinery before falling through to normal
    /// top-page routing.
    ///
    /// # Barrier taps
    ///
    /// The top page always sees a pointer event first. When it leaves a
    /// primary `Down` unhandled, no hit-testing pod smaller than the navigator
    /// received the press (it crossed only layout wrappers or full-area pods,
    /// see [`lands_on_barrier`]), and the page has a dismissible
    /// [`barrier`](PushOptions::barrier), the navigator claims the press
    /// (capturing the pointer so the release comes back here) and records a
    /// [`BarrierPress`]. A release the page also leaves unhandled, with the
    /// same page still on top, completes the tap: it is queued in
    /// [`pending_barrier_dismiss`](Self::pending_barrier_dismiss) for the next
    /// rebuild, which routes it through the page's [`BackPolicy`]. A move past
    /// [`TOUCH_SLOP`], a `Cancel`, or a press the page handles clears it. Taps
    /// are subject to the mid-transition block like every other input.
    fn event_at(&mut self, ctx: &mut EventCtx<'_>, event: &InputEvent, t_ms: f64) -> EventResult {
        // An in-progress interactive swipe owns the pointer stream.
        if self.edge.active {
            return self.drive_edge_swipe(ctx, event, t_ms);
        }
        // A gesture a floated surface took on a covered page: the press reached
        // its owner by broadcast, so its follow-ups go down the capture path to
        // that page alone, and the release clears the page's link. Nothing else
        // on the page sees them (its main tree holds no capture), and neither
        // does the top page. Ahead of the transition block, which a press that
        // never reached a page as hit-tested input does not answer to.
        if matches!(event, InputEvent::Pointer(_))
            && let Some(covered) = self.covered_captor()
        {
            return crate::authoring::route_event_single(&mut self.pages[covered].pod, ctx, event);
        }
        // Input-blocking contract: while a non-interactive transition is
        // in flight, suppress ALL routing to pages.
        if self.transition.is_some() {
            return EventResult::Ignored;
        }
        let InputEvent::Pointer(p) = event else {
            // Focus-routed / scroll events route straight to the top page.
            return self.route_top(ctx, event);
        };
        match p.phase {
            PointerPhase::Down => {
                // Arm an edge-swipe on a left-edge Down over a poppable stack
                // whose top page currently honours the gesture. The navigator
                // does NOT capture here (ScrollView precedent): the page
                // still sees the Down and may capture; a later steal sends the page
                // a synthetic Cancel. No buffering/re-dispatch — children see Down
                // first.
                // Only a primary press arms the swipe: a secondary press is a
                // context gesture, never the start of an interactive pop.
                self.edge.armed = crate::authoring::presses(p)
                    && self.swipe_armable()
                    && self.pages.len() > 1
                    && p.position.x <= EDGE_SWIPE_ZONE_DP;
                // A new press: whatever an earlier gesture captured is stale.
                self.edge.drop_scroll_vetoes();
                if self.edge.armed {
                    // Captured now, while the scroll surfaces around this
                    // navigator are still forwarding the `Down`; raised only
                    // if the swipe is stolen.
                    self.edge.scroll_vetoes = crate::scroll::ambient_scroll_vetoes();
                    self.edge.down_start = p.position;
                    self.edge.tracker.clear();
                    self.edge.tracker.record(t_ms, p.position.x);
                }
                // R-B3-inner. A left-edge Down does not capture (above), so it
                // is forwarded through `route_top` unconditionally — a nested
                // navigator on the routed page's own `event_at` runs
                // underneath and may ALSO arm (both legitimately arm; nothing
                // is stolen yet). Record whatever armed below this navigator
                // into a fresh claim cell, read it back once routing returns
                // (`edge.inner_claimed`, consulted at the Move steal site),
                // and propagate the combined result into whatever cell is now
                // ambient — this navigator's own host, if any — so a third
                // nesting level defers too.
                let claim = Rc::new(Cell::new(false));
                let (routed, smallest_hit) = ctx.track_pointer_hits(|ctx| {
                    with_swipe_claim(&claim, || self.route_top(ctx, event))
                });
                self.edge.inner_claimed = claim.get();
                if let Some(host) = ambient_swipe_claim() {
                    host.set(self.edge.inner_claimed || self.edge.armed);
                }
                // Barrier tap: the page left a primary press unhandled over its
                // dismissible barrier. Claim it so the release returns here. A
                // press a smaller-than-the-navigator hit-testing pod received
                // landed on the page's content (a card, its text), however
                // inert that content is, so it is not a barrier press. Layout
                // wrappers (padding, alignment, safe areas) record nothing, so
                // a press beside a wrapped sheet still reaches the barrier.
                self.barrier_press = None;
                if routed == EventResult::Ignored
                    && crate::authoring::presses(p)
                    && lands_on_barrier(smallest_hit, ctx.size().area())
                    && let Some(top) = self.pages.last()
                    && top.barrier.is_some()
                    && top.barrier_dismissible
                {
                    self.barrier_press = Some(BarrierPress {
                        page: Rc::clone(&top.reach),
                        down: p.position,
                    });
                    ctx.capture_pointer();
                    return EventResult::Handled;
                }
                routed
            }
            PointerPhase::Move => {
                // A drag past the slop is not a barrier tap.
                if self
                    .barrier_press
                    .as_ref()
                    .is_some_and(|press| (p.position - press.down).hypot() > TOUCH_SLOP)
                {
                    self.barrier_press = None;
                }
                if !self.edge.armed {
                    return self.route_top(ctx, event);
                }
                self.edge.tracker.record(t_ms, p.position.x);
                let dx = p.position.x - self.edge.down_start.x;
                let dy = p.position.y - self.edge.down_start.y;
                if dx > TOUCH_SLOP && dx.abs() > dy.abs() {
                    // Decisive rightward horizontal drag → STEAL from the page —
                    // after re-validating everything the `Down` arm captured
                    // against, since a rebuild may have run between then and now:
                    //
                    // R-B3-inner: a nested navigator on the same `Down` armed too
                    // (`edge.inner_claimed`) — it is upstream of nobody in the
                    // routing order, so defer to it instead of stealing here.
                    if self.edge.inner_claimed {
                        self.edge.armed = false;
                        return self.route_top(ctx, event);
                    }
                    // BackPolicy/pop_swipe re-check (§4.1): a push applied between
                    // `Down` and now may have put a page on top this arm no longer
                    // honours (a DismissAnimated/Veto top, or a page-level
                    // `pop_swipe(false)` override), and the top page's
                    // `can_pop` cell may have flipped to `false` since.
                    //
                    // Depth re-check: a programmatic pop/replace applied at a
                    // rebuild between this arm's `Down` and now may have emptied
                    // the poppable stack. `begin_interactive_pop`'s only depth
                    // check is a debug-only `debug_assert!` (compiled out in
                    // release), so without this guard a stale arm could steal
                    // wrongly or pop the root page in a release build — draining
                    // the stack to zero pages. Either way, drop the stale arm and
                    // fall through to normal routing rather than stealing.
                    if self.pages.len() <= 1 || !self.swipe_armable() {
                        self.edge.armed = false;
                        return self.route_top(ctx, event);
                    }
                    // The drag is measured from here, not from the `Down`,
                    // so the page starts at rest rather than jumping by the
                    // slop (Flutter's `DragStartBehavior.start`).
                    self.edge.drag_origin_x = p.position.x;
                    self.begin_interactive_pop();
                    self.edge.armed = false;
                    self.edge.active = true;
                    // The navigator owns the drag until release: a scroll
                    // surface around it must not take over when the finger
                    // wanders vertically.
                    self.edge.raise_scroll_vetoes();
                    ctx.capture_pointer();
                    ctx.request_redraw();
                    EventResult::Handled
                } else if dy.abs() > TOUCH_SLOP || dx < -TOUCH_SLOP {
                    // Vertical dominance or a leftward drag: not an edge pop. Disarm
                    // and let the page own the gesture (e.g. a ScrollView child that
                    // starts in the edge zone but drags vertically still scrolls).
                    self.edge.armed = false;
                    self.edge.inner_claimed = false;
                    self.edge.drop_scroll_vetoes();
                    self.route_top(ctx, event)
                } else {
                    // Still within slop: keep observing, forward to the page.
                    self.route_top(ctx, event)
                }
            }
            PointerPhase::Up | PointerPhase::Cancel => {
                // An armed-but-never-stolen gesture just releases its arm; the page
                // owned the Down/Move/Up stream throughout. Clears the R-B3-inner
                // claim too, so a later independent swipe is not deferred against a
                // stale record from this one.
                self.edge.armed = false;
                self.edge.inner_claimed = false;
                self.edge.drop_scroll_vetoes();
                let press = self.barrier_press.take();
                let routed = self.route_top(ctx, event);
                // Barrier tap completes: the page left the release unhandled too,
                // and the pressed page is still the top. The dismissal itself
                // waits for the next rebuild (a pop needs a `BuildCtx`); the
                // mark makes a mobile frame gate run that rebuild.
                if p.phase == PointerPhase::Up
                    && routed == EventResult::Ignored
                    && let Some(press) = press
                    && self.pages.last().is_some_and(|top| {
                        Rc::ptr_eq(&top.reach, &press.page)
                            && top.barrier.is_some()
                            && top.barrier_dismissible
                    })
                {
                    self.pending_barrier_dismiss = Some(press.page);
                    frust_core::mark_pending_result_flush();
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                routed
            }
        }
    }

    /// Route a completed barrier tap (see [`event_at`](Self::event_at)'s
    /// barrier taps) through the top page's [`BackPolicy`], exactly as a back
    /// press: only if the tapped page is still the top, so an op applied in
    /// between that popped, replaced or covered it drops the tap.
    fn apply_barrier_dismiss(&mut self, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        let Some(page) = self.pending_barrier_dismiss.take() else {
            return ChangeFlags::NONE;
        };
        if !self
            .back_top()
            .is_some_and(|top| Rc::ptr_eq(&top.reach, &page))
        {
            return ChangeFlags::NONE;
        }
        let flags = self.apply_request_back(ctx);
        self.publish_state();
        flags
    }

    /// Pop the top page (the shared body of [`NavOp::Pop`] and a
    /// [`BackPolicy::Pop`] back request), delivering `result` to the popped
    /// page's pusher-registered callback. A pop of the last/root page is a safe
    /// no-op (the navigator always keeps one page; the result payload is
    /// dropped). Transitions are preserved: an animated page animates out and is
    /// torn down on settle. Returns the accumulated dirtiness.
    ///
    /// While a swipe is undecided the top is the dragged page, the one
    /// `can_pop` counted, so the pop completes the swipe and nothing beneath
    /// it is popped.
    fn apply_pop(&mut self, result: PopResult, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        if self.swipe_undecided() {
            return self.complete_swipe(result, ctx);
        }
        let mut flags = ChangeFlags::NONE;
        if self.pages.len() > 1 {
            // The outgoing page's own focus link, read before `cancel_top` drops
            // it (see `top_pod_focused`).
            let outgoing_focused = self.top_pod_focused();
            self.cancel_top();
            // Disarm any pending edge-swipe: this pop shrinks the stack, so an arm
            // captured before it must not later steal an interactive pop against
            // the now-shallower stack (mirrors the `cancel_top` contract).
            self.edge.armed = false;
            self.edge.inner_claimed = false;
            let mut popped = self.pages.pop().expect("len checked > 1");
            popped.token = None;
            let spec = popped.transition;
            if let Some(callback) = popped.on_result.take() {
                self.pending_results.push((callback, result));
                // Ask this frame's rebuild for a housekeeping pass so the callback
                // runs on the very frame the pop applied, with no input needed.
                // `apply_pop` is only ever reached through the op queue, whose
                // `enqueue` already raised this mark before the rebuild started —
                // idempotent, so a defensive re-raise here is free insurance
                // against a future caller reaching this method any other way.
                frust_core::mark_pending_result_flush();
            }
            // Full gate (`top_pod_focused`): the popped page's own link ANDed
            // with the rebuild-pass chain down to this navigator. A pop inside a
            // navigator that never held focus leaves an unrelated subtree's live
            // session alone.
            if outgoing_focused && ctx.has_focus() {
                self.needs_ime_clear = true;
            }
            if spec.is_animated() {
                // Keep the popped page alive & painted, animating out; torn down
                // on settle (a pop reverses its transition).
                self.start_transition(spec, true, Some(popped), ctx);
            } else {
                crate::authoring::teardown_child(&popped.view, &mut popped.pod, ctx);
            }
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    /// The identity [`PageToken`]s held on this stack report, matched by
    /// [`NavigatorController::has_page`].
    fn stack_id(&self) -> usize {
        stack_id(&self.depth)
    }

    /// Point every token this navigator holds at its current stack identity,
    /// after a controller swap rebound [`depth`](Self::depth).
    fn rebind_tokens(&self) {
        let stack = self.stack_id();
        let stashed = self.transition.as_ref().and_then(|t| t.stashed.as_ref());
        for page in self.pages.iter().chain(stashed) {
            if let Some(token) = &page.token {
                token.rebind(stack);
            }
        }
    }

    /// Remove the page `token` marks (the [`NavOp::PopPage`] arm), delivering
    /// `result` to its result callback. See
    /// [`NavigatorController::pop_page`] for the contract:
    ///
    /// - the page an interactive edge swipe is dragging (stashed, but still on
    ///   the stack until the swipe commits): the swipe completes now, its
    ///   callback taking `result`;
    /// - the top of `pages`, with no swipe above it: [`apply_pop`](Self::apply_pop);
    /// - the root, or no page at all: nothing, `result` dropped;
    /// - any other page: [`remove_covered`](Self::remove_covered).
    fn apply_pop_page(
        &mut self,
        token: &PageToken,
        result: PopResult,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let swiping = self.swipe_undecided();
        if self.swiped_page().is_some_and(|page| page.holds(token)) {
            return self.complete_swipe(result, ctx);
        }
        let Some(index) = self.pages.iter().position(|page| page.holds(token)) else {
            return ChangeFlags::NONE;
        };
        if index == 0 {
            return ChangeFlags::NONE;
        }
        if index + 1 == self.pages.len() && !swiping {
            return self.apply_pop(result, ctx);
        }
        self.remove_covered(index, result, ctx)
    }

    /// Commit an undecided swipe now, handing `result` to the dragged page's
    /// result callback; finalize tears the page down. Nothing else is popped.
    fn complete_swipe(&mut self, result: PopResult, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        let Some(t) = self.transition.as_mut().filter(|t| t.interactive) else {
            return ChangeFlags::NONE;
        };
        if let Some(dragged) = t.stashed.as_mut() {
            dragged.token = None;
            if let Some(callback) = dragged.on_result.take() {
                self.pending_results.push((callback, result));
                frust_core::mark_pending_result_flush();
            }
        }
        t.restore_on_finalize = false;
        self.finalize_transition(ctx);
        ChangeFlags::LAYOUT | ChangeFlags::PAINT
    }

    /// Remove the page at `index`, which is not the top of the stack, with no
    /// transition of its own; the pages above keep their state and focus.
    ///
    /// Its result callback takes `result`. A page a running push is animating
    /// out (its in-stack leaving page) moves into that transition's stash, so
    /// the push finishes as it started and the page is torn down at settle;
    /// any other page is torn down now. Hero rects captured from the page an
    /// interactive swipe is revealing are dropped with it.
    fn remove_covered(
        &mut self,
        index: usize,
        result: PopResult,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let leaving_of_push = self.transition.as_ref().is_some_and(|t| {
            !t.interactive && !t.is_pop && t.stashed.is_none() && index + 2 == self.pages.len()
        });
        let reveal_target = self
            .transition
            .as_ref()
            .is_some_and(|t| t.interactive && index + 1 == self.pages.len());
        let mut removed = self.pages.remove(index);
        removed.token = None;
        removed.reach.set(false);
        removed.revealing.set(false);
        if let Some(callback) = removed.on_result.take() {
            self.pending_results.push((callback, result));
            frust_core::mark_pending_result_flush();
        }
        // A covered page is routed no input, but a float of its own may hold
        // a gesture (see `covered_captor`) or, defensively, focus.
        if removed.pod.is_active() {
            crate::authoring::cancel_pod(&mut removed.pod);
            removed.pod.set_active(false);
        }
        if removed.pod.is_focused() {
            removed.pod.set_focused(false);
            if ctx.has_focus() {
                self.needs_ime_clear = true;
            }
        }
        if reveal_target {
            // The swipe now reveals the page below the removed one.
            self.reveal_top();
            if let Some(t) = self.transition.as_mut() {
                t.hero_entering.clear();
            }
        }
        match self.transition.as_mut() {
            Some(t) if leaving_of_push => t.stashed = Some(removed),
            _ => crate::authoring::teardown_child(&removed.view, &mut removed.pod, ctx),
        }
        ChangeFlags::LAYOUT | ChangeFlags::PAINT
    }

    /// Route a back press through the top page's [`BackPolicy`]:
    ///
    /// - [`Pop`](BackPolicy::Pop) → a normal [`apply_pop`](Self::apply_pop) (the
    ///   existing path, transitions preserved; a no-op at the root) — unless
    ///   the page's [`PushOptions::can_pop`] cell reads `false` at this moment,
    ///   which keeps the page and bumps its dismiss signal once, as below;
    /// - [`DismissAnimated`](BackPolicy::DismissAnimated) → increment the top
    ///   page's dismiss-signal generation (the page's own subtree observes it
    ///   and begins its exit, then pops itself); the stack is unchanged now, so
    ///   only `PAINT` is flagged (a repaint is needed for the page to observe the
    ///   bump);
    /// - [`Veto`](BackPolicy::Veto) → the press is *consumed* (the page claimed
    ///   it via `back_interest`, so it never reached the platform) but nothing
    ///   happens — no signal, no stack change, no dirtiness.
    ///
    /// While a swipe is undecided the press applies to the dragged page, the
    /// top the published state reports: it completes the swipe, or, when the
    /// page's `can_pop` cell now reads `false`, bumps its signal and leaves
    /// the swipe to its own outcome. It never pops a page beneath the swipe.
    fn apply_request_back(&mut self, ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        let policy = self.back_top().map(|p| p.back).unwrap_or(BackPolicy::Pop);
        // The `can_pop` cell is read now, as the press is applied, not when it
        // was queued.
        let blocked = self.back_top().is_some_and(PageEntry::pop_blocked);
        match policy {
            BackPolicy::Pop if !blocked => self.apply_pop(PopResult::empty(), ctx),
            BackPolicy::Pop | BackPolicy::DismissAnimated => {
                if let Some(top) = self.back_top()
                    && let Some(signal) = &top.dismiss_signal
                {
                    // Bump exactly once per request — the page compares the shared
                    // generation against its last-seen value and reacts.
                    signal.set(signal.get().wrapping_add(1));
                }
                ChangeFlags::PAINT
            }
            // Consumed, but no visible change and no stack mutation.
            BackPolicy::Veto => ChangeFlags::NONE,
        }
    }

    /// Make the stack exactly `specs` (the [`NavOp::SetPages`] arm), returning the
    /// dirtiness; the caller's `publish_state` commits depth, routes and visibility.
    ///
    /// A page whose key matches an old page is retained: pod, widget state,
    /// `on_result`, back policy, barrier, opacity, visibility and reach stay, and
    /// it takes the new builder, route and transition (a shell keeps its route).
    /// Every other old page is removed, top to bottom, its `on_result` firing empty
    /// now. New pages build before anything is torn down. A fresh animated top
    /// pushes, a retained top over a removed animated old top pops, and anything
    /// else (or [`OpsPass::FirstBuild`]) flies nothing, per Flutter's
    /// `DefaultTransitionDelegate`.
    fn apply_set_pages(
        &mut self,
        specs: Vec<PageSpec<State>>,
        pass: OpsPass,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // Defensive backstop: `NavigatorController::set_pages` drops an empty list,
        // and one reaching here must not drain the stack.
        if specs.is_empty() {
            return ChangeFlags::NONE;
        }
        // First, so a cancelled swipe still settling restores its page into the
        // list reconciled below rather than above the new stack. An unreleased
        // swipe completes, as under any other superseding op.
        self.finalize_transition(ctx);
        let from_depth = self.pages.len();
        // Read before `cancel_top` drops it (see `top_pod_focused`).
        let outgoing_focused = self.top_pod_focused();
        // Matching precedes `cancel_top`, because a retained top skips it.
        let matches = match_retained(&specs, &self.pages);
        let old_top_stays_top = from_depth > 0
            && matches[specs.len() - 1].is_some_and(|old_index| old_index + 1 == from_depth);
        // A retained top keeps its focus, pointer capture and IME session whatever
        // happens below it; a top that stops being the top (removed, or retained
        // and covered) loses them, and the IME surface clears if it held focus.
        if !old_top_stays_top {
            self.cancel_top();
        }
        // A stack mutation invalidates an arm captured against the old stack.
        self.edge.armed = false;
        self.edge.inner_claimed = false;

        let old_visible_from = self.base_visible_index();
        let mut old: Vec<Option<PageEntry<State>>> = std::mem::take(&mut self.pages)
            .into_iter()
            .map(Some)
            .collect();
        // For each old page, its index in the new list if retained.
        let mut retained_at: Vec<Option<usize>> = vec![None; from_depth];

        let new_top = specs.len() - 1;
        let new_top_fresh = matches[new_top].is_none();
        let own_reach = self.reachable();
        let mut pages = Vec::with_capacity(specs.len());
        for (index, (spec, matched)) in specs.into_iter().zip(matches).enumerate() {
            let transition = self.effective_spec(spec.transition);
            pages.push(match matched {
                Some(old_index) => {
                    retained_at[old_index] = Some(index);
                    let mut entry = old[old_index]
                        .take()
                        .expect("match_retained uses each key once");
                    entry.builder = spec.builder;
                    if !matches!(spec.key, Some(PageKey::Shell(_))) {
                        entry.route = spec.route;
                    }
                    entry.transition = transition;
                    entry
                }
                None => {
                    // Live from before the builder runs, so a nested navigator
                    // built in there reads a correct value on its first `build`.
                    let reach = Rc::new(Cell::new(index == new_top && own_reach));
                    let revealing = Rc::new(Cell::new(false));
                    let (view, pod) = with_page_reach(self.page_scope(&reach, &revealing), || {
                        let view = (spec.builder)();
                        let pod = crate::authoring::build_child(&view, ctx);
                        (view, pod)
                    });
                    PageEntry {
                        builder: spec.builder,
                        view,
                        pod,
                        opaque: spec.opaque,
                        on_result: None,
                        transition,
                        back: BackPolicy::Pop,
                        dismiss_signal: None,
                        visibility: None,
                        on_visibility: None,
                        reconciled_covered: false,
                        route: spec.route,
                        pop_swipe: None,
                        can_pop: None,
                        reach,
                        revealing,
                        boundary: RetainedBoundary::new(),
                        barrier: None,
                        barrier_dismissible: false,
                        key: spec.key,
                        token: None,
                    }
                }
            });
        }

        // Removed pages, top to bottom, each with its old index. Out of `pages`, so
        // out of `publish_reach`'s sight: a nested navigator riding out a flight on
        // one must not keep claiming back presses.
        let mut removed = Vec::new();
        for (old_index, slot) in old.into_iter().enumerate().rev() {
            let Some(mut entry) = slot else { continue };
            entry.reach.set(false);
            entry.token = None;
            if let Some(callback) = entry.on_result.take() {
                self.pending_results.push((callback, PopResult::empty()));
                frust_core::mark_pending_result_flush();
            }
            removed.push((old_index, entry));
        }
        let old_top_removed = removed
            .first()
            .is_some_and(|(old_index, _)| *old_index + 1 == from_depth);
        self.pages = pages;
        // Full gate (`top_pod_focused`): the removed page's own link ANDed with the
        // rebuild-pass chain down to this navigator. `ctx.has_focus()` is unchanged
        // by the `build_child` above: that descent restores the chain on the way out.
        if !old_top_stays_top && outgoing_focused && ctx.has_focus() {
            self.needs_ime_clear = true;
        }

        let may_fly = pass == OpsPass::Rebuild;
        let new_top_spec = self.pages[new_top].transition;
        if may_fly && new_top_fresh && new_top_spec.is_animated() {
            // Push: the old top leaves under the fresh top. Every other removed
            // page is held until settle, and whatever was visible below a
            // non-opaque old top stays painted (the backdrop).
            let stashed = old_top_removed.then(|| removed.remove(0).1);
            let backdrop = (old_visible_from..from_depth.saturating_sub(1))
                .map(|old_index| match retained_at[old_index] {
                    Some(index) => BackdropPage::Stack(index),
                    None => BackdropPage::Held(
                        removed
                            .iter()
                            .position(|(removed_index, _)| *removed_index == old_index)
                            .expect("an old page not retained was removed"),
                    ),
                })
                .collect();
            self.held_flight = Some(HeldFlight {
                held: removed.into_iter().map(|(_, entry)| entry).collect(),
                backdrop,
                leaving_index: retained_at.last().copied().flatten(),
            });
            self.stage_transition(new_top_spec, false, stashed, from_depth);
        } else {
            // Pop: the retained top is the new top and the removed old top animates
            // out reversed by its stored spec; other removed pages tear down now.
            if may_fly && !new_top_fresh && old_top_removed {
                let spec = removed[0].1.transition;
                if spec.is_animated() {
                    let leaving = removed.remove(0).1;
                    self.stage_transition(spec, true, Some(leaving), from_depth);
                }
            }
            for (_, mut entry) in removed {
                crate::authoring::teardown_child(&entry.view, &mut entry.pod, ctx);
            }
        }
        ChangeFlags::LAYOUT | ChangeFlags::PAINT
    }

    /// Drain and apply the controller's queued ops (structural changes only),
    /// building/tearing down pods through `ctx`. Returns the accumulated dirtiness.
    fn apply_ops(
        &mut self,
        ops: Vec<NavOp<State>>,
        pass: OpsPass,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        for op in ops {
            // A held flight records stack indices, which any op but `SetPages`
            // (which finalizes itself) would leave stale: end the flight first.
            if self.held_flight.is_some() && !matches!(op, NavOp::SetPages { .. }) {
                self.finalize_transition(ctx);
            }
            match op {
                NavOp::Push {
                    builder,
                    opaque,
                    on_result,
                    transition,
                    back,
                    dismiss_signal,
                    on_visibility,
                    route,
                    pop_swipe,
                    can_pop,
                    barrier,
                    barrier_dismissible,
                    key,
                    token,
                } => {
                    let token = token.and_then(|t| HeldToken::attach(t, self.stack_id()));
                    let spec = self.effective_spec(transition);
                    // A push severs nothing, but it does *cover* the current top
                    // — and a covered page's session must go down with the
                    // keyboard, which is why the existing
                    // `push_clears_focused_field_ime_surface` behavior is
                    // deliberate. The COVERED page is therefore the outgoing pod
                    // here; read its link before `cancel_top` drops it (see
                    // `top_pod_focused`).
                    let covered_focused = self.top_pod_focused();
                    self.cancel_top();
                    // Disarm any pending edge-swipe: a structural stack mutation
                    // invalidates an arm captured against the pre-mutation stack
                    // (mirrors the capture/focus-clearing `cancel_top` contract).
                    self.edge.armed = false;
                    self.edge.inner_claimed = false;
                    // The incoming page becomes the top, so it is reachable iff
                    // this navigator is; its cell is live from before its own
                    // builder runs, so a nested navigator built in there reads a
                    // correct value on its very first `build`.
                    let reach = Rc::new(Cell::new(self.reachable()));
                    let revealing = Rc::new(Cell::new(false));
                    let (view, pod) = with_page_reach(self.page_scope(&reach, &revealing), || {
                        let view = builder();
                        let pod = crate::authoring::build_child(&view, ctx);
                        (view, pod)
                    });
                    self.pages.push(PageEntry {
                        builder,
                        view,
                        pod,
                        opaque,
                        on_result,
                        transition: spec,
                        back,
                        dismiss_signal,
                        // `None`, not `Current`: the end-of-`apply_ops`
                        // `publish_state` is what fires this page's opening
                        // `Current` observation.
                        visibility: None,
                        on_visibility,
                        reconciled_covered: false,
                        route,
                        pop_swipe,
                        can_pop,
                        reach,
                        revealing,
                        boundary: RetainedBoundary::new(),
                        barrier,
                        barrier_dismissible,
                        key,
                        token,
                    });
                    // Full gate (`top_pod_focused`): the covered page's own link
                    // ANDed with the rebuild-pass chain down to this navigator.
                    // `ctx.has_focus()` is unchanged by the `build_child` above —
                    // that descent restores the chain on the way out.
                    if covered_focused && ctx.has_focus() {
                        self.needs_ime_clear = true;
                    }
                    // A push's leaving page (now at `len - 2`) stays in the stack;
                    // the transition keeps it painted (culling deferred to settle).
                    if spec.is_animated() && self.pages.len() >= 2 {
                        self.start_transition(spec, false, None, ctx);
                    }
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
                NavOp::Pop { result } => {
                    flags |= self.apply_pop(result, ctx);
                }
                NavOp::PopPage { token, result } => {
                    flags |= self.apply_pop_page(&token, result, ctx);
                }
                NavOp::RequestBack => {
                    flags |= self.apply_request_back(ctx);
                }
                NavOp::Replace {
                    builder,
                    opaque,
                    transition,
                    route,
                    can_pop,
                    dismiss_signal,
                    key,
                    extras,
                } => {
                    let ReplaceExtras {
                        back,
                        result,
                        on_visibility,
                        pop_swipe,
                        barrier,
                        barrier_dismissible,
                        token,
                    } = extras;
                    // The outgoing page's token leaves with it; the replacement
                    // carries only one of its own.
                    if let Some(top) = self.pages.last_mut() {
                        top.token = None;
                    }
                    let token = token.and_then(|t| HeldToken::attach(t, self.stack_id()));
                    let spec = self.effective_spec(transition);
                    // The outgoing page's pending callback moves to the
                    // replacement when asked and the replacement has none of its
                    // own; otherwise it dies with the page, never fired here.
                    let on_result = match result {
                        ResultSlot::Set(callback) => {
                            // A depth-1 page is never popped, so a callback of
                            // its own cannot fire by a pop.
                            #[cfg(debug_assertions)]
                            if self.pages.len() == 1 {
                                eprintln!(
                                    "frust-widgets: Router::replace_with gave a depth-1 page an on_result; it cannot fire by a pop"
                                );
                            }
                            Some(callback)
                        }
                        ResultSlot::Carry => {
                            self.pages.last_mut().and_then(|top| top.on_result.take())
                        }
                        ResultSlot::Drop => None,
                    };
                    // The replaced top is the outgoing pod; read its link before
                    // `cancel_top` drops it (see `top_pod_focused`).
                    let outgoing_focused = self.top_pod_focused();
                    self.cancel_top();
                    // Disarm any pending edge-swipe: replacing the top page
                    // invalidates an arm captured against the outgoing page
                    // (mirrors the `cancel_top` capture/focus-clearing contract).
                    self.edge.armed = false;
                    self.edge.inner_claimed = false;
                    // As the push arm: the replacement page is the new top.
                    let reach = Rc::new(Cell::new(self.reachable()));
                    let revealing = Rc::new(Cell::new(false));
                    let (view, pod) = with_page_reach(self.page_scope(&reach, &revealing), || {
                        let view = builder();
                        let pod = crate::authoring::build_child(&view, ctx);
                        (view, pod)
                    });
                    if let Some(top) = self.pages.last_mut() {
                        let entry = PageEntry {
                            builder,
                            view,
                            pod,
                            opaque,
                            on_result,
                            transition: spec,
                            back,
                            // Bumped only by a press its `can_pop` gate keeps.
                            dismiss_signal,
                            visibility: None,
                            on_visibility,
                            reconciled_covered: false,
                            route,
                            pop_swipe,
                            can_pop,
                            reach: Rc::clone(&reach),
                            revealing: Rc::clone(&revealing),
                            boundary: RetainedBoundary::new(),
                            barrier,
                            barrier_dismissible,
                            key,
                            token,
                        };
                        if spec.is_animated() {
                            // Stash the old top and animate the new one in over it
                            // (push-like direction); torn down on settle.
                            let old = std::mem::replace(top, entry);
                            self.start_transition(spec, false, Some(old), ctx);
                        } else {
                            crate::authoring::teardown_child(&top.view, &mut top.pod, ctx);
                            *top = entry;
                        }
                    } else {
                        // Defensive: an empty stack should not occur (build seeds
                        // the root page), but replace-into-empty pushes.
                        self.pages.push(PageEntry {
                            builder,
                            view,
                            pod,
                            opaque,
                            on_result,
                            transition: spec,
                            back,
                            dismiss_signal,
                            visibility: None,
                            on_visibility,
                            reconciled_covered: false,
                            route,
                            pop_swipe,
                            can_pop,
                            reach,
                            revealing,
                            boundary: RetainedBoundary::new(),
                            barrier,
                            barrier_dismissible,
                            key,
                            token,
                        });
                    }
                    // Full gate (`top_pod_focused`): the replaced page's own link
                    // ANDed with the rebuild-pass chain down to this navigator.
                    if outgoing_focused && ctx.has_focus() {
                        self.needs_ime_clear = true;
                    }
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
                NavOp::SetPages { pages } => {
                    flags |= self.apply_set_pages(pages, pass, ctx);
                }
            }
        }
        // Publish the (possibly changed) stack depth + back-interest so
        // `NavigatorController::can_pop`/`back_interest` reflect this batch of
        // ops.
        self.publish_state();
        flags
    }

    /// The stack index of an in-flight transition's leaving page when it was not
    /// stashed: the old top a [`NavOp::SetPages`] push retained, otherwise the page
    /// below the new top.
    fn stack_leaving_index(&self) -> Option<usize> {
        let retained_old_top = self.held_flight.as_ref().and_then(|f| f.leaving_index);
        let n = self.pages.len();
        retained_old_top.or((n >= 2).then(|| n - 2))
    }

    /// Lay out the pages a transition involves (entering = top of stack, leaving =
    /// the retained page or the page below, and any [`HeldFlight::backdrop`] page),
    /// returning the union size. A held page outside the backdrop was covered and
    /// stays so. Origins are reset to `ZERO`; paint applies the animated offset per
    /// frame.
    fn layout_transition(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let mut size = Size::ZERO;
        if let Some(entry) = self.pages.last_mut() {
            let child = entry.pod.layout_child(ctx, bc);
            entry.pod.set_origin(Point::ZERO);
            size = Size::new(size.width.max(child.width), size.height.max(child.height));
        }
        // Leaving page: retained (pop/replace) or the page below (push).
        let has_stashed = self
            .transition
            .as_ref()
            .map(|t| t.stashed.is_some())
            .unwrap_or(false);
        if has_stashed {
            if let Some(t) = self.transition.as_mut()
                && let Some(stashed) = t.stashed.as_mut()
            {
                let child = stashed.pod.layout_child(ctx, bc);
                stashed.pod.set_origin(Point::ZERO);
                size = Size::new(size.width.max(child.width), size.height.max(child.height));
            }
        } else if let Some(index) = self.stack_leaving_index() {
            let child = self.pages[index].pod.layout_child(ctx, bc);
            self.pages[index].pod.set_origin(Point::ZERO);
            size = Size::new(size.width.max(child.width), size.height.max(child.height));
        }
        if let Some(flight) = self.held_flight.as_mut() {
            for slot in &flight.backdrop {
                let entry = backdrop_entry(*slot, &mut flight.held, &mut self.pages);
                let child = entry.pod.layout_child(ctx, bc);
                entry.pod.set_origin(Point::ZERO);
                size = Size::new(size.width.max(child.width), size.height.max(child.height));
            }
        }
        bc.constrain(size)
    }

    /// Paint a transition frame: advance the driver, resolve per-page geometry,
    /// and paint both pages (clipped to the navigator area) in the order the
    /// direction dictates. Requests the next frame while running; flags `settled`
    /// (finalized on the next rebuild) once the driver reaches rest.
    fn paint_transition(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // LAZY driver resolution (mirrors `motion::switcher`'s deferred driver):
        // the first paint of a programmatic transition resolves `ThemeDefault`
        // timing + `reduce_motion` against the active `MotionScheme` — which the
        // `BuildCtx` that staged the transition could not reach — and rebuilds
        // the driver, preset, and settle spring before this frame advances. With
        // no theme threaded the `make_driver` fallback built at
        // `start_transition` (M3 defaults) stands (docs/CODE_STANDARDS.md).
        if let Some(spec) = self.transition.as_ref().and_then(|t| t.pending_spec) {
            if let Some(theme) = Theme::from_paint_ctx(ctx) {
                let reduced_fade = MotionExtras::of(Some(theme)).reduced_fade_duration();
                let resolved = resolve_spec_with(spec, Some(&theme.motion), reduced_fade);
                let (driver, settle_spring) = make_driver(resolved.timing);
                if let Some(t) = self.transition.as_mut() {
                    t.driver = driver;
                    t.preset = resolved.preset;
                    t.settle_spring = settle_spring;
                }
            }
            if let Some(t) = self.transition.as_mut() {
                t.pending_spec = None;
            }
        }
        // An interactive edge-swipe pop resolves `reduce_motion` once, here on its
        // first paint and before `resolve_layers` runs, so a `Custom` function is
        // never called for a reduced-motion user. Without a theme the preset
        // stands. The release settle takes the reduced timing `resolve_spec`
        // gives a programmatic collapse. The collapsed preset carries no hero
        // flights, exactly as on the programmatic collapse.
        if self
            .transition
            .as_ref()
            .is_some_and(|t| t.pending_interactive_reduce)
        {
            let themed = Theme::from_paint_ctx(ctx).filter(|th| th.motion.reduce_motion);
            let reduced_fade = MotionExtras::of(themed).reduced_fade_duration();
            let motion = themed.map(|th| th.motion);
            if let Some(t) = self.transition.as_mut() {
                if let Some(motion) = motion
                    && t.preset != PageTransition::None
                {
                    let spec = TransitionSpec {
                        preset: t.preset,
                        timing: Timing::ThemeDefault,
                        pop_timing: None,
                    };
                    let resolved = resolve_spec_with(spec, Some(&motion), reduced_fade);
                    t.preset = resolved.preset;
                    t.settle_spring = settle_spring_within(resolved.timing);
                }
                t.pending_interactive_reduce = false;
            }
        }
        let (adv, is_pop, preset, has_stashed) = {
            let t = self.transition.as_mut().expect("transition present");
            let adv = t.driver.advance(ctx.frame_time());
            (adv, t.is_pop, t.preset, t.stashed.is_some())
        };
        // Publication point, immediately after the driver advanced: this is the
        // ONLY place progress moves for a programmatic transition, and it is what
        // makes a read from a widget painted AFTER the navigator frame-exact.
        // See `NavigatorController::transition`'s timing contract.
        self.publish_transition_progress(adv.value, None);
        let area = ctx.size();
        let nav_origin = ctx.origin();
        let (enter_layer, leave_layer) = resolve_layers(preset, adv.value, is_pop, area);
        let (enter_barrier, leave_barrier) =
            self.transition_barriers(adv.value.clamp(0.0, 1.0), is_pop, has_stashed);
        // Only an opaque top page gets the iOS depth. A non-opaque one leaves
        // the page below visible at rest, where nothing paints the scrim, so it
        // would pop in or out as the transition starts or settles. The top page
        // is the one stashed by a pop, else the stack top.
        let top_page = if is_pop {
            self.transition.as_ref().and_then(|t| t.stashed.as_ref())
        } else {
            self.pages.last()
        };
        let cover = if top_page.is_some_and(|page| page.opaque) {
            ios_cover(preset, adv.value, is_pop)
        } else {
            0.0
        };

        // Shared-element ("hero") directives for this frame, derived from the
        // rects the *previous* frame captured (page layout is static during a
        // transition, so last frame's rects are the current resting geometry).
        // The morph rect is clamped-progress interpolated so a spatial-spring
        // overshoot past 1.0 never flips a hero dimension.
        let (enter_dirs, leave_dirs) = self.hero_directives(
            adv.value.clamp(0.0, 1.0),
            is_pop,
            nav_origin,
            (enter_layer.alpha, leave_layer.alpha),
            preset,
        );

        // Clip every offset page to the navigator's own area — content that slides
        // off-screen must not bleed past the navigator (relevant when nested).
        scene.push_clip(nav_origin, area);
        // A `SetPages` push's backdrop paints first and at rest: it is whatever the
        // leaving page was over, and moves with neither layer.
        if let Some(flight) = self.held_flight.as_mut() {
            for slot in &flight.backdrop {
                let entry = backdrop_entry(*slot, &mut flight.held, &mut self.pages);
                paint_barrier(ctx, scene, entry.barrier.map(|color| (color, 1.0)));
                entry.boundary.paint_plain(&mut entry.pod, ctx, scene);
            }
        }
        // Paint order: a push paints leaving (below) then entering (on top); a pop
        // paints entering (revealed, below) then leaving (popped, on top). Each
        // page paints with a hero reporter installed so its tagged descendants
        // report their rects and the matched endpoint paints (or suppresses) the
        // morph. The overlay is painted by the hero on the page drawn LAST, so it
        // always lands above both page layers. A page's barrier, if it has one,
        // paints immediately before the page itself, at the navigator's own
        // origin: it never takes the page layer's offset or scale. The iOS
        // preset's scrim and edge shadow go between the two pages, painted by
        // the navigator itself so they stay outside both pages' retained
        // brackets.
        let (new_entering, new_leaving);
        if is_pop {
            paint_barrier(ctx, scene, enter_barrier);
            new_entering =
                self.paint_entering_heroes(ctx, scene, enter_layer, area, nav_origin, enter_dirs);
            paint_barrier(ctx, scene, leave_barrier);
            paint_ios_depth(ctx, scene, cover, leave_layer.dx);
            new_leaving = self.paint_leaving_heroes(
                ctx,
                scene,
                leave_layer,
                area,
                nav_origin,
                has_stashed,
                leave_dirs,
            );
        } else {
            paint_barrier(ctx, scene, leave_barrier);
            new_leaving = self.paint_leaving_heroes(
                ctx,
                scene,
                leave_layer,
                area,
                nav_origin,
                has_stashed,
                leave_dirs,
            );
            paint_barrier(ctx, scene, enter_barrier);
            paint_ios_depth(ctx, scene, cover, enter_layer.dx);
            new_entering =
                self.paint_entering_heroes(ctx, scene, enter_layer, area, nav_origin, enter_dirs);
        }
        scene.pop_clip();

        // Store this frame's captured rects for next frame's directives.
        if let Some(t) = self.transition.as_mut() {
            t.hero_entering = new_entering;
            t.hero_leaving = new_leaving;
        }

        // A held swipe advances nothing and requests no frame: its samples are
        // dated by the event pass's own clock (see `event`), not by a paint.
        if adv.animating {
            ctx.request_frame();
        }
        if adv.done {
            // Settle: mark for finalize and request one more frame so the next
            // rebuild tears down the retained page and resumes culling.
            if let Some(t) = self.transition.as_mut() {
                t.settled = true;
            }
            ctx.request_frame();
        }
    }

    /// The barriers of the two pages a transition paints, as `(entering,
    /// leaving)`, each paired with its presence: the factor its colour's alpha
    /// is scaled by at clamped progress `pc`.
    ///
    /// The entering page (the stack top) fades its barrier in with the push or
    /// replace that brings it on, and keeps it at full presence on a pop, where
    /// it is the revealed page and has been at rest all along. A stashed
    /// leaving page (pop, replace, interactive pop) fades its barrier out with
    /// the same progress; a push's leaving page stays in the stack, so its
    /// barrier stays at full presence while it is covered. Progress is the
    /// driver's eased value, so a reduce-motion collapse (a linear crossfade)
    /// fades the barrier exactly as it fades the page.
    fn transition_barriers(
        &self,
        pc: f64,
        is_pop: bool,
        has_stashed: bool,
    ) -> (PageBarrier, PageBarrier) {
        let entering = self
            .pages
            .last()
            .and_then(|page| page.barrier)
            .map(|color| (color, if is_pop { 1.0 } else { pc }));
        let leaving = if has_stashed {
            self.transition
                .as_ref()
                .and_then(|t| t.stashed.as_ref())
                .and_then(|page| page.barrier)
                .map(|color| (color, 1.0 - pc))
        } else {
            self.stack_leaving_index()
                .and_then(|index| self.pages[index].barrier)
                .map(|color| (color, 1.0))
        };
        (entering, leaving)
    }

    /// Compute this frame's per-page hero [`HeroDirective`]s from the rects the
    /// previous paint captured. A tag present on **both** pages is a matched
    /// shared element: the hero on the page painted last (on top — entering for
    /// a push, leaving for a pop) paints the morph at the interpolated absolute
    /// rect, clipped to the endpoints' corner radii interpolated with the same
    /// progress; its counterpart is suppressed. Returns `(entering, leaving)`
    /// directive maps.
    ///
    /// `alphas` are the `(entering, leaving)` layer alphas this frame. A page
    /// at alpha 0 paints into a discard sink, so when it would carry the
    /// morph it gets none and its counterpart paints normally instead.
    ///
    /// Under [`PageTransition::ReducedCrossfade`] (the reduce-motion collapse,
    /// or an explicit choice) no hero flies: each paints on its own page.
    fn hero_directives(
        &self,
        p: f64,
        is_pop: bool,
        nav_origin: Point,
        alphas: (f32, f32),
        preset: PageTransition,
    ) -> (
        HashMap<String, HeroDirective>,
        HashMap<String, HeroDirective>,
    ) {
        let mut enter_dirs = HashMap::new();
        let mut leave_dirs = HashMap::new();
        let Some(t) = self.transition.as_ref() else {
            return (enter_dirs, leave_dirs);
        };
        if preset == PageTransition::ReducedCrossfade {
            return (enter_dirs, leave_dirs);
        }
        for (tag, &(leaving_rect, leaving_radius)) in &t.hero_leaving {
            let Some(&(entering_rect, entering_radius)) = t.hero_entering.get(tag) else {
                continue;
            };
            let interp = lerp_rect(leaving_rect, entering_rect, p);
            // Cap each endpoint at its own rect first; the lerp of two capped
            // radii never exceeds half the shorter side of the lerped rect.
            let leaving_radius = super::hero::effective_radius(leaving_radius, leaving_rect);
            let entering_radius = super::hero::effective_radius(entering_radius, entering_rect);
            let radius = leaving_radius + (entering_radius - leaving_radius) * p;
            let dest =
                Rect::from_origin_size(nav_origin + interp.origin().to_vec2(), interp.size());
            let (painter, suppressed, painter_alpha) = if is_pop {
                (&mut leave_dirs, &mut enter_dirs, alphas.1)
            } else {
                (&mut enter_dirs, &mut leave_dirs, alphas.0)
            };
            if painter_alpha <= 0.0 {
                continue;
            }
            painter.insert(tag.clone(), HeroDirective::morph(dest, radius));
            suppressed.insert(tag.clone(), HeroDirective::Suppress);
        }
        (enter_dirs, leave_dirs)
    }

    /// Paint the entering page (always the stack top) with `layer`, a hero
    /// reporter installed, returning its captured page-local hero rects and
    /// radii.
    ///
    /// Also decides whether this page may paint through its retained-page
    /// boundary in [`paint_page_layer`]: a *programmatic* transition (never an
    /// interactive edge-swipe, whose progress is drag-held and whose stack
    /// is provisional) whose `directives` this frame are empty — a hero
    /// morph paints inside the page and must move every frame, so a page
    /// carrying one is never retained. `alpha > 0.0` and the step's scale are
    /// checked inside [`paint_page_layer`] itself (its `DiscardScene` branch
    /// stays first).
    fn paint_entering_heroes(
        &mut self,
        ctx: &mut PaintCtx,
        scene: &mut dyn PaintScene,
        layer: Layer,
        area: Size,
        nav_origin: Point,
        directives: HashMap<String, HeroDirective>,
    ) -> HashMap<String, (Rect, f64)> {
        let eligible = self.retained_eligible(&directives);
        if let Some(entry) = self.pages.last_mut() {
            let reference = nav_origin + Vec2::new(layer.dx, layer.dy);
            paint_page_heroes(
                &mut entry.pod,
                &mut entry.boundary,
                ctx,
                scene,
                layer,
                area,
                reference,
                directives,
                eligible,
            )
        } else {
            HashMap::new()
        }
    }

    /// Paint the leaving page — the retained page (pop/replace) or the page below
    /// the new top (push) — with `layer`, a hero reporter installed, returning
    /// its captured page-local hero rects and radii.
    ///
    /// See [`paint_entering_heroes`](Self::paint_entering_heroes) for the
    /// boundary eligibility rule this applies identically, including to the
    /// stashed pod a pop/replace retains.
    #[allow(clippy::too_many_arguments)]
    fn paint_leaving_heroes(
        &mut self,
        ctx: &mut PaintCtx,
        scene: &mut dyn PaintScene,
        layer: Layer,
        area: Size,
        nav_origin: Point,
        has_stashed: bool,
        directives: HashMap<String, HeroDirective>,
    ) -> HashMap<String, (Rect, f64)> {
        let reference = nav_origin + Vec2::new(layer.dx, layer.dy);
        let eligible = self.retained_eligible(&directives);
        if has_stashed {
            if let Some(t) = self.transition.as_mut()
                && let Some(stashed) = t.stashed.as_mut()
            {
                return paint_page_heroes(
                    &mut stashed.pod,
                    &mut stashed.boundary,
                    ctx,
                    scene,
                    layer,
                    area,
                    reference,
                    directives,
                    eligible,
                );
            }
            HashMap::new()
        } else if let Some(index) = self.stack_leaving_index() {
            let entry = &mut self.pages[index];
            paint_page_heroes(
                &mut entry.pod,
                &mut entry.boundary,
                ctx,
                scene,
                layer,
                area,
                reference,
                directives,
                eligible,
            )
        } else {
            HashMap::new()
        }
    }

    /// The shared boundary eligibility test both
    /// [`paint_entering_heroes`](Self::paint_entering_heroes) and
    /// [`paint_leaving_heroes`](Self::paint_leaving_heroes) apply to their
    /// own page this frame: the in-flight transition is programmatic (not an
    /// interactive edge-swipe) and this frame's hero `directives` for the
    /// page are empty.
    fn retained_eligible(&self, directives: &HashMap<String, HeroDirective>) -> bool {
        let programmatic = self.transition.as_ref().is_some_and(|t| !t.interactive);
        programmatic && directives.is_empty()
    }
}

/// A page's barrier colour paired with its presence this frame (the factor its
/// alpha is scaled by), or `None` for a page without a barrier.
type PageBarrier = Option<(Color, f64)>;

/// Paint a page's route-owned barrier: `color` over the whole navigator area
/// (`ctx.origin()`, `ctx.size()`), its alpha scaled by `presence`. Never offset
/// or scaled by the page's transition layer; a presence of `0` paints nothing.
fn paint_barrier(ctx: &PaintCtx, scene: &mut dyn PaintScene, barrier: PageBarrier) {
    let Some((color, presence)) = barrier else {
        return;
    };
    let presence = presence.clamp(0.0, 1.0) as f32;
    if presence <= 0.0 {
        return;
    }
    let c = color.components;
    let faded = Color::new([c[0], c[1], c[2], c[3] * presence]);
    scene.fill_rect(ctx.origin(), ctx.size(), faded);
}

/// Paint the iOS preset's depth between the two pages of a transition: a black
/// scrim over the whole navigator area, then the shadow the top page (offset by
/// `top_dx`) casts just outside its leading edge. Both are linear in `cover`
/// ([`ios_cover`]); a `cover` of `0` paints nothing, which is also what the
/// caller passes when the top page is not opaque. The caller's clip keeps the
/// shadow inside the navigator.
fn paint_ios_depth(ctx: &PaintCtx, scene: &mut dyn PaintScene, cover: f64, top_dx: f64) {
    if cover <= 0.0 {
        return;
    }
    let cover = cover as f32;
    let black = |alpha: f32| Color::new([0.0, 0.0, 0.0, alpha]);
    let (origin, area) = (ctx.origin(), ctx.size());
    scene.fill_rect(origin, area, black(IOS_SCRIM_MAX_ALPHA * cover));

    let width = area.width * IOS_SHADOW_WIDTH_FRACTION;
    let edge = origin.x + top_dx;
    let gradient = Gradient::new_linear((edge, origin.y), (edge - width, origin.y))
        .with_stops([black(IOS_SHADOW_MAX_ALPHA * cover), black(0.0)]);
    scene.fill_rect_brush(
        Point::new(edge - width, origin.y),
        Size::new(width, area.height),
        &Brush::Gradient(gradient),
    );
}

/// Paint one transition page with a hero reporter installed over its subtree,
/// returning the page-local rects (with radii) its tagged descendants
/// captured. `reference` is the page's absolute top-left this frame (nav
/// origin + the layer's animated offset), subtracted from each reported rect so captures are stable
/// across the slide. `eligible` is whether the page may paint through its
/// retained-page boundary this frame — see
/// [`paint_entering_heroes`](NavigatorWidget::paint_entering_heroes).
#[allow(clippy::too_many_arguments)]
fn paint_page_heroes(
    pod: &mut ChildPod,
    boundary: &mut RetainedBoundary,
    ctx: &mut PaintCtx,
    scene: &mut dyn PaintScene,
    layer: Layer,
    area: Size,
    reference: Point,
    directives: HashMap<String, HeroDirective>,
    eligible: bool,
) -> HashMap<String, (Rect, f64)> {
    let registry = RefCell::new(HeroFrames::new(reference, directives));
    ctx.with_hero_registry(&registry, |page_ctx| {
        paint_page_layer(pod, boundary, page_ctx, scene, layer, area, eligible);
    });
    registry.into_inner().into_captured_with_radii()
}

/// Build the affine that scales uniformly by `scale` about the absolute point
/// `pivot` — the standard translate/scale/translate-back "scale about a point"
/// construction (mirrors `motion::switcher`'s `scale_about`).
fn scale_about(pivot: Point, scale: f64) -> Affine {
    Affine::translate((pivot.x, pivot.y))
        * Affine::scale(scale)
        * Affine::translate((-pivot.x, -pivot.y))
}

/// Paint one transition page: offset its pod origin by the layer's `dx`/`dy` (so
/// paint and hit-testing move together), then paint it one of three ways.
///
/// - **Alpha zero:** the split-crossfade presets (M3SharedAxisX, M3FadeThrough,
///   Glyph) leave at most one page visible at any instant — the other is
///   `alpha == 0`, and at the exact split instant both are. Rather than
///   rasterize an alpha-0 page under a zero-opacity layer, it paints into a
///   [`DiscardScene`] sink. The paint pass still has to run for its side
///   effects (hero rects reported through `PaintCtx::with_hero_registry`,
///   animating descendants advancing), so this is a redirect of the *scene*,
///   not a skip of the pass. Checked first, unconditionally.
/// - **Through the boundary:** an `eligible` page whose step is alpha and/or
///   translation only (slide, fade) paints through its [`RetainedBoundary`] at
///   the slid origin and the layer's alpha: the retained page when the body is
///   unchanged and still resident, otherwise a recording bracket — but only
///   while the page lies wholly inside the navigator's area, since a renderer
///   never retains a body clipped on the way in — otherwise directly under a
///   `push_layer`. A transition's first frame runs at progress 0, where the
///   leaving page still sits at rest, so that frame records it and every later
///   frame can composite it.
/// - **Inline:** a step with a scale component (M3 fade-through's `0.92 → 1.0`
///   incoming scale-up, [`Layer::scale`](super::transition::Layer::scale)) or
///   an ineligible page brackets its paint with a `push_transform` scale (about
///   the page's paint-area centre) and a `push_layer` opacity when either
///   differs from the identity — strict LIFO (transform outer, opacity inner).
///   A page is only ever served at the scale it was recorded at, so a scaled
///   frame is never routed through the boundary. Mirrors `motion::switcher`'s
///   `paint_staged_child`.
fn paint_page_layer(
    pod: &mut ChildPod,
    boundary: &mut RetainedBoundary,
    ctx: &mut PaintCtx,
    scene: &mut dyn PaintScene,
    layer: Layer,
    area: Size,
    eligible: bool,
) {
    pod.set_origin(Point::new(layer.dx, layer.dy));
    let alpha = layer.alpha.clamp(0.0, 1.0);

    if alpha <= 0.0 {
        boundary.paint_plain(pod, ctx, &mut DiscardScene);
        return;
    }

    let has_scale = (layer.scale - 1.0).abs() > f64::EPSILON;

    if eligible && !has_scale {
        let nav_origin = ctx.origin();
        let page_origin = nav_origin + Vec2::new(layer.dx, layer.dy);
        let may_record = within(page_origin, area, nav_origin, area);
        boundary.paint(pod, ctx, scene, page_origin, area, alpha, may_record);
        return;
    }

    let has_alpha = alpha < 1.0;

    if has_scale {
        let origin = ctx.origin();
        let pivot = Point::new(origin.x + area.width / 2.0, origin.y + area.height / 2.0);
        scene.push_transform(scale_about(pivot, layer.scale));
    }
    if has_alpha {
        scene.push_layer(ctx.origin(), area, alpha);
    }
    boundary.paint_plain(pod, ctx, scene);
    if has_alpha {
        scene.pop_layer();
    }
    if has_scale {
        scene.pop_transform();
    }
}

impl<State: 'static> View<State> for NavigatorView<State> {
    type Element = NavigatorWidget<State>;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> NavigatorWidget<State> {
        // Publish liveness FIRST: the root page builder below can wire a nested
        // navigator (an app's inner navigator inside a root `overlay_host`'s
        // page), and the facade's back arbitration must already see this
        // navigator as mounted when that happens — the widget itself does not
        // exist until the end of this function.
        self.controller.mount();
        // Capture the hosting page's reach BEFORE installing our own root
        // page's — `PageReach::capture` here names the page *this navigator*
        // lives on (`None` at the top level), which is what gates whether this
        // navigator may claim a back press at all (R23).
        let host_reach = PageReach::capture();
        let host_cell = host_reach.as_ref().map(|r| Rc::clone(r.page_cell()));
        // Bind it on the controller too: that is where the R23 gate is applied,
        // live, by `NavigatorController::back_interest`.
        self.controller.bind_host_reach(host_cell.clone());
        // The root page is the only page, hence the routed one: its reach is
        // this navigator's own.
        let root_reach = Rc::new(Cell::new(host_reachable(host_cell.as_ref())));
        let root_revealing = Rc::new(Cell::new(false));
        let root_scope = PageReach::revealed_by(
            Rc::clone(&root_reach),
            Rc::clone(&root_revealing),
            host_reach.clone(),
        );
        let (view, pod) = with_page_reach(root_scope, || {
            let view = (self.initial)();
            let pod = crate::authoring::build_child(&view, ctx);
            (view, pod)
        });
        let mut widget = NavigatorWidget {
            pages: vec![PageEntry {
                builder: self.initial.clone(),
                view,
                pod,
                opaque: true,
                on_result: None,
                transition: self.default_transition,
                // The root page always pops on back (never an overlay policy).
                back: BackPolicy::Pop,
                dismiss_signal: None,
                visibility: None,
                on_visibility: self.root_visibility.clone(),
                reconciled_covered: false,
                route: self.root_route.clone(),
                // The root has no `PushOptions` to carry an override (mirrors
                // `root_visibility`/`root_route`'s shape) — it defers to the
                // navigator's own resolved default.
                pop_swipe: None,
                can_pop: None,
                reach: root_reach,
                revealing: root_revealing,
                boundary: RetainedBoundary::new(),
                // The root page is never a modal: no barrier.
                barrier: None,
                barrier_dismissible: false,
                // Unkeyed: a `SetPages` always replaces the root page.
                key: None,
                token: None,
            }],
            pending_results: Vec::new(),
            needs_ime_clear: false,
            default_transition: self.default_transition,
            transition: None,
            held_flight: None,
            pop_swipe_enabled: self.resolve_pop_swipe(),
            edge: EdgeSwipe::new(),
            depth: Rc::clone(&self.controller.depth),
            back_interest: Rc::clone(&self.controller.back_interest),
            top_can_pop: Rc::clone(&self.controller.top_can_pop),
            transition_state: Rc::clone(&self.controller.transition),
            mounted: Rc::clone(&self.controller.mounted),
            cull_covered_builds: self.cull_covered_builds,
            host_reach,
            route_stack: Rc::clone(&self.controller.route_stack),
            route_change: self.route_change.clone(),
            barrier_press: None,
            pending_barrier_dismiss: None,
        };
        // Apply any ops the app queued before the first frame.
        let ops = self.controller.drain();
        if !ops.is_empty() {
            widget.apply_ops(ops, OpsPass::FirstBuild, ctx);
        }
        // Publish the initial (post-any-queued-ops) depth + back-interest so
        // `can_pop`/`back_interest` are authoritative from the first frame, even
        // if no ops ran.
        widget.publish_state();
        widget
    }

    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut NavigatorWidget<State>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        // 0. Controller identity. `AnyView::rebuild` (crates/frust-core/src/view.rs)
        //    matches only the concrete view type (`NavigatorView<State>`), never
        //    controller identity — so a slot that gets rebuilt against a
        //    *different* `NavigatorController` reaches this `rebuild`, not
        //    `build`, unlike every other structural change. Left unhandled, the
        //    widget would keep draining ops from `self.controller` (the new one,
        //    correct) while publishing depth/back_interest/transition/mounted
        //    into the cells captured at `build` (the old one) — an ops/state
        //    split, and the old controller's mounted count would never return to
        //    0 (permanently "mounted", defeating the mounted-veto prune in
        //    `frust::back_glue`).
        //
        //    Re-bind rather than rebuild the element: swapping which controller
        //    drives a navigator is app-level misuse (idiomatic usage keeps one
        //    controller per `Component::State` for the view's whole life), but
        //    tearing down and rebuilding the retained page stack on top of that
        //    misuse would additionally blow away every page's widget state
        //    (`push_pop_preserves_page_widget_state`'s guarantee) for a
        //    consequence out of proportion to the mistake. Re-binding keeps the
        //    stack — and the app's data — intact; only the five published cells
        //    (`route_stack` joined the original four) move to point at the
        //    new controller.
        //
        //    Ordering: unmount the OLD controller through `element.mounted`
        //    (the cell still bound from the last build/rebind) BEFORE rebinding
        //    that field to the new controller's cell — otherwise the decrement
        //    would land on the wrong cell and the leak would just move rather
        //    than close. Mount the NEW controller only after every cell points
        //    at it, so a re-entrant read mid-rebind never sees a half-swapped
        //    widget.
        //
        //    An in-flight transition (`element.transition`, the widget's own
        //    retained animation state — never controller-owned) is left
        //    running untouched; only where its progress gets *published*
        //    moves. The new controller's `transition` cell starts at
        //    `TransitionState::default()` (inactive), so a chrome observer
        //    reading it through the very next frame after a mid-transition swap
        //    sees a one-frame-stale "at rest" snapshot — self-healing at the
        //    next paint (which republishes progress every frame a transition is
        //    active) or at `finalize_transition`, whichever comes first. Bounded
        //    and self-correcting, not a permanent split — the cost of swapping
        //    controllers mid-transition, which is already deep into misuse
        //    territory.
        if self.controller.id() != _prev.controller.id() {
            unmount_cell(&element.mounted);
            element.depth = Rc::clone(&self.controller.depth);
            element.back_interest = Rc::clone(&self.controller.back_interest);
            element.top_can_pop = Rc::clone(&self.controller.top_can_pop);
            element.transition_state = Rc::clone(&self.controller.transition);
            element.mounted = Rc::clone(&self.controller.mounted);
            element.route_stack = Rc::clone(&self.controller.route_stack);
            element.rebind_tokens();
            self.controller.mount();
        }
        // Keep the widget's default transition in sync with the view so an app can
        // change it live (per-op overrides always win over it).
        element.default_transition = self.default_transition;
        // Refresh the edge-swipe enable flag from the view too (live-configurable).
        element.pop_swipe_enabled = self.resolve_pop_swipe();
        // Refresh the route-change observer too — navigator-wide (unlike
        // per-page `on_visibility`), so live-configurable exactly like the two
        // fields above.
        element.route_change = self.route_change.clone();
        // Same for the covered-build cull switch (default `false`).
        element.cull_covered_builds = self.cull_covered_builds;
        // Re-capture the hosting page's reach: this rebuild runs inside
        // whichever page's `with_page_reach` scope currently owns this
        // navigator, which is authoritative even if the subtree moved between
        // pages (or between a page and the top level) since `build`. Before the
        // ops drain, because `apply_ops` stamps `self.reachable()` onto any page
        // it builds.
        element.host_reach = PageReach::capture();
        // Re-bind on the controller as well (`self.controller` is the CURRENT
        // one, so this is correct across a controller swap too) — the live R23
        // gate reads it there.
        self.controller.bind_host_reach(
            element
                .host_reach
                .as_ref()
                .map(|r| Rc::clone(r.page_cell())),
        );
        // Republish page reach IMMEDIATELY, not just from the end-of-rebuild
        // `publish_state`: this navigator's own reachability may have changed
        // this frame (an ancestor covered the page hosting it), and the pages'
        // cells must already say so before the reconcile loop below rebuilds a
        // navigator nested inside one of them — that nested navigator reads the
        // cell during its own rebuild, which happens strictly before this
        // rebuild's closing publish. Without this, reach propagated only one
        // nesting level per frame.
        element.publish_reach();
        // 1. Structural ops (view-driven): push/pop/replace the retained stack.
        let ops = self.controller.drain();
        if !ops.is_empty() {
            flags |= element.apply_ops(ops, OpsPass::Rebuild, ctx);
        }
        // 1a. A barrier tap the event pass completed: dismiss through the top
        //     page's `BackPolicy`. After the ops, so a queued op that already
        //     removed or covered the tapped page wins and the tap is dropped.
        flags |= element.apply_barrier_dismiss(ctx);
        // 1b. Finalize a transition that settled during the previous paint: tear
        //     down its retained (leaving) page and resume normal culling.
        if element
            .transition
            .as_ref()
            .map(|t| t.settled)
            .unwrap_or(false)
        {
            element.finalize_transition(ctx);
            // Finalizing MUTATES the page stack — a cancelled interactive pop
            // pushes its stashed page back on — so publish explicitly here
            // rather than leaning on the end-of-rebuild publish below to cover
            // it by accident. This is also what fires the restored page's
            // `on_visibility` before the reconcile loop reads it.
            element.publish_state();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // 2. Reconcile every retained page by re-running its builder against live
        //    state — the pod, and thus the page's own widget state, is preserved;
        //    only the view descriptor is rebuilt.
        //
        //    Covered pages are included by default. Under
        //    `cull_covered_builds(true)` a page is skipped once it has ALREADY
        //    been reconciled while covered, so the frame it becomes covered still
        //    gets one final reconcile (see that builder's doc). Steps 1 and 1b
        //    above both ran before this loop, so a page revealed this frame is no
        //    longer `Covered` and rebuilds in the same pass that revealed it.
        let cull = element.cull_covered_builds;
        for index in 0..element.pages.len() {
            let covered = element.pages[index].visibility == Some(PageVisibility::Covered);
            let skip = cull && covered && element.pages[index].reconciled_covered;
            element.pages[index].reconciled_covered = covered;
            if skip {
                continue;
            }
            // Install this page's reach cell for the whole builder + subtree
            // reconcile: a nested navigator anywhere under it (the app's page
            // builder is where `frust::navigator` auto-wires, and the nested
            // `NavigatorView::rebuild` runs inside `rebuild_child`) reads it and
            // gates its own back interest on it — R23, structurally.
            let page = &element.pages[index];
            let scope = element.page_scope(&page.reach, &page.revealing);
            flags |= with_page_reach(scope, || {
                let entry = &mut element.pages[index];
                let next_view = (entry.builder)();
                let child_flags =
                    crate::authoring::rebuild_child(&entry.view, &next_view, &mut entry.pod, ctx);
                entry.view = next_view;
                child_flags
            });
        }
        // Republish depth + back-interest at rebuild time — the rebuild-time
        // refresh contract the back handler relies on. A settled-transition
        // finalize (step 1b) above can change the stack, so publish once more
        // here after `apply_ops` already did.
        element.publish_state();
        flags
    }

    fn teardown(&self, element: &mut NavigatorWidget<State>, ctx: &mut BuildCtx<'_>) {
        // Tear down a transition's retained (leaving) page first, then the stack.
        element.finalize_transition(ctx);
        // Results this navigator still holds have no app state to run against
        // here, so hand them to the enclosing boundary to run after the diff:
        // queued pop results with their payloads first, then an empty result
        // for each remaining page, top to bottom (pages are stored bottom to top).
        let mut results = std::mem::take(&mut element.pending_results);
        for entry in element.pages.iter_mut().rev() {
            if let Some(callback) = entry.on_result.take() {
                results.push((callback, PopResult::empty()));
            }
        }
        if !results.is_empty() {
            ctx.defer_final::<State>(move |ectx| {
                let state = ectx.state_mut::<State>();
                for (callback, result) in results {
                    callback(state, result);
                }
            });
        }
        for entry in &mut element.pages {
            entry.token = None;
            crate::authoring::teardown_child(&entry.view, &mut entry.pod, ctx);
        }
        // This navigator has left the tree: drop the liveness `mount()` count
        // this widget holds. Decrement through `element.mounted` — the cell
        // `build`/the last controller-swap `rebuild` bound — rather than calling
        // `self.controller.unmount()`. `self.controller` is merely whichever
        // controller *this* view instance happens to carry; after a swap it is
        // already the NEW controller, which `rebuild`'s swap handling already
        // mounted for a widget still alive. Unmounting through `self.controller`
        // here would double-unmount the new one (permanently `mounted() ==
        // false` even while the app still holds it elsewhere) and leave the OLD
        // one's earlier `rebuild`-time unmount as the only correction it ever
        // got — the mount/unmount pair is only provably balanced when both ends
        // read the same cell, which `element.mounted` guarantees regardless of
        // how many times the controller was swapped underneath this widget.
        unmount_cell(&element.mounted);
    }
}

impl<State: 'static> Widget for NavigatorWidget<State> {
    /// Reports [`frust_core::InspectDetail::Clip`]: the navigator clips its content to its own box.
    fn inspect_detail(&self) -> Option<frust_core::InspectDetail> {
        Some(frust_core::InspectDetail::Clip)
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // While a transition runs, both involved pages must be laid out (culling
        // is deferred to settle — Flutter opaque-route parity).
        if self.transition.is_some() {
            return self.layout_transition(ctx, bc);
        }
        // Lay out only the visible range (topmost opaque page + any transparent
        // pages above it); covered pages keep their retained widgets but are not
        // laid out while covered (re-laid-out on the next frame once revealed).
        // Constraints pass through unchanged — a full-screen page returns
        // `bc.max()`; the navigator sizes to the largest visible page.
        let start = self.base_visible_index();
        let mut size = Size::ZERO;
        for entry in &mut self.pages[start..] {
            let child = entry.pod.layout_child(ctx, bc);
            entry.pod.set_origin(Point::ZERO);
            size = Size::new(size.width.max(child.width), size.height.max(child.height));
        }
        bc.constrain(size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        if self.transition.is_some() {
            // Animated page switch: paint both involved pages with per-frame
            // offsets/opacity and drive the transition off the frame clock.
            self.paint_transition(ctx, scene);
        } else {
            // Paint the visible range bottom-to-top: only the topmost opaque page
            // (and any transparent pages above it) — fully-covered pages are culled.
            // At rest a page paints with no bracket (a resting page is
            // recorded by the first frame of the transition that moves it,
            // which runs at progress 0), but still through its boundary, which
            // forgets a recorded page the moment the body changes.
            // A page with a barrier paints it first, at full presence, over
            // everything below.
            let start = self.base_visible_index();
            for entry in &mut self.pages[start..] {
                paint_barrier(ctx, scene, entry.barrier.map(|color| (color, 1.0)));
                entry.boundary.paint_plain(&mut entry.pod, ctx, scene);
            }
        }
        // Deterministic IME hide after a stack mutation: publish a cleared surface
        // so the platform keyboard drops immediately rather than waiting for the
        // lazy event-pass convergence. `RenderRoot::paint` only accepts this while
        // focus is (still) active — exactly the stale-focus window a switch opens.
        if self.needs_ime_clear {
            ctx.publish_ime_state(cleared_ime_state());
            self.needs_ime_clear = false;
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Flush pop-result callbacks queued during the rebuild — this is the
        // first point after a pop where the erased app state is in scope. Runs
        // for every event kind, including the `Housekeeping` broadcast the
        // rebuild dispatches for exactly this purpose, so a result never waits on
        // user input that may never arrive.
        if !self.pending_results.is_empty() {
            let pending = std::mem::take(&mut self.pending_results);
            let state = ctx.state_mut::<State>();
            for (callback, result) in pending {
                callback(state, result);
            }
        }
        // The one broadcast narrowed to `input_routed_pages`: a covered page still paints and
        // declares its shortcuts, but must not answer one, so the root falls through past it.
        if matches!(event, InputEvent::Shortcut(_)) {
            for i in self.input_routed_pages() {
                crate::authoring::route_event_single(&mut self.pages[i].pod, ctx, event);
            }
            return EventResult::Ignored;
        }
        if event.is_broadcast() {
            // A broadcast is not user input, so none of `event_at`'s machinery
            // applies: it must not drive an in-flight edge swipe, must not be
            // swallowed by the mid-transition input block, and must not be
            // narrowed to `input_routed_pages` — a nested navigator on a *covered*
            // page can have queued a result too, and it is entitled to the same
            // same-frame flush. Forward to every page, consume nothing.
            //
            // This is deliberately wider than R23's input/semantics reach and does
            // not weaken it: R23 governs what a *user* can activate, and a
            // housekeeping pass activates nothing — every widget below either has
            // deferred work of its own to run or ignores it outright.
            for entry in &mut self.pages {
                crate::authoring::route_event_single(&mut entry.pod, ctx, event);
            }
            return EventResult::Ignored;
        }
        // The rest of the event body (edge-swipe arm/steal/drive + the
        // mid-transition input block + top-page routing) runs against the
        // event pass's raw input clock ([`EventCtx::input_time`]), which dates
        // the edge-swipe velocity samples. Shells move that clock forward when
        // an event arrives, so a finger that rests and then lifts is timed at
        // the lift; a shell path that does not (mobile touch delivery with
        // pointer resampling switched off) reads the last paint's time, and
        // there a release after a rest can still read the earlier speed.
        // See [`event_at`](Self::event_at).
        //
        // Input-blocking contract (STRICT): while a non-interactive transition is
        // in flight, `event_at` suppresses ALL routing to pages — a mid-transition
        // `Down` reaches no page and records no `active`/focus path (the involved
        // pages' captures were already synthetically cancelled at transition start
        // via `cancel_top`). An interactive edge-swipe is the deliberate
        // exception: it drives a held transition and keeps receiving its own
        // pointer stream.
        let t_ms = ctx.input_time().as_secs_f64() * 1000.0;
        self.event_at(ctx, event, t_ms)
    }

    /// **R23 — semantics forwarding follows input routing, exactly.**
    ///
    /// A transparent container (like [`Stack`](crate::Stack)): the navigator
    /// contributes **no node of its own** and forwards
    /// [`ChildPod::semantics_child`] for exactly the pages
    /// [`input_routed_pages`](Self::input_routed_pages) says an input event
    /// could reach — today `{ pages.last() }`. Every other page's main tree is
    /// **omitted**: no node (a painted page contributes only the floats it
    /// keeps shown, below). Offering a screen-reader user a control they
    /// physically cannot activate is worse than not offering it, so the two
    /// reaches are derived from one function rather than kept in sync by hand.
    ///
    /// # This omits more than paint culling does
    ///
    /// A page under a *transparent* overlay is [`PageVisibility::Visible`] —
    /// still painted — yet it is omitted here, because R23 tracks **input
    /// routing**, not painting, and [`route_top`](Self::route_top) routes only
    /// to the top page. The divergence is deliberate: it is what makes a modal
    /// modal to assistive technology for free (the page beneath a dialog is
    /// already inert to a finger). The topmost transparent page — the dialog
    /// itself — *is* forwarded, since it is `pages.last()`.
    ///
    /// # Why omission and not an accesskit flag
    ///
    /// Not `hidden`: it would need a synthesized per-page wrapper node to carry
    /// the flag (churning node ids on every navigation for nodes that exist
    /// only to say "ignore me"), it would publish the **stale bounds** of a
    /// covered page that `layout` skipped, and whether every platform adapter
    /// honours the flag is unverified — omission needs no such trust. Not
    /// `clips_children`, which asserts `overflow: hidden` and would be simply
    /// false here. Not `modal`, which is the right flag but belongs on the
    /// dialog widget: the navigator does not know a page is a dialog and cannot
    /// infer it from [`BackPolicy`] (most shipped modals push through
    /// `push_transparent_for_result` and so take the default
    /// [`BackPolicy::Pop`]).
    ///
    /// # During a transition
    ///
    /// No special case: `pages.last()` is the *destination* page for a push,
    /// pop and replace alike, and its mid-flight bounds are the animated pod
    /// origins `paint` is using — consistent with the screen and
    /// self-correcting within one transition. Input is *fully* suppressed
    /// mid-transition ([`event_at`](Self::event_at)), so a screen reader
    /// activating a node during those ≤340ms hits exactly the same suppression
    /// a finger would.
    ///
    /// # Floats a covered page keeps
    ///
    /// A float kept above a transparent route takes input there, so it is
    /// read too: every page `paint` draws below the routed one is walked first,
    /// bottom to top, in [`SemanticsCtx::floats_only`], which publishes the
    /// floats that page keeps shown and drops all of its main-tree nodes.
    /// Mid-transition those pages are the ones the transition paints, the
    /// leaving page included; a float shown there is published, a withheld one
    /// is not.
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // The routed set is always the top of the settled stack — i.e. exactly
        // the pages `visibility_of` calls `Current`. Pinned here so a future
        // change to either derivation trips in debug rather than silently
        // widening the accessibility tree past the input reach.
        debug_assert!(
            self.input_routed_pages()
                .all(|i| self.visibility_of(i) == PageVisibility::Current),
            "R23: the input-routed page set must be exactly the Current page(s)"
        );
        let covered = self.painted_unrouted_pods();
        if !covered.is_empty() {
            ctx.floats_only(|ctx| covered.iter().for_each(|pod| pod.semantics_child(ctx)));
        }
        for i in self.input_routed_pages() {
            self.pages[i].pod.semantics_child(ctx);
        }
    }

    // Every RETAINED page, not just the ones input or semantics reach:
    // an inspector's job is to show what the tree holds, including a
    // covered page and the stashed or held pages of a running transition.
    crate::authoring::visit_children!(pages, transition, held_flight);

    /// The Current page only: a `Visible` page paints but takes no input, and a
    /// `Covered` one neither (R23), so Tab traversal never stops on either.
    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for i in self.input_routed_pages() {
            visitor(&self.pages[i].pod);
        }
    }
}

/// The cleared/inactive IME surface the navigator publishes after a page switch so
/// the platform keyboard hides deterministically (see [`NavigatorWidget::paint`]).
///
/// `active: false` is what makes this a **session release**, not a surface
/// refresh: `RenderRoot::paint`'s take path reads the inactive flag as "the
/// focus session is over" and clears `focus_active` *and* the stored surface
/// (storing `None`, never this value), so a popped page's focus cannot outlive
/// the widget that held it. The rest of the fields are the empty/no-selection
/// form and are never read by any shell for an inactive surface — both mobile
/// bridges serialise `None` to the byte-identical inactive JSON — but they stay
/// spelled out so the value is a valid, self-describing `ImeState` on its own.
fn cleared_ime_state() -> ImeState {
    ImeState {
        active: false,
        editing: EditingState {
            text: String::new(),
            selection_base: -1,
            selection_extent: -1,
            composing_base: -1,
            composing_extent: -1,
        },
        caret: None,
        hints: Default::default(),
        suppress_soft_keyboard: false,
        keyboard_type: KeyboardType::Text,
    }
}

#[cfg(test)]
#[path = "navigator_tests/mod.rs"]
mod tests;

#[cfg(test)]
mod shortcut_reach_tests {
    use crate::{NavigatorController, NavigatorView, navigator};
    use frust_core::{
        BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx,
        PaintCtx, PaintScene, RenderRoot, ShortcutId, View, Widget,
    };
    use kurbo::Size;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<&'static str>>>;

    /// A page that logs every broadcast it receives.
    struct Page(&'static str, Log);
    struct PageWidget(&'static str, Log);
    impl View<()> for Page {
        type Element = PageWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> PageWidget {
            PageWidget(self.0, Rc::clone(&self.1))
        }
        fn rebuild(&self, _: &Self, _: &mut PageWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for PageWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if event.is_broadcast() {
                self.1.borrow_mut().push(self.0);
            }
            EventResult::Ignored
        }
    }

    #[test]
    fn a_shortcut_reaches_only_the_top_page_while_housekeeping_reaches_all() {
        let log: Log = Rc::default();
        let controller: NavigatorController<()> = NavigatorController::new();
        let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
        let mut app = {
            let (ctrl, log) = (controller.clone(), Rc::clone(&log));
            move |_: &mut ()| {
                let log = Rc::clone(&log);
                navigator(&ctrl, move || Page("covered", Rc::clone(&log)))
            }
        };
        root.rebuild(&mut app, &mut ());
        let top_log = Rc::clone(&log);
        controller.push(move || Page("top", Rc::clone(&top_log)));
        root.rebuild(&mut app, &mut ());
        root.layout(Size::new(100.0, 100.0));

        log.borrow_mut().clear();
        root.event(&mut (), &InputEvent::Housekeeping);
        assert_eq!(*log.borrow(), vec!["covered", "top"]);

        log.borrow_mut().clear();
        root.event(&mut (), &InputEvent::Shortcut(ShortcutId::next()));
        assert_eq!(*log.borrow(), vec!["top"], "a covered page never answers");
    }
}

#[cfg(test)]
mod focus_traversal_tests {
    use crate::{NavigatorController, NavigatorView, navigator};
    use frust_core::{
        BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, Key, KeyEvent,
        LayoutCtx, Modifiers, NamedKey, PaintCtx, PaintScene, RenderRoot, View, Widget,
    };
    use kurbo::Size;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<&'static str>>>;

    /// A focusable page logging every key the focus path delivers to it, and every shortcut.
    struct Page(&'static str, Log);
    struct PageWidget(&'static str, Log);
    impl View<()> for Page {
        type Element = PageWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> PageWidget {
            PageWidget(self.0, Rc::clone(&self.1))
        }
        fn rebuild(&self, _: &Self, _: &mut PageWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for PageWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match event {
                InputEvent::Key(_) => self.1.borrow_mut().push(self.0),
                InputEvent::Shortcut(_) => self.1.borrow_mut().push("shortcut"),
                _ => {}
            }
            EventResult::Ignored
        }
        fn is_focusable(&self) -> bool {
            true
        }
    }

    fn key(key: Key) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key,
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    #[test]
    fn traversal_stops_only_on_the_current_page() {
        let log: Log = Rc::default();
        let controller: NavigatorController<()> = NavigatorController::new();
        let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
        let mut app = {
            let (ctrl, log) = (controller.clone(), Rc::clone(&log));
            move |_: &mut ()| {
                let log = Rc::clone(&log);
                navigator(&ctrl, move || Page("covered", Rc::clone(&log)))
            }
        };
        root.rebuild(&mut app, &mut ());
        let top_log = Rc::clone(&log);
        controller.push(move || Page("top", Rc::clone(&top_log)));
        root.rebuild(&mut app, &mut ());
        root.layout(Size::new(100.0, 100.0));

        // A covered stop would come first in walk order and cost a missed grant pass.
        log.borrow_mut().clear();
        assert!(root.event(&mut (), &key(Key::Named(NamedKey::Tab))).handled);
        assert!(root.is_focus_active());
        assert_eq!(
            *log.borrow(),
            vec!["shortcut"],
            "one grant pass, straight to the top"
        );
        log.borrow_mut().clear();
        root.event(&mut (), &key(Key::Character("x".into())));
        assert_eq!(*log.borrow(), vec!["top"]);
    }
}

#[cfg(test)]
mod inspect_clip_tests {
    use crate::test_support::leaf;
    use crate::{NavigatorController, navigator};
    use frust_core::{InspectDetail, RenderRoot};
    use kurbo::Size;

    #[test]
    fn navigator_reports_clip_detail() {
        let ctrl: NavigatorController<()> = NavigatorController::new();
        let mut root = RenderRoot::new();
        root.rebuild(
            &mut |_: &mut ()| navigator(&ctrl, || leaf(10.0, 10.0)),
            &mut (),
        );
        root.layout(Size::new(100.0, 100.0));
        assert_eq!(root.inspect()[0].detail, Some(InspectDetail::Clip));
    }
}
