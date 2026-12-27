//! [`glyph_card`]/[`GlyphCardView`]: the Glyph content card — a `surface`
//! container with a bright hairline border and the `radius-lg` corner, holding
//! up to three optional child-view **slots** stacked vertically: `title`,
//! `desc`, and `footer` (the Glyph design system's `.card` with
//! `.card-title`/`.card-desc`/`.card-footer`).
//!
//! Each slot is an arbitrary child [`frust::View`] (not a fixed text run),
//! so an app composes any content into a card while the card owns only the
//! chrome (background/border/radius/padding) and the vertical stacking. The
//! card itself is non-interactive; events route straight through to whichever
//! slot they hit (a footer button, say), and every present slot's semantics is
//! forwarded (`semantics_child`) under one `GenericContainer` node — the
//! silent-drop rule.
//!
//! # Token resolution
//!
//! - **background** = `surface_container` (Glyph `bg-surface`, "cards, inputs").
//! - **border** = `outline` (Glyph's bright hairline `border-bright`).
//! - **radius** = `shape.large` (Glyph `--radius-lg` = 16px), unless
//!   [`GlyphCardView::radius`] sets it. The fill and the border use the one
//!   radius; a radius set that way is clamped to half the card's shorter edge.
//!
//! Unthemed, each falls back to the literal Glyph **dark** constant.
//!
//! # Spacing
//!
//! The content padding (16px) and the gap between present slots (10px) can be
//! replaced with [`GlyphCardView::padding`] and [`GlyphCardView::slot_gap`].

use frust::authoring::Role;
use frust::authoring::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, SemanticsCtx, View, Widget, any,
};
use frust::{ShapeScale, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

/// Corner-rounding tolerance for the border stroke.
const PATH_TOLERANCE: f64 = 0.1;
/// Content padding on all four edges, in logical px (`.card{padding:16px}`).
const CARD_PADDING: f64 = 16.0;
/// Vertical gap between adjacent present slots, in logical px.
const CARD_SLOT_GAP: f64 = 10.0;
/// Border width, in logical px.
const CARD_BORDER_WIDTH: f64 = 1.0;
/// Unthemed corner-radius fallback — Glyph `--radius-lg` (16px).
const CARD_RADIUS_FALLBACK: f64 = 16.0;

/// Unthemed background — Glyph dark `bg-surface` (`#161a23`).
const CARD_BG: Color = Color::from_rgb8(0x16, 0x1a, 0x23);
/// Unthemed border — Glyph dark `border-bright`/`outline` (`#3e3f44`).
const CARD_BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);

/// A declarative Glyph content card. See the [module docs](self).
pub struct GlyphCardView<State: 'static> {
    title: Option<AnyView<State>>,
    desc: Option<AnyView<State>>,
    footer: Option<AnyView<State>>,
    radius: Option<f64>,
    padding: f64,
    slot_gap: f64,
}

/// Create an empty Glyph card. Chain [`GlyphCardView::title`]/
/// [`GlyphCardView::desc`]/[`GlyphCardView::footer`] to fill its slots.
pub fn glyph_card<State: 'static>() -> GlyphCardView<State> {
    GlyphCardView {
        title: None,
        desc: None,
        footer: None,
        radius: None,
        padding: CARD_PADDING,
        slot_gap: CARD_SLOT_GAP,
    }
}

impl<State: 'static> GlyphCardView<State> {
    /// The corner radius of the card's fill and border, in logical px, in
    /// place of the theme's `shape.large`. A negative or non-finite radius
    /// falls back to the theme.
    pub fn radius(mut self, radius: f64) -> Self {
        self.radius = (radius.is_finite() && radius >= 0.0).then_some(radius);
        self
    }

    /// The content padding on all four edges, in logical px (default 16). A
    /// negative or non-finite value falls back to the default.
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = spacing_or(padding, CARD_PADDING);
        self
    }

    /// The vertical gap between adjacent present slots, in logical px (default
    /// 10). A negative or non-finite value falls back to the default.
    pub fn slot_gap(mut self, slot_gap: f64) -> Self {
        self.slot_gap = spacing_or(slot_gap, CARD_SLOT_GAP);
        self
    }

    /// Set the title slot (the topmost row).
    pub fn title<V: View<State>>(mut self, view: V) -> Self {
        self.title = Some(any(view));
        self
    }

    /// Set the description slot (the middle row).
    pub fn desc<V: View<State>>(mut self, view: V) -> Self {
        self.desc = Some(any(view));
        self
    }

    /// Set the footer slot (the bottom row).
    pub fn footer<V: View<State>>(mut self, view: V) -> Self {
        self.footer = Some(any(view));
        self
    }
}

