//! The navigator's option and vocabulary types: the page/callback type
//! aliases, [`PageVisibility`], [`PopResult`], [`BackPolicy`], [`PushOptions`],
//! [`ReplaceOptions`], [`PageToken`], the queued [`NavOp`] with its
//! [`PageSpec`]/[`PageKey`], and [`NavigatorId`].
//!
//! [`navigator`](super::navigator) re-exports every public name here, so the
//! `nav::navigator::*` paths callers already use keep resolving.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use frust_core::AnyView;
use peniko::Color;

use super::path::Location;
use super::route_state::RouteStack;
use super::transition::TransitionSpec;

// Named only by the doc comments moved here with this module's items, so their
// intra-doc links keep resolving to the same targets they did in `navigator`.
#[allow(unused_imports)]
use super::controller::NavigatorController;
#[allow(unused_imports)]
use super::navigator::NavigatorWidget;
#[allow(unused_imports)]
use super::view::NavigatorView;

/// A page builder: a cheap closure that produces the page's view, re-run every
/// rebuild so a retained page's content still reconciles against live app state
/// (the pod, and thus the page's internal widget state, is preserved across the
/// rebuild — only the view descriptor is rebuilt).
pub type PageBuilder<State> = Rc<dyn Fn() -> AnyView<State>>;

/// A pusher-registered result callback: invoked with `&mut State` when the page it
/// was registered against is popped, carrying the [`PopResult`] the pop supplied.
pub type ResultCallback<State> = Rc<dyn Fn(&mut State, PopResult)>;

/// Where a retained page sits in the stack right now — the vocabulary
/// [`PushOptions::on_visibility`]/[`NavigatorView::on_root_visibility`] report.
///
/// Derived from exactly the state layout and paint already cull against (see
/// [`NavigatorWidget::visibility_of`]); there is deliberately no second notion of
/// "visible" anywhere in the navigator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageVisibility {
    /// Topmost: laid out, painted, and the ONLY page routed input.
    #[default]
    Current,
    /// Painted (a transparent page — a dialog/sheet/palette — sits above it) but
    /// routed no input.
    Visible,
    /// Fully covered by an opaque page: retained (its widget state survives), but
    /// neither laid out nor painted.
    Covered,
}

/// A page-visibility observer, registered per page via
/// [`PushOptions::on_visibility`] (or [`NavigatorView::on_root_visibility`] for
/// the root page). Fired by the navigator from a rebuild whenever the page's
/// [`PageVisibility`] changes — never twice with the same value.
pub type VisibilityCallback = Rc<dyn Fn(PageVisibility)>;

/// A route-change observer, registered navigator-wide via
/// [`NavigatorView::on_route_change`]. Fired from [`NavigatorWidget::publish_state`]
/// only when the published [`RouteStack`] actually changed — see
/// `route_state`'s module docs.
pub type RouteChangeCallback = Rc<dyn Fn(&RouteStack)>;

/// The value a [`pop`](NavigatorController::pop_with_result) hands back to the
/// pusher's [`ResultCallback`], type-erased so a page can return any `'static`
/// payload (mirroring Flutter's `Navigator.pop(result)` → `push(...).then(...)`).
///
/// Empty by default ([`PopResult::empty`]); recover a typed payload with
/// [`PopResult::take`].
pub struct PopResult(Option<Box<dyn Any>>);

impl PopResult {
    /// A result carrying no payload (a plain back-navigation).
    pub fn empty() -> Self {
        PopResult(None)
    }

    /// A result carrying `value`, recoverable by the pusher with
    /// [`PopResult::take`].
    pub fn of<T: Any>(value: T) -> Self {
        PopResult(Some(Box::new(value)))
    }

    /// Whether this result carries no payload.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Recover the payload as `T`, consuming the result. `None` if the result was
    /// empty or carries a different concrete type.
    pub fn take<T: Any>(self) -> Option<T> {
        self.0
            .and_then(|boxed| boxed.downcast::<T>().ok())
            .map(|boxed| *boxed)
    }
}

impl std::fmt::Debug for PopResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PopResult")
            .field("has_payload", &self.0.is_some())
            .finish()
    }
}

