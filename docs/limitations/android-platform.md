# Limitations: Android shell and platform-layer limits

Android thread-local budget, native overlays, texture-bus import and first-frame costs, activity relaunches, windowing modes and foldables, plus Apple overlay limits.

### `android-thread-local-key-limit` — every Rust `thread_local!` takes one of the process's 128 pthread keys on Android, and running out aborts

**Observed**: on Android, Rust's standard library keeps each `thread_local!` static in a pthread key
(`pthread_key_create`), taken the first time a thread touches the static and never freed. bionic
allows `PTHREAD_KEYS_MAX` (128) keys per process, shared with the Java runtime, the C libraries and
every other native library. A process that has used them all aborts (SIGABRT) on the first use of
the next thread-local static, with no Rust panic in logcat: for example when a text field first
takes focus and reaches a static nothing touched before. The abort message goes to stderr and does
not reach logcat, so the only sign is the crash itself. What takes keys in an app: the platform's
own share (the Java runtime and the C libraries), `std` and third-party crates, the framework's
crates, and the app's own statics. The framework keeps each crate's per-thread state in one struct
behind one static, so it links 7 thread-local statics. On the measured phone (OnePlus 9, Android 15,
debug build of the native-widgets demo) the platform holds 19 keys at library load, leaving 111
free, and 47 keys are in use after the first frame (83 free). After a full walk of the demo (all
four tabs, an alert, an action sheet, a sheet and a toast, the Issues detail, typing in the
composer, search, rotation, background and foreground) 82 keys are free. A throwaway build with 60
extra `thread_local!` statics, all touched at startup, ran the same walk without aborting and ended
with 22 free, so an app can add at least 60 statics of its own on that phone. The demo library links
33 thread-local statics in all (84 before the framework's state moved into structs, of which the
framework's own were 57), and the same 60 extra statics aborted the app on the earlier build.

**Applies to**: Android apps, in proportion to the thread-local statics they link and use; the
native-widgets demo hit it when each page signal had its own `thread_local!`. The figures above are
one phone and one Android version: the platform's own share of the keys, and so the headroom,
differs by device and Android version, so treat 60 as a measurement, not a guarantee.

**Why accepted**: the key budget is bionic's and the keyed storage is the standard library's choice
on this target; frust cannot raise either.

**Workaround**: declare per-thread state in app and plugin code with `frust::thread_slot!`, which
declares `frust::ThreadSlot<T>` statics (`with`, `get`, `set`, `try_with`) that take no pthread key;
otherwise keep it in one structure (one `thread_local!` holding a struct or a map) rather than many
`thread_local!` statics. Count what a library links with
`scripts/ci/tls-key-count.sh <unstripped .so> [budget]`: it prints the distinct thread-local statics
and a per-crate breakdown, and with a budget exits 1 when the count is over it. The count is an
upper bound for that library and ignores keys taken by non-Rust code. A debug Android build also logs
`frust: pthread keys` lines with the keys in use and free at library load and after the first frame,
and warns when fewer than 24 are free (the warning is on the after-first-frame line only, not at library load).

**Evidence**: `scripts/ci/tls-key-count.sh`'s header; `examples/native-widgets-demo/src/pages/common.rs`'s
`local_sig!` (the demo's page signals share one type-keyed map, now `frust::thread_slot!`'s, after which
the demo no longer aborted on text-field focus); the OnePlus 9 (Android 15) chrome-additions row and the `Android (pthread keys)` row (2026-11-22) of `examples/native-widgets-demo/README.md` (every number above); `crates/frust/src/thread_slot.rs`; `crates/frust-shell-android/src/tls_keys.rs`; `crates/frust/tests/thread_local_budget.rs` and its per-crate lists (every `thread_local!` static listed, each list held to an Android-linked budget of one).

### `android-overlay-withdraw-after-return` — An Android overlay withdrawn mid-frame is released after that frame

**Observed**: with `FRUST_OVERLAYS` on, `surfaceDestroyed` for an overlay never waits on the render
thread. An idle overlay's GPU surface is dropped and its window released before the call returns.
An overlay whose surface is out for a frame is released when that frame lands, so that one frame
may acquire and present into a window Android has already destroyed. The present fails (wgpu
reports a lost or out-of-date status rather than panicking) and is logged at debug.

**Applies to**: Android apps with the knob on that dispose overlays or background the app while a
frame is in flight.

**Why accepted**: blocking `surfaceDestroyed` on the render thread is what the hardening removed,
because it could stall the UI thread for a surface-acquire timeout. The window object stays valid
until the frame ends because the shared overlay table holds its own reference.

**Trigger for removal**: an ack-barrier that lets `surfaceDestroyed` wait at most one frame
without holding the lock across the acquire, or evidence of a driver that mishandles a present on
an abandoned BufferQueue.

**Evidence**: `crates/frust-shell-android/src/jni_glue.rs` (`nativeOverlaySurfaceDestroyed`,
`FrameOverlays`); `crates/frust-shell-common/src/overlay.rs`.

### `android-overlays-cover-later-slots` — an on-top overlay covers every native view, including later slots

**Observed**: an Android overlay `SurfaceView` stacks above every native view, so frust content
interleaved *between* two slots (A, frust card, B) is drawn over B as well. The native-widgets demo's
`sandwich` page shows it with its "Interleaved" checkbox.

**Applies to**: Android apps with frust content painted between two hosted native views while
`FRUST_OVERLAYS` is on. One cut around a single view is unaffected.

**Why accepted**: `setZOrderOnTop` places a `SurfaceView` above the whole view hierarchy, not just
above one sibling, and the `media` arm is a different trade-off rather than a fix. The common case
(everything under the views, then both views, then everything over them) is one cut and unaffected.

**Trigger for removal**: a z-order scheme that places each overlay between its two slots, or a
compositing path that does not need a surface per cut.

**Evidence**: `examples/native-widgets-demo/src/pages/sandwich.rs`; `FrustViewHost.kt`.

### `android-hwbuffer-import-opt-in` — Android zero-copy import is off by default and RGBA8-only

**Observed**: importing an `AHardwareBuffer` as a `wgpu::Texture` needs a hand-opened Vulkan device,
created only when `FRUST_ANDROID_HWBUFFER_IMPORT=1` or sysprop `debug.frust.hwbuffer_import` is set
(`TierCaps::hwbuffer_import`). It imports RGBA8 buffers only and needs API 26 or later (the video player hands it hardware
buffers only on API 29 or later); with the
knob off, no importer is installed and a native frame is refused, so producers fall back to a CPU
copy. The `debug.frust.hwbuffer_import` property is honoured in release builds too, because the
device legs run release builds; setting it needs adb or root and is device-wide. While the knob is
on, other threads submitting wgpu work are unsupported (debug builds assert that imports stay on
the first importing thread).

**Applies to**: Android texture-bus producers (video player, any plugin pushing native frames).

**Why accepted**: the hand-opened device is a deliberate deviation from wgpu's own device creation.
On a Pixel 5 and a OnePlus 9 the importer's Vulkan device opens and video texture output plays
correctly both with and without it; the first delivered frame per session logs its path at Info,
and on the OnePlus 9 (Android 15) that line reads `texture output via AHardwareBuffer (zero-copy
importer installed)` with the knob on and `via CPU copy` with it off, the picture identical in
both. The default stays off because the hand-opened device is still a deviation.

**Trigger for removal**: the knob default flips, plus a YUV import path if decoders are to be
sampled directly.

**Evidence**: `crates/frust-gpu/src/import/android.rs`, `context.rs`;
`crates/frust-render/src/native_import/android.rs`.

### `texture-bus-native-release-delay` — a native frame's release can lag by a submit, and a full backlog drops the newest frame

**Observed**: a native frame's release runs only after its texture is retired and a
`Queue::on_submitted_work_done` fence fired; a registration dropped while a frame is shown chains a
second fence, delaying the producer's buffer reuse by up to one extra submit. At most
`MAX_RETIRING` (4) retired textures wait per registration; a native frame arriving beyond that is
refused and released at once, so the last good frame stays shown. The two chained fences cover
every submission made before the drop plus one more completion point, not a frame recorded before
the drop and submitted after it: a registration dropped mid-drain may release its last native frame
while the frame that sampled it is still executing, and that one frame may tear. This is not a
memory-safety issue (the importer holds its own reference and wgpu keeps the texture alive).

A release callback that panics is contained in unwinding builds (dev and test) without a log line
on the producer side (the renderer side logs); under the shipped `panic = "abort"` profile it
aborts the process, so callbacks must not panic.

**Applies to**: producers with a buffer ring shallower than the retire backlog plus one shown frame.

**Why accepted**: releasing earlier would let a producer overwrite a buffer the GPU is still
sampling.

**Trigger for removal**: a different ownership scheme (producer-side fences) that makes retirement
explicit, or tying the release to the frame's own submission — owed before the hardware-buffer
import knob ever defaults on. A device replaced by a newer one is polled until its retire fences
fired before the bus lets go of it; a device that is never polled again (lost outright) releases
its retiring frames only on its next poll.

**Evidence**: `crates/frust-render/src/texture_bus.rs` module docs.

### `texture-bus-second-surface-keeps-a-stale-view` — with two live engine-tier surfaces, only the first to drain takes a texture-bus source's new frame

**Observed** (evidence: `crates/frust-render/src/texture_bus.rs`'s `SourcePass::record` calls the
source closure once per `record`; `replace_shown` retires a replaced native hold behind one fence and
then runs its release callback): each engine now clears its own binding when a registration is
dropped (per-surface `ExternalPassDrain`), but a source's *frame* is still consumed by whichever
surface drains first. Another surface's `record` sees no new frame and still holds a binding, so it
keeps sampling the view it last bound until it is itself first to take a fresh frame — with one
surface always draining first, never. For a native payload that view outlives the release callback,
so the other engine samples a buffer already handed back to its producer.

**Accepted because**: every shipping shell drives exactly one engine-tier surface
(`desktop-single-window`; Android and iOS have one surface), so no second drain exists today.

**Trigger for removal**: the first shell that keeps two engine-tier surfaces live at once; the fix is
per-surface binding of the current shown view keyed by `ExternalFrame::drain_id`, with a native hold
released only after every surface that bound it has moved on.

### `shell-ios-first-frame-above-goal` — the iOS split executor's first frame still lands above the 85 ms goal

**Observed**: overlapping the render thread's GPU bring-up with the UI thread's font-preinit join
(see the iOS render-thread split in [ios-shell.md](../shells/ios-shell.md)) narrowed but did
not close the gap: the iPhone SE's first frame lands 64-176 ms (median 100) on the published 2026-09-06
pass in `benchmarks/RESULTS.md`, against a 110 ms pre-overlap baseline and an 85 ms goal (an
earlier 12-launch probe on the same build read 89-115 ms against a 99 ms baseline). `TextContext::new`'s font preinit is bimodal — 51-65 ms on the fast path,
100-159 ms on the slow one, the first frame trailing the join by 13-23 ms — and once GPU bring-up runs concurrently underneath it, the slow mode is
what sets the median first-frame cost. A render-thread-style QoS boost applied to the font-preinit
thread was measured and did not close the gap either.

**Re-measured 2026-10-20** (`benchmarks/RESULTS.md`, iPhone SE section): with the device open fast (`adapter_ready` 12 ms) the
join is the whole residue — `frust_bench` first frame 108.5 ms median [75–377], join 94.5 [52–322], iOS 26.7.1's Core Text enumeration. Deferring the system fonts for apps that register fonts was
tried and not shipped: it brought huddle's first frame to 42 ms, but until adoption (≈ 200 ms)
text whose style ends in the system sans draws in the app's registered face with different metrics, then the screen swaps
font and re-lays out, and a widget-cached `TextLayout` keeps the window's face after adoption.

**Accepted because**: the render/font overlap already recovers most of the achievable win without
adding synchronization risk to the split; the remaining cost sits inside `TextContext::new`/Parley's
own font matching, which this shell does not own.

**Trigger for removal**: `TextContext::new`'s bimodal cost is made deterministic, or font preinit
moves off the first-frame critical path without changing the faces the first frame draws.

### `android-pipeline-cache-persist-gaps` — the moments Android's split path persists the pipeline cache leave four known gaps

**Observed** (evidence: `crates/frust-shell-android/src/jni_glue.rs`'s `CachePersistence` and
`persist_pipeline_cache_if_changed`): the split render thread persists the Vulkan blob once after
the surface's warm-up is done (checked after each frame), on `SurfaceDestroyed` and on a stray
`Pause`. (1) A static first screen killed in the foreground before any later frame or surface
destroy leaves no blob, so the next launch is cold again. (2) The inline `FRUST_NO_RENDER_THREAD`
path and the desktop shell persist once, right after the surface install, when the warm-up has
barely started (the install-time write, measured on the split path before it moved, held 328 B and
zero pipelines on the Pixel 4a, against about 117 KB and 18 pipelines after the warm-up). (3) Writes are ordered by a per-process generation, so
a second `FrustSurfaceView` can land a smaller blob over a fuller one. (4) A writer thread the OS
refuses is retried on the next frame with no bound, so sustained refusal costs one attempt and one
warning per frame.

**Accepted because**: each gap costs a later launch its cold compile, never a wrong pixel, and the
common launch-use-background cycle persists the full list.

**Trigger for removal**: a persist on the first idle frame, the inline and desktop paths moved to
the after-warm-up moment, per-surface ordering, or a bounded retry.

### `android-adpf-opt-in-measured` — the opt-in Android performance-hint session covers one render thread per process

**Observed**: the ADPF session (`FRUST_ADPF=1`, default off, API 33+) is one session per process,
over the UI thread and one render thread, so a second `FrustSurfaceView`'s render thread is never in
a session.

**Applies to**: Android apps hosting more than one `FrustSurfaceView` with the opt-in set.

**Why accepted**: the shell drives one `FrustSurfaceView` per process today, and the session is
opt-in because no captured scene improved with hints on.

**Trigger for removal**: a per-surface session, or removing the opt-in.

**Evidence**: `crates/frust-shell-android/src/adpf.rs` module doc (*Shape*);
`docs/PERFORMANCE_BASELINES.md` § Engine close-out per device.

### `android-frame-sync-latch-per-process` — the per-frame JNI sync keeps one latch per process

**Observed** (evidence: `crates/frust-shell-android/src/ffi_support.rs`'s `FrameSyncLatch`;
`docs/PERFORMANCE_BASELINES.md` § Engine close-out per device): `nativeFrameSync` cut the per-frame
JNI poll cost on an idle page from 166 to 36 us (Pixel 4a) and 140 to 30 us (OnePlus 9) by telling
Kotlin which polls have anything to report. Its latch is process-wide and remembers one handle: a
sync from a second `FrustSurfaceView` resets it, so two views alternating report every bit each
frame (the gate stops saving anything), and a clipboard value one view drained but had not yet
taken is dropped by that reset. A soft-keyboard typing pass with the gate on is recorded (Pixel 5,
Android 14, `7b299d189`, 2026-11-28, `examples/playground/README.md`): words, backspaces, field
switches and a caret move all stayed in step.

**Accepted because**: the shell drives one `FrustSurfaceView` per process today, the IME bit is
also raised on every IME-side input and on any published-state change, and `FRUST_NO_FRAME_SYNC=1`
restores the ungated polls.

**Trigger for removal**: a per-handle latch.

### `overlay-unservable-content-stays-on-main` — content the overlay engine cannot draw stays under the native view

**Observed**: with overlays on, a cut whose range holds retained content (a `DrawRetained`
composite, a `PushRetained` recording, or a retained bracket crossing the cut), an external-texture
frame (`SceneTexture`) or a `BackdropBlur` is not drawn on its overlay (`cut_is_servable` returns
`CutServiceability::Unservable` with an `UnservableReason`). The range stays in the main segment,
so that content draws under the native view, and the overlay records a transparent clear
(`OverlayCutOutcome.serviceability` reports each cut). Navigator transitions wrap pages in a
retained bracket, so any cut they cross stays on main for the transition. Servability is decided per frame from the cut's commands, so a retained widget above a native view moves between the overlay (clean frames composite its page: unservable, under the view) and the main surface the same way; content that alternates can therefore change z-order against the native view from frame to frame.

**Applies to**: apps with `FRUST_OVERLAYS` on (Android, iOS, macOS) that paint such content above a
native view. On the iOS Simulator a navigation transient logs `content kept on main: retained
content (a bracket crossing the cut)` once.

**Why accepted**: the overlay path projects a command range without the retained-page store, the
external-texture bindings or the backdrop copy; dropping the content would make it vanish, and
drawing it under the view keeps it visible.

**Trigger for removal**: an overlay engine that can serve retained pages and external textures.

**Evidence**: `crates/frust-render/src/overlay.rs` (`cut_is_servable`, `UnservableReason`),
`crates/frust-render/src/renderer.rs` (`encode_segmented`),
`frust_engine::renderer::open_retained_bracket`; `crates/frust-render/tests/segmented.rs`.

### `apple-overlay-limits` — Apple overlays cost a full-window layer per cut and stack in creation order

**Observed**: with `FRUST_OVERLAYS` on (iOS Mode A; macOS), each differ cut gets its own overlay
layer the size of the whole window, so cost scales with the number of cuts (the native-widgets
demo's Controls page with overlays on can reach 7; iPhone SE, 750x1334: per-overlay GPU cost
1.3-2.1 ms). Mode A slot views stack in creation order (`z_index` is unused), and a
transparent overlay stays above a hidden slot. Unservable content stays on the main surface
(`overlay-unservable-content-stays-on-main`). iOS overlays need the render-thread split, and Mode B
logs `overlays are Mode A only; a translucent surface ignores them`. With present-sync armed the
main/overlay skew measured avg 296-360 us, max 457-521 us. Device outcomes on the shared overlay
table (2026-10-21): an iPhone 13 mini (iOS 26.7.1) driven by an XCUITest runner and an iPhone 17
Pro simulator (iOS 26.2, Main Thread Checker loaded and silent) passed; on a macOS M4 the window
moved 2x to 1x to 2x with overlays sharp at each scale, and 11 rapid toggles, mid-frame withdraws
included, never waited; idle camera and video texture views stayed live without a ticker on the
iPhone. The default stays off.

**Applies to**: iOS and macOS apps with the knob on that cut a frame around native views many times.

**Why accepted**: the knob is off by default and the common case is one or two cuts. The Apple hosts insert each overlay directly above its own slot's
view, so interleaved content stays under a later native control, unlike
`android-overlays-cover-later-slots`.

**Trigger for removal**: overlay layers sized to their cut, and a `z_index`-aware slot stacking.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustViewHost.swift`;
`crates/frust-shell-macos/src/platform_view.rs`; `docs/shells/native-view-hosting.md` § Native-view hosting.

### `nv12-import-unsupported` — the Apple importer takes 32BGRA only

**Observed**: `MetalImporter::import` accepts 32BGRA IOSurface-backed `CVPixelBuffer`s only. NV12
(`420v`/`420f`) buffers answer `MetalImportError::Unsupported`, and a null, non-IOSurface or
wrong-type buffer answers `Failed`. Producers keep NV12 on their CPU path.

**Applies to**: texture-bus producers on iOS and macOS that would hand a decoder's native YUV buffer
straight on. The video-player and camera producers request 32BGRA, so they are unaffected.

**Why accepted**: sampling YUV needs a two-plane import plus a conversion pass the bus does not have.

**Trigger for removal**: a YUV (multi-plane) import path, shared with the Android YUV need in
`video-texture-android-gles-copy`.

**Evidence**: `crates/frust-gpu/src/import/apple.rs`.

### `texture-bus-no-wake-on-push` — the web shell does not wake on a texture push

**Observed**: a producer push into a registered texture sink owes the shell one frame
(`frust::texture::request_frame`); the mobile frame gates and the desktop loop take it. The web shell
neither takes the flag nor installs the frame-request hook, so a web page showing a `texture_view`
needs a painted frame requester of its own. The hook is process-wide, so it also assumes one shell
per process.

**Applies to**: web apps showing a `texture_view` fed by a custom producer (no shipped plugin
produces textures on web).

**Why accepted**: no shipped producer targets the web shell.

**Trigger for removal**: the web shell takes the owed-frame flag or installs the hook.

**Evidence**: `crates/frust-render/src/texture_bus.rs` (`request_frame`, `take_frame_owed`,
`set_frame_request_hook`); `crates/frust-shell-desktop/src/app_handler.rs`.

### `android-first-frame-carries-shader-module-creation` — the first frame after a surface install waits for the shader modules it draws with

**Observed**: since the shader modules are created on first use (measured 2026-10-19), the first
frame after a surface install on Android waits in `first_submit_pipeline_wait` for the four modules
its own pipelines need, which a pool of threads starts at install: `first_encode_done →
first_frame_presented` is 32 ms median on the OnePlus 9 and 54 on the Pixel 5 against the ≤ 25 ms target
(11 / 14 when the install created every module itself) — while
`first_frame_presented` as a whole fell from 124 to 67 ms and from 214 to 108, with `adapter_ready`
back at September's 32 / 40 ms. Starting the modules on the GPU pre-init thread instead
(2026-10-20) measured 28 / 45: a `wgpu::ShaderModule` needs the device, the pre-init thread owns one
only at the end of its work, and the install follows that moment at once, so the modules never exist
before the install whatever thread starts them.

**Applies to**: the Android shell's first frame after every surface install (launch, and a surface
re-created after a destroy); iOS keeps the install-time pool with the same shape; there `adapter_ready` fell from 82 to 12
ms and `first_encode_done → first_frame_presented` went from 6 to 8.5 ms, inside the 25 ms target
(iPhone SE, re-measured 2026-10-20). Every later frame is unaffected; the warm-up worker creates the rest
of the modules behind the first frame.

**Why accepted**: the whole first frame is 57 / 106 ms earlier than before the change on the two
phones measured, and the only levers that move the residue need WGSL parsed and validated without a
device (naga IR handed to `create_shader_module`, a `wgpu` surface the pin does not expose today) or
a smaller first-frame program set — a separate decision, not a tuning of where the threads start.

**Trigger for removal**: a first frame whose `first_encode_done → first_frame_presented` is back at
or under 25 ms on the OnePlus 9 and the Pixel 5 with the modules created ahead of the install.

**Evidence**: `benchmarks/RESULTS.md` — "Device-open fix re-measure (2026-10-19)" and "Pre-init
shader modules re-measure (2026-10-20)" under the OnePlus 9 and Pixel 5 S7 sections;
`crates/frust-gpu/src/shader.rs` (`ShaderLibrary::module`, created on first use),
`crates/frust-gpu/src/pipeline.rs` (`PipelineCache::warm_up_shaders`),
`crates/frust-engine/src/renderer.rs` (`first_frame_shaders`).

### `android-hosted-surface-memory` — each open view sheet costs its own surface and renderer memory

**Observed**: each hosted surface owns one swapchain and one overlay renderer, dropped at dispose
and rebuilt at the next create, with no shared renderer between surfaces. About 90 MiB was
measured on a phone for an open view sheet.

**Applies to**: Android hosted surfaces, such as the body of `show_native_sheet_view`.

**Why accepted**: sharing one renderer across surfaces is not built.

**Evidence**: `docs/shells/native-view-hosting.md` § Hosted surfaces (Lifecycle);
`crates/frust-shell-common/src/hosted_surface.rs` (`HostedSurfaceTable`); a phone measurement
taken while checking the sheet.

### `android-hosted-no-a11y-scroll-actions` — frust scroll views expose no accessibility scroll actions

**Observed**: no frust scroll view publishes a scroll action on its accessibility node, so a
TalkBack scroll gesture has nothing to act on, in a hosted sheet body or on the main surface.
`Focus` and `Click` work; the latter falls back to a tap.

**Applies to**: Android accessibility, every frust scroll view.

**Why accepted**: not built.

**Evidence**: `crates/frust-core/src/app/semantics.rs` (`perform_accessibility_action_with_data`
routes only what a node advertises); no scroll widget under `crates/frust-widgets/src` publishes
`ScrollDown` or `ScrollUp`.

### `android-undeclared-config-change-relaunch` — a configuration change the manifest does not declare relaunches the activity and loses app state

**Observed**: the scaffold declares ten `android:configChanges` tokens, which cover folds, rotation,
resizing, density, keyboards, dark mode and font scale. For any other change (the system locale, or
an overlay or theme-resource change such as a new system colour palette) Android destroys and
recreates the activity. The process lives on, but the component tree is built again from its first
screen: frust saves no instance state.

**Applies to**: every Android app; also an app whose manifest lacks the tokens (see
[android-shell.md](../shells/android-shell.md)).

**Workaround**: persist what must survive (route, drafts), for example with
`frust-shared-preferences`, and restore it in the root component's `init`.

**Why accepted**: a resource-overlay change cannot be declared, and a locale change without a
relaunch would leave the platform's own strings stale.

**Evidence**: `crates/frust-shell-android/src/lifecycle.rs` module docs; the scaffold's
`AndroidManifest.xml.tmpl`.

### `android-no-pip-multi-instance-projection` — no picture-in-picture, no second app window and no screen capture API

**Observed**: the Android shell and the plugins have no API to enter picture-in-picture, to open a
second instance of the app in its own window, or to run a `MediaProjection`. The shell keeps
process-wide state for one `FrustSurfaceView`, so a second instance in the same process would share
it.

**Applies to**: Android. Google Play asks for picture-in-picture and multi-instance in its Tier 1
guidelines; its Tier 3 projection test concerns only an app that records the screen.

**Why accepted**: not built; an app can write its own Kotlin for a projection.

**Evidence**: `crates/frust-shell-android/src` and `plugins/` contain no such call;
[android-shell.md](../shells/android-shell.md) (the process-wide statics).

### `android-target-sdk-36` — apps compile against and target API 36, not 37

**Observed**: the scaffold and the embedding set `compileSdk` 36, and the scaffold sets `targetSdk`
36. Google Play requires new apps and updates to target API 37 from August 2027. API 37 removes the
opt-outs from resizing and orientation changes on large screens; the scaffold sets none.

**Applies to**: every Android app built with frust.

**Why accepted**: the move needs its own check of each API 37 behaviour change.

**Trigger for removal**: both values at 37 with the device gates re-run.

**Evidence**: `crates/frust-drive/templates/app/android.tmpl/app/build.gradle.kts.tmpl`;
`crates/frust-shell-android/platform/android/frust-embedding/build.gradle.kts`.

### `android-foldables-emulator-only` — everything foldable on Android was checked on an emulator only

**Observed**: folds, postures, cutouts, split-screen, density changes, Ctrl + wheel zoom and stylus
handwriting were checked on emulated foldables and a tablet (Android 15, software rendering). No
foldable hardware, real pen or real camera was used, frame timing on that emulator means nothing,
and the 1:1 and 4:3 profiles Google's Tier 3 test names were not available.

**Blank surface under load** (the cause is below frust): with software rendering and a heavily
loaded host CPU, the frust surface was blank 9 s after 5 of 10 unfolds and 4 of 10 rotations (one
began blank) and stayed so with no input; in none without load, and in 0 of 10 rotations on a
OnePlus 9 under load. Frust had presented its newest frame at the new size by 30 s in 8 of those 9.
Builds from before the foldables work did it too. Not checked on foldable hardware. To reproduce,
run 30 busy processes on the host, then unfold or rotate the software-rendered emulator and look 9 s
later.

**Applies to**: Android foldables and tablets.

**Trigger for removal**: a run on foldable hardware with a real pen.

**Evidence**: `docs/shells/gate-records.md`, *Android: foldable emulator run 2026-12-26* and
*Android: blank surface after a resize, 2026-12-26*.

### `android-expanded-state-not-announced` — a screen reader is not told that a disclosure is expanded or collapsed

**Observed**: the expanded state on a semantics node, from `semantics(..).expanded(..)` or from a widget that owns a disclosure, is in frust's tree, but the pinned Android accessibility adapter does not map it, so it is not announced. Windows announces it, and iOS does where the system supports it (iOS 18 or later).

**Applies to**: Android.

**Workaround**: also say it in words, for example with `semantics(..).value(..)`.

**Why accepted**: the gap is in the pinned adapter, not in the published tree.

**Trigger for removal**: the adapter or the shell maps the expanded state.

**Evidence**: the rustdoc of `SemanticsView::expanded` (`crates/frust-widgets/src/semantics.rs`); `accesskit_android` 0.9.1 reads no expanded state. From source, not a device run.
