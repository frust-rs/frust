# Android Shell

The Android JNI boundary and frame pipeline: pipeline-cache persistence, the ADPF hint session,
the one-crossing-per-frame sync, and how configuration and density changes are handled.

Owning crates: `frust-shell-android`

Read when: changing the JNI glue, the Android frame pipeline, pipeline-cache writes, ADPF,
`FrameSyncLatch`, `android:configChanges` or the density path.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-android` | Sanctioned-unsafe JNI FFI boundary, app-binding macro, and Choreographer-synced frame pipeline; carries the theme precedence ladder and the conformance-pinned resolved-surface-mode publish site; hosts the host-testable `overlay_state` (`OverlayLedger`, `OverlayMode`, `pair_cuts`) and segmented render tail (see Native-view hosting) and calls `frust_render::native_import::install` first in `render_scene`; the logger initialisation that runs first in `JNI_OnLoad` also installs, once, a panic hook (`panic_hook`) that logs one error-priority line under the `frust` tag with the panic location, thread name and message (cut at 1024 bytes, logged in every build mode), then chains to the previous hook, so `panic=abort` and the unwind guard are unchanged; an app's later `std::panic::set_hook` replaces it; the lifecycle facts, the overlay host and ledger, the frame-sync latch and the ADPF session are process-wide statics, and nothing in the shell refuses a second `FrustSurfaceView`, so those are shared between views |
| `frust-shell-android` pipeline-cache persistence (`jni_glue::CachePersistence`) | The split render thread persists the Vulkan pipeline-cache blob once per surface after the warm-up is done (checked after each frame), again on `SurfaceDestroyed` after the ack and on a stray `Pause`, only when it differs from the bytes the file holds — a slot a writer updates only after its write succeeded. Writers run detached (`frust pipeline-cache writer`) with a generation ticket taken on the reading thread, so writes serialize and an older blob never lands over a newer one; a persisted blob also seeds the process's next install, and a writer thread the OS refuses is retried on the next frame. Log lines: `pipeline cache persisting N B <after warm-up\|on surface destroy\|on pause> (<n> pipelines)`, then `pipeline cache written N B <moment> to <path>`, or `… (unchanged, not rewritten; …)`. The inline `FRUST_NO_RENDER_THREAD` path persists once at install (`… at install`); iOS has no blob (Metal lacks `PIPELINE_CACHE`) |
| `frust-shell-android::adpf` | The opt-in performance-hint (ADPF) session, off unless `FRUST_ADPF` is set to a non-`"0"` value (otherwise the render thread logs `ADPF off (default; set FRUST_ADPF=1 to opt in)`): one session per process over the UI and render threads, owned by the render thread's `RenderHint` (`RenderHint::open(ui_tid)` in `render_loop`) and parked in a process-wide slot; opened on the first rendered frame of a continuous loop while a surface is installed and the activity resumed, closed on pause (`suspend`, from the UI thread, until `resume`), on surface destroy and when the render thread exits; target = the display period from recent Choreographer deltas, actual = the frame's UI spans plus its encode span, one report per frame (API 35+ through `AWorkDuration`, 33-34 the basic call). Its NDK entry points are `dlsym`-resolved from `libandroid.so` in the Android-only `platform` submodule, so a missing symbol (below API 33) leaves it off; the session logic is host-tested in `tests/adpf.rs`. Measured and kept opt-in (`android-adpf-opt-in-measured` in LIMITATIONS.md) |
| `frust-shell-android` frame sync (`ffi_support::FrameSyncLatch`) | One JNI crossing per `doFrame`, `nativeFrameSync(handle) -> Long`, answers which of Kotlin's polls have anything to report: bit 0 IME surface changed (or an IME-side input arrived), 1 clipboard write pending, 2 paste request pending, 3 system-UI generation advanced, 4 app brightness flipped or the status-bar icon colour changed; Kotlin then makes only the `nativeImeState`/`nativeTakeClipboardWrite`/`nativeTakePasteRequest`/`nativeSystemUiState`/`nativeAppIsDark`/`nativeStatusBarIconsAreLight` calls whose bit is set, while the platform-view command poll stays per frame by design (its peek acknowledges the last batch). The latch holds a drained clipboard value until the matching `nativeTake*` call and records the IME and brightness baselines Kotlin last read, including reads outside a sync (`native_ime_state`, `native_app_is_dark`); it is one latch per process, reset when a different handle syncs (a sync from a second `FrustSurfaceView` therefore drops a clipboard value the first held but had not yet taken: `android-frame-sync-latch-per-process` in LIMITATIONS.md). `FRUST_NO_FRAME_SYNC` (any non-`"0"` value) answers `FRAME_SYNC_ALL_BITS` (`0x1F`) without syncing, so every poll runs. A `perf-trace` build arms Kotlin's poll timers through the additive `nativePerfTrace` export and logs one `frust-perf jni ticks= sum_us= sync_us= polls_us= timer_overhead_ns=` line per 120 frames; `tests/frame_sync.rs` covers the latch |

## Data Flow

### Configuration and density changes

The scaffold's activity declares these `android:configChanges`, so a fold, a rotation, a resize, a
display-size change or a keyboard being attached keeps the activity and the app's state:

```text
orientation|screenSize|smallestScreenSize|screenLayout|density|keyboard|keyboardHidden|navigation|uiMode|fontScale
```

An existing project adds the list to its manifest by hand. A change outside it, such as the locale,
relaunches the activity (`android-undeclared-config-change-relaunch` in
[LIMITATIONS.md](../LIMITATIONS.md)).

A density change need not come with a surface callback. `FrustSurfaceView.onConfigurationChanged`
therefore compares the density with the last one it sent and, when it moved, calls
`nativeOnSurfaceChanged` with the current surface size. It then sends the cached insets again (the
native logical ones are still at the old scale), asks the system for fresh ones, and reports each
hosted surface last sent at another density. In Rust, `AndroidAppHandle::resize_surface` rescales
the display features, republishes the window metrics and replays the platform views' geometry
([native-view-hosting.md](native-view-hosting.md)). An app's own native views with density-dependent
sizes must handle the change themselves.

### A process started with no Activity

A `BroadcastReceiver`, `Service` or messaging service calls
`FrustNativeLibrary.ensureLoaded(context)` before its own `external` functions. It loads the app's
library and installs the platform handles from the application context. The library name comes
from the `dev.frust.nativeLibrary` `<meta-data>` entry, which `frust create` writes and which this
path requires (an override of `FrustActivity.nativeLibraryName` covers only the Activity). The
installer is the one `FrustSurfaceView`'s `nativeInitPlatform` runs, idempotent, so either path
may come first.

A load made by a component leaves the GPU and font warm-up out of `JNI_OnLoad`; the first
`FrustActivity` starts it (`warmUpIfDeferred`), before its surface exists. Code reached this way
runs with no frust runtime (see
[substrate-and-charter.md](../plugins/substrate-and-charter.md)).
