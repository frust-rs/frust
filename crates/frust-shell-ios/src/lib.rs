//! iOS platform shell: the Rust half of the C-ABI bridge.
//!
//! This crate is the iOS counterpart to `frust-shell-desktop`/
//! `frust-shell-android`. Where the desktop shell owns a `winit` event loop
//! and the Android shell is driven by a Kotlin `SurfaceView` over JNI, the iOS
//! shell is *driven* by the generated Swift app (see the Swift template): Swift
//! calls a fixed set of `frust_*` C functions, and each generated app supplies
//! its own `State`/`build` through the [`ios_app!`] macro, which stamps out
//! those exports bound to the app's types.
//!
//! # Layering
//!
//! Like the other shells, this is an integration crate: on iOS it composes
//! `frust-core` (the retained tree / `RenderRoot`), `frust-scene`,
//! `frust-render` (the `SurfaceRenderer` state machine) and
//! `frust-text`. The platform-agnostic plumbing (the `AppTree` erasure and the
//! `guard`/`sanitize_scale`/`logical_size` helpers) is reused from
//! `frust-shell-common` rather than duplicated. All of the C-ABI/render
//! composition is `#[cfg(target_os = "ios")]`; on every other target only the
//! macro definition and the pure host-testable helpers ([`ffi_support`]) compile,
//! so the crate is inert in a host `cargo test --workspace` and on Android.
//!
//! # GPU-device hand-back (`gpu` feature)
//!
//! This shell's `gpu` Cargo feature forwards into `frust-shell-common/gpu`
//! and `frust-render/gpu` (the process-wide device slot and its
//! `DeviceHandle` re-export — see `frust-shell-common`'s `gpu` module and
//! `crates/frust/src/lib.rs`'s `gpu` module), the same seam
//! `frust-shell-desktop`'s render executor installs its live device into.
//! This shell publishes its live device into that slot after every
//! successful surface install, from the render thread's loop (`ffi_glue::render_loop`
//! split) and from the inline executor, and withdraws it when the owner goes
//! away: one device per render context, so a recreated context (a new
//! view/render loop) publishes a fresh generation and the old device is
//! withdrawn when its loop exits. `frust::gpu::with_context` therefore
//! answers `Some` once a surface exists. A default (non-`gpu`) build carries
//! a zero-sized stand-in and is unchanged.
//!
//! # Unsafe
//!
//! This crate is a sanctioned `unsafe` zone: the framework crates
//! stay `unsafe`-free, but a platform shell must cross the FFI boundary. The
//! crate's `unsafe` surface is [`ffi_glue`]'s `unsafe` code — the call into
//! `on_surface_created_from_metal_layer`, the
//! `accessibility::IosA11yAdapter::new` construction (a sanctioned raw-`UIView*`
//! constructor, analogous to `frust-render`'s surface constructors — declared
//! `unsafe fn` in [`accessibility`] but *called* only from `ffi_glue`),
//! `Box::into_raw`/`from_raw` for the opaque handle, reconstituting it as a
//! `&mut`, and — under the default-off `FRUST_OVERLAYS` switch — the one
//! `OverlaySurface::new` over an overlay view's `CAMetalLayer*` and the write
//! of released overlay layers into Swift's buffer, with their hosted-surface
//! twins (ungated) and the hosted touch's consumed-scroll writes — each with a
//! safety comment, plus what the [`ios_app!`] macro emits on its generated
//! exports: the `#[unsafe(no_mangle)]` attributes (edition 2024 spells `no_mangle`
//! as an unsafe attribute), `unsafe extern "C" fn` on every export that dereferences
//! a caller-supplied pointer, and each of those exports' one forwarding `unsafe`
//! block. The `app` module —
//! the frame/lifecycle runtime — contains no `unsafe`; the only `unsafe fn`
//! declaration outside `ffi_glue` is `IosA11yAdapter::new`, and its sole call
//! site is `ffi_glue::init_accessibility`. Apart from the macro's forwarding blocks,
//! the one `unsafe` block outside `ffi_glue` is the one in that function.

// The iOS-specific pure helpers (the null-handle sentinel and the paused/ready
// frame gate), consumed by the (iOS-only) FFI layer and by host unit tests. In a
// non-test host build nothing calls them, so silence dead-code there while
// keeping the warning active for the iOS target where they must stay used.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod ffi_support;

#[cfg(target_os = "ios")]
mod accessibility;
#[cfg(target_os = "ios")]
mod app;
#[cfg(target_os = "ios")]
pub mod ffi_glue;

// Re-exports the macro-generated `extern "C" fn`s reach for, so a generated app
// only needs to depend on `frust` (which re-exports `ios_app!`), never on
// `frust-shell-common`/`frust-shell-ios` directly. The platform-agnostic
// erasure lives in `frust-shell-common`; it is surfaced through `$crate` here
// so the macro's `$crate::new_boxed_app`/`$crate::AppTree` paths resolve.
// iOS-only: the macro's generated bodies are themselves `#[cfg(target_os =
// "ios")]`, so nothing references these off-iOS.
#[cfg(target_os = "ios")]
#[doc(hidden)]
pub use frust_shell_common::{AppTree, new_boxed_app, new_boxed_app_with};

