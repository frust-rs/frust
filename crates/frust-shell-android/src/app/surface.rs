//! Surface lifecycle and window shape: every arm that reacts to the host's
//! surface being created, recreated, resized or destroyed, the
//! resolved-translucency sync (this module is the shell's only
//! `publish_resolved_surface_mode` caller — the construction seed and the
//! per-frame beat both live here), and the insets/window-metrics re-provides
//! those shape changes drive.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use frust_core::insets::{DisplayFeatures, WindowInsets};
use frust_reactive::{ReactiveRuntime, provide_context};
use frust_render::{RenderContext, SurfaceRenderer};
use frust_shell_common::{
    AppTree, PlatformViewState, SurfaceSize, display_features_from_pack, logical_insets,
    merge_display_features, merge_inset_edges, physical_display_feature_pack,
    publish_resolved_surface_mode, sanitize_scale, scale_display_feature_pack,
};
use ndk::native_window::NativeWindow;

use super::AndroidAppHandle;
use super::executor::FrameExecutor;
use super::render::{note_scale, publish_ledger};

/// Seed the two RESOLVED-translucency consumers at construction, before the
/// first rebuild ([`AndroidAppHandle::new`]).
///
/// Thread the surface's RESOLVED translucency into the render root so
/// the platform-view hole-punch clears each Mode B slot's rect — and
/// only when the surface really came up translucent, not merely
/// requested. At construction the split's surface may still be
/// installing render-side, so this reads the request-seeded flag; the
/// per-frame [`AndroidAppHandle::sync_translucent_resolved`] re-reads it every
/// frame and downgrades within one frame of a fallback.
///
/// The app-facing RESOLVED slot is seeded from that same value, so app/plugin
/// code reading `frust::resolved_surface_mode()` during the very first rebuild
/// sees a real verdict rather than `Unknown`. Re-published every frame by
/// `sync_translucent_resolved` — which is why this lives here beside it rather
/// than inline in the constructor: the slot has exactly one publishing module.
pub(super) fn seed_translucent_resolved(
    app: &mut dyn AppTree,
    translucent_resolved: &Arc<AtomicBool>,
) {
    let resolved_translucent = crate::ffi_support::read_resolved_translucency(translucent_resolved);
    app.set_surface_translucent(resolved_translucent);
    publish_resolved_surface_mode(resolved_translucent);
}

impl AndroidAppHandle {
    /// Re-read the live surface's RESOLVED translucency and push it into the
    /// render root, returning it for this frame's base-color choice.
    ///
    /// Two sources, one flag:
    /// - **Inline** (`FRUST_NO_RENDER_THREAD`): the renderer lives on this
    ///   thread, so its `surface_resolved_translucent()` is authoritative and
    ///   is copied into the shared flag here — never stale, even after a failed
    ///   reinstall (the renderer still describes whatever surface is live).
    /// - **Split** (default): the render thread stored the resolution when it
    ///   installed the surface; this is a plain atomic load.
    ///
    /// Cheap enough to call every frame: one enum match plus one atomic load,
    /// and `AppTree::set_surface_translucent` is no-op-if-unchanged (it marks
    /// `ChangeFlags::PAINT` only on an actual flip, which is exactly what makes
    /// a downgrade repaint without the punch).
    ///
    /// Also the shell's single publish point for the app-facing RESOLVED slot
    /// (`frust::resolved_surface_mode()`): app code polls that slot
    /// during rebuild, so it has to be current *before* the rebuild this frame
    /// leads into — publishing here rather than at the install sites keeps one
    /// UI-thread beat as the source for both consumers (the render root and the
    /// app), split and inline alike. One uncontended `Mutex` store per frame.
    pub(super) fn sync_translucent_resolved(&mut self) -> bool {
        if let FrameExecutor::Inline(inline) = &self.executor {
            crate::ffi_support::publish_resolved_translucency(
                &self.translucent_resolved,
                Some(inline.renderer.surface_resolved_translucent()),
            );
        }
        let resolved = crate::ffi_support::read_resolved_translucency(&self.translucent_resolved);
        publish_resolved_surface_mode(resolved);
        self.app.set_surface_translucent(resolved);
        resolved
    }

    /// The current surface's window, if any (used by [`crate::jni_glue`] to
    /// compare against a newly delivered `Surface` before deciding whether a
    /// `surfaceChanged` is a resize or a recreate).
    pub(crate) fn window(&self) -> Option<&NativeWindow> {
        self.window.as_ref()
    }

