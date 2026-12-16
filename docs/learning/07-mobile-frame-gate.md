# Lab 7 — Mobile Loops & the Frame Gate

**Concept:** Desktop waits for dirt; mobile vsync callbacks
(`Choreographer` / `CADisplayLink`) fire every tick no matter what. So the
mobile shells run the *inverse* battery strategy: a per-tick **frame gate**
decides `Run` or `Skip` from an OR-list of dirtiness signals, and a `Skip`
does zero rebuild/layout/paint/encode work. This lab reads the gate, then
flips its kill switch on a device and measures the difference.

Requires a physical device for the fun parts. The iOS Simulator renders correctly: `frust-engine`
needs neither `COMPUTE_SHADERS` nor `INDIRECT_EXECUTION` (`ENGINE_REQUIRED_DOWNLEVEL_FLAGS`,
`crates/frust-render/src/tier.rs`, is deliberately empty), though its Metal validation misreports
its own uniform-buffer alignment (`docs/development/known-issues.md`). An Apple-Silicon Android
emulator's hardware GPU path crashes inside its gfxstream/MoltenVK Vulkan driver.
`is_android_emulator` in `crates/frust-gpu/src/context.rs` detects the emulator, and
`effective_instance_flags` strips the `DEBUG`/`VALIDATION` instance flags, because the driver
segfaulted in its debug-utils entry point during adapter enumeration; the hardware path still
segfaults on `vkQueueSubmit`. A physical device, or booting with `-gpu swiftshader` (software
Vulkan), sidesteps the crash (`docs/development/known-issues.md`).

## Where it lives

| Thing | File |
|---|---|
| `FrameGate::decide` / `decide_paced` — the OR-list (the mobile shells call `decide_paced`) | `crates/frust-shell-common/src/frame_gate.rs` |
| `FrameInputs` — all thirteen signals | same |
| Kill switch `FRUST_NO_FRAME_GATE` | same (`NO_FRAME_GATE_VAR`, read by `FrameGate::new`) |
| Android entry: `native_on_frame` (the `nativeOnFrame` JNI export) → `AndroidAppHandle::frame` | `crates/frust-shell-android/src/jni_glue.rs` → `crates/frust-shell-android/src/app/frame.rs` |
| Android gate consult and **layout skip within a Run** (`needs_layout \|\| force_layout`) | `crates/frust-shell-android/src/app/frame.rs` |
| iOS entry: `frust_render_frame` (from `CADisplayLink`, ns timestamp) | `crates/frust-shell-ios/src/lib.rs` → `ffi_glue.rs` (`render_frame`) → `app/frame.rs` |
| iOS gate consult (early-return skips the whole frame) and `FrameTime::from_nanos(timestamp_ns)` | `crates/frust-shell-ios/src/app/frame.rs` |
| `AppTree` type erasure (how a non-generic FFI handle drives any app) | `crates/frust-shell-common/src/app_tree.rs` |
| `PointerResampler` + `FRUST_NO_RESAMPLE` | `crates/frust-shell-common/src/resample.rs` |

The thirteen `FrameInputs` fields (read them with the doc comments on the `FrameInputs` struct):
`signals_dirty`, `events_since_last_frame`, `pointer_capture_active`, `focus_or_ime_changed`,
`last_needs_frame`, `last_needs_frame_paced_only`, `change_flags_pending`,
`deferred_callbacks_pending`, `theme_or_appearance_changed`, `surface_changed_or_resized`,
`a11y_action_performed`, `resumed_recently`, `repaint_owed` (a process-wide repaint request: alone
it asks for a frame that only paints, with no rebuild or layout). Any `true` ⇒ `Run`, with one
throttle: `decide_paced` (which both mobile shells call) skips a tick whose only cause is a paced
loop (`last_needs_frame` with `last_needs_frame_paced_only`) until its interval has passed: the
longer of the theme's `cosmetic_loop_rate` cap and the interval the last paint requested
(`FramePacing::effective_interval`). Among the signals, `focus_or_ime_changed` is an **edge**
(focus/IME session moved since the last tick), not a level: it forces one frame per transition but,
unlike every other field, does not also disqualify pacing, so a steady focus session can still
throttle to a paced loop's cadence (a blinking caret, say). The convention behind the rest
(`docs/CODE_STANDARDS.md`): **a signal with no precise source defaults to must-run** — over-running
wastes a frame; over-skipping drops real work.

