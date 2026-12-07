//! The "Sheet" section: a resting bottom sheet driven by
//! [`DetentController`], the phone feel check for its drag, release and
//! settle conventions.
//!
//! The page itself is an explainer and an "Open resting sheet" button. The
//! sheet lives on a full-screen route pushed through `state.nav` ([`demo`]),
//! because every section page sits inside the shell's vertical `scroll_view`,
//! which takes a vertical drag at touch slop before a child widget can keep it.
//!
//! The route paints background content, a control strip (rubber band, floor,
//! projected release, a mid-drag detent swap, Low / Mid / Full buttons, Back)
//! and the sheet. The sheet never dismisses and has no scrim: it rests on one
//! of three detents (a quarter, 60 % and all of its extent) and moves only by
//! its grab handle. The handle is one adjustable accessibility node whose
//! Increment and Decrement actions animate to the next or previous detent.
//!
//! Clocks: the release velocity is measured on the raw input clock
//! ([`EventCtx::input_time`]); only [`DetentController::advance`] reads the
//! paint context's frame time, and only while a settle runs.

use std::time::Duration;

use frust::authoring::{
    Action, BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, Point, PointerButton, PointerEvent, PointerPhase, Role, SemanticsCtx,
    Size, View, Widget, request_repaint,
};
use frust::input::{TOUCH_SLOP, VelocityTracker};
use frust::motion::{
    DetentController, DetentRules, DetentTarget, Detents, DismissPolicy, Floor, Overdrag,
    ReleaseTargeting,
};
use frust::{
    ButtonStyle, Color, Component, EdgeInsets, FrameTime, NavigatorController, Padding, SpringDesc,
    Theme, button, checkbox, colored_box, column, row, safe_area, stack, text, use_context,
};

use crate::PlaygroundState;

/// The authored detents, as fractions of the sheet's extent.
const DETENTS: [f64; 3] = [0.25, 0.6, 1.0];

/// The set the mid-drag swap alternates with [`DETENTS`]: Full removed.
const SHORT_DETENTS: [f64; 2] = [0.25, 0.6];

/// The names of [`DETENTS`], in order: button labels and the handle's value.
const DETENT_NAMES: [&str; 3] = ["Low", "Mid", "Full"];

/// The band above the sheet at Full, in logical px: a pull past Full shows
/// in it, and the background content stays reachable there.
pub const TOP_GAP: f64 = 48.0;

/// The grab handle's hit box: the sheet's full width by this height.
const HANDLE_HIT: f64 = 48.0;

/// The handle's painted pill.
const PILL: Size = Size::new(36.0, 4.0);

/// Larger than any viewport, so [`BoxConstraints::constrain`] clamps the
/// sheet to the space it is given.
const FILL: f64 = 1.0e7;

/// The sheet body's top corner radius.
const SHEET_RADIUS: f64 = 16.0;

/// How often, in frame time, the swap toggle replaces the detents while a
/// drag is open.
const SWAP_INTERVAL: Duration = Duration::from_secs(2);

/// The sheet closes toward growing y: a downward drag lowers progress.
const CLOSE_SIGN: f64 = 1.0;

/// The settle spring: critically damped (`damping_ratio` 1), so a release
/// lands without overshoot, in about a third of a second (natural frequency
/// 20 rad/s).
const SHEET_SPRING: SpringDesc = SpringDesc {
    mass: 1.0,
    stiffness: 400.0,
    damping_ratio: 1.0,
};

/// The section page: what the sheet demonstrates, and the button that pushes it.
pub fn page(state: &PlaygroundState) -> impl View<PlaygroundState> + use<> {
    let theme = use_context::<Theme>().unwrap_or_else(Theme::neutral);
    let accent = theme.scheme().primary;
    let muted = theme.scheme().on_surface_variant;
    let nav = state.nav.clone();
    column::<PlaygroundState>()
        .gap(8.0)
        .child(text("Resting sheet").size(14.0).color(accent))
        .child(
            text(
                "A bottom sheet on three detents (Low, Mid, Full) that never dismisses. Drag it \
                 by its handle; a release springs to a detent picked from where it was let go \
                 and how fast it was moving.",
            )
            .size(12.0)
            .color(muted),
        )
        .child(
            text(
                "It opens on a full-screen route: a page here scrolls vertically, which would \
                 take the drag first.",
            )
            .size(11.0)
            .color(muted),
        )
        .child(
            button("Open resting sheet", move |_state: &mut PlaygroundState| {
                let host = nav.clone();
                nav.push(move || demo(host.clone()));
            })
            .style(ButtonStyle::Primary)
            .small(),
        )
}