/// How a page participates in a back press routed through
/// [`NavigatorController::request_back`] (Android hardware/gesture back, via
/// the facade's back-press wiring). A page declares its policy when pushed via
/// [`PushOptions::back`]; every existing push defaults to [`Pop`](Self::Pop).
///
/// This is *internal* routing vocabulary — the user-facing overlay builder is
/// `dismissable(bool)`, which maps `true → DismissAnimated` and
/// `false → Veto` when the overlay pushes its transparent page.
///
/// # The DismissAnimated observation seam
///
/// A [`DismissAnimated`](Self::DismissAnimated) page does *not* pop on the back
/// press itself; instead the navigator increments the page's
/// [`dismiss_signal`](PushOptions::dismiss_signal) generation counter, which the
/// page's own widget subtree observes (comparing the shared `Rc<Cell<u64>>`
/// against a last-seen value on its next paint/event) and turns into its own
/// `begin_exit` staging — the overlay then pops *itself* on exit completion via
/// its existing on-close path. This keeps `frust-widgets` reactive-free (a plain
/// shared cell, mirroring [`NavigatorController::depth`]'s
/// `Rc<Cell<usize>>`) — no `frust-reactive` dependency crosses into this crate.
/// An overlay helper (`show_command_palette`/`show_dialog`/`show_bottom_sheet`)
/// wires the seam by creating one cell, handing a clone to the overlay widget it
/// builds *and* into [`PushOptions::dismiss_signal`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackPolicy {
    /// The default: a back press pops this page (the normal
    /// [`pop`](NavigatorController::pop) path, transitions preserved). A back
    /// press at the root (this being the only page) is a safe no-op.
    Pop,
    /// A dismissable overlay: a back press fires the page's
    /// [`dismiss_signal`](PushOptions::dismiss_signal) (see the seam above)
    /// rather than popping — the stack is unchanged immediately, and the overlay
    /// animates its own exit before popping itself.
    DismissAnimated,
    /// A non-dismissable overlay (a modal barrier): a back press is *consumed*
    /// (the page claims it, so it never bubbles to the platform) but does
    /// nothing — the stack is unchanged and no signal fires.
    Veto,
}

/// Options for [`NavigatorController::push_with_options`], carrying a pushed
/// page's opacity, back-press [`BackPolicy`], optional per-op transition
/// override, optional result callback, (for a
/// [`DismissAnimated`](BackPolicy::DismissAnimated) overlay) the shared
/// dismiss-signal cell the navigator bumps on a back request, and an optional
/// route-owned modal [`barrier`](Self::barrier).
///
/// Construct with [`opaque`](Self::opaque)/[`transparent`](Self::transparent),
/// then chain the builder setters. The existing `push*` methods are unchanged —
/// they push with [`BackPolicy::Pop`] and no dismiss signal.
pub struct PushOptions<State: 'static> {
    pub(super) opaque: bool,
    pub(super) back: BackPolicy,
    pub(super) transition: Option<TransitionSpec>,
    pub(super) on_result: Option<ResultCallback<State>>,
    pub(super) dismiss_signal: Option<Rc<Cell<u64>>>,
    pub(super) on_visibility: Option<VisibilityCallback>,
    pub(super) route: Option<Location>,
    pub(super) pop_swipe: Option<bool>,
    pub(super) can_pop: Option<Rc<Cell<bool>>>,
    pub(super) barrier: Option<Color>,
    pub(super) barrier_dismissible: bool,
    pub(super) key: Option<PageKey>,
    pub(super) token: Option<PageToken>,
}

