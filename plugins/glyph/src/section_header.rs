//! [`section_header`]/[`SectionHeaderView`]: a caption row that heads a group
//! of list rows, with an optional action at its trailing edge.
//!
//! Layout: one row, left to right: leading view | title | count | (gap) |
//! trailing view. The title is a one-line caption (the list's meta style at a
//! smaller size, medium weight; muted small caps with slight tracking unless
//! [`SectionHeaderView::uppercase`] is off) that ellipsizes when the slots and
//! count leave it too little room; the count is a dimmer run right after it.
//! Horizontal padding defaults to the list row's, so the caption lines up with
//! [`super::list_row`] titles; the row's height comes from the caption text,
//! with a floor that fits a 28 px trailing control, and a taller slot grows it.
//! [`SectionHeaderView::min_height`] replaces that floor, and
//! [`SectionHeaderView::caption_size`] sets the title and count size.
//! Slots are vertically centred. A hairline under the row is opt-in
//! ([`SectionHeaderView::divider`]).
//!
//! The header is not pressable: it takes no pointer events itself and offers
//! them to its slot children, trailing first, so a "+" or "See all" button
//! gets its own taps.
//!
//! Semantics: one [`Role::Heading`] node labelled `"title count"` (the title
//! as given, not the uppercased paint text), with the slots' nodes as its
//! children.
//!
//! Tokens: caption `on_surface_variant`, count the same at reduced alpha,
//! hairline `outline_variant`, family from the type scale's `labelSmall`.
//! Unthemed, each falls back to the Glyph dark constant and font stack.
//! [`SectionHeaderView::color`] overrides the title and count ink.

use frust::Theme;
use frust::authoring::scene::GlyphRun;
use frust::authoring::text::{FontWeight, TextStyle};
use frust::authoring::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, Role, SemanticsCtx, View, Widget,
};
use kurbo::{Point, Size, Vec2};
use peniko::{Brush, Color};

use crate::list::{
    DIVIDER_WIDTH, GlyphLabel, INTRINSIC_WIDTH, ROW_PAD_X, meta_style, resolve_colors, with_alpha,
};
use crate::slot::reconcile_view_slot;

/// The caption's size, a notch under the list's 11.5 px meta.
const CAPTION_SIZE: f32 = 11.0;
/// Extra tracking of an uppercased caption, in logical pixels.
const CAPTION_TRACKING: f32 = 0.6;
/// The count's alpha over the caption colour.
const COUNT_ALPHA: f32 = 0.7;
/// Vertical padding above and below the caption text.
const PAD_Y: f64 = 6.0;
/// The tallest trailing control the minimum height is sized for.
const CONTROL_HEIGHT: f64 = 28.0;
/// Breathing room around that control (each side).
const CONTROL_PAD_Y: f64 = 4.0;
/// Gap between the title and the count, and before the trailing view.
const GAP: f64 = 8.0;
/// Narrowest the title is squeezed to by its siblings.
const TITLE_MIN: f64 = 20.0;

/// A declarative Glyph section header. See the [module docs](self).
pub struct SectionHeaderView<State: 'static> {
    title: String,
    count: Option<String>,
    leading: Option<AnyView<State>>,
    trailing: Option<AnyView<State>>,
    uppercase: bool,
    padding_x: f64,
    divider: bool,
    caption_size: f32,
    color: Option<Color>,
    min_height: Option<f64>,
}

/// Create a section header captioned `title`. Chain [`SectionHeaderView::count`],
/// the slot builders and the style builders.
pub fn section_header<State: 'static>(title: impl Into<String>) -> SectionHeaderView<State> {
    SectionHeaderView {
        title: title.into(),
        count: None,
        leading: None,
        trailing: None,
        uppercase: true,
        padding_x: ROW_PAD_X,
        divider: false,
        caption_size: CAPTION_SIZE,
        color: None,
        min_height: None,
    }
}