/// Bind a generated app's `State`/`build` to the fixed iOS C-ABI exports
/// (Makepad `app_main!` precedent).
///
/// Stamps out the `frust_*` symbols the generated Swift app declares
/// (the lifecycle/input exports, the four text-input exports —
/// `frust_ime_apply`, `frust_ime_action`, `frust_ime_state_json`, `frust_string_free` —
/// the four clipboard/system-edit-menu exports — `frust_edit_command`,
/// `frust_take_clipboard_write`, `frust_take_paste_request` and
/// `frust_selection_toolbar_json`, the route that keeps every paste exempt
/// from iOS's paste-permission alert by going through the platform's own
/// menu (see `ffi_glue::edit_command`) —
/// `frust_set_appearance` (the dark-mode export),
/// `frust_set_reduce_motion` (the reduced-motion accessibility export — the
/// same transport over a different sensor: `UIAccessibility`, not
/// `UITraitCollection`),
/// `frust_set_text_scale` (the Dynamic Type content-size export, a third
/// sensor on the same transport),
/// `frust_on_deep_link` (cold-start/running deep-link delivery),
/// `frust_did_finish_launching` (runs the plugins' launch hooks, before any
/// `frust_init`; it takes no handle),
/// `frust_on_remote_notification_token`, `frust_on_remote_notification_registration_failed`
/// and `frust_on_remote_notification` (the app-delegate callbacks forwarded to
/// `frust_plugin::apple` subscribers; they take no handle),
/// `frust_offer_fetch_completion` and `frust_withdraw_fetch_completion` (around
/// the remote notification, so a subscriber can take its fetch completion),
/// `frust_init_accessibility` (the accesskit adapter
/// attach — the one export whose UIView pointer the CAMetalLayer-only
/// `frust_init` cannot supply), `frust_set_insets` (the
/// SafeArea inset delivery), `frust_system_ui_state`
/// (the system-UI override peek — see
/// `ffi_glue::system_ui_state`), `frust_app_is_dark` (the app's resolved
/// theme brightness read-back — see `ffi_glue::app_is_dark`),
/// `frust_status_bar_icons_are_light` (the status bar's icon colour — see
/// `ffi_glue::status_bar_icons_are_light`), plus `frust_set_surface_mode` and
/// `frust_platform_view_commands_json` (the
/// translucent-surface opt-in latch and command-backlog peek getter — see
/// `ffi_glue::set_surface_mode`/`ffi_glue::platform_view_commands_json`),
/// plus `frust_set_present_sync` and `frust_present_frame` (the
/// present-sync latch and its per-tick UI-thread present — see
/// `ffi_glue::set_present_sync`/`ffi_glue::present_frame`)),
/// each delegating to the non-generic runtime in
/// [`ffi_glue`]. The macro stamps out `frust_key`, the hardware-keyboard
/// export, the same way (see `ffi_glue::key`). `frust_init` constructs the
/// app's erased view tree and returns an opaque handle; the rest operate on
/// that handle. `frust_init` also initializes the process-wide
/// [`frust_reactive::ReactiveRuntime`] (idempotent, framework-side inside
/// [`ffi_glue::init`] rather than emitted here, so both arms below get it with
/// no macro duplication) before the state/view tree is constructed.
///
/// Unlike [`android_app!`](frust_shell_android::android_app), this macro is
/// **call-site transparent**: it is invoked unconditionally in the generated
/// `src/lib.rs`, because every symbol it emits is itself
/// `#[cfg(target_os = "ios")]`, so off-iOS the invocation expands to nothing:
///
/// ```ignore
/// frust::ios_app!(AppState, move |s| frust::AnyView::new(root.build(s)));
/// ```
///
/// Two forms:
/// - `ios_app!($state_ty, $build)` — `$state_ty` must implement [`Default`];
///   the initial state is `$state_ty::default()`.
/// - `ios_app!($state_ty, $state_init, $build)` — `$state_init` is a
///   `FnOnce() -> $state_ty` factory, for a state type that doesn't implement
///   `Default` (e.g. one a future `Component::init` builds). The 2-arg form
///   delegates to this one with `<$state_ty as Default>::default` as the
///   factory.
///
/// Either form may be prefixed with `@pre_init $pre;`, where `$pre` is a
/// `()`-typed expression the generated `frust_init` evaluates first, inside
/// `ffi_glue::init`'s panic guard and before it spawns the render thread that
/// creates the GPU device — the earliest point app code runs. A panic in it is
/// logged and `frust_init` returns null, like a failed init. `frust::app!`'s `gpu_features = { .. }`
/// key uses it to request optional device features.
///
/// `$build` is the root component's build closure, a `FnMut(&mut State) -> impl View<State>` that returns any `View<State>`; since a `Component::build` result's opaque type captures the borrows, it must be erased with `AnyView::new` before passing it to the macro (`move |s| frust::AnyView::new(root.build(s))`).
#[macro_export]
macro_rules! ios_app {
    // `$(@pre_init $pre:expr;)?` is empty for every invocation that does not
    // name it, so those expand exactly as before the hook existed.
    ($(@pre_init $pre:expr;)? $state_ty:ty, $build:expr $(,)?) => {
        $crate::ios_app!(
            $(@pre_init $pre;)?
            $state_ty,
            <$state_ty as ::core::default::Default>::default,
            $build
        );
    };
    ($(@pre_init $pre:expr;)? $state_ty:ty, $state_init:expr, $build:expr $(,)?) => {
        /// `frust_init`: create the native handle for the app's CAMetalLayer.
        ///
        /// # Safety
        ///
        /// `metal_layer` must be a live `CAMetalLayer*` (null is rejected and `frust_init`
        /// returns null) that stays valid, owned and unreleased by the caller until
        /// `frust_destroy` has returned: the handle retains it and the render thread builds the
        /// surface from it. Call on the main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_init(
            metal_layer: *mut ::core::ffi::c_void,
            width: u32,
            height: u32,
            scale: f32,
        ) -> *mut ::core::ffi::c_void {
            // Built outside the `unsafe` block: these expand the app's own expressions,
            // which must be unsafe-checked exactly as on the other platforms.
            let pre_init = || { $(let () = $pre;)? };
            let make_app = || $crate::new_boxed_app_with::<$state_ty, _, _, _>($state_init, $build);
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::init(metal_layer, width, height, scale, pre_init, make_app) }
        }

        /// `frust_init_accessibility`: attach the accesskit adapter to the
        /// app's `FrustView`.
        ///
        /// Separate from `frust_init` because the accesskit `SubclassingAdapter`
        /// needs the **UIView** pointer, whereas `frust_init` only receives the
        /// `CAMetalLayer` (the GPU surface). Swift calls this once, on the first
        /// layout, right after `frust_init` succeeds and before the view is
        /// shown — passing `view` as the raw `FrustView` pointer. A null handle
        /// or null view is a benign no-op.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        /// `view` must be the app's live, unreleased `FrustView` (`UIView`) pointer, passed
        /// on the main thread; a null `view` is ignored.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_init_accessibility(
            handle: *mut ::core::ffi::c_void,
            view: *mut ::core::ffi::c_void,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::init_accessibility(handle, view)
            }
        }

        /// `frust_resize`: resize the live surface (rotation / bounds change).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_resize(
            handle: *mut ::core::ffi::c_void,
            width: u32,
            height: u32,
            scale: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::resize(handle, width, height, scale)
            }
        }

        /// `frust_render_frame`: run one CADisplayLink-driven frame.
        ///
        /// `timestamp_ns` is the `CADisplayLink` tick's `timestamp`
        /// (`CFTimeInterval` seconds) converted to nanoseconds by the Swift
        /// caller — the shell-owned monotonic frame clock.
        ///
        /// Returns `u8`: `0` = a fatal render-thread failure
        /// (first-surface install could not succeed), on which Swift's
        /// `renderFrame` latches `initFailed` and invalidates its `CADisplayLink`;
        /// `1` = keep driving frames. The bridging header's `void` return becomes
        /// `uint8_t` in lockstep.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_render_frame(
            handle: *mut ::core::ffi::c_void,
            timestamp_ns: u64,
        ) -> u8 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::render_frame(handle, timestamp_ns)
            }
        }

        /// `frust_dispatch_touch`: deliver one touch contact.
        ///
        /// `phase` is the fixed code (`0`=began, `1`=moved, `2`=ended,
        /// `3`=cancelled — an ABI shared with the Swift `FrustView`);
        /// `pointer_id` is the per-sequence contact slot (first contact of a
        /// sequence is 0; later contacts 1..; see FrustView.swift's slot map and
        /// the 'Multi-contact contract' rustdoc in crates/frust-core/src/event/input.rs);
        /// `x`/`y` are logical points (passed through, no scale division).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_dispatch_touch(
            handle: *mut ::core::ffi::c_void,
            phase: u32,
            pointer_id: u32,
            x: f32,
            y: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::dispatch_touch(handle, phase, pointer_id, x, y)
            }
        }

        /// `frust_dispatch_contact`: deliver one contact with its tool.
        ///
        /// `phase`, `pointer_id`, `x` and `y` are `frust_dispatch_touch`'s.
        /// `tool` is `0`=finger, `1`=pen (`2` is reserved for an eraser; DO NOT
        /// renumber, the codes are shared with `FrustContactCode` in
        /// FrustView.swift). `pressure` is `0..1`, negative for not reported;
        /// `tilt` and `orientation` are radians as in `PenTilt`, NaN for not
        /// reported.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_dispatch_contact(
            handle: *mut ::core::ffi::c_void,
            phase: u32,
            pointer_id: u32,
            x: f32,
            y: f32,
            tool: u32,
            pressure: f32,
            tilt: f32,
            orientation: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::dispatch_contact(
                    handle, phase, pointer_id, x, y, tool, pressure, tilt, orientation,
                )
            }
        }

        /// `frust_mouse_hover`: the mouse or trackpad pointer moved to logical
        /// `(x, y)`, with or without a button held; delivered as a mouse-identity
        /// pointer move, never a touch contact (see `ffi_glue::mouse_hover`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_mouse_hover(
            handle: *mut ::core::ffi::c_void,
            x: f32,
            y: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::mouse_hover(handle, x, y) }
        }

        /// `frust_mouse_button`: a mouse button went down, up or was cancelled
        /// at logical `(x, y)`. `phase` is `0` down, `1` up, `2` cancel;
        /// `button` is `0` primary, `1` secondary, `2` middle (see
        /// `ffi_glue::mouse_button`).
        ///
        /// # Safety
        ///
        /// As `frust_mouse_hover`.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_mouse_button(
            handle: *mut ::core::ffi::c_void,
            phase: u32,
            button: u32,
            x: f32,
            y: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::mouse_button(handle, phase, button, x, y) }
        }

        /// `frust_mouse_scroll`: a wheel or trackpad scroll at logical `(x, y)`;
        /// a positive `dy` moves the content up (see `ffi_glue::mouse_scroll`).
        ///
        /// # Safety
        ///
        /// As `frust_mouse_hover`.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_mouse_scroll(
            handle: *mut ::core::ffi::c_void,
            x: f32,
            y: f32,
            dx: f32,
            dy: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::mouse_scroll(handle, x, y, dx, dy) }
        }

        /// `frust_mouse_left`: the pointer left the view; ends any standing hover
        /// (see `ffi_glue::mouse_left`).
        ///
        /// # Safety
        ///
        /// As `frust_mouse_hover`.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_mouse_left(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::mouse_left(handle) }
        }

        /// `frust_ime_apply`: push a whole editing state from the Swift
        /// `UITextInput` mirror into the focused widget (the state-sync path).
        ///
        /// `text` is UTF-8; `sel_*`/`comp_*` are UTF-16 code-unit indices (`-1` =
        /// none) — the ABI shared with the Swift `FrustTextInput` mirror.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        /// `text` must be null or a NUL-terminated C string valid for the duration of the call; invalid UTF-8 is replaced lossily.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_ime_apply(
            handle: *mut ::core::ffi::c_void,
            text: *const ::core::ffi::c_char,
            sel_base: i32,
            sel_ext: i32,
            comp_base: i32,
            comp_ext: i32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::ime_apply(handle, text, sel_base, sel_ext, comp_base, comp_ext)
            }
        }

        /// `frust_ime_action`: a keyboard action (the Return/Done key) from the
        /// Swift `UITextInput` bridge, delivered as `Enter` to the focused widget.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_ime_action(handle: *mut ::core::ffi::c_void, action: i32) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::ime_action(handle, action) }
        }

        /// `frust_ime_state_json`: the focused field's IME surface as a
        /// heap-allocated JSON C string the caller must release with
        /// `frust_string_free`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_ime_state_json(
            handle: *mut ::core::ffi::c_void,
        ) -> *mut ::core::ffi::c_char {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::ime_state_json(handle)
            }
        }

        /// `frust_shortcut_generation`: the generation of the registered-shortcut
        /// set published after the last paint; moves only when the set changed
        /// (see `ffi_glue::shortcut_generation`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_shortcut_generation(
            handle: *mut ::core::ffi::c_void,
        ) -> u64 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::shortcut_generation(handle) }
        }

        /// `frust_shortcut_snapshot`: the registered-shortcut set as a
        /// heap-allocated C string the caller must release with
        /// `frust_string_free`; null with no live handle (see
        /// `ffi_glue::shortcut_snapshot`).
        ///
        /// # Safety
        ///
        /// As `frust_shortcut_generation`.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_shortcut_snapshot(
            handle: *mut ::core::ffi::c_void,
        ) -> *mut ::core::ffi::c_char {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::shortcut_snapshot(handle) }
        }

        /// `frust_string_free`: release a C string returned by
        /// `frust_ime_state_json`, `frust_take_clipboard_write`,
        /// `frust_selection_toolbar_json`, `frust_shortcut_snapshot` or
        /// `frust_platform_view_commands_json`.
        ///
        /// # Safety
        ///
        /// `s` must be null (a no-op) or a pointer returned by one of the string-returning
        /// exports (`frust_ime_state_json`, `frust_take_clipboard_write`,
        /// `frust_selection_toolbar_json`, `frust_shortcut_snapshot`,
        /// `frust_platform_view_commands_json`) that has not
        /// been freed already, and it must not be used after this call.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_string_free(s: *mut ::core::ffi::c_char) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::string_free(s)
            }
        }

        /// `frust_edit_command`: deliver one clipboard/selection verb from the
        /// system edit menu or a hardware-keyboard chord.
        ///
        /// `cmd` is a fixed numeric ABI shared with the Swift `FrustView` edit
        /// actions — `0`=copy, `1`=cut, `2`=paste, `3`=select-all, **do not
        /// renumber**; an unrecognized code is dropped rather than guessed at.
        /// `text` is the pasted UTF-8 payload, read for `2` only (null
        /// otherwise) — see `ffi_glue::edit_command`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        /// `text` must be null or a NUL-terminated C string valid for the duration of the call; invalid UTF-8 is replaced lossily.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_edit_command(
            handle: *mut ::core::ffi::c_void,
            cmd: u8,
            text: *const ::core::ffi::c_char,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::edit_command(handle, cmd, text)
            }
        }

        /// `frust_key`: one hardware-keyboard callback from the Swift
        /// `FrustViewController`.
        ///
        /// `phase` is the shared key-action ABI — `0`=began, `1`=ended,
        /// `2`=modifiers only, `3`=cancel every held key, `4`=began from a
        /// key-command action (no text echo); `usage` the HID usage
        /// (`UIKey.keyCode`); `modifier_flags` the raw `UIKeyModifierFlags`.
        /// Returns `0` not delivered, `1` delivered, `2` handled — see
        /// `ffi_glue::key`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        /// `characters` and `characters_ignoring_modifiers` must each be null or a
        /// NUL-terminated C string valid for the duration of the call; invalid UTF-8 is
        /// replaced lossily.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_key(
            handle: *mut ::core::ffi::c_void,
            phase: u8,
            usage: u32,
            modifier_flags: u32,
            characters: *const ::core::ffi::c_char,
            characters_ignoring_modifiers: *const ::core::ffi::c_char,
        ) -> u8 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::key(
                    handle,
                    phase,
                    usage,
                    modifier_flags,
                    characters,
                    characters_ignoring_modifiers,
                )
            }
        }

        /// `frust_soft_backspace`: the soft keyboard's Backspace had nothing to
        /// delete; deliver a Backspace press and release to the focused widget.
        /// Returns `0` not delivered, `1` delivered, `2` handled — see
        /// `ffi_glue::soft_backspace`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_soft_backspace(handle: *mut ::core::ffi::c_void) -> u8 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::soft_backspace(handle) }
        }

        /// `frust_take_clipboard_write`: take (and clear) the text a widget
        /// asked to put on the host pasteboard — a heap-allocated C string the
        /// caller must release with `frust_string_free`, or null when nothing
        /// was copied. Destructive: draining and dropping the result loses the
        /// write (see `ffi_glue::take_clipboard_write`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_take_clipboard_write(
            handle: *mut ::core::ffi::c_void,
        ) -> *mut ::core::ffi::c_char {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::take_clipboard_write(handle)
            }
        }

        /// `frust_take_paste_request`: take (and clear) whether a widget asked
        /// the shell to read the host pasteboard back to it. `1` = asked,
        /// `0` = not (a plain `u8`, mirroring `frust_set_appearance`'s `dark`).
        /// Effectively unused on iOS, and deliberately so — see
        /// `ffi_glue::take_paste_request` for why this is the one paste route
        /// the platform does *not* exempt from its permission alert.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_take_paste_request(handle: *mut ::core::ffi::c_void) -> u8 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::take_paste_request(handle)
            }
        }

        /// `frust_selection_toolbar_json`: where the system edit menu should be
        /// anchored and which verbs it may offer, as a heap-allocated JSON C
        /// string the caller must release with `frust_string_free` — or null
        /// when no field has a selection worth a menu. The anchor is in logical
        /// points, the same space as the IME JSON's caret rect (see
        /// `ffi_glue::selection_toolbar_json`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_selection_toolbar_json(
            handle: *mut ::core::ffi::c_void,
        ) -> *mut ::core::ffi::c_char {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::selection_toolbar_json(handle)
            }
        }

        /// `frust_pause`: app resigned active (`willResignActive`) — push the
        /// `Inactive` lifecycle state, then stop submitting frames.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_pause(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::pause(handle)
            }
        }

        /// `frust_resume`: app became active (`didBecomeActive`) — resume
        /// submitting frames, then push the `Resumed` lifecycle state.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_resume(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::resume(handle)
            }
        }

        /// `frust_did_enter_background`: `didEnterBackground` — push the `Paused`
        /// lifecycle state (`Hidden` is synthesized first). Frame submission was
        /// already stopped by `frust_pause`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_did_enter_background(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::did_enter_background(handle)
            }
        }

        /// `frust_memory_warning`: `didReceiveMemoryWarningNotification` — trim
        /// the renderer's caches to the plain mobile tier's ceilings, one-way.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_memory_warning(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::memory_warning(handle)
            }
        }

        /// `frust_will_enter_foreground`: `willEnterForeground` — push the
        /// `Inactive` lifecycle state (`Hidden` is synthesized, so `on_restart`
        /// then `on_show` fire). `didBecomeActive` follows with `frust_resume`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_will_enter_foreground(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::will_enter_foreground(handle)
            }
        }

        /// `frust_sync_lifecycle`: seed the lifecycle state right after
        /// `frust_init` from `UIApplication.applicationState` — `0` = active
        /// (`Resumed`), `1` = inactive (`Inactive`), `2` = background (`Paused`).
        /// Covers launches and presentations whose lifecycle callbacks fired
        /// before the handle existed. Other values are ignored.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_sync_lifecycle(handle: *mut ::core::ffi::c_void, state: i32) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::sync_lifecycle(handle, state)
            }
        }

        /// `frust_destroy`: release the native handle (and its surface).
        ///
        /// # Safety
        ///
        /// `handle` must be null (a no-op) or a pointer returned by `frust_init` that has not
        /// yet been passed to this function. Call it exactly once per handle, on the main
        /// thread, with no other export active for that `handle`, on the stack or
        /// concurrently; the handle must not be used afterwards.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_destroy(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::destroy(handle)
            }
        }

        /// `frust_set_appearance`: flip the app's theme brightness (a
        /// dark-mode change) between light and dark. `dark` is `0`/`1`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_set_appearance(handle: *mut ::core::ffi::c_void, dark: u8) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::set_appearance(handle, dark)
            }
        }

        /// `frust_set_reduce_motion`: apply the platform's reduced-motion
        /// accessibility preference (`UIAccessibility.isReduceMotionEnabled`)
        /// to the active theme's motion tokens. `reduce` is `0`/`1`,
        /// mirroring `frust_set_appearance`'s `dark: u8`.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_set_reduce_motion(handle: *mut ::core::ffi::c_void, reduce: u8) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::set_reduce_motion(handle, reduce)
            }
        }

        /// `frust_set_text_scale`: apply the platform's Dynamic Type content
        /// size as a text scale factor (1.0 = default body size) to the
        /// active theme's type scale.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_set_text_scale(handle: *mut ::core::ffi::c_void, scale: f32) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::set_text_scale(handle, scale)
            }
        }

        /// `frust_set_insets`: deliver the platform window insets
        /// (SafeArea). The eight `f32`s are `view_padding` (`vp_*`: from
        /// `safeAreaInsets`) then `view_insets` (`vi_*`: the keyboard frame),
        /// each l/t/r/b, in **logical points** (no scale division — the same
        /// asymmetry `frust_dispatch_touch` uses). Swift calls this from
        /// `safeAreaInsetsDidChange` and the keyboard-frame notifications.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "C" fn frust_set_insets(
            handle: *mut ::core::ffi::c_void,
            vp_l: f32,
            vp_t: f32,
            vp_r: f32,
            vp_b: f32,
            vi_l: f32,
            vi_t: f32,
            vi_r: f32,
            vi_b: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::set_insets(handle, vp_l, vp_t, vp_r, vp_b, vi_l, vi_t, vi_r, vi_b)
            }
        }

        /// `frust_set_corner_insets`: deliver the iPadOS 26+ window
        /// control's footprint as `WindowInsets.corner_insets`. The eight
        /// `f32`s are its protrusion beyond the safe area per **physical**
        /// corner — top-left, top-right, bottom-left, bottom-right — each
        /// width then height, in **logical points** (no scale division, like
        /// `frust_set_insets`). Swift calls this from `pushInsets` and
        /// `viewDidLayoutSubviews` on iOS 26+ only; the corners are never
        /// consumed on the Rust side.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "C" fn frust_set_corner_insets(
            handle: *mut ::core::ffi::c_void,
            tl_w: f32,
            tl_h: f32,
            tr_w: f32,
            tr_h: f32,
            bl_w: f32,
            bl_h: f32,
            br_w: f32,
            br_h: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::set_corner_insets(
                    handle, tl_w, tl_h, tr_w, tr_h, bl_w, bl_h, br_w, br_h,
                )
            }
        }

        /// `frust_set_display_features`: deliver the display's reserved
        /// regions (fold, cutouts). `values` points to `count * 10` floats,
        /// per feature `x, y, width, height, margin_left, margin_top,
        /// margin_right, margin_bottom, kind (0 fold, 1 cutout), active`, in
        /// **logical points**. `count == 0` clears the collection (`values` may
        /// be null); null `values` with `count > 0` is ignored.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`.
        /// `values` must be null (only with `count == 0`) or valid for reads of
        /// `count * 10` properly aligned, initialised `f32`s for the duration of
        /// the call, and must not be written during it; at most 64 entries are
        /// examined (entries past the 64th are ignored). The call must be made on the
        /// main thread, with no other export active for the same `handle`, on the
        /// stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_set_display_features(
            handle: *mut ::core::ffi::c_void,
            count: u32,
            values: *const f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::set_display_features(handle, count, values) }
        }

        /// `frust_set_vertical_bar_edge`: deliver the side on which the
        /// platform places its vertical bars (`0` none, `1` left, `2` right;
        /// anything else is none).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_set_vertical_bar_edge(
            handle: *mut ::core::ffi::c_void,
            edge: u8,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::set_vertical_bar_edge(handle, edge) }
        }

        /// `frust_on_deep_link`: deliver a platform deep link (cold-start
        /// or running) into the process-wide deep-link source.
        /// `url` is the URL's `absoluteString` as a UTF-8 C string.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        /// `url` must be null or a NUL-terminated C string valid for the duration of the call; invalid UTF-8 is replaced lossily.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_on_deep_link(
            handle: *mut ::core::ffi::c_void,
            url: *const ::core::ffi::c_char,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::on_deep_link(handle, url)
            }
        }

        /// `frust_did_finish_launching`: run the launch hooks linked into the app
        /// (see `ffi_glue::did_finish_launching`). Takes no handle.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub extern "C" fn frust_did_finish_launching(remote_notification: u8) {
            $crate::ffi_glue::did_finish_launching(remote_notification != 0)
        }

        /// `frust_on_remote_notification_token`: forward the APNs device token to
        /// the plugins subscribed to app-delegate events (see
        /// `ffi_glue::on_remote_notification_token`). Takes no handle.
        ///
        /// # Safety
        ///
        /// `token` must be null (ignored) or valid for reads of `len` bytes for the
        /// duration of the call. Call on the main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_on_remote_notification_token(token: *const u8, len: u32) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::on_remote_notification_token(token, len) }
        }

        /// `frust_on_remote_notification_registration_failed`: forward a failed
        /// remote-notification registration (see
        /// `ffi_glue::on_remote_notification_registration_failed`). Takes no handle.
        ///
        /// # Safety
        ///
        /// `error` must be null or a NUL-terminated C string valid for the duration of the
        /// call; invalid UTF-8 is replaced lossily. Call on the main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_on_remote_notification_registration_failed(
            error: *const ::core::ffi::c_char,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::on_remote_notification_registration_failed(error) }
        }

        /// `frust_offer_fetch_completion`: offer the fetch completion handler of
        /// the next remote notification to its subscribers (see
        /// `ffi_glue::offer_fetch`). Takes no handle.
        ///
        /// # Safety
        ///
        /// `completion` must be callable from any thread with `context`, which must
        /// stay valid until it is called or `frust_withdraw_fetch_completion`
        /// returns `0`. Call on the main thread, before
        /// `frust_on_remote_notification`.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_offer_fetch_completion(
            completion: ::core::option::Option<extern "C" fn(*mut ::core::ffi::c_void, u8)>,
            context: *mut ::core::ffi::c_void,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::offer_fetch(completion, context) }
        }

        /// `frust_withdraw_fetch_completion`: end the offer; `1` when a
        /// subscriber took it (see `ffi_glue::withdraw_fetch_offer`). Takes no
        /// handle.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub extern "C" fn frust_withdraw_fetch_completion() -> u8 {
            $crate::ffi_glue::withdraw_fetch_offer()
        }

        /// `frust_on_remote_notification`: forward a received remote notification
        /// (see `ffi_glue::on_remote_notification`). Takes no handle.
        ///
        /// # Safety
        ///
        /// `payload_json` must be null (ignored) or a NUL-terminated C string valid for the
        /// duration of the call; invalid UTF-8 is replaced lossily. Call on the main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_on_remote_notification(
            payload_json: *const ::core::ffi::c_char,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::on_remote_notification(payload_json) }
        }

        /// `frust_system_ui_state`: peek the process-wide system-UI override
        /// slot for `FrustViewController`'s per-frame poll — see
        /// `ffi_glue::system_ui_state`'s doc comment for the returned `u64`'s
        /// packing scheme and the iOS status-bar/home-indicator mapping table.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub extern "C" fn frust_system_ui_state(handle: *mut ::core::ffi::c_void) -> u64 {
            $crate::ffi_glue::system_ui_state(handle)
        }

        /// `frust_app_is_dark`: the app's resolved theme brightness, `1` dark
        /// / `0` light (null or dead handle: `0`) — see
        /// `ffi_glue::app_is_dark`.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_app_is_dark(handle: *mut ::core::ffi::c_void) -> u8 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::app_is_dark(handle) }
        }

        /// `frust_status_bar_icons_are_light`: the status bar's icon colour,
        /// `1` light / `0` dark (null or dead handle: `0`) — see
        /// `ffi_glue::status_bar_icons_are_light`.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_status_bar_icons_are_light(
            handle: *mut ::core::ffi::c_void,
        ) -> u8 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe { $crate::ffi_glue::status_bar_icons_are_light(handle) }
        }

        /// `frust_set_surface_mode`: latch the process-wide translucent-surface
        /// opt-in — callable BEFORE `frust_init`.
        /// `translucent` is `0`/`1` (no `<stdbool.h>` precedent in this crate's
        /// ABI, mirroring `frust_set_appearance`'s `dark: u8`). Takes no handle:
        /// the slot is process-global.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub extern "C" fn frust_set_surface_mode(translucent: u8) {
            $crate::ffi_glue::set_surface_mode(translucent)
        }

        /// `frust_platform_view_commands_json`: the platform-view command
        /// backlog as a heap-allocated JSON C string
        /// the caller must release with `frust_string_free`. `ack_generation`
        /// is the generation the caller last finished applying (`0` on the
        /// first call); returns null on the no-change fast path
        /// (`generation == ack_generation`) or with no live handle.
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_platform_view_commands_json(
            handle: *mut ::core::ffi::c_void,
            ack_generation: u64,
        ) -> *mut ::core::ffi::c_char {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::platform_view_commands_json(handle, ack_generation)
            }
        }

        /// `frust_set_present_sync`: latch the process-wide present-sync
        /// opt-in — callable BEFORE `frust_init`, like
        /// `frust_set_surface_mode`, and paired in the same host branch with
        /// `CAMetalLayer.presentsWithTransaction = true`. `enabled` is `0`/`1`.
        /// Armed, the render thread hands each submitted frame to the UI
        /// thread, which presents it via `frust_present_frame` inside the
        /// `CATransaction` that commits platform-view geometry — so frust's
        /// surface and its native siblings land in one visual frame with the
        /// render-thread split still on (see `ffi_glue::set_present_sync`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub extern "C" fn frust_set_present_sync(enabled: u8) {
            $crate::ffi_glue::set_present_sync(enabled)
        }

        /// `frust_present_frame`: present the frame the render thread parked
        /// for the UI thread — the main surface's present, then every
        /// overlay's. Called once per `CADisplayLink` tick inside the
        /// transaction, right before `FrustViewHost.poll`. A no-op when
        /// present-sync is unarmed, on the inline render path, or on a
        /// gate-skipped tick (see `ffi_glue::present_frame`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_present_frame(handle: *mut ::core::ffi::c_void) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::present_frame(handle)
            }
        }

        /// `frust_overlay_mode`: `1` when `FrustViewHost` builds overlay views
        /// for the differ's `overlay` ops (`FRUST_OVERLAYS` on, render-thread
        /// split), else `0` (see `ffi_glue::overlay_mode`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle and ignored) or a pointer
        /// returned by `frust_init` that has not been passed to `frust_destroy`. The call must be
        /// made on the main thread, with no other export active for the same `handle`,
        /// on the stack or concurrently (it is reborrowed as a `&mut IosAppHandle`).
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_overlay_mode(handle: *mut ::core::ffi::c_void) -> u32 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::overlay_mode(handle)
            }
        }

        /// `frust_overlay_attach`: overlay `overlay_id`'s view hands over its
        /// `CAMetalLayer*` at `width` x `height` physical px — a new layer, or
        /// the same one resized. Swift keeps the layer alive until
        /// `frust_overlay_take_released` hands it back (or `frust_destroy`
        /// returns; see `ffi_glue::overlay_attach`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (the call is ignored) or satisfy the handle contract of
        /// the other exports: a pointer returned by `frust_init` not yet passed to `frust_destroy`,
        /// main thread, no other export active for it. `layer` must be null (ignored) or a
        /// live `CAMetalLayer*` that the caller keeps alive until it is handed back through
        /// `frust_overlay_take_released` or `frust_destroy` has returned.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_overlay_attach(
            handle: *mut ::core::ffi::c_void,
            overlay_id: u64,
            layer: *mut ::core::ffi::c_void,
            width: u32,
            height: u32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::overlay_attach(handle, overlay_id, layer, width, height)
            }
        }

        /// `frust_overlay_detach`: overlay `overlay_id`'s view is going away.
        /// Returns at once; the layer is handed back through
        /// `frust_overlay_take_released` once the surface on it is dropped
        /// (see `ffi_glue::overlay_detach`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (only the parked-present drop is skipped) or a pointer
        /// returned by `frust_init` not yet passed to `frust_destroy`. The call must be made on the
        /// main thread, with no other export active for the same `handle`, on the stack or
        /// concurrently.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_overlay_detach(handle: *mut ::core::ffi::c_void, overlay_id: u64) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::overlay_detach(handle, overlay_id)
            }
        }

        /// `frust_overlay_take_released`: write up to `capacity` overlay
        /// layers whose surface is gone into `layers`, oldest first, and
        /// answer how many — each now Swift's to release with its view (see
        /// `ffi_glue::overlay_take_released`).
        ///
        /// # Safety
        ///
        /// `layers` must be null (answered with `0`) or point to a buffer, writable for the
        /// duration of the call, with room for `capacity` pointers (at most 64 are written).
        /// `handle` is only tested for null (answered with `0`), not dereferenced; pass a
        /// pointer returned by `frust_init` not yet passed to `frust_destroy`, or null. Call on the
        /// main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_overlay_take_released(
            handle: *mut ::core::ffi::c_void,
            layers: *mut *mut ::core::ffi::c_void,
            capacity: u32,
        ) -> u32 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::overlay_take_released(handle, layers, capacity)
            }
        }

        /// `frust_hosted_surface_changed`: hosted surface `surface_id`'s view
        /// hands over its `CAMetalLayer*` at `width` x `height` physical px and
        /// `scale`, with `keyboard_overlap` logical points of it under the
        /// keyboard. Never reborrows the handle (see
        /// `ffi_glue::hosted_surface_changed`).
        ///
        /// # Safety
        ///
        /// `handle` is only tested for null, never dereferenced. `layer` must be null
        /// (a withdraw) or a live `CAMetalLayer*` the caller keeps alive until it is
        /// handed back through `frust_hosted_take_released` or `frust_destroy` has
        /// returned. Call on the main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_hosted_surface_changed(
            handle: *mut ::core::ffi::c_void,
            surface_id: u64,
            layer: *mut ::core::ffi::c_void,
            width: u32,
            height: u32,
            scale: f32,
            keyboard_overlap: f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::hosted_surface_changed(
                    handle,
                    surface_id,
                    layer,
                    width,
                    height,
                    scale,
                    keyboard_overlap,
                )
            }
        }

        /// `frust_hosted_surface_destroyed`: hosted surface `surface_id`'s view
        /// left its window or was disposed: its report is withdrawn and its
        /// layer handed back once the surface on it is dropped. Answers `1`
        /// while Rust still holds the layer (it comes back through
        /// `frust_hosted_take_released`), `0` once it holds nothing of it (see
        /// `ffi_glue::hosted_surface_destroyed`).
        ///
        /// # Safety
        ///
        /// `handle` is only tested for null, never dereferenced. Call on the main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_hosted_surface_destroyed(
            handle: *mut ::core::ffi::c_void,
            surface_id: u64,
        ) -> u8 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::hosted_surface_destroyed(handle, surface_id)
            }
        }

        /// `frust_hosted_take_released`: write up to `capacity` hosted layers
        /// whose surface is gone into `layers`, oldest first, and answer how
        /// many (see `ffi_glue::hosted_take_released`).
        ///
        /// # Safety
        ///
        /// `layers` must be null (answered with `0`) or point to a buffer, writable for the
        /// duration of the call, with room for `capacity` pointers (at most 64 are written).
        /// `handle` is only tested for null. Call on the main thread.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_hosted_take_released(
            handle: *mut ::core::ffi::c_void,
            layers: *mut *mut ::core::ffi::c_void,
            capacity: u32,
        ) -> u32 {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::hosted_take_released(handle, layers, capacity)
            }
        }

        /// `frust_dispatch_hosted_touch`: one touch contact on hosted surface
        /// `surface_id`'s view, view-local logical points, delivered at once;
        /// the scroll its pass consumed is written to `consumed_x`/`consumed_y`
        /// (see `ffi_glue::dispatch_hosted_touch`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (treated as no live handle) or a pointer returned by
        /// `frust_init` that has not been passed to `frust_destroy`. The call must be made on
        /// the main thread, with no other export active for the same `handle`, on the stack or
        /// concurrently. `consumed_x`/`consumed_y` must each be null or valid for one `f32`
        /// write.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_dispatch_hosted_touch(
            handle: *mut ::core::ffi::c_void,
            surface_id: u64,
            phase: u32,
            x: f32,
            y: f32,
            consumed_x: *mut f32,
            consumed_y: *mut f32,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::dispatch_hosted_touch(
                    handle, surface_id, phase, x, y, consumed_x, consumed_y,
                )
            }
        }

        /// `frust_hosted_init_accessibility`: attach an accesskit adapter to
        /// hosted surface `surface_id`'s view (see
        /// `ffi_glue::hosted_init_accessibility`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (ignored) or a pointer returned by `frust_init` that has not
        /// been passed to `frust_destroy`, on the main thread, with no other export active for
        /// it. `view` must be null (ignored) or the live hosted view, before it is first shown.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_hosted_init_accessibility(
            handle: *mut ::core::ffi::c_void,
            surface_id: u64,
            view: *mut ::core::ffi::c_void,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::hosted_init_accessibility(handle, surface_id, view)
            }
        }

        /// `frust_hosted_drop_accessibility`: drop hosted surface
        /// `surface_id`'s accesskit adapter (see
        /// `ffi_glue::hosted_drop_accessibility`).
        ///
        /// # Safety
        ///
        /// `handle` must be null (ignored) or a pointer returned by `frust_init` that has not
        /// been passed to `frust_destroy`, on the main thread, with no other export active for
        /// it.
        #[cfg(target_os = "ios")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn frust_hosted_drop_accessibility(
            handle: *mut ::core::ffi::c_void,
            surface_id: u64,
        ) {
            // SAFETY: forwarded unchanged under this fn's documented contract.
            unsafe {
                $crate::ffi_glue::hosted_drop_accessibility(handle, surface_id)
            }
        }
    };
}

/// Compile-only smoke of [`ios_app!`]'s `@pre_init` prefix, through the 2-arg
/// arm (which forwards it to the 3-arg arm's `frust_init`), on the iOS target
/// (`cargo check --target aarch64-apple-ios-sim --tests`). Never linked, for
/// the same reason as `ffi_glue`'s own `macro_expansion` fixtures.
#[cfg(all(test, target_os = "ios"))]
mod macro_expansion_pre_init {
    #[derive(Default)]
    struct TestState {
        n: u32,
    }

    fn pre_init_hook() {}

    fn test_logic(state: &mut TestState) -> impl frust_core::view::View<TestState> + use<> {
        state.n += 1;
        frust_widgets::text(format!("{}", state.n))
    }

    crate::ios_app!(@pre_init pre_init_hook(); TestState, test_logic);
}
