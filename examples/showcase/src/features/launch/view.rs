//! The launch screen: the design's animated shader, over it the wordmark, the
//! headline and two ways in, one of them through an email form.

use std::rc::Rc;
use std::time::Duration;

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsCtx, Widget, build_child, rebuild_child, route_event_single,
    teardown_child, visit_children,
};
use frust::kurbo::{Point, RoundedRect, Shape, Size};
use frust::peniko::Brush;
use frust::{
    Component, CrossAxisAlignment, Curve, EdgeInsets, FrameTime, Get, GetUntracked, KeyboardType,
    MotionExtras, Padding, RwSignal, Set, ShaderProgram, StrokedIconSource, Theme, View,
    colored_box, column, component, container, either, icon, icon_button, row, safe_area,
    semantics, shader_view, stack, text, text_input, use_context,
};

use crate::routing::AppNav;
use crate::theme::{self, TypeToken};
use crate::ui::icons;
use crate::ui::widgets::PillButton;

/// The label of the control on this screen's first view that enters the app.
/// However the screen looks, exactly one control carries it and a tap on it
/// calls [`AppNav::enter_app`]: the tests enter the app through it. The email
/// form's "Continue" enters the app too, under its own label.
pub const ENTER_LABEL: &str = "Continue with phone";

/// The background's fragment shader.
const SHADER: &str = include_str!("launch_shader.wgsl");
/// How long the shader's colour takes to rise out of black.
const OPENING: Duration = Duration::from_millis(2200);
/// The most one frame adds to the opening, so a slow first frame does not eat it.
const LONGEST_STEP: Duration = Duration::from_millis(50);
/// The shader time of the still picture under reduced motion. The shader adds
/// its own 1.5 s, which makes the design's 4.4.
const STILL_TIME: f32 = 2.9;

/// When the headline starts to arrive.
const HEADLINE_DELAY: Duration = Duration::from_millis(900);
/// When the buttons start to arrive.
const BUTTONS_DELAY: Duration = Duration::from_millis(1150);
/// How long an arrival takes, and how it eases.
const ARRIVAL: Duration = Duration::from_millis(800);
const ARRIVAL_CURVE: Curve = Curve::Cubic(0.2, 0.7, 0.2, 1.0);
/// How far below its place an arrival starts.
const ARRIVAL_RISE: f64 = 14.0;

const WORDMARK: TypeToken = TypeToken {
    weight: theme::SEMIBOLD,
    ..theme::DISC
};
/// The brand mark's disc, and the mark on it.
const MARK_DISC: f64 = 36.0;
const MARK_ICON: f64 = 22.0;
/// The space at both sides of the wordmark and the headline.
const TEXT_GUTTER: f64 = 24.0;
/// The status bar of the design's screen, the least the top inset counts for.
const LEAST_TOP: f64 = 44.0;
/// The space between the status bar and the wordmark.
const TOP_GAP: f64 = 16.0;
/// The space between the wordmark and the headline.
const HEADLINE_GAP: f64 = 36.0;
/// The space between two buttons, and under the last one: over the keyboard,
/// the home indicator, or [`LEAST_BOTTOM`] of nothing.
const BUTTON_GAP: f64 = 12.0;
const LEAST_BOTTOM: f64 = 20.0;
/// The space at both ends of the email field.
const FIELD_PADDING: f64 = 24.0;
/// How strongly the ink tints the white field behind selected text.
const SELECTION_ALPHA: f32 = 0.2;
/// The ring around the focused email field, and the space between the two.
const RING_WIDTH: f64 = 3.0;
const RING_GAP: f64 = 3.0;
/// The back chevron, a little heavier here than on the other screens.
const BACK: StrokedIconSource = StrokedIconSource {
    stroke_width: 2.0,
    ..icons::BACK
};

/// The first screen, on [`theme::LAUNCH_GROUND`]. Every way on ends in [`AppNav::enter_app`].
pub struct LaunchScreen {
    /// Enters the app.
    pub nav: AppNav,
}

/// What the launch screen keeps between builds.
pub struct LaunchState {
    /// Made once: a program made in `build` would be compiled on every build.
    program: ShaderProgram,
    /// How far the shader's colour has risen, 0 to 1. [`Opening`] writes it.
    open: RwSignal<f32>,
    /// Whether the email form stands in the buttons' place.
    by_email: RwSignal<bool>,
    address: RwSignal<String>,
}

