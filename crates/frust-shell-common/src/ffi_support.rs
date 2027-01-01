//! Pure, host-testable helpers shared by every platform shell's FFI layer.
//!
//! These carry no `jni`/`ndk`/GPU dependency so they compile and are unit-tested
//! on the host (`cargo test --workspace`), even though the code that calls them
//! (a shell's FFI boundary and per-frame driver) is platform-gated.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use frust_core::WindowMetrics;
use frust_core::insets::{
    CornerInset, CornerInsets, DisplayFeature, DisplayFeatureKind, DisplayFeatures, EdgeInsets,
    VerticalBarEdge, WindowInsets,
};
use kurbo::Size;

use crate::AppTree;

/// Sanitize a raw density (e.g. a JNI `jfloat`) into a scale safe to divide or
/// multiply by: finite and strictly positive, else the `1.0` fallback.
///
/// The platform-supplied `density` is untrusted input (the surface state
/// machine assumes a well-behaved platform, but density arrives through a
/// separate, unchecked scalar argument); a bogus value here must never propagate
/// into a `NaN`/infinite or zero-divide layout or paint transform.
///
/// A shell's per-frame driver must call this exactly once per frame and reuse
/// the identical result for both layout (via [`logical_size`]) and the paint
/// transform, so the two passes can never disagree on scale.
#[inline]
pub fn sanitize_scale(raw: f32) -> f64 {
    if raw.is_finite() && raw > 0.0 {
        raw as f64
    } else {
        1.0
    }
}

/// Logical (density-independent) size from a physical pixel size and an
/// already-[`sanitize_scale`]d scale factor, mirroring the desktop shell's
/// HiDPI math: lay out in logical pixels, then scale the scene
/// by `scale` so glyphs re-rasterise sharp at physical resolution.
#[inline]
pub fn logical_size(physical_width: u32, physical_height: u32, scale: f64) -> (f64, f64) {
    (
        physical_width as f64 / scale,
        physical_height as f64 / scale,
    )
}

/// Build a logical (density-independent) [`WindowInsets`] from the platform's
/// raw **physical**-px per-edge inset values and an already-[`sanitize_scale`]d
/// scale factor.
///
/// `physical` packs the two per-edge sets a shell reads from the platform, in
/// device px, in this fixed order:
///
/// ```text
/// [0] view_padding.left    [4] view_insets.left
/// [1] view_padding.top     [5] view_insets.top
/// [2] view_padding.right   [6] view_insets.right
/// [3] view_padding.bottom  [7] view_insets.bottom
/// ```
///
/// where `view_padding` is the system-UI occlusion (status/navigation bars,
/// cutout) and `view_insets` the fully-obscured area (the IME) — see
/// [`WindowInsets`]. Each edge value is sanitized (non-finite or negative → 0.0)
/// **before** being divided by `scale` to convert device px to logical px,
/// mirroring [`logical_size`]'s HiDPI math and [`sanitize_scale`]'s defensive
/// posture. A platform-supplied inset must never propagate non-finite or negative
/// into the layout/paint passes. The framework receives insets in the same
/// logical space it lays out in (the logical-coordinate contract — the
/// same discipline pointer events follow).
///
/// `scale` must already have passed through [`sanitize_scale`] (finite,
/// strictly positive); a shell's per-frame driver sanitizes the platform
/// density exactly once and reuses the identical result here and for
/// [`logical_size`] so the two never disagree on scale — this function trusts
/// that contract exactly as [`logical_size`] does.
#[inline]
pub fn logical_insets(physical: [f64; 8], scale: f64) -> WindowInsets {
    let sanitize_edge = |px: f64| if px.is_finite() && px >= 0.0 { px } else { 0.0 };
    let to_logical = |px: f64| sanitize_edge(px) / scale;
    WindowInsets::new(
        EdgeInsets::new(
            to_logical(physical[0]),
            to_logical(physical[1]),
            to_logical(physical[2]),
            to_logical(physical[3]),
        ),
        EdgeInsets::new(
            to_logical(physical[4]),
            to_logical(physical[5]),
            to_logical(physical[6]),
            to_logical(physical[7]),
        ),
    )
}

/// Convert platform window-control corner extents into logical
/// [`CornerInsets`].
///
/// `physical` order is `[tl_w, tl_h, tr_w, tr_h, bl_w, bl_h, br_w, br_h]`. Each
/// value is sanitized (non-finite or negative → 0.0) and then divided by
/// `scale`, exactly like [`logical_insets`]. The caller passes an
/// already-[`sanitize_scale`]d scale; iOS passes `1.0` because UIKit values are
/// already logical points. Android does not call this today.
#[inline]
pub fn logical_corner_insets(physical: [f64; 8], scale: f64) -> CornerInsets {
    let to_logical = |px: f64| {
        let px = if px.is_finite() && px >= 0.0 { px } else { 0.0 };
        px / scale
    };
    let corner = |w: f64, h: f64| CornerInset::new(to_logical(w), to_logical(h));
    CornerInsets::new(
        corner(physical[0], physical[1]),
        corner(physical[2], physical[3]),
        corner(physical[4], physical[5]),
        corner(physical[6], physical[7]),
    )
}

/// Floats per display feature in the `frust_set_display_features` pack:
/// `x, y, width, height, margin_left, margin_top, margin_right, margin_bottom,
/// kind, active`.
pub const DISPLAY_FEATURE_STRIDE: usize = 10;

/// Decode the `frust_set_display_features` float pack into
/// [`DisplayFeatures`].
///
/// `values` holds consecutive chunks of [`DISPLAY_FEATURE_STRIDE`] floats in
/// logical points (no scale is applied); `kind` is `0` fold or `1` cutout and
/// `active` is `0` inactive, anything else active. A chunk is skipped when any
/// value is non-finite, `width` or `height` is negative, or `kind` is unknown;
/// skipping non-finite values is what keeps [`DisplayFeatures`]'s `f64`
/// equality (the merge change guard) sound, since `NaN != NaN` would otherwise
/// read as a change on every push. A trailing partial chunk is ignored. At
/// most [`DisplayFeatures::MAX`] valid features are kept.
///
/// Returns the kept features and the number of *valid* features dropped for
/// exceeding that cap (skipped invalid chunks are not counted). The decoder
/// logs nothing: the host pushes on every layout pass, so the caller reports
/// the drop only when the merged result actually changes.
///
/// This serves the Android and iOS shells' composite insets and lives in this
/// crate so the host test run covers it.
pub fn display_features_from_pack(values: &[f32]) -> (DisplayFeatures, usize) {
    let mut kept: Vec<DisplayFeature> = Vec::new();
    let mut valid = 0usize;
    for chunk in values.as_chunks::<DISPLAY_FEATURE_STRIDE>().0 {
        if chunk.iter().any(|v| !v.is_finite()) || chunk[2] < 0.0 || chunk[3] < 0.0 {
            continue;
        }
        let kind = if chunk[8] == 0.0 {
            DisplayFeatureKind::Fold
        } else if chunk[8] == 1.0 {
            DisplayFeatureKind::Cutout
        } else {
            continue;
        };
        valid += 1;
        if kept.len() == DisplayFeatures::MAX {
            continue;
        }
        let (x, y, w, h) = (
            f64::from(chunk[0]),
            f64::from(chunk[1]),
            f64::from(chunk[2]),
            f64::from(chunk[3]),
        );
        kept.push(
            DisplayFeature::new(kurbo::Rect::new(x, y, x + w, y + h), kind)
                .with_margins(EdgeInsets::new(
                    f64::from(chunk[4]),
                    f64::from(chunk[5]),
                    f64::from(chunk[6]),
                    f64::from(chunk[7]),
                ))
                .with_active(chunk[9] != 0.0),
        );
    }
    let dropped = valid - kept.len();
    (DisplayFeatures::from_slice(&kept), dropped)
}

