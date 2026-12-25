//! Compile-only proof that `frust::authoring` (and its `text`/`scene`
//! submodules) resolve with `frust` as the test target's only dependency —
//! the machine-checked half of the seam's sufficiency claim alongside the
//! `authoring` module's own doctest (`cargo test -p frust-ui --doc`).

use frust::authoring::scene::SceneBuilder;
use frust::authoring::text::TextContext;
use frust::authoring::*;

#[test]
fn seam_items_resolve() {
    // Naming the types is the assertion; this must compile with `frust` as the
    // only dependency of this test target.
    fn _sig(_: &mut LayoutCtx<'_>, _: BoxConstraints) -> Size {
        Size::ZERO
    }
    let _ = std::mem::size_of::<ChildPod>();
    let _ = std::mem::size_of::<FinalCallbacks>();
    let _ = std::mem::size_of::<FinalOutcome>();
    let _ = std::mem::size_of::<TextContext>();
    let _ = std::mem::size_of::<SceneBuilder>();
}

/// A widget that *contributes* an accessibility node, not merely forwards a
/// child's.
///
/// Regression guard for a real gap: `SemanticsCtx::push_node` is
/// `(role: Role, build: impl FnOnce(&mut Node)) -> NodeId`, all three
/// `accesskit` types. Until they were lifted into `authoring` (and
/// `frust::accesskit` added as the whole-crate valve) this was impossible to
/// write without a direct `frust-core`/`accesskit` dependency — and every
/// in-repo consumer only *forwards* semantics, so no migration could have
/// caught it. Keep this compiling.
struct SemanticsContributingWidget;

impl Widget for SemanticsContributingWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(10.0, 10.0))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let _id: NodeId = ctx.push_node(Role::Button, |node: &mut Node| {
            node.set_label("press me");
        });
    }
}

#[test]
fn a_widget_can_contribute_semantics_through_the_facade_alone() {
    let _ = std::mem::size_of::<SemanticsContributingWidget>();
}

/// The `TextContext` accessors' return types must themselves be nameable —
/// `register_fonts() -> Result<Vec<RegisteredFamily>, FontError>`,
/// `shape_cache_stats() -> ShapeCacheStats` and
/// `font_cache_stats() -> FontCacheStats` — as must the UTF-16/byte index
/// bridge between the two `EditingState` types the seam exposes.
#[test]
fn text_surface_is_closed_over_its_own_signatures() {
    fn _register(ctx: &mut frust::authoring::text::TextContext, data: Vec<u8>) {
        let _: Result<
            Vec<frust::authoring::text::RegisteredFamily>,
            frust::authoring::text::FontError,
        > = ctx.register_fonts(data);
        let _: frust::authoring::text::ShapeCacheStats = ctx.shape_cache_stats();
        let _: frust::authoring::text::FontCacheStats = ctx.font_cache_stats();
    }
    let _bridge: fn(&str, usize) -> usize = frust::authoring::text::utf16_to_byte;
    let _back: fn(&str, usize) -> usize = frust::authoring::text::byte_to_utf16;
}

/// `LayoutCtx::window_insets()`/`PaintCtx::window_insets()` return
/// `WindowInsets`; a widget laying itself out around the notch or keyboard
/// must be able to name it.
#[test]
fn inset_vocabulary_resolves() {
    fn _read(ctx: &LayoutCtx<'_>) -> WindowInsets {
        ctx.window_insets()
    }
    let _ = std::mem::size_of::<WindowEdgeInsets>();
}

/// `frust::authoring::text::TextAlign`/`TextOverflow` must be nameable —
/// before this seam, `TextView::align`/`::overflow` took a type an app could
/// call but never construct (`TextAlign` was absent from the `text`
/// pub-use list entirely; `TextOverflow` is the same-shaped gap for the
/// `max_lines`/overflow builder methods).
#[test]
fn text_align_and_overflow_resolve_through_the_facade() {
    use frust::authoring::text::{TextAlign, TextOverflow};
    let _: TextAlign = TextAlign::Center;
    let _: TextOverflow = TextOverflow::Ellipsis;
}

/// `frust::authoring::text::OverflowWrap` must be nameable, so an app can
/// pass it to `TextView::overflow_wrap` and `TextStyle::with_overflow_wrap`.
#[test]
fn overflow_wrap_resolves_through_the_facade() {
    use frust::authoring::text::{OverflowWrap, TextStyle};
    let style = TextStyle::default().with_overflow_wrap(OverflowWrap::Anywhere);
    assert_eq!(style.overflow_wrap, OverflowWrap::Anywhere);
    let _view = frust::text("https://example.com").overflow_wrap(OverflowWrap::Anywhere);
}

