//! The `ShaderView`/`ShaderViewWidget` leaf: fills its box with an app's own
//! WGSL fragment shader. See [`shader_view`].

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, FrameTime, LayoutCtx, PaintCtx, PaintScene, View, Widget,
};
use frust_scene::{ShaderParams, ShaderProgram};
use frust_theme::Theme;
use kurbo::{Rect, Size};

/// The shader's `time` wraps at one hour, before `f32` loses frame-sized steps.
const TIME_WRAP_SECS: f64 = 3600.0;

/// A declarative view of one fragment shader. Built by [`shader_view`].
#[derive(Clone, Debug)]
pub struct ShaderView {
    program: ShaderProgram,
    params: ShaderParams,
    /// `None` until [`ShaderView::animating`] is called: animate unless the
    /// platform asks for reduced motion.
    animating: Option<bool>,
    time: f32,
    time_scale: f32,
    unpaced: bool,
}

/// Paints `program` over the whole box, the counterpart of painting with a
/// Flutter `FragmentShader`. Takes the largest size its constraints allow, so
/// give it a bounded box inside a scroll view, and put widgets over it with
/// [`stack()`](crate::stack()). Publishes no accessibility node: wrap it in
/// [`semantics(..)`](crate::semantics()) if the picture carries meaning. If the
/// WGSL fails to compile nothing is drawn, so put a colour behind the view.
///
/// **Create the program once**, in `Component::init` or other retained state.
/// [`ShaderProgram::new`] in `build` recompiles and restarts time every rebuild.
///
/// ```
/// # use frust_core::{Component, View};
/// # use frust_scene::ShaderProgram;
/// # use frust_widgets::shader_view;
/// struct Glow(&'static str);
///
/// impl Component for Glow {
///     type State = (ShaderProgram, f32);
///
///     fn init(&self) -> Self::State {
///         (ShaderProgram::new(self.0), 0.0)
///     }
///
///     fn build(&self, (program, open): &mut Self::State) -> impl View<Self::State> {
///         shader_view(program.clone()).set_float(0, *open)
///     }
/// }
/// ```
///
/// **One program per set of values.** The renderer runs a program once per
/// frame, so views holding clones of one program all show the `time` and floats
/// of the first one rendered. Views that need their own values each need their
/// own `ShaderProgram::new`.
///
/// **Reduced motion.** While the theme's `motion.reduce_motion` is on (mobile
/// shells raise it from the platform setting), the default is one still frame at
/// [`ShaderView::time`]; an explicit `.animating(true)` animates regardless.
#[must_use]
pub fn shader_view(program: ShaderProgram) -> ShaderView {
    ShaderView {
        program,
        params: ShaderParams::default(),
        animating: None,
        time: 0.0,
        time_scale: 1.0,
        unpaced: false,
    }
}

impl ShaderView {
    /// Sets value `index` (0 to 7), which the shader reads as
    /// `frust_u.params[index / 4][index % 4]`. Unset values are zero; an
    /// `index` past 7 is ignored.
    #[must_use]
    pub fn set_float(mut self, index: usize, value: f32) -> Self {
        // `ShaderParams::with` asserts on an index it cannot hold.
        if index < ShaderParams::LEN {
            self.params = self.params.with(index, value);
        }
        self
    }

    /// Whether the shader's time runs. While it does, every paint asks for the
    /// next frame (see [`Self::unpaced`] for the rate) and `time` is the seconds
    /// since the widget first painted, times [`Self::time_scale`].
    ///
    /// That scaled time wraps at one hour, so `time_scale(2.0)` wraps after 30
    /// minutes. At the wrap `time` jumps back to 0. Time spent in the background
    /// counts, and turning animation back on continues from the first paint, not
    /// from the held frame.
    ///
    /// `false` paints once per change, at [`Self::time`]. Uncalled, it animates
    /// unless reduced motion is on; `true` animates even then.
    #[must_use]
    pub fn animating(mut self, animating: bool) -> Self {
        self.animating = Some(animating);
        self
    }