    /// Whether the render-thread split is engaged (as opposed to the inline
    /// fallback) — the FFI layer branches surface (re)creation on this: the split
    /// routes it through owned channel commands (safe), the inline path drives the
    /// `unsafe` surface creation directly with [`Self::inline_renderer_mut`].
    pub(crate) fn executor_is_split(&self) -> bool {
        matches!(self.executor, FrameExecutor::Split(_))
    }

    /// Whether the render thread signalled a fatal, unrecoverable first-surface
    /// install failure, read by
    /// [`crate::jni_glue::native_on_frame`] to tell Kotlin to stop the
    /// Choreographer loop. The split reads its shared `fatal` flag; the inline
    /// fallback never faults here — a failed first install returns `Err` from
    /// `create_handle`, so `nativeInit` yields the `0` handle and no frame is ever
    /// driven — so it is always `false`.
    pub(crate) fn render_fatal(&self) -> bool {
        match &self.executor {
            FrameExecutor::Split(split) => split.fatal.load(Ordering::Acquire),
            FrameExecutor::Inline(_) => false,
        }
    }

    /// Access to the inline render context + renderer for the FFI layer to drive
    /// an `unsafe` surface *creation* (the one lifecycle transition that crosses
    /// the raw-pointer boundary). `None` in the render-thread split — there the
    /// render thread owns the renderer and surface (re)creation is a channel
    /// command (see [`Self::split_recreate_surface`] / the render loop).
    pub(crate) fn inline_renderer_mut(
        &mut self,
    ) -> Option<(&mut RenderContext, &mut SurfaceRenderer)> {
        match &mut self.executor {
            FrameExecutor::Inline(inline) => Some((&mut inline.render_cx, &mut inline.renderer)),
            FrameExecutor::Split(_) => None,
        }
    }

    /// Recreate the surface against `new_window` in the render-thread split
    /// (the inline path drives its own `unsafe` recreation in the FFI layer).
    ///
    /// The window-release ordering is the split's real hazard: the render thread
    /// holds the OLD surface built from the OLD window's raw pointer, so the UI
    /// thread must not release the old [`NativeWindow`] until the render thread has
    /// dropped that surface. So this **first** blocks on a barriered
    /// `SurfaceDestroyed` (the render thread drops the old surface and acks),
    /// **then** releases the old window, **then** hands the new window's pointer
    /// across for the render thread to build a fresh surface — the new window is
    /// retained here to keep its `ANativeWindow` alive for that new surface.
    pub(crate) fn split_recreate_surface(
        &mut self,
        new_window: NativeWindow,
        physical: (u32, u32),
        density: f32,
    ) {
        // Read the new window's raw pointer before it is moved into `self.window`
        // below (moving the wrapper leaves the underlying `ANativeWindow` — and
        // thus this pointer — unchanged).
        let ptr = new_window.ptr().as_ptr().cast::<c_void>();
        if let FrameExecutor::Split(split) = &mut self.executor {
            // Barrier: the render thread drops the old surface and acks before we
            // release the old window.
            split.destroy_surface_barrier();
        }
        // Old surface gone → releasing the old `NativeWindow`
        // (`ANativeWindow_release` via its `Drop`) is now safe.
        self.window = None;
        self.physical = physical;
        let old_scale = std::mem::replace(&mut self.scale, density);
        self.window = Some(new_window);
        if let FrameExecutor::Split(split) = &mut self.executor {
            split.send_surface_created(
                ptr,
                SurfaceSize {
                    width: physical.0,
                    height: physical.1,
                    scale: density as f64,
                },
            );
        }
        // Surface (re)creation: force the next frame to run + lay out at the new
        // dimensions and open the resume-warmup window.
        self.surface_dirty = true;
        self.frame_gate.note_resumed();
        // The new surface may come up at new dimensions/density — republish the
        // window-shape context (self-guarded, so a same-size recreate is silent).
        self.rescale_display_features(old_scale);
        self.push_window_metrics();
        // The old surface (and everything Kotlin's `FrustSurfaceView` composited
        // behind it) is gone — replay Create+Update for every currently-live
        // platform-view slot so the native side rebuilds its whole
        // sibling-view hierarchy from scratch rather than assuming any prior
        // placement survived. The replay supersedes every held batch, and the
        // frames those batches were paired with belong to the surface that just
        // went away — so the pairing goes with it.
        self.platform_view_state.reset_for_surface_recreate();
        self.fold_overlay_commands();
        self.platform_view_due.clear();
        // ...and with it the tail's hold: neither stage may outlive the
        // frames it refers to (mirroring the pairing above).
        self.sync_tail.clear();
        // The new surface re-resolves its alpha mode from scratch;
        // the render thread stores the outcome when it installs. Re-push
        // whatever is known now — the next `frame` re-reads it, so a
        // downgrade lands within one frame of the install.
        self.sync_translucent_resolved();
    }