/// The pushed route: background content, the control strip and the sheet.
pub fn demo(nav: NavigatorController<PlaygroundState>) -> impl View<PlaygroundState> {
    frust::component(SheetDemo { nav })
}

/// The route's [`Component`]: it owns the control strip's choices.
struct SheetDemo {
    nav: NavigatorController<PlaygroundState>,
}

/// The control strip's choices, read into the sheet's view each build.
struct SheetDemoState {
    rubber_band: bool,
    floor: bool,
    projected: bool,
    swap: bool,
    /// The last detent button pressed, with a press count so pressing the
    /// same button twice animates twice.
    goto: Option<(u64, usize)>,
}

impl SheetDemoState {
    fn rules(&self) -> DetentRules {
        DetentRules::new()
            .with_floor(if self.floor {
                Floor::LowestDetent
            } else {
                Floor::Closed
            })
            .with_overdrag(if self.rubber_band {
                Overdrag::RubberBand
            } else {
                Overdrag::Clamp
            })
            .with_targeting(if self.projected {
                ReleaseTargeting::projected()
            } else {
                ReleaseTargeting::Adjacent
            })
    }

    fn press(&mut self, index: usize) {
        let count = self.goto.map_or(0, |(count, _)| count) + 1;
        self.goto = Some((count, index));
    }
}

impl Component for SheetDemo {
    type State = SheetDemoState;

    fn init(&self) -> SheetDemoState {
        SheetDemoState {
            rubber_band: true,
            floor: true,
            projected: true,
            swap: false,
            goto: None,
        }
    }

    fn build(&self, state: &mut SheetDemoState) -> impl View<SheetDemoState> {
        let theme = use_context::<Theme>().unwrap_or_else(Theme::neutral);
        let scheme = theme.scheme();
        let nav = self.nav.clone();
        let detent_button = |index: usize| {
            button(DETENT_NAMES[index], move |state: &mut SheetDemoState| {
                state.press(index);
            })
            .style(ButtonStyle::Secondary)
            .small()
        };
        let controls = column::<SheetDemoState>()
            .gap(4.0)
            .child(
                row::<SheetDemoState>()
                    .gap(12.0)
                    .child(
                        button("Back", move |_state: &mut SheetDemoState| nav.pop())
                            .style(ButtonStyle::Secondary)
                            .small(),
                    )
                    .child(text("Resting sheet").size(14.0).color(scheme.primary)),
            )
            .child(checkbox(
                state.rubber_band,
                "Rubber band",
                |state: &mut SheetDemoState, on| state.rubber_band = on,
            ))
            .child(checkbox(
                state.floor,
                "Floor at Low",
                |state: &mut SheetDemoState, on| state.floor = on,
            ))
            .child(checkbox(
                state.projected,
                "Projected release",
                |state: &mut SheetDemoState, on| state.projected = on,
            ))
            .child(checkbox(
                state.swap,
                "Swap detent set while dragging",
                |state: &mut SheetDemoState, on| state.swap = on,
            ))
            .child(
                row::<SheetDemoState>()
                    .gap(8.0)
                    .child(detent_button(0))
                    .child(detent_button(1))
                    .child(detent_button(2)),
            );
        let backdrop = Padding(
            EdgeInsets::all(16.0),
            column::<SheetDemoState>()
                .gap(6.0)
                .child(
                    text("Background content")
                        .size(13.0)
                        .color(scheme.on_surface),
                )
                .child(
                    text(
                        "The sheet has no scrim: this text stays visible above it. The marks \
                         on the right edge show where the sheet's top rests at each detent.",
                    )
                    .size(11.0)
                    .color(scheme.on_surface_variant),
                ),
        );
        let sheet = RestingSheet {
            rules: state.rules(),
            swap: state.swap,
            goto: state.goto,
        };
        stack::<SheetDemoState>()
            .child(colored_box().fill(scheme.surface).expand())
            .child(safe_area(
                column::<SheetDemoState>()
                    .child(Padding(EdgeInsets::all(12.0), controls))
                    .flex(1, stack::<SheetDemoState>().child(backdrop).child(sheet)),
            ))
    }
}

/// The sheet's view: the rules and toggles it runs under, and the last
/// detent button pressed.
struct RestingSheet {
    rules: DetentRules,
    swap: bool,
    goto: Option<(u64, usize)>,
}