    /// The `time`, in seconds, a view that is not animating shows. Default
    /// `0.0`; an animating view does not read it.
    #[must_use]
    pub fn time(mut self, seconds: f32) -> Self {
        self.time = seconds;
        self
    }

    /// How fast an animating view's time runs. Default `1.0`. It scales all
    /// the time since the first paint, so changing it moves `time` at once.
    #[must_use]
    pub fn time_scale(mut self, scale: f32) -> Self {
        self.time_scale = scale;
        self
    }

    /// Whether an animating view asks for every display frame. Default `false`:
    /// it follows the rule for decorative loops
    /// (`docs/widgets/animation-and-time.md`) and runs at the theme's
    /// `MotionScheme::cosmetic_loop_rate`, 30 Hz by default.
    ///
    /// Pass `true` for a picture that fills the screen or must stay in step with
    /// app-driven motion; it costs more power. It has no effect when the view is
    /// not animating.
    #[must_use]
    pub fn unpaced(mut self, unpaced: bool) -> Self {
        self.unpaced = unpaced;
        self
    }
}

impl<State: 'static> View<State> for ShaderView {
    type Element = ShaderViewWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ShaderViewWidget {
        ShaderViewWidget {
            view: self.clone(),
            start: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ShaderViewWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let same_program = prev.program.id() == self.program.id();
        if same_program
            && prev.params == self.params
            && prev.animating == self.animating
            && prev.time == self.time
            && prev.time_scale == self.time_scale
            && prev.unpaced == self.unpaced
        {
            return ChangeFlags::NONE;
        }
        if !same_program {
            element.start = None;
        }
        element.view = self.clone();
        ChangeFlags::PAINT
    }
}

/// The retained widget for a [`ShaderView`].
pub struct ShaderViewWidget {
    view: ShaderView,
    /// The frame time of the current program's first paint.
    start: Option<FrameTime>,
}

