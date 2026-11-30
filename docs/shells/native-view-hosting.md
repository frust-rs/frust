# Native-View Hosting and Overlays

How paint-time platform-view frames become native views on each shell, the surface modes, and the
overlay hosts that paint frust content above a native view.

Owning crates: `frust-shell-common`, `frust-shell-android`, `frust-shell-ios`, `frust-shell-macos`,
`frust-shell-desktop`

Read when: changing the platform-view differ, `OverlayTable`, `FRUST_OVERLAYS`, an overlay host or
Mode A/B behaviour.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-common::platform_view` | Differ turning per-paint platform-view frames into an idempotent create/update/dispose backlog for embedding native views |
| `frust-shell-common::overlay` | The platform-neutral overlay core every overlay host shares: `OverlayTable<L, S>` (per overlay id a layer plus its surface; see Native-view hosting), the `OverlaySwitch` parser for `FRUST_OVERLAYS` (first non-blank source wins: runtime then compile-time `FRUST_OVERLAYS`, then the `FRUST_OVERLAY_SPIKE` alias the same way, so a runtime `FRUST_OVERLAY_SPIKE=0` switches off a baked-in alias), the `FrameRequest` latch, `assemble_overlay_cuts` and the `SkewWindow` present-skew report. Generic over layer and surface, no GPU or platform type, no `unsafe` |

## Data Flow

### Native-view hosting

Paint-time view frames feed the `platform_view` differ, an idempotent create/update/dispose backlog
(plus overlay commands, below). The two mobile shells **poll** it across their FFI boundary and
apply it frame-paired against present, converting each rect to physical px. Desktop has neither
boundary nor poller: ingest after paint, then **push** the batch to
`DesktopExtensions::on_platform_view_commands` after the frame is submitted, acknowledged as the
hook returns, rects in **logical points** (plus the scale factor). A hosted view can lead its
surroundings by **at most one frame** (`desktop-platform-view-frame-lead` in
[LIMITATIONS.md](../LIMITATIONS.md)); pairing would need a presented-frame id the desktop executor
does not publish. A suspend removes every hosted view; every surface bring-up replays `Create` +
`Update` per live slot.

Mode A is an opaque frust surface with hosted views above it (frust content cannot paint over a
view); Mode B is a translucent surface with the views below, hole-punched.

Android never re-parents the `FrustSurfaceView`'s root `FrameLayout` (`surfaceDestroyed` would fire
inside a frame): plugins add siblings in `android.R.id.content` and pad the root (native-widgets
chrome).

| Platform | Mode | Overlays (frust paint above a Mode A view) |
|----------|------|--------------------------------------------|
| macOS | A: plugin `NSView` above winit's content view, nothing forwarded into it, the frust slot behind it covered | shipped behind `FRUST_OVERLAYS` (default off; verified in both paint orders) |
| iOS | A or B per the host's `translucentSurface`; a refused translucent surface degrades to A | shipped behind `FRUST_OVERLAYS` (default off), Mode A only; device-verified |
| Android | A by default, B on host opt-in; a refused translucent surface degrades to A | shipped behind `FRUST_OVERLAYS` (default off; Pixel 5 passed) |
| Windows, Linux, web | none | none |

**One overlay table.** Android, iOS and macOS drive the same `OverlayTable<L, S>`: the render side
takes the live surfaces out for the length of a frame and lands them afterwards, so a withdraw or
layer replacement that meets a surface in flight never blocks. The hand-back is deferred: a layer
comes back only after its surface dropped (the land that drops it), and no UI thread waits for that.
The table gives ordering and leak-freedom, not memory safety (wgpu-hal retains a `CAMetalLayer`
itself; an Android window dies at `surfaceDestroyed` regardless).

**Android overlay host.** `ingest_scene` (the UI thread's call in `app/frame.rs`) cuts the frame's
command list at the visible slots; each cut is an overlay, announced by two JSON ops additive to the
frozen create/update/updateParams/dispose set: `overlay` {overlay, aboveSlot, rect `[x,y,w,h]`
physical px, rangeStart, rangeEnd} and `disposeOverlay` {overlay}. Kotlin `FrustViewHost` stacks one
input-transparent translucent `SurfaceView` above the slot's view (hidden with the slot) — Mode A
only; Mode B acknowledges and ignores the ops. Each view reports through
`nativeOverlaySurfaceChanged`/`nativeOverlaySurfaceDestroyed`, and `nativeOverlayMode` reads the
knob; `media` selects `setZOrderMediaOverlay` (an A/B arm). With the knob **off** (the default) the
frame path is byte-identical. Rust side: the shared table plus host-testable `overlay_state` (wire
helpers stay in `ffi_support`); its `OverlayLedger` pairs cut ranges with the drawn frame id (16
kept). The overlay lock is never held across the main-surface acquire or a present, and
`surfaceDestroyed` never waits: an idle overlay's surface and window are released before it returns,
one out for a frame at that frame's land, so that frame may present into a destroyed window (the
present fails; the table's `ANativeWindow` reference keeps the object valid —
`android-overlay-withdraw-after-return`). The render tail presents main, then overlays; a
`frust-overlay skew` line logs every 120 frames. On-top overlays sit above every native view, so
frust content interleaved between two slots covers the later one
(`android-overlays-cover-later-slots`). **Apple overlay hosts.** The differ, the
`overlay`/`disposeOverlay` ops (byte-identical to Android's) and the `FRUST_OVERLAYS` resolution are
shared; Android's `media` value means plain on. Ranges travel in the frame
(`PaintedScene.overlay_cuts`); overlays present bottom to top after main. Each overlay view sits
directly above its own slot's view, so interleaved content stays under a later native control.
- **iOS:** one `FrustOverlayView` per overlay (own non-opaque `CAMetalLayer`, user interaction off,
  `presentsWithTransaction` mirroring the main layer), Mode A only (Mode B logs and ignores the
  ops), on the render-thread split; the layer is a sublayer of the view, sized on the main thread,
  and the render thread leaves `drawableSize` alone. Four additive C exports (`frust_overlay_mode`,
  `frust_overlay_attach`, `frust_overlay_detach`, `frust_overlay_take_released`, emitted by
  `ios_app!`, declared in `frust_ffi.h`) hand layers across: detach never waits, and `FrustViewHost`
  keeps a detached view hidden until it drains `frust_overlay_take_released`. With present-sync
  armed the UI thread presents the parked frame, main then overlays, inside one `CATransaction`
  (present before poll); otherwise the render thread presents them back to back. The handoff waits
  up to 50 ms for the UI thread, then drops the parked frame before any acquire or resize; surface
  change/create/destroy, self-heal, pause and detach clear it first, and a withdrawn overlay's
  parked present is dropped before its surface. An attached or resized overlay layer requests a
  frame.
- **macOS:** `FrustOverlaySurfaceView` (non-opaque `CAMetalLayer`, `hitTest` nil) is added above its
  slot's view at the command's rect. The seam is `extensions::overlays_enabled()` (macOS only) plus
  the `#[doc(hidden)]` `publish_overlay_layer(id, layer, w, h) -> bool` and
  `withdraw_overlay_layer(id)` (never waits). A withdrawn view is hidden at once and removed on
  `ShellUserEvent::OverlaysReleased` or the next drain; `on_platform_view_commands` may therefore be
  called with an empty batch while releases are pending or after a scale change, and
  `NativeViewOps::sync_overlay_scale` re-applies the backing scale so overlays stay sharp across
  2x/1x moves. The main layer is a sublayer of winit's view, so hosted views and overlays sit above
  it.


Apple limits (full-window overlay per cut, creation-order stacking, a transparent overlay above a
hidden slot) are in [LIMITATIONS.md](../LIMITATIONS.md) § `apple-overlay-limits`.

## Key Types

| Type | Purpose |
|------|---------|
| `PlatformViewState` / `ViewCommand` | Generation-stamped native-sibling create/update/dispose backlog — polled by a mobile shell's embedding module, pushed by the desktop shell to its per-OS host |
