//! [`NavigatorController`]: the cloneable app-state handle that *records*
//! navigation ops for a [`NavigatorWidget`]
//! to drain at its next rebuild, plus the published depth / back-interest /
//! transition / route-stack read seams the facade and app code observe it
//! through.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust_core::{AnyView, View};

use super::ambient::host_reachable;
use super::options::{
    BackPolicy, NavOp, NavigatorId, PageBuilder, PageSpec, PageToken, PopResult, PushOptions,
    ReplaceExtras, ReplaceOptions, ResultCallback, ResultSlot, stack_id,
};
use super::route_state::RouteStack;
use super::transition::{TransitionSpec, TransitionState};

// Named only by the doc comments moved here with this module's items, so their
// intra-doc links keep resolving to the same targets they did in `navigator`.
#[allow(unused_imports)]
use super::navigator::NavigatorWidget;
#[allow(unused_imports)]
use super::transition::PageTransition;
#[allow(unused_imports)]
use super::view::navigator;
#[allow(unused_imports)]
use frust_core::Widget;

/// The app-state handle to a [`navigator`]: a cloneable op queue an app keeps in
/// its `Component::State` and drives with [`push`](Self::push)/[`pop`](Self::pop)/
/// [`replace`](Self::replace). Every clone shares one queue (`Rc`), so the handle
/// the view carries and the handle event handlers call are the same.
///
/// Ops are *recorded*, not applied — the [`NavigatorWidget`] drains and applies
/// them at its next rebuild (see the [module docs](self)).
pub struct NavigatorController<State: 'static> {
    pub(super) ops: Rc<RefCell<Vec<NavOp<State>>>>,
    /// Whether the last op in [`ops`](Self::ops) is a
    /// [`pop_with_result`](Self::pop_with_result) no other op has followed.
    /// Cleared by every enqueue and every drain, so it can only be `true` while
    /// that pop is still the queue's tail: a further `pop_with_result` then
    /// targets the same top page and is a repeat.
    result_pop_is_tail: Rc<Cell<bool>>,
    /// The current page-stack **depth**, published by the attached
    /// [`NavigatorWidget`] on every `build`/`rebuild`/`apply_ops`. The widget
    /// owns the authoritative stack; this shared cell is
    /// the read seam [`depth`](Self::depth)/[`can_pop`](Self::can_pop) expose so
    /// the facade's back handler (and app code) can ask "would a pop do
    /// anything?" without reaching into the widget. `0` until a widget attaches.
    ///
    /// `frust-widgets` stays reactive-free: this is a plain `Rc<Cell<_>>`,
    /// not a signal — a shell/facade polls it at rebuild time (see the timing
    /// note in `frust-reactive::back`).
    pub(super) depth: Rc<Cell<usize>>,
    /// Whether a back press should be *claimed* by the navigator ahead-of-time
    /// (predictive-back parity) — published by the attached
    /// [`NavigatorWidget`] alongside [`depth`](Self::depth). `true` iff the stack
    /// is poppable (`depth > 1`) **or** the top page's [`BackPolicy`] is not
    /// [`Pop`](BackPolicy::Pop) (a dismissable/veto overlay claims back even at
    /// the root) — **and** the page hosting this navigator is itself
    /// input-reachable (the R23 gate; see
    /// [`NavigatorWidget::reachable`], always satisfied for a top-level
    /// navigator). This is the signal the facade's back handler computes
    /// `handles_back` from — it differs from [`can_pop`](Self::can_pop) exactly
    /// in the depth-1-with-overlay case, where a raw pop would do nothing but the
    /// overlay still owns the press. Same plain `Rc<Cell<_>>` (reactive-free)
    /// polled-at-rebuild contract as `depth`. The cell holds the stack's own
    /// answer only: the reach gate and the liveness gate
    /// ([`is_mounted`](Self::is_mounted)) are ANDed on at read time by
    /// [`back_interest()`](Self::back_interest), never baked in.
    pub(super) back_interest: Rc<Cell<bool>>,
    /// The top page's [`PushOptions::can_pop`] cell, published by the attached
    /// [`NavigatorWidget`] beside [`back_interest`](Self::back_interest);
    /// `None` when the top page has none or is not a [`Pop`](BackPolicy::Pop)
    /// page. Holds the cell itself, not its value, so
    /// [`back_interest()`](Self::back_interest) sees a flip made from an event
    /// handler before any rebuild republishes.
    pub(super) top_can_pop: Rc<RefCell<Option<Rc<Cell<bool>>>>>,
    /// The published snapshot of the navigator's single in-flight page
    /// transition, written by the attached [`NavigatorWidget`] at every
    /// transition edge *and* on every paint frame that advances the driver. The
    /// read seam is [`transition`](Self::transition), whose doc carries the
    /// timing contract.
    ///
    /// Same reactive-free idiom as [`depth`](Self::depth)/
    /// [`back_interest`](Self::back_interest) — a plain `Rc<Cell<_>>` of `Copy`
    /// data, never a signal. Unlike those two it is published from *paint* as
    /// well as build, which is what makes a frame-exact read possible.
    pub(super) transition: Rc<Cell<TransitionState>>,
    /// How many live [`NavigatorWidget`]s currently render this controller's
    /// stack — incremented by [`NavigatorView::build`] and (if a live widget's
    /// controller is swapped) by [`NavigatorView::rebuild`]; decremented by
    /// `teardown` and by that same swap handling for the controller being
    /// swapped *away from*. Read through [`is_mounted`](Self::is_mounted).
    ///
    /// A **liveness** seam, not a published-state one: the three cells above
    /// answer "what does the stack look like?", this one answers "is this
    /// navigator in the retained tree at all?". The facade's back arbitration
    /// needs the latter to tell a navigator that merely did not wire this pass
    /// from one whose screen was torn down (see `frust::back_glue`'s R44-back
    /// prune). A count, not a bool, so a reconcile that builds the replacement
    /// widget before tearing down the old one never reads as unmounted.
    ///
    /// **The widget never decrements this cell by looking `self.controller` up
    /// again** — [`NavigatorWidget`] holds its own clone (`mounted`, alongside
    /// `depth`/`back_interest`/`transition`), rebound only at `build` and at a
    /// controller-swap `rebuild`, and every decrement goes through that field.
    /// A `NavigatorView`'s `self.controller` is whatever the app currently
    /// hands it — after a swap that is already the *new* controller — so
    /// `teardown` reading it instead would double-unmount the new one and never
    /// correct the old one, exactly the structural gap this field closes (see
    /// [`NavigatorView::rebuild`]'s controller-swap comment).
    ///
    /// Same reactive-free `Rc<Cell<_>>` idiom as the rest of the controller.
    pub(super) mounted: Rc<Cell<usize>>,
    /// The [`PageEntry::reach`] cell of the page **hosting** this navigator,
    /// bound by the attached [`NavigatorWidget`] at `build`/`rebuild`; `None`
    /// for a top-level navigator (and until a widget attaches).
    ///
    /// The R23 back-reach gate [`back_interest`](Self::back_interest) reads
    /// *live*, rather than a value baked into the published cell: the page
    /// hosting a nested navigator can stop being input-routed on a pass in which
    /// that navigator does not rebuild at all (a page frozen by
    /// [`cull_covered_builds`](NavigatorView::cull_covered_builds), or one
    /// stashed out of the stack by a pop transition), and a baked-in value would
    /// go stale exactly there — the worst case for this gate.
    ///
    /// A `RefCell` slot around a plain `Rc<Cell<bool>>`, like `ops` — a
    /// *binding* that moves when the widget re-captures its host, wrapping the
    /// same reactive-free cell idiom as the published state.
    pub(super) host_reach: Rc<RefCell<Option<Rc<Cell<bool>>>>>,
    /// The published route-state snapshot — a fourth published slot
    /// beside `depth`/`back_interest`/`transition`, written by
    /// [`NavigatorWidget::publish_state`] after every committed stack
    /// mutation (see `route_state`'s module docs for the staleness contract
    /// and why an undecided interactive edge swipe publishes nothing here).
    ///
    /// `RefCell`, not `Cell`: the payload (`RouteStack`) is not `Copy` —
    /// precedented on this same type by [`ops`](Self::ops) and
    /// [`host_reach`](Self::host_reach).
    pub(super) route_stack: Rc<RefCell<RouteStack>>,
}

