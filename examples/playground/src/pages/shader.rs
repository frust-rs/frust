//! Shader section: a WGSL fragment shader drawn by `shader_view`, with a
//! slider feeding value 0 and a switch for its animation.

use frust::{
    Component, EdgeInsets, Padding, ShaderProgram, SizedBox, Theme, View, column, shader_view,
    slider, text, use_context,
};
use frust_material::switch;

/// The on-screen box, in logical px. The page sits in a scroll view, so the
/// shader needs a bounded height.
const BOX_W: f64 = 320.0;
const BOX_H: f64 = 240.0;

/// Drifting bands that go from blue to orange as value 0 goes from 0 to 1.
const BANDS: &str = r"
@fragment
fn fs_main(in: FrustVsOut) -> @location(0) vec4<f32> {
    let uv = in.position.xy / frust_u.resolution;
    let mix_amount = frust_u.params[0].x;
    let cool = vec3<f32>(0.10, 0.35, 0.85);
    let warm = vec3<f32>(0.95, 0.45, 0.15);
    let band = 0.5 + 0.5 * sin(uv.x * 9.0 + uv.y * 5.0 + frust_u.time * 1.5);
    return vec4<f32>(mix(cool, warm, mix_amount) * (0.45 + 0.55 * band), 1.0);
}
";

/// The Shader page. The program lives in the state: created in `build`, it
/// would be recompiled on every rebuild. A second `shader_view` with its own
/// slider would need its own `ShaderProgram::new`, because views sharing a
/// program all show the first one's values.
pub struct ShaderPage;

pub struct ShaderPageState {
    program: ShaderProgram,
    /// Value 0 of the shader, `0.0..=1.0`.
    warmth: f64,
    animating: bool,
}

impl Component for ShaderPage {
    type State = ShaderPageState;

    fn init(&self) -> ShaderPageState {
        ShaderPageState {
            program: ShaderProgram::new(BANDS),
            warmth: 0.0,
            animating: true,
        }
    }

    fn build(&self, state: &mut ShaderPageState) -> impl View<ShaderPageState> {
        let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
        let accent = theme.scheme().primary;
        let muted = theme.scheme().on_surface_variant;
        // `.animating(true)` would override reduced motion, which the app bar's
        // animation toggles set.
        let animating = state.animating && !theme.motion.reduce_motion;

        Padding(
            EdgeInsets::all(16.0),
            column()
                .child(text("Shader").size(13.0).color(accent))
                .child(
                    text("shader_view drawing a WGSL fragment shader. The slider is value 0.")
                        .size(11.0)
                        .color(muted),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(
                    SizedBox(Some(BOX_W), Some(BOX_H)).child(
                        shader_view(state.program.clone())
                            .set_float(0, state.warmth as f32)
                            .animating(animating),
                    ),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(text(format!("Warmth: {:.2}", state.warmth)).size(12.0))
                .child(
                    SizedBox(Some(BOX_W), None).child(
                        slider(state.warmth, |state: &mut ShaderPageState, value: f64| {
                            state.warmth = value;
                        })
                        .label("Warmth"),
                    ),
                )
                .child(SizedBox(None, Some(8.0)))
                .child(text("Animate").size(12.0))
                .child(switch(
                    state.animating,
                    |state: &mut ShaderPageState, animating: bool| {
                        state.animating = animating;
                    },
                )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::any::Any;
    use std::sync::Arc;

    use frust::component;
    use frust_core::{
        FrameTime, InputEvent, PointerButton, PointerEvent, PointerPhase, RenderRoot,
    };
    use frust_reactive::ReactiveRuntime;
    use frust_scene::{Command, Scene, SceneBuilder};
    use frust_text::TextContext;
    use kurbo::{Point, Rect, Size};
    use reactive_graph::owner::Owner;

    /// Rebuilds, lays out and paints at `secs`, returning the one shader
    /// quad's program id, time and value 0, and whether a frame was asked for.
    fn frame<V: View<()>>(
        root: &mut RenderRoot<(), V>,
        logic: &mut impl FnMut(&mut ()) -> V,
        tcx: &mut TextContext,
        secs: u64,
    ) -> (u64, f32, f32, bool) {
        root.rebuild(logic, &mut ());
        root.layout_with_text(Size::new(400.0, 600.0), tcx as &mut dyn Any);
        let mut scene = Scene::new();
        let outcome = root.paint(
            &mut SceneBuilder::new(&mut scene),
            FrameTime::from_nanos(secs * 1_000_000_000),
        );
        let quads: Vec<_> = scene
            .commands()
            .iter()
            .filter_map(|command| match command {
                Command::ShaderQuad {
                    program,
                    time,
                    params,
                    ..
                } => Some((program.id(), *time, params.values()[0])),
                _ => None,
            })
            .collect();
        assert_eq!(quads.len(), 1, "the page draws one shader");
        let (program, time, value) = quads[0];
        (program, time, value, outcome.needs_frame)
    }

    fn bounds<V: View<()>>(root: &RenderRoot<(), V>, type_name: &str) -> Rect {
        root.inspect()
            .iter()
            .find(|node| node.type_name.contains(type_name))
            .map(|node| node.bounds)
            .expect("the control is mounted")
    }

    fn tap<V: View<()>>(root: &mut RenderRoot<(), V>, position: Point) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            root.event(
                &mut (),
                &InputEvent::Pointer(PointerEvent {
                    phase,
                    position,
                    button: PointerButton::Primary,
                }),
            );
        }
    }

    #[test]
    fn the_slider_sets_value_0_and_the_switch_holds_the_time() {
        let _ = ReactiveRuntime::init(Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let mut tcx = TextContext::new();
        let mut root = RenderRoot::new();
        let mut logic = |_: &mut ()| component(ShaderPage);

        let (program, time, value, wants_frame) = frame(&mut root, &mut logic, &mut tcx, 0);
        assert_eq!((time, value, wants_frame), (0.0, 0.0, true));

        // The middle of the track is half way, whatever the thumb's inset.
        let track = bounds(&root, "SliderWidget");
        tap(&mut root, track.center());
        let (after, time, value, _) = frame(&mut root, &mut logic, &mut tcx, 2);
        assert!(
            (value - 0.5).abs() < 0.01,
            "the slider set value 0: {value}"
        );
        assert_eq!(after, program, "a rebuild keeps the program");
        assert_eq!(time, 2.0, "and the time origin");

        let toggle = bounds(&root, "SwitchWidget");
        tap(&mut root, toggle.center());
        let (_, time, value, _) = frame(&mut root, &mut logic, &mut tcx, 3);
        assert_eq!(time, 0.0, "a still view shows `.time`, zero by default");
        assert!((value - 0.5).abs() < 0.01);
    }
}