/// Divide the rect and margin values of a physical-px display-feature pack by
/// `scale`, giving the logical pack [`display_features_from_pack`] reads. The
/// `kind` and `active` slots are untouched, and non-finite input passes through
/// for the decoder to reject. `scale` must be [`sanitize_scale`]d.
pub fn scale_display_feature_pack(values: &[f32], scale: f64) -> Vec<f32> {
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| match i % DISPLAY_FEATURE_STRIDE {
            0..8 => (f64::from(v) / scale) as f32,
            _ => v,
        })
        .collect()
}

/// The physical-px pack behind features decoded at `scale`, for re-scaling
/// after a density change. Rect and margin values are rounded to whole px
/// (Android's are integers), so a whole-px pack round-trips exactly.
pub fn physical_display_feature_pack(features: DisplayFeatures, scale: f64) -> Vec<f32> {
    let px = |v: f64| (v * scale).round() as f32;
    features
        .iter()
        .flat_map(|f| {
            [
                px(f.bounds.x0),
                px(f.bounds.y0),
                px(f.bounds.width()),
                px(f.bounds.height()),
                px(f.margins.left),
                px(f.margins.top),
                px(f.margins.right),
                px(f.margins.bottom),
                match f.kind {
                    DisplayFeatureKind::Fold => 0.0,
                    DisplayFeatureKind::Cutout => 1.0,
                },
                if f.active { 1.0 } else { 0.0 },
            ]
        })
        .collect()
}

/// Decode the `frust_set_vertical_bar_edge` raw value: `1` left, `2` right,
/// anything else none.
#[inline]
pub fn vertical_bar_edge_from_raw(raw: u8) -> VerticalBarEdge {
    match raw {
        1 => VerticalBarEdge::Left,
        2 => VerticalBarEdge::Right,
        _ => VerticalBarEdge::None,
    }
}

/// Merge a fresh edge half (`view_padding` + `view_insets` of `edges`) into
/// `current`, keeping `current`'s corners, display features and bar edge.
/// `None` when unchanged.
///
/// The stored `WindowInsets` is a composite of four halves pushed by separate
/// FFI calls: edges (`view_padding` + `view_insets`), corners, display features
/// and the vertical-bar edge. The rule for the four `merge_*` functions
/// ([`merge_inset_edges`], [`merge_corner_insets`], [`merge_display_features`],
/// [`merge_vertical_bar_edge`]): each writer replaces only its own half and
/// carries the others over from `current`; each returns `None` when the result
/// equals `current` (the caller's no-op guard). A new half must be carried
/// through this function, which rebuilds from the fresh edges and would
/// otherwise zero it.
///
/// These functions serve the shells' composite insets and live in this crate so
/// the host test run covers them. The Android and iOS shells both call
/// [`merge_inset_edges`] and [`merge_display_features`];
/// [`merge_corner_insets`] and [`merge_vertical_bar_edge`] are iOS-only.
pub fn merge_inset_edges(current: WindowInsets, edges: WindowInsets) -> Option<WindowInsets> {
    let merged = WindowInsets::new(edges.view_padding, edges.view_insets)
        .with_corner_insets(current.corner_insets)
        .with_display_features(current.display_features)
        .with_vertical_bar_edge(current.vertical_bar_edge);
    (merged != current).then_some(merged)
}

/// Merge a fresh corner half into `current`, keeping every other half. `None`
/// when unchanged. Each writer replaces only its own half. Serves the iOS
/// shell's composite insets only; lives here so the host test run covers it.
pub fn merge_corner_insets(current: WindowInsets, corners: CornerInsets) -> Option<WindowInsets> {
    let merged = current.with_corner_insets(corners);
    (merged != current).then_some(merged)
}

/// Merge a fresh display-feature half into `current`, keeping every other
/// half. `None` when unchanged. Each writer replaces only its own half. Serves
/// the Android and iOS shells' composite insets; lives here so the host test
/// run covers it.
pub fn merge_display_features(
    current: WindowInsets,
    features: DisplayFeatures,
) -> Option<WindowInsets> {
    let merged = current.with_display_features(features);
    (merged != current).then_some(merged)
}

/// Merge a fresh vertical-bar edge into `current`, keeping every other half.
/// `None` when unchanged. Each writer replaces only its own half. Serves the
/// iOS shell's composite insets only; lives here so the host test run covers it.
pub fn merge_vertical_bar_edge(
    current: WindowInsets,
    edge: VerticalBarEdge,
) -> Option<WindowInsets> {
    let merged = current.with_vertical_bar_edge(edge);
    (merged != current).then_some(merged)
}

/// Assemble the app-facing [`WindowMetrics`] from a shell's raw surface
/// dimensions, its already-[`sanitize_scale`]d scale, and the window's
/// already-**logical** [`WindowInsets`].
///
/// The one place the three shells agree on units. `physical` is the surface's
/// device-pixel size (Android's `nativeOnSurfaceChanged` pair, iOS's
/// `frust_resize` pair, winit's `inner_size()`), converted to logical px here
/// through [`logical_size`] — so [`WindowMetrics::size`] is logical on every
/// platform, exactly like the coordinates and insets that already cross this
/// boundary (`docs/CODE_STANDARDS.md`'s physical-at-FFI/logical-inside rule).
/// `insets` is passed through unchanged because each shell has *already*
/// resolved it to logical px via [`logical_insets`] (Android divides by its
/// display density, iOS uses the identity scale because UIKit hands over
/// points) — this must never re-divide it.
///
/// [`WindowMetrics::orientation`](frust_core::WindowMetrics) is derived from the
/// logical size by [`WindowMetrics::new`]; no platform callback carries an
/// orientation enum.
///
/// `scale` must already have passed through [`sanitize_scale`] (finite,
/// strictly positive) — the same trust contract [`logical_size`] and
/// [`logical_insets`] state, so a shell sanitizes the platform density once per
/// use and feeds the identical value to all three.
#[inline]
pub fn window_metrics(physical: (u32, u32), scale: f64, insets: WindowInsets) -> WindowMetrics {
    let (logical_w, logical_h) = logical_size(physical.0, physical.1, scale);
    WindowMetrics::new(Size::new(logical_w, logical_h), scale, insets)
}

