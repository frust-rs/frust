//! Two panes that split along a fold, side by side when wide, one at a time
//! otherwise: [`two_pane`].
//!
//! Each layout takes the first rule that applies:
//!
//! 1. **Fold.** The window has an active fold
//!    ([`DisplayFeatures::active_fold`](frust_core::DisplayFeatures::active_fold))
//!    crossing this widget: split there. A vertical fold puts `first` left of
//!    it and `second` right of it; a horizontal one puts `first` above and
//!    `second` below (tabletop). The fold's bounds and margins get no pane. A
//!    fold leaving either side thinner than 48 logical px is ignored.
//! 2. **Width.** The widget is at least [`TwoPane::breakpoint`] wide: side by
//!    side, shared by [`TwoPane::first_fraction`] around [`TwoPane::gap`].
//! 3. **Single.** Only the [`TwoPane::single`] pane, filling the box, or the
//!    pane that holds keyboard focus (next section).
//!
//! The widget fills its constraints; an unbounded axis takes the window's
//! length. It reports no text baseline.
//!
//! # The pane with focus stays
//!
//! A change of size, position or fold never hides the pane being typed into:
//! under rule 3 a pane holding keyboard focus shows, whatever `single` says, and
//! `single` applies again one frame after focus leaves it. A rebuild that
//! changes `single` wins over focus.
//!
//! So under a fold the arrangement can change while the keyboard is up: when the
//! keyboard leaves less than 48 px below a horizontal fold, the pane with focus
//! takes the whole box above it, and the split returns with the space.
//!
//! # One-frame lag
//!
//! Folds are in window coordinates, and layout does not know where in the
//! window the widget is. It uses the origin of the last paint, or the window
//! origin before the first one. While a fold is active, a paint that finds the
//! widget elsewhere requests another layout, so the split is wrong for the one
//! frame in which the widget appeared or moved. The origin ignores transforms.
//! A retained page never stands in for that paint while a fold is active.
//!
//! Inside a scrolling or animating parent this lays the widget out again on
//! every painted frame while a fold is active, and which panes show can change
//! mid-motion. It is meant for a stable, page-level place.
//!
//! # The hidden pane
//!
//! It stays mounted and is rebuilt, so its state survives, but it is not laid
//! out, painted, hit-tested, offered keys, published to semantics or asked to
//! handle a back press. A broadcast event still reaches it, a shortcut does not,
//! and it holds no Tab stop. A gesture it held gets a `Cancel` ahead of that
//! pointer's next event, or when an ancestor cancels the widget's gesture.
//! Keyboard focus inside it is released, as [`IndexedStack`](crate::IndexedStack)
//! does; it does not move to the other pane.

use std::cell::Cell;
use std::rc::Rc;

use frust_core::event::PointerId;
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, DisplayFeature, EditingState, EventCtx,
    EventResult, ImeState, InputEvent, KeyboardType, LayoutCtx, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, SemanticsCtx, View, WIDTH_CLASS_EXPANDED_MIN,
    Widget, WindowInsets,
};
use kurbo::{Point, Rect, Size};

use crate::nav::{PageReach, with_page_reach};

/// A fold leaving a side thinner than this, in logical px, does not split.
const MIN_FOLD_PANE: f64 = 48.0;
const DEFAULT_FIRST_FRACTION: f64 = 0.5;

/// Which pane of a [`TwoPane`] shows when only one fits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaneChoice {
    /// The first pane.
    #[default]
    First,
    /// The second pane.
    Second,
}

/// The layout settings, shared by the view and its widget.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Config {
    breakpoint: f64,
    first_fraction: f64,
    single: PaneChoice,
    fold_aware: bool,
    gap: f64,
}

/// A declarative two-pane layout. See [`two_pane`].
pub struct TwoPane<A, B> {
    first: A,
    second: B,
    config: Config,
}

/// Lay out `first` and `second` around an active fold, side by side when the
/// widget is wide enough, or one at a time.
///
/// In order: an active fold crossing the widget splits it there (left/right of
/// a vertical fold, above/below a horizontal one); otherwise at or above
/// [`breakpoint`](TwoPane::breakpoint) both show side by side; otherwise only
/// the [`single`](TwoPane::single) pane shows, or the one with keyboard focus.
/// The other pane keeps its state but gives up any gesture in progress, and
/// focus when a new `single` hides it. The split follows the widget's window
/// position one frame late.
///
/// ```
/// use frust_widgets::{PaneChoice, text, two_pane};
/// # use frust_core::View;
/// # fn demo(open: bool) -> impl View<()> {
/// two_pane(text("inbox"), text("message"))
///     .first_fraction(0.35)
///     .gap(16.0)
///     .single(if open { PaneChoice::Second } else { PaneChoice::First })
/// # }
/// # let _ = demo(true);
/// ```
pub fn two_pane<A, B>(first: A, second: B) -> TwoPane<A, B> {
    TwoPane {
        first,
        second,
        config: Config {
            breakpoint: WIDTH_CLASS_EXPANDED_MIN,
            first_fraction: DEFAULT_FIRST_FRACTION,
            single: PaneChoice::First,
            fold_aware: true,
            gap: 0.0,
        },
    }
}