impl Widget for ShaderViewWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let now = ctx.frame_time();
        let start = *self.start.get_or_insert(now);
        let animating = self.view.animating.unwrap_or_else(|| {
            !Theme::from_paint_ctx(ctx).is_some_and(|theme| theme.motion.reduce_motion)
        });
        let time = if animating {
            let elapsed = now.saturating_sub(start).as_secs_f64();
            (elapsed * f64::from(self.view.time_scale) % TIME_WRAP_SECS) as f32
        } else {
            self.view.time
        };

        let dest = Rect::from_origin_size(ctx.origin(), ctx.size());
        scene.draw_shader_with(&self.view.program, dest, time, self.view.params);

        if animating {
            if self.view.unpaced {
                ctx.request_frame();
            } else {
                ctx.request_frame_paced();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust_core::RenderRoot;
    use frust_scene::{Command, Scene, SceneBuilder};
    use kurbo::Point;

    const SIZE: Size = Size::new(80.0, 60.0);

    fn program() -> ShaderProgram {
        ShaderProgram::new("fn fs_main() {}")
    }

    fn build(view: &ShaderView) -> ShaderViewWidget {
        let mut next_id = 0u64;
        let mut ctx = BuildCtx::new(&mut next_id);
        View::<()>::build(view, &mut ctx)
    }

    fn rebuild(prev: &ShaderView, next: &ShaderView, w: &mut ShaderViewWidget) -> ChangeFlags {
        let mut next_id = 0u64;
        let mut ctx = BuildCtx::new(&mut next_id);
        View::<()>::rebuild(next, prev, w, &mut ctx)
    }

    /// What one paint recorded: the program id, rectangle, time and floats of
    /// its single quad, whether it asked for a frame, and whether only a paced
    /// one.
    #[derive(Debug, PartialEq)]
    struct Painted {
        program: u64,
        dest: Rect,
        time: f32,
        params: [f32; ShaderParams::LEN],
        wants_frame: bool,
        paced: bool,
    }

    fn paint_themed(w: &mut ShaderViewWidget, secs: f64, theme: Option<&Theme>) -> Painted {
        let now = FrameTime::from_nanos((secs * 1e9) as u64);
        let mut ctx = PaintCtx::for_test(Point::new(10.0, 20.0), SIZE, now);
        if let Some(theme) = theme {
            ctx = ctx.with_theme(theme);
        }
        let mut scene = Scene::new();
        w.paint(&mut ctx, &mut SceneBuilder::new(&mut scene));
        match scene.commands() {
            [
                Command::ShaderQuad {
                    program,
                    dest,
                    time,
                    params,
                    ..
                },
            ] => Painted {
                program: program.id(),
                dest: *dest,
                time: *time,
                params: params.values(),
                wants_frame: ctx.needs_frame(),
                paced: ctx.needs_frame_paced_only(),
            },
            other => panic!("expected one ShaderQuad, got {other:?}"),
        }
    }

    fn paint(w: &mut ShaderViewWidget, secs: f64) -> Painted {
        paint_themed(w, secs, None)
    }

    fn reduced_theme() -> Theme {
        let mut theme = Theme::neutral();
        theme.motion.reduce_motion = true;
        theme
    }

    #[test]
    fn fills_its_constraints() {
        let mut w = build(&shader_view(program()));
        let size = w.layout(&mut LayoutCtx::new(), &BoxConstraints::loose(SIZE));
        assert_eq!(size, SIZE);
    }

    #[test]
    fn first_paint_records_the_program_rect_floats_and_time_zero() {
        let program = program();
        let view = shader_view(program.clone())
            .set_float(0, 0.25)
            .set_float(7, 9.0);
        // A late shell clock: `time` counts from this widget's first paint.
        assert_eq!(
            paint(&mut build(&view), 100.0),
            Painted {
                program: program.id(),
                dest: Rect::new(10.0, 20.0, 90.0, 80.0),
                time: 0.0,
                params: [0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 9.0],
                wants_frame: true,
                paced: true,
            }
        );
    }

    #[test]
    fn time_runs_scaled_while_animating_and_wraps_at_an_hour() {
        let mut w = build(&shader_view(program()));
        paint(&mut w, 5.0);
        assert_eq!(paint(&mut w, 6.5).time, 1.5);
        assert_eq!(paint(&mut w, 5.0 + 3602.0).time, 2.0);

        let mut half = build(&shader_view(program()).time_scale(0.5));
        paint(&mut half, 5.0);
        assert_eq!(paint(&mut half, 8.0).time, 1.5);
    }

    #[test]
    fn a_still_view_holds_its_time_and_asks_for_no_frame() {
        let mut w = build(&shader_view(program()).animating(false).time(4.0));
        for secs in [0.0, 3.0] {
            let painted = paint(&mut w, secs);
            assert_eq!(painted.time, 4.0);
            assert!(!painted.wants_frame);
        }
    }

    #[test]
    fn reduced_motion_stills_the_default_but_not_an_explicit_animating() {
        let theme = reduced_theme();
        let mut default = build(&shader_view(program()).time(4.0));
        paint_themed(&mut default, 0.0, Some(&theme));
        let still = paint_themed(&mut default, 2.0, Some(&theme));
        assert_eq!((still.time, still.wants_frame), (4.0, false));

        let mut explicit = build(&shader_view(program()).time(4.0).animating(true));
        paint_themed(&mut explicit, 0.0, Some(&theme));
        let moving = paint_themed(&mut explicit, 2.0, Some(&theme));
        assert_eq!((moving.time, moving.wants_frame), (2.0, true));

        let neutral = Theme::neutral();
        let mut unreduced = build(&shader_view(program()));
        assert!(paint_themed(&mut unreduced, 0.0, Some(&neutral)).wants_frame);
    }

    #[test]
    fn a_changed_float_repaints_the_still_frame_under_reduced_motion() {
        let theme = reduced_theme();
        let prev = shader_view(program()).time(4.0);
        let mut w = build(&prev);
        paint_themed(&mut w, 0.0, Some(&theme));

        let next = prev.clone().set_float(0, 1.0);
        assert_eq!(rebuild(&prev, &next, &mut w), ChangeFlags::PAINT);
        let painted = paint_themed(&mut w, 2.0, Some(&theme));
        assert_eq!(painted.params[0], 1.0);
        assert_eq!((painted.time, painted.wants_frame), (4.0, false));
    }

    #[test]
    fn the_default_asks_for_paced_frames_and_unpaced_for_every_frame() {
        let request = |view: ShaderView| {
            let painted = paint(&mut build(&view), 0.0);
            (painted.wants_frame, painted.paced)
        };
        let base = shader_view(program());
        assert_eq!(request(base.clone()), (true, true));
        assert_eq!(request(base.clone().unpaced(true)), (true, false));
        let still = base.unpaced(true).animating(false);
        assert_eq!(request(still), (false, false), "no effect on a still view");
    }

    #[test]
    fn a_changed_unpaced_repaints_and_keeps_the_time_origin() {
        let prev = shader_view(program());
        let mut w = build(&prev);
        paint(&mut w, 0.0);

        let next = prev.clone().unpaced(true);
        assert_eq!(rebuild(&prev, &next, &mut w), ChangeFlags::PAINT);
        let painted = paint(&mut w, 2.0);
        assert_eq!((painted.time, painted.paced), (2.0, false));
    }

    #[test]
    fn a_changed_float_repaints_and_keeps_the_time_origin() {
        let program = program();
        let prev = shader_view(program.clone());
        let mut w = build(&prev);
        paint(&mut w, 0.0);

        let next = shader_view(program).set_float(0, 0.5);
        assert_eq!(rebuild(&prev, &next, &mut w), ChangeFlags::PAINT);
        let painted = paint(&mut w, 2.0);
        assert_eq!(painted.time, 2.0);
        assert_eq!(painted.params[0], 0.5);
    }

    #[test]
    fn changed_time_settings_repaint_and_unchanged_inputs_do_not() {
        let base = shader_view(program()).set_float(1, 1.0);
        let mut w = build(&base);
        assert_eq!(rebuild(&base, &base.clone(), &mut w), ChangeFlags::NONE);
        for next in [
            base.clone().time(1.0),
            base.clone().time_scale(2.0),
            base.clone().animating(false),
            base.clone().unpaced(true),
        ] {
            assert_eq!(rebuild(&base, &next, &mut w), ChangeFlags::PAINT);
        }
    }

    #[test]
    fn a_new_program_restarts_time() {
        let prev = shader_view(program());
        let mut w = build(&prev);
        paint(&mut w, 0.0);
        assert_eq!(paint(&mut w, 3.0).time, 3.0);

        let replacement = program();
        let next = shader_view(replacement.clone());
        assert_eq!(rebuild(&prev, &next, &mut w), ChangeFlags::PAINT);
        let painted = paint(&mut w, 4.0);
        assert_eq!((painted.program, painted.time), (replacement.id(), 0.0));
        assert_eq!(paint(&mut w, 5.0).time, 1.0);
    }

    #[test]
    fn index_eight_is_ignored() {
        let mut w = build(&shader_view(program()).set_float(8, 1.0));
        assert_eq!(paint(&mut w, 0.0).params, [0.0; ShaderParams::LEN]);
    }

    #[test]
    fn publishes_no_semantics_node_of_its_own() {
        let nodes = |with_shader: bool| {
            let mut root: RenderRoot<(), crate::StackView<()>> = RenderRoot::new();
            let program = program();
            root.rebuild(
                &mut |_: &mut ()| {
                    if with_shader {
                        crate::stack().child(shader_view(program.clone()))
                    } else {
                        crate::stack()
                    }
                },
                &mut (),
            );
            root.layout(SIZE);
            root.paint(&mut frust_core::DiscardScene, FrameTime::ZERO);
            root.semantics().nodes.len()
        };
        assert_eq!(nodes(true), nodes(false));
    }
}
