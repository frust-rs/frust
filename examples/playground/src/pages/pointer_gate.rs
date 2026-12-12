//! The "Pointer" section: the by-hand gate for the pointer features of this
//! plan, on a Mac and on a phone.
//!
//! Top to bottom:
//!
//! 1. **Diagonal resize cursors.** A 240 by 160 rectangle with a handle in
//!    each corner. The top-left and bottom-right handles show
//!    `CursorIcon::NwseResize`, the top-right and bottom-left ones
//!    `CursorIcon::NeswResize`; each is labelled with its shape name. Hover
//!    them with a mouse to see the cursor change.
//! 2. **Grab and Grabbing.** Inside the rectangle, a drag area shows
//!    `CursorIcon::Grab` on hover and `CursorIcon::Grabbing` while a pan is
//!    active (`GestureDetector::drag_cursor`). The pan moves a marker.
//! 3. **Rotation.** A square wrapped in `pinch_detector(..).rotation(true)`.
//!    Two fingers turning on it (or a trackpad rotate on macOS) accumulate
//!    `ScaleEvent::rotation_delta` (positive is clockwise on screen) and
//!    `scale_delta` into the readouts, and an arrow turns by the accumulated
//!    angle. "Reset" zeroes the readouts.
//!
//! Controls are found by label: `Reset`, `Rotation readout`, `Scale readout`,
//! `Phase readout`, `Drag area`, `Rotation square` and the four
//! `Resize handle ...` labels.

use frust::authoring::{PaintCtx, PaintScene};
use frust::kurbo::{Point, Size, Vec2};
use frust::{
    ButtonStyle, Color, Component, CrossAxisAlignment, CursorIcon, DragUpdateDetails, EdgeInsets,
    GestureDetector, Padding, ScaleEvent, ScalePhase, SizedBox, Theme, View, button, canvas,
    colored_box, column, mouse_region, pinch_detector, semantics, stack, text, use_context,
};

use crate::PlaygroundState;

/// The rectangle's size, logical px.
const RECT_W: f64 = 240.0;
const RECT_H: f64 = 160.0;

/// A corner handle's size, logical px (both sides at least 28).
const HANDLE_W: f64 = 44.0;
const HANDLE_H: f64 = 28.0;

/// The drag area inside the rectangle, between the handles.
const AREA_W: f64 = 136.0;
const AREA_H: f64 = 88.0;

/// The marker's side, logical px.
const MARKER: f64 = 18.0;

/// The rotation square's side, logical px.
const SQUARE: f64 = 240.0;

/// The section page: the Pointer component, mounted on the section body.
pub fn page(_state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    frust::component(PointerPage)
}

/// The page's [`Component`]: it owns the marker and the pinch readouts.
struct PointerPage;

/// What the page keeps between builds.
struct PointerState {
    /// The marker's offset inside the drag area, logical px.
    marker: Vec2,
    /// The accumulated rotation, radians, clockwise positive.
    rotation: f64,
    /// The accumulated scale, 1.0 at rest.
    scale: f64,
    /// The phase of the last scale event.
    phase: Option<ScalePhase>,
}

impl PointerState {
    /// Fold one scale event into the readouts.
    fn accumulate(&mut self, event: &ScaleEvent) {
        self.rotation += event.rotation_delta;
        self.scale *= event.scale_delta;
        self.phase = Some(event.phase);
    }

    /// Zero the readouts.
    fn reset(&mut self) {
        self.rotation = 0.0;
        self.scale = 1.0;
        self.phase = None;
    }

    /// Move the marker by `delta`, kept inside the drag area.
    fn drag(&mut self, delta: Vec2) {
        let x = (self.marker.x + delta.x).clamp(0.0, AREA_W - MARKER);
        let y = (self.marker.y + delta.y).clamp(0.0, AREA_H - MARKER);
        self.marker = Vec2::new(x, y);
    }

    /// The rotation readout text, degrees with one decimal.
    fn rotation_text(&self) -> String {
        format!("Rotation: {:.1} deg", self.rotation.to_degrees())
    }

