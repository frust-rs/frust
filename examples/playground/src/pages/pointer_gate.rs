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
//! 4. **Pen area.** A 240 by 160 canvas with `on_contact`. Each contact
//!    reports its tool, pressure and tilt: the `Tool readout`, `Pressure
//!    readout`, `Tilt readout` and `Pointer readout` show the most recent
//!    contact that went down, and the other contacts do not change them. The
//!    `Contact history` keeps the last ten events of every contact, newest
//!    first, so a stroke's pressure can be read after lifting. While the shown
//!    contact is down, a dot at it grows with pressure and a line points in its
//!    tilt orientation. "Clear pen readout" empties these readouts. The canvas
//!    does not opt into other contacts (`EventCtx::capture_contacts`), so
//!    while one contact is down a second one does not reach it: a palm that
//!    lands before the pen keeps the pen from being read.
//!
//! Controls are found by label: `Reset`, `Rotation readout`, `Scale readout`,
//! `Phase readout`, `Drag area`, `Rotation square`, the four
//! `Resize handle ...` labels, `Pen area`, `Tool readout`, `Pressure
//! readout`, `Tilt readout`, `Pointer readout`, `Contact history` and
//! `Clear pen readout`.

use frust::authoring::{PaintCtx, PaintScene, PointerPhase};
use frust::kurbo::{Point, Size, Vec2};
use frust::{
    ButtonStyle, CanvasContact, Color, Component, CrossAxisAlignment, CursorIcon,
    DragUpdateDetails, EdgeInsets, GestureDetector, Padding, PenTilt, PointerDetails, PointerId,
    PointerSource, PointerTool, ScaleEvent, ScalePhase, SizedBox, Theme, View, button, canvas,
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

/// The pen area's size, logical px (at least 240 by 160).
const PEN_W: f64 = 240.0;
const PEN_H: f64 = 160.0;

/// How many contact events the history keeps.
const HISTORY: usize = 10;

/// The contact dot's radius when no pressure is reported, logical px.
const DOT_FIXED: f64 = 12.0;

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
    /// The most recent contact that went down on the pen area, if any.
    contact: Option<Contact>,
    /// The last [`HISTORY`] contact events as text lines, newest first.
    history: Vec<String>,
    /// Bumped on every change to the pen area, so its canvas repaints.
    revision: u64,
}

/// The contact the pen area's readouts and dot show.
#[derive(Clone, Copy)]
struct Contact {
    /// Which contact it is.
    pointer: PointerId,
    /// Where it is, in the pen area's local space, logical px.
    position: Point,
    /// Its tool, pressure and tilt.
    details: PointerDetails,
    /// Whether it is touching: from its `Down` until its own `Up` or `Cancel`.
    down: bool,
}