impl Component for LaunchScreen {
    type State = LaunchState;

    fn init(&self) -> LaunchState {
        LaunchState {
            program: ShaderProgram::new(SHADER),
            open: RwSignal::new(0.0),
            by_email: RwSignal::new(false),
            address: RwSignal::new(String::new()),
        }
    }

    fn build(&self, state: &mut LaunchState) -> impl View<LaunchState> {
        let still = use_context::<Theme>().is_some_and(|theme| theme.motion.reduce_motion);
        let open = if still { 1.0 } else { state.open.get() };
        let (by_email, address) = (state.by_email, state.address);
        let line = f64::from(theme::ROW.line);
        let enter: Rc<dyn Fn()> = {
            let nav = self.nav.clone();
            Rc::new(move || nav.enter_app())
        };

        stack()
            .child(colored_box().fill(theme::LAUNCH_GROUND).expand())
            .child(
                shader_view(state.program.clone())
                    .unpaced(true)
                    .time(STILL_TIME)
                    .set_float(0, open),
            )
            .child(Opening { open: state.open })
            .child(
                safe_area(
                    column()
                        .cross_axis(CrossAxisAlignment::Start)
                        .flex(
                            1,
                            stack()
                                .child(IfRoom {
                                    child: Padding(
                                        EdgeInsets {
                                            top: TOP_GAP,
                                            bottom: BUTTON_GAP,
                                            ..EdgeInsets::all(TEXT_GUTTER)
                                        },
                                        row()
                                            .cross_axis(CrossAxisAlignment::Center)
                                            .gap(10.0)
                                            .child(
                                                container(
                                                    icon(icons::BRAND_MARK)
                                                        .size(MARK_ICON)
                                                        .color(theme::ON_LIGHT),
                                                )
                                                .size_centered(MARK_DISC, MARK_DISC)
                                                .fill(theme::TEXT)
                                                .radius(MARK_DISC / 2.0),
                                            )
                                            .child(
                                                text("Portfolio")
                                                    .style(WORDMARK.style(theme::TEXT)),
                                            ),
                                    ),
                                })
                                .child(Arrive {
                                    delay: HEADLINE_DELAY,
                                    child: IfRoom {
                                        child: Padding(
                                            EdgeInsets {
                                                top: TOP_GAP + MARK_DISC + HEADLINE_GAP,
                                                bottom: BUTTON_GAP,
                                                ..EdgeInsets::all(TEXT_GUTTER)
                                            },
                                            semantics(
                                                text("Everything\nyou own, in\none place.")
                                                    .style(theme::HEADLINE.style(theme::TEXT)),
                                            )
                                            .heading(1)
                                            .label("Everything you own, in one place."),
                                        ),
                                    },
                                }),
                        )
                        .child(Padding(
                            EdgeInsets {
                                top: 0.0,
                                bottom: BUTTON_GAP,
                                ..EdgeInsets::all(theme::GUTTER)
                            },
                            Arrive {
                                delay: BUTTONS_DELAY,
                                child: either(
                                    by_email.get(),
                                    || {
                                        column()
                                            .gap(BUTTON_GAP)
                                            .child(FocusRing {
                                                child: text_input(
                                                    address.get(),
                                                    move |_: &mut LaunchState, typed| {
                                                        address.set(typed);
                                                    },
                                                )
                                                .label("Email address")
                                                .placeholder("Email address")
                                                .placeholder_color(theme::PLACEHOLDER_ON_LIGHT)
                                                .keyboard_type(KeyboardType::Email)
                                                .autocorrect(false)
                                                .autocapitalize(false)
                                                .text_style(theme::ROW.style(theme::ON_LIGHT))
                                                .caret_color(theme::ON_LIGHT)
                                                .selection_color(
                                                    theme::ON_LIGHT.with_alpha(SELECTION_ALPHA),
                                                )
                                                .background(theme::TEXT)
                                                .border_width(0.0)
                                                .corner_radius(theme::LAUNCH_BUTTON / 2.0)
                                                .padding(
                                                    FIELD_PADDING,
                                                    (theme::LAUNCH_BUTTON - line) / 2.0,
                                                ),
                                            })
                                            .child(
                                                row()
                                                    .gap(BUTTON_GAP)
                                                    .child(
                                                        container(
                                                            icon_button(
                                                                BACK,
                                                                "Back",
                                                                move |_: &mut LaunchState| {
                                                                    by_email.set(false);
                                                                },
                                                            )
                                                            .ink(theme::TEXT)
                                                            .icon_size(24.0)
                                                            .slot_size(theme::LAUNCH_BUTTON),
                                                        )
                                                        .fill(theme::GROUND)
                                                        .radius(theme::LAUNCH_BUTTON / 2.0),
                                                    )
                                                    .flex(
                                                        1,
                                                        component(PillButton {
                                                            label: "Continue".to_string(),
                                                            height: theme::LAUNCH_BUTTON,
                                                            fill: theme::GROUND,
                                                            ink: theme::TEXT,
                                                            on_press: Rc::clone(&enter),
                                                        }),
                                                    ),
                                            )
                                    },
                                    || {
                                        column()
                                            .gap(BUTTON_GAP)
                                            .child(component(PillButton {
                                                label: ENTER_LABEL.to_string(),
                                                height: theme::LAUNCH_BUTTON,
                                                fill: theme::TEXT,
                                                ink: theme::ON_LIGHT,
                                                on_press: Rc::clone(&enter),
                                            }))
                                            .child(component(PillButton {
                                                label: "Continue with email".to_string(),
                                                height: theme::LAUNCH_BUTTON,
                                                fill: theme::GROUND,
                                                ink: theme::TEXT,
                                                on_press: Rc::new(move || by_email.set(true)),
                                            }))
                                    },
                                ),
                            },
                        )),
                )
                .keyboard(true)
                .minimum(EdgeInsets {
                    top: LEAST_TOP,
                    bottom: LEAST_BOTTOM,
                    ..EdgeInsets::all(0.0)
                }),
            )
    }
}

