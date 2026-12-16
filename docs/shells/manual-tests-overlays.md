# Overlay Manual Tests: Android and Apple

Device gates for the overlay hosts on the native-widgets demo's `sandwich` page, on Android and on
macOS and iOS.

Owning crates: `frust-shell-android`, `frust-shell-ios`, `frust-shell-macos`, `frust-shell-common`

Read when: verifying an overlay host change, `FRUST_OVERLAYS`, or the surface-mode forcing extra.

## Overlay and surface-mode manual test (Android)

A device gate for the overlay host ([native-view-hosting.md](native-view-hosting.md) §
Native-view hosting) on `examples/native-widgets-demo`'s `sandwich` page. Overlays need the opaque
(Mode A) surface and `FRUST_OVERLAYS` (default off; knob table in
[DEVELOPMENT.md](../DEVELOPMENT.md)): build with `frust run -d <device> --define FRUST_OVERLAYS=1`,
then open the page. A **debuggable** build accepts the boolean intent extra
`dev.frust.translucentSurface` to force the surface mode for one launch; the mode latches
process-wide at the first surface, so force-stop between modes:

```bash
adb shell am force-stop it.f0x.native_widgets_demo
adb shell am start -a android.intent.action.VIEW -d native-widgets-demo://section/sandwich \
  --ez dev.frust.translucentSurface false it.f0x.native_widgets_demo
```

Run it with `false` (Mode A: overlays show the popover and badge over the native views) and, after a
force-stop, with `true` (Mode B: the overlay ops are ignored and the main surface shows the same
content). The "Interleaved" checkbox shows the known limit (`android-overlays-cover-later-slots`).
Device outcome (Pixel 5, Android 14; OnePlus 9, Android 15): the overlay, rotation and Mode B legs
pass, an overlay is repainted within one frame of a slot remount or background-to-foreground, and
rapid toggles leave no overlay `SurfaceView` behind.

## Apple overlay manual test (macOS + iOS)

The Apple overlay hosts ([native-view-hosting.md](native-view-hosting.md) § Native-view hosting)
on `examples/native-widgets-demo`'s `sandwich` page, behind `FRUST_OVERLAYS` (default off). Perf
lines below need a `perf-trace` build plus `FRUST_TRACE=1`.

```bash
# macOS (run inside examples/native-widgets-demo):
env -u DYLD_LIBRARY_PATH FRUST_OVERLAYS=1 FRUST_DEMO_SECTION=sandwich cargo run
# iPhone: build with the knob, launch with FRUST_DEMO_OPAQUE=1, open the page by deep link:
frust build ios --profile --define FRUST_OVERLAYS=1
#   native-widgets-demo://section/sandwich
# Simulator: set the knobs through simctl's child environment:
SIMCTL_CHILD_FRUST_DEMO_OPAQUE=1 SIMCTL_CHILD_FRUST_OVERLAYS=1
```

Overlays are Mode A only; the demo's `FRUST_DEMO_OPAQUE` selects the opaque surface on iOS. The
frust card must sit above the native controls it overlaps and, under "Interleaved", below the later
native slider. Toggling it, backgrounding and returning, and rotating must all settle with no
further input. The proving log lines: `overlay surfaces on (one per differ cut, Mode A)`, `overlay N
view above slot S`, `first segmented frame submitted/presented: main + K overlay(s)`, `frust-overlay
skew frames=120 … armed=`, `frust-overlay cost overlay=N gpu_prepass_us=… gpu_main_us=…`, `overlay N refused …` and
`content kept on main …`. Outcome: iPhone SE and iOS Simulator pass with 0 uncaptured wgpu errors in
Mode A and Mode B; macOS passes in both paint orders (a withdraw can stall the UI thread up to 2 s).