/// `frust::authoring::text::TextDecoration` must be nameable, so an app can
/// pass it to `TextView::decoration` and `TextStyle::with_decoration`.
#[test]
fn text_decoration_resolves_through_the_facade() {
    use frust::authoring::text::{TextDecoration, TextStyle};
    let underline = TextDecoration::underline();
    let style = TextStyle::default().with_decoration(underline);
    assert_eq!(style.decoration, underline);
    let _view = frust::text("linked").decoration(TextDecoration::line_through());
}

/// `TextView::max_lines`/`::overflow` are reachable through the flat
/// `frust::text`/`frust::TextView` facade surface (not just `authoring`),
/// composed with `.align()` — the exact combination `TextAlign`'s
/// prior absence from the facade made unreachable without a direct
/// `frust-text` dependency.
#[test]
fn text_view_truncation_builders_resolve_through_the_facade() {
    use frust::authoring::text::{TextAlign, TextOverflow};
    let _view = frust::text("hi")
        .align(TextAlign::Center)
        .max_lines(2)
        .overflow(TextOverflow::Ellipsis);
}

/// A custom image-painting widget can obtain an `&ImageData` from an
/// `ImageSource` using only `frust::authoring` imports — both types are
/// reachable through the facade without reaching for `frust_widgets` or
/// `peniko` directly.
#[test]
fn image_data_accessor_resolves_through_facade() {
    fn _paint_image(source: &ImageSource, scene: &mut dyn PaintScene) {
        let data: &ImageData = source.image_data();
        scene.draw_image(data, Rect::new(0.0, 0.0, 100.0, 100.0));
    }
    let _ = std::mem::size_of::<ImageSource>();
    let _ = std::mem::size_of::<ImageData>();
}

/// The press-state detail types are nameable through the facade, so a
/// press-callback closure can annotate its argument.
#[test]
fn press_detail_types_resolve_through_the_facade() {
    let down = |d: frust::TapDownDetails| d.local_position;
    let up = |d: frust::TapUpDetails| d.local_position;
    let _ = (down, up);
    let _view = frust::GestureDetector::<(), _>(frust::text("hi"))
        .on_tap_down(|_: &mut (), _: frust::TapDownDetails| {})
        .on_tap_up(|_: &mut (), _: frust::TapUpDetails| {})
        .on_tap_cancel(|_: &mut ()| {});
}

/// A plugin asks for a repaint and binds a signal to one through `frust::authoring` alone.
#[test]
fn repaint_request_and_bridge_resolve_through_the_facade() {
    let _request: fn() = frust::authoring::request_repaint;
    let _bridge: fn(fn() -> u32) -> frust::authoring::RepaintBinding =
        frust::authoring::repaint_on::<u32>;
    let _flat: fn() = frust::request_repaint;
}

/// The min/max box resolves through the facade, both as a builder and as its view type.
#[test]
fn constrained_box_resolves_through_the_facade() {
    let _view: frust::ConstrainedBoxView<()> = frust::ConstrainedBox::<()>().min_width(72.0);
    let _child = frust::ConstrainedBox::<()>()
        .max_width(120.0)
        .child(frust::text("hi"));
}

/// The drag-claim call and its axis set resolve through both the flat facade root and
/// `frust::authoring`, so an app or a custom widget can claim a drag with no
/// `frust-widgets` dependency.
#[test]
fn drag_claim_resolves_through_the_facade() {
    let _flat: fn(frust::DragAxes) = frust::claim_drag;
    let _authored: fn(frust::authoring::DragAxes) = frust::authoring::claim_drag;
    let _exclusive: fn(frust::DragAxes) = frust::claim_drag_exclusive;
    let _authored_exclusive: fn(frust::authoring::DragAxes) =
        frust::authoring::claim_drag_exclusive;
    let _ = frust::DragAxes::BOTH | frust::DragAxes::HORIZONTAL;
}

/// The gesture timing and pan constants resolve through the facade's `input` module.
#[test]
fn gesture_timing_constants_resolve_through_the_facade() {
    let _long_press: f64 = frust::input::LONG_PRESS_MS;
    let _double_tap: f64 = frust::input::DOUBLE_TAP_MS;
    let _double_slop: f64 = frust::input::DOUBLE_TAP_SLOP;
    let _pan: f64 = frust::input::PAN_SLOP;
}

