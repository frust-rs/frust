//! Glyph key cap and menu-item shortcut text.
//!
//! [`glyph_kbd`] is one small outlined cap, the kind that labels a keyboard
//! shortcut hint (for example the Command-K hint of a command palette):
//! no fill, a 1 px outline at about 18% of the ink, a 4 px radius, 2 x 6 px
//! padding and about 10 px text in the theme's monospace face
//! ([`Theme::monospace_family`]). [`glyph_kbd_chord`] draws one cap per part
//! with a thin gap between them, and [`glyph_kbd_for`] formats a
//! [`frust::Chord`] with [`Chord::display`](frust::Chord::display), which
//! already yields the Apple symbols on macOS and iOS and `Ctrl+K` style text
//! elsewhere.
//!
//! The names carry a `glyph` prefix so an app that glob-imports both this
//! crate and the shadcn plugin (which exports `kbd` / `KbdView`) stays
//! unambiguous.
//!
//! # Not interactive
//!
//! A key cap is a label. It takes no pointer or key events. Its semantics
//! node is a [`Role::Label`] carrying the cap text, and
//! [`decorative(true)`](GlyphKbdView::decorative) drops that node entirely for
//! a hint whose meaning is already spoken elsewhere.
//!
//! # Painter for other widgets
//!
//! Menus (and later the command palette) draw caps without mounting a child
//! widget through the crate-internal [`KbdCaps`]: `measure` at layout, `paint`
//! at an origin.
//!
//! # Theming
//!
//! Ink comes from `on_surface` (`on_surface_variant` when muted), the radius
//! from the shape scale's `extra_small`, the face from the theme's monospace
//! family; each has an unthemed fallback constant.

use frust::authoring::text::{FontFamily, FontWeight, GenericSlot, TextStyle};
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, Role, SemanticsCtx,
    View, Widget,
};
use frust::{Chord, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use crate::list::GlyphLabel;

/// Gap between two caps of one chord, in logical px.
const KBD_GAP: f64 = 2.0;
/// Outline width.
const KBD_BORDER_WIDTH: f64 = 1.0;
/// Outline strength relative to the ink.
const KBD_BORDER_ALPHA: f32 = 0.18;
/// Unthemed corner radius.
const KBD_RADIUS: f64 = 4.0;
/// Corner-rounding tolerance for the outline path.
const PATH_TOLERANCE: f64 = 0.1;
/// Unthemed full-strength ink (Glyph dark `fg`).
const INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
/// Unthemed muted ink (Glyph dark `fg-muted`).
const INK_MUTED: Color = Color::from_rgb8(0x9a, 0x9c, 0xa6);

/// The size of a key cap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlyphKbdSize {
    /// About 10 px text, 2 x 6 px padding (the default).
    #[default]
    Small,
    /// About 12 px text, 3 x 7 px padding.
    Medium,
}

impl GlyphKbdSize {
    fn font_size(self) -> f32 {
        match self {
            GlyphKbdSize::Small => 10.0,
            GlyphKbdSize::Medium => 12.0,
        }
    }

    fn pad_x(self) -> f64 {
        match self {
            GlyphKbdSize::Small => 6.0,
            GlyphKbdSize::Medium => 7.0,
        }
    }

    fn pad_y(self) -> f64 {
        match self {
            GlyphKbdSize::Small => 2.0,
            GlyphKbdSize::Medium => 3.0,
        }
    }
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

fn resolve_ink(theme: Option<&Theme>, muted: bool) -> Color {
    match (theme, muted) {
        (Some(t), false) => t.scheme().on_surface,
        (Some(t), true) => t.scheme().on_surface_variant,
        (None, false) => INK,
        (None, true) => INK_MUTED,
    }
}

fn resolve_radius(theme: Option<&Theme>) -> f64 {
    theme.map_or(KBD_RADIUS, |t| t.shape.extra_small)
}

/// Glyph's UI face stack (IBM Plex Mono): the unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

fn cap_style(theme: Option<&Theme>, size: GlyphKbdSize, ink: Color) -> TextStyle {
    TextStyle::new(size.font_size(), ink)
        .with_family(theme.map_or_else(ui_face, Theme::monospace_family))
        .with_weight(FontWeight::REGULAR)
}

/// The crate-internal key-cap painter: a row of outlined caps measured at
/// layout and painted at an origin, so a widget can draw caps without
/// mounting a child.
///
/// ```ignore
/// let mut caps = KbdCaps::new(vec!["Cmd".into(), "K".into()], GlyphKbdSize::Small, true);
/// let size = caps.measure(ctx);            // at layout
/// caps.paint(origin, theme, scene);        // at paint; `theme` as at layout
/// ```
pub(crate) struct KbdCaps {
    parts: Vec<String>,
    size: GlyphKbdSize,
    muted: bool,
    labels: Vec<GlyphLabel>,
    label_sizes: Vec<Size>,
    total: Size,
}

impl KbdCaps {
    pub(crate) fn new(parts: Vec<String>, size: GlyphKbdSize, muted: bool) -> Self {
        let labels = parts.iter().map(GlyphLabel::new).collect();
        let label_sizes = vec![Size::ZERO; parts.len()];
        Self {
            parts,
            size,
            muted,
            labels,
            label_sizes,
            total: Size::ZERO,
        }
    }