impl<State: 'static> PushOptions<State> {
    /// Options for an **opaque** page (the page below is culled while covered).
    /// Defaults: [`BackPolicy::Pop`], navigator-default transition, no result
    /// callback, no dismiss signal, no barrier.
    pub fn opaque() -> Self {
        Self {
            opaque: true,
            back: BackPolicy::Pop,
            transition: None,
            on_result: None,
            dismiss_signal: None,
            on_visibility: None,
            route: None,
            pop_swipe: None,
            can_pop: None,
            barrier: None,
            barrier_dismissible: false,
            key: None,
            token: None,
        }
    }

    /// Options for a **transparent** page (e.g. a dialog/sheet/palette overlay —
    /// the page below stays visible). Same defaults as [`opaque`](Self::opaque)
    /// otherwise.
    pub fn transparent() -> Self {
        Self {
            opaque: false,
            ..Self::opaque()
        }
    }

    /// Set the page's back-press [`BackPolicy`] (default [`BackPolicy::Pop`]).
    pub fn back(mut self, policy: BackPolicy) -> Self {
        self.back = policy;
        self
    }

    /// Override the navigator's default transition for this push only.
    pub fn transition(mut self, spec: TransitionSpec) -> Self {
        self.transition = Some(spec);
        self
    }

    /// Register a result callback invoked with `&mut State` when this page is
    /// later popped (carrying the pop's [`PopResult`]) — the same delivery the
    /// [`push_for_result`](NavigatorController::push_for_result) path uses.
    pub fn on_result(mut self, callback: impl Fn(&mut State, PopResult) + 'static) -> Self {
        self.on_result = Some(Rc::new(callback));
        self
    }

    /// Supply the shared generation cell the navigator increments when a
    /// [`DismissAnimated`](BackPolicy::DismissAnimated) back press routes to this
    /// page (see [`BackPolicy`]'s observation seam), or a back press reaches a
    /// [`Pop`](BackPolicy::Pop) page whose [`can_pop`](Self::can_pop) cell
    /// reads `false`. Ignored otherwise.
    pub fn dismiss_signal(mut self, signal: Rc<Cell<u64>>) -> Self {
        self.dismiss_signal = Some(signal);
        self
    }

    /// Observe this page's [`PageVisibility`]: fired once at push (with
    /// [`Current`](PageVisibility::Current)) and on every subsequent change,
    /// **never twice with the same value**. This is the seam a screen
    /// pauses/resumes polling, a timer, or a camera session from.
    ///
    /// # Why it is a callback, not a published cell
    ///
    /// A covered page is neither painted nor (under
    /// [`NavigatorView::cull_covered_builds`]) rebuilt, so it has **no pass in
    /// which to poll** anything. The seam therefore has to push. It is shaped
    /// exactly like [`on_result`](Self::on_result)/
    /// [`dismiss_signal`](Self::dismiss_signal): a plain `Rc<dyn Fn>` slot, no
    /// signal — `frust-widgets` is reactive-free.
    ///
    /// # No `&mut State`
    ///
    /// The callback receives **no** `&mut State`, unlike
    /// [`on_result`](Self::on_result). It fires from a rebuild (a `BuildCtx`),
    /// which carries no erased app state, and it fires *synchronously* there:
    /// nothing is queued, so a covered page learns it is covered on the frame it
    /// happens. Capture what you need (a signal, an `Rc<Cell<_>>`, a controller
    /// handle) in the closure instead.
    ///
    /// (`on_result` does defer — it needs `&mut State` — but it is no longer
    /// waiting on user input to be delivered: the rebuild that queues it also
    /// dispatches the `InputEvent::Housekeeping` broadcast that flushes it, so
    /// both seams now land on the same frame. See the [module docs](self).)
    ///
    /// # "No cleanup on cover" is the contract, not a bug
    ///
    /// A covering push does **not** fire the page's `on_cleanup` and must never
    /// start to: the page stays mounted so its widget state survives the cover
    /// (the retained-page-state guarantee the whole navigator rests on — see the
    /// [module docs](self)' paint-culling section). This seam exists precisely so
    /// a page can release its *own* resources on
    /// [`Covered`](PageVisibility::Covered) and re-acquire them on
    /// [`Current`](PageVisibility::Current), without the navigator disposing
    /// anything.
    ///
    /// Calling back into the [`NavigatorController`] from here is safe: a
    /// `push`/`pop` only *records* an op, drained at the next rebuild.
    pub fn on_visibility(mut self, f: impl Fn(PageVisibility) + 'static) -> Self {
        self.on_visibility = Some(Rc::new(f));
        self
    }

    /// Stamp this page's route identity (`R-B1`): the [`Location`] it was
    /// pushed with, published on the navigator's [`RouteStack`] and never
    /// derived from depth. Omit for a page pushed as a bare builder (an
    /// overlay/dialog) — it then publishes a `None` entry, which
    /// [`RouteStack::current_route`] skips.
    pub fn route(mut self, location: Location) -> Self {
        self.route = Some(location);
        self
    }

    /// Override this page's edge-swipe eligibility, ranked above every other
    /// gesture-policy slot: page → navigator explicit
    /// ([`NavigatorView::pop_swipe`]) → platform
    /// ([`NavigatorView::platform_pop_swipe`]) → preset-derived default. Still
    /// subject to [`BackPolicy`]: a [`DismissAnimated`](BackPolicy::DismissAnimated)
    /// or [`Veto`](BackPolicy::Veto) page never arms the gesture regardless of
    /// this override (see [`NavigatorWidget::swipe_armable`]).
    pub fn pop_swipe(mut self, enabled: bool) -> Self {
        self.pop_swipe = Some(enabled);
        self
    }

    /// Decide, per press, whether this page may be popped by the user — the
    /// counterpart of Flutter's `PopScope(canPop: ..)`. The navigator reads
    /// `cell` live at every decision, so flipping it from an event handler
    /// takes effect on the very next press or swipe, with no rebuild.
    ///
    /// While `cell` reads `true` the page behaves exactly as a plain
    /// [`Pop`](BackPolicy::Pop) page. While it reads `false`:
    ///
    /// - a back press (or a tap on a dismissible [`barrier`](Self::barrier))
    ///   does not pop; it bumps this page's
    ///   [`dismiss_signal`](Self::dismiss_signal) once, if one was supplied,
    ///   which is how the page learns of the press;
    /// - the interactive edge swipe does not arm, and a swipe armed before the
    ///   flip is refused at its steal;
    /// - the navigator claims back
    ///   ([`back_interest`](NavigatorController::back_interest)) even at depth
    ///   1, so the press is not handed to the platform.
    ///
    /// Applies only to a [`BackPolicy::Pop`] page: ignored for
    /// [`DismissAnimated`](BackPolicy::DismissAnimated) and
    /// [`Veto`](BackPolicy::Veto), which never pop on back anyway.
    ///
    /// The gate covers Back and this navigator's own edge swipe. An enclosing
    /// navigator's edge swipe can still pop the page that hosts this
    /// navigator, as it can for an inner `Veto` or `DismissAnimated` page.
    ///
    /// An editor page that closes its open tool on Back, and pops (and can be
    /// swiped away) when no tool is open:
    ///
    /// ```ignore
    /// impl Editor {
    ///     // `can_pop` (an `Rc<Cell<bool>>`, starting `true`) and `back` (an
    ///     // `Rc<Cell<u64>>`) are created once in `Component::init`.
    ///     fn open(state: &mut AppState) {
    ///         state.nav.push_with_options(
    ///             Self::page,
    ///             PushOptions::opaque()
    ///                 .can_pop(Rc::clone(&state.can_pop))
    ///                 .dismiss_signal(Rc::clone(&state.back)),
    ///         );
    ///     }
    ///
    ///     // While a tool is open, Back closes it instead of leaving the
    ///     // editor: the page sees `back` change and calls `close_tool`.
    ///     fn open_tool(state: &mut AppState) {
    ///         state.tool = Some(Tool::Brush);
    ///         state.can_pop.set(false);
    ///     }
    ///
    ///     fn close_tool(state: &mut AppState) {
    ///         state.tool = None;
    ///         state.can_pop.set(true);
    ///     }
    /// }
    /// ```
    pub fn can_pop(mut self, cell: Rc<Cell<bool>>) -> Self {
        self.can_pop = Some(cell);
        self
    }

    /// Give this page a modal **barrier**: a fill of `color` over the whole
    /// navigator area, painted immediately under the page and over every page
    /// below it. Default: no barrier.
    ///
    /// The barrier belongs to the route, not to the page's content. It is
    /// never moved or scaled by the page's transition [`Layer`] — a
    /// [`SlideUp`](super::transition::PageTransition::SlideUp) sheet slides while its barrier
    /// fades in place — and only its alpha animates, following the route's own
    /// transition progress:
    ///
    /// - while this page is pushed, `color`'s alpha is scaled by the push's
    ///   clamped progress (its timing curve already applied);
    /// - while it is popped, the scale runs back down to `0`;
    /// - at rest (including while a transparent page sits above it) it paints
    ///   at `color`'s full alpha;
    /// - under `reduce_motion` the push collapses to the reduced crossfade,
    ///   and the barrier fades with it, exactly as the page's alpha does;
    /// - with [`TransitionSpec::NONE`] (the [`overlay_host`] default) there is
    ///   no route animation, so the barrier appears and disappears at once. A
    ///   page that stages its own enter/exit and wants a fading scrim keeps
    ///   painting that scrim itself.
    ///
    /// Pages without a barrier paint exactly as before. See
    /// [`barrier_dismissible`](Self::barrier_dismissible) for tapping it.
    ///
    /// [`Layer`]: super::transition::Layer
    /// [`overlay_host`]: super::view::overlay_host
    pub fn barrier(mut self, color: Color) -> Self {
        self.barrier = Some(color);
        self
    }

    /// Whether a tap on this page's [`barrier`](Self::barrier) dismisses the
    /// page (default `false`; ignored without a barrier).
    ///
    /// Input still reaches the page first. A primary press **and** its release
    /// that the page leaves unhandled ([`EventResult::Ignored`] on both) count
    /// as a barrier tap, provided the press landed on no content and the
    /// pointer stayed within the touch slop in between. Content is any widget
    /// that hit-tests itself: text, images, controls, a `Container` with a
    /// fill, border or glow, and any custom widget by default. A press on
    /// content, such as a dialog's card or its text, never dismisses, even
    /// though that content handles nothing. Pure layout wrappers (`Padding`,
    /// `SafeArea`, `Align`/`Center`, `SizedBox`, `Row`/`Column`/`Flex`,
    /// `Stack`, gesture detectors) are transparent at any size, so a press
    /// beside a wrapped sheet or dialog dismisses. A painted box that fills
    /// the whole navigator counts as the barrier. A custom wrapper opts out
    /// of hit-testing by returning `false` from
    /// [`Widget::hit_test_self`](frust_core::Widget::hit_test_self).
    /// The navigator then routes the tap through this page's
    /// [`BackPolicy`] at the next rebuild, exactly as a back press:
    /// [`Pop`](BackPolicy::Pop) pops it with its transition reversed,
    /// [`DismissAnimated`](BackPolicy::DismissAnimated) bumps its
    /// [`dismiss_signal`](Self::dismiss_signal), and [`Veto`](BackPolicy::Veto)
    /// does nothing.
    ///
    /// Consequences of input-first routing:
    ///
    /// - a page that fills the area and handles every pointer event leaves no
    ///   part of its barrier tappable;
    /// - a press the page handles never dismisses;
    /// - every page input is suppressed while a transition is in flight, so a
    ///   tap during the page's own enter or exit is ignored;
    /// - with [`Pop`](BackPolicy::Pop), the page leaves the stack as soon as
    ///   its dismissal starts, so a second system back during its exit pops
    ///   the page below and snaps the first exit to its end. This follows the
    ///   navigator's rule that a new operation supersedes a running transition
    ///   (see [`crate::nav::navigator`]).
    ///
    /// A non-dismissible barrier never dismisses and blocks nothing beyond
    /// what the page already receives.
    ///
    /// [`EventResult::Ignored`]: frust_core::EventResult::Ignored
    pub fn barrier_dismissible(mut self, dismissible: bool) -> Self {
        self.barrier_dismissible = dismissible;
        self
    }

    /// Key this page so a later [`NavOp::SetPages`] can retain it.
    pub(super) fn key(mut self, key: PageKey) -> Self {
        self.key = Some(key);
        self
    }

    /// Mark the pushed page with `token`, so the pusher can later remove
    /// exactly this page with [`NavigatorController::pop_page`] (or
    /// [`pop_page_with_result`](NavigatorController::pop_page_with_result)),
    /// whatever has been pushed above it since, and ask whether it is still
    /// open with [`NavigatorController::has_page`].
    ///
    /// A token marks **one** page, once. A token that has already marked a
    /// page (still open or long gone) is refused: that push still lands, but
    /// carries no token, so the token keeps naming the page it marked first.
    /// The page loses its token when it is popped, replaced, or dropped by a
    /// router `go`; the token never moves to another page.
    pub fn token(mut self, token: PageToken) -> Self {
        self.token = Some(token);
        self
    }
}