impl<State: 'static> SectionHeaderView<State> {
    /// Add a dim count after the title.
    pub fn count(mut self, count: impl Into<String>) -> Self {
        self.count = Some(count.into());
        self
    }

    /// Put `view` before the title.
    pub fn leading(mut self, view: impl View<State>) -> Self {
        self.leading = Some(AnyView::new(view));
        self
    }

    /// Put `view` at the trailing edge (a "+" or "See all" button).
    pub fn trailing(mut self, view: impl View<State>) -> Self {
        self.trailing = Some(AnyView::new(view));
        self
    }

    /// Paint the title as muted small caps with slight tracking (the
    /// default), or as written.
    pub fn uppercase(mut self, uppercase: bool) -> Self {
        self.uppercase = uppercase;
        self
    }

    /// Horizontal padding on both sides. Defaults to the list row's, so the
    /// caption lines up with row titles.
    pub fn padding_x(mut self, padding_x: f64) -> Self {
        self.padding_x = padding_x.max(0.0);
        self
    }

    /// Draw (or omit) a hairline under the header. Default `false`.
    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }

    /// Size of the title and count text, in logical pixels. Default `11.0`;
    /// a value that is not finite and positive falls back to the default.
    pub fn caption_size(mut self, caption_size: f64) -> Self {
        let size = caption_size as f32;
        self.caption_size = if size.is_finite() && size > 0.0 {
            size
        } else {
            CAPTION_SIZE
        };
        self
    }

    /// Ink of the title and, at reduced alpha, the count. `None` (the
    /// default) keeps the theme's `on_surface_variant`.
    pub fn color(mut self, color: impl Into<Option<Color>>) -> Self {
        self.color = color.into();
        self
    }

    /// Lowest row height, in logical pixels, in place of the default 36 that
    /// fits a 28 px control and its padding. The row still grows to fit the
    /// text and the slot views with their padding, so nothing is clipped. A
    /// value that is not finite and positive falls back to the default.
    pub fn min_height(mut self, min_height: f64) -> Self {
        self.min_height = Some(min_height).filter(|h| h.is_finite() && *h > 0.0);
        self
    }
}

/// The text painted for `title`.
fn display_title(title: &str, uppercase: bool) -> String {
    if uppercase {
        title.to_uppercase()
    } else {
        title.to_owned()
    }
}

/// The caption's style: the list's meta style at `size` and medium weight,
/// tracked when uppercased; family from the theme's `labelSmall` role.
fn caption_style(theme: Option<&Theme>, color: Color, size: f32, uppercase: bool) -> TextStyle {
    let base = meta_style(theme, color)
        .with_size(size)
        .with_weight(FontWeight::MEDIUM);
    let base = match theme {
        Some(t) => base.with_family(t.type_scale.label_small.family.clone()),
        None => base,
    };
    if uppercase {
        base.with_letter_spacing(CAPTION_TRACKING)
    } else {
        base
    }
}

/// Forwards to `scene`, repainting glyph runs in `color`. The labels bake the
/// theme's ink in when shaped, so an override applied here needs no reshape.
struct Recolor<'a> {
    scene: &'a mut dyn PaintScene,
    color: Color,
}

impl PaintScene for Recolor<'_> {
    fn fill_rect(&mut self, origin: Point, size: Size, color: Color) {
        self.scene.fill_rect(origin, size, color);
    }

    fn draw_text(&mut self, origin: Point, text: &str) {
        self.scene.draw_text(origin, text);
    }

    fn stroke_line(&mut self, p0: Point, p1: Point, width: f64, color: Color) {
        self.scene.stroke_line(p0, p1, width, color);
    }

    fn stroke_path(&mut self, origin: Point, path: &kurbo::BezPath, width: f64, brush: &Brush) {
        self.scene.stroke_path(origin, path, width, brush);
    }

    fn draw_glyph_run(&mut self, mut run: GlyphRun) {
        run.brush = Brush::Solid(self.color);
        self.scene.draw_glyph_run(run);
    }
}

/// Paint `label` at `origin`, in `color` when set.
fn paint_label(
    label: &GlyphLabel,
    origin: Point,
    scene: &mut dyn PaintScene,
    color: Option<Color>,
) {
    match color {
        Some(color) => label.paint(origin, &mut Recolor { scene, color }),
        None => label.paint(origin, scene),
    }
}