    /// Shape every cap's text under the live theme and return the total size
    /// (caps side by side with [`KBD_GAP`] between them).
    pub(crate) fn measure(&mut self, ctx: &mut LayoutCtx) -> Size {
        let style = {
            let theme = Theme::from_layout_ctx(ctx);
            cap_style(theme, self.size, resolve_ink(theme, self.muted))
        };
        let (pad_x, pad_y) = (self.size.pad_x(), self.size.pad_y());
        let mut width = 0.0;
        let mut height: f64 = 0.0;
        for (label, slot) in self.labels.iter_mut().zip(self.label_sizes.iter_mut()) {
            *slot = label.layout(ctx, &style, None);
            width += slot.width + 2.0 * pad_x;
            height = height.max(slot.height + 2.0 * pad_y);
        }
        if self.labels.len() > 1 {
            width += KBD_GAP * (self.labels.len() - 1) as f64;
        }
        self.total = Size::new(width, height);
        self.total
    }

    /// The size from the last [`measure`](Self::measure).
    pub(crate) fn size_measured(&self) -> Size {
        self.total
    }

    /// Paint the caps with their top-left corner at `origin`.
    pub(crate) fn paint(&self, origin: Point, theme: Option<&Theme>, scene: &mut dyn PaintScene) {
        let ink = resolve_ink(theme, self.muted);
        let border = Brush::Solid(with_alpha(ink, KBD_BORDER_ALPHA));
        let radius = resolve_radius(theme);
        let (pad_x, pad_y) = (self.size.pad_x(), self.size.pad_y());
        let mut x = origin.x;
        for (label, label_size) in self.labels.iter().zip(&self.label_sizes) {
            let cap = Size::new(label_size.width + 2.0 * pad_x, self.total.height);
            let cap_origin = Point::new(x, origin.y);
            let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, cap), radius);
            scene.stroke_path(
                cap_origin,
                &rr.to_path(PATH_TOLERANCE),
                KBD_BORDER_WIDTH,
                &border,
            );
            label.paint(
                Point::new(
                    cap_origin.x + pad_x,
                    cap_origin.y + (cap.height - label_size.height - 2.0 * pad_y) / 2.0 + pad_y,
                ),
                scene,
            );
            x += cap.width + KBD_GAP;
        }
    }

    /// The caps' text joined for a screen reader.
    pub(crate) fn spoken(parts: &[String]) -> String {
        parts.join(" ")
    }
}

/// A declarative Glyph key cap (or chord of caps). See the [module docs](self).
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphKbdView {
    parts: Vec<String>,
    size: GlyphKbdSize,
    muted: bool,
    decorative: bool,
}

/// One outlined key cap labelled `keys` (for example `"⌘K"`).
pub fn glyph_kbd(keys: impl Into<String>) -> GlyphKbdView {
    glyph_kbd_chord(vec![keys.into()])
}

/// One cap per part with a thin gap (for example `["Cmd", "K"]`).
pub fn glyph_kbd_chord(parts: Vec<String>) -> GlyphKbdView {
    GlyphKbdView {
        parts,
        size: GlyphKbdSize::Small,
        muted: false,
        decorative: false,
    }
}

/// One cap labelled with `chord` as [`Chord::display`] formats it.
pub fn glyph_kbd_for(chord: &Chord) -> GlyphKbdView {
    glyph_kbd(chord.display())
}

impl GlyphKbdView {
    /// Pick the cap size (default [`GlyphKbdSize::Small`]).
    pub fn size(mut self, size: GlyphKbdSize) -> Self {
        self.size = size;
        self
    }

    /// Draw in the muted ink (default `false`).
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// Hide the caps from assistive technology (default `false`).
    pub fn decorative(mut self, decorative: bool) -> Self {
        self.decorative = decorative;
        self
    }
}

/// The retained widget for a [`GlyphKbdView`].
pub struct GlyphKbdWidget {
    caps: KbdCaps,
    decorative: bool,
}