/// Identifies one pushed page, so the code that pushed it can later remove
/// that page and no other: a sheet that dismisses itself after an exit
/// animation, say, by when another page may have been pushed above it.
///
/// Create one with [`PageToken::new`], attach it with [`PushOptions::token`],
/// then remove the page with [`NavigatorController::pop_page`]. Clones name
/// the same page; two tokens from separate `new` calls never do. Equality is
/// identity.
///
/// ```no_run
/// use frust_widgets::{NavigatorController, PageToken, PushOptions, text};
/// let nav: NavigatorController<()> = NavigatorController::new();
/// let sheet = PageToken::new();
/// nav.push_with_options(|| text("sheet"), PushOptions::transparent().token(sheet.clone()));
/// // Later, even after another page was pushed above it:
/// nav.pop_page(&sheet);
/// ```
#[derive(Clone)]
pub struct PageToken(Rc<TokenSlot>);

/// The shared state behind a [`PageToken`] and its clones.
struct TokenSlot {
    /// The stack the marked page is on right now (see [`stack_id`]); `None`
    /// before the page lands and after it leaves.
    holder: Cell<Option<usize>>,
    /// Whether the token has marked a page; a marked token is never reused.
    spent: Cell<bool>,
}

impl PageToken {
    /// A fresh token that marks no page yet.
    pub fn new() -> Self {
        Self(Rc::new(TokenSlot {
            holder: Cell::new(None),
            spent: Cell::new(false),
        }))
    }