/// Per-shell-instance change detector over the window's [`WindowMetrics`]: each
/// of the three shells owns one and drives it from its own resize/insets entry
/// points, publishing only what it reports as *changed*.
///
/// # Why this is not a per-frame push
///
/// Delivering `WindowMetrics` to app code means `provide_context`-ing it under
/// the reactive root owner, exactly as `Theme` and [`WindowInsets`] already are
/// — a plain map insert that notifies nothing and creates no subscription, so
/// re-providing does not itself wake a frame. The guard here exists for cost
/// at the FFI boundary instead: a shell that re-provided metrics
/// unconditionally once per frame would pay a lock write plus an allocation
/// every frame for no observable benefit, since the next rebuild (already
/// driven by the resize or inset change itself) is what actually picks the
/// new value up. This type makes the guarded path the only path:
/// [`poll`](Self::poll) returns `Some` **only** on an actual change, mirroring
/// [`ThemeOverrideWatcher`](crate::ThemeOverrideWatcher)'s poll-returns-`Option`
/// shape and `RenderRoot::set_insets`'s `PartialEq`-guarded no-op.
///
/// It is deliberately reactive-free (this crate ships no reactive dependency —
/// see `docs/ARCHITECTURE.md`'s Layer Dependencies): it decides *whether* to
/// publish and computes *what* to publish, and each shell owns the
/// `provide_context` call itself. That keeps the unit conversion and the
/// change-detection host-testable even though both mobile `app` modules are
/// target-gated and never host-compiled.
#[derive(Debug, Default)]
pub struct WindowMetricsPublisher {
    /// The metrics last reported as changed, or `None` before the first
    /// [`poll`](Self::poll) — so the seeding poll a shell runs before its very
    /// first rebuild always publishes.
    last: Option<WindowMetrics>,
}

impl WindowMetricsPublisher {
    /// A fresh publisher that has published nothing yet.
    pub fn new() -> Self {
        Self { last: None }
    }

    /// Assemble the current [`WindowMetrics`] (see [`window_metrics`] for the
    /// unit contract) and return it **only if it differs** from the last one
    /// this publisher reported; `None` means the shell must not re-provide.
    ///
    /// A shell calls this from every point where one of the inputs actually
    /// moves — surface create/resize and the insets callback — never from its
    /// per-frame driver, which only *reads* values these entry points already
    /// stored.
    pub fn poll(
        &mut self,
        physical: (u32, u32),
        scale: f64,
        insets: WindowInsets,
    ) -> Option<WindowMetrics> {
        let metrics = window_metrics(physical, scale, insets);
        if self.last == Some(metrics) {
            return None;
        }
        self.last = Some(metrics);
        Some(metrics)
    }

    /// The metrics last published, or `None` before the first change-reporting
    /// [`poll`](Self::poll).
    pub fn last(&self) -> Option<WindowMetrics> {
        self.last
    }
}

/// The longest panic message logged; a longer one is cut on a char boundary and
/// marked with `...`.
///
/// Shell glue shared with the platform shells, not app-facing API.
#[doc(hidden)]
pub const MAX_PAYLOAD_BYTES: usize = 1024;

/// Stands in for a payload that is neither `&str` nor `String`.
///
/// Shell glue shared with the platform shells, not app-facing API.
#[doc(hidden)]
pub const NON_STRING_PAYLOAD: &str = "<non-string panic payload>";

/// A caught panic's payload as one line of text: `&str` and `String` verbatim,
/// anything else a placeholder, newlines and carriage returns turned into a
/// literal `\n` and `\r`, cut at [`MAX_PAYLOAD_BYTES`] and then marked with
/// `...`.
///
/// Shell glue shared with the platform shells, not app-facing API.
#[doc(hidden)]
pub fn payload_text(payload: &(dyn Any + Send)) -> String {
    let raw = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or(NON_STRING_PAYLOAD);
    let mut out = String::with_capacity(raw.len().min(MAX_PAYLOAD_BYTES) + 16);
    for ch in raw.chars() {
        let escape = match ch {
            '\n' => Some("\\n"),
            '\r' => Some("\\r"),
            _ => None,
        };
        let add = escape.map_or(ch.len_utf8(), str::len);
        if out.len() + add > MAX_PAYLOAD_BYTES {
            out.push_str("...");
            break;
        }
        match escape {
            Some(escape) => out.push_str(escape),
            None => out.push(ch),
        }
    }
    out
}

/// Run `f`, catching any panic so it can never unwind across the FFI boundary
/// (undefined behaviour); on panic, log at `error` and return `default`.
///
/// The logged line is `frust-shell: panic caught at FFI boundary in {what}:
/// {message}`, where the message is the panic payload when it is a `&str` or
/// `String` (else a placeholder), kept to one line and cut at 1024 bytes. A
/// panic message that embeds user data therefore reaches the log.
///
/// Every `extern` entry point a platform shell defines routes its body through
/// this — a panic in a platform callback must be turned into a benign default,
/// not an unwind into platform-owned frames.
pub fn guard<T>(what: &str, default: T, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => value,
        Err(payload) => {
            // `&*`: a `&payload` would coerce the `Box` itself to `dyn Any`.
            let message = payload_text(&*payload);
            log::error!("frust-shell: panic caught at FFI boundary in {what}: {message}");
            default
        }
    }
}

/// Run a handle's first rebuild, containing a panic that poisoned the root, so
/// the handle is still built and its first frame's rebuild shows the notice.
///
/// Without this the unwind would drop the poisoned root together with the
/// half-built handle, no frame would ever run, and the screen would stay blank.
///
/// [`AppTree::rebuild`] drives `app`; [`AppTree::rebuild_failure`] then tells
/// whether its root recorded the failure. A contained panic is logged once at
/// `error`, its payload as text by [`payload_text`]. A panic that did not poison
/// the root is resumed unlogged, for the [`guard`] around the entry point. Under
/// `panic = "abort"` nothing is caught.
pub fn contain_first_rebuild(app: &mut dyn AppTree) {
    // Unwind safety: a poisoned root is never diffed again, only torn down, and
    // any other half-updated state goes with the unwind that is resumed here.
    let Err(payload) = catch_unwind(AssertUnwindSafe(|| app.rebuild())) else {
        return;
    };
    if app.rebuild_failure().is_none() {
        resume_unwind(payload);
    }
    let message = payload_text(&*payload);
    log::error!(
        "frust-shell: panic caught in the first rebuild; the first frame replaces the tree: \
         {message}"
    );
}