impl<State: 'static> View<State> for GlyphKbdView {
    type Element = GlyphKbdWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> GlyphKbdWidget {
        GlyphKbdWidget {
            caps: KbdCaps::new(self.parts.clone(), self.size, self.muted),
            decorative: self.decorative,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphKbdWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.parts != self.parts || prev.size != self.size || prev.muted != self.muted {
            element.caps = KbdCaps::new(self.parts.clone(), self.size, self.muted);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.decorative != self.decorative {
            element.decorative = self.decorative;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }
}

impl Widget for GlyphKbdWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.caps.measure(ctx);
        bc.constrain(size)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        self.caps.paint(ctx.origin(), theme, scene);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if self.decorative {
            return;
        }
        let text = KbdCaps::spoken(&self.caps.parts);
        ctx.push_node(Role::Label, |node| {
            node.set_label(text.as_str());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::Brightness;
    use frust::authoring::text::TextContext;
    use frust::authoring::{Key, Modifiers};
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        strokes: Vec<(Point, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_path(&mut self, o: Point, _p: &kurbo::BezPath, _w: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push((o, *c));
            }
        }
    }

    fn build(view: &GlyphKbdView) -> GlyphKbdWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn lay(w: &mut GlyphKbdWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 100.0)))
    }

    fn size_of(view: &GlyphKbdView) -> Size {
        lay(&mut build(view), None)
    }

    #[test]
    fn one_cap_is_text_plus_padding() {
        let size = size_of(&glyph_kbd("K"));
        assert!(size.width >= 12.0, "width {}", size.width);
        assert!(size.height >= 4.0, "height {}", size.height);
    }

    #[test]
    fn three_parts_are_three_caps_and_two_gaps() {
        let one = |s: &str| size_of(&glyph_kbd(s));
        let three = size_of(&glyph_kbd_chord(vec![
            "Ctrl".into(),
            "Shift".into(),
            "P".into(),
        ]));
        let expected = one("Ctrl").width + one("Shift").width + one("P").width + 2.0 * KBD_GAP;
        assert!((three.width - expected).abs() < 1e-6, "{three:?}");
        let tallest = one("Ctrl")
            .height
            .max(one("Shift").height)
            .max(one("P").height);
        assert!((three.height - tallest).abs() < 1e-6);
    }

    #[test]
    fn medium_is_larger_than_small() {
        let small = size_of(&glyph_kbd("K").size(GlyphKbdSize::Small));
        let medium = size_of(&glyph_kbd("K").size(GlyphKbdSize::Medium));
        assert!(medium.width > small.width);
        assert!(medium.height > small.height);
        assert_eq!(size_of(&glyph_kbd("K")), small, "Small is the default");
    }

    #[test]
    fn for_chord_matches_display() {
        let chord = Chord::new(
            Key::Character("k".into()),
            Modifiers {
                meta: true,
                ..Modifiers::default()
            },
        );
        assert_eq!(glyph_kbd_for(&chord), glyph_kbd(chord.display()));
    }

    #[test]
    fn muted_and_decorative_are_builders() {
        let view = glyph_kbd("K").muted(true).decorative(true);
        assert!(view.muted && view.decorative);
        assert_ne!(view, glyph_kbd("K"));
    }

    #[test]
    fn unthemed_outline_is_the_ink_at_eighteen_percent() {
        let mut w = build(&glyph_kbd("K"));
        let size = lay(&mut w, None);
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::new(5.0, 7.0), size);
        w.paint(&mut pctx, &mut rec);
        assert_eq!(rec.strokes.len(), 1);
        assert_eq!(rec.strokes[0].0, Point::new(5.0, 7.0));
        assert_eq!(rec.strokes[0].1, with_alpha(INK, KBD_BORDER_ALPHA));
    }

    #[test]
    fn one_outline_per_part_and_muted_uses_the_muted_ink() {
        let mut w = build(&glyph_kbd_chord(vec!["Cmd".into(), "K".into()]).muted(true));
        let size = lay(&mut w, None);
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, size);
        w.paint(&mut pctx, &mut rec);
        assert_eq!(rec.strokes.len(), 2);
        assert!(rec.strokes[1].0.x > rec.strokes[0].0.x);
        assert_eq!(rec.strokes[0].1, with_alpha(INK_MUTED, KBD_BORDER_ALPHA));
    }

    #[test]
    fn non_baseline_theme_supplies_ink() {
        let theme = Theme::neutral().with_brightness(Brightness::Light);
        let mut w = build(&glyph_kbd("K"));
        let size = lay(&mut w, Some(&theme));
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, size).with_theme(&theme);
        w.paint(&mut pctx, &mut rec);
        assert_eq!(
            rec.strokes[0].1,
            with_alpha(theme.scheme().on_surface, KBD_BORDER_ALPHA)
        );
    }

    #[test]
    fn semantics_is_a_label_unless_decorative() {
        fn labels(view: GlyphKbdView) -> Vec<String> {
            let mut root: frust_core::RenderRoot<(), GlyphKbdView> = frust_core::RenderRoot::new();
            let mut state = ();
            let mut view = Some(view);
            root.rebuild(&mut |_s: &mut ()| view.take().unwrap(), &mut state);
            let mut tcx = TextContext::new();
            root.layout_with_text(Size::new(200.0, 200.0), &mut tcx as &mut dyn Any);
            root.semantics()
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::Label)
                .filter_map(|(_, n)| n.label().map(str::to_owned))
                .collect()
        }
        let chord = glyph_kbd_chord(vec!["Cmd".into(), "K".into()]);
        assert_eq!(labels(chord.clone()), ["Cmd K"]);
        assert!(labels(chord.decorative(true)).is_empty());
    }
}