    /// Whether the page this token marks is on the stack identified by `stack`.
    pub(super) fn is_held_by(&self, stack: usize) -> bool {
        self.0.holder.get() == Some(stack)
    }

    /// Whether the token has already marked a page (one since gone, or one on
    /// another navigator); such a token marks no further page.
    pub(super) fn is_spent(&self) -> bool {
        self.0.spent.get()
    }
}

impl Default for PageToken {
    /// The same as [`PageToken::new`]: a fresh token.
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for PageToken {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PageToken {}

impl std::fmt::Debug for PageToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageToken")
            .field("id", &Rc::as_ptr(&self.0))
            .field("on_stack", &self.0.holder.get().is_some())
            .finish()
    }
}

/// The identity of the stack a navigator publishes to: the address of its
/// controller's shared depth cell, which every page-holding widget keeps alive.
pub(super) fn stack_id(depth: &Rc<Cell<usize>>) -> usize {
    Rc::as_ptr(depth) as usize
}

/// A [`PageToken`] as held by the page it marks. Dropping it (the page leaves
/// the stack, or the entry is dropped) clears the token's holder.
pub(super) struct HeldToken(PageToken);

impl HeldToken {
    /// Mark a page on `stack` with `token`, or `None` when the token has
    /// already marked a page.
    pub(super) fn attach(token: PageToken, stack: usize) -> Option<Self> {
        if token.0.spent.replace(true) {
            #[cfg(debug_assertions)]
            eprintln!("frust: PageToken already marked a page; this push carries no token");
            return None;
        }
        token.0.holder.set(Some(stack));
        Some(Self(token))
    }