/// Run a shell-spawned render-thread body, catching any panic so the thread
/// **exits cleanly** instead of unwinding out of the thread closure — following
/// the same `catch_unwind` + `AssertUnwindSafe` + `error`-log convention as
/// [`guard`], but for a whole-thread closure rather than an FFI entry point.
///
/// The logged line starts `frust-shell: panic caught in render thread {what};`
/// and ends with `: {message}`, the panic payload as text by [`guard`]'s rule.
///
/// A dev-build render-thread panic logs here and returns, which runs the
/// closure's owned `RenderReceiver`'s [`Drop`] — the receiver-liveness drain
/// (see `render_split`'s `RenderReceiver`) that fires any orphaned `Ack`'s
/// safety net, so a UI/main thread blocked on a `Pause`/`SurfaceDestroyed`
/// barrier unblocks rather than deadlocking. This is a **diagnosability** aid,
/// not the correctness anchor: correctness rests on the receiver-liveness drain,
/// which fires on *any* thread exit (clean early `return`, hang teardown, or
/// this caught panic).
///
/// **No-op under the release `panic = "abort"` profile** (root `Cargo.toml`):
/// there `catch_unwind` never catches — a panic aborts the whole process before
/// unwinding — so this wrapper matters only in dev / `panic = "unwind"` builds.
/// The barrier deadlock the caught panic would otherwise cause bites exactly
/// those non-abort builds (plus clean early-returns and hung threads, which this
/// wrapper does not touch — the drain covers those).
pub fn run_guarded_thread(what: &str, f: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(f)) {
        let message = payload_text(&*payload);
        log::error!(
            "frust-shell: panic caught in render thread {what}; thread exiting cleanly \
             (surface teardown + ack drain run via RenderReceiver drop): {message}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_size_divides_by_scale() {
        let (w, h) = logical_size(800, 600, 2.0);
        assert_eq!((w, h), (400.0, 300.0));
    }

    #[test]
    fn logical_size_identity_at_scale_one() {
        assert_eq!(logical_size(1080, 1920, 1.0), (1080.0, 1920.0));
    }

    #[test]
    fn sanitize_scale_passes_through_normal_values() {
        assert_eq!(sanitize_scale(2.0), 2.0);
        assert_eq!(sanitize_scale(1.0), 1.0);
        assert_eq!(sanitize_scale(0.75), 0.75_f64);
    }

    #[test]
    fn sanitize_scale_falls_back_on_bogus_values() {
        // Non-positive / non-finite densities must not divide-by-zero or NaN.
        for bad in [0.0_f32, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                sanitize_scale(bad),
                1.0,
                "scale {bad} should fall back to 1.0"
            );
        }
    }

    #[test]
    fn logical_size_falls_back_on_bogus_scale_once_sanitized() {
        // logical_size trusts its caller to have sanitized `scale` first (the
        // caller — a shell's per-frame driver — must do this exactly once and
        // reuse the result for both layout and paint).
        for bad in [0.0_f32, -1.0, f32::NAN, f32::INFINITY] {
            let scale = sanitize_scale(bad);
            let (w, h) = logical_size(100, 200, scale);
            assert_eq!(
                (w, h),
                (100.0, 200.0),
                "scale {bad} should fall back to 1.0"
            );
        }
    }

    #[test]
    fn logical_insets_divides_each_edge_by_scale() {
        // A @2x display: a 48px status bar + 68px home-indicator padding, IME up.
        let insets = logical_insets([0.0, 48.0, 0.0, 68.0, 0.0, 0.0, 0.0, 680.0], 2.0);
        assert_eq!(
            insets,
            WindowInsets::new(
                EdgeInsets::new(0.0, 24.0, 0.0, 34.0),
                EdgeInsets::new(0.0, 0.0, 0.0, 340.0),
            )
        );
        // The derived safe-area padding collapses the bottom while the IME is up.
        assert_eq!(insets.padding(), EdgeInsets::new(0.0, 24.0, 0.0, 0.0));
    }

    #[test]
    fn logical_insets_identity_at_scale_one() {
        let physical = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let insets = logical_insets(physical, 1.0);
        assert_eq!(insets.view_padding, EdgeInsets::new(1.0, 2.0, 3.0, 4.0));
        assert_eq!(insets.view_insets, EdgeInsets::new(5.0, 6.0, 7.0, 8.0));
    }

    #[test]
    fn logical_insets_uses_sanitized_scale_from_caller() {
        // Mirrors `logical_size`: the helper trusts an already-sanitized scale.
        let scale = sanitize_scale(f32::NAN); // -> 1.0
        let insets = logical_insets([0.0, 44.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], scale);
        assert_eq!(insets.view_padding, EdgeInsets::new(0.0, 44.0, 0.0, 0.0));
    }

    #[test]
    fn logical_insets_sanitizes_nan_edges_to_zero() {
        // Non-finite edge values must not propagate NaN into the layout/paint passes.
        let physical = [f64::NAN, 44.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let insets = logical_insets(physical, 2.0);
        assert_eq!(insets.view_padding, EdgeInsets::new(0.0, 22.0, 0.0, 0.0));
    }

    #[test]
    fn logical_insets_sanitizes_infinite_edges_to_zero() {
        // Non-finite edge values must not propagate Inf into the layout/paint passes.
        let physical = [
            f64::INFINITY,
            44.0,
            f64::NEG_INFINITY,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let insets = logical_insets(physical, 2.0);
        assert_eq!(insets.view_padding, EdgeInsets::new(0.0, 22.0, 0.0, 0.0));
    }

    #[test]
    fn logical_insets_sanitizes_negative_edges_to_zero() {
        // Negative edge values must not propagate as insets (they're nonsensical).
        let physical = [-10.0, 44.0, 0.0, -5.0, 0.0, 0.0, 0.0, 0.0];
        let insets = logical_insets(physical, 2.0);
        assert_eq!(insets.view_padding, EdgeInsets::new(0.0, 22.0, 0.0, 0.0));
    }

    #[test]
    fn logical_insets_normal_values_unchanged() {
        // Valid finite, non-negative edges pass through normally.
        let physical = [8.0, 44.0, 16.0, 34.0, 0.0, 0.0, 0.0, 340.0];
        let insets = logical_insets(physical, 2.0);
        assert_eq!(insets.view_padding, EdgeInsets::new(4.0, 22.0, 8.0, 17.0));
        assert_eq!(insets.view_insets, EdgeInsets::new(0.0, 0.0, 0.0, 170.0));
    }

    #[test]
    fn logical_corner_insets_divides_each_value_by_scale() {
        let c = logical_corner_insets([0.0, 0.0, 144.0, 48.0, 2.0, 4.0, 6.0, 8.0], 2.0);
        assert_eq!(
            c,
            CornerInsets::new(
                CornerInset::new(0.0, 0.0),
                CornerInset::new(72.0, 24.0),
                CornerInset::new(1.0, 2.0),
                CornerInset::new(3.0, 4.0),
            )
        );
    }

    #[test]
    fn logical_corner_insets_identity_at_scale_one() {
        let c = logical_corner_insets([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], 1.0);
        assert_eq!(c.top_left, CornerInset::new(1.0, 2.0));
        assert_eq!(c.top_right, CornerInset::new(3.0, 4.0));
        assert_eq!(c.bottom_left, CornerInset::new(5.0, 6.0));
        assert_eq!(c.bottom_right, CornerInset::new(7.0, 8.0));
    }

    #[test]
    fn logical_corner_insets_sanitizes_nan_inf_negative_to_zero() {
        let c = logical_corner_insets(
            [
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
                -4.0,
                10.0,
                -0.5,
                f64::NAN,
                20.0,
            ],
            2.0,
        );
        assert_eq!(c.top_left, CornerInset::ZERO);
        assert_eq!(c.top_right, CornerInset::ZERO);
        assert_eq!(c.bottom_left, CornerInset::new(5.0, 0.0));
        assert_eq!(c.bottom_right, CornerInset::new(0.0, 10.0));
    }

    // --- display features pack + insets merge ----------------------------------

    fn pack(kind: f32, active: f32) -> [f32; 10] {
        [10.0, 20.0, 30.0, 40.0, 1.0, 2.0, 3.0, 4.0, kind, active]
    }

    #[test]
    fn display_features_pack_empty() {
        assert_eq!(display_features_from_pack(&[]), (DisplayFeatures::EMPTY, 0));
    }

    #[test]
    fn display_features_pack_one_fold() {
        let (f, dropped) = display_features_from_pack(&pack(0.0, 1.0));
        assert_eq!(dropped, 0);
        assert_eq!(f.len(), 1);
        let one = f.as_slice()[0];
        assert_eq!(one.bounds, kurbo::Rect::new(10.0, 20.0, 40.0, 60.0));
        assert_eq!(one.margins, EdgeInsets::new(1.0, 2.0, 3.0, 4.0));
        assert_eq!(one.kind, DisplayFeatureKind::Fold);
        assert!(one.active);
    }

    #[test]
    fn display_features_pack_mixed_kinds_and_active_flags() {
        let mut v = pack(0.0, 0.0).to_vec();
        v.extend_from_slice(&pack(1.0, 2.0));
        let (f, _) = display_features_from_pack(&v);
        assert_eq!(f.len(), 2);
        assert_eq!(f.as_slice()[0].kind, DisplayFeatureKind::Fold);
        assert!(!f.as_slice()[0].active);
        assert_eq!(f.as_slice()[1].kind, DisplayFeatureKind::Cutout);
        assert!(f.as_slice()[1].active);
    }

    #[test]
    fn display_features_pack_truncates_at_max() {
        let mut v = Vec::new();
        for i in 0..(DisplayFeatures::MAX + 2) {
            let mut c = pack(1.0, 1.0);
            c[0] = i as f32;
            v.extend_from_slice(&c);
        }
        let (f, dropped) = display_features_from_pack(&v);
        assert_eq!(dropped, 2);
        assert_eq!(f.len(), DisplayFeatures::MAX);
        assert_eq!(f.as_slice()[DisplayFeatures::MAX - 1].bounds.x0, 3.0);
    }

    #[test]
    fn display_feature_stride_is_ten() {
        assert_eq!(DISPLAY_FEATURE_STRIDE, 10);
    }

    #[test]
    fn display_features_pack_counts_only_valid_drops() {
        // MAX valid + 3 valid extras + 2 invalid chunks: only the valid extras
        // count as dropped.
        let mut v = Vec::new();
        for _ in 0..(DisplayFeatures::MAX + 3) {
            v.extend_from_slice(&pack(0.0, 1.0));
        }
        v.extend_from_slice(&pack(7.0, 1.0));
        let mut nan = pack(0.0, 1.0);
        nan[0] = f32::NAN;
        v.extend_from_slice(&nan);
        let (f, dropped) = display_features_from_pack(&v);
        assert_eq!(f.len(), DisplayFeatures::MAX);
        assert_eq!(dropped, 3);
    }

    #[test]
    fn display_features_pack_rejects_bad_chunks_and_keeps_good_ones() {
        for i in 0..10 {
            for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut c = pack(0.0, 1.0);
                c[i] = bad;
                assert_eq!(display_features_from_pack(&c), (DisplayFeatures::EMPTY, 0));
            }
        }
        let mut neg_w = pack(0.0, 1.0);
        neg_w[2] = -1.0;
        let mut neg_h = pack(0.0, 1.0);
        neg_h[3] = -0.5;
        for c in [neg_w, neg_h, pack(2.0, 1.0), pack(0.5, 1.0)] {
            assert_eq!(display_features_from_pack(&c), (DisplayFeatures::EMPTY, 0));
        }
        let mut v = neg_w.to_vec();
        v.extend_from_slice(&pack(1.0, 1.0));
        let (f, dropped) = display_features_from_pack(&v);
        assert_eq!(dropped, 0);
        assert_eq!(f.len(), 1);
        assert_eq!(f.as_slice()[0].kind, DisplayFeatureKind::Cutout);
    }

    #[test]
    fn display_features_pack_ignores_trailing_partial_chunk() {
        let mut v = pack(0.0, 1.0).to_vec();
        v.extend_from_slice(&[1.0, 2.0, 3.0]);
        assert_eq!(display_features_from_pack(&v).0.len(), 1);
        assert_eq!(
            display_features_from_pack(&pack(0.0, 1.0)[..9]),
            (DisplayFeatures::EMPTY, 0)
        );
    }

    #[test]
    fn display_features_pack_is_stable_for_the_change_guard() {
        // A chunk with NaN is skipped, so repeated pushes compare equal.
        let mut c = pack(0.0, 1.0);
        c[4] = f32::NAN;
        let a = display_features_from_pack(&c).0;
        let b = display_features_from_pack(&c).0;
        assert_eq!(a, b);
        let cur = WindowInsets::default().with_display_features(a);
        assert_eq!(merge_display_features(cur, b), None);
        // A valid pack is also stable.
        let v = display_features_from_pack(&pack(0.0, 1.0)).0;
        let cur = WindowInsets::default().with_display_features(v);
        assert_eq!(
            merge_display_features(cur, display_features_from_pack(&pack(0.0, 1.0)).0),
            None
        );
    }

    #[test]
    fn scale_pack_divides_rects_and_margins_only() {
        let chunk = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 1.0, 1.0];
        let half = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 1.0, 1.0];
        let v = [chunk, chunk].concat();
        assert_eq!(scale_display_feature_pack(&v, 2.0), [half, half].concat());
        assert_eq!(scale_display_feature_pack(&v, 1.0), v);
        assert!(scale_display_feature_pack(&[], 2.0).is_empty());
    }

    #[test]
    fn scale_pack_passes_non_finite_through_to_the_decoder() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut c = pack(0.0, 1.0);
            c[0] = bad;
            let out = scale_display_feature_pack(&c, 2.0);
            assert!(!out[0].is_finite());
            assert_eq!(display_features_from_pack(&out).0, DisplayFeatures::EMPTY);
        }
    }

    #[test]
    fn rescaling_stored_features_matches_a_fresh_push() {
        let fold = [1101.0, 0.0, 1.0, 1840.0, 3.0, 0.0, 7.0, 0.0, 0.0, 0.0];
        let cutout = [-5.0, 13.0, 97.0, 89.0, 0.0, 11.0, 0.0, 0.0, 1.0, 1.0];
        let physical = [fold, cutout].concat();
        let decode =
            |p: &[f32], s: f64| display_features_from_pack(&scale_display_feature_pack(p, s)).0;
        for from in [1.0, 1.5, 2.625, 3.5] {
            for to in [1.0, 2.0, 2.625, 3.0] {
                let back = physical_display_feature_pack(decode(&physical, from), from);
                assert_eq!(back, physical, "from {from}");
                assert_eq!(decode(&back, to), decode(&physical, to), "{from} -> {to}");
            }
        }
    }

    #[test]
    fn vertical_bar_edge_raw_values() {
        assert_eq!(vertical_bar_edge_from_raw(0), VerticalBarEdge::None);
        assert_eq!(vertical_bar_edge_from_raw(1), VerticalBarEdge::Left);
        assert_eq!(vertical_bar_edge_from_raw(2), VerticalBarEdge::Right);
        assert_eq!(vertical_bar_edge_from_raw(3), VerticalBarEdge::None);
        assert_eq!(vertical_bar_edge_from_raw(255), VerticalBarEdge::None);
    }

    fn m_edges() -> WindowInsets {
        WindowInsets::new(
            EdgeInsets::new(0.0, 24.0, 0.0, 20.0),
            EdgeInsets::new(0.0, 0.0, 0.0, 300.0),
        )
    }

    fn m_corners() -> CornerInsets {
        CornerInsets::new(
            CornerInset::new(80.0, 20.0),
            CornerInset::ZERO,
            CornerInset::ZERO,
            CornerInset::ZERO,
        )
    }

    fn m_features() -> DisplayFeatures {
        display_features_from_pack(&pack(0.0, 1.0)).0
    }

    const M_BAR: VerticalBarEdge = VerticalBarEdge::Right;

    fn full() -> WindowInsets {
        m_edges()
            .with_corner_insets(m_corners())
            .with_display_features(m_features())
            .with_vertical_bar_edge(M_BAR)
    }

    fn push(current: WindowInsets, half: usize) -> WindowInsets {
        let merged = match half {
            0 => merge_inset_edges(current, m_edges()),
            1 => merge_corner_insets(current, m_corners()),
            2 => merge_display_features(current, m_features()),
            _ => merge_vertical_bar_edge(current, M_BAR),
        };
        merged.expect("each half differs from the default")
    }

    fn permutations(items: Vec<usize>) -> Vec<Vec<usize>> {
        if items.len() <= 1 {
            return vec![items];
        }
        let mut out = Vec::new();
        for i in 0..items.len() {
            let mut rest = items.clone();
            let head = rest.remove(i);
            for mut p in permutations(rest) {
                p.insert(0, head);
                out.push(p);
            }
        }
        out
    }

    #[test]
    fn every_push_order_keeps_the_other_halves() {
        // Halves: 0 edges, 1 corners, 2 display features, 3 bar edge.
        let perms = permutations(vec![0, 1, 2, 3]);
        assert_eq!(perms.len(), 24);
        for order in perms {
            let end = order
                .iter()
                .fold(WindowInsets::default(), |cur, h| push(cur, *h));
            assert_eq!(end, full(), "order {order:?}");
        }
    }

    #[test]
    fn edge_push_after_corner_push_keeps_corners() {
        let after_corners = merge_corner_insets(WindowInsets::default(), m_corners())
            .expect("a corner change is a change");
        let after_edges =
            merge_inset_edges(after_corners, m_edges()).expect("an edge change is a change");
        assert_eq!(after_edges.corner_insets, m_corners());
        assert_eq!(after_edges.view_padding, m_edges().view_padding);
        assert_eq!(after_edges.view_insets, m_edges().view_insets);
    }

    #[test]
    fn corner_push_after_edge_push_keeps_edges() {
        let after_edges = merge_inset_edges(WindowInsets::default(), m_edges())
            .expect("an edge change is a change");
        let after_corners =
            merge_corner_insets(after_edges, m_corners()).expect("a corner change is a change");
        assert_eq!(after_corners.view_padding, m_edges().view_padding);
        assert_eq!(after_corners.view_insets, m_edges().view_insets);
        assert_eq!(after_corners.corner_insets, m_corners());
    }

    #[test]
    fn unchanged_pushes_merge_to_none() {
        let current = full();
        assert_eq!(merge_corner_insets(current, m_corners()), None);
        // The edge half carries zero corners on the wire; the merge must still
        // see the composite as unchanged.
        assert_eq!(merge_inset_edges(current, m_edges()), None);
        assert_eq!(merge_display_features(current, m_features()), None);
        assert_eq!(merge_vertical_bar_edge(current, M_BAR), None);
        let d = WindowInsets::default();
        assert_eq!(merge_corner_insets(d, CornerInsets::ZERO), None);
        assert_eq!(merge_inset_edges(d, d), None);
        assert_eq!(merge_display_features(d, DisplayFeatures::EMPTY), None);
        assert_eq!(merge_vertical_bar_edge(d, VerticalBarEdge::None), None);
    }

    #[test]
    fn clearing_a_half_is_a_change_that_keeps_the_rest() {
        let cleared = merge_corner_insets(full(), CornerInsets::ZERO).expect("change");
        assert_eq!(cleared, full().with_corner_insets(CornerInsets::ZERO));
        let cleared = merge_display_features(full(), DisplayFeatures::EMPTY).expect("change");
        assert_eq!(
            cleared,
            full().with_display_features(DisplayFeatures::EMPTY)
        );
        let cleared = merge_vertical_bar_edge(full(), VerticalBarEdge::None).expect("change");
        assert_eq!(
            cleared,
            full().with_vertical_bar_edge(VerticalBarEdge::None)
        );
    }

    // --- WindowMetrics: units, derived orientation, change detection ---------
    //
    // This is where the three shells' `WindowMetrics` publish path gets its
    // coverage: both mobile `app` modules are target-gated (never host-compiled)
    // and the desktop handler needs a live winit window, so the shared,
    // reactive-free helper below is the only host-testable surface — the same
    // reason `logical_insets`/`sanitize_scale` live in this module.

    use frust_core::Orientation;

    #[test]
    fn window_metrics_size_is_logical_on_every_shell() {
        // Android: `nativeOnSurfaceChanged` reports device pixels + density.
        // A 1080x2400 @3x phone surface lays out as 360x800 logical.
        let android = window_metrics((1080, 2400), 3.0, WindowInsets::default());
        assert_eq!(android.size, Size::new(360.0, 800.0));
        assert_eq!(android.scale, 3.0);

        // iOS: `frust_resize` reports the drawable's pixel size + UIScreen
        // scale, so the identical division applies (its *insets* are the only
        // already-logical input — see the insets test below).
        let ios = window_metrics((1170, 2532), 3.0, WindowInsets::default());
        assert_eq!(ios.size, Size::new(390.0, 844.0));

        // Desktop: winit `inner_size()` is physical too; a 2x HiDPI 1600x1200
        // window is 800x600 logical.
        let desktop = window_metrics((1600, 1200), 2.0, WindowInsets::default());
        assert_eq!(desktop.size, Size::new(800.0, 600.0));

        // Unit scale: physical and logical coincide (the non-HiDPI case).
        let unit = window_metrics((800, 600), 1.0, WindowInsets::default());
        assert_eq!(unit.size, Size::new(800.0, 600.0));
    }

    #[test]
    fn window_metrics_passes_already_logical_insets_through_untouched() {
        // The insets each shell hands in have ALREADY been through
        // `logical_insets` (Android divides by its density, iOS uses the
        // identity scale). Re-dividing them by `scale` here would halve a
        // status-bar inset on every @2x device — pin the pass-through.
        let logical = logical_insets([0.0, 48.0, 0.0, 68.0, 0.0, 0.0, 0.0, 0.0], 2.0);
        assert_eq!(logical.view_padding, EdgeInsets::new(0.0, 24.0, 0.0, 34.0));

        let metrics = window_metrics((800, 1600), 2.0, logical);
        assert_eq!(metrics.insets, logical);
        assert_eq!(
            metrics.insets.view_padding,
            EdgeInsets::new(0.0, 24.0, 0.0, 34.0)
        );
    }

    #[test]
    fn window_metrics_orientation_flips_when_width_and_height_cross_over() {
        // Derived from the LOGICAL size (no platform callback carries an
        // orientation enum), so a rotation reported purely as swapped surface
        // dimensions still flips it.
        let portrait = window_metrics((1080, 2400), 3.0, WindowInsets::default());
        assert_eq!(portrait.orientation, Orientation::Portrait);

        let landscape = window_metrics((2400, 1080), 3.0, WindowInsets::default());
        assert_eq!(landscape.orientation, Orientation::Landscape);

        // The crossover itself: an exact square reads as portrait (height >= width).
        let square = window_metrics((1000, 1000), 2.0, WindowInsets::default());
        assert_eq!(square.orientation, Orientation::Portrait);
    }

    #[test]
    fn window_metrics_uses_sanitized_scale_from_caller() {
        // Same trust contract as `logical_size`/`logical_insets`: the shell
        // sanitizes once and hands the result in.
        let scale = sanitize_scale(f32::NAN); // -> 1.0
        let metrics = window_metrics((400, 800), scale, WindowInsets::default());
        assert_eq!(metrics.size, Size::new(400.0, 800.0));
        assert_eq!(metrics.scale, 1.0);
    }

    #[test]
    fn window_metrics_publisher_reports_only_actual_changes() {
        // THE cost-guard anchor: a shell re-`provide_context`s only when this
        // returns `Some`. An unconditional per-frame re-provide would pay a
        // lock write plus an allocation every frame at the FFI boundary for
        // nothing observable, so every repeat below must be `None`.
        let mut pub_ = WindowMetricsPublisher::new();
        assert_eq!(pub_.last(), None, "nothing published before the first poll");

        // First poll (the shell's pre-first-rebuild seeding) always publishes.
        let first = pub_
            .poll((1080, 2400), 3.0, WindowInsets::default())
            .expect("the seeding poll must publish");
        assert_eq!(first.size, Size::new(360.0, 800.0));
        assert_eq!(pub_.last(), Some(first));

        // Steady state: the same inputs re-reported (a resize callback that
        // re-delivers unchanged dimensions, or a shell polling more than once)
        // must NOT re-provide.
        for _ in 0..100 {
            assert_eq!(
                pub_.poll((1080, 2400), 3.0, WindowInsets::default()),
                None,
                "unchanged metrics must never be re-provided"
            );
        }
        assert_eq!(
            pub_.last(),
            Some(first),
            "a no-op poll leaves the last value"
        );

        // A real rotation publishes once, then goes quiet again.
        let rotated = pub_
            .poll((2400, 1080), 3.0, WindowInsets::default())
            .expect("a rotation is a real change");
        assert_eq!(rotated.orientation, Orientation::Landscape);
        assert_eq!(pub_.poll((2400, 1080), 3.0, WindowInsets::default()), None);
    }

    #[test]
    fn window_metrics_publisher_detects_each_input_independently() {
        // Size, scale, and insets each move on their own platform callback
        // (`resize` vs. the insets report), so each must independently trip a
        // re-provide — and each must then settle.
        let base_insets = WindowInsets::default();
        let mut pub_ = WindowMetricsPublisher::new();
        assert!(pub_.poll((1080, 2400), 3.0, base_insets).is_some());

        // Size only (an in-place resize, e.g. a desktop window drag).
        assert!(pub_.poll((1080, 2000), 3.0, base_insets).is_some());
        assert!(pub_.poll((1080, 2000), 3.0, base_insets).is_none());

        // Scale only (a display-density config change at the same pixel size —
        // it changes the logical size too, but the point is the shell need not
        // special-case which input moved).
        assert!(pub_.poll((1080, 2000), 2.0, base_insets).is_some());
        assert!(pub_.poll((1080, 2000), 2.0, base_insets).is_none());

        // Insets only (the IME coming up: same size, same scale).
        let ime_up = logical_insets([0.0, 48.0, 0.0, 0.0, 0.0, 0.0, 0.0, 680.0], 2.0);
        assert!(pub_.poll((1080, 2000), 2.0, ime_up).is_some());
        assert!(pub_.poll((1080, 2000), 2.0, ime_up).is_none());

        // ...and back down again.
        assert!(pub_.poll((1080, 2000), 2.0, base_insets).is_some());
        assert!(pub_.poll((1080, 2000), 2.0, base_insets).is_none());
    }

    #[test]
    fn guard_returns_value_on_success() {
        assert_eq!(guard("ok", 0, || 42), 42);
    }

    #[test]
    fn guard_returns_default_on_panic() {
        let out = guard("boom", -1, || panic!("simulated FFI callback panic"));
        assert_eq!(
            out, -1,
            "a panic must be swallowed and the default returned"
        );
    }

    #[test]
    fn run_guarded_thread_runs_the_body_to_completion() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let ran = AtomicBool::new(false);
        run_guarded_thread("ok", || ran.store(true, Ordering::SeqCst));
        assert!(ran.load(Ordering::SeqCst), "the body must run");
    }

    #[test]
    fn run_guarded_thread_swallows_a_panic() {
        // A render-thread panic must not unwind out of the wrapper (which would
        // unwind the thread closure); it is caught and logged, and control returns.
        run_guarded_thread("boom", || panic!("simulated render-thread panic"));
    }

    thread_local! {
        static LOGGED: std::cell::RefCell<Vec<(log::Level, String)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Keeps each record on the thread that logged it, so parallel tests do not
    /// see each other's lines.
    struct CaptureLogger;

    impl log::Log for CaptureLogger {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            let line = (record.level(), record.args().to_string());
            LOGGED.with_borrow_mut(|lines| lines.push(line));
        }
        fn flush(&self) {}
    }

    /// The records `f` logs on this thread.
    fn logged_by(f: impl FnOnce()) -> Vec<(log::Level, String)> {
        static INSTALL: std::sync::Once = std::sync::Once::new();
        INSTALL.call_once(|| {
            log::set_logger(&CaptureLogger).expect("no other logger in this test binary");
            log::set_max_level(log::LevelFilter::Error);
        });
        LOGGED.with_borrow_mut(Vec::clear);
        f();
        LOGGED.take()
    }

    #[test]
    fn guard_logs_a_str_payload_after_the_boundary_line() {
        let lines = logged_by(|| guard("on_frame", (), || panic!("no surface")));
        assert_eq!(
            lines,
            [(
                log::Level::Error,
                "frust-shell: panic caught at FFI boundary in on_frame: no surface".to_string()
            )]
        );
    }

    #[test]
    fn guard_logs_a_string_payload() {
        let id = 7;
        let lines = logged_by(|| guard("on_touch", (), || panic!("bad pointer {id}")));
        assert_eq!(
            lines[0].1,
            "frust-shell: panic caught at FFI boundary in on_touch: bad pointer 7"
        );
    }

    #[test]
    fn run_guarded_thread_logs_the_payload_at_the_end_of_its_line() {
        let lines = logged_by(|| run_guarded_thread("gpu", || panic!("device lost")));
        assert_eq!(
            lines,
            [(
                log::Level::Error,
                "frust-shell: panic caught in render thread gpu; thread exiting cleanly \
                 (surface teardown + ack drain run via RenderReceiver drop): device lost"
                    .to_string()
            )]
        );
    }

    /// What a [`FakeApp`]'s rebuild does.
    #[derive(Default)]
    enum FakeRebuild {
        #[default]
        Succeeds,
        /// Records a failure on the tree, then panics.
        PoisonsAndPanics,
        /// Panics with the root left healthy.
        Panics,
    }

    /// Stands in for an app tree: what its rebuild does, how often it ran, and
    /// the failure its root recorded. Only those two methods are reachable.
    #[derive(Default)]
    struct FakeApp {
        on_rebuild: FakeRebuild,
        rebuilds: usize,
        failure: Option<frust_core::RebuildFailure>,
    }

    impl FakeApp {
        fn new(on_rebuild: FakeRebuild) -> Self {
            Self {
                on_rebuild,
                ..Self::default()
            }
        }
    }

    impl AppTree for FakeApp {
        fn rebuild(&mut self) {
            self.rebuilds += 1;
            match self.on_rebuild {
                FakeRebuild::Succeeds => {}
                FakeRebuild::PoisonsAndPanics => {
                    self.failure = Some(frust_core::RebuildFailure {
                        message: "the page broke".to_string(),
                        during: frust_core::RebuildStage::Build,
                    });
                    panic!("the page broke");
                }
                FakeRebuild::Panics => panic!("not the root"),
            }
        }
        fn rebuild_failure(&self) -> Option<&frust_core::RebuildFailure> {
            self.failure.as_ref()
        }
        fn take_change_flags(&mut self) -> frust_core::view::ChangeFlags {
            unimplemented!()
        }
        fn has_pending_change_flags(&self) -> bool {
            unimplemented!()
        }
        fn repaint_pending(&self) -> bool {
            unimplemented!()
        }
        fn is_pointer_captured(&self) -> bool {
            unimplemented!()
        }
        fn is_focus_active(&self) -> bool {
            unimplemented!()
        }
        fn focus_ime_generation(&self) -> u64 {
            unimplemented!()
        }
        fn focus_epoch(&self) -> u64 {
            unimplemented!()
        }
        fn layout(&mut self, _: Size, _: &mut dyn Any) {
            unimplemented!()
        }
        fn paint(
            &mut self,
            _: &mut dyn frust_core::PaintScene,
            _: frust_core::anim::FrameTime,
        ) -> frust_core::PaintOutcome {
            unimplemented!()
        }
        fn event(&mut self, _: &frust_core::event::InputEvent) -> frust_core::event::EventOutcome {
            unimplemented!()
        }
        fn ime_apply(
            &mut self,
            _: frust_core::event::EditingState,
        ) -> frust_core::event::EventOutcome {
            unimplemented!()
        }
        fn ime_state(&self) -> Option<frust_core::event::ImeState> {
            unimplemented!()
        }
        fn set_modifiers(&mut self, _: frust_core::Modifiers) -> bool {
            unimplemented!()
        }
        fn set_platform_text_input(&mut self, _: frust_core::event::PlatformTextInput) {
            unimplemented!()
        }
        fn key_left_to_platform(&self) -> bool {
            unimplemented!()
        }
        fn cancel_held_keys(&mut self) -> frust_core::event::EventOutcome {
            unimplemented!()
        }
        fn take_clipboard_write(&mut self) -> Option<String> {
            unimplemented!()
        }
        fn take_paste_request(&mut self) -> bool {
            unimplemented!()
        }
        fn set_theme(&mut self, _: Box<dyn Any>) {
            unimplemented!()
        }
        fn semantics(&mut self) -> frust_core::SemanticsUpdate {
            unimplemented!()
        }
        fn semantics_generation(&self) -> u64 {
            unimplemented!()
        }
        fn semantics_if_changed(&mut self, _: u64) -> Option<frust_core::SemanticsUpdate> {
            unimplemented!()
        }
        fn perform_accessibility_action(
            &mut self,
            _: u64,
            _: frust_core::accesskit::Action,
            _: Option<frust_core::accesskit::ActionData>,
        ) -> frust_core::event::EventOutcome {
            unimplemented!()
        }
    }

    #[test]
    fn a_first_rebuild_that_poisoned_the_root_returns_and_logs_once() {
        let mut app = FakeApp::new(FakeRebuild::PoisonsAndPanics);
        let lines = logged_by(|| contain_first_rebuild(&mut app));
        assert_eq!(app.rebuilds, 1);
        assert_eq!(
            lines,
            [(
                log::Level::Error,
                "frust-shell: panic caught in the first rebuild; the first frame replaces the \
                 tree: the page broke"
                    .to_string()
            )]
        );
    }

    #[test]
    fn a_first_rebuild_that_panicked_without_poisoning_re_raises_its_payload() {
        let mut app = FakeApp::new(FakeRebuild::Panics);
        let mut raised = None;
        let lines = logged_by(|| {
            raised = catch_unwind(AssertUnwindSafe(|| {
                contain_first_rebuild(&mut app);
            }))
            .err();
        });
        let payload = raised.expect("the panic goes on to the caller");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"not the root"));
        assert!(lines.is_empty(), "the outer guard logs it: {lines:?}");
    }

    #[test]
    fn a_first_rebuild_that_does_not_panic_is_untouched() {
        let mut app = FakeApp::default();
        let lines = logged_by(|| contain_first_rebuild(&mut app));
        assert_eq!(app.rebuilds, 1);
        assert!(lines.is_empty());
    }

    /// A view with nothing in it, for a real app tree.
    struct EmptyView;

    struct EmptyWidget;

    impl frust_core::widget::Widget for EmptyWidget {
        fn layout(
            &mut self,
            _ctx: &mut frust_core::widget::LayoutCtx,
            _bc: &frust_core::layout::BoxConstraints,
        ) -> kurbo::Size {
            kurbo::Size::ZERO
        }

        fn paint(
            &mut self,
            _ctx: &mut frust_core::widget::PaintCtx,
            _scene: &mut dyn frust_core::PaintScene,
        ) {
        }
    }

    impl frust_core::view::View<bool> for EmptyView {
        type Element = EmptyWidget;

        fn build(&self, _ctx: &mut frust_core::view::BuildCtx<'_>) -> EmptyWidget {
            EmptyWidget
        }

        fn rebuild(
            &self,
            _prev: &Self,
            _element: &mut EmptyWidget,
            _ctx: &mut frust_core::view::BuildCtx<'_>,
        ) -> frust_core::view::ChangeFlags {
            frust_core::view::ChangeFlags::NONE
        }
    }

    /// The first rebuild of a real app tree, whose build closure panics if
    /// `panics`, as a shell's create path runs it.
    fn first_built_tree(panics: bool) -> Box<dyn crate::AppTree> {
        let mut app = crate::new_boxed_app(panics, |panics: &mut bool| {
            assert!(!*panics, "the page broke");
            EmptyView
        });
        contain_first_rebuild(app.as_mut());
        app
    }

    #[test]
    fn a_healthy_app_tree_reports_no_rebuild_failure() {
        assert!(first_built_tree(false).rebuild_failure().is_none());
    }

    #[test]
    fn an_app_tree_whose_first_build_panicked_is_kept_and_reports_the_failure() {
        let mut app = first_built_tree(true);
        let failure = app.rebuild_failure().expect("the root is poisoned");
        assert_eq!(failure.during, frust_core::RebuildStage::Build);
        assert!(failure.message.contains("the page broke"));
        // The first frame's rebuild: it returns, and the failure stands.
        app.rebuild();
        assert!(app.rebuild_failure().is_some());
    }

    #[test]
    fn payload_text_replaces_a_non_string_payload() {
        assert_eq!(payload_text(&42_u32), NON_STRING_PAYLOAD);
    }

    #[test]
    fn payload_text_keeps_newlines_on_one_line() {
        assert_eq!(payload_text(&"left\nright"), "left\\nright");
    }

    #[test]
    fn payload_text_keeps_carriage_returns_on_one_line() {
        assert_eq!(payload_text(&"a\rb\r\nc"), "a\\rb\\r\\nc");
    }

    #[test]
    fn payload_text_cuts_a_long_payload_on_a_char_boundary() {
        let fits = "a".repeat(MAX_PAYLOAD_BYTES);
        assert_eq!(payload_text(&fits.clone()), fits);

        // The two-byte char would straddle the limit, so it is dropped whole.
        let head = "a".repeat(MAX_PAYLOAD_BYTES - 1);
        assert_eq!(
            payload_text(&format!("{head}\u{e9}tail")),
            format!("{head}...")
        );
    }
}