impl<State: 'static> View<State> for RestingSheet {
    type Element = RestingSheetWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> RestingSheetWidget {
        RestingSheetWidget {
            controller: DetentController::new(Detents::new(&DETENTS), 0.0).with_rules(self.rules),
            tracker: VelocityTracker::new(),
            gesture: None,
            swap: self.swap,
            swapped: false,
            swap_anchor: None,
            placed: false,
            painted_value: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut RestingSheetWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if self.rules != prev.rules {
            element.controller.set_rules(self.rules);
            flags = ChangeFlags::PAINT;
        }
        if self.swap != prev.swap {
            element.swap = self.swap;
            element.restore_detents();
            flags = ChangeFlags::PAINT;
        }
        if self.goto != prev.goto {
            if let Some((_, index)) = self.goto {
                element
                    .controller
                    .animate_to(DetentTarget::Index(index), SHEET_SPRING);
            }
            flags = ChangeFlags::PAINT;
        }
        flags
    }
}

/// An open press on the handle: where it went down, and whether it has
/// passed [`TOUCH_SLOP`] and become a drag.
struct Gesture {
    start_y: f64,
    moved: bool,
}

/// The retained sheet: a [`DetentController`] over the widget's height less
/// [`TOP_GAP`], bottom-anchored.
struct RestingSheetWidget {
    controller: DetentController,
    tracker: VelocityTracker,
    gesture: Option<Gesture>,
    swap: bool,
    /// Whether [`SHORT_DETENTS`] is the live set.
    swapped: bool,
    /// Frame time of the last swap, or of the first paint of this drag.
    swap_anchor: Option<FrameTime>,
    /// Whether the first layout has put the sheet on its lowest detent.
    placed: bool,
    /// The handle's value as last painted; a change republishes semantics.
    painted_value: Option<&'static str>,
}

impl RestingSheetWidget {
    /// The sheet's top edge in local coordinates.
    fn top(&self) -> f64 {
        TOP_GAP + (1.0 - self.controller.progress()) * self.controller.extent()
    }

    fn on_handle(&self, y: f64) -> bool {
        let top = self.top();
        (top..=top + HANDLE_HIT).contains(&y)
    }

    /// The name of the detent nearest the sheet.
    fn value(&self) -> &'static str {
        let progress = self.controller.progress();
        let nearest = DETENTS
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - progress).abs().total_cmp(&(*b - progress).abs()))
            .map_or(0, |(index, _)| index);
        DETENT_NAMES[nearest]
    }

    /// The next live detent above (`up`) or below the sheet, as an index
    /// into the live set.
    fn neighbour(&self, up: bool) -> Option<usize> {
        let progress = self.controller.progress();
        let points = self.controller.detents().points();
        let mut indices = 0..points.len();
        if up {
            indices.find(|&i| points[i] > progress + 1e-3)
        } else {
            indices.rev().find(|&i| points[i] < progress - 1e-3)
        }
    }

    /// Put [`DETENTS`] back after a swap.
    fn restore_detents(&mut self) {
        self.swap_anchor = None;
        if self.swapped {
            self.swapped = false;
            self.controller
                .set_detents(Detents::new(&DETENTS), SHEET_SPRING);
        }
    }

    /// Alternate the detent set every [`SWAP_INTERVAL`] of an open drag;
    /// `true` while it needs frames to keep counting.
    fn run_swap(&mut self, now: FrameTime) -> bool {
        if !self.swap || !self.controller.is_dragging() {
            self.swap_anchor = None;
            return false;
        }
        let anchor = *self.swap_anchor.get_or_insert(now);
        if now.saturating_sub(anchor) >= SWAP_INTERVAL {
            self.swapped = !self.swapped;
            let points: &[f64] = if self.swapped {
                &SHORT_DETENTS
            } else {
                &DETENTS
            };
            self.controller
                .set_detents(Detents::new(points), SHEET_SPRING);
            self.swap_anchor = Some(now);
        }
        true
    }

    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        let y = p.position.y;
        let now_ms = ctx.input_time().as_secs_f64() * 1000.0;
        match p.phase {
            PointerPhase::Down => {
                if p.button != PointerButton::Primary || !self.on_handle(y) {
                    // The body swallows its own presses; above it they reach
                    // the content behind.
                    return if y >= self.top() {
                        EventResult::Handled
                    } else {
                        EventResult::Ignored
                    };
                }
                ctx.capture_pointer();
                self.controller.begin_drag();
                self.tracker.clear();
                self.tracker.record(now_ms, y);
                self.gesture = Some(Gesture {
                    start_y: y,
                    moved: false,
                });
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                let Some(gesture) = &mut self.gesture else {
                    return EventResult::Ignored;
                };
                self.tracker.record(now_ms, y);
                let delta = y - gesture.start_y;
                gesture.moved |= delta.abs() > TOUCH_SLOP;
                if gesture.moved {
                    self.controller.drag_by(delta, CLOSE_SIGN);
                    ctx.request_redraw();
                }
                EventResult::Handled
            }
            PointerPhase::Up | PointerPhase::Cancel => {
                let Some(gesture) = self.gesture.take() else {
                    return EventResult::Ignored;
                };
                let velocity = if p.phase == PointerPhase::Up {
                    self.tracker.record(now_ms, y);
                    if gesture.moved {
                        self.controller.drag_by(y - gesture.start_y, CLOSE_SIGN);
                    }
                    self.tracker.velocity()
                } else {
                    0.0
                };
                self.controller.release(
                    velocity,
                    CLOSE_SIGN,
                    DismissPolicy::SpringBack,
                    SHEET_SPRING,
                );
                // The release picked its target from the live set; the swap
                // lasts only while the finger is down.
                self.restore_detents();
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }
}