/// The retained widget for a [`SectionHeaderView`].
pub struct SectionHeaderWidget {
    title: GlyphLabel,
    title_text: String,
    title_size: Size,
    count: Option<GlyphLabel>,
    count_text: Option<String>,
    count_size: Size,
    leading: Option<ChildPod>,
    trailing: Option<ChildPod>,
    uppercase: bool,
    padding_x: f64,
    divider: bool,
    caption_size: f32,
    color: Option<Color>,
    min_height: Option<f64>,
    /// The title's local x from the last layout.
    title_x: f64,
    /// The count's local x from the last layout.
    count_x: f64,
}

impl<State: 'static> View<State> for SectionHeaderView<State> {
    type Element = SectionHeaderWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> SectionHeaderWidget {
        SectionHeaderWidget {
            title: GlyphLabel::single_line(display_title(&self.title, self.uppercase)),
            title_text: self.title.clone(),
            title_size: Size::ZERO,
            count: self.count.as_ref().map(GlyphLabel::new),
            count_text: self.count.clone(),
            count_size: Size::ZERO,
            leading: self
                .leading
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            trailing: self
                .trailing
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            uppercase: self.uppercase,
            padding_x: self.padding_x,
            divider: self.divider,
            caption_size: self.caption_size,
            color: self.color,
            min_height: self.min_height,
            title_x: 0.0,
            count_x: 0.0,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut SectionHeaderWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.title != self.title || prev.uppercase != self.uppercase {
            element.title = GlyphLabel::single_line(display_title(&self.title, self.uppercase));
            element.title_text = self.title.clone();
            element.uppercase = self.uppercase;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.count != self.count {
            element.count = self.count.as_ref().map(GlyphLabel::new);
            element.count_text = self.count.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.padding_x != self.padding_x || prev.divider != self.divider {
            element.padding_x = self.padding_x;
            element.divider = self.divider;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.caption_size != self.caption_size || prev.min_height != self.min_height {
            element.caption_size = self.caption_size;
            element.min_height = self.min_height;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.color != self.color {
            element.color = self.color;
            flags |= ChangeFlags::PAINT;
        }
        flags |= reconcile_view_slot(
            prev.leading.as_ref(),
            self.leading.as_ref(),
            &mut element.leading,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.trailing.as_ref(),
            self.trailing.as_ref(),
            &mut element.trailing,
            ctx,
        );
        flags
    }

    fn teardown(&self, element: &mut SectionHeaderWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (&self.leading, element.leading.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&self.trailing, element.trailing.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
    }
}

impl SectionHeaderWidget {
    /// Offer `event` to the slot views, trailing first. A gesture a slot
    /// captured goes to that slot alone, wherever the pointer is.
    fn route_to_slots(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if !event.is_broadcast()
            && !event.is_focus_routed()
            && let Some(pod) = [self.trailing.as_mut(), self.leading.as_mut()]
                .into_iter()
                .flatten()
                .find(|pod| pod.is_active())
        {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        for pod in [self.trailing.as_mut(), self.leading.as_mut()]
            .into_iter()
            .flatten()
        {
            if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }
}

impl Widget for SectionHeaderWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let (_, _, _, _, _, _, muted) = resolve_colors(theme);
        let title_style = caption_style(theme, muted, self.caption_size, self.uppercase);
        let count_style = caption_style(
            theme,
            with_alpha(muted, COUNT_ALPHA),
            self.caption_size,
            false,
        );

        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            INTRINSIC_WIDTH
        };
        let inner_w = (width - self.padding_x * 2.0).max(0.0);

        // Slots first: each may take up to half the inner width.
        let slot_bc = BoxConstraints::loose(Size::new(inner_w / 2.0, f64::INFINITY));
        let leading_size = self.leading.as_mut().map(|p| p.layout_child(ctx, &slot_bc));
        let trailing_size = self
            .trailing
            .as_mut()
            .map(|p| p.layout_child(ctx, &slot_bc));

        self.count_size = match self.count.as_mut() {
            Some(c) => c.layout(ctx, &count_style, None),
            None => Size::ZERO,
        };

        self.title_x = self.padding_x + leading_size.map_or(0.0, |s| s.width + GAP);
        let trailing_w = trailing_size.map_or(0.0, |s| s.width + GAP);
        let count_w = if self.count.is_some() {
            self.count_size.width + GAP
        } else {
            0.0
        };
        let title_max =
            (width - self.title_x - self.padding_x - trailing_w - count_w).max(TITLE_MIN);
        self.title_size = self.title.layout(ctx, &title_style, Some(title_max as f32));
        self.count_x = self.title_x + self.title_size.width + GAP;

        let text_h = self.title_size.height.max(self.count_size.height);
        let slot_h = leading_size
            .map_or(0.0, |s| s.height)
            .max(trailing_size.map_or(0.0, |s| s.height));
        let floor = self
            .min_height
            .unwrap_or(CONTROL_HEIGHT + CONTROL_PAD_Y * 2.0);
        let height = (text_h + PAD_Y * 2.0)
            .max(floor)
            .max(slot_h + CONTROL_PAD_Y * 2.0);
        let size = bc.constrain(Size::new(width, height));

        if let (Some(p), Some(s)) = (self.leading.as_mut(), leading_size) {
            p.set_origin(Point::new(self.padding_x, (size.height - s.height) / 2.0));
        }
        if let (Some(p), Some(s)) = (self.trailing.as_mut(), trailing_size) {
            p.set_origin(Point::new(
                size.width - self.padding_x - s.width,
                (size.height - s.height) / 2.0,
            ));
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (_, _, divider, _, _, _, _) = resolve_colors(theme);
        let o = ctx.origin();
        let size = ctx.size();

        if let Some(p) = self.leading.as_mut() {
            p.paint_child(ctx, scene);
        }
        let ty = (size.height - self.title_size.height) / 2.0;
        paint_label(
            &self.title,
            o + Vec2::new(self.title_x, ty),
            scene,
            self.color,
        );
        if let Some(count) = &self.count {
            let cy = (size.height - self.count_size.height) / 2.0;
            // An override keeps its own translucency under the count's dimming.
            let ink = self
                .color
                .map(|c| with_alpha(c, c.components[3] * COUNT_ALPHA));
            paint_label(count, o + Vec2::new(self.count_x, cy), scene, ink);
        }
        if let Some(p) = self.trailing.as_mut() {
            p.paint_child(ctx, scene);
        }

        if self.divider {
            let y = o.y + size.height - DIVIDER_WIDTH / 2.0;
            scene.stroke_line(
                Point::new(o.x, y),
                Point::new(o.x + size.width, y),
                DIVIDER_WIDTH,
                divider,
            );
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Not pressable itself: only the slots take input.
        self.route_to_slots(ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let label = match &self.count_text {
            Some(count) => format!("{} {}", self.title_text, count),
            None => self.title_text.clone(),
        };
        ctx.push_container(
            Role::Heading,
            |node| node.set_label(label.as_str()),
            |ctx| {
                if let Some(p) = &self.leading {
                    p.semantics_child(ctx);
                }
                if let Some(p) = &self.trailing {
                    p.semantics_child(ctx);
                }
            },
        );
    }

    frust::authoring::visit_children!(leading, trailing);
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::SizedBox;
    use frust::authoring::PointerPhase;
    use frust::authoring::text::TextContext;
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        strokes: Vec<(Point, Point, Color)>,
        glyph_colors: Vec<Color>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.strokes.push((p0, p1, c));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
        fn draw_glyph_run(&mut self, run: GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
            }
        }
    }

    const WIDTH: f64 = 320.0;

    fn build<S: 'static>(view: &SectionHeaderView<S>) -> SectionHeaderWidget {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout_at(w: &mut SectionHeaderWidget, width: f64, theme: Option<&frust::Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(
            &mut lctx,
            &BoxConstraints::new(Size::new(width, 0.0), Size::new(width, f64::INFINITY)),
        )
    }

    fn layout(w: &mut SectionHeaderWidget, theme: Option<&frust::Theme>) -> Size {
        layout_at(w, WIDTH, theme)
    }

    fn paint(w: &mut SectionHeaderWidget, size: Size, theme: Option<&frust::Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    #[test]
    fn caption_lines_up_with_list_row_titles() {
        let mut w = build(&section_header::<()>("Recent"));
        layout(&mut w, None);
        assert_eq!(w.title_x, ROW_PAD_X);
        let mut padded = build(&section_header::<()>("Recent").padding_x(30.0));
        layout(&mut padded, None);
        assert_eq!(padded.title_x, 30.0);
    }

    #[test]
    fn title_count_and_trailing_lay_out_in_order() {
        let view: SectionHeaderView<()> = section_header("Recent")
            .count("12")
            .trailing(SizedBox::<()>(Some(28.0), Some(28.0)));
        let mut w = build(&view);
        let size = layout(&mut w, None);
        assert_eq!(size.width, WIDTH);
        assert!(size.height >= CONTROL_HEIGHT);
        assert!(w.title_x + w.title_size.width < w.count_x);
        let t = w.trailing.as_ref().unwrap();
        assert!(w.count_x + w.count_size.width <= t.origin().x + 1e-9);
        assert_eq!(t.origin().x + 28.0, WIDTH - ROW_PAD_X, "flush to padding");
        assert_eq!(t.origin().y, (size.height - 28.0) / 2.0, "centred");
    }

    #[test]
    fn height_follows_the_caption_without_slots_and_grows_for_a_tall_slot() {
        let mut plain = build(&section_header::<()>("Recent"));
        let h = layout(&mut plain, None).height;
        assert!(h >= CONTROL_HEIGHT + CONTROL_PAD_Y * 2.0 - 1e-9);
        let mut tall =
            build(&section_header::<()>("Recent").trailing(SizedBox::<()>(Some(20.0), Some(60.0))));
        assert_eq!(layout(&mut tall, None).height, 60.0 + CONTROL_PAD_Y * 2.0);
    }

    #[test]
    fn long_title_ellipsizes_and_leaves_the_trailing_view_alone() {
        let short = build_laid(section_header::<()>("Recent"));
        let long = "an extremely long section caption that cannot fit ".repeat(8);
        let view: SectionHeaderView<()> = section_header(long)
            .count("12")
            .trailing(SizedBox::<()>(Some(40.0), Some(28.0)));
        let mut w = build(&view);
        let size = layout(&mut w, None);
        assert!(
            (w.title_size.height - short.title_size.height).abs() < 1e-6,
            "one line, not wrapped"
        );
        let right = w.title_x + w.title_size.width;
        assert!(right < w.count_x);
        assert!(w.count_x + w.count_size.width <= w.trailing.as_ref().unwrap().origin().x + 1e-3);
        assert_eq!(size.height, short.size_h);
    }

    /// A laid-out header's title size and height.
    struct Laid {
        title_size: Size,
        size_h: f64,
    }

    fn build_laid(view: SectionHeaderView<()>) -> Laid {
        let mut w = build(&view);
        let size = layout(&mut w, None);
        Laid {
            title_size: w.title_size,
            size_h: size.height,
        }
    }

    #[derive(Default)]
    struct Taps {
        button: u32,
    }

    fn ptr(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: frust_core::PointerButton::Primary,
        })
    }

    fn tap_view(_: &mut Taps) -> SectionHeaderView<Taps> {
        section_header("Recent")
            .count("12")
            .trailing(frust::button("+", |s: &mut Taps| s.button += 1))
    }

    #[test]
    fn a_trailing_button_receives_its_tap_and_the_header_takes_none() {
        let mut root: frust_core::RenderRoot<Taps, SectionHeaderView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut tap_view, &mut state);
        let mut tcx = TextContext::new();
        let size = root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
        let button = root
            .inspect()
            .into_iter()
            .find(|n| n.type_name.contains("Button"))
            .expect("the trailing button is in the tree")
            .bounds;
        let on_title = Point::new(ROW_PAD_X + 2.0, size.height / 2.0);
        assert!(!button.contains(on_title));
        root.event(&mut state, &ptr(PointerPhase::Down, on_title));
        root.event(&mut state, &ptr(PointerPhase::Up, on_title));
        assert_eq!(state.button, 0, "the header itself is not pressable");

        let on_button = button.center();
        root.event(&mut state, &ptr(PointerPhase::Down, on_button));
        root.event(&mut state, &ptr(PointerPhase::Up, on_button));
        assert_eq!(state.button, 1);
    }

    #[test]
    fn semantics_is_one_heading_labelled_title_and_count() {
        fn logic(s: &mut Taps) -> SectionHeaderView<Taps> {
            tap_view(s)
        }
        let mut root: frust_core::RenderRoot<Taps, SectionHeaderView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Heading)
            .expect("a heading node");
        assert_eq!(node.label(), Some("Recent 12"));
        assert!(!node.children().is_empty(), "the button keeps its node");
    }

    #[test]
    fn a_non_baseline_theme_changes_the_hairline_colour() {
        let sentinel = Color::from_rgb8(0x12, 0x34, 0x56);
        let mut theme = crate::baseline();
        theme.light.outline_variant = sentinel;
        theme.dark.outline_variant = sentinel;
        let mut w = build(&section_header::<()>("Recent").divider(true));
        let size = layout(&mut w, Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        assert!(rec.strokes.iter().any(|(_, _, c)| *c == sentinel));

        let (_, _, base_divider, _, _, _, _) = resolve_colors(None);
        let mut w = build(&section_header::<()>("Recent").divider(true));
        let size = layout(&mut w, None);
        let rec = paint(&mut w, size, None);
        assert!(rec.strokes.iter().any(|(_, _, c)| *c == base_divider));
        let mut off = build(&section_header::<()>("Recent"));
        let size = layout(&mut off, None);
        assert!(paint(&mut off, size, None).strokes.is_empty());
    }

    #[test]
    fn rebuild_swaps_a_slot() {
        let a: SectionHeaderView<()> =
            section_header("Recent").trailing(SizedBox::<()>(Some(20.0), Some(20.0)));
        let b: SectionHeaderView<()> =
            section_header("Recent").trailing(SizedBox::<()>(Some(40.0), Some(20.0)));
        let mut w = build(&a);
        layout(&mut w, None);
        assert_eq!(w.trailing.as_ref().unwrap().size().width, 20.0);

        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&b, &a, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::LAYOUT));
        layout(&mut w, None);
        assert_eq!(w.trailing.as_ref().unwrap().size().width, 40.0);

        let none: SectionHeaderView<()> = section_header("Recent");
        View::<()>::rebuild(&none, &b, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(w.trailing.is_none());
        View::<()>::rebuild(&a, &none, &mut w, &mut BuildCtx::new(&mut counter));
        layout(&mut w, None);
        assert_eq!(w.trailing.as_ref().unwrap().size().width, 20.0);
    }

    fn rebuild(
        next: &SectionHeaderView<()>,
        prev: &SectionHeaderView<()>,
        w: &mut SectionHeaderWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        View::<()>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    #[test]
    fn min_height_lowers_the_floor_but_never_clips_the_caption() {
        let mut w = build(&section_header::<()>("Recent").min_height(24.0));
        let height = layout(&mut w, None).height;
        assert_eq!(height, (w.title_size.height + PAD_Y * 2.0).max(24.0));
        assert!(height < CONTROL_HEIGHT + CONTROL_PAD_Y * 2.0);

        let mut tiny = build(&section_header::<()>("Recent").min_height(1.0));
        let height = layout(&mut tiny, None).height;
        assert_eq!(height, tiny.title_size.height + PAD_Y * 2.0);

        let mut tall = build(&section_header::<()>("Recent").min_height(80.0));
        assert_eq!(layout(&mut tall, None).height, 80.0);
    }

    #[test]
    fn min_height_still_fits_the_slot_views() {
        for view in [
            section_header::<()>("Recent")
                .min_height(24.0)
                .trailing(SizedBox::<()>(Some(28.0), Some(28.0))),
            section_header::<()>("Recent")
                .min_height(24.0)
                .leading(SizedBox::<()>(Some(28.0), Some(28.0))),
        ] {
            let mut w = build(&view);
            assert_eq!(layout(&mut w, None).height, 28.0 + CONTROL_PAD_Y * 2.0);
        }
    }

    #[test]
    fn caption_size_changes_the_laid_out_text() {
        let plain = build_laid(section_header("Recent"));
        let large = build_laid(section_header("Recent").caption_size(13.0));
        assert!(large.title_size.height > plain.title_size.height);
        assert!(large.title_size.width > plain.title_size.width);

        let mut small = build(&section_header::<()>("Recent").count("12"));
        layout(&mut small, None);
        let mut big = build(
            &section_header::<()>("Recent")
                .count("12")
                .caption_size(13.0),
        );
        layout(&mut big, None);
        assert!(big.count_size.height > small.count_size.height);
    }

    #[test]
    fn unusable_sizes_fall_back_to_the_defaults() {
        for bad in [0.0, -4.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let view = section_header::<()>("Recent")
                .caption_size(bad)
                .min_height(bad);
            assert_eq!(view.caption_size, CAPTION_SIZE, "{bad}");
            assert_eq!(view.min_height, None, "{bad}");
        }
        assert_eq!(
            section_header::<()>("Recent")
                .caption_size(f64::MAX)
                .caption_size,
            CAPTION_SIZE,
            "too large for the text size type"
        );
    }

    #[test]
    fn color_override_is_the_painted_ink() {
        let ink = Color::from_rgb8(0x12, 0x34, 0x56);
        let mut w = build(&section_header::<()>("Recent").count("12").color(ink));
        let size = layout(&mut w, None);
        let rec = paint(&mut w, size, None);
        assert_eq!(rec.glyph_colors.first(), Some(&ink), "title");
        assert_eq!(
            rec.glyph_colors.last(),
            Some(&with_alpha(ink, COUNT_ALPHA)),
            "count"
        );

        let faint = with_alpha(ink, 0.5);
        let mut w = build(&section_header::<()>("Recent").count("12").color(faint));
        let size = layout(&mut w, None);
        let rec = paint(&mut w, size, None);
        assert_eq!(
            rec.glyph_colors.last(),
            Some(&with_alpha(ink, 0.5 * COUNT_ALPHA))
        );
    }

    #[test]
    fn rebuild_repaints_a_color_and_relayouts_the_sizes() {
        let ink = Color::from_rgb8(0x12, 0x34, 0x56);
        let plain: SectionHeaderView<()> = section_header("Recent");
        let mut w = build(&plain);
        let size = layout(&mut w, None);
        let default_colors = paint(&mut w, size, None).glyph_colors;

        let coloured = section_header::<()>("Recent").color(ink);
        assert_eq!(rebuild(&coloured, &plain, &mut w), ChangeFlags::PAINT);
        assert_eq!(paint(&mut w, size, None).glyph_colors, vec![ink]);
        assert_eq!(rebuild(&plain, &coloured, &mut w), ChangeFlags::PAINT);
        assert_eq!(paint(&mut w, size, None).glyph_colors, default_colors);

        let large = section_header::<()>("Recent").caption_size(13.0);
        assert!(rebuild(&large, &plain, &mut w).contains(ChangeFlags::LAYOUT));
        let before = w.title_size;
        layout(&mut w, None);
        assert!(w.title_size.height > before.height);

        let short = section_header::<()>("Recent").min_height(24.0);
        assert!(rebuild(&short, &large, &mut w).contains(ChangeFlags::LAYOUT));
        assert!(layout(&mut w, None).height < size.height);
        assert_eq!(rebuild(&short, &short, &mut w), ChangeFlags::NONE);
    }
}
