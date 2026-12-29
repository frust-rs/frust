//! [`SceneBuilder`]: the widget-facing API for recording paint commands into a [`Scene`].

use kurbo::{Affine, BezPath, Point, Rect};
use peniko::{Brush, Color, ImageData};

use crate::glyph::GlyphRun;
use crate::scene::{Command, CornerRadii, DashPattern, FillRule, PathStyle, Scene, StrokeStyle};
use crate::shader::{ShaderParams, ShaderProgram};

/// Records paint commands into a [`Scene`], maintaining a transform stack.
///
/// Widgets call [`SceneBuilder::push_transform`]/[`SceneBuilder::pop_transform`]
/// around their subtree's paint calls to compose local offsets/scales with the
/// ancestor transform, mirroring nested widget placement.
pub struct SceneBuilder<'a> {
    scene: &'a mut Scene,
}

impl<'a> SceneBuilder<'a> {
    /// Wraps `scene` for recording, starting with an identity transform.
    ///
    /// The transform stack's backing allocation lives on `scene` itself
    /// so it's reused across every call
    /// instead of reallocating a fresh `Vec` per frame — reset here to
    /// `[Affine::IDENTITY]`, identical to a freshly allocated stack.
    pub fn new(scene: &'a mut Scene) -> Self {
        scene.transform_stack.clear();
        scene.transform_stack.push(Affine::IDENTITY);
        Self { scene }
    }

    /// How many commands the wrapped [`Scene`] holds so far — the index the
    /// next recorded command will land at.
    pub fn command_count(&self) -> usize {
        self.scene.commands().len()
    }

    /// The transform currently in effect (composition of all pushed transforms).
    pub fn current_transform(&self) -> Affine {
        *self
            .scene
            .transform_stack
            .last()
            .expect("transform stack is never empty")
    }

    /// Pushes a transform, composed with the current one, onto the stack.
    ///
    /// Subsequent paint calls use the composed transform until the matching
    /// [`SceneBuilder::pop_transform`].
    pub fn push_transform(&mut self, transform: Affine) {
        let composed = self.current_transform() * transform;
        self.scene.transform_stack.push(composed);
    }

    /// Pops the most recently pushed transform, restoring the previous one.
    ///
    /// A no-op if called without a matching `push_transform` (the base identity
    /// transform is never popped).
    pub fn pop_transform(&mut self) {
        if self.scene.transform_stack.len() > 1 {
            self.scene.transform_stack.pop();
        }
    }

    /// Records a filled rectangle under the current transform.
    pub fn fill_rect(&mut self, rect: Rect, brush: Brush) {
        let transform = self.current_transform();
        self.scene.push(Command::FillRect {
            rect,
            brush,
            transform,
        });
    }

    /// Records a filled rounded rectangle (uniform corner `radius`) under the
    /// current transform.
    ///
    /// The uniform-radius spelling of [`SceneBuilder::fill_rounded_rect_radii`]
    /// — kept verbatim so every existing call site is unaffected by per-corner
    /// radii.
    pub fn fill_rounded_rect(&mut self, rect: Rect, radius: f64, brush: Brush) {
        self.fill_rounded_rect_radii(rect, CornerRadii::from(radius), brush);
    }

    /// Records a filled rounded rectangle with per-corner `radii` under the
    /// current transform.
    pub fn fill_rounded_rect_radii(&mut self, rect: Rect, radii: CornerRadii, brush: Brush) {
        let transform = self.current_transform();
        self.scene.push(Command::RoundedRect {
            rect,
            radii,
            brush,
            transform,
        });
    }

    /// Records a stroked line segment from `p0` to `p1` under the current
    /// transform.
    pub fn stroke_line(&mut self, p0: Point, p1: Point, width: f64, brush: Brush) {
        let transform = self.current_transform();
        self.scene.push(Command::Line {
            p0,
            p1,
            width,
            brush,
            transform,
        });
    }

    /// Records a glyph run, composing its own transform with the current one.
    pub fn draw_glyph_run(&mut self, mut glyph_run: GlyphRun) {
        glyph_run.transform = self.current_transform() * glyph_run.transform;
        self.scene.push(Command::GlyphRun(glyph_run));
    }

    /// Pushes a rectangular clip onto the render backend's clip stack, recording
    /// the current transform so the clip is applied in the same space as the
    /// draws it encloses.
    pub fn push_clip(&mut self, rect: Rect) {
        let transform = self.current_transform();
        self.scene.push(Command::PushClip { rect, transform });
    }

    /// Pushes a clip with uniformly rounded corners (`radius`, in the
    /// pre-transform coordinate space) onto the render backend's clip stack,
    /// recording the current transform so the clip is applied in the same space
    /// as the draws it encloses.
    ///
    /// Popped by [`SceneBuilder::pop_clip`] — the same method that pops a
    /// rectangular [`SceneBuilder::push_clip`], since both share one clip stack
    /// (see [`Command::PushClipRounded`]).
    pub fn push_clip_rounded(&mut self, rect: Rect, radius: f64) {
        self.push_clip_rounded_radii(rect, CornerRadii::from(radius));
    }