    /// Record the window + physical size backing a freshly (re)created surface.
    ///
    /// Assigning `window` last drops the previous [`NativeWindow`] (releasing it)
    /// — safe here because the previous surface was already torn down inside the
    /// preceding `on_surface_created_from_android_window`.
    ///
    /// `density` is this configuration's `displayMetrics.density`: stored raw
    /// and re-sanitized at every use (layout/paint/insets),
    /// so a config change that alters the device pixel ratio takes effect on the
    /// next frame. Stored raw for the same reason `nativeInit`'s `scale` is —
    /// `sanitize_scale` runs once per frame at the point of use.
    pub(crate) fn set_window(&mut self, window: NativeWindow, physical: (u32, u32), density: f32) {
        self.physical = physical;
        let old_scale = std::mem::replace(&mut self.scale, density);
        self.window = Some(window);
        // Inline only (the split does both render-side): the recreated
        // engine starts with an empty retained store — publish its empty
        // ledger before the next paint — and the surface may have come back at
        // another density, which the renderer notes for the next resize.
        if let FrameExecutor::Inline(inline) = &mut self.executor {
            note_scale(&mut inline.renderer, sanitize_scale(density));
            publish_ledger(&mut inline.renderer);
        }
        // Surface (re)creation: force the next frame to run (and lay out at the
        // new dimensions) and open the gate's resume-warmup window — the first
        // ticks after a surface swap must not be gated away.
        self.surface_dirty = true;
        self.frame_gate.note_resumed();
        // See `split_recreate_surface`'s matching call: a new surface means a
        // fresh native-view hierarchy on the Kotlin side, and the
        // release-gate pairing refers to the old surface's frames.
        //
        // A recreate can also land at new dimensions/density — republish the
        // window-shape context (self-guarded, so a same-size recreate is silent).
        self.rescale_display_features(old_scale);
        self.push_window_metrics();
        self.platform_view_state.reset_for_surface_recreate();
        self.fold_overlay_commands();
        self.platform_view_due.clear();
        // ...and with it the tail's hold: neither stage may outlive the
        // frames it refers to (mirroring the pairing above).
        self.sync_tail.clear();
        // Inline recreate: the renderer on this thread already holds the new
        // surface, so this reads its freshly RESOLVED translucency
        // — a recreate that fell back to opaque degrades to Mode A here rather
        // than punching black holes for the rest of the process.
        self.sync_translucent_resolved();
    }

    /// Resize the live surface in place (same window, new dimensions). Safe: no
    /// raw pointers — inline reconfigures the renderer's swapchain directly; the
    /// split sends a `RenderCommand::SurfaceChanged` command.
    ///
    /// `density` re-sanitizes and stores the display's device pixel ratio for
    /// this configuration (see [`Self::set_window`]). A changed one replays the
    /// platform views' geometry, whose logical rects may not have moved.
    pub(crate) fn resize_surface(&mut self, physical: (u32, u32), density: f32) {
        // Without a window there is no earlier surface to have changed from.
        let rescaled =
            self.window.is_some() && PlatformViewState::scale_changed(self.scale, density);
        match &mut self.executor {
            FrameExecutor::Inline(inline) => {
                inline
                    .renderer
                    .on_surface_changed(&inline.render_cx, physical.0, physical.1);
                // A density change rides the same `surfaceChanged`: clear the
                // retained store and publish its empty ledger before the next
                // paint reads it.
                note_scale(&mut inline.renderer, sanitize_scale(density));
            }
            FrameExecutor::Split(split) => split.resize(SurfaceSize {
                width: physical.0,
                height: physical.1,
                scale: density as f64,
            }),
        }
        self.physical = physical;
        let old_scale = self.scale;
        self.scale = density;
        // In-place resize: force the next frame to run and relayout at the new
        // size, and open the warmup window — same rationale as
        // `set_window`.
        self.surface_dirty = true;
        self.frame_gate.note_resumed();
        // New logical size and/or density: republish the window-shape context
        // (self-guarded, so a `surfaceChanged` re-reporting identical
        // dimensions publishes nothing). After a density change the display
        // features are recomputed here, but the edge insets in `self.insets`
        // are still logical at the old scale: Kotlin's `FrustSurfaceView` sends
        // them again right after, and `set_insets` converts them.
        self.rescale_display_features(old_scale);
        self.push_window_metrics();
        if rescaled && self.platform_view_state.replay_geometry() {
            self.fold_overlay_commands();
            // Paired with the frame forced above, the first at the new scale,
            // so the native views move together with their punched holes.
            let (generation, _) = self.platform_view_state.commands();
            self.platform_view_due
                .record(generation, self.executor.submitted_frame_id() + 1);
        }
    }