    /// Whether this is `token`.
    pub(super) fn is(&self, token: &PageToken) -> bool {
        self.0 == *token
    }

    /// Move the marked page to `stack` (the navigator was rebound to another
    /// controller).
    pub(super) fn rebind(&self, stack: usize) {
        self.0.0.holder.set(Some(stack));
    }
}

impl Drop for HeldToken {
    fn drop(&mut self) {
        self.0.0.holder.set(None);
    }
}

/// Options for [`NavigatorController::replace_with_options`] — opacity, an
/// optional per-op transition override, and the route identity attached
/// to the replacement page. A smaller sibling of [`PushOptions`]: a replaced
/// page has no pusher-side use for a result callback, a `BackPolicy`, a
/// dismiss signal, or a visibility observer, since it does not sit *under*
/// anything it could be dismissed back to. The one back-press seam it keeps is
/// [`can_pop`](Self::can_pop), for a page that replaces the root and must keep
/// the system Back from leaving the app.
pub struct ReplaceOptions {
    pub(super) opaque: bool,
    pub(super) transition: Option<TransitionSpec>,
    pub(super) route: Option<Location>,
    pub(super) can_pop: Option<Rc<Cell<bool>>>,
    pub(super) dismiss_signal: Option<Rc<Cell<u64>>>,
    pub(super) key: Option<PageKey>,
}

impl ReplaceOptions {
    /// Options for an **opaque** replacement page (the shipped
    /// [`NavigatorController::replace`] default).
    pub fn opaque() -> Self {
        Self {
            opaque: true,
            transition: None,
            route: None,
            can_pop: None,
            dismiss_signal: None,
            key: None,
        }
    }

    /// Options for a **transparent** replacement page.
    pub fn transparent() -> Self {
        Self {
            opaque: false,
            ..Self::opaque()
        }
    }

    /// Override the navigator's default transition for this replace only.
    pub fn transition(mut self, spec: TransitionSpec) -> Self {
        self.transition = Some(spec);
        self
    }

    /// Stamp the replacement page's route identity — see
    /// [`PushOptions::route`].
    pub fn route(mut self, location: Location) -> Self {
        self.route = Some(location);
        self
    }

