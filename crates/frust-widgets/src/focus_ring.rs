//! The keyboard-focus ring the baseline controls share.
//!
//! One ring: a [`WIDTH`] stroke sitting [`GAP`] outside the control's own shape, following its corner
//! radius, in the theme's `primary` role (the colour a focused `TextInput` border uses), falling
//! back to the same blue the text input uses when no theme is threaded. It paints only while
//! [`PaintCtx::is_focused_for_ring`] holds, so the root's `FocusRingPolicy` decides whether a press by
//! mouse or finger shows one. The ring lies outside the control's bounds and never changes layout; a
//! tight parent clip may cut it.

use frust_core::{PaintCtx, PaintScene};
use frust_theme::Theme;
use kurbo::{Point, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

/// Stroke width of the ring, in logical pixels.
const WIDTH: f64 = 2.0;
/// Clear space between the control's shape and the ring's inner edge.
const GAP: f64 = 2.0;
/// Curve flattening tolerance for the ring path.
const TOLERANCE: f64 = 0.1;
/// Ring colour with no theme threaded (the text input's unthemed focus accent).
const FALLBACK: Color = Color::from_rgb8(0x3B, 0x82, 0xF6);

/// The ring colour for the pass's theme.
fn color(theme: Option<&Theme>) -> Color {
    theme.map_or(FALLBACK, |t| t.scheme().primary)
}

/// Draw the ring around the shape at `origin`/`size` with corner `radius`, when the control has
/// keyboard focus under the root's ring policy; a no-op otherwise.
pub(crate) fn paint(
    ctx: &PaintCtx,
    scene: &mut dyn PaintScene,
    origin: Point,
    size: Size,
    radius: f64,
) {
    if !ctx.is_focused_for_ring() {
        return;
    }
    // A stroke is centred on its path: ride the path out by the gap plus half the width.
    let off = GAP + WIDTH / 2.0;
    let rr = RoundedRect::new(
        -off,
        -off,
        size.width + off,
        size.height + off,
        radius + off,
    );
    scene.stroke_path(
        origin,
        &rr.to_path(TOLERANCE),
        WIDTH,
        &Brush::Solid(color(Theme::from_paint_ctx(ctx))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_takes_the_primary_role_or_the_text_input_fallback() {
        assert_eq!(color(None), FALLBACK);
        let theme = Theme::neutral();
        assert_eq!(color(Some(&theme)), theme.scheme().primary);
    }
}