impl<State: 'static> Clone for NavigatorController<State> {
    fn clone(&self) -> Self {
        Self {
            ops: Rc::clone(&self.ops),
            result_pop_is_tail: Rc::clone(&self.result_pop_is_tail),
            depth: Rc::clone(&self.depth),
            back_interest: Rc::clone(&self.back_interest),
            top_can_pop: Rc::clone(&self.top_can_pop),
            transition: Rc::clone(&self.transition),
            mounted: Rc::clone(&self.mounted),
            host_reach: Rc::clone(&self.host_reach),
            route_stack: Rc::clone(&self.route_stack),
        }
    }
}

impl<State: 'static> Default for NavigatorController<State> {
    fn default() -> Self {
        Self::new()
    }
}

impl<State: 'static> NavigatorController<State> {
    /// A fresh controller with an empty op queue.
    pub fn new() -> Self {
        Self {
            ops: Rc::new(RefCell::new(Vec::new())),
            result_pop_is_tail: Rc::new(Cell::new(false)),
            depth: Rc::new(Cell::new(0)),
            back_interest: Rc::new(Cell::new(false)),
            top_can_pop: Rc::new(RefCell::new(None)),
            transition: Rc::new(Cell::new(TransitionState::default())),
            mounted: Rc::new(Cell::new(0)),
            host_reach: Rc::new(RefCell::new(None)),
            route_stack: Rc::new(RefCell::new(RouteStack::default())),
        }
    }

    /// Bind (or re-bind) the hosting page's reach cell — called by the attached
    /// [`NavigatorWidget`] from `build` and every `rebuild` with whatever
    /// [`PageReach::capture`](super::ambient::PageReach::capture) says at that
    /// point (its own cell), so the binding follows the navigator if its
    /// subtree ever moves between pages.
    ///
    /// Deliberately not public: reach is derived by the navigator hosting this
    /// one, never declared by an app.
    pub(super) fn bind_host_reach(&self, reach: Option<Rc<Cell<bool>>>) {
        *self.host_reach.borrow_mut() = reach;
    }

    /// Whether the page hosting this navigator is input-routed right now — the
    /// **R23 back-reach gate**, read live (see
    /// [`host_reach`](Self::host_reach)). `true` for a top-level navigator and
    /// before a widget attaches.
    fn host_reachable(&self) -> bool {
        host_reachable(self.host_reach.borrow().as_ref())
    }

    /// Whether a live [`NavigatorWidget`] currently renders this controller's
    /// stack — i.e. whether this navigator is in the retained tree *right now*.
    ///
    /// `false` before the first `build` and again after the widget's `teardown`
    /// (a screen with its own nested navigator, popped). Unlike
    /// [`depth`](Self::depth)/[`back_interest`](Self::back_interest) this is not
    /// an advisory snapshot of the stack: it is exact at every point after the
    /// widget's `build` began, because `build`/`teardown` write it directly.
    ///
    /// The facade's back arbitration is the intended consumer: a registered
    /// controller that is still mounted is still part of the tree, so it must
    /// keep its place in the arbitration list even on a pass in which it did not
    /// re-wire; one that is no longer mounted can be released.
    pub fn is_mounted(&self) -> bool {
        self.mounted.get() > 0
    }

    /// Record that a [`NavigatorWidget`] attached to this controller. Called at
    /// the very top of [`NavigatorView::build`], *before* the root page builder
    /// runs: that builder may itself wire a nested navigator, and the facade's
    /// back arbitration must already see this navigator as mounted by then.
    pub(super) fn mount(&self) {
        self.mounted.set(self.mounted.get() + 1);
    }

    // No `unmount` method here deliberately: unmounting always goes through
    // the widget-owned `mounted` cell (`unmount_cell`, below), never back
    // through a `NavigatorController` reference — see the `mounted` field
    // doc's structural-pairing note and `NavigatorView::rebuild`'s
    // controller-swap handling.

    /// This controller's [`NavigatorId`] — stable across clones, distinct per
    /// independently constructed controller. See [`NavigatorId`] for the
    /// liveness caveat.
    pub fn id(&self) -> NavigatorId {
        NavigatorId(Rc::as_ptr(&self.ops) as *const u8 as usize)
    }

    /// The current page-stack depth of the navigator this controller drives, as
    /// last published by that navigator's `build`/`rebuild`, or `0` if no
    /// navigator is attached yet.
    ///
    /// **Advisory**: this reflects the depth at the last rebuild, so a query
    /// racing a same-frame stack change sees the previous value (the
    /// rebuild-time refresh contract — see [`can_pop`](Self::can_pop) and
    /// `frust-reactive::back`'s timing note).
    ///
    /// The page an interactive edge swipe is dragging counts until the swipe
    /// is decided: a committed swipe moves this at its settle frame, a
    /// cancelled one never moves it (see `route_state`'s staleness contract).
    pub fn depth(&self) -> usize {
        self.depth.get()
    }

    /// Whether a [`pop`](Self::pop) would actually remove a page — `true` iff
    /// the navigator has more than one page ([`depth`](Self::depth)` > 1`).
    ///
    /// **Advisory**, for exactly the Android back contract: the
    /// facade's back handler reads this to decide whether a back press pops or
    /// bubbles to the platform, and publishes it as
    /// `frust-reactive::set_handles_back`. The authoritative guard stays the
    /// widget's own `len > 1` check in [`apply_ops`](NavigatorWidget) — a pop at
    /// the root remains a safe no-op even if this raced stale, so a
    /// mis-predicted root-level back never removes the last page. Like
    /// [`depth`](Self::depth) it counts the page an undecided edge swipe drags,
    /// and a pop applied in that window pops exactly that page.
    pub fn can_pop(&self) -> bool {
        self.depth.get() > 1
    }

    /// Whether the navigator claims the next back press ahead-of-time
    /// (predictive-back parity) — `true` iff the stack is poppable
    /// **or** the top page declares a non-[`Pop`](BackPolicy::Pop) policy (a
    /// dismissable/veto overlay) **or** the top page's
    /// [`PushOptions::can_pop`] cell reads `false` (read live, so a flip from
    /// an event handler counts before the next rebuild). The facade's back
    /// handler reads this
    /// (in preference to [`can_pop`](Self::can_pop)) to compute the shell's
    /// `handles_back`, so a dismissable overlay at the root still consumes back
    /// rather than exiting the app.
    ///
    /// # Nested navigators: reach follows input routing (R23)
    ///
    /// A navigator hosted on a page its own host navigator routes **no input**
    /// to (a covered page, or the page under a transparent overlay) reports
    /// `false` here regardless of its own stack: back arbitration reaches
    /// exactly as far as input does, so a press can never pop an off-screen
    /// stack while the visible page stays put. Unconditional `true` for the
    /// reach term at the top level, so a single-navigator app is unaffected.
    ///
    /// # Only a mounted navigator claims
    ///
    /// A navigator whose view is not in the retained tree — never built yet,
    /// or already torn down (a popped page hosting it, a switched-away section)
    /// — cannot apply the op a claimed press would enqueue, so it claims
    /// nothing: this is `false` whenever [`is_mounted`](Self::is_mounted) is.
    /// The gate is exact at teardown (no rebuild or re-wire needed), so the
    /// first press after a navigator leaves the tree already goes elsewhere.
    /// A handle created ahead of its view (e.g. a back handler made in
    /// `Component::init`) simply claims nothing until that view mounts.
    ///
    /// **Advisory**, published at the last rebuild like [`depth`](Self::depth) —
    /// a query racing a same-frame stack change sees the previous value; the
    /// navigator's own [`request_back`](Self::request_back) routing stays
    /// authoritative regardless (see `frust-reactive::back`'s timing note).
    /// While an edge swipe is undecided it answers for the stack before the
    /// swipe, the dragged page's `can_pop` cell included, so a press made
    /// while the finger holds the swipe is claimed instead of reaching the
    /// platform.
    pub fn back_interest(&self) -> bool {
        // The published cell answers for this navigator's own stack; the reach
        // gate is ANDed HERE (live) rather than baked into the cell, because the
        // hosting page can stop being input-routed on a pass in which this
        // navigator never rebuilds — see `host_reach`. The liveness gate is
        // live for the same reason: teardown writes `mounted` directly but
        // never republishes the cell, so a torn-down navigator's last published
        // answer would otherwise keep claiming presses. The top page's
        // `can_pop` cell is read here too, live, for the same no-rebuild reason.
        let pop_blocked = self
            .top_can_pop
            .borrow()
            .as_ref()
            .is_some_and(|cell| !cell.get());
        (self.back_interest.get() || pop_blocked) && self.host_reachable() && self.is_mounted()
    }

    /// The navigator's current [`TransitionState`] — the observation seam chrome
    /// *outside* the navigator subtree (an app bar, a tab bar, a progress
    /// indicator) drives its own motion from. [`TransitionState::default`] (an
    /// at-rest depth-0 snapshot) until a navigator attaches.
    ///
    /// Published on the **controller**, not the widget, deliberately: chrome that
    /// wants to match page motion is a *sibling* of the navigator, not a
    /// descendant, so it can never reach the widget — but it can hold a
    /// controller clone, exactly as it already does to `push`.
    ///
    /// # The timing contract
    ///
    /// The progress driver advances in exactly one place — `paint`, off
    /// `PaintCtx::frame_time` (the No-`Instant::now()` rule in
    /// `docs/REVIEW_FOCUS.md` forbids any other clock in `frust-widgets`).
    /// Therefore:
    ///
    /// - **A read during your own `Widget::paint`, from a widget painted *after*
    ///   the navigator, is exact for the current frame.** In a root
    ///   `Stack(vec![navigator_subtree, chrome])`, `StackWidget::paint` walks its
    ///   children in order, so `chrome` paints second and reads the value the
    ///   navigator wrote microseconds earlier **in the same frame**. This is the
    ///   frame-perfect path; it is the one to use for choreography.
    /// - **A read during `Component::build` (or any `View::build`/`rebuild`) is
    ///   always exactly one frame stale** for `progress`, because build precedes
    ///   paint. Fine for "is a transition running?"; wrong for choreography.
    /// - **The [`active`](TransitionState::active) edges are the exception.**
    ///   Both `start_transition` and `finalize_transition` publish from a
    ///   `BuildCtx` pass, so a build-time reader that builds *after* the navigator
    ///   sees `active` flip on the very frame it happens. Only intermediate
    ///   `progress` lags.
    ///
    /// The navigator already requests a frame for every frame a transition runs,
    /// so a paint-time observer needs no wake of its own.
    pub fn transition(&self) -> TransitionState {
        self.transition.get()
    }

    /// The navigator's currently published route-state snapshot — a
    /// clone, authoritative as of the last publish (see `route_state`'s
    /// module docs' staleness contract, in particular the interactive-swipe
    /// window).
    pub fn route_stack(&self) -> RouteStack {
        self.route_stack.borrow().clone()
    }

    /// The route stack's current generation — an O(1) change gate equivalent
    /// to `route_stack().generation()` but without cloning the whole
    /// snapshot.
    pub fn route_generation(&self) -> u64 {
        self.route_stack.borrow().generation()
    }

    /// Push an **opaque** page built by `builder` on top of the stack, using the
    /// navigator's default transition (instant unless the navigator sets one).
    ///
    /// Every `push*`/`replace*` builder may return any [`View`]; it is erased
    /// here.
    ///
    /// ```no_run
    /// use frust_widgets::{NavigatorController, text};
    /// let nav: NavigatorController<()> = NavigatorController::new();
    /// nav.push(|| text("details"));
    /// ```
    pub fn push<V: View<State>>(&self, builder: impl Fn() -> V + 'static) {
        self.push_impl(erase_page(builder), true, None, None);
    }

    /// Push an **opaque** page with an explicit [`TransitionSpec`], overriding the
    /// navigator's default for this push only. The spec is stored on the pushed
    /// page and *reversed* when it is later popped.
    pub fn push_with<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        transition: TransitionSpec,
    ) {
        self.push_impl(erase_page(builder), true, None, Some(transition));
    }

    /// Push a **transparent** page (e.g. a dialog/overlay) — the page below it
    /// stays visible and painted (see [module docs](self)'s paint culling).
    pub fn push_transparent<V: View<State>>(&self, builder: impl Fn() -> V + 'static) {
        self.push_impl(erase_page(builder), false, None, None);
    }

    /// Push an opaque page and register `on_result`, invoked with `&mut State`
    /// when *this* page is later popped (carrying the pop's [`PopResult`]).
    ///
    /// The callback is delivered at the start of the [`NavigatorWidget::event`]
    /// pass after the pop's rebuild — the first point after the pop where the
    /// erased app state is in scope (a rebuild carries only a `BuildCtx`).
    pub fn push_for_result<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        on_result: impl Fn(&mut State, PopResult) + 'static,
    ) {
        self.push_impl(erase_page(builder), true, Some(Rc::new(on_result)), None);
    }

    /// Push a **transparent** page (e.g. a dialog/bottom sheet) with an explicit
    /// [`TransitionSpec`] (e.g. [`PageTransition::M3FadeThrough`] for a dialog,
    /// [`PageTransition::SlideUp`] for a bottom sheet — a design system's own
    /// dialog/sheet helpers are the shipped callers),
    /// and register `on_result`, invoked with `&mut State` when *this* page is
    /// later popped (carrying the pop's [`PopResult`]) — the modal-with-a-result
    /// combination [`push_transparent`](Self::push_transparent) and
    /// [`push_for_result`](Self::push_for_result) each cover only half of.
    ///
    /// ```ignore
    /// // A confirm dialog that reports whether the user confirmed:
    /// controller.push_transparent_for_result(
    ///     || dialog_view(),
    ///     TransitionSpec::duration(PageTransition::M3FadeThrough),
    ///     |state: &mut State, result: PopResult| {
    ///         state.confirmed = result.take::<bool>().unwrap_or(false);
    ///     },
    /// );
    /// ```
    ///
    /// The callback is delivered the same way [`push_for_result`](Self::push_for_result)'s
    /// is: at the start of the [`NavigatorWidget::event`] pass after the pop's
    /// rebuild.
    pub fn push_transparent_for_result<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        transition: TransitionSpec,
        on_result: impl Fn(&mut State, PopResult) + 'static,
    ) {
        self.push_impl(
            erase_page(builder),
            false,
            Some(Rc::new(on_result)),
            Some(transition),
        );
    }

    /// Push a page with an explicit [`PushOptions`] — the full-control variant
    /// carrying a back-press [`BackPolicy`] (and, for a
    /// [`DismissAnimated`](BackPolicy::DismissAnimated) overlay, its dismiss
    /// signal) alongside opacity/transition/result. The dismissable-overlay
    /// helpers push through this; every other `push*` method
    /// pushes with [`BackPolicy::Pop`].
    pub fn push_with_options<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        options: PushOptions<State>,
    ) {
        self.enqueue(NavOp::Push {
            builder: erase_page(builder),
            opaque: options.opaque,
            on_result: options.on_result,
            transition: options.transition,
            back: options.back,
            dismiss_signal: options.dismiss_signal,
            on_visibility: options.on_visibility,
            route: options.route,
            pop_swipe: options.pop_swipe,
            can_pop: options.can_pop,
            barrier: options.barrier,
            barrier_dismissible: options.barrier_dismissible,
            key: options.key,
            token: options.token,
        });
    }

    /// Shared push-op construction every `push*` method above funnels through —
    /// the five public variants differ only in which of `opaque`/`on_result`/
    /// `transition` they fix vs. expose. All push with [`BackPolicy::Pop`], no
    /// dismiss signal, no visibility observer and no barrier; a page wanting any
    /// of those uses [`push_with_options`](Self::push_with_options).
    fn push_impl(
        &self,
        builder: PageBuilder<State>,
        opaque: bool,
        on_result: Option<ResultCallback<State>>,
        transition: Option<TransitionSpec>,
    ) {
        self.enqueue(NavOp::Push {
            builder,
            opaque,
            on_result,
            transition,
            back: BackPolicy::Pop,
            dismiss_signal: None,
            on_visibility: None,
            route: None,
            pop_swipe: None,
            can_pop: None,
            barrier: None,
            barrier_dismissible: false,
            key: None,
            token: None,
        });
    }

    /// Pop the top page with no result payload (a plain back-navigation). A pop
    /// of the last/root page is ignored (a navigator always keeps one page).
    /// Applied while an interactive edge swipe is undecided, the top is the
    /// dragged page: the pop completes the swipe and pops nothing else.
    pub fn pop(&self) {
        self.enqueue(NavOp::Pop {
            result: PopResult::empty(),
        });
    }

    /// Pop the top page, handing `result` to its pusher-registered
    /// [`push_for_result`](Self::push_for_result) callback.
    ///
    /// **Single-shot per page.** The call targets the page that is on top when
    /// it is made. A second `pop_with_result` requested before the first has
    /// been applied (a double click on a dialog button, say) targets that same
    /// page, so it is dropped and its `result` is discarded: the callback
    /// receives the first result exactly once and no second page is popped.
    ///
    /// Only an immediate repeat is recognised. Once any other op is queued
    /// between the two calls (a [`push`](Self::push), a [`pop`](Self::pop), a
    /// `replace`) the second call may target a different page and is queued as
    /// usual, and a pop requested after the first was applied pops the next
    /// page. [`pop`](Self::pop) itself is unchanged: calling it twice leaves two
    /// pages, so `pop_with_result` followed by `pop` (or the reverse) pops two
    /// pages, as it cannot be told apart from two intended pops.
    pub fn pop_with_result(&self, result: PopResult) {
        if self.result_pop_is_tail.get() {
            // Debug aid: a repeat for the same page; the payload is discarded.
            #[cfg(debug_assertions)]
            eprintln!(
                "frust: pop_with_result repeated for the same page before it was applied; ignored"
            );
            drop(result);
            return;
        }
        self.enqueue(NavOp::Pop { result });
        self.result_pop_is_tail.set(true);
    }

    /// Remove the page marked with `token` (see [`PushOptions::token`]) and no
    /// other, with no result payload. Recorded like every other op and applied
    /// in queue order at the next rebuild, against the stack as it is then:
    ///
    /// - the page is on top: exactly a [`pop`](Self::pop) (its transition
    ///   reversed, its result callback, visibility, route and focus handling);
    /// - the page is covered: only that page leaves, with no transition. The
    ///   pages above keep their state, focus and any running transition; its
    ///   result callback fires once, empty. If a push is animating it out at
    ///   that moment, it finishes leaving with that push;
    /// - no page carries the token (already popped, replaced, or never pushed),
    ///   or it marks the root page: nothing happens.
    ///
    /// The page an interactive edge swipe is dragging is still on the stack, so
    /// removing it completes the swipe.
    pub fn pop_page(&self, token: &PageToken) {
        self.pop_page_with_result(token, PopResult::empty());
    }

    /// [`pop_page`](Self::pop_page) that hands `result` to the removed page's
    /// result callback. When no page is removed, `result` is dropped.
    ///
    /// Unlike [`pop_with_result`](Self::pop_with_result) there is no repeat
    /// rule to need: a second request for a page already removed finds no page.
    pub fn pop_page_with_result(&self, token: &PageToken, result: PopResult) {
        self.enqueue(NavOp::PopPage {
            token: token.clone(),
            result,
        });
    }

    /// Whether the page marked with `token` is on this navigator's stack, as of
    /// the last op applied. A push still queued does not count until it lands,
    /// and a page counts until a pop or removal is applied; a page an
    /// interactive edge swipe is dragging counts until the swipe completes.
    pub fn has_page(&self, token: &PageToken) -> bool {
        token.is_held_by(stack_id(&self.depth))
    }

    /// Route a back press through the top page's [`BackPolicy`] (the
    /// entry the facade's back handler drives instead of a bare
    /// [`pop`](Self::pop)):
    ///
    /// - [`Pop`](BackPolicy::Pop) → a normal pop (transitions preserved; a safe
    ///   no-op at the root);
    /// - [`DismissAnimated`](BackPolicy::DismissAnimated) → fires the top page's
    ///   dismiss signal (stack unchanged; the overlay animates its own exit and
    ///   pops itself), see [`BackPolicy`]'s observation seam;
    /// - [`Veto`](BackPolicy::Veto) → the press is consumed but nothing happens.
    ///
    /// Recorded like every other op and applied at the next rebuild (never
    /// self-mutating mid-event). Whether this call *would* claim the press is
    /// [`back_interest`](Self::back_interest).
    ///
    /// Applied while an interactive edge swipe is undecided, the press targets
    /// the dragged page: a `Pop` completes the swipe (the page leaves, its
    /// result callback fires empty) and nothing beneath it is popped; a page
    /// whose `can_pop` cell reads `false` keeps it as above and the swipe
    /// settles by its own release.
    pub fn request_back(&self) {
        self.enqueue(NavOp::RequestBack);
    }

    /// Replace the top page in place with an opaque page built by `builder`,
    /// using the navigator's default transition.
    pub fn replace<V: View<State>>(&self, builder: impl Fn() -> V + 'static) {
        self.enqueue(NavOp::Replace {
            builder: erase_page(builder),
            opaque: true,
            transition: None,
            route: None,
            can_pop: None,
            dismiss_signal: None,
            key: None,
            extras: ReplaceExtras::default(),
        });
    }

    /// Replace the top page with an explicit [`TransitionSpec`], overriding the
    /// navigator's default for this replace only.
    pub fn replace_with<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        transition: TransitionSpec,
    ) {
        self.enqueue(NavOp::Replace {
            builder: erase_page(builder),
            opaque: true,
            transition: Some(transition),
            route: None,
            can_pop: None,
            dismiss_signal: None,
            key: None,
            extras: ReplaceExtras::default(),
        });
    }

    /// Replace the top page with an explicit [`ReplaceOptions`] — the
    /// full-control variant carrying a route identity alongside opacity
    /// and transition, and an optional [`ReplaceOptions::can_pop`] gate.
    /// [`Router::replace`](super::router::Router::replace) goes through this.
    pub fn replace_with_options<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        options: ReplaceOptions,
    ) {
        self.replace_with_options_carrying(builder, options, false);
    }

    /// [`replace_with_options`](Self::replace_with_options) that, with `carry`,
    /// moves the outgoing page's pending result callback to the replacement
    /// instead of dropping it. The page a `Router::replace_with` places in the
    /// outgoing page's stead (a shell page, the error page) takes it this way.
    pub(super) fn replace_with_options_carrying<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        options: ReplaceOptions,
        carry: bool,
    ) {
        self.enqueue(NavOp::Replace {
            builder: erase_page(builder),
            opaque: options.opaque,
            transition: options.transition,
            route: options.route,
            can_pop: options.can_pop,
            dismiss_signal: options.dismiss_signal,
            key: options.key,
            extras: ReplaceExtras {
                result: if carry {
                    ResultSlot::Carry
                } else {
                    ResultSlot::Drop
                },
                ..ReplaceExtras::default()
            },
        });
    }

    /// [`replace`](Self::replace) that moves the outgoing page's pending result
    /// callback to the replacement, as
    /// [`replace_with_options_carrying`](Self::replace_with_options_carrying).
    pub(super) fn replace_carrying<V: View<State>>(&self, builder: impl Fn() -> V + 'static) {
        self.enqueue(NavOp::Replace {
            builder: erase_page(builder),
            opaque: true,
            transition: None,
            route: None,
            can_pop: None,
            dismiss_signal: None,
            key: None,
            extras: ReplaceExtras {
                result: ResultSlot::Carry,
                ..ReplaceExtras::default()
            },
        });
    }

    /// Replace the top page with [`PushOptions`], so the replacement behaves as
    /// a page pushed with them: its back policy, dismiss signal, `can_pop` gate,
    /// barrier, edge-swipe override, visibility observer and transition. The
    /// outgoing page's pending result callback is carried over to the
    /// replacement unless `options` brings its own (then it is dropped).
    ///
    /// [`Router::replace_with`](super::router::Router::replace_with) goes through this.
    pub(super) fn replace_with_push_options<V: View<State>>(
        &self,
        builder: impl Fn() -> V + 'static,
        options: PushOptions<State>,
    ) {
        self.enqueue(NavOp::Replace {
            builder: erase_page(builder),
            opaque: options.opaque,
            transition: options.transition,
            route: options.route,
            can_pop: options.can_pop,
            dismiss_signal: options.dismiss_signal,
            key: options.key,
            extras: ReplaceExtras {
                back: options.back,
                result: match options.on_result {
                    Some(callback) => ResultSlot::Set(callback),
                    None => ResultSlot::Carry,
                },
                on_visibility: options.on_visibility,
                pop_swipe: options.pop_swipe,
                barrier: options.barrier,
                barrier_dismissible: options.barrier_dismissible,
                token: options.token,
            },
        });
    }

    /// Make the stack exactly `pages`, bottom to top, retaining every page whose
    /// [`PageKey`](super::options::PageKey) the list names. An empty `pages` is
    /// ignored: a navigator always keeps one page, and the queue stays as it was.
    ///
    /// Supersedes every op still queued that would only add a page and owes no
    /// callback: the list decides what the stack holds, so such a page would be
    /// built just to leave unpainted, and an earlier list would drop pages this one
    /// retains. A page pushed with a result callback still lands, so that its
    /// callback fires. A pop queued is resolved against the push it would pop: it is
    /// dropped with a dropped push or list, so it cannot reach the keyed page beneath;
    /// any other pop stays, so its result is still delivered.
    ///
    /// A [`pop_page`](Self::pop_page) naming a page a queued push will mark takes
    /// that push out of the reckoning, wherever it sits among the queued pushes, so
    /// a later pop is resolved against the push it would actually pop. With a kept
    /// push it stays, so the page lands, leaves, and its callback takes the result;
    /// with a dropped push it is dropped too, as it would find no page (and a
    /// dropped push owes no callback, so no result goes undelivered). A `pop_page`
    /// naming no queued push stays: it removes its page if that is still there.
    pub(super) fn set_pages(&self, pages: Vec<PageSpec<State>>) {
        if pages.is_empty() {
            return;
        }
        let stack = stack_id(&self.depth);
        // Through `drain`, so a dropped op's closures run with the queue unborrowed.
        let mut superseded = Vec::new();
        let mut kept = Vec::new();
        // What each queued op put on top that no later pop has taken off yet.
        let mut queued_tops: Vec<QueuedTop> = Vec::new();
        // Every token a queued push carried, in queue order.
        let mut claimed = Vec::new();
        for op in self.drain() {
            match op {
                NavOp::SetPages { .. } => {
                    queued_tops.push(QueuedTop {
                        dropped: true,
                        token: None,
                    });
                    superseded.push(op);
                }
                NavOp::Replace { .. } => superseded.push(op),
                NavOp::Push {
                    ref on_result,
                    ref token,
                    ..
                } => {
                    let dropped = on_result.is_none();
                    queued_tops.push(QueuedTop {
                        dropped,
                        token: claim_token(token.as_ref(), &mut claimed, stack),
                    });
                    if dropped {
                        superseded.push(op);
                    } else {
                        kept.push(op);
                    }
                }
                // Names its page, not the top: it takes off the queued push that
                // will carry its token, which need not be the latest one.
                NavOp::PopPage { ref token, .. } => {
                    let target = queued_tops
                        .iter()
                        .position(|top| top.token.as_ref() == Some(token));
                    match target.map(|index| queued_tops.remove(index)) {
                        Some(QueuedTop { dropped: true, .. }) => superseded.push(op),
                        _ => kept.push(op),
                    }
                }
                NavOp::Pop { .. } | NavOp::RequestBack => {
                    if queued_tops.pop().is_some_and(|top| top.dropped) {
                        superseded.push(op);
                    } else {
                        kept.push(op);
                    }
                }
            }
        }
        *self.ops.borrow_mut() = kept;
        drop(superseded);
        self.enqueue(NavOp::SetPages { pages });
    }

    /// Drop every op queued and not yet applied.
    pub(super) fn discard_queued(&self) {
        // Through `drain`, so an op's closures drop with the queue unborrowed.
        drop(self.drain());
    }

    /// Whether any op is queued and not yet applied.
    pub(super) fn has_queued(&self) -> bool {
        !self.ops.borrow().is_empty()
    }

    /// Record `op`, then raise [`frust_core::mark_pending_result_flush`] so the
    /// next tick's mobile frame gate `Run`s and reaches the rebuild that drains
    /// it — the same guarantee [`finalize_transition`](NavigatorWidget::finalize_transition)
    /// already gives a pop-result callback, reused here for a different reason:
    /// this flag is not just "a callback needs `&mut State`", it is the shell's
    /// one thread-affine "something is owed, run the next frame regardless of
    /// what else is dirty" side channel, and a queued op recorded from outside
    /// any input/signal path (a `spawn_local` continuation, e.g.) needs exactly
    /// that with no callback involved at all. Without it a page could mount and
    /// sit unpainted until whatever input happened to arrive next forced a
    /// frame — see the [module docs](self).
    ///
    /// Unconditional, on every op, deliberately, even though the shared flag's
    /// other reader (`RenderRoot::rebuild`'s pending-flush convergence loop)
    /// cannot tell "just force a run" apart from "a callback is genuinely
    /// owed": the frame that applies a queued op also pays one extra, empty
    /// build + view-diff pass it did not strictly need. That pass is
    /// bounded (never more than one here, since nothing re-raises the flag for
    /// a plain structural op) and lands only on the frame a nav op was actually
    /// queued, not on every frame — a cost this crate's authoring toolkit
    /// already treats as affordable (rebuilds are cheap by construction) and a
    /// small, known price next to the bug it replaces: a page mounted with zero
    /// frames painted for 15+ seconds.
    fn enqueue(&self, op: NavOp<State>) {
        self.result_pop_is_tail.set(false);
        self.ops.borrow_mut().push(op);
        frust_core::mark_pending_result_flush();
    }

    /// Take the queued ops (leaving the queue empty). Called by
    /// [`NavigatorView::rebuild`]/`build`.
    pub(super) fn drain(&self) -> Vec<NavOp<State>> {
        self.result_pop_is_tail.set(false);
        std::mem::take(&mut *self.ops.borrow_mut())
    }
}

