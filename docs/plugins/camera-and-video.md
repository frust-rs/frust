# Camera and Video Player

The camera capability and the video player, both publishing into native platform-view slots and the
texture bus.

Owning crates: `frust-camera`, `frust-video-player`, `frust-plugin` (texture mailbox)

Read when: changing camera capture, the barcode decoder, video playback, texture frames or the
session lifetime contract.

## Overview

`video-player` plays a local file, a bundled asset, or an `http(s)` URL — progressive download or
HLS — over Media3 ExoPlayer on Android and AVPlayer on iOS *and* macOS, publishing its picture into
a native platform-view slot rather than painting a frame itself.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/camera` | Camera capability (permission, still capture, image stream, barcode/QR decode, torch) over CameraX (Android) or AVFoundation (Apple); preview surfaces as a native platform-view slot, or opt-in as a texture (`preview_texture`; Android producer = a second RGBA_8888 `ImageAnalysis`, CPU copy only; Apple producer = a second 32BGRA `AVCaptureVideoDataOutput` with late frames dropped, handed on as a zero-copy `CVPixelBuffer` when the importer is installed, rotated upright and front-mirrored on iOS but neither on macOS; a device may refuse the second output while an image stream runs, leaving the mailbox empty) |
| `plugins/video-player` | Video playback (file, bundled-asset, `http(s)` and HLS sources; play/pause/seek/rate/volume/loop; lifecycle state and events) over Media3 ExoPlayer on Android or AVPlayer on iOS and macOS; the picture is a native platform-view slot (`VideoOutput::NativeView`, the default) or opt-in `VideoOutput::Texture` frames the scene paints: on Android a GLES copy on its own GL thread writes each decoded frame into an RGBA_8888 `ImageReader`, handed on as a zero-copy `AHardwareBuffer` when the importer is installed and API ≥ 29, else a CPU copy; on iOS and macOS an `AVPlayerItemVideoOutput` (32BGRA, IOSurface-backed) polled by a dispatch timer on the session's queue, handed on as a zero-copy `CVPixelBuffer` when the importer is installed, else a CPU swizzle copy (the Info log names the path); web has no texture producer |

## Layer Dependencies

`video-player` likewise needs no `frust-paths`, depending on `frust-plugin` plus FFI crates alone:
`jni` on Android; on `target_vendor = "apple"` the `objc2` family serving one AVFoundation session
on iOS and macOS alike, narrowed per OS by `objc2-ui-kit` plus `objc2-avf-audio` on iOS (the hosting
`UIView` and the playback audio-session category) and `objc2-app-kit` on macOS (the hosting
`NSView`). Its app-facing half rides the same default-on `frust-api` feature `i18n` uses, and
`camera` now does too (gating its optional facade dependency; `--no-default-features` still builds
on `frust-plugin` plus FFI only). Both bridge the texture bus in that facade half: the plugin owns a
`TextureSink`, registers a source through `frust::texture` (which re-exports `frust-render` items
only), and pulls from the sink — `frust-plugin` stays a leaf and the facade never names a plugin. A
producer builds its frames through `TextureFrame::new`/`rgba8` and `on_release`, and its handles
through the unsafe `NativeHandle::new`, keeping its own reference until the release callback runs. A
bridge installs `frust::texture::request_frame` as the sink's waker (`TextureSink::set_waker`) only
while its source is registered and clears it when the registration drops, one sink per registration,
so a push into an unshown sink wakes nothing. Only the bridge's one unsafe block splits a frame
(`into_parts`), after checking the format and running the guarded `release` on a mismatch; a
producer never splits its own frame. Release callbacks must not panic and must not assume an
attached JVM thread: a Java-touching release uses the scoped attach
(`frust_plugin::android::with_jni_env`).

## Data Flow

- Camera preview mounts as a native-sibling compositing slot via `frust::platform_view` — the core
  render pipeline paints nothing for it (see [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)) —
  while the underlying camera session's lifetime is independent of any single preview slot.
- The camera plugin's barcode/QR decoder runs Rust-side, synchronously inside the image-stream
  callback on the plugin-owned thread (never the UI thread) — the same lossy-latest backpressure
  that governs a raw image stream self-regulates decode cost. `rqrr` is the private v1 engine behind
  an internal, swappable decode-engine seam. Torch control is session-level state, independent of
  any stream, and dies with session close.

- `video-player` is the tier's non-blocking counterexample: `VideoPlayer::open` and every control
  method is a fire-and-forget command posted at the platform player from whatever thread asks — no
  `spawn_blocking` pairing and no UI-thread guard anywhere. Outcomes come back the other way on the
  platform **main thread**, into a lock-free snapshot and then the session's single listener: the
  sanctioned alternative to `iap`'s plugin-owned event-delivery thread, available because both
  backends already report on that thread, and the reason the plugin's reactive half writes an
  `RwSignal` straight from a listener. A listener may only write — a control call from inside a
  delivery is refused as `VideoError::Reentrant` rather than re-entering the backend mid-event.
- A video session's lifetime is independent of the slot showing its picture, the same A6 contract
  `camera`'s preview holds: a slot scrolled away and back reattaches to the same player, and only
  closing (or dropping) the session releases it.

- Both Apple view factories are Rust `define_class!` Objective-C classes registering themselves on
  the first `open` — no Swift package and no C export, each reaching its player through a
  crate-private accessor rather than an FFI symbol; on macOS the registration goes into
  `frust-plugin`'s desktop registry, which is where the shell resolves it. Android's factory is
  Kotlin inside the plugin's own Gradle module, resolved by the embedding by class name.

## Key Types

| Type | Purpose |
|------|---------|
| `Camera` / `CameraSession` / `CameraError` / `ImageFrame` / `ImagePlane` | Camera entry point, an open session handle, its error enum (including `StreamBusy`, raised when the raw image stream and the barcode stream contend for the session's single stream claim, and, on Android only, `CaptureInFlight`, raised for a second `take_picture` while an earlier one waits), and the per-frame image-stream payload types |
| `Barcode` / `BarcodeFormat` / `DetectionPolicy` | A decoded barcode/QR result; its symbology enum (`#[non_exhaustive]`, QR-only in v1); the emit-timing policy (`NoDuplicates`/`Throttled`/`Unrestricted`) for `CameraSession::start_barcode_stream` |
| `VideoPlayer` / `PlayerSession` / `VideoSource` / `PlaybackState` / `PlayerEvent` / `VideoError` / `VideoPlayerHandle` | The video entry point (opens sessions, never blocks); the open session carrying the controls, a lock-free snapshot, the one-listener registration, and the `view_type`/`params_json` its native view attaches through; the file/bundled-asset/URL source enum; the frozen seven-state lifecycle; the listener's event enum; the typed error enum (`NotSupported`, `Reentrant`, `Closed`, and the host-reported failures); and the reactive handle pairing a session with the five tracked signals a `build` reads |