impl PointerState {
    /// Fold one contact event from the pen area into the readouts.
    ///
    /// A `Down` makes its contact the shown one. After that only events with
    /// the same pointer id change the readouts and the dot, so a second
    /// contact (a resting palm) cannot lift the shown one. Every event goes
    /// into the history.
    fn record_contact(
        &mut self,
        pointer: PointerId,
        phase: PointerPhase,
        position: Point,
        details: PointerDetails,
    ) {
        let down = match (phase, self.contact) {
            (PointerPhase::Down, _) => Some(true),
            (_, Some(shown)) if shown.pointer == pointer => {
                Some(phase == PointerPhase::Move && shown.down)
            }
            _ => None,
        };
        if let Some(down) = down {
            self.contact = Some(Contact {
                pointer,
                position,
                details,
                down,
            });
        }
        let line = format!(
            "{:?}, {}, pressure {}",
            phase,
            tool_text(details.tool),
            pressure_value(details.pressure),
        );
        self.history.insert(0, line);
        self.history.truncate(HISTORY);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Empty the pen area's readouts and history.
    fn clear_pen(&mut self) {
        self.contact = None;
        self.history.clear();
        self.revision = self.revision.wrapping_add(1);
    }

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
            contact: None,
            history: Vec::new(),
            revision: 0,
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

        // The fourth part: the pen area and its readouts.
        let live = state.contact.filter(|c| c.down);
        let pen = semantics(
            canvas(
                move |scene: &mut dyn PaintScene, _size: Size, _ctx: &PaintCtx| {
                    scene.fill_rect(Point::ZERO, Size::new(PEN_W, PEN_H), area_fill);
                    paint_contact(scene, live, accent, handle_ink);
                },
            )
            .size(Size::new(PEN_W, PEN_H))
            .repaint_key(state.revision)
            .on_contact(|state: &mut PointerState, contact: CanvasContact| {
                let CanvasContact {
                    event,
                    pointer_id,
                    details,
                    ..
                } = contact;
                state.record_contact(pointer_id, event.phase, event.position, details);
            }),
        )
        .label("Pen area");

        let tool = state.contact.map(|c| tool_text(c.details.tool));
        let pressure = state.contact.map(|c| pressure_value(c.details.pressure));
        let tilt = state.contact.map(|c| tilt_value(c.details.tilt));
        let pointer = state.contact.map(|c| pointer_text(c.pointer));
        let history = if state.history.is_empty() {
            "none".to_string()
        } else {
            state.history.join("\n")
        };
        let lines: Vec<_> = state
            .history
            .iter()
            .map(|line| text(line.clone()).size(12.0).color(muted))
            .collect();

        let pen_part = column::<PointerState>()
            .cross_axis(CrossAxisAlignment::Start)
            .gap(8.0)
            .child(text("Pen").size(13.0).color(accent))
            .child(
                text(
                    "Touch or draw in the pen area. The readouts show the tool, pressure and \
                     tilt of the most recent contact that went down; the history keeps the last ten \
                     events. A second contact is not read while one is down, so keep your palm \
                     off the area.",
                )
                .size(11.0)
                .color(muted),
            )
            .child(pen)
            .child(readout(
                "Tool readout",
                format!("Tool: {}", tool.unwrap_or("none")),
            ))
            .child(readout(
                "Pressure readout",
                format!(
                    "Pressure: {}",
                    pressure.unwrap_or_else(|| "none".to_string())
                ),
            ))
            .child(readout(
                "Tilt readout",
                format!("Tilt: {}", tilt.unwrap_or_else(|| "none".to_string())),
            ))
            .child(readout(
                "Pointer readout",
                format!("Pointer: {}", pointer.unwrap_or_else(|| "none".to_string())),
            ))
            .child(
                semantics(
                    column::<PointerState>()
                        .cross_axis(CrossAxisAlignment::Start)
                        .gap(2.0)
                        .children(lines),
                )
                .label("Contact history")
                .value(history),
            )
            .child(
                button("Clear pen readout", |state: &mut PointerState| {
                    state.clear_pen()
                })
                .style(ButtonStyle::Secondary),
            );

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
                )
                .child(pen_part),
        )
    }
}

/// The tool's name as the readouts show it.
fn tool_text(tool: PointerTool) -> &'static str {
    match tool {
        PointerTool::Finger => "Finger",
        PointerTool::Pen => "Pen",
        PointerTool::Eraser => "Eraser",
        PointerTool::Mouse => "Mouse",
        _ => "Unknown",
    }
}

/// The pressure as two decimals, or `none` when no pressure is reported.
fn pressure_value(pressure: Option<f32>) -> String {
    match pressure {
        Some(p) => format!("{p:.2}"),
        None => "none".to_string(),
    }
}

/// The tilt and orientation in degrees with one decimal, or `none`.
fn tilt_value(tilt: Option<PenTilt>) -> String {
    match tilt {
        Some(tilt) => format!(
            "{:.1} deg, orientation {:.1} deg",
            tilt.tilt.to_degrees(),
            tilt.orientation.to_degrees(),
        ),
        None => "none".to_string(),
    }
}

/// The contact's source and slot, for example `Touch 0`.
fn pointer_text(pointer: PointerId) -> String {
    let source = match pointer.source {
        PointerSource::Mouse => "Mouse",
        PointerSource::Touch => "Touch",
    };
    format!("{source} {}", pointer.slot)
}