    /// Pushes a clip with per-corner `radii` onto the render backend's clip
    /// stack, recording the current transform — the per-corner spelling of
    /// [`SceneBuilder::push_clip_rounded`], popped by the same
    /// [`SceneBuilder::pop_clip`].
    pub fn push_clip_rounded_radii(&mut self, rect: Rect, radii: CornerRadii) {
        let transform = self.current_transform();
        self.scene.push(Command::PushClipRounded {
            rect,
            radii,
            transform,
        });
    }

    /// Pushes a clip to an arbitrary closed outline (`path`, nonzero winding,
    /// positioned in the same space as every other draw) onto the render
    /// backend's clip stack, recording the current transform.
    ///
    /// Popped by the same [`SceneBuilder::pop_clip`] as every other clip. The
    /// clip lowers to a coverage mask, never a layer page, so a retained body
    /// recorded under it is painted inline rather than retained (see
    /// [`Command::PushClipPath`]).
    pub fn push_clip_path(&mut self, path: BezPath) {
        let transform = self.current_transform();
        self.scene.push(Command::PushClipPath { path, transform });
    }

    /// Pops the most recently pushed clip, rectangular, rounded or path.
    pub fn pop_clip(&mut self) {
        self.scene.push(Command::PopClip);
    }

    /// Records a decoded image, scaled to fill `dest`, under the current
    /// transform.
    ///
    /// `data` is cloned into the command — cheap, since `ImageData`'s
    /// `Blob<u8>` is reference-counted internally (see [`Command::Image`]).
    pub fn draw_image(&mut self, data: &ImageData, dest: Rect) {
        let transform = self.current_transform();
        self.scene.push(Command::Image {
            data: data.clone(),
            dest,
            transform,
        });
    }

    /// Records a gaussian-blurred rounded-rectangle shadow (uniform corner
    /// `radius`) under the current transform (see
    /// [`Command::BlurredRoundedRect`]).
    pub fn draw_blurred_rounded_rect(
        &mut self,
        rect: Rect,
        radius: f64,
        std_dev: f64,
        color: Color,
    ) {
        self.draw_blurred_rounded_rect_radii(rect, CornerRadii::from(radius), std_dev, color);
    }

    /// Records a gaussian-blurred rounded-rectangle shadow with per-corner
    /// `radii` under the current transform.
    ///
    /// Neither render tier has a per-corner blurred primitive, so a non-uniform
    /// shadow lowers through [`CornerRadii::largest`] at encode time — see
    /// [`Command::BlurredRoundedRect`] for why the largest corner and not the
    /// smallest.
    pub fn draw_blurred_rounded_rect_radii(
        &mut self,
        rect: Rect,
        radii: CornerRadii,
        std_dev: f64,
        color: Color,
    ) {
        let transform = self.current_transform();
        self.scene.push(Command::BlurredRoundedRect {
            rect,
            radii,
            std_dev,
            color,
            transform,
        });
    }

    /// Pushes a translucent layer onto the render backend's layer stack,
    /// recording the current transform (see [`Command::PushLayer`]).
    pub fn push_layer(&mut self, rect: Rect, alpha: f32) {
        let transform = self.current_transform();
        self.scene.push(Command::PushLayer {
            rect,
            alpha,
            transform,
        });
    }

    /// Pops the most recently pushed layer.
    pub fn pop_layer(&mut self) {
        self.scene.push(Command::PopLayer);
    }

    /// Records a rectangle cleared to full transparency (alpha 0) under the
    /// current transform (see [`Command::ClearRect`]) — the platform-view
    /// hole-punch. Unlike [`SceneBuilder::fill_rect`] with a transparent brush
    /// (which composites transparent *over* the backdrop, a no-op), this erases
    /// whatever was already drawn beneath the rect.
    pub fn clear_rect(&mut self, rect: Rect) {
        let transform = self.current_transform();
        self.scene.push(Command::ClearRect { rect, transform });
    }

    /// Records a filled arbitrary vector path (e.g. an arc) under the current
    /// transform, using the nonzero winding rule.
    pub fn fill_path(&mut self, path: BezPath, brush: Brush) {
        let transform = self.current_transform();
        self.scene.push(Command::Path {
            path,
            style: PathStyle::Fill,
            brush,
            transform,
        });
    }

    /// Records a stroked arbitrary vector path (e.g. an arc), with round
    /// caps/joins, under the current transform.
    pub fn stroke_path(&mut self, path: BezPath, width: f64, brush: Brush) {
        let transform = self.current_transform();
        self.scene.push(Command::Path {
            path,
            style: PathStyle::Stroke { width, dash: None },
            brush,
            transform,
        });
    }

    /// Records a *dashed* stroked path under the current transform: the same
    /// stroke [`SceneBuilder::stroke_path`] records, carrying a [`DashPattern`]
    /// the render crate expands into dash segments at encode time.
    pub fn stroke_path_dashed(
        &mut self,
        path: BezPath,
        width: f64,
        dash: DashPattern,
        brush: Brush,
    ) {
        let transform = self.current_transform();
        self.scene.push(Command::Path {
            path,
            style: PathStyle::Stroke {
                width,
                dash: Some(dash),
            },
            brush,
            transform,
        });
    }

