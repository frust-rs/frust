# Native-View Hosting and Overlays

How paint-time platform-view frames become native views on each shell, the surface modes, and the
overlay hosts that paint frust content above a native view.

Owning crates: `frust-shell-common`, `frust-shell-android`, `frust-shell-ios`, `frust-shell-macos`,
`frust-shell-desktop`

Read when: changing the platform-view differ, `OverlayTable`, `FRUST_OVERLAYS`, an overlay host, a
hosted surface or Mode A/B behaviour.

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


### Hosted surfaces

A hosted surface (`frust_core::hosted_surface`, see [overlay-portal.md](../core/overlay-portal.md))
is a subtree a shell presents on a surface it places itself, such as a native sheet; its content is
never drawn on the main surface. `frust-shell-common::hosted_surface` is the shell side. **The
Android and iOS shells implement it** (hosts below); the macOS shell ignores both commands.

- **Commands.** After each painted frame, `PlatformViewState::ingest_hosted_surfaces` diffs the
  records by id into the same backlog: `ViewCommand::HostedSurface` on a new id or a changed size or
  drawability, `ViewCommand::DisposeHostedSurface` once an id is missing. Ids are unique among the
  hosted surfaces and overlays of one render root's thread. A host treats a dispose for an id it
  never saw as a no-op, because compaction can emit one for an id created and disposed inside a
  single window. The path does not read `FRUST_OVERLAYS` and does not depend on `ingest_scene`.
- **Handshake.** For a new id the host places its surface and reports its logical size and
  readiness. `AppTree::hosted_surface_frames` reads the records and `AppTree::report_hosted_surface`
  sets the report. On the render root's thread a report applies at once; any other thread parks it
  in `HostedSurfaceReports::record` for the owning thread to `forward` ahead of its next frame. The
  ordering rule: a newer direct report goes through `HostedSurfaceReports::report_now`, which drops
  an older parked one for the id, so a later `forward` never reapplies stale data. A host MUST
  report again when it receives `ViewCommand::HostedSurface` with size `None` and drawable false for
  an id it already holds: a report lives on the marker, and that command is sent again whenever the
  marker instance (`HostedSurfaceFrame::marker_instance`) for an id changes, so a marker replaced
  under the same id always asks the host again. Core tracks one hosted gesture (a single contact)
  for any capture the subtree takes on a forwarded event (a `Down`, a `Move`, a scroll or a scale
  event). A report that changes size or readiness interrupts it: the gesture's own `Up` or `Cancel`
  is still delivered while the surface is not drawable, and otherwise the subtree receives exactly
  one synthesized `Cancel` before the next positional event, delivered lazily with that event. A
  shell must still deliver `Cancel` for a gesture it abandons without such a report.
- **Draw.** `hosted_draws` copies a frame's drawable scenes for the render thread, where
  `assemble_hosted_draws` pairs them with the live surfaces, ascending by id. A draw with no live
  surface is dropped and a record without a scene draws nothing: neither falls back to the main
  surface. Each scene is drawn whole at origin zero by `OverlaySurface::record_scene` at the device
  pixel ratio.
- **Lifecycle.** A hosted surface is dropped at dispose and rebuilt at the next create; nothing is
  kept across presentations. Each owns one swapchain and one overlay renderer (the
  `HostedSurfaceTable` is an `OverlayTable` of its own, keyed by surface id).
- **Input and accessibility.** `hosted_pointer_event` and `hosted_scroll_event` take surface-local
  positions. `split_hosted_semantics` cuts one semantics tree into a `HostedSemantics`: the main
  surface's tree without any hosted subtree, and one tree per hosted surface (`hosted_nodes`,
  `hosted_subtree_nodes`), node ids unchanged so every host routes actions alike. Text input follows
  the root's single focus session: `HostedSurfaceFrame::holds_focus` and `focused_hosted_surface`
  name the surface whose subtree holds it.