    /// `nativeOnInsetsChanged`: convert the platform's physical-px per-edge insets
    /// to logical px with the stored scale and push them onto the render root.
    /// Mirrors [`Self::set_appearance`]'s two-path
    /// delivery shape but for insets: `AppTree::set_insets` threads them into
    /// layout/paint (widget path — a `SafeArea`'s `LayoutCtx::window_insets`), and
    /// [`Self::push_insets`] re-`provide_context`s them for app code
    /// (`use_context::<WindowInsets>()` in `Component::build`).
    ///
    /// `physical` is the eight-value pack `logical_insets` expects (`view_padding`
    /// then `view_insets`, each l/t/r/b — see [`logical_insets`]). No-op-guarded on
    /// `PartialEq`: a shell that re-reports unchanged insets neither relayouts nor
    /// re-provides. On a real change, `RenderRoot::set_insets` marks `LAYOUT |
    /// PAINT` pending, which the frame gate already treats as
    /// dirty (`change_flags_pending`) — no new gate input needed. The continuous
    /// Choreographer loop repaints the next tick with no extra wake.
    ///
    /// Replaces only the edge half: display features, corners and the bar edge
    /// are kept.
    ///
    /// On a real change (after the no-op guard), emits an `info`-level log line
    /// for inspection by smoke tests and human observers: the exact format string
    /// `frust-insets view_padding l={:.1} t={:.1} r={:.1} b={:.1} view_insets l={:.1} t={:.1} r={:.1} b={:.1} scale={:.2}`.
    pub(crate) fn set_insets(&mut self, physical: [f64; 8]) {
        let scale = sanitize_scale(self.scale);
        let edges = logical_insets(physical, scale);
        let Some(insets) = merge_inset_edges(self.insets, edges) else {
            return; // no-op push — skip both the relayout and the re-provide
        };
        // Emit insets log ONLY in debug builds (debug_assertions) rather than log::debug.
        // The Android logger is initialised with max_level=Info in every build (see
        // jni_glue.rs:579-582), so debug! would never reach logcat. This line is required
        // by scripts/testing/android-smoke.sh, which greps the exact format from debug APKs
        // where debug_assertions is enabled. The format string and log target are unchanged;
        // release builds omit this log entirely.
        if cfg!(debug_assertions) {
            log::info!(
                target: "frust",
                "frust-insets view_padding l={:.1} t={:.1} r={:.1} b={:.1} view_insets l={:.1} t={:.1} r={:.1} b={:.1} scale={:.2}",
                insets.view_padding.left,
                insets.view_padding.top,
                insets.view_padding.right,
                insets.view_padding.bottom,
                insets.view_insets.left,
                insets.view_insets.top,
                insets.view_insets.right,
                insets.view_insets.bottom,
                scale
            );
        }
        self.commit_insets(insets);
    }

    /// `nativeOnDisplayFeatures`: folds and cutouts as a
    /// [`DISPLAY_FEATURE_STRIDE`](frust_shell_common::DISPLAY_FEATURE_STRIDE)
    /// pack in physical px, in the surface view's own coordinates (which differ
    /// from window coordinates when native app chrome pads the root). Replaces
    /// only the display features of the stored insets; an unchanged push neither
    /// relayouts nor re-provides.
    pub(crate) fn set_display_features(&mut self, pack: &[f32]) {
        let scale = sanitize_scale(self.scale);
        let (features, dropped) =
            display_features_from_pack(&scale_display_feature_pack(pack, scale));
        let Some(insets) = merge_display_features(self.insets, features) else {
            return;
        };
        if dropped > 0 {
            log::warn!(
                "nativeOnDisplayFeatures: kept {} display features, dropped {dropped} over the limit of {}",
                features.len(),
                DisplayFeatures::MAX
            );
        }
        self.commit_insets(insets);
    }

    /// Recompute the logical display features after the density moved from
    /// `old_scale`. The physical pack is recovered from the stored features, so
    /// the handle keeps no second copy.
    fn rescale_display_features(&mut self, old_scale: f32) {
        let old_scale = sanitize_scale(old_scale);
        if old_scale == sanitize_scale(self.scale) {
            return;
        }
        let pack = physical_display_feature_pack(self.insets.display_features, old_scale);
        self.set_display_features(&pack);
    }