Precision worth keeping: **both** platforms gate whole frames identically, and inside a
`Run` both skip the layout pass unless `needs_layout || force_layout` (the `needs_layout`
and `force_layout` lines of each shell's `app/frame.rs`). Don't conflate the two skips: the gate decides whether a frame
runs at all, the layout skip decides whether a running frame lays out.

## Experiments

### 7.1 — Watch the gate think (device)

```bash
cd examples/huddle
frust run -d <device-id> --define FRUST_TRACE=1 --define FRUST_NO_RENDER_THREAD=1
```

A phone has no host environment, so the dials are compile-time `--define`s here (a host
`FRUST_TRACE=1` in front of `frust run` never reaches the app). Leave the app idle: the periodic
`frust-perf frame` summaries show `skipped=` climbing — those are gate `Skip`s counted by `FrameStats`.
`FRUST_NO_RENDER_THREAD=1` is needed for that: in the default render-thread split a `Skip` sends
nothing to the render thread, which is the only perf emitter, so `skipped=` stays 0 there
(`record_skip` is a no-op in the split). `--profile` injects `FRUST_TRACE=1` but not this define.
Interact: skips pause (input, capture, animations all force `Run`). Now the
control run:

```bash
frust run -d <device-id> --define FRUST_TRACE=1 --define FRUST_NO_RENDER_THREAD=1 \
  --define FRUST_NO_FRAME_GATE=1
```

Every tick runs. Compare idle `total_p50_ms` and skipped counts between the
two runs — you're measuring what the gate saves. (This is also the first
diagnostic dial for any "UI stuck on mobile" report: if the bug vanishes
under `FRUST_NO_FRAME_GATE=1`, some `FrameInputs` signal is under-reporting.)

### 7.2 — Starve the gate on purpose (the untracked-read trap)

The nastiest real bug class this gate creates: a signal read via
`get_untracked()` inside `build` never subscribes, so a later write never
sets `signals_dirty`, so the gate happily skips forever — a *frozen UI*,
not a stale value. Reproduce it in a scratch huddle/`frust_bench` component:
change one `get()` powering visible text to `get_untracked()`, run on
device, trigger the write from a timer. The UI updates only when you touch
the screen (input forces a `Run`). Revert, and you'll never mis-diagnose
this again. Desktop note: the same bug manifests there too (no redraw
requested) — the mobile gate just makes it stark.

### 7.3 — Feel the resampler

`PointerResampler` interpolates buffered touch moves to the frame boundary
(Down/Up/Cancel pass through losslessly). On a 120Hz-capable device, scroll
a huddle list normally, then with the kill switch:

```bash
frust run -d <device-id> --define FRUST_NO_RESAMPLE=1
```

Judder during slow drags is the raw, off-phase touch delivery the resampler
exists to hide. Then read `PointerResampler` in `resample.rs` — it's pure logic, fully
unit-tested on desktop.

### 7.4 — Trace one frame across the FFI

Pick Android. Read, in order, with the files open side by side:
the Kotlin `Choreographer.FrameCallback` in `FrustSurfaceView.kt`
(`crates/frust-shell-android/platform/android/frust-embedding/src/main/kotlin/dev/frust/`) →
`native_on_frame` (`jni_glue.rs`) → `AndroidAppHandle::frame` (`app/frame.rs`) → the gate
(`decide_paced`) → pointer resampling → rebuild → conditional layout → paint → encode/present
(`submit_frame`). It's the same chapter-3 loop wearing a JNI coat — the type-erased `AppTree`
(`app_tree.rs`) is what lets one exported symbol drive *your* `State` type.

## What to notice before moving on

- `FrameStats.skipped` ties the gate to chapter 8's measurements on the inline path
  (`FRUST_NO_RENDER_THREAD=1`): there skips are *recorded*, so idle numbers reflect gate behavior.
  In the default render-thread split a skip never reaches the render thread's `FrameStats`, so
  `skipped=` stays 0.
- The theme/inset contracts (`ChangeFlags::LAYOUT` forced on theme/inset change) exist precisely so
  Android's layout-skip can be aggressive without going stale.
