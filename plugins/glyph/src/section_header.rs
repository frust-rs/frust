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

use frust::Theme;
use frust::authoring::text::{FontWeight, TextStyle};
use frust::authoring::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, Role, SemanticsCtx, View, Widget,
};
use kurbo::{Point, Size, Vec2};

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
}

/// The text painted for `title`.
fn display_title(title: &str, uppercase: bool) -> String {
    if uppercase {
        title.to_uppercase()
    } else {
        title.to_owned()
    }
}

/// The caption's style: the list's meta style, smaller and medium weight,
/// tracked when uppercased; family from the theme's `labelSmall` role.
fn caption_style(theme: Option<&Theme>, color: peniko::Color, uppercase: bool) -> TextStyle {
    let base = meta_style(theme, color)
        .with_size(CAPTION_SIZE)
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
        let title_style = caption_style(theme, muted, self.uppercase);
        let count_style = caption_style(theme, with_alpha(muted, COUNT_ALPHA), false);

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
        let height = (text_h + PAD_Y * 2.0)
            .max(CONTROL_HEIGHT + CONTROL_PAD_Y * 2.0)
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
        self.title.paint(o + Vec2::new(self.title_x, ty), scene);
        if let Some(count) = &self.count {
            let cy = (size.height - self.count_size.height) / 2.0;
            count.paint(o + Vec2::new(self.count_x, cy), scene);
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
    use peniko::{Brush, Color};
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        strokes: Vec<(Point, Point, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.strokes.push((p0, p1, c));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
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
}