    /// Give the replacement page a live pop gate, exactly as
    /// [`PushOptions::can_pop`] does for a pushed page. A replaced page always
    /// has the [`Pop`](BackPolicy::Pop) policy, so the gate always applies;
    /// at the root, a `false` cell makes the navigator claim Back instead of
    /// letting it leave the app. The gate covers Back and this navigator's own
    /// edge swipe; an enclosing navigator's edge swipe can still pop the page
    /// that hosts this navigator, as it can for an inner `Veto` or
    /// `DismissAnimated` page.
    pub fn can_pop(mut self, cell: Rc<Cell<bool>>) -> Self {
        self.can_pop = Some(cell);
        self
    }

    /// The generation cell bumped once for each back press the replacement
    /// page keeps while its [`can_pop`](Self::can_pop) cell reads `false` —
    /// how that page learns of the press. Ignored without a `can_pop` cell.
    pub fn dismiss_signal(mut self, signal: Rc<Cell<u64>>) -> Self {
        self.dismiss_signal = Some(signal);
        self
    }

    /// Key the replacement page so a later [`NavOp::SetPages`] can retain it.
    pub(super) fn key(mut self, key: PageKey) -> Self {
        self.key = Some(key);
        self
    }
}

/// The identity [`NavOp::SetPages`] reconciles a page by: a new page with the same
/// key as a page already on the stack keeps that page's pod and state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PageKey {
    /// A page for this concrete path.
    Path(String),
    /// A shell page hosting the navigator with this id. A page retained by this
    /// key keeps the route it was placed with.
    Shell(NavigatorId),
}

/// One page of the list [`NavOp::SetPages`] makes the stack into.
pub(super) struct PageSpec<State: 'static> {
    /// What to match an existing page by. `None` never matches: the page always
    /// builds fresh.
    pub(super) key: Option<PageKey>,
    pub(super) builder: PageBuilder<State>,
    /// Applies to a freshly built page. A retained page keeps its own opacity.
    pub(super) opaque: bool,
    /// Per-page transition override (`None` → the navigator's default).
    pub(super) transition: Option<TransitionSpec>,
    /// The route to publish. A page retained by a [`PageKey::Shell`] ignores this.
    pub(super) route: Option<Location>,
}

/// What a queued replace does with the outgoing page's pending result callback.
pub(super) enum ResultSlot<State: 'static> {
    /// Drop it with the page, never fired: what every plain replace does.
    Drop,
    /// Move it to the replacement, which fires it when it is finally popped.
    Carry,
    /// The replacement brings its own; the outgoing callback is dropped.
    Set(ResultCallback<State>),
}

/// The pass-through fields a [`NavOp::Replace`] takes beyond the page itself.
/// Their defaults (a plain replace) live here, in one place.
pub(super) struct ReplaceExtras<State: 'static> {
    /// The back policy of the replacement.
    pub(super) back: BackPolicy,
    /// The result callback rule.
    pub(super) result: ResultSlot<State>,
    /// The visibility observer of the replacement.
    pub(super) on_visibility: Option<VisibilityCallback>,
    /// The per-route edge-swipe override.
    pub(super) pop_swipe: Option<bool>,
    /// The route-owned barrier colour.
    pub(super) barrier: Option<Color>,
    /// Whether a tap on that barrier dismisses the page.
    pub(super) barrier_dismissible: bool,
    /// The replacement's own [`PageToken`]; the outgoing page's never moves.
    pub(super) token: Option<PageToken>,
}

impl<State: 'static> Default for ReplaceExtras<State> {
    fn default() -> Self {
        Self {
            back: BackPolicy::Pop,
            result: ResultSlot::Drop,
            on_visibility: None,
            pop_swipe: None,
            barrier: None,
            barrier_dismissible: false,
            token: None,
        }
    }
}