/// Draws nothing: raises `open` from 0 to 1 over [`OPENING`], one step a frame.
struct Opening {
    open: RwSignal<f32>,
}

struct OpeningWidget {
    open: RwSignal<f32>,
    age: Duration,
    last: Option<FrameTime>,
}

impl<State: 'static> View<State> for Opening {
    type Element = OpeningWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> OpeningWidget {
        OpeningWidget {
            open: self.open,
            age: Duration::ZERO,
            last: None,
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut OpeningWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for OpeningWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::ZERO)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        let now = ctx.frame_time();
        let step = now.saturating_sub(self.last.replace(now).unwrap_or(now));
        self.age += step.min(LONGEST_STEP);
        if Theme::from_paint_ctx(ctx).is_some_and(|theme| theme.motion.reduce_motion) {
            // Motion allowed again later finds the picture open.
            self.age = OPENING;
        }
        let left = 1.0 - (self.age.as_secs_f32() / OPENING.as_secs_f32()).min(1.0);
        let open = 1.0 - left.powi(3);
        // Only a change is written: each write asks for a build.
        if self.open.get_untracked() != open {
            self.open.set(open);
        }
        if left > 0.0 {
            ctx.request_frame();
        }
    }

    fn hit_test_self(&self) -> bool {
        false
    }
}

/// Fades `child` in while it rises [`ARRIVAL_RISE`] to its place, once, `delay`
/// after its first frame. Under reduced motion it is in place at once.
struct Arrive<V> {
    delay: Duration,
    child: V,
}

struct ArriveWidget {
    delay: Duration,
    start: Option<FrameTime>,
    child: ChildPod,
}