    /// Records a filled path under the current transform using `rule`: a
    /// [`PathStyle::Fill`] for [`FillRule::NonZero`] — the command
    /// [`SceneBuilder::fill_path`] records — and a [`PathStyle::FillEvenOdd`]
    /// for [`FillRule::EvenOdd`].
    pub fn fill_path_with_rule(&mut self, path: BezPath, rule: FillRule, brush: Brush) {
        let transform = self.current_transform();
        let style = match rule {
            FillRule::NonZero => PathStyle::Fill,
            FillRule::EvenOdd => PathStyle::FillEvenOdd,
        };
        self.scene.push(Command::Path {
            path,
            style,
            brush,
            transform,
        });
    }

    /// Records a stroked path under the current transform with explicit caps,
    /// joins and miter limit, dashed by `dash` when it is `Some` — always a
    /// [`PathStyle::StrokeStyled`], whatever `style` holds.
    pub fn stroke_path_styled(
        &mut self,
        path: BezPath,
        width: f64,
        dash: Option<DashPattern>,
        style: StrokeStyle,
        brush: Brush,
    ) {
        let transform = self.current_transform();
        self.scene.push(Command::Path {
            path,
            style: PathStyle::StrokeStyled { width, dash, style },
            brush,
            transform,
        });
    }

    /// Pushes a retained bracket, recording the current transform (see
    /// [`Command::PushRetained`]) and incrementing the scene's retained
    /// depth so the matching [`SceneBuilder::pop_retained`] knows a bracket
    /// is open. `key` identifies the body's cache entry across frames;
    /// `rect`/`alpha`/`scale` are the presentation parameters a renderer may
    /// apply on top of the body as a whole.
    pub fn push_retained(&mut self, key: u64, rect: Rect, alpha: f32, scale: f64) {
        let transform = self.current_transform();
        self.scene.retained_depth += 1;
        self.scene.push(Command::PushRetained {
            key,
            rect,
            alpha,
            scale,
            transform,
        });
    }

    /// Pops the most recently pushed retained bracket. A no-op — matching
    /// [`Command::PopClip`]/[`Command::PopLayer`]'s unbalanced-pop policy —
    /// when no bracket is open.
    pub fn pop_retained(&mut self) {
        if self.scene.retained_depth > 0 {
            self.scene.retained_depth -= 1;
            self.scene.push(Command::PopRetained);
        }
    }

    /// Records a [`Command::DrawRetained`] under the current transform: draw
    /// the body retained under `key` from its cached page. Only valid when
    /// the resident-key ledger said `key` is resident.
    pub fn draw_retained(&mut self, key: u64, rect: Rect, alpha: f32, scale: f64) {
        let transform = self.current_transform();
        self.scene.push(Command::DrawRetained {
            key,
            rect,
            transform,
            alpha,
            scale,
        });
    }

    /// Records a fragment-shader-filled rectangle, scaled to fill `dest`,
    /// under the current transform (see [`Command::ShaderQuad`]).
    ///
    /// The engine renders the fragment program in a pre-pass into an offscreen
    /// target and draws it over `dest`. Output is treated as premultiplied
    /// alpha. The rendering is disabled by `FRUST_ENGINE_NO_SHADER_EFFECTS`.
    ///
    /// `program` is cloned into the command — cheap, since [`ShaderProgram`]
    /// clones its id and its `Arc<str>` source handle, never the source
    /// text. `time` is seconds, app-supplied. The draw carries all-zero
    /// [`ShaderParams`]; [`Self::draw_shader_with`] passes others.
    pub fn draw_shader(&mut self, program: &ShaderProgram, dest: Rect, time: f32) {
        self.draw_shader_with(program, dest, time, ShaderParams::default());
    }

    /// [`Self::draw_shader`] carrying `params`, eight app-chosen values the
    /// fragment source reads as `frust_u.params[i / 4][i % 4]`.
    ///
    /// One program renders once per frame, so when it is drawn more than once
    /// in a frame every draw shows the params (and `time`) of the first one
    /// that is rendered. Draws that need different values at the same time need
    /// a [`ShaderProgram`] each.
    pub fn draw_shader_with(
        &mut self,
        program: &ShaderProgram,
        dest: Rect,
        time: f32,
        params: ShaderParams,
    ) {
        let transform = self.current_transform();
        self.scene.push(Command::ShaderQuad {
            program: program.clone(),
            dest,
            transform,
            time,
            params,
        });
    }

    /// Records an externally owned GPU texture, scaled to fill `dest`, under
    /// the current transform (see [`Command::SceneTexture`]).
    ///
    /// `id` is opaque scene-layer data — only the render backend resolves it
    /// against textures registered with the GPU context; an unregistered id
    /// draws nothing.
    pub fn scene_texture(&mut self, id: u64, dest: Rect) {
        let transform = self.current_transform();
        self.scene.push(Command::SceneTexture {
            id,
            dest,
            transform,
        });
    }

    /// Records a frosted-glass backdrop: whatever is already painted beneath
    /// `rect` is replaced by its Gaussian blur of standard deviation `radius`,
    /// under the current transform (see [`Command::BackdropBlur`]).
    pub fn backdrop_blur(&mut self, rect: Rect, radius: f64) {
        let transform = self.current_transform();
        self.scene.push(Command::BackdropBlur {
            rect,
            radius,
            transform,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyph::{FontHandle, Glyph};
    use peniko::FontData;
    use peniko::color::palette::css::RED;

    fn red_brush() -> Brush {
        Brush::Solid(RED)
    }

    #[test]
    fn fill_rect_uses_identity_transform_by_default() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);

        let rect = Rect::new(0.0, 0.0, 10.0, 20.0);
        builder.fill_rect(rect, red_brush());

        let commands = scene.commands();
        assert_eq!(commands.len(), 1);
        match &commands[0] {
            Command::FillRect {
                rect: got_rect,
                transform,
                ..
            } => {
                assert_eq!(*got_rect, rect);
                assert_eq!(*transform, Affine::IDENTITY);
            }
            other => panic!("expected FillRect, got {other:?}"),
        }
    }

    #[test]
    fn transform_stack_composes_for_fill_rect() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);

