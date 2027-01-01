//! Platform-agnostic shell plumbing shared by every Frust platform shell.
//!
//! The Android (`frust-shell-android`) and iOS shells both need the same
//! non-FFI machinery: the [`AppTree`] type-erasure that lets a non-generic
//! native handle drive any app's `State`/`build`, a handful of pure
//! helpers for crossing an FFI boundary safely ([`guard`]) and turning an
//! untrusted density into HiDPI layout math ([`sanitize_scale`]/[`logical_size`]/
//! [`logical_insets`]/[`logical_corner_insets`], the last two converting platform
//! per-edge insets and window-control corners into a logical
//! [`WindowInsets`](frust_core::insets::WindowInsets) /
//! [`CornerInsets`](frust_core::insets::CornerInsets)),
//! the shared window-shape publish path ([`window_metrics`] assembling a
//! logical [`WindowMetrics`](frust_core::WindowMetrics) and
//! [`WindowMetricsPublisher`] deciding — on all three shells — whether it
//! actually changed and so may be re-provided to app code),
//! the app-facing theme override slot ([`set_app_theme`]/
//! [`set_app_theme_following_platform`]/[`clear_app_theme`]/
//! [`ThemeOverrideWatcher`] — see [`theme_override`]'s module docs for the
//! layering rationale), the [`perf`] module's frame-timing/startup-span
//! instrumentation, the [`frame_gate`] module's shared skip-frame decision
//! ([`FrameGate`]/[`FrameInputs`]/[`FrameDecision`]) the mobile shells consult
//! to idle on unchanged frames, the [`resample`]
//! module's pointer-event resampling ([`PointerResampler`]) plus deadline-aware
//! pacing helpers the mobile shells drive from their touch + frame paths, and
//! the [`render_split`] module's UI→render-thread plumbing
//! ([`render_channel`]'s latest-wins scene handoff + [`RenderCommand`]/[`Ack`]
//! lifecycle vocabulary, gated by [`render_thread_enabled`], plus
//! [`scene_return_channel`]'s reverse give-back slot restoring buffer reuse
//! across the split) the shells split the frame pipeline across. The
//! [`platform_view`] module is the differ turning `frust-core`'s
//! per-paint-pass platform-view frames into an idempotent
//! [`ViewCommand`]/[`PlatformViewState`] backlog both mobile shells' FFI peek
//! getters serve, and [`surface_mode`] is the
//! process-global translucent-surface pair: the host **declaration** latch
//! ([`declare_host_translucent_surface`]/[`SurfaceModeWatcher`]) — settable
//! only by each shell's own JNI/C-ABI host-glue callback, never re-exported
//! past this crate — each shell's
//! surface-creation path reads pre-configure, plus the **resolved** slot
//! ([`publish_resolved_surface_mode`]/[`resolved_surface_mode`]) each mobile
//! shell publishes the live surface's actual verdict
//! into, so app code can observe a `RefusedTranslucent` platform refusal
//! instead of an invisible native sibling. Behind the non-default `gpu`
//! cargo feature, [`gpu`] carries the process-wide GPU-device slot
//! ([`gpu::GpuPublisher`]/[`gpu::with_gpu_handle`]) a shell's render
//! executor publishes its device into, replaceable and generation-tagged, type-erased so this crate still
//! names no GPU type — see the module's own docs. The [`overlay`] module is
//! the shells' shared overlay-surface core: the layer/surface table whose
//! withdraw never blocks, the `FRUST_OVERLAYS` switch, the frame-request
//! latch, cut assembly and the present-skew window; [`hosted_surface`]
//! presents a hosted subtree on a surface the shell places itself, never on
//! the main one. [`build_tree_update`]
//! (with its owned-pieces form [`tree_update_from_parts`]) is the one
//! semantics → accesskit tree assembly every shell pushes, stamping the
//! logical→physical scale on the root node.
//!
//! This crate is deliberately platform-free: it depends on `frust-core`
//! (retained tree / `RenderRoot`) plus `frust-scene`/`frust-text`/
//! `frust-theme` for the types a shell composes around it, but never on
//! `jni`/`ndk`/`winit`. It contains no `unsafe` and no FFI, so it compiles
//! unchanged on the host and on `aarch64-linux-android`/iOS with no cfg
//! gymnastics. Each platform shell keeps its own FFI boundary (JNI exports,
//! raw-window handling) and reuses this crate rather than duplicating the
//! plumbing.

