//! The layout rules of [`frust_widgets::two_pane`], through a real
//! [`RenderRoot`]: where each pane is painted for a fold, a width and a choice.
//! The input and state cases are in `crates/frust/tests/two_pane.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, DiscardScene, DisplayFeature, DisplayFeatureKind,
    DisplayFeatures, EventCtx, EventResult, FrameTime, InputEvent, LayoutCtx, PaintCtx,
    PaintOutcome, PaintScene, PointerButton, PointerEvent, PointerPhase, RenderRoot,
    RetainedLedger, ShortcutId, View, Widget, WindowEdgeInsets, WindowInsets,
};
use frust_widgets::{
    EdgeInsets, Padding, PaneChoice, RepaintBoundaryView, TwoPane, repaint_boundary, two_pane,
};
use kurbo::{Point, Rect, Size};

/// Every pane painted since the last [`Rig::frame`], with its window rect.
type Painted = Rc<RefCell<Vec<(&'static str, Rect)>>>;

struct Pane(&'static str, Painted);

struct PaneWidget(&'static str, Painted);

impl View<()> for Pane {
    type Element = PaneWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> PaneWidget {
        PaneWidget(self.0, Rc::clone(&self.1))
    }
    fn rebuild(&self, _prev: &Self, _el: &mut PaneWidget, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for PaneWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        assert_eq!(bc.min(), bc.max(), "a pane is given its exact size");
        bc.max()
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        let rect = Rect::from_origin_size(ctx.origin(), ctx.size());
        self.1.borrow_mut().push((self.0, rect));
    }
}

type Panes = TwoPane<Pane, Pane>;

/// A root holding one `two_pane` padded by `pad`.
struct Rig {
    root: RenderRoot<(), frust_widgets::PaddingView<()>>,
    painted: Painted,
    configure: fn(Panes) -> Panes,
    pad: EdgeInsets,
    size: Size,
}

impl Rig {
    fn new(size: Size, fold: Option<DisplayFeature>, configure: fn(Panes) -> Panes) -> Self {
        let mut root = RenderRoot::new();
        root.set_insets(insets(fold));
        Self {
            root,
            painted: Painted::default(),
            configure,
            pad: EdgeInsets::all(0.0),
            size,
        }
    }

    fn padded(mut self, left: f64, top: f64) -> Self {
        self.pad = EdgeInsets {
            left,
            top,
            right: 0.0,
            bottom: 0.0,
        };
        self
    }

    /// Rebuild, lay out and paint one frame.
    fn frame(&mut self) -> PaintOutcome {
        let (painted, configure, pad) = (Rc::clone(&self.painted), self.configure, self.pad);
        painted.borrow_mut().clear();
        self.root.rebuild(
            &mut |_: &mut ()| {
                let pane = |name| Pane(name, Rc::clone(&painted));
                Padding(pad, configure(two_pane(pane("first"), pane("second"))))
            },
            &mut (),
        );
        self.root.layout(self.size);
        self.root.paint(&mut DiscardScene, FrameTime::from_nanos(0))
    }

    fn painted(&self) -> Vec<(&'static str, Rect)> {
        self.painted.borrow().clone()
    }
}

fn insets(fold: Option<DisplayFeature>) -> WindowInsets {
    let features: Vec<DisplayFeature> = fold.into_iter().collect();
    WindowInsets::default().with_display_features(DisplayFeatures::from_slice(&features))
}

fn fold(x0: f64, y0: f64, x1: f64, y1: f64) -> DisplayFeature {
    DisplayFeature::new(Rect::new(x0, y0, x1, y1), DisplayFeatureKind::Fold)
}

/// What one frame paints in a `width` x 600 window.
fn panes(
    width: f64,
    fold: Option<DisplayFeature>,
    configure: fn(Panes) -> Panes,
) -> Vec<(&'static str, Rect)> {
    let mut rig = Rig::new(Size::new(width, 600.0), fold, configure);
    rig.frame();
    rig.painted()
}

fn plain(view: Panes) -> Panes {
    view
}

fn first_only(width: f64) -> Vec<(&'static str, Rect)> {
    vec![("first", Rect::new(0.0, 0.0, width, 600.0))]
}

fn halves() -> Vec<(&'static str, Rect)> {
    vec![
        ("first", Rect::new(0.0, 0.0, 500.0, 600.0)),
        ("second", Rect::new(500.0, 0.0, 1000.0, 600.0)),
    ]
}

// -- Rule 1: the fold --------------------------------------------------------

#[test]
fn a_vertical_fold_puts_a_pane_on_each_side() {
    let seen = panes(700.0, Some(fold(340.0, 0.0, 360.0, 600.0)), plain);
    assert_eq!(
        seen,
        [
            ("first", Rect::new(0.0, 0.0, 340.0, 600.0)),
            ("second", Rect::new(360.0, 0.0, 700.0, 600.0)),
        ]
    );
}

#[test]
fn a_horizontal_fold_puts_a_pane_above_and_below() {
    let seen = panes(700.0, Some(fold(0.0, 290.0, 700.0, 310.0)), plain);
    assert_eq!(
        seen,
        [
            ("first", Rect::new(0.0, 0.0, 700.0, 290.0)),
            ("second", Rect::new(0.0, 310.0, 700.0, 600.0)),
        ]
    );
}

#[test]
fn the_fold_wins_over_the_breakpoint_fraction_and_gap() {
    let seen = panes(1000.0, Some(fold(300.0, 0.0, 300.0, 600.0)), |v| {
        v.first_fraction(0.7).gap(40.0)
    });
    assert_eq!(
        seen,
        [
            ("first", Rect::new(0.0, 0.0, 300.0, 600.0)),
            ("second", Rect::new(300.0, 0.0, 1000.0, 600.0)),
        ]
    );
}

#[test]
fn the_folds_margins_are_kept_clear() {
    let margins = WindowEdgeInsets::new(10.0, 1.0, 30.0, 2.0);
    let vertical = fold(340.0, 0.0, 360.0, 600.0).with_margins(margins);
    assert_eq!(
        panes(700.0, Some(vertical), plain),
        [
            ("first", Rect::new(0.0, 0.0, 330.0, 600.0)),
            ("second", Rect::new(390.0, 0.0, 700.0, 600.0)),
        ]
    );
    let horizontal = fold(0.0, 300.0, 700.0, 300.0).with_margins(margins);
    assert_eq!(
        panes(700.0, Some(horizontal), plain),
        [
            ("first", Rect::new(0.0, 0.0, 700.0, 299.0)),
            ("second", Rect::new(0.0, 302.0, 700.0, 600.0)),
        ]
    );
}

#[test]
fn a_zero_thick_fold_splits_at_its_line_only_strictly_inside() {
    let seen = panes(700.0, Some(fold(350.0, 0.0, 350.0, 600.0)), plain);
    assert_eq!(
        seen,
        [
            ("first", Rect::new(0.0, 0.0, 350.0, 600.0)),
            ("second", Rect::new(350.0, 0.0, 700.0, 600.0)),
        ]
    );
    for x in [0.0, 700.0] {
        let seen = panes(700.0, Some(fold(x, 0.0, x, 600.0)), plain);
        assert_eq!(seen, first_only(700.0), "a line on the edge x = {x}");
    }
}

#[test]
fn an_inactive_fold_is_ignored() {
    let flat = fold(340.0, 0.0, 360.0, 600.0).with_active(false);
    assert_eq!(panes(700.0, Some(flat), plain), first_only(700.0));
}

#[test]
fn a_cutout_is_ignored() {
    let cutout = DisplayFeature::new(
        Rect::new(340.0, 0.0, 360.0, 600.0),
        DisplayFeatureKind::Cutout,
    );
    assert_eq!(panes(700.0, Some(cutout), plain), first_only(700.0));
}

#[test]
fn a_fold_outside_the_widget_is_ignored() {
    // Beyond the right edge, and level with the widget but above it.
    for outside in [
        fold(800.0, 0.0, 820.0, 600.0),
        fold(340.0, -100.0, 360.0, 0.0),
        fold(0.0, 700.0, 700.0, 720.0),
    ] {
        let seen = panes(700.0, Some(outside), plain);
        assert_eq!(seen, first_only(700.0), "{outside:?}");
    }
}

#[test]
fn a_fold_leaving_a_side_too_thin_falls_through_to_the_width() {
    let thin = fold(47.0, 0.0, 47.0, 600.0);
    assert_eq!(panes(700.0, Some(thin), plain), first_only(700.0));
    assert_eq!(panes(1000.0, Some(thin), plain), halves());
    // Margins count: 50 px less 5 px is too thin on the far side.
    let far =
        fold(650.0, 0.0, 650.0, 600.0).with_margins(WindowEdgeInsets::new(0.0, 0.0, 5.0, 0.0));
    assert_eq!(panes(700.0, Some(far), plain), first_only(700.0));
    let enough = panes(700.0, Some(fold(48.0, 0.0, 48.0, 600.0)), plain);
    assert_eq!(enough.len(), 2, "48 px is enough: {enough:?}");
}

#[test]
fn fold_aware_false_ignores_the_fold() {
    let half_open = Some(fold(340.0, 0.0, 360.0, 600.0));
    let seen = panes(700.0, half_open, |v| v.fold_aware(false));
    assert_eq!(seen, first_only(700.0));
    let seen = panes(1000.0, half_open, |v| v.fold_aware(false));
    assert_eq!(seen, halves());
}

// -- The widget's own window position ----------------------------------------

#[test]
fn an_offset_widget_splits_at_the_fold_from_the_second_frame() {
    let size = Size::new(700.0, 600.0);
    let mut rig = Rig::new(size, Some(fold(340.0, 0.0, 360.0, 600.0)), plain).padded(100.0, 50.0);
    let first = rig.frame();
    assert!(first.needs_layout, "painted away from the assumed origin");
    assert!(!rig.frame().needs_layout, "the second layout is right");
    let split = [
        ("first", Rect::new(100.0, 50.0, 340.0, 600.0)),
        ("second", Rect::new(360.0, 50.0, 700.0, 600.0)),
    ];
    assert_eq!(rig.painted(), split);

    // Moving the widget at an unchanged size follows the same way.
    rig.root.set_layout_audit(true);
    rig.pad.left = 40.0;
    rig.pad.right = 60.0;
    assert!(rig.frame().needs_layout);
    assert!(!rig.frame().needs_layout);
    assert_eq!(
        rig.painted(),
        [
            ("first", Rect::new(40.0, 50.0, 340.0, 600.0)),
            ("second", Rect::new(360.0, 50.0, 640.0, 600.0)),
        ]
    );
    assert_eq!(rig.root.layout_audit_mismatches(), 0);
}

#[test]
fn a_moved_widget_without_an_active_fold_asks_for_no_layout() {
    let mut rig = Rig::new(Size::new(1100.0, 600.0), None, plain).padded(100.0, 0.0);
    assert!(!rig.frame().needs_layout);
    // The fold that arrives later finds the position already known.
    rig.root
        .set_insets(insets(Some(fold(400.0, 0.0, 400.0, 600.0))));
    assert!(!rig.frame().needs_layout);
    assert_eq!(
        rig.painted(),
        [
            ("first", Rect::new(100.0, 0.0, 400.0, 600.0)),
            ("second", Rect::new(400.0, 0.0, 1100.0, 600.0)),
        ]
    );
}

// -- Rule 2: the width --------------------------------------------------------

#[test]
fn both_panes_show_from_the_breakpoint() {
    let count = |width| panes(width, None, plain).len();
    assert_eq!([count(839.0), count(840.0), count(841.0)], [1, 2, 2]);
    assert_eq!(panes(1000.0, None, plain), halves());

    let custom = |width| panes(width, None, |v| v.breakpoint(500.0)).len();
    assert_eq!([custom(499.0), custom(500.0), custom(501.0)], [1, 2, 2]);
}

#[test]
fn the_fraction_shares_what_the_gap_leaves() {
    let seen = panes(1000.0, None, |v| v.first_fraction(0.25).gap(40.0));
    assert_eq!(
        seen,
        [
            ("first", Rect::new(0.0, 0.0, 240.0, 600.0)),
            ("second", Rect::new(280.0, 0.0, 1000.0, 600.0)),
        ]
    );
}

#[test]
fn the_fraction_is_clamped() {
    let first_width = |configure| panes(1000.0, None, configure)[0].1.width();
    assert_eq!(first_width(|v| v.first_fraction(0.0)), 100.0);
    assert_eq!(first_width(|v| v.first_fraction(1.5)), 900.0);
    assert_eq!(first_width(|v| v.first_fraction(f64::NAN)), 500.0);
    assert_eq!(first_width(|v| v.gap(-10.0)), 500.0);
}

// -- Rule 3: one pane ----------------------------------------------------------

#[test]
fn a_narrow_widget_shows_the_chosen_pane_filling_the_box() {
    assert_eq!(panes(400.0, None, plain), first_only(400.0));
    let seen = panes(400.0, None, |v| v.single(PaneChoice::Second));
    assert_eq!(seen, [("second", Rect::new(0.0, 0.0, 400.0, 600.0))]);
}

#[test]
fn an_unbounded_axis_takes_the_windows_length() {
    let painted = Painted::default();
    let mut root = RenderRoot::new();
    let mut build = |_: &mut ()| {
        let pane = |name| Pane(name, Rc::clone(&painted));
        frust_widgets::scroll_view(two_pane(pane("first"), pane("second")))
    };
    root.rebuild(&mut build, &mut ());
    root.layout(Size::new(400.0, 600.0));
    root.paint(&mut DiscardScene, FrameTime::from_nanos(0));
    assert_eq!(*painted.borrow(), first_only(400.0));
    assert_eq!(painted.borrow()[0].1.origin(), Point::ZERO);
}

// -- Hidden panes and their events ----------------------------------------------

type Heard = Rc<RefCell<Vec<(&'static str, &'static str)>>>;

/// A pane logging the broadcasts it hears; a press focuses it.
struct Listener(&'static str, Heard);

impl View<()> for Listener {
    type Element = Listener;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Listener {
        Listener(self.0, Rc::clone(&self.1))
    }
    fn rebuild(&self, _prev: &Self, _el: &mut Listener, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for Listener {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        self.1.borrow_mut().push((self.0, "paint"));
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Housekeeping => self.1.borrow_mut().push((self.0, "housekeeping")),
            InputEvent::Shortcut(_) => self.1.borrow_mut().push((self.0, "shortcut")),
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                return EventResult::Handled;
            }
            _ => {}
        }
        EventResult::Ignored
    }
}

#[test]
fn a_hidden_pane_hears_broadcasts_but_no_shortcut() {
    let heard = Heard::default();
    let mut root = RenderRoot::new();
    let mut build = |_: &mut ()| {
        let pane = |name| Listener(name, Rc::clone(&heard));
        two_pane(pane("first"), pane("second"))
    };
    root.rebuild(&mut build, &mut ());
    root.layout(Size::new(400.0, 600.0));
    let mut heard_from = |event: InputEvent| {
        heard.borrow_mut().clear();
        root.event(&mut (), &event);
        heard.borrow().clone()
    };
    assert_eq!(
        heard_from(InputEvent::Housekeeping),
        [("first", "housekeeping"), ("second", "housekeeping")]
    );
    assert_eq!(
        heard_from(InputEvent::Shortcut(ShortcutId::next())),
        [("first", "shortcut")]
    );
}

/// The app's new choice holds until a paint has released the other pane's focus, however many
/// layouts run before it.
#[test]
fn a_new_choice_survives_a_second_layout_before_the_paint() {
    let heard = Heard::default();
    let mut root = RenderRoot::new();
    let build = |single: &mut PaneChoice, heard: &Heard| {
        let pane = |name| Listener(name, Rc::clone(heard));
        two_pane(pane("first"), pane("second")).single(*single)
    };
    let rebuild = |root: &mut RenderRoot<(), TwoPane<Listener, Listener>>, mut single| {
        root.rebuild(&mut |_: &mut ()| build(&mut single, &heard), &mut ());
    };
    let time = FrameTime::from_nanos(0);
    rebuild(&mut root, PaneChoice::Second);
    root.layout(Size::new(400.0, 600.0));
    root.paint(&mut DiscardScene, time);
    let down = PointerEvent {
        phase: PointerPhase::Down,
        position: Point::new(100.0, 100.0),
        button: PointerButton::Primary,
    };
    root.event(&mut (), &InputEvent::Pointer(down));
    assert!(root.is_focus_active());

    rebuild(&mut root, PaneChoice::First);
    root.layout(Size::new(400.0, 600.0));
    root.layout(Size::new(390.0, 600.0));
    heard.borrow_mut().clear();
    root.paint(&mut DiscardScene, time);
    assert_eq!(*heard.borrow(), [("first", "paint")]);
    assert!(!root.is_focus_active());
}

// -- Behind a retained boundary ---------------------------------------------------

/// Records the key of the retained page a boundary opens.
#[derive(Default)]
struct KeyScene(Option<u64>);

impl PaintScene for KeyScene {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: peniko::Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
    fn push_retained(&mut self, key: u64, _origin: Point, _size: Size, _alpha: f32, _scale: f64) {
        self.0 = Some(key);
    }
}

type Bounded = frust_widgets::PaddingView<()>;

/// A 600 x 600 `two_pane` in a repaint boundary, `left` px into a 700 px window.
fn bounded_frame(
    root: &mut RenderRoot<(), Bounded>,
    painted: &Painted,
    left: f64,
    configure: fn(Panes) -> Panes,
) -> (PaintOutcome, Option<u64>) {
    painted.borrow_mut().clear();
    let pad = EdgeInsets {
        left,
        top: 0.0,
        right: 100.0 - left,
        bottom: 0.0,
    };
    let mut build = |_: &mut ()| {
        let pane = |name| Pane(name, Rc::clone(painted));
        let child: RepaintBoundaryView<Panes> =
            repaint_boundary(configure(two_pane(pane("first"), pane("second"))));
        Padding(pad, child)
    };
    root.rebuild(&mut build, &mut ());
    root.layout(Size::new(700.0, 600.0));
    let mut scene = KeyScene::default();
    let outcome = root.paint(&mut scene, FrameTime::from_nanos(0));
    (outcome, scene.0)
}

/// Record the boundary's page and tell the root the renderer holds it. The first paint asks for a
/// frame and the next lands it, so the third is the first a page can stand in for.
fn recorded(
    fold: Option<DisplayFeature>,
    configure: fn(Panes) -> Panes,
) -> (RenderRoot<(), Bounded>, Painted) {
    let (mut root, painted) = (RenderRoot::new(), Painted::default());
    root.set_insets(insets(fold));
    bounded_frame(&mut root, &painted, 0.0, configure);
    bounded_frame(&mut root, &painted, 0.0, configure);
    let (outcome, key) = bounded_frame(&mut root, &painted, 0.0, configure);
    let page = (key.expect("the page is recorded"), (600, 600), 1.0);
    root.set_retained_ledger(&RetainedLedger::from_entries(outcome.paint_serial, [page]));
    (root, painted)
}

#[test]
fn only_an_active_fold_keeps_a_retained_page_from_standing_in() {
    let crossing = fold(290.0, 0.0, 310.0, 600.0);
    let unaware: fn(Panes) -> Panes = |v| v.fold_aware(false);
    let cases = [
        ("no fold", None, plain as fn(Panes) -> Panes, false),
        (
            "a flat fold",
            Some(crossing.with_active(false)),
            plain,
            false,
        ),
        ("a fold not followed", Some(crossing), unaware, false),
        ("an active fold", Some(crossing), plain, true),
        // It may cross once the widget moves.
        (
            "a fold elsewhere",
            Some(fold(650.0, 0.0, 650.0, 600.0)),
            plain,
            true,
        ),
    ];
    for (name, fold, configure, live) in cases {
        let (mut root, painted) = recorded(fold, configure);
        bounded_frame(&mut root, &painted, 0.0, configure);
        assert_eq!(!painted.borrow().is_empty(), live, "{name}");
    }
}

#[test]
fn a_widget_moved_with_its_retained_page_finds_the_fold_again() {
    let (mut root, painted) = recorded(Some(fold(290.0, 0.0, 310.0, 600.0)), plain);
    let (moved, _) = bounded_frame(&mut root, &painted, 40.0, plain);
    assert!(moved.needs_layout, "painted away from the assumed origin");
    let (settled, _) = bounded_frame(&mut root, &painted, 40.0, plain);
    assert!(!settled.needs_layout);
    assert_eq!(
        *painted.borrow(),
        [
            ("first", Rect::new(40.0, 0.0, 290.0, 600.0)),
            ("second", Rect::new(310.0, 0.0, 640.0, 600.0)),
        ]
    );
}
