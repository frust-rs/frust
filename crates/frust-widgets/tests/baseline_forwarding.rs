//! Baseline forwarding through the transparent single-child wrappers.
//!
//! A wrapper that does not forward [`Widget::baseline`] silently drops its
//! child's baseline, so a baseline-aligned row top-aligns instead. Every
//! wrapper that merely hosts one child is built around a [`Probe`] leaf with a
//! fixed baseline and must report that baseline shifted by the child's origin.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, View, Widget, any,
};
use frust_widgets::motion::{animated_opacity, animated_scale};
use frust_widgets::{
    Align, Alignment, ConstrainedBox, DragCoordinator, EdgeInsets, Either, EitherOf3,
    GestureDetector, Padding, ScrollController, SizedBox, auto_scroll_zone, clip, container,
    drag_target, glass_surface, hero, keep_focus, mouse_region, pan_zoom, pinch_detector,
    repaint_boundary, safe_area, semantics, shield, shortcuts, window_drag_region,
};
use kurbo::Size;

const BASELINE: f64 = 15.0;

/// A 40x20 leaf reporting a fixed baseline.
struct Probe {
    baseline: Option<f64>,
}

fn probe() -> Probe {
    Probe {
        baseline: Some(BASELINE),
    }
}

fn plain() -> Probe {
    Probe { baseline: None }
}

struct ProbeWidget {
    baseline: Option<f64>,
}

impl<State: 'static> View<State> for Probe {
    type Element = ProbeWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
        ProbeWidget {
            baseline: self.baseline,
        }
    }

    fn rebuild(&self, _prev: &Self, el: &mut ProbeWidget, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        el.baseline = self.baseline;
        ChangeFlags::NONE
    }
}

impl Widget for ProbeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(40.0, 20.0))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn baseline(&self) -> Option<f64> {
        self.baseline
    }
}

/// Build `view`, lay it out under `bc`, and return its reported baseline.
fn baseline_under<V: View<()>>(view: V, bc: BoxConstraints) -> Option<f64> {
    let mut next_id = 0u64;
    let mut ctx = BuildCtx::new(&mut next_id);
    let mut widget = view.build(&mut ctx);
    let mut lctx = LayoutCtx::new();
    widget.layout(&mut lctx, &bc);
    widget.baseline()
}

fn loose() -> BoxConstraints {
    BoxConstraints::loose(Size::new(400.0, 400.0))
}

fn baseline_of<V: View<()>>(view: V) -> Option<f64> {
    baseline_under(view, loose())
}

#[test]
fn every_transparent_wrapper_forwards() {
    let coordinator = DragCoordinator::new();
    let rows: Vec<(&str, Option<f64>, f64)> = vec![
        (
            "Padding",
            baseline_of(Padding(
                EdgeInsets {
                    left: 3.0,
                    top: 7.0,
                    right: 3.0,
                    bottom: 5.0,
                },
                probe(),
            )),
            7.0,
        ),
        (
            "Align",
            baseline_of(Align(Alignment::new(-1.0, -1.0), probe())),
            0.0,
        ),
        ("Semantics", baseline_of(semantics::<(), _>(probe())), 0.0),
        (
            "GestureDetector",
            baseline_of(GestureDetector::<(), _>(probe())),
            0.0,
        ),
        ("KeepFocus", baseline_of(keep_focus::<(), _>(probe())), 0.0),
        ("Clip", baseline_of(clip::<(), _>(probe())), 0.0),
        (
            "RepaintBoundary",
            baseline_of(repaint_boundary(probe())),
            0.0,
        ),
        ("SafeArea", baseline_of(safe_area::<(), _>(probe())), 0.0),
        (
            "AnimatedOpacity",
            baseline_of(animated_opacity::<(), _>(1.0, probe())),
            0.0,
        ),
        (
            "AnimatedScale",
            baseline_of(animated_scale::<(), _>(1.0, probe())),
            0.0,
        ),
        (
            "GlassSurface",
            baseline_of(glass_surface::<()>(probe())),
            0.0,
        ),
        (
            "WindowDragRegion",
            baseline_of(window_drag_region::<(), _>(probe())),
            0.0,
        ),
        ("Hero", baseline_of(hero::<(), _>("tag", probe())), 0.0),
        (
            "DragTarget",
            baseline_of(drag_target::<(), (), _>(probe(), coordinator.clone())),
            0.0,
        ),
        ("Shield", baseline_of(shield::<(), _>(probe())), 0.0),
        (
            "MouseRegion",
            baseline_of(mouse_region::<(), _>(probe())),
            0.0,
        ),
        (
            "AutoScrollZone",
            baseline_of(auto_scroll_zone::<(), _>(
                probe(),
                coordinator.clone(),
                ScrollController::new(),
            )),
            0.0,
        ),
        (
            "PinchDetector",
            baseline_of(pinch_detector::<(), _>(probe())),
            0.0,
        ),
        ("Shortcuts", baseline_of(shortcuts::<(), _>(probe())), 0.0),
        (
            "SizedBox",
            baseline_of(SizedBox::<()>(None, None).child(probe())),
            0.0,
        ),
        (
            "ConstrainedBox",
            baseline_of(ConstrainedBox::<()>().child(probe())),
            0.0,
        ),
        ("Container", baseline_of(container::<(), _>(probe())), 0.0),
    ];
    for (name, got, child_y) in rows {
        assert_eq!(got, Some(BASELINE + child_y), "{name} must forward");
    }
}