    /// Store changed insets and deliver them. The composite window-shape context
    /// carries a copy, so this is also a metrics change (self-guarded).
    fn commit_insets(&mut self, insets: WindowInsets) {
        self.insets = insets;
        self.push_insets(insets);
        self.push_window_metrics();
    }

    /// Push the current [`WindowInsets`] to both delivery paths — into the render
    /// root (`AppTree::set_insets`, the widget/layout path) and
    /// re-`provide_context`ed under the process-wide root [`ReactiveRuntime`]'s
    /// owner for app-side `use_context::<WindowInsets>()` reads. Mirrors
    /// [`Self::push_theme`]'s shape exactly (the theme re-provide precedent).
    fn push_insets(&mut self, insets: WindowInsets) {
        self.app.set_insets(insets);
        match ReactiveRuntime::get() {
            Some(rt) => rt.with_owner(|| provide_context(insets)),
            None => provide_context(insets),
        }
    }

    /// Re-`provide_context` the window's [`WindowMetrics`](frust_core::WindowMetrics)
    /// for app-side `use_context::<WindowMetrics>()` reads — **only when it
    /// actually changed** (`WindowMetricsPublisher::poll` returns `None`
    /// otherwise).
    ///
    /// Mirrors [`Self::push_insets`]/[`Self::push_theme`]'s re-provide shape,
    /// with two deliberate differences:
    ///
    /// - **Guarded, never per-frame.** `WindowMetrics` is delivered *alongside*
    ///   the standalone `WindowInsets` context (which keeps working untouched),
    ///   not through it, and it is not pushed into the render root at all — so
    ///   nothing else rate-limits it. `provide_context` is a plain map insert
    ///   that notifies nothing, but an unconditional per-frame re-provide would
    ///   still pay a lock write plus an allocation every frame across the FFI
    ///   boundary for no observable benefit. The publisher's change detection
    ///   is what keeps a static window quiet.
    /// - **Called from the entry points where the inputs move**, not from
    ///   [`Self::frame`]: `nativeOnSurfaceChanged` → [`Self::resize_surface`] /
    ///   [`Self::set_window`] / [`Self::split_recreate_surface`] (size + density)
    ///   and `nativeOnInsetsChanged` → [`Self::set_insets`] /
    ///   `nativeOnDisplayFeatures` → [`Self::set_display_features`] (insets).
    ///   `frame` only reads what those already stored.
    ///
    /// Units: the size is converted from the surface's physical px with the same
    /// `sanitize_scale`d density every other consumer uses, and `self.insets` is
    /// already logical (`logical_insets` ran in [`Self::set_insets`]) — so the
    /// published metrics are logical throughout, matching iOS and desktop.
    fn push_window_metrics(&mut self) {
        let scale = sanitize_scale(self.scale);
        let Some(metrics) = self.window_metrics.poll(self.physical, scale, self.insets) else {
            return; // unchanged — no re-provide, no app-wide rebuild
        };
        match ReactiveRuntime::get() {
            Some(rt) => rt.with_owner(|| provide_context(metrics)),
            None => provide_context(metrics),
        }
    }

    /// This handle's device pixel ratio, sanitized the same way every other
    /// scale-consuming call site does (`dispatch_touch`/`set_insets`/
    /// `frame`'s layout step) — the one value `crate::jni_glue`'s
    /// `nativePlatformViewCommands` needs to convert the differ's logical-px
    /// rects to physical px at the FFI boundary, without exposing the raw
    /// `scale` field (private to this module) across the `jni_glue`/`app`
    /// module boundary.
    pub(crate) fn sanitized_scale(&self) -> f64 {
        sanitize_scale(self.scale)
    }

    /// `nativeOnSurfaceDestroyed`: end any held mouse press first (the host
    /// sends no release for it once the surface is gone), then drop the
    /// surface and release its window.
    pub(crate) fn destroy_surface(&mut self) {
        self.cancel_held_mouse_buttons();
        match &mut self.executor {
            FrameExecutor::Inline(inline) => {
                inline.renderer.on_surface_destroyed();
                // The torn-down engine's pages are gone: publish the empty
                // ledger now, so the first paint after the surface comes back
                // names none of them. (The split publishes render-side before
                // acknowledging the barrier.)
                publish_ledger(&mut inline.renderer);
            }
            FrameExecutor::Split(split) => split.destroy_surface_barrier(),
        }
        // Barrier complete (split) / surface dropped (inline): releasing the
        // window is now safe.
        self.window = None;
    }
}