/// `value` when it is a usable spacing (finite and not negative), else
/// `default`.
fn spacing_or(value: f64, default: f64) -> f64 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        default
    }
}

/// A single reconciled slot: its retained pod plus whether it is present.
#[derive(Default)]
struct Slot {
    pod: Option<ChildPod>,
}

impl frust::authoring::VisitPods for Slot {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        frust::authoring::VisitPods::visit_pods(&self.pod, visitor);
    }
}

impl Slot {
    /// Reconcile this slot against the `(prev, next)` optional child views.
    fn rebuild<State: 'static>(
        &mut self,
        prev: &Option<AnyView<State>>,
        next: &Option<AnyView<State>>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        match (prev, next, self.pod.as_mut()) {
            (Some(p), Some(n), Some(pod)) => frust::authoring::rebuild_child(p, n, pod, ctx),
            (None, Some(n), _) => {
                self.pod = Some(frust::authoring::build_child(n, ctx));
                ChangeFlags::LAYOUT | ChangeFlags::PAINT
            }
            (Some(p), None, Some(_)) => {
                if let Some(mut pod) = self.pod.take() {
                    frust::authoring::teardown_child(p, &mut pod, ctx);
                }
                ChangeFlags::LAYOUT | ChangeFlags::PAINT
            }
            _ => ChangeFlags::NONE,
        }
    }
}

/// The retained widget for a [`GlyphCardView`].
pub struct GlyphCardWidget<State: 'static> {
    title: Slot,
    desc: Slot,
    footer: Slot,
    /// The radius override; `None` follows the theme.
    radius: Option<f64>,
    /// Content padding on all four edges.
    padding: f64,
    /// Vertical gap between adjacent present slots.
    slot_gap: f64,
    _state: std::marker::PhantomData<State>,
}

impl<State: 'static> GlyphCardWidget<State> {
    /// Iterate every present slot pod in paint order (title, desc, footer).
    fn pods_mut(&mut self) -> impl Iterator<Item = &mut ChildPod> {
        [
            self.title.pod.as_mut(),
            self.desc.pod.as_mut(),
            self.footer.pod.as_mut(),
        ]
        .into_iter()
        .flatten()
    }
}

impl<State: 'static> View<State> for GlyphCardView<State> {
    type Element = GlyphCardWidget<State>;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphCardWidget<State> {
        let mk = |v: &Option<AnyView<State>>, ctx: &mut BuildCtx<'_>| Slot {
            pod: v
                .as_ref()
                .map(|view| frust::authoring::build_child(view, ctx)),
        };
        GlyphCardWidget {
            title: mk(&self.title, ctx),
            desc: mk(&self.desc, ctx),
            footer: mk(&self.footer, ctx),
            radius: self.radius,
            padding: self.padding,
            slot_gap: self.slot_gap,
            _state: std::marker::PhantomData,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphCardWidget<State>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        flags |= element.title.rebuild(&prev.title, &self.title, ctx);
        flags |= element.desc.rebuild(&prev.desc, &self.desc, ctx);
        flags |= element.footer.rebuild(&prev.footer, &self.footer, ctx);
        if element.radius != self.radius {
            element.radius = self.radius;
            flags |= ChangeFlags::PAINT;
        }
        if element.padding != self.padding || element.slot_gap != self.slot_gap {
            element.padding = self.padding;
            element.slot_gap = self.slot_gap;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut GlyphCardWidget<State>, ctx: &mut BuildCtx<'_>) {
        for (view, slot) in [
            (&self.title, &mut element.title),
            (&self.desc, &mut element.desc),
            (&self.footer, &mut element.footer),
        ] {
            if let (Some(v), Some(pod)) = (view.as_ref(), slot.pod.as_mut()) {
                frust::authoring::teardown_child(v, pod, ctx);
            }
        }
    }
}