/// The contact dot and tilt line, while a contact is down: the dot's radius
/// grows with pressure, and the line points in the orientation (0 up the
/// screen, positive clockwise) with a length that grows with tilt.
fn paint_contact(scene: &mut dyn PaintScene, live: Option<Contact>, ink: Color, line: Color) {
    let Some(contact) = live else {
        return;
    };
    let at = contact.position;
    let radius = match contact.details.pressure {
        Some(p) => 6.0 + 24.0 * f64::from(p),
        None => DOT_FIXED,
    };
    scene.fill_rounded_rect(
        Point::new(at.x - radius, at.y - radius),
        Size::new(radius * 2.0, radius * 2.0),
        radius,
        ink,
    );
    if let Some(tilt) = contact.details.tilt {
        let theta = f64::from(tilt.orientation);
        let lean = (f64::from(tilt.tilt) / std::f64::consts::FRAC_PI_2).clamp(0.0, 1.0);
        let len = 24.0 + 40.0 * lean;
        let tip = Point::new(at.x + len * theta.sin(), at.y - len * theta.cos());
        scene.stroke_line(at, tip, 3.0, line);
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

    /// A page mounted at the phone size: its owner (kept alive by the
    /// caller), root, state and text context.
    fn mounted() -> (Owner, Root, PlaygroundState, TextContext) {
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
        (owner, root, state, tcx)
    }

    /// Deliver `event` to the page, then rebuild and lay it out again.
    fn send(
        root: &mut Root,
        state: &mut PlaygroundState,
        tcx: &mut TextContext,
        event: InputEvent,
    ) {
        root.event(state, &event);
        frame(root, state, tcx);
    }

    /// A detailed contact on touch slot `slot` at `at`.
    fn contact(slot: u32, phase: PointerPhase, at: Point, details: PointerDetails) -> InputEvent {
        InputEvent::PointerContactDetailed {
            pointer_id: PointerId::touch(slot),
            event: PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            },
            details,
        }
    }

    #[test]
    fn a_pen_contact_shows_its_tool_and_pressure() {
        let (_owner, mut root, mut state, mut tcx) = mounted();
        let (_, at) = node(&root, "Pen area");
        let pen = PointerDetails::new(PointerTool::Pen).with_pressure(0.42);
        send(
            &mut root,
            &mut state,
            &mut tcx,
            contact(0, PointerPhase::Down, at, pen),
        );

        let value = |label: &str| node(&root, label).0;
        assert_eq!(value("Tool readout").as_deref(), Some("Tool: Pen"));
        assert_eq!(value("Pressure readout").as_deref(), Some("Pressure: 0.42"));
        assert_eq!(value("Tilt readout").as_deref(), Some("Tilt: none"));
        assert_eq!(
            value("Pointer readout").as_deref(),
            Some("Pointer: Touch 0")
        );
        assert_eq!(
            value("Contact history").as_deref(),
            Some("Down, Pen, pressure 0.42")
        );
    }

    #[test]
    fn a_finger_contact_shows_finger_and_no_pressure() {
        let (_owner, mut root, mut state, mut tcx) = mounted();
        let (_, at) = node(&root, "Pen area");
        let finger = PointerDetails::new(PointerTool::Finger);
        send(
            &mut root,
            &mut state,
            &mut tcx,
            contact(0, PointerPhase::Down, at, finger),
        );

        let value = |label: &str| node(&root, label).0;
        assert_eq!(value("Tool readout").as_deref(), Some("Tool: Finger"));
        assert_eq!(value("Pressure readout").as_deref(), Some("Pressure: none"));
        assert_eq!(
            value("Contact history").as_deref(),
            Some("Down, Finger, pressure none")
        );
    }

    #[test]
    fn another_contact_does_not_take_over_or_lift_the_shown_one() {
        let mut state = PointerPage.init();
        let finger = PointerDetails::new(PointerTool::Finger);
        let pen = PointerDetails::new(PointerTool::Pen).with_pressure(0.5);
        let (palm, stylus) = (PointerId::touch(0), PointerId::touch(1));
        let shown = |state: &PointerState| {
            let c = state.contact.expect("a shown contact");
            (c.pointer, c.details.tool, c.position, c.down)
        };
        let at = Point::new(10.0, 20.0);
        let elsewhere = Point::new(90.0, 90.0);

        state.record_contact(palm, PointerPhase::Down, elsewhere, finger);
        state.record_contact(stylus, PointerPhase::Down, at, pen);
        let pen_down = (stylus, PointerTool::Pen, at, true);
        assert_eq!(shown(&state), pen_down);
        for phase in [PointerPhase::Move, PointerPhase::Cancel, PointerPhase::Up] {
            state.record_contact(palm, phase, elsewhere, finger);
            assert_eq!(shown(&state), pen_down, "after the palm's {phase:?}");
        }
        assert_eq!(state.history.len(), 5, "the history keeps every contact");

        state.record_contact(stylus, PointerPhase::Up, at, pen);
        assert_eq!(shown(&state), (stylus, PointerTool::Pen, at, false));
    }

    #[test]
    fn the_canvas_does_not_receive_a_second_contact() {
        let (_owner, mut root, mut state, mut tcx) = mounted();
        let (_, at) = node(&root, "Pen area");
        let finger = PointerDetails::new(PointerTool::Finger);
        let pen = PointerDetails::new(PointerTool::Pen).with_pressure(0.5);
        for (slot, details) in [(0, finger), (1, pen)] {
            let event = contact(slot, PointerPhase::Down, at, details);
            send(&mut root, &mut state, &mut tcx, event);
        }

        assert_eq!(
            node(&root, "Contact history").0.as_deref(),
            Some("Down, Finger, pressure none")
        );
    }

    #[test]
    fn a_pen_tilt_shows_in_degrees() {
        let (_owner, mut root, mut state, mut tcx) = mounted();
        let (_, at) = node(&root, "Pen area");
        let tilted = PointerDetails::new(PointerTool::Pen).with_tilt(PenTilt {
            tilt: std::f32::consts::FRAC_PI_4,
            orientation: std::f32::consts::FRAC_PI_2,
        });
        send(
            &mut root,
            &mut state,
            &mut tcx,
            contact(0, PointerPhase::Down, at, tilted),
        );

        let (tilt, _) = node(&root, "Tilt readout");
        assert_eq!(
            tilt.as_deref(),
            Some("Tilt: 45.0 deg, orientation 90.0 deg")
        );
    }

    #[test]
    fn clear_pen_readout_empties_the_pen_readouts() {
        let (_owner, mut root, mut state, mut tcx) = mounted();
        let (_, at) = node(&root, "Pen area");
        let pen = PointerDetails::new(PointerTool::Pen).with_pressure(0.42);
        send(
            &mut root,
            &mut state,
            &mut tcx,
            contact(0, PointerPhase::Down, at, pen),
        );
        send(
            &mut root,
            &mut state,
            &mut tcx,
            contact(0, PointerPhase::Up, at, pen),
        );
        assert_eq!(
            node(&root, "Contact history").0.as_deref(),
            Some("Up, Pen, pressure 0.42\nDown, Pen, pressure 0.42")
        );

        let (_, clear) = node(&root, "Clear pen readout");
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            send(
                &mut root,
                &mut state,
                &mut tcx,
                InputEvent::Pointer(PointerEvent {
                    phase,
                    position: clear,
                    button: PointerButton::Primary,
                }),
            );
        }

        let value = |label: &str| node(&root, label).0;
        assert_eq!(value("Tool readout").as_deref(), Some("Tool: none"));
        assert_eq!(value("Pressure readout").as_deref(), Some("Pressure: none"));
        assert_eq!(value("Tilt readout").as_deref(), Some("Tilt: none"));
        assert_eq!(value("Pointer readout").as_deref(), Some("Pointer: none"));
        assert_eq!(value("Contact history").as_deref(), Some("none"));
    }

    #[test]
    fn readout_texts_name_the_tool_pressure_tilt_and_pointer() {
        assert_eq!(tool_text(PointerTool::Eraser), "Eraser");
        assert_eq!(tool_text(PointerTool::Mouse), "Mouse");
        assert_eq!(pressure_value(Some(0.5)), "0.50");
        assert_eq!(pressure_value(None), "none");
        assert_eq!(tilt_value(None), "none");
        assert_eq!(
            tilt_value(Some(PenTilt {
                tilt: 0.0,
                orientation: 0.0,
            })),
            "0.0 deg, orientation 0.0 deg"
        );
        assert_eq!(pointer_text(PointerId::touch(2)), "Touch 2");
        assert_eq!(pointer_text(PointerId::MOUSE), "Mouse 0");
    }
}