/// The theme colours the sheet paints with.
struct Palette {
    sheet: Color,
    pill: Color,
    mark: Color,
}

impl Palette {
    fn of(theme: &Theme) -> Self {
        let scheme = theme.scheme();
        Palette {
            sheet: scheme.surface_container_high,
            pill: scheme.on_surface_variant,
            mark: scheme.outline,
        }
    }
}

impl Widget for RestingSheetWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = bc.constrain(Size::new(FILL, FILL));
        let extent = (size.height - TOP_GAP).max(0.0);
        // Mid-drag this keeps the sheet's pixel height, so a rotation leaves
        // it under the finger.
        self.controller.set_extent(extent);
        if !self.placed && extent > 0.0 {
            self.placed = true;
            let lowest = self.controller.detents().lowest(extent);
            self.controller.jump_to(lowest);
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let (reduce_motion, palette) = match Theme::from_paint_ctx(ctx) {
            Some(theme) => (theme.motion.reduce_motion, Palette::of(theme)),
            None => (false, Palette::of(&Theme::neutral())),
        };
        self.controller.set_reduce_motion(reduce_motion);
        let now = ctx.frame_time();
        let mut frame = self.run_swap(now);
        if self.controller.is_settling() {
            frame |= self.controller.advance(now);
        }
        if frame {
            ctx.request_frame();
        }

        let origin = ctx.origin();
        let size = ctx.size();
        let top = origin.y + self.top();
        scene.push_clip(origin, size);
        // Taller than the space below its top by a radius, so the clip hides
        // the bottom corners and no gap shows under an over-pulled sheet.
        scene.fill_rounded_rect(
            Point::new(origin.x, top),
            Size::new(size.width, (origin.y + size.height - top) + SHEET_RADIUS),
            SHEET_RADIUS,
            palette.sheet,
        );
        scene.fill_rounded_rect(
            Point::new(
                origin.x + (size.width - PILL.width) / 2.0,
                top + (HANDLE_HIT - PILL.height) / 2.0,
            ),
            PILL,
            PILL.height / 2.0,
            palette.pill,
        );
        let extent = self.controller.extent();
        for point in self.controller.detents().points() {
            let y = origin.y + TOP_GAP + (1.0 - point) * extent;
            let right = origin.x + size.width - 8.0;
            scene.stroke_line(
                Point::new(right - 16.0, y),
                Point::new(right, y),
                2.0,
                palette.mark,
            );
        }
        scene.pop_clip();

        // Semantics publish only when something asks for them: a new value
        // under the handle does. Its bounds at rest are published by the
        // controller's own refresh request, not by this one.
        let value = self.value();
        if self
            .painted_value
            .replace(value)
            .is_some_and(|v| v != value)
        {
            request_repaint();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Semantics(action) => {
                if ctx.semantics_slot() != Some(0) {
                    return EventResult::Ignored;
                }
                let up = match action.action {
                    Action::Increment => true,
                    Action::Decrement => false,
                    _ => return EventResult::Ignored,
                };
                if let Some(index) = self.neighbour(up) {
                    self.controller
                        .animate_to(DetentTarget::Index(index), SHEET_SPRING);
                    ctx.request_redraw();
                }
                EventResult::Handled
            }
            InputEvent::Pointer(p) => self.pointer(ctx, p),
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let origin = ctx.origin();
        let width = ctx.size().width;
        let top = origin.y + self.top();
        ctx.push_node(Role::Slider, |node| {
            node.set_label("Sheet handle");
            node.set_value(self.value());
            node.set_bounds(frust::accesskit::Rect {
                x0: origin.x,
                y0: top,
                x1: origin.x + width,
                y1: top + HANDLE_HIT,
            });
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
        });
    }
}