fn resolve_chrome(theme: Option<&Theme>) -> (Color, Color) {
    match theme {
        Some(theme) => {
            let s = theme.scheme();
            (s.surface_container, s.outline)
        }
        None => (CARD_BG, CARD_BORDER),
    }
}

fn resolve_radius(theme: Option<&Theme>, size: Size, explicit: Option<f64>) -> f64 {
    if let Some(radius) = explicit {
        return radius.min(size.width.min(size.height) / 2.0);
    }
    match theme {
        Some(theme) => ShapeScale::resolve(theme.shape.large, size.width, size.height),
        None => CARD_RADIUS_FALLBACK,
    }
}

impl<State: 'static> Widget for GlyphCardWidget<State> {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let (padding, slot_gap) = (self.padding, self.slot_gap);
        let inner_max_w = (bc.max().width - padding * 2.0).max(0.0);
        let inner_bc = BoxConstraints::new(Size::ZERO, Size::new(inner_max_w, f64::INFINITY));

        let mut y = padding;
        let mut max_child_w = 0.0f64;
        let mut first = true;
        for pod in self.pods_mut() {
            if !first {
                y += slot_gap;
            }
            first = false;
            let child_size = pod.layout_child(ctx, &inner_bc);
            pod.set_origin(Point::new(padding, y));
            y += child_size.height;
            max_child_w = max_child_w.max(child_size.width);
        }

        let width = max_child_w + padding * 2.0;
        let height = if first {
            // No slots: a minimal padded box.
            padding * 2.0
        } else {
            y + padding
        };
        bc.constrain(Size::new(width, height))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (bg, border) = resolve_chrome(theme);
        let radius = resolve_radius(theme, ctx.size(), self.radius);
        let o = ctx.origin();
        let size = ctx.size();

        scene.fill_rounded_rect(o, size, radius, bg);
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        scene.stroke_path(o, &path, CARD_BORDER_WIDTH, &Brush::Solid(border));

        for pod in self.pods_mut() {
            pod.paint_child(ctx, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Broadcast-first, then active-pod (a captured gesture must not
        // re-hit-test), then focus-routed, then reverse-paint-order hit test —
        // the same contract as `frust::authoring::route_event`, over this
        // widget's named optional slots.
        if event.is_broadcast() {
            for pod in self.pods_mut() {
                // Never consumed: every slot gets it, results discarded.
                pod.event_child(ctx, event);
            }
            return EventResult::Ignored;
        }
        if let Some(pod) = self.pods_mut().find(|p| p.is_active()) {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        if event.is_focus_routed() {
            if let Some(pod) = self.pods_mut().find(|p| p.is_focused()) {
                return pod.event_child(ctx, event);
            }
            return EventResult::Ignored;
        }
        let position = event.position();
        let mut pods: Vec<&mut ChildPod> = self.pods_mut().collect();
        for pod in pods.iter_mut().rev() {
            if pod.contains(position) && pod.event_child(ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_container(
            Role::GenericContainer,
            |_| {},
            |ctx| {
                for slot in [&self.title, &self.desc, &self.footer] {
                    if let Some(pod) = slot.pod.as_ref() {
                        pod.semantics_child(ctx);
                    }
                }
            },
        );
    }

    frust::authoring::visit_children!(title, desc, footer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::Brightness;
    use frust::authoring::text::TextContext;
    use frust::text;
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        rrects: Vec<(Point, Size, f64, Color)>,
        strokes: Vec<Color>,
        stroke_paths: Vec<kurbo::BezPath>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn stroke_path(&mut self, _o: Point, path: &kurbo::BezPath, _width: f64, brush: &Brush) {
            self.stroke_paths.push(path.clone());
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn draw_glyph_run(&mut self, _run: frust::authoring::scene::GlyphRun) {}
    }

    fn build<S: 'static>(view: &GlyphCardView<S>) -> GlyphCardWidget<S> {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout_and_paint<S: 'static>(
        widget: &mut GlyphCardWidget<S>,
        theme: Option<&Theme>,
    ) -> Recorder {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        let size = widget.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 400.0)));
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        widget.paint(&mut pctx, &mut rec);
        rec
    }

    #[test]
    fn unthemed_chrome_uses_fallback_constants() {
        let view: GlyphCardView<()> = glyph_card().title(text("Hello"));
        let mut w = build(&view);
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[0].3, CARD_BG);
        assert_eq!(rec.rrects[0].2, CARD_RADIUS_FALLBACK);
        assert_eq!(rec.strokes[0], CARD_BORDER);
    }

    #[test]
    fn glyph_dark_and_light_chrome_differ() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(Brightness::Light);
        let view: GlyphCardView<()> = glyph_card().title(text("Hi"));
        let mut wd = build(&view);
        let mut wl = build(&view);
        let rec_d = layout_and_paint(&mut wd, Some(&dark));
        let rec_l = layout_and_paint(&mut wl, Some(&light));
        assert_eq!(rec_d.rrects[0].3, dark.scheme().surface_container);
        assert_eq!(rec_d.strokes[0], dark.scheme().outline);
        assert_eq!(rec_l.rrects[0].3, light.scheme().surface_container);
        assert_ne!(rec_d.rrects[0].3, rec_l.rrects[0].3);
    }

    /// The outline a border of `radius` strokes around a card of `size`.
    fn border_path(size: Size, radius: f64) -> kurbo::BezPath {
        RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), radius)
            .to_path(PATH_TOLERANCE)
    }

    #[test]
    fn a_radius_override_reaches_the_fill_and_border_in_both_themes() {
        let view: GlyphCardView<()> = glyph_card().radius(6.0).title(text("Hello"));
        let mut w = build(&view);
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[0].2, 6.0, "unthemed");
        assert_eq!(rec.stroke_paths[0], border_path(rec.rrects[0].1, 6.0));

        let light = crate::baseline().with_brightness(Brightness::Light);
        let mut wl = build(&view);
        let rec_l = layout_and_paint(&mut wl, Some(&light));
        assert_eq!(rec_l.rrects[0].2, 6.0, "the override wins over shape.large");
        assert_eq!(rec_l.stroke_paths[0], border_path(rec_l.rrects[0].1, 6.0));
    }

    #[test]
    fn a_radius_override_clamps_to_half_the_shorter_edge() {
        // An 80 x 20 title gives a 112 x 52 card: half the shorter edge is 26.
        let view: GlyphCardView<()> = glyph_card()
            .radius(1000.0)
            .title(frust::SizedBox::<()>(Some(80.0), Some(20.0)));
        let mut w = build(&view);
        let rec = layout_and_paint(&mut w, None);
        assert_eq!(rec.rrects[0].2, 26.0);
    }

    #[test]
    fn a_negative_or_non_finite_radius_falls_back_to_the_theme() {
        for bad in [-4.0, f64::NAN, f64::INFINITY] {
            let view: GlyphCardView<()> = glyph_card().radius(bad).title(text("Hello"));
            let mut w = build(&view);
            let rec = layout_and_paint(&mut w, None);
            assert_eq!(rec.rrects[0].2, CARD_RADIUS_FALLBACK, "radius {bad}");
        }
    }

    #[test]
    fn rebuild_reacts_to_a_radius_change() {
        let plain: GlyphCardView<()> = glyph_card().title(text("Hello"));
        let round: GlyphCardView<()> = glyph_card().radius(8.0).title(text("Hello"));
        let mut w = build(&plain);
        let mut counter = 0u64;
        let flags = <GlyphCardView<()> as View<()>>::rebuild(
            &round,
            &plain,
            &mut w,
            &mut BuildCtx::new(&mut counter),
        );
        assert!(flags.contains(ChangeFlags::PAINT));
        assert_eq!(w.radius, Some(8.0));
    }

    #[test]
    fn slots_stack_vertically_with_gaps() {
        let view: GlyphCardView<()> = glyph_card()
            .title(frust::SizedBox::<()>(Some(80.0), Some(20.0)))
            .desc(frust::SizedBox::<()>(Some(60.0), Some(30.0)))
            .footer(frust::SizedBox::<()>(Some(100.0), Some(10.0)));
        let mut w = build(&view);
        let mut lctx = LayoutCtx::new();
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 400.0)));
        // Widest child (100) + padding both sides.
        assert_eq!(size.width, 100.0 + CARD_PADDING * 2.0);
        // 3 rows (20+30+10) + 2 gaps + top/bottom padding.
        let expected_h = 20.0 + 30.0 + 10.0 + CARD_SLOT_GAP * 2.0 + CARD_PADDING * 2.0;
        assert_eq!(size.height, expected_h);
        assert_eq!(w.title.pod.as_ref().unwrap().origin().y, CARD_PADDING);
        assert_eq!(
            w.desc.pod.as_ref().unwrap().origin().y,
            CARD_PADDING + 20.0 + CARD_SLOT_GAP
        );
    }

    /// Three fixed slots, so layouts differ only by the card's spacing.
    fn spaced_card() -> GlyphCardView<()> {
        glyph_card()
            .title(frust::SizedBox::<()>(Some(80.0), Some(20.0)))
            .desc(frust::SizedBox::<()>(Some(60.0), Some(30.0)))
            .footer(frust::SizedBox::<()>(Some(100.0), Some(10.0)))
    }

    /// The card size and the three slot origins.
    fn spacing_layout(w: &mut GlyphCardWidget<()>) -> (Size, [Point; 3]) {
        let mut lctx = LayoutCtx::new();
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 400.0)));
        let origin = |slot: &Slot| slot.pod.as_ref().unwrap().origin();
        (size, [origin(&w.title), origin(&w.desc), origin(&w.footer)])
    }

    #[test]
    fn padding_and_slot_gap_overrides_move_the_inner_layout() {
        let (size, origins) = spacing_layout(&mut build(&spaced_card()));
        assert_eq!(size, Size::new(132.0, 112.0));
        assert_eq!(origins[2], Point::new(16.0, 86.0));

        let tight = spaced_card().padding(14.0).slot_gap(4.0);
        let (size, origins) = spacing_layout(&mut build(&tight));
        assert_eq!(size, Size::new(128.0, 96.0));
        assert_eq!(
            origins,
            [
                Point::new(14.0, 14.0),
                Point::new(14.0, 38.0),
                Point::new(14.0, 72.0),
            ]
        );
    }

    #[test]
    fn a_negative_or_non_finite_spacing_falls_back_to_the_default() {
        for bad in [-4.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let view = spaced_card()
                .padding(14.0)
                .padding(bad)
                .slot_gap(4.0)
                .slot_gap(bad);
            assert_eq!(view.padding, CARD_PADDING, "padding {bad}");
            assert_eq!(view.slot_gap, CARD_SLOT_GAP, "slot gap {bad}");
        }
        let view = spaced_card().padding(0.0).slot_gap(0.0);
        assert_eq!((view.padding, view.slot_gap), (0.0, 0.0), "zero is kept");
    }

    #[test]
    fn rebuild_relayouts_on_a_spacing_change() {
        for next in [spaced_card().padding(14.0), spaced_card().slot_gap(4.0)] {
            let plain = spaced_card();
            let mut w = build(&plain);
            let mut counter = 0u64;
            let flags =
                View::<()>::rebuild(&next, &plain, &mut w, &mut BuildCtx::new(&mut counter));
            assert!(flags.contains(ChangeFlags::LAYOUT | ChangeFlags::PAINT));
            assert_eq!((w.padding, w.slot_gap), (next.padding, next.slot_gap));
        }
    }

    #[test]
    fn footer_slot_receives_press_events() {
        #[derive(Default)]
        struct Counter {
            presses: u32,
        }
        let view: GlyphCardView<Counter> = glyph_card()
            .title(frust::SizedBox::<Counter>(Some(80.0), Some(20.0)))
            .footer(frust::button::<Counter, _>("go", |s: &mut Counter| {
                s.presses += 1
            }));
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 400.0)));

        let footer_origin = w.footer.pod.as_ref().unwrap().origin();
        let mut state = Counter::default();
        let ev = |phase, x: f64, y: f64| {
            InputEvent::Pointer(frust_core::PointerEvent {
                phase,
                position: Point::new(x, y),
                button: frust_core::PointerButton::Primary,
            })
        };
        let dispatch = |w: &mut GlyphCardWidget<Counter>, state: &mut Counter, e: &InputEvent| {
            let sa: &mut dyn Any = state;
            let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(400.0, 400.0));
            w.event(&mut ctx, e)
        };
        dispatch(
            &mut w,
            &mut state,
            &ev(
                frust_core::PointerPhase::Down,
                footer_origin.x + 4.0,
                footer_origin.y + 4.0,
            ),
        );
        dispatch(
            &mut w,
            &mut state,
            &ev(
                frust_core::PointerPhase::Up,
                footer_origin.x + 4.0,
                footer_origin.y + 4.0,
            ),
        );
        assert_eq!(state.presses, 1);
    }

    #[test]
    fn removing_a_slot_on_rebuild_tears_it_down() {
        let with_desc: GlyphCardView<()> = glyph_card().title(text("t")).desc(text("d"));
        let mut w = build(&with_desc);
        assert!(w.desc.pod.is_some());
        let without_desc: GlyphCardView<()> = glyph_card().title(text("t"));
        let mut counter = 0u64;
        <GlyphCardView<()> as View<()>>::rebuild(
            &without_desc,
            &with_desc,
            &mut w,
            &mut BuildCtx::new(&mut counter),
        );
        assert!(w.desc.pod.is_none());
        assert!(w.title.pod.is_some());
    }

    #[test]
    fn inspect_surfaces_only_the_filled_slots() {
        // Regression coverage for the hand-written `Slot` `VisitPods` impl
        // (ported from crates/frust-widgets/tests/visit_children.rs, which
        // covered this shape before the design-system extraction). If
        // `Slot::visit_pods` ever stopped forwarding to its `pod` field —
        // dropping a filled slot — `RenderRoot::inspect()` would silently
        // stop reporting it too (the exact regression `WidgetTree::inspect`/
        // devtools depend on this seam to never allow): the node list below
        // would fall from 3 entries to 1, and the child count from 2 to 0.
        fn logic(_s: &mut ()) -> GlyphCardView<()> {
            glyph_card().title(text("t")).desc(text("d"))
        }
        let mut root: frust_core::RenderRoot<(), GlyphCardView<()>> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(300.0, 300.0), &mut tcx as &mut dyn Any);
        let nodes = root.inspect();

        let short_names: Vec<&str> = nodes
            .iter()
            .map(|n| {
                let bare = n.type_name.split('<').next().unwrap_or(n.type_name);
                bare.rsplit("::").next().unwrap_or(bare)
            })
            .collect();
        assert_eq!(
            short_names,
            vec!["GlyphCardWidget", "TextWidget", "TextWidget"],
            "the empty footer slot contributes nothing"
        );
        assert_eq!(nodes[0].children.len(), 2);
    }

    #[test]
    fn semantics_forwards_every_present_slot_under_a_container() {
        fn logic(_s: &mut ()) -> GlyphCardView<()> {
            glyph_card().title(text("Title")).desc(text("Desc"))
        }
        let mut root: frust_core::RenderRoot<(), GlyphCardView<()>> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(300.0, 300.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::GenericContainer)
            .expect("card contributes a Role::GenericContainer node");
        assert_eq!(
            node.children().len(),
            2,
            "both present slots are semantics children"
        );
    }
}