/// `TapCounter` resolves through the facade's `input` module and counts a double tap.
#[test]
fn tap_counter_resolves_through_the_facade() {
    use frust::input::TapCounter;
    let mut taps: TapCounter = TapCounter::new();
    let at = frust::kurbo::Point::new(1.0, 1.0);
    taps.press(at, frust::FrameTime::from_nanos(0));
    taps.release(at, frust::FrameTime::from_nanos(0));
    assert_eq!(taps.press(at, frust::FrameTime::from_nanos(50_000_000)), 2);
}

/// `TransitionSpec` is `#[non_exhaustive]`, so an app builds it through the
/// constructors. Every constructor resolves from outside the crate, and each
/// public field can be read and assigned.
#[test]
fn transition_spec_constructors_resolve_through_the_facade() {
    use frust::{Curve, MotionSpring, PageTransition, Timing, TransitionSpec};
    use std::time::Duration;

    let timed = Timing::Duration(Duration::from_millis(300), Curve::Linear);
    let new = TransitionSpec::new(PageTransition::SlideUp, timed);
    assert_eq!(new.preset, PageTransition::SlideUp);
    assert_eq!(new.timing, timed);
    assert_eq!(new.pop_timing, None);

    let popped = new.with_pop_timing(Timing::ThemeDefault);
    assert_eq!(popped.pop_timing, Some(Timing::ThemeDefault));

    let duration = TransitionSpec::duration(PageTransition::IosPush);
    assert_eq!(duration.preset, PageTransition::IosPush);
    assert_eq!(duration.pop_timing, None);

    let spring = TransitionSpec::spring(
        PageTransition::SlideUp,
        MotionSpring {
            damping_ratio: 0.8,
            stiffness: 400.0,
        },
    );
    assert!(matches!(spring.timing, Timing::Spring(_)));

    let themed = TransitionSpec::themed(PageTransition::SlideUp);
    assert_eq!(themed.timing, Timing::ThemeDefault);

    let glyph = TransitionSpec::glyph();
    assert_eq!(glyph.preset, PageTransition::Glyph);

    assert_eq!(TransitionSpec::NONE.preset, PageTransition::None);

    let mut assigned = TransitionSpec::NONE;
    assigned.preset = PageTransition::SlideUp;
    assigned.pop_timing = Some(Timing::ThemeDefault);
    assert_eq!(assigned.preset, PageTransition::SlideUp);
    assert_eq!(assigned.pop_timing, Some(Timing::ThemeDefault));
}

/// `HeroDirective::Morph` is `#[non_exhaustive]`: it is built with
/// `HeroDirective::morph` and matched with a `..` rest pattern from outside
/// `frust-core`.
#[test]
fn hero_morph_constructor_resolves_through_the_facade() {
    use frust::authoring::{HeroDirective, Rect};

    let dest = Rect::new(0.0, 0.0, 100.0, 50.0);
    let directive = HeroDirective::morph(dest, 8.0);
    let HeroDirective::Morph {
        dest: matched,
        radius,
        ..
    } = directive
    else {
        panic!("HeroDirective::morph must build the Morph variant");
    };
    assert_eq!(matched, dest);
    assert_eq!(radius, 8.0);
}

/// The CPU text rasteriser resolves under `frust::text_raster`, whose one `use` holds everything a
/// call needs, and leaves the name `text` to the view function and to an app's own `mod text;`.
#[cfg(feature = "text-raster")]
#[test]
fn text_raster_resolves_through_the_facade() {
    use frust::text_raster::{
        Color, DEFAULT_MAX_PIXELS, MAX_HEIGHT, MAX_WIDTH, RasterizeError, RasterizeOptions,
        RasterizedText, TextContext, TextStyle, rasterize,
    };

    mod text {
        pub(super) const CAPTION: &str = "hi";
    }

    type Rasterize = fn(
        &mut TextContext,
        &str,
        &TextStyle,
        &RasterizeOptions,
    ) -> Result<RasterizedText, RasterizeError>;
    let _draw: Rasterize = rasterize;
    let _style: frust::authoring::text::TextStyle = TextStyle::new(16.0, Color::BLACK);
    assert_eq!(RasterizeOptions::new().max_pixels, DEFAULT_MAX_PIXELS);
    assert!(DEFAULT_MAX_PIXELS < u64::from(MAX_WIDTH) * u64::from(MAX_HEIGHT));
    let _view = frust::text(text::CAPTION);
}