        let translate = Affine::translate((10.0, 5.0));
        let scale = Affine::scale(2.0);

        builder.push_transform(translate);
        builder.push_transform(scale);

        let rect = Rect::new(0.0, 0.0, 1.0, 1.0);
        builder.fill_rect(rect, red_brush());

        // Popping one level should leave only `translate` in effect.
        builder.pop_transform();
        builder.fill_rect(rect, red_brush());

        // One more pop returns to the base identity transform; a further pop
        // beyond that is a no-op (the base identity is never popped).
        builder.pop_transform();
        builder.pop_transform();
        builder.fill_rect(rect, red_brush());

        let expected = [translate * scale, translate, Affine::IDENTITY];
        let commands = scene.commands();
        assert_eq!(commands.len(), expected.len());
        for (command, expected_transform) in commands.iter().zip(expected) {
            match command {
                Command::FillRect { transform, .. } => assert_eq!(*transform, expected_transform),
                other => panic!("expected FillRect, got {other:?}"),
            }
        }
    }

    #[test]
    fn glyph_run_round_trips_its_fields() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);

        let font = FontHandle::new(FontData::new(peniko::Blob::from(Vec::<u8>::new()), 0));
        let glyphs = vec![
            Glyph {
                id: 1,
                x: 0.0,
                y: 0.0,
            },
            Glyph {
                id: 2,
                x: 8.0,
                y: 0.0,
            },
        ];
        let run = GlyphRun {
            font: font.clone(),
            font_size: 16.0,
            brush: red_brush(),
            transform: Affine::IDENTITY,
            glyphs: glyphs.clone(),
        };

        builder.draw_glyph_run(run);

        match &scene.commands()[0] {
            Command::GlyphRun(got) => {
                assert_eq!(got.font_size, 16.0);
                assert_eq!(got.glyphs, glyphs);
                assert_eq!(got.transform, Affine::IDENTITY);
            }
            other => panic!("expected GlyphRun, got {other:?}"),
        }
    }

    #[test]
    fn glyph_run_composes_with_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);

        let translate = Affine::translate((3.0, 4.0));
        builder.push_transform(translate);

        let font = FontHandle::new(FontData::new(peniko::Blob::from(Vec::<u8>::new()), 0));
        let run = GlyphRun {
            font,
            font_size: 12.0,
            brush: red_brush(),
            transform: Affine::IDENTITY,
            glyphs: vec![],
        };
        builder.draw_glyph_run(run);

        match &scene.commands()[0] {
            Command::GlyphRun(got) => assert_eq!(got.transform, translate),
            other => panic!("expected GlyphRun, got {other:?}"),
        }
    }

    #[test]
    fn push_pop_clip_emit_commands() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);

        let rect = Rect::new(0.0, 0.0, 5.0, 5.0);
        builder.push_clip(rect);
        builder.pop_clip();

        let commands = scene.commands();
        assert_eq!(commands.len(), 2);
        assert!(matches!(commands[0], Command::PushClip { .. }));
        assert!(matches!(commands[1], Command::PopClip));
    }

    #[test]
    fn rounded_rect_round_trips_radius_and_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((2.0, 3.0));
        builder.push_transform(translate);
        let rect = Rect::new(0.0, 0.0, 10.0, 8.0);
        builder.fill_rounded_rect(rect, 4.0, red_brush());

        match &scene.commands()[0] {
            Command::RoundedRect {
                rect: got,
                radii,
                transform,
                ..
            } => {
                assert_eq!(*got, rect);
                // The uniform spelling must encode as all-four-corners-equal.
                assert_eq!(*radii, CornerRadii::uniform(4.0));
                assert_eq!(*transform, translate);
            }
            other => panic!("expected RoundedRect, got {other:?}"),
        }
    }

    #[test]
    fn rounded_rect_radii_round_trips_each_corner() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let rect = Rect::new(0.0, 0.0, 10.0, 8.0);
        let radii = CornerRadii::new(1.0, 2.0, 3.0, 4.0);
        builder.fill_rounded_rect_radii(rect, radii, red_brush());

        match &scene.commands()[0] {
            Command::RoundedRect {
                rect: got,
                radii: r,
                ..
            } => {
                assert_eq!(*got, rect);
                assert_eq!(*r, radii);
            }
            other => panic!("expected RoundedRect, got {other:?}"),
        }
    }

    #[test]
    fn stroke_line_round_trips_endpoints_and_width() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let p0 = Point::new(1.0, 2.0);
        let p1 = Point::new(9.0, 12.0);
        builder.stroke_line(p0, p1, 2.5, red_brush());

        match &scene.commands()[0] {
            Command::Line {
                p0: g0,
                p1: g1,
                width,
                transform,
                ..
            } => {
                assert_eq!(*g0, p0);
                assert_eq!(*g1, p1);
                assert_eq!(*width, 2.5);
                assert_eq!(*transform, Affine::IDENTITY);
            }
            other => panic!("expected Line, got {other:?}"),
        }
    }

    #[test]
    fn push_clip_captures_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let scale = Affine::scale(2.0);
        builder.push_transform(scale);
        builder.push_clip(Rect::new(0.0, 0.0, 5.0, 5.0));

        match &scene.commands()[0] {
            Command::PushClip { transform, .. } => assert_eq!(*transform, scale),
            other => panic!("expected PushClip, got {other:?}"),
        }
    }

    #[test]
    fn push_clip_rounded_pops_through_the_shared_pop_clip() {
        // A rounded push must pop through the SAME `PopClip` a rectangular
        // push does — one clip stack, not two.
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);

        builder.push_clip_rounded(Rect::new(0.0, 0.0, 5.0, 5.0), 2.0);
        builder.pop_clip();

        let commands = scene.commands();
        assert_eq!(commands.len(), 2);
        assert!(matches!(commands[0], Command::PushClipRounded { .. }));
        assert!(matches!(commands[1], Command::PopClip));
    }

    #[test]
    fn push_clip_rounded_round_trips_radius_and_captures_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let scale = Affine::scale(2.0);
        builder.push_transform(scale);
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0);
        builder.push_clip_rounded(rect, 8.0);

        match &scene.commands()[0] {
            Command::PushClipRounded {
                rect: got,
                radii,
                transform,
            } => {
                assert_eq!(*got, rect);
                assert_eq!(*radii, CornerRadii::uniform(8.0));
                assert_eq!(*transform, scale);
            }
            other => panic!("expected PushClipRounded, got {other:?}"),
        }
    }

    #[test]
    fn push_clip_rounded_radii_round_trips_each_corner() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0);
        let radii = CornerRadii::new(8.0, 8.0, 0.0, 0.0);
        builder.push_clip_rounded_radii(rect, radii);
        builder.pop_clip();

        let commands = scene.commands();
        assert_eq!(commands.len(), 2);
        match &commands[0] {
            Command::PushClipRounded { radii: r, .. } => assert_eq!(*r, radii),
            other => panic!("expected PushClipRounded, got {other:?}"),
        }
        // Still one clip stack: the per-corner push pops through the shared pop.
        assert!(matches!(commands[1], Command::PopClip));
    }

    #[test]
    fn nested_rounded_clip_and_layer_preserve_push_pop_ordering() {
        // The radiused-mask-over-a-bitmap shape: a rounded clip enclosing an
        // alpha layer must nest exactly like the rectangular clip does,
        // preserving command-stream order.
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let clip_rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let layer_rect = Rect::new(10.0, 10.0, 50.0, 50.0);

        builder.push_clip_rounded(clip_rect, 12.0);
        builder.push_layer(layer_rect, 0.75);
        builder.fill_rect(Rect::new(0.0, 0.0, 1.0, 1.0), red_brush());
        builder.pop_layer();
        builder.pop_clip();

        let commands = scene.commands();
        assert_eq!(commands.len(), 5);
        assert!(matches!(commands[0], Command::PushClipRounded { .. }));
        assert!(matches!(commands[1], Command::PushLayer { .. }));
        assert!(matches!(commands[2], Command::FillRect { .. }));
        assert!(matches!(commands[3], Command::PopLayer));
        assert!(matches!(commands[4], Command::PopClip));
    }

    #[test]
    fn push_clip_path_round_trips_the_path_and_pops_through_the_shared_pop_clip() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((4.0, 2.0));
        builder.push_transform(translate);

        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((10.0, 0.0));
        path.line_to((5.0, 8.0));
        path.close_path();
        builder.push_clip_path(path.clone());
        builder.pop_clip();

        let commands = scene.commands();
        assert_eq!(commands.len(), 2);
        match &commands[0] {
            Command::PushClipPath {
                path: got,
                transform,
            } => {
                assert_eq!(*got, path);
                assert_eq!(*transform, translate);
            }
            other => panic!("expected PushClipPath, got {other:?}"),
        }
        assert!(matches!(commands[1], Command::PopClip));
    }

    fn two_by_two_image() -> ImageData {
        ImageData {
            data: peniko::Blob::from(vec![0u8; 2 * 2 * 4]),
            format: peniko::ImageFormat::Rgba8,
            alpha_type: peniko::ImageAlphaType::Alpha,
            width: 2,
            height: 2,
        }
    }

    #[test]
    fn draw_image_round_trips_data_and_dest_under_identity_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let data = two_by_two_image();
        let dest = Rect::new(0.0, 0.0, 20.0, 20.0);
        builder.draw_image(&data, dest);

        match &scene.commands()[0] {
            Command::Image {
                data: got_data,
                dest: got_dest,
                transform,
            } => {
                assert_eq!(*got_data, data);
                assert_eq!(*got_dest, dest);
                assert_eq!(*transform, Affine::IDENTITY);
            }
            other => panic!("expected Image, got {other:?}"),
        }
    }

    #[test]
    fn draw_image_composes_with_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((5.0, 6.0));
        builder.push_transform(translate);
        let data = two_by_two_image();
        builder.draw_image(&data, Rect::new(0.0, 0.0, 4.0, 4.0));

        match &scene.commands()[0] {
            Command::Image { transform, .. } => assert_eq!(*transform, translate),
            other => panic!("expected Image, got {other:?}"),
        }
    }

    #[test]
    fn draw_shader_round_trips_program_dest_and_time_under_identity_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let program = ShaderProgram::new("fn main() {}");
        let dest = Rect::new(0.0, 0.0, 20.0, 20.0);
        builder.draw_shader(&program, dest, 1.5);

        match &scene.commands()[0] {
            Command::ShaderQuad {
                program: got_program,
                dest: got_dest,
                transform,
                time,
                params,
            } => {
                assert_eq!(got_program.id(), program.id());
                assert_eq!(*got_dest, dest);
                assert_eq!(*transform, Affine::IDENTITY);
                assert_eq!(*time, 1.5);
                assert_eq!(*params, ShaderParams::default(), "no params means zeros");
            }
            other => panic!("expected ShaderQuad, got {other:?}"),
        }
    }

    #[test]
    fn draw_shader_with_records_every_field_under_the_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((5.0, 6.0));
        builder.push_transform(translate);
        let program = ShaderProgram::new("fn main() {}");
        let dest = Rect::new(0.0, 0.0, 20.0, 20.0);
        let params = ShaderParams::new([0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        builder.draw_shader_with(&program, dest, 1.5, params);

        match &scene.commands()[0] {
            Command::ShaderQuad {
                program: got_program,
                dest: got_dest,
                transform,
                time,
                params: got_params,
            } => {
                assert_eq!(got_program.id(), program.id());
                assert_eq!(*got_dest, dest);
                assert_eq!(*transform, translate);
                assert_eq!(*time, 1.5);
                assert_eq!(*got_params, params);
            }
            other => panic!("expected ShaderQuad, got {other:?}"),
        }
    }

    #[test]
    fn draw_shader_composes_with_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((5.0, 6.0));
        builder.push_transform(translate);
        let program = ShaderProgram::new("fn main() {}");
        builder.draw_shader(&program, Rect::new(0.0, 0.0, 4.0, 4.0), 0.0);

        match &scene.commands()[0] {
            Command::ShaderQuad { transform, .. } => assert_eq!(*transform, translate),
            other => panic!("expected ShaderQuad, got {other:?}"),
        }
    }

    #[test]
    fn draw_shader_clones_program_sharing_id() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let program = ShaderProgram::new("fn main() {}");
        builder.draw_shader(&program, Rect::new(0.0, 0.0, 4.0, 4.0), 0.0);

        match &scene.commands()[0] {
            Command::ShaderQuad {
                program: got_program,
                ..
            } => {
                assert_eq!(got_program.id(), program.id());
                assert_eq!(got_program.source(), program.source());
            }
            other => panic!("expected ShaderQuad, got {other:?}"),
        }
    }

    #[test]
    fn draw_blurred_rounded_rect_round_trips_fields_under_identity_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let rect = Rect::new(0.0, 0.0, 10.0, 8.0);
        builder.draw_blurred_rounded_rect(rect, 4.0, 2.5, RED);

        match &scene.commands()[0] {
            Command::BlurredRoundedRect {
                rect: got_rect,
                radii,
                std_dev,
                color,
                transform,
            } => {
                assert_eq!(*got_rect, rect);
                assert_eq!(*radii, CornerRadii::uniform(4.0));
                assert_eq!(*std_dev, 2.5);
                assert_eq!(*color, RED);
                assert_eq!(*transform, Affine::IDENTITY);
            }
            other => panic!("expected BlurredRoundedRect, got {other:?}"),
        }
    }

    #[test]
    fn draw_blurred_rounded_rect_composes_with_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((1.0, 2.0));
        builder.push_transform(translate);
        builder.draw_blurred_rounded_rect(Rect::new(0.0, 0.0, 5.0, 5.0), 2.0, 1.0, RED);

        match &scene.commands()[0] {
            Command::BlurredRoundedRect { transform, .. } => assert_eq!(*transform, translate),
            other => panic!("expected BlurredRoundedRect, got {other:?}"),
        }
    }

    #[test]
    fn draw_blurred_rounded_rect_radii_round_trips_each_corner() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let radii = CornerRadii::new(12.0, 12.0, 0.0, 0.0);
        builder.draw_blurred_rounded_rect_radii(Rect::new(0.0, 0.0, 10.0, 8.0), radii, 2.5, RED);

        match &scene.commands()[0] {
            Command::BlurredRoundedRect { radii: r, .. } => assert_eq!(*r, radii),
            other => panic!("expected BlurredRoundedRect, got {other:?}"),
        }
    }

    #[test]
    fn push_pop_layer_emit_commands_with_alpha_and_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let scale = Affine::scale(2.0);
        builder.push_transform(scale);
        let rect = Rect::new(0.0, 0.0, 5.0, 5.0);
        builder.push_layer(rect, 0.5);
        builder.pop_layer();

        let commands = scene.commands();
        assert_eq!(commands.len(), 2);
        match &commands[0] {
            Command::PushLayer {
                rect: got_rect,
                alpha,
                transform,
            } => {
                assert_eq!(*got_rect, rect);
                assert_eq!(*alpha, 0.5);
                assert_eq!(*transform, scale);
            }
            other => panic!("expected PushLayer, got {other:?}"),
        }
        assert!(matches!(commands[1], Command::PopLayer));
    }

    #[test]
    fn push_pop_retained_emit_commands_with_key_rect_alpha_scale_and_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((2.0, 3.0));
        builder.push_transform(translate);
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0);
        builder.push_retained(7, rect, 0.5, 0.9);
        builder.fill_rect(Rect::new(0.0, 0.0, 1.0, 1.0), red_brush());
        builder.pop_retained();

        let commands = scene.commands();
        assert_eq!(commands.len(), 3);
        match &commands[0] {
            Command::PushRetained {
                key,
                rect: got_rect,
                alpha,
                scale,
                transform,
            } => {
                assert_eq!(*key, 7);
                assert_eq!(*got_rect, rect);
                assert_eq!(*alpha, 0.5);
                assert_eq!(*scale, 0.9);
                assert_eq!(*transform, translate);
            }
            other => panic!("expected PushRetained, got {other:?}"),
        }
        assert!(matches!(commands[1], Command::FillRect { .. }));
        assert!(matches!(commands[2], Command::PopRetained));
    }

    #[test]
    fn pop_retained_without_a_push_is_a_no_op() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        builder.pop_retained();
        assert!(scene.commands().is_empty());
        assert_eq!(scene.retained_depth, 0);
    }

    #[test]
    fn nested_retained_brackets_balance() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let outer = Rect::new(0.0, 0.0, 100.0, 100.0);
        let inner = Rect::new(10.0, 10.0, 50.0, 50.0);

        builder.push_retained(1, outer, 1.0, 1.0);
        builder.push_retained(2, inner, 0.8, 1.2);
        builder.pop_retained();
        builder.pop_retained();
        // A further, unmatched pop is a no-op — depth never underflows.
        builder.pop_retained();

        let commands = scene.commands();
        assert_eq!(commands.len(), 4);
        assert!(matches!(commands[0], Command::PushRetained { key: 1, .. }));
        assert!(matches!(commands[1], Command::PushRetained { key: 2, .. }));
        assert!(matches!(commands[2], Command::PopRetained));
        assert!(matches!(commands[3], Command::PopRetained));
        assert_eq!(scene.retained_depth, 0);
    }

    #[test]
    fn push_retained_increments_depth_and_pop_decrements_it() {
        let mut scene = Scene::new();
        {
            let mut builder = SceneBuilder::new(&mut scene);
            builder.push_retained(1, Rect::new(0.0, 0.0, 1.0, 1.0), 1.0, 1.0);
        }
        assert_eq!(scene.retained_depth, 1);
        {
            let mut builder = SceneBuilder::new(&mut scene);
            builder.pop_retained();
        }
        assert_eq!(scene.retained_depth, 0);
    }

    #[test]
    fn clear_rect_records_command_with_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((7.0, 4.0));
        builder.push_transform(translate);
        let rect = Rect::new(0.0, 0.0, 80.0, 60.0);
        builder.clear_rect(rect);

        let commands = scene.commands();
        assert_eq!(commands.len(), 1);
        match &commands[0] {
            Command::ClearRect {
                rect: got_rect,
                transform,
            } => {
                assert_eq!(*got_rect, rect);
                assert_eq!(*transform, translate);
            }
            other => panic!("expected ClearRect, got {other:?}"),
        }
    }

    #[test]
    fn nested_clip_and_layer_preserve_push_pop_ordering() {
        // push_clip -> push_layer -> pop_layer -> pop_clip: alpha layers must
        // nest correctly with clips, preserving command-stream order.
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let clip_rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let layer_rect = Rect::new(10.0, 10.0, 50.0, 50.0);

        builder.push_clip(clip_rect);
        builder.push_layer(layer_rect, 0.75);
        builder.fill_rect(Rect::new(0.0, 0.0, 1.0, 1.0), red_brush());
        builder.pop_layer();
        builder.pop_clip();

        let commands = scene.commands();
        assert_eq!(commands.len(), 5);
        assert!(matches!(commands[0], Command::PushClip { .. }));
        assert!(matches!(commands[1], Command::PushLayer { .. }));
        assert!(matches!(commands[2], Command::FillRect { .. }));
        assert!(matches!(commands[3], Command::PopLayer));
        assert!(matches!(commands[4], Command::PopClip));
    }

    fn triangle_path() -> BezPath {
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((10.0, 0.0));
        path.line_to((5.0, 10.0));
        path.close_path();
        path
    }

    #[test]
    fn fill_path_round_trips_path_and_style_under_identity_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let path = triangle_path();
        builder.fill_path(path.clone(), red_brush());

        match &scene.commands()[0] {
            Command::Path {
                path: got_path,
                style,
                transform,
                ..
            } => {
                assert_eq!(*got_path, path);
                assert_eq!(*style, PathStyle::Fill);
                assert_eq!(*transform, Affine::IDENTITY);
            }
            other => panic!("expected Path, got {other:?}"),
        }
    }

    #[test]
    fn stroke_path_round_trips_width_and_style() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let path = triangle_path();
        builder.stroke_path(path.clone(), 2.5, red_brush());

        match &scene.commands()[0] {
            Command::Path {
                path: got_path,
                style,
                ..
            } => {
                assert_eq!(*got_path, path);
                // An undashed stroke records `dash: None` — the encode-time
                // solid path every pre-dash caller keeps taking.
                assert_eq!(
                    *style,
                    PathStyle::Stroke {
                        width: 2.5,
                        dash: None
                    }
                );
            }
            other => panic!("expected Path, got {other:?}"),
        }
    }

    #[test]
    fn stroke_path_dashed_round_trips_its_pattern() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let path = triangle_path();
        let dash = DashPattern::new(4.0, 2.0).with_phase(1.0);
        builder.stroke_path_dashed(path.clone(), 2.5, dash, red_brush());

        match &scene.commands()[0] {
            Command::Path {
                path: got_path,
                style,
                ..
            } => {
                assert_eq!(*got_path, path);
                assert_eq!(
                    *style,
                    PathStyle::Stroke {
                        width: 2.5,
                        dash: Some(dash)
                    }
                );
            }
            other => panic!("expected Path, got {other:?}"),
        }
    }

    #[test]
    fn fill_path_with_rule_records_each_rule_under_the_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let path = triangle_path();
        let translate = Affine::translate((3.0, 4.0));
        builder.push_transform(translate);
        builder.fill_path_with_rule(path.clone(), FillRule::EvenOdd, red_brush());
        builder.fill_path_with_rule(path.clone(), FillRule::NonZero, red_brush());
        builder.pop_transform();

        let recorded: Vec<_> = scene
            .commands()
            .iter()
            .map(|command| match command {
                Command::Path {
                    path: got_path,
                    style,
                    transform,
                    ..
                } => {
                    assert_eq!(*got_path, path);
                    assert_eq!(*transform, translate);
                    *style
                }
                other => panic!("expected Path, got {other:?}"),
            })
            .collect();
        // Nonzero records the original fill, so it lowers as `fill_path` does.
        assert_eq!(recorded, [PathStyle::FillEvenOdd, PathStyle::Fill]);
    }

    #[test]
    fn stroke_path_styled_round_trips_width_dash_and_style() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let path = triangle_path();
        let dash = DashPattern::new(4.0, 2.0).with_phase(1.0);
        let style = StrokeStyle::new(crate::StrokeCap::Square, crate::StrokeJoin::Miter)
            .with_miter_limit(1.5);
        builder.stroke_path_styled(path.clone(), 2.5, Some(dash), style, red_brush());
        // The round style still records the styled variant: the builder keeps
        // what the caller asked for, and lowering treats the two alike.
        builder.stroke_path_styled(path.clone(), 1.0, None, StrokeStyle::ROUND, red_brush());

        let recorded: Vec<_> = scene
            .commands()
            .iter()
            .map(|command| match command {
                Command::Path {
                    path: got_path,
                    style,
                    ..
                } => {
                    assert_eq!(*got_path, path);
                    *style
                }
                other => panic!("expected Path, got {other:?}"),
            })
            .collect();
        assert_eq!(
            recorded,
            [
                PathStyle::StrokeStyled {
                    width: 2.5,
                    dash: Some(dash),
                    style,
                },
                PathStyle::StrokeStyled {
                    width: 1.0,
                    dash: None,
                    style: StrokeStyle::ROUND,
                },
            ]
        );
    }

    #[test]
    fn scene_texture_round_trips_id_and_dest_under_identity_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let dest = Rect::new(0.0, 0.0, 30.0, 40.0);
        builder.scene_texture(42, dest);

        match &scene.commands()[0] {
            Command::SceneTexture {
                id,
                dest: got_dest,
                transform,
            } => {
                assert_eq!(*id, 42);
                assert_eq!(*got_dest, dest);
                assert_eq!(*transform, Affine::IDENTITY);
            }
            other => panic!("expected SceneTexture, got {other:?}"),
        }
    }

    #[test]
    fn scene_texture_composes_with_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((5.0, 6.0));
        builder.push_transform(translate);
        builder.scene_texture(7, Rect::new(0.0, 0.0, 4.0, 4.0));

        match &scene.commands()[0] {
            Command::SceneTexture { transform, .. } => assert_eq!(*transform, translate),
            other => panic!("expected SceneTexture, got {other:?}"),
        }
    }

    #[test]
    fn fill_path_composes_with_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((3.0, 4.0));
        builder.push_transform(translate);
        builder.fill_path(triangle_path(), red_brush());

        match &scene.commands()[0] {
            Command::Path { transform, .. } => assert_eq!(*transform, translate),
            other => panic!("expected Path, got {other:?}"),
        }
    }

    #[test]
    fn backdrop_blur_records_rect_radius_and_current_transform() {
        let mut scene = Scene::new();
        let mut builder = SceneBuilder::new(&mut scene);
        let translate = Affine::translate((8.0, 2.0));
        builder.push_transform(translate);
        let rect = Rect::new(0.0, 0.0, 30.0, 12.0);
        builder.backdrop_blur(rect, 6.0);

        match &scene.commands()[0] {
            Command::BackdropBlur {
                rect: got_rect,
                radius,
                transform,
            } => {
                assert_eq!(*got_rect, rect);
                assert_eq!(*radius, 6.0);
                assert_eq!(*transform, translate);
            }
            other => panic!("expected BackdropBlur, got {other:?}"),
        }
    }
}