mod a11y;
mod app_tree;
/// The in-app devtools service's shell side — the [`DevtoolsUi`](devtools::DevtoolsUi)
/// hop seam, the process-wide [`start`](devtools::start)/[`pump`](devtools::pump)
/// pair, and the `DevtoolsBackend` implementation behind them. Compiled only
/// under the `devtools` cargo feature; absent entirely otherwise (see the
/// module's own docs).
#[cfg(feature = "devtools")]
pub mod devtools;
mod ffi_support;
pub mod font_registry;
pub mod frame_gate;
/// The process-wide replaceable GPU-device slot — [`gpu::GpuPublisher`]/
/// [`gpu::with_gpu_handle`] — a shell's render executor publishes its device into, and the facade's `frust::gpu::with_context` (see
/// `crates/frust/src/lib.rs`) reads it back. Compiled only under the `gpu`
/// cargo feature; absent entirely otherwise, and type-erased even then so
/// this crate names no GPU type (see the module's own docs).
#[cfg(feature = "gpu")]
pub mod gpu;
/// Maps mobile hardware-key data to key events and routes each press.
pub mod hardware_key;
/// Presents a core hosted subtree on a surface the shell places: commands, the size and
/// readiness handshake, per-frame draws, input and accessibility helpers.
pub mod hosted_surface;
mod locale_default;
/// Maps a mobile mouse or trackpad to mouse-identity pointer, scroll and leave input.
pub mod mouse_pointer;
pub mod overlay;
pub mod perf;
pub mod platform_view;
/// Pairs a key release with the logical key reported at press.
pub mod pressed_keys;
pub mod render_split;
pub mod resample;
pub mod shortcut_publish;
mod surface_mode;
mod system_ui;
mod theme_default;
mod theme_override;

pub use a11y::{build_tree_update, publish_radio_selection_as_checked, tree_update_from_parts};
pub use app_tree::{AppTree, new_boxed_app, new_boxed_app_with};
pub use ffi_support::{
    DISPLAY_FEATURE_STRIDE, MAX_PAYLOAD_BYTES, NON_STRING_PAYLOAD, WindowMetricsPublisher,
    contain_first_rebuild, display_features_from_pack, guard, logical_corner_insets,
    logical_insets, logical_size, merge_corner_insets, merge_display_features, merge_inset_edges,
    merge_vertical_bar_edge, payload_text, physical_display_feature_pack, run_guarded_thread,
    sanitize_scale, scale_display_feature_pack, vertical_bar_edge_from_raw, window_metrics,
};
pub use frame_gate::{
    FrameDecision, FrameGate, FrameInputs, FramePacing, anim_pacing_kill_switch_engaged,
};
pub use locale_default::{
    BackgroundFlush, BackgroundFlushOutcome, FontCacheFlush, LocaleDefaultWatcher,
};
pub use mouse_pointer::{MousePointer, WHEEL_SCALE_RATE_PER_STEP};
pub use platform_view::{PlatformViewState, ViewCommand};
pub use render_split::{
    Ack, AckWaiter, FrameMeta, NO_RENDER_THREAD_VAR, RenderBatch, RenderCommand, RenderEvent,
    RenderPhase, RenderReceiver, RenderSender, SceneFrame, SceneReturnReceiver, SceneReturnSender,
    SurfaceSize, ack_pair, next_render_phase, render_channel, render_thread_enabled,
    scene_return_channel,
};
pub use resample::{PointerResampler, RawPointerSample};
pub use shortcut_publish::ShortcutPublisher;
pub use surface_mode::{
    ResolvedSurfaceMode, SurfaceMode, SurfaceModeWatcher, declare_host_translucent_surface,
    publish_resolved_surface_mode, resolved_surface_mode,
};
pub use system_ui::{
    StatusBarStyle, SystemUiMode, SystemUiOverlay, SystemUiWatcher, current_system_ui_mode,
    encoded_state, set_status_bar_style, set_system_ui_mode, status_bar_icons_are_light,
    status_bar_style,
};
pub use theme_default::{default_theme, set_default_theme};
pub use theme_override::{
    OverridePoll, ThemeOverrideWatcher, clear_app_theme, effective_brightness_for_platform_change,
    set_app_theme, set_app_theme_following_platform, theme_override_active,
};