    /// The scale readout text, two decimals.
    fn scale_text(&self) -> String {
        format!("Scale: {:.2}x", self.scale)
    }

    /// The phase readout text.
    fn phase_text(&self) -> String {
        match self.phase {
            None => "Phase: none".to_string(),
            Some(phase) => format!("Phase: {phase:?}"),
        }
    }
}

/// Insets of `left`, `top`, `right` and `bottom`.
fn inset(left: f64, top: f64, right: f64, bottom: f64) -> EdgeInsets {
    EdgeInsets {
        left,
        top,
        right,
        bottom,
    }
}

/// A readout line that publishes its text as a labelled node's value.
fn readout(label: &'static str, line: String) -> impl View<PointerState> {
    semantics(text(line.clone()).size(14.0))
        .label(label)
        .value(line)
}

impl Component for PointerPage {
    type State = PointerState;

    fn init(&self) -> PointerState {
        PointerState {
            marker: Vec2::ZERO,
            rotation: 0.0,
            scale: 1.0,
            phase: None,
        }
    }

    fn build(&self, state: &mut PointerState) -> impl View<PointerState> {
        let theme = use_context::<Theme>().unwrap_or_else(Theme::neutral);
        let scheme = theme.scheme();
        let accent = scheme.primary;
        let muted = scheme.on_surface_variant;
        let rect_fill = scheme.surface_container_high;
        let handle_fill = scheme.secondary_container;
        let handle_ink = scheme.on_secondary_container;
        let area_fill = scheme.tertiary_container;
        let marker_fill = scheme.primary;
        let square_fill = scheme.surface_container_high;
        let arrow_ink = scheme.primary;

        let handle =
            |name: &'static str, label: &'static str, icon: CursorIcon, left: f64, top: f64| {
                Padding(
                    inset(left, top, 0.0, 0.0),
                    semantics(
                        mouse_region(
                            colored_box()
                                .fill(handle_fill)
                                .size(HANDLE_W, HANDLE_H)
                                .child(Padding(
                                    inset(6.0, 7.0, 0.0, 0.0),
                                    text(name).size(11.0).color(handle_ink),
                                )),
                        )
                        .cursor(icon),
                    )
                    .label(label),
                )
            };

        let marker_at = state.marker;
        let area = semantics(
            mouse_region(
                GestureDetector(
                    stack::<PointerState>()
                        .child(colored_box().fill(area_fill).size(AREA_W, AREA_H))
                        .child(Padding(
                            inset(marker_at.x, marker_at.y, 0.0, 0.0),
                            colored_box().fill(marker_fill).size(MARKER, MARKER),
                        )),
                )
                .on_pan_update(|state: &mut PointerState, details: DragUpdateDetails| {
                    state.drag(details.delta);
                })
                .drag_cursor(CursorIcon::Grabbing),
            )
            .cursor(CursorIcon::Grab),
        )
        .label("Drag area");

        let rectangle = SizedBox::<PointerState>(Some(RECT_W), Some(RECT_H)).child(
            stack::<PointerState>()
                .child(colored_box().fill(rect_fill).size(RECT_W, RECT_H))
                .child(Padding(
                    inset((RECT_W - AREA_W) / 2.0, (RECT_H - AREA_H) / 2.0, 0.0, 0.0),
                    area,
                ))
                .child(handle(
                    "NWSE",
                    "Resize handle NWSE top left",
                    CursorIcon::NwseResize,
                    0.0,
                    0.0,
                ))
                .child(handle(
                    "NESW",
                    "Resize handle NESW top right",
                    CursorIcon::NeswResize,
                    RECT_W - HANDLE_W,
                    0.0,
                ))
                .child(handle(
                    "NESW",
                    "Resize handle NESW bottom left",
                    CursorIcon::NeswResize,
                    0.0,
                    RECT_H - HANDLE_H,
                ))
                .child(handle(
                    "NWSE",
                    "Resize handle NWSE bottom right",
                    CursorIcon::NwseResize,
                    RECT_W - HANDLE_W,
                    RECT_H - HANDLE_H,
                )),
        );

        let angle = state.rotation;
        let arrow = canvas(
            move |scene: &mut dyn PaintScene, size: Size, _ctx: &PaintCtx| {
                paint_arrow(scene, size, angle, arrow_ink);
            },
        )
        .size(Size::new(SQUARE, SQUARE))
        .repaint_key(angle.to_bits());
        let square = semantics(
            pinch_detector(
                stack::<PointerState>()
                    .child(colored_box().fill(square_fill).size(SQUARE, SQUARE))
                    .child(arrow),
            )
            .rotation(true)
            .on_scale(|state: &mut PointerState, event: ScaleEvent| {
                state.accumulate(&event);
            }),
        )
        .label("Rotation square");

        Padding(
            EdgeInsets::all(16.0),
            column::<PointerState>()
                .cross_axis(CrossAxisAlignment::Start)
                .gap(8.0)
                .child(text("Pointer").size(13.0).color(accent))
                .child(
                    text(
                        "Hover the corner handles for the diagonal resize cursors and the inner \
                         area for Grab, then drag it for Grabbing. Turn two fingers on the \
                         square (or rotate on a trackpad) to change the readouts.",
                    )
                    .size(11.0)
                    .color(muted),
                )
                .child(rectangle)
                .child(readout("Rotation readout", state.rotation_text()))
                .child(readout("Scale readout", state.scale_text()))
                .child(readout("Phase readout", state.phase_text()))
                .child(square)
                .child(
                    button("Reset", |state: &mut PointerState| state.reset())
                        .style(ButtonStyle::Secondary),
                ),
        )
    }
}