impl<A, B> TwoPane<A, B> {
    /// The widget's own width, in logical px, from which both panes show when
    /// no fold splits it. Default 840, the lower bound of
    /// [`WidthSizeClass::Expanded`](frust_core::WidthSizeClass).
    #[must_use]
    pub fn breakpoint(mut self, width: f64) -> Self {
        self.config.breakpoint = width;
        self
    }

    /// The first pane's share of the width left by the gap when both show
    /// without a fold, clamped to `0.1..=0.9`. Default 0.5, also used for NaN.
    #[must_use]
    pub fn first_fraction(mut self, fraction: f64) -> Self {
        self.config.first_fraction = if fraction.is_nan() {
            DEFAULT_FIRST_FRACTION
        } else {
            fraction.clamp(0.1, 0.9)
        };
        self
    }

    /// Which pane shows when only one fits. Default [`PaneChoice::First`]. The
    /// other shows instead while it holds keyboard focus, until this changes.
    #[must_use]
    pub fn single(mut self, pane: PaneChoice) -> Self {
        self.config.single = pane;
        self
    }

    /// Whether an active fold splits the panes. Default true.
    #[must_use]
    pub fn fold_aware(mut self, fold_aware: bool) -> Self {
        self.config.fold_aware = fold_aware;
        self
    }

    /// Space between the panes, in logical px, when both show without a fold.
    /// Default 0; a negative value or NaN is 0.
    #[must_use]
    pub fn gap(mut self, gap: f64) -> Self {
        self.config.gap = gap.max(0.0);
        self
    }
}

/// Each pane's local rect, in `[first, second]` order; `None` is hidden.
type PaneRects = [Option<Rect>; 2];

impl Config {
    /// Apply the three layout rules to a box of `size` at window `origin`.
    fn arrange(&self, origin: Point, size: Size, insets: &WindowInsets) -> PaneRects {
        if let Some(fold) = self.active_fold(insets)
            && let Some(panes) = split_at_fold(&fold, origin, size)
        {
            return panes.map(Some);
        }
        if size.width >= self.breakpoint {
            let gap = self.gap.min(size.width);
            let first = (size.width - gap) * self.first_fraction;
            return [
                Some(Rect::new(0.0, 0.0, first, size.height)),
                Some(Rect::new(first + gap, 0.0, size.width, size.height)),
            ];
        }
        match self.single {
            PaneChoice::First => [Some(size.to_rect()), None],
            PaneChoice::Second => [None, Some(size.to_rect())],
        }
    }

    fn active_fold(&self, insets: &WindowInsets) -> Option<DisplayFeature> {
        self.fold_aware
            .then(|| insets.display_features.active_fold())
            .flatten()
    }
}

/// The local pane rects either side of `fold`, or `None` when it misses the box
/// or leaves a side too thin.
fn split_at_fold(fold: &DisplayFeature, origin: Point, size: Size) -> Option<[Rect; 2]> {
    let horizontal = fold.is_horizontal();
    let (margins, bounds) = (fold.margins, fold.bounds - origin.to_vec2());
    // `main` runs across the fold line, `cross` along it.
    let (main, main_len, before, after) = if horizontal {
        (
            (bounds.y0, bounds.y1),
            size.height,
            margins.top,
            margins.bottom,
        )
    } else {
        (
            (bounds.x0, bounds.x1),
            size.width,
            margins.left,
            margins.right,
        )
    };
    let (cross, cross_len) = if horizontal {
        ((bounds.x0, bounds.x1), size.width)
    } else {
        ((bounds.y0, bounds.y1), size.height)
    };
    // Strict on both ends, so a zero-thick fold counts only strictly inside.
    let crosses = main.0 < main_len
        && main.1 > 0.0
        && cross.0 < cross.1
        && cross.0 < cross_len
        && cross.1 > 0.0;
    let (first_end, second_start) = (main.0 - before, main.1 + after);
    let fits = first_end >= MIN_FOLD_PANE && main_len - second_start >= MIN_FOLD_PANE;
    (crosses && fits).then(|| {
        if horizontal {
            [
                Rect::new(0.0, 0.0, size.width, first_end),
                Rect::new(0.0, second_start, size.width, size.height),
            ]
        } else {
            [
                Rect::new(0.0, 0.0, first_end, size.height),
                Rect::new(second_start, 0.0, size.width, size.height),
            ]
        }
    })
}