impl<State: 'static, V: View<State>> View<State> for Arrive<V> {
    type Element = ArriveWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ArriveWidget {
        ArriveWidget {
            delay: self.delay,
            start: None,
            child: build_child(&self.child, ctx),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ArriveWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.delay = self.delay;
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut ArriveWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for ArriveWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.child.layout_child(ctx, bc)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let now = ctx.frame_time();
        let age = now.saturating_sub(*self.start.get_or_insert(now));
        let progress = age.saturating_sub(self.delay).as_secs_f64() / ARRIVAL.as_secs_f64();
        let still = Theme::from_paint_ctx(ctx).is_some_and(|theme| theme.motion.reduce_motion);
        if still || progress >= 1.0 {
            self.child.set_origin(Point::ZERO);
            self.child.paint_child(ctx, scene);
            return;
        }
        let arrived = ARRIVAL_CURVE.transform(progress);
        let rise = Point::new(0.0, (1.0 - arrived) * ARRIVAL_RISE);
        self.child.set_origin(rise);
        // The layer clips, so it leaves room for a ring around a field at its edge.
        let room = RING_GAP + RING_WIDTH;
        let layer = (ctx.size().to_rect() + rise.to_vec2()).inflate(room, room);
        scene.push_layer(
            ctx.origin() + layer.origin().to_vec2(),
            layer.size(),
            arrived as f32,
        );
        self.child.paint_child(ctx, scene);
        scene.pop_layer();
        ctx.request_frame();
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    visit_children!(child);
}

/// Draws the design's ring around `child`, a pill, outside its box, while the
/// focus is in it. The ring takes no part in layout or in hit testing.
struct FocusRing<V> {
    child: V,
}

struct FocusRingWidget {
    child: ChildPod,
}

impl<State: 'static, V: View<State>> View<State> for FocusRing<V> {
    type Element = FocusRingWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> FocusRingWidget {
        FocusRingWidget {
            child: build_child(&self.child, ctx),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut FocusRingWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut FocusRingWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for FocusRingWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
        // The context answers for the path down to here, the child for the rest.
        if ctx.has_focus() && self.child.holds_live_focus() {
            let out = RING_GAP + RING_WIDTH / 2.0;
            let line = ctx.size().to_rect().inflate(out, out);
            let ring = RoundedRect::from_rect(line, line.height() / 2.0).to_path(0.01);
            scene.stroke_path(ctx.origin(), &ring, RING_WIDTH, &Brush::Solid(theme::TEXT));
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    visit_children!(child);
}

/// Shows `child` only while the height it is given holds all of it, and fades
/// it when that changes: on a short screen the keyboard, or landscape, leaves
/// no room above the buttons.
struct IfRoom<V> {
    child: V,
}

struct IfRoomWidget {
    child: ChildPod,
    size: Size,
    fits: bool,
    /// What the last frame painted at; `None` before the first one, which does not fade.
    alpha: Option<f64>,
    last: FrameTime,
}

impl<State: 'static, V: View<State>> View<State> for IfRoom<V> {
    type Element = IfRoomWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> IfRoomWidget {
        IfRoomWidget {
            child: build_child(&self.child, ctx),
            size: Size::ZERO,
            fits: true,
            alpha: None,
            last: FrameTime::ZERO,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut IfRoomWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut IfRoomWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for IfRoomWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let as_tall_as_it_is = Size::new(bc.max().width, f64::INFINITY);
        self.size = self
            .child
            .layout_child(ctx, &BoxConstraints::loose(as_tall_as_it_is));
        self.child.set_origin(Point::ZERO);
        self.fits = self.size.height <= bc.max().height;
        bc.constrain(self.size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let now = ctx.frame_time();
        let step = now.saturating_sub(std::mem::replace(&mut self.last, now));
        let target = if self.fits { 1.0 } else { 0.0 };
        let shown = self.alpha.unwrap_or(target);
        // The short fade that also serves reduced motion.
        let fade = MotionExtras::of(Theme::from_paint_ctx(ctx)).reduced_fade_duration();
        let most = if fade.is_zero() {
            1.0
        } else {
            step.min(LONGEST_STEP).as_secs_f64() / fade.as_secs_f64()
        };
        let alpha = shown + (target - shown).clamp(-most, most);
        self.alpha = Some(alpha);
        if alpha >= 1.0 {
            self.child.paint_child(ctx, scene);
        } else if alpha > 0.0 {
            scene.push_layer(ctx.origin(), self.size, alpha as f32);
            self.child.paint_child(ctx, scene);
            scene.pop_layer();
        }
        if alpha != target {
            ctx.request_frame();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if self.fits {
            self.child.semantics_child(ctx);
        }
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    visit_children!(child);
}
