# Sanctioned `unsafe` Zones

The register of platform-FFI boundaries where `unsafe` is allowed, with what each zone contains.

Owning crates: every crate with an `unsafe` zone (`frust-gpu`, `frust-shell-*`, `frust-plugin`, the
platform plugins, `frust-assets`, `frust-text`, `frust-hotpatch`, `frust-paths`)

Read when: adding or touching an `unsafe` block, an `unsafe impl Send`, or a `# Safety` note.

The zones inside the platform plugin crates under `plugins/` are in
[unsafe-zones-plugins.md](unsafe-zones-plugins.md). Every other zone is here.

## Language Idioms

- **`unsafe` is confined to a small set of sanctioned platform-FFI boundaries.** Every other crate
  (`frust-core`, `frust-scene`, `frust-widgets`, `frust-shell-common`, `frust-shell-linux`,
  `frust-shell-web`, `frust`) stays `unsafe`-free, bar `frust-shell-desktop`'s one macOS-only block
  (listed below) — where Masonry/xilem-style code would reach for `unsafe` downcasting, bound a
  trait on `Any` (e.g. `Widget: Any`) and downcast through `&mut dyn Any`; the web shell's frame
  waker is a capture-nothing closure over a `thread_local` `EventLoopProxy` slot. The sanctioned
  zones are boundaries a GPU/platform shell or loader cannot avoid, each isolated in one
  function/module with a `# Safety` doc comment:
  - `frust-gpu`'s `create_android_surface`/`create_metal_surface` (`lifecycle.rs`) — turn a raw
    `ANativeWindow*`/`CAMetalLayer*` into a `wgpu::Surface`; `frust-render` only forwards it.
  - `frust-gpu`'s `configure_committed` (`surface.rs`, Apple targets only) — an explicit
    `CATransaction` begin and commit around surface configure and reconfigure (two `msg_send!`
    calls, each `SAFETY`-noted). Configuring on a thread with no run loop otherwise leaves the
    `CAMetalLayer` enrolled in an implicit transaction that is never committed, so the layer is
    never released.
  - `frust-shell-android`'s `jni_glue` and `frust-shell-ios`'s `ffi_glue` modules (iOS's exception:
    `IosA11yAdapter::new`'s block; the `ios_app!` wrappers forward into `ffi_glue` from one `unsafe`
    block each) — the FFI boundary (`extern "system"`/`extern "C"` exports,
    `Box::into_raw`/`from_raw`, the surface hand-off, `nativeInitPlatform`'s `JavaVM` stash), the
    `android_app!`/`ios_app!` exports, and the render-thread split's `unsafe impl Send` for
    `SendableWindowPtr`/`SendableMetalLayer` plus the bare `libc` priority/QoS call
    (`FRUST_NO_THREAD_TUNING` arm) and the `sysctlbyname("hw.memsize")`/`task_info(TASK_VM_INFO)`
    reads. iOS's zone also holds the handle-less app-delegate exports: the three
    `frust_on_remote_notification*` forwarders read the caller's token bytes and C strings for the
    call only (`frust_did_finish_launching` takes a flag, and its wrapper is safe). The fetch
    completion pair is there too: `frust_offer_fetch_completion` (`unsafe extern "C"`, forwards to
    `ffi_glue::offer_fetch`) keeps the caller's context pointer in `FetchContext` (`unsafe impl
    Send`; Rust never dereferences it) and hands it back to the C callback at most once, from any
    thread; `frust_withdraw_fetch_completion` takes nothing and its wrapper is safe. Android's zone
    also holds `prepare_overlays`'s one `OverlaySurface::new` call; iOS's
    holds `take_frame_overlays`'s plus the `ios_app!`-emitted `frust_overlay_*` exports
    (`frust_overlay_take_released` writes `count <= capacity` layer pointers), and the hosted set:
    `take_frame_hosted`'s `OverlaySurface::new` (the same table-order argument, for a hosted view's
    layer), `hosted_take_released`'s `count <= capacity` pointer writes, and
    `dispatch_hosted_touch`'s two out-float writes (each pointer null or valid for one `f32`).
    `IosA11yAdapter::new(view, actions_into)` also serves a hosted view (`actions_into` shares the
    main adapter's action queue; the view must be live, the call made before it is first shown).
    Each overlay `OverlaySurface::new` site argues SAFETY from the `OverlayTable` order: a surface
    drops before its layer or window is handed back. That is ordering and leak-freedom, not memory
    safety — wgpu-hal retains the `CAMetalLayer` on Apple; on Android the table's `ANativeWindow`
    reference keeps it valid past `surfaceDestroyed` (a late present fails, it does not touch freed
    memory).
    Android's `adpf::platform` holds the opt-in performance-hint `dlsym` binding (`libandroid.so`),
    and its debug-only `tls_keys` the `pthread_getspecific`/`pthread_setspecific` key-count scan.
  - `frust-shell-desktop`'s `render.rs` (macOS only) — `build_overlay_surface`, one
    `OverlaySurface::new(.., OverlayTarget::CoreAnimationLayer(ptr), ..)` block under the same table
    order; the layer crosses threads as an exposed-provenance `usize`, so there is no `unsafe impl
    Send`.
  - `frust-shell-macos`'s `platform_view` (macOS only) — the `FrustOverlaySurfaceView`
    `define_class!`, the `msg_send!` calls building/rescaling the overlay `CAMetalLayer` and view,
    and the view-handle `from_raw`/`Retained` conversions; each `SAFETY`-noted.
  - `frust-shell-macos`'s `appkit_glue` module — seven `SAFETY`-noted sites: the reopen-observer
    `define_class!`, `msg_send![super(this), init]`, `addObserver_selector_name_object` (plus its
    `extern` static), `removeObserver` in `Drop`, `Retained::retain` in `window_is_zoomed`, and the
    memory-pressure source's `DispatchSource::new` and `set_event_handler_with_block`; plus
    `title_buttons`.
  - `frust-shell-windows`'s `win32_glue` module — four `SAFETY`-noted sites:
    `SetCurrentProcessExplicitAppUserModelID`, `TranslateAcceleratorW` in the accelerator hook,
    muda's `Menu::init_for_hwnd`, and `post_close`'s `PostMessageW(WM_CLOSE)`.
  - `frust-plugin`'s `android` module — rebuilds the raw `JavaVM`/`jobject` handles from
    `ndk-context`, scoped `AttachGuard` per call.
  - `frust-plugin`'s `apple` module (launch hooks) — the
    `unsafe(link_section = "__DATA,__frust_launch")` static `launch_hook!` emits into the invoking
    crate, and in `linked_hooks` (Apple targets) the `unsafe extern` declaration of the section's
    start and end symbols plus one `slice::from_raw_parts` over the section. Invariant: only
    `launch_hook!` places anything in that section, and every entry is a `LaunchHook`
    (`repr(transparent)` over one `fn(&LaunchInfo)`).
  - `frust-assets`'s `android` backend — one `AssetManager::from_ptr` in `install`, `SAFETY`-noted:
    the pointer is the shell's `AAssetManager_fromJava` result over a global reference to the Java
    `AssetManager` that the shell keeps for the life of the process (`jni_glue`'s
    `nativeInitPlatform` makes that call inside its zone).
  - `frust-gpu`'s Android `import` zone — the hand-opened Vulkan device (`open_with_callback` +
    `create_device_from_hal`, `context.rs`), `import_hardware_buffer` (`create_texture_from_hal`,
    raw `ash`) and the `dlsym`-resolved `AHardwareBuffer_*` entries, each `# Safety`-noted, behind
    the default-off `FRUST_ANDROID_HWBUFFER_IMPORT` knob, plus a debug thread check;
    `frust-render`'s `native_import::android` makes the one call into it (`NativeHandle::new`
    contract).
  - `frust-gpu`'s Apple `import::apple` zone — `Device::as_hal::<Metal>`, the `CVMetalTextureCache`
    calls, `CFRetained::from_raw`/`retain`, `texture_from_raw`/`create_texture_from_hal`, plus
    `unsafe impl Send for MetalImporter` and `Send + Sync for HeldFrame`; `frust-render`'s
    `native_import::apple` makes one forwarding call (`NativeHandle::new` contract).
  - `frust-plugin`'s `NativeHandle::new` and `TextureFrame::into_parts`, `frust-render`'s
    `SourceFrame::into_parts` (`unsafe fn`s; the bus's own call site is the SAFETY-noted block in
    `SourcePass::record`). The camera and video-player bridges each hold two `SAFETY`-noted sites:
    the split and the renderer-twin `NativeHandle::new`; Apple producers own a +1 reference released
    in a single-call callback. `frust-video-player`'s Android backend: its constructor, the
    `AHardwareBuffer_*` NDK calls and a direct-buffer plane read.
  - `frust-engine`'s `text/hvgl/ffi.rs` (Apple-gated; uninhabited stub elsewhere) — the CoreText
    calls (paths, bounds, variation copy and read-back, cmap lookup), CF casts each followed by a
    checked downcast, `CGPath::apply`'s `extern "C-unwind"` callback, and `unsafe impl Send + Sync
    for CtFace` (read-only; SAFETY names every call, cites Apple's Core Text thread-safety
    statement; `Sync` stays).
  - `frust-engine`'s `text/apple_raster.rs` (Apple-gated, reached on iOS only) — the CoreText
    glyph lookup, count and bounds reads, the `CGBitmapContext` draw (`CTFontDrawGlyphs`) and the
    read of its pixel buffer; each block `SAFETY`-noted.
  - `frust-gpu`'s `create_pipeline_cache` — one call building a `wgpu::PipelineCache` from a
    validated blob.
  - `frust-reactive`'s private `thread_policy::sys` — `gettid`/`getpriority`/`setpriority` (Linux)
    and `pthread_set_qos_class_self_np` (Apple), calling thread only, over the unpinned `libc` 0.2.
  - `frust-drive`'s `process` `kill(2)` shim (group-kill a child); `frust-devtools`'s Windows-only
    `token::os_random_bytes` — one `BCryptGenRandom` call (non-zero yields `TokenSource::Fallback`,
    refused).
  - `frust-hotpatch` — `patch.rs` (`load_patch_library` via `libloading`, so only a library built
    for this process; `apply_patch`; the leaked, Release-published `get_jump_table`), `hot_fn.rs`
    (table address to hot-fn signature), `anchor.rs`, `android.rs` (memfd + `android_dlopen_ext`).
    `frust-shell-common` calls the safe `apply_from_devtools`; `frust::app!` emits only the anchor's
    `#[unsafe(no_mangle)]`.
  - `frust-text`'s four oracle zones, `src/oracle/{apple,android,fontconfig,dwrite}.rs` — OS
    font-fallback FFI: CoreText and CFLocale CF lifetimes (`CFRetained::cast_unchecked`, a `Send`
    wrapper for `CTFont`), the NDK matcher (`Send` wrapper) plus `__system_property_get`, `dlopen`ed
    fontconfig (`FcFontSort` per cluster), hand-declared DirectWrite COM vtables (named slot
    constants, a `ComPtr` guard). `#![deny(unsafe_code)]` at `oracle/mod.rs`, per-file
    `#![allow(unsafe_code)]` + zone header, a `// SAFETY:` note per block, and guard tests in
    `oracle/mod.rs` failing on any `unsafe` outside it.
  - `frust-paths`'s `available_bytes` (`lib.rs`) — the free-space query, a platform-FFI boundary
    with no safe `std` API: `statvfs` on Unix (a NUL-terminated `CString` path that outlives the
    call, and a `MaybeUninit<statvfs>` read only after a zero return) and `GetDiskFreeSpaceExW` on
    Windows (a NUL-terminated UTF-16 buffer that outlives the call, a writable `u64` out-parameter,
    and the two optional totals passed as null). Each block is `SAFETY`-noted.