/// The retained widget for a [`TwoPane`].
pub struct TwoPaneWidget {
    panes: [ChildPod; 2],
    config: Config,
    /// Which panes the last layout showed; both before the first one.
    shown: [bool; 2],
    /// A pane layout hid while it held a gesture, until its `Cancel` is sent.
    stale: [bool; 2],
    /// The pointer whose gesture a pane holds.
    holder: PointerId,
    /// The window origin the last layout assumed.
    layout_origin: Point,
    /// The window origin of the last paint.
    painted_origin: Option<Point>,
    /// The [`Config::single`] of the last paint. A different one is a new choice
    /// by the app, which wins over focus until a paint has released that focus.
    painted_single: PaneChoice,
    /// The last layout showed a pane for its focus, against [`Config::single`].
    kept_for_focus: bool,
    /// The reach of the page this widget is on, and one cell per pane under it:
    /// what makes a navigator in a hidden pane decline a back press.
    host: Option<PageReach>,
    reach: [Rc<Cell<bool>>; 2],
    /// A pane was shown or hidden since the last paint.
    reach_changed: bool,
}

impl TwoPaneWidget {
    /// Rewrite the reach cells for the current panes and host page.
    fn publish_reach(&self) {
        let host = self.host.as_ref().is_none_or(PageReach::is_reachable);
        for (cell, shown) in self.reach.iter().zip(self.shown) {
            cell.set(host && shown);
        }
    }

    /// The page scope pane `i` is built and rebuilt in.
    fn scope(&self, i: usize) -> PageReach {
        PageReach::new(Rc::clone(&self.reach[i]), self.host.clone())
    }

    /// The pane rule 3 shows: the only one with focus, else the app's choice.
    fn single_pane(&self) -> PaneChoice {
        if self.config.single != self.painted_single {
            return self.config.single;
        }
        match self.panes.each_ref().map(ChildPod::holds_live_focus) {
            [true, false] => PaneChoice::First,
            [false, true] => PaneChoice::Second,
            _ => self.config.single,
        }
    }

    /// End the gesture of every pane hidden while it held one, shown again or
    /// not. Its own pointer's pass does, and so does any `Cancel` from above: an
    /// ancestor switching content sends one outside a pointer's pass, under the
    /// mouse's id. Another finger's event does not, since a widget tracking
    /// contacts takes a `Cancel` from another pointer for that other one's.
    fn end_stale_gestures(&mut self, ctx: &mut EventCtx, event: &InputEvent) {
        let holder = ctx.pointer_id() == self.holder;
        let cancelled = matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Cancel);
        let cancel = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Cancel,
            position: Point::ZERO,
            button: PointerButton::Primary,
        });
        for (pod, stale) in self.panes.iter_mut().zip(&mut self.stale) {
            *stale &= pod.is_active();
            if !*stale {
                continue;
            }
            if holder {
                pod.event_child(ctx, &cancel);
                ctx.release_captured_child(pod);
            } else if cancelled {
                // Refused while another finger's own `Cancel` is delivered: the
                // holder's gesture is still live and its next event ends it.
                pod.set_active(false);
                if pod.is_active() {
                    continue;
                }
                pod.event_child(ctx, &cancel);
            } else {
                continue;
            }
            *stale = pod.is_active();
            ctx.request_redraw();
        }
    }

    fn shown_panes(&self) -> impl Iterator<Item = &ChildPod> {
        self.panes
            .iter()
            .zip(self.shown)
            .filter_map(|(pod, shown)| shown.then_some(pod))
    }
}