- **Android host.** `FrustViewHost` builds one `FrustHostedSurfaceView` (a translucent
  `SurfaceView`) per hosted id on the command and drops it on the dispose, whatever the overlay
  switch says. A caller such as the native-widgets sheet reaches the host with
  `FrustViewHost.of(activity)`, takes the view with `acquireHostedSurface(id)` (detached from any
  other parent first; `null` before the command has been polled), places it in its own container,
  possibly another window, and hands it back with `releaseHostedSurface(id)`, which cancels an open
  gesture. `hostedSurfaceView(id)` finds a view wherever it sits. The subtree is laid out to the
  view's own surface, which Android destroys and recreates on detach; a gesture in flight is
  cancelled first.
  - *Touch.* The view forwards one contact per gesture (the first pointer) through
    `nativeHostedTouch`, which returns the pass's `scroll_consumed` in physical px, packed as two
    `f32`. The view is a nested-scrolling child, so a parent such as a bottom sheet's behavior
    shares a vertical drag: upward travel is offered to the parent first, downward travel once frust
    has consumed nothing past its touch slop, and frust gets a `Cancel` when the parent takes
    travel. Without a nested parent the drag is frust's alone.
  - *Keyboard.* While `focused_hosted_surface` names a surface, its view is the IME editor (its
    window holds the platform's input focus) and the main surface hands the editor over and back:
    one editor at a time, the previous field's composition dropped. The sheet's presenter
    resizes its dialog to what the soft keyboard leaves. Hardware keys reaching the view go to the
    main surface's key handlers, the same key-first path.
  - *Accessibility.* Each hosted view gets one extra adapter fed its split subtree, with bounds
    offset by the view's screen position; hosted nodes are not offered on the main surface. Actions
    queue into the main adapter's path. The tap a platform `Focus` or an unhandled `Click` falls
    back to on a hosted node is delivered as that surface's own pointer events
    (`crates/frust-core/src/app/semantics.rs`), never as main-surface input.
- **iOS host.** `FrustViewHost` builds one `FrustHostedSurfaceView` per hosted id, holding a
  non-opaque `CAMetalLayer` sublayer, and keeps a registry reachable from Objective-C as
  `+[FrustViewHost acquireHostedSurface:]` and `+[FrustViewHost releaseHostedSurface:]`; the
  native-widgets sheet arm takes the view, places it in its own container and hands it back (a
  release ends an open gesture). Six C exports serve it (`frust_hosted_surface_changed`,
  `frust_hosted_surface_destroyed`, `frust_hosted_take_released`, `frust_dispatch_hosted_touch`,
  `frust_hosted_init_accessibility`, `frust_hosted_drop_accessibility`); the size and withdraw
  exports never touch the handle, and a layer returns through `frust_hosted_take_released`
  once its surface is dropped; a view disposed after that goes at once.
  - *Draw.* Never on the main surface (a draw with no live surface is dropped). Under present-sync
    the hosted presents are parked with the main frame and presented together inside the tick's
    `CATransaction`, so the body moves with the sheet's detent drag; otherwise the render thread
    presents them after the main frame.
  - *Size.* The subtree is laid out to the view's bounds, reported from layout and on every
    window change, less the keyboard's overlap with the view (there is no inset channel). Leaving
    the window withdraws the surface at the end of the main-queue turn unless it is back by then.
  - *Touch.* One contact per gesture (the first) goes through `frust_dispatch_hosted_touch`: it is
    synchronous, never resampled, and writes the pass's consumed scroll as two `f32` out-values
    in points. `FrustHostedDragRecognizer` begins when frust consumed scroll past the slop and
    fails otherwise, so the sheet's own pan takes the drag and UIKit cancels the view's touches.
  - *Keyboard.* The hosted view is never first responder: `FrustView` stays the one text-input
    responder, and the IME JSON carries `hostedSurface` for a focused field inside one (see
    [appearance-and-text-input.md](appearance-and-text-input.md)).
  - *Accessibility.* Each hosted view gets an AccessKit adapter fed its split subtree, frames in
    the view's coordinates; the main view no longer vends those nodes.

Apple limits (full-window overlay per cut, creation-order stacking, a transparent overlay above a
hidden slot) are in [LIMITATIONS.md](../LIMITATIONS.md) § `apple-overlay-limits`.

## Key Types

| Type | Purpose |
|------|---------|
| `PlatformViewState` / `ViewCommand` | Generation-stamped native-sibling create/update/dispose backlog (`ViewCommand::HostedSurface` / `DisposeHostedSurface` carry hosted surfaces) — polled by a mobile shell's embedding module, pushed by the desktop shell to its per-OS host |