#[test]
fn padding_adds_top_inset() {
    let view = Padding::<(), _>(
        EdgeInsets {
            left: 0.0,
            top: 7.0,
            right: 0.0,
            bottom: 0.0,
        },
        probe(),
    );
    assert_eq!(baseline_of(view), Some(22.0));
}

#[test]
fn align_adds_vertical_offset() {
    let view = Align::<(), _>(Alignment::BOTTOM_RIGHT, probe());
    let bc = BoxConstraints::tight(Size::new(100.0, 100.0));
    assert_eq!(baseline_under(view, bc), Some(95.0));
}

#[test]
fn container_fixed_centered_adds_offset() {
    let view = container::<(), _>(probe()).size_centered(100.0, 100.0);
    assert_eq!(baseline_of(view), Some(BASELINE + 40.0));
}

#[test]
fn sized_box_without_child_reports_none() {
    assert_eq!(baseline_of(SizedBox::<()>(Some(10.0), Some(10.0))), None);
}

#[test]
fn either_forwards_live_arm_only() {
    let left: Either<Probe, Probe> = Either::Left(probe());
    let right: Either<Probe, Probe> = Either::Right(plain());
    assert_eq!(baseline_of(left), Some(BASELINE));
    assert_eq!(baseline_of(right), None);

    let a: EitherOf3<Probe, Probe, Probe> = EitherOf3::A(plain());
    let c: EitherOf3<Probe, Probe, Probe> = EitherOf3::C(probe());
    assert_eq!(baseline_of(a), None);
    assert_eq!(baseline_of(c), Some(BASELINE));
}

#[test]
fn any_view_child_forwards_through_double_box() {
    let view = Padding::<(), _>(EdgeInsets::all(0.0), any::<(), _>(any::<(), _>(probe())));
    assert_eq!(baseline_of(view), Some(BASELINE));
}

#[test]
fn wrappers_report_none_for_a_plain_leaf() {
    assert_eq!(
        baseline_of(Padding::<(), _>(EdgeInsets::all(4.0), plain())),
        None
    );
    assert_eq!(baseline_of(semantics::<(), _>(plain())), None);
    assert_eq!(baseline_of(container::<(), _>(plain())), None);
    assert_eq!(
        baseline_of(Align::<(), _>(Alignment::CENTER, plain())),
        None
    );
}

/// Widgets that host a child (or children) yet deliberately report no
/// baseline, each with the reason forwarding would be wrong or impossible.
const NON_FORWARDERS: &[(&str, &str)] = &[
    (
        "PanZoomWidget",
        "transforms its child, and baseline_in_parent ignores transforms",
    ),
    (
        "ItemStripWidget",
        "hosts many children; no single child owns the baseline",
    ),
    (
        "StripSliverWidget",
        "hosts many children; no single child owns the baseline",
    ),
    (
        "PatternSwitcherWidget",
        "switches between pages; the active page is not a text line",
    ),
    (
        "CardSwitcherWidget",
        "switches between pages; the active page is not a text line",
    ),
    (
        "PresenceWidget",
        "keeps a child through an exit animation, so it may be gone or stale",
    ),
    (
        "OverlayPortalWidget",
        "its content is shown in an overlay, not in its own box",
    ),
    ("PlatformViewWidget", "has no child pod to forward from"),
    (
        "SemanticsLabelWidget",
        "annotates accessibility only and does not take part in layout",
    ),
];

#[test]
fn non_forwarders_are_named_with_a_reason() {
    assert_eq!(NON_FORWARDERS.len(), 9);
    for (name, reason) in NON_FORWARDERS {
        assert!(name.ends_with("Widget"), "{name} must name a widget type");
        assert!(!reason.is_empty(), "{name} needs a reason");
    }
}

#[test]
fn pan_zoom_reports_none_for_a_baseline_child() {
    assert_eq!(baseline_of(pan_zoom::<(), _>(plain())), None);
    assert_eq!(baseline_of(pan_zoom::<(), _>(probe())), None);
}