impl<State: 'static, A: View<State>, B: View<State>> View<State> for TwoPane<A, B> {
    type Element = TwoPaneWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> TwoPaneWidget {
        let host = PageReach::capture();
        let reachable = host.as_ref().is_none_or(PageReach::is_reachable);
        let reach = [(); 2].map(|()| Rc::new(Cell::new(reachable)));
        let scope = |i: usize| PageReach::new(Rc::clone(&reach[i]), host.clone());
        let first = with_page_reach(scope(0), || crate::authoring::build_child(&self.first, ctx));
        let second = with_page_reach(scope(1), || {
            crate::authoring::build_child(&self.second, ctx)
        });
        TwoPaneWidget {
            panes: [first, second],
            config: self.config,
            shown: [true; 2],
            stale: [false; 2],
            holder: PointerId::MOUSE,
            layout_origin: Point::ZERO,
            painted_origin: None,
            painted_single: self.config.single,
            kept_for_focus: false,
            host,
            reach,
            reach_changed: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut TwoPaneWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // Before the panes: a navigator in one reads its cell as it rebuilds.
        element.host = PageReach::capture();
        element.publish_reach();
        let [first_scope, second_scope] = [element.scope(0), element.scope(1)];
        let [first, second] = &mut element.panes;
        let mut flags = with_page_reach(first_scope, || {
            crate::authoring::rebuild_child(&prev.first, &self.first, first, ctx)
        });
        flags |= with_page_reach(second_scope, || {
            crate::authoring::rebuild_child(&prev.second, &self.second, second, ctx)
        });
        if element.config != self.config {
            element.config = self.config;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut TwoPaneWidget, ctx: &mut BuildCtx<'_>) {
        for cell in &element.reach {
            cell.set(false);
        }
        let [first_scope, second_scope] = [element.scope(0), element.scope(1)];
        let [first, second] = &mut element.panes;
        with_page_reach(first_scope, || {
            crate::authoring::teardown_child(&self.first, first, ctx)
        });
        with_page_reach(second_scope, || {
            crate::authoring::teardown_child(&self.second, second, ctx)
        });
    }
}

impl Widget for TwoPaneWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let (max, window) = (bc.max(), ctx.window_size());
        let bounded = |len: f64, fallback: f64| if len.is_finite() { len } else { fallback };
        let size = bc.constrain(Size::new(
            bounded(max.width, window.width),
            bounded(max.height, window.height),
        ));
        self.layout_origin = self.painted_origin.unwrap_or(Point::ZERO);
        let single = self.single_pane();
        let config = Config {
            single,
            ..self.config
        };
        let rects = config.arrange(self.layout_origin, size, &ctx.window_insets());
        for (i, rect) in rects.into_iter().enumerate() {
            let pod = &mut self.panes[i];
            if let Some(rect) = rect {
                pod.layout_child(ctx, &BoxConstraints::tight(rect.size()));
                pod.set_origin(rect.origin());
            } else if pod.is_active() {
                // Layout cannot dispatch: a later event sends the Cancel.
                self.stale[i] = true;
            }
        }
        let shown = rects.map(|rect| rect.is_some());
        self.kept_for_focus = shown != [true; 2] && single != self.config.single;
        if self.shown != shown {
            self.shown = shown;
            self.reach_changed = true;
        }
        self.publish_reach();
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let origin = ctx.origin();
        self.painted_origin = Some(origin);
        self.painted_single = self.config.single;
        if self.config.active_fold(&ctx.window_insets()).is_some() {
            // A retained page replayed elsewhere would hide the move from us.
            ctx.note_live_paint();
            if origin != self.layout_origin {
                ctx.request_layout();
            }
        }
        if self.kept_for_focus && !self.shown_panes().any(ChildPod::holds_live_focus) {
            ctx.request_layout();
        }
        // Navigators nested deeper copy their host's reach when they rebuild.
        if std::mem::take(&mut self.reach_changed) {
            ctx.request_frame();
        }
        for (pod, shown) in self.panes.iter_mut().zip(self.shown) {
            if shown {
                pod.paint_child(ctx, scene);
            } else if pod.holds_live_focus() {
                // An inactive surface ends the focus session and hides the keyboard.
                pod.set_focused(false);
                ctx.publish_ime_state(cleared_ime_state());
            }
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.end_stale_gestures(ctx, event);
        // An overlay event may stand in for a pointer's (a floated surface's
        // press, or core walking another finger down the active path).
        if matches!(event, InputEvent::Pointer(_) | InputEvent::Overlay(_)) {
            let held = |(pod, stale): (&ChildPod, bool)| pod.is_active() && stale;
            if self.panes.iter().zip(self.stale).any(held) {
                // Another finger of a gesture about to end: it is no pane's.
                return EventResult::Ignored;
            }
            if !self.panes.iter().any(ChildPod::is_active) {
                self.holder = ctx.pointer_id();
                self.stale = [false; 2];
            }
        }
        // Broadcasts reach a hidden pane too, except a shortcut, which only
        // what is on screen may answer.
        let to_all = event.is_broadcast() && !matches!(event, InputEvent::Shortcut(_));
        match self.shown {
            [true, false] if !to_all => {
                crate::authoring::route_event_single(&mut self.panes[0], ctx, event)
            }
            [false, true] if !to_all => {
                crate::authoring::route_event_single(&mut self.panes[1], ctx, event)
            }
            _ => crate::authoring::route_event(&mut self.panes, ctx, event),
        }
    }

    /// The shown panes only: the accessibility tree follows input routing.
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        for pod in self.shown_panes() {
            pod.semantics_child(ctx);
        }
    }

    // Paints nothing of its own; the gap and the fold are not content.
    fn hit_test_self(&self) -> bool {
        false
    }

    /// Both panes, shown or not: inspection shows what the tree holds.
    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.panes.iter().for_each(visitor);
    }

    /// The shown panes only: Tab traversal follows input routing.
    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.shown_panes().for_each(visitor);
    }
}

/// The inactive IME surface whose publish ends the focus session.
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