/// A page a queued op put on top, as [`NavigatorController::set_pages`] tracks
/// it while resolving queued pops.
struct QueuedTop {
    /// Whether the list being set drops the op that put it there.
    dropped: bool,
    /// The token the page will carry when it lands (see [`claim_token`]).
    token: Option<PageToken>,
}

/// The token a queued push carrying `token` will mark when it lands: none when
/// it carries none, when an earlier queued push carried the same token, or when
/// the token is spent (it already marked a page, on this stack and still there,
/// since gone, or on another navigator); a refused token keeps naming its first
/// page. `claimed` collects every token seen, in queue order.
///
/// This mirrors the refusal `HeldToken::attach` makes when the push lands, so
/// a `pop_page` naming a refused token is kept as naming no queued push.
fn claim_token(
    token: Option<&PageToken>,
    claimed: &mut Vec<PageToken>,
    stack: usize,
) -> Option<PageToken> {
    let token = token?;
    if claimed.contains(token) {
        return None;
    }
    claimed.push(token.clone());
    (!token.is_spent() && !token.is_held_by(stack)).then(|| token.clone())
}

/// Erase a page builder at the API boundary: the public `push*`/`replace*`
/// family (and the navigator/router entry points) accept a closure returning
/// any [`View`] and store it as the erased [`PageBuilder`] the op queue holds.
pub(super) fn erase_page<State: 'static, V: View<State>>(
    builder: impl Fn() -> V + 'static,
) -> PageBuilder<State> {
    Rc::new(move || AnyView::new(builder()))
}