/// One queued navigation op, recorded by the [`NavigatorController`] and drained
/// (in order) by [`NavigatorView::rebuild`].
pub(super) enum NavOp<State: 'static> {
    /// Push a new page on top of the stack.
    Push {
        builder: PageBuilder<State>,
        opaque: bool,
        on_result: Option<ResultCallback<State>>,
        /// Per-op transition override (`None` → the navigator's default).
        transition: Option<TransitionSpec>,
        /// How a back press treats this page (default [`BackPolicy::Pop`]).
        back: BackPolicy,
        /// The shared generation cell bumped on a
        /// [`DismissAnimated`](BackPolicy::DismissAnimated) back press.
        dismiss_signal: Option<Rc<Cell<u64>>>,
        /// The page-visibility observer registered by
        /// [`PushOptions::on_visibility`], if any.
        on_visibility: Option<VisibilityCallback>,
        /// The route identity from [`PushOptions::route`], `None` for a
        /// bare-builder overlay/dialog push.
        route: Option<Location>,
        /// The per-route edge-swipe override from [`PushOptions::pop_swipe`],
        /// `None` for every `push*` method other than
        /// [`push_with_options`](NavigatorController::push_with_options).
        pop_swipe: Option<bool>,
        /// The live pop gate from [`PushOptions::can_pop`], `None` for every
        /// `push*` method other than
        /// [`push_with_options`](NavigatorController::push_with_options).
        can_pop: Option<Rc<Cell<bool>>>,
        /// The route-owned barrier colour from [`PushOptions::barrier`],
        /// `None` for every `push*` method other than
        /// [`push_with_options`](NavigatorController::push_with_options).
        barrier: Option<Color>,
        /// Whether a tap on that barrier dismisses the page
        /// ([`PushOptions::barrier_dismissible`]).
        barrier_dismissible: bool,
        /// The [`PageKey`] a later [`SetPages`](Self::SetPages) retains this page
        /// by, `None` for every page not given one.
        key: Option<PageKey>,
        /// The [`PageToken`] from [`PushOptions::token`], attached as the page
        /// lands unless it already marked a page.
        token: Option<PageToken>,
    },
    /// Pop the top page (never the last/root page), delivering `result` to the
    /// popped page's pusher-registered callback. A pop *reverses* the popped
    /// page's own stored transition (no override slot).
    Pop { result: PopResult },
    /// Remove the page `token` marks, wherever it sits: a [`Pop`](Self::Pop)
    /// when it is the top, a silent removal when it is covered, nothing when no
    /// page carries the token or it marks the root.
    PopPage { token: PageToken, result: PopResult },
    /// Route a back press through the top page's [`BackPolicy`]:
    /// [`Pop`](BackPolicy::Pop) pops, [`DismissAnimated`](BackPolicy::DismissAnimated)
    /// fires the page's dismiss signal, [`Veto`](BackPolicy::Veto) consumes it.
    RequestBack,
    /// Replace the top page in place.
    Replace {
        builder: PageBuilder<State>,
        opaque: bool,
        /// Per-op transition override (`None` → the navigator's default).
        transition: Option<TransitionSpec>,
        /// The route identity from [`ReplaceOptions::route`], `None` for
        /// a plain [`NavigatorController::replace`]/`replace_with`.
        route: Option<Location>,
        /// The live pop gate from [`ReplaceOptions::can_pop`], `None` for a
        /// plain `replace`/`replace_with`.
        can_pop: Option<Rc<Cell<bool>>>,
        /// The signal from [`ReplaceOptions::dismiss_signal`], bumped by a
        /// back press the gate keeps.
        dismiss_signal: Option<Rc<Cell<u64>>>,
        /// The [`PageKey`] a later [`SetPages`](Self::SetPages) retains this page
        /// by, `None` for every page not given one.
        key: Option<PageKey>,
        /// The fields only [`NavigatorController::replace_with_push_options`]
        /// sets; every other replace takes [`ReplaceExtras::default`].
        extras: ReplaceExtras<State>,
    },
    /// Make the stack exactly this list, bottom to top, retaining every old page
    /// whose [`PageKey`] the list names. Never empty.
    SetPages { pages: Vec<PageSpec<State>> },
}

/// An opaque identity for the navigator a [`NavigatorController`] drives: every
/// clone of one controller reports the same value, and two independently
/// constructed controllers never do.
///
/// The seam a *multi-navigator* registry keys on — the facade's back-press
/// arbitration (rule **R44-back**) holds one entry per registered controller and
/// needs to tell "this controller again" from "a second controller", which it
/// cannot do through the op queue or the published cells.
///
/// **Uniqueness holds among *live* controllers only.** The value is derived from
/// the address of the shared op queue, so a holder that wants the identity to
/// stay meaningful must keep a controller clone alive alongside it (as the
/// facade's registry does) — otherwise a freed allocation could be reused and
/// two ids collide.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NavigatorId(pub(super) usize);