/// An arrow from the centre of `size`, pointing up at rest and turned
/// clockwise by `angle` radians.
fn paint_arrow(scene: &mut dyn PaintScene, size: Size, angle: f64, ink: Color) {
    let center = Point::new(size.width / 2.0, size.height / 2.0);
    let reach = size.width.min(size.height) * 0.4;
    let tip_of = |theta: f64, len: f64| {
        Point::new(center.x + len * theta.sin(), center.y - len * theta.cos())
    };
    let tip = tip_of(angle, reach);
    scene.stroke_line(center, tip, 4.0, ink);
    // The head: two short strokes back from the tip.
    let back = |side: f64| {
        let theta = angle + std::f64::consts::PI + side * 0.5;
        Point::new(tip.x + 18.0 * theta.sin(), tip.y - 18.0 * theta.cos())
    };
    scene.stroke_line(tip, back(1.0), 4.0, ink);
    scene.stroke_line(tip, back(-1.0), 4.0, ink);
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::sync::Arc;

    use frust::{Brightness, PointerId, provide_context};
    use frust_core::{InputEvent, PointerButton, PointerEvent, PointerPhase, RenderRoot};
    use frust_reactive::ReactiveRuntime;
    use frust_text::TextContext;
    use reactive_graph::owner::Owner;

    use super::*;

    const PHONE: Size = Size::new(390.0, 1400.0);

    type Root = RenderRoot<PlaygroundState, frust::ComponentView<PointerPage>>;

    /// The published node labelled `label`: its value and bounds centre.
    fn node(root: &Root, label: &str) -> (Option<String>, Point) {
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .unwrap_or_else(|| panic!("a node labelled {label}"));
        let b = node.bounds().expect("the node has bounds");
        (
            node.value().map(str::to_string),
            Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0),
        )
    }

    fn touch(slot: u32, phase: PointerPhase, at: Point) -> InputEvent {
        InputEvent::PointerContact {
            pointer_id: PointerId::touch(slot),
            event: PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            },
        }
    }

    fn frame(root: &mut Root, state: &mut PlaygroundState, tcx: &mut TextContext) {
        let mut build = |_: &mut PlaygroundState| frust::component(PointerPage);
        root.rebuild(&mut build, state);
        let tcx: &mut dyn Any = tcx;
        root.layout_with_text(PHONE, tcx);
    }

    #[test]
    fn accumulation_sums_rotation_and_multiplies_scale() {
        let mut state = PointerPage.init();
        for (rotation_delta, scale_delta) in [(0.1, 1.5), (0.2, 2.0)] {
            state.accumulate(&ScaleEvent {
                phase: ScalePhase::Update,
                scale_delta,
                focal: Point::ZERO,
                velocity: 0.0,
                rotation_delta,
            });
        }
        assert!((state.rotation - 0.3).abs() < 1e-12);
        assert!((state.scale - 3.0).abs() < 1e-12);
        assert_eq!(state.phase_text(), "Phase: Update");
        state.reset();
        assert_eq!(state.rotation_text(), "Rotation: 0.0 deg");
        assert_eq!(state.scale_text(), "Scale: 1.00x");
        assert_eq!(state.phase_text(), "Phase: none");
    }

    #[test]
    fn the_marker_stays_inside_the_drag_area() {
        let mut state = PointerPage.init();
        state.drag(Vec2::new(1000.0, -1000.0));
        assert_eq!(state.marker, Vec2::new(AREA_W - MARKER, 0.0));
    }

    #[test]
    fn two_touch_contacts_turning_change_the_rotation_readout_and_reset_zeroes_it() {
        let _ = ReactiveRuntime::init(Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let theme = Theme::builder(frust_material::baseline())
            .brightness(Brightness::Light)
            .build();
        provide_context(theme.clone());
        let mut state = PlaygroundState::new();
        let mut root: Root = RenderRoot::new();
        root.set_theme(Box::new(theme));
        let mut tcx = TextContext::new();
        frame(&mut root, &mut state, &mut tcx);

        let (value, center) = node(&root, "Rotation readout");
        assert_eq!(value.as_deref(), Some("Rotation: 0.0 deg"));
        let (_, square) = node(&root, "Rotation square");

        // Two contacts 100 px apart; the line turns 0.6 rad clockwise.
        let at = |theta: f64, side: f64| {
            Point::new(
                square.x + side * 50.0 * theta.cos(),
                square.y + side * 50.0 * theta.sin(),
            )
        };
        let mut send = |root: &mut Root, state: &mut PlaygroundState, event: InputEvent| {
            root.event(state, &event);
            frame(root, state, &mut tcx);
        };
        send(
            &mut root,
            &mut state,
            touch(0, PointerPhase::Down, at(0.0, -1.0)),
        );
        send(
            &mut root,
            &mut state,
            touch(1, PointerPhase::Down, at(0.0, 1.0)),
        );
        for step in 1..=12 {
            let theta = 0.05 * f64::from(step);
            send(
                &mut root,
                &mut state,
                touch(0, PointerPhase::Move, at(theta, -1.0)),
            );
            send(
                &mut root,
                &mut state,
                touch(1, PointerPhase::Move, at(theta, 1.0)),
            );
        }
        send(
            &mut root,
            &mut state,
            touch(1, PointerPhase::Up, at(0.6, 1.0)),
        );
        send(
            &mut root,
            &mut state,
            touch(0, PointerPhase::Up, at(0.6, -1.0)),
        );

        let (turned, _) = node(&root, "Rotation readout");
        let turned = turned.expect("the readout has a value");
        assert_ne!(turned, "Rotation: 0.0 deg", "turning changed the readout");
        assert!(
            turned.starts_with("Rotation: ") && !turned.starts_with("Rotation: -"),
            "clockwise is positive: {turned}"
        );

        let (_, reset) = node(&root, "Reset");
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            send(
                &mut root,
                &mut state,
                InputEvent::Pointer(PointerEvent {
                    phase,
                    position: reset,
                    button: PointerButton::Primary,
                }),
            );
        }
        let (zeroed, _) = node(&root, "Rotation readout");
        assert_eq!(zeroed.as_deref(), Some("Rotation: 0.0 deg"));
        let _ = center;
    }
}
