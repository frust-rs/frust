# Limitations: Camera, barcode, video and desktop platform views

The camera, barcode and video plugins and hosted platform views on desktop.

### `cam-gesture-onset-lead` — platform view leads at the start of a scroll (Android)

**Observed**: over roughly the first 10 display frames (~85 ms at 120 Hz) of
a scroll gesture, a hosted platform view visibly leads frust-painted content
by ~2-3 frames. Steady state (frame 11 onward) is 0 — this is an onset-only
effect.

**Applies to**: Android, a platform view hosted inside a scrolling container
(e.g. the camera preview inside playground's `ScrollView`); measured on
a Xiaomi 12. Does not apply in texture mode: the camera's texture preview is scene content, not a hosted view.

**Why not fixed**: the shape-aware sync tail's regime detector keys off an
acquire-wait EWMA that cannot rise until the GPU queue actually builds under
fresh load — so shortening the confirm window or pre-seeding the depth (the
two cheaper ladder rungs) measurably do **not** shorten onset: an A/B showed
no resolved improvement (bootstrap difference +0.43 frames, 95% CI
[-0.56, +1.46], spanning zero). The one remaining lever — a gesture-primed
arm that speculatively latches the regime on touch-down via a new
Kotlin→Rust signal — is more invasive and awaits a ruling; it is not
automatic.

**Evidence**: on-device A/B measurement (Android, Xiaomi 12) — see Why not fixed
above for the result.

### `cam-tail-p90-residual` — shape-aware sync tail does not clear its own bar (Android)

**Observed**: with the shape-aware sync tail active, the Xiaomi 12's steady-state
platform-view lead has a p90 of 1.78-1.98 display frames (~15-17 ms) against
a ≤0.25-frame p90 target that it does not clear. Median lead is 0 at every
measured velocity and overshoot is 0 everywhere.

**Applies to**: Android, acquire-bound devices in the same class as the Xiaomi 12
(the regime the tail activates for at all).

**Why accepted**: strictly better than the gate-only control on the same
device/session (p90 4.8-4.9 frames), zero overshoot at every velocity.
Accepted by the maintainers on 2026-07-26 partly because a camera preview is expected to
be placed on a static surface rather than inside a scroll view, which makes
this residual unobservable for that use case — but the sync machinery itself
stays load-bearing regardless: playground's own camera page deliberately
scrolls the slot to exercise the dispose/revive cycle, and `platform_views`
remains a scrolling Mode B testbed.

**Evidence**: on-device measurement (Xiaomi 12); closed and accepted per the maintainers'
ruling above.

### `cam-single-capture-in-flight` — a second concurrent capture times out (Android)

**Observed**: calling `take_picture` a second time on the same session while
an earlier call is still in flight (e.g. a double-tap on a capture button)
makes the **first** call time out at its 15 s deadline and report failure —
even though its photo may already have been written to disk. The second call
proceeds normally.

**Applies to**: Android only. Apple is immune — each capture is bound to its
own delegate and reply channel, so a second call cannot collide with the
first.

**Why not fixed**: deferred by an explicit maintainer ruling, not by oversight. Two fixes are on the table but the choice between them
is a contract decision, not a cleanup: (a) `take_picture` typed-refuses a
call while one is already in flight on the same session, or (b) an app
disables its capture control while a request is outstanding, leaving the
crate itself permissive.

**Evidence**: on-device reproduction (Android); deferral ruling recorded
above.

### `cam-bgra-apple-only` — `ImageFormat::Bgra` is refused on Android

**Observed**: requesting the image stream with `ImageFormat::Bgra` on
Android returns a typed error instead of frames.

**Applies to**: Android. CameraX's only packed-32-bit `ImageAnalysis` output
is `RGBA_8888` — there is no zero-copy BGRA buffer to hand over, and neither
mislabelling RGBA as BGRA nor a per-frame swizzle in the zero-copy path was
acceptable.

**Why accepted**: `Yuv420` is the format that actually exists zero-copy on
both platforms and is the cross-platform choice for an app that must run on
both; Flutter's own `camera` plugin draws the identical line (`bgra8888` is
iOS-only there too). `Bgra` remains available and works correctly on Apple.

**Evidence**: CameraX capability survey (Android); crate rustdoc/README
caveats.

### `barcode-qr-only-v1` — the barcode decoder decodes QR only

**Observed**: `frust_camera::barcode`'s public API is formats-general —
`BarcodeFormat` is `#[non_exhaustive]` and `Barcode`/`decode_luma`/
`decode_frame` all take a symbology filter — but the v1 engine behind that
API (`rqrr`, a pure-Rust QR detector/decoder) only ever produces
`BarcodeFormat::QrCode`. A white-on-black (inverted-contrast) QR code goes
undecoded: `rqrr` inherits this from its `quirc` lineage, the same
detector family MLKit's own barcode scanning draws its line at too.

**Applies to**: every platform this crate targets (the decoder is
platform-independent) — any app relying on a non-QR symbology, or on an
inverted-contrast QR code, gets an empty detection list rather than an
error.

**Why accepted**: the engine seam (`barcode::engine::BarcodeEngine`) is
private and swappable by design — a later engine adds symbology coverage
without changing `decode_luma`/`decode_frame`'s public signatures. Widening
past QR was deliberately deferred to a real second engine rather than
speculatively enumerating a wider `BarcodeFormat` vocabulary ahead of one.
A 1D symbology would also need live rotation tracking: QR is rotation-invariant,
but the Apple backend pins its stream to portrait 90°.

**Evidence**: `plugins/camera/src/barcode/engine.rs` (the private
`RqrrEngine`, `rqrr` the sole v1 implementation); `rqrr`'s own
`quirc`-derived detection algorithm; `plugins/camera/src/apple.rs`
(`STREAM_ROTATION_DEGREES`, hardcoded 90°).

### `barcode-analysis-resolution-unpinned` — Android barcode decode runs at whatever resolution CameraX's analysis stream picks

**Observed**: `CameraSession::start_barcode_stream` shares
`start_image_stream`'s underlying Android image stream, and that stream's
`openCamera(int lensFacing)` JNI contract carries no resolution parameter
(see `cam-bgra-apple-only` above, and `AndroidSession::open`'s own doc) — a
barcode decode on Android therefore runs against whatever `ImageAnalysis`
resolution CameraX's own default selection strategy picks, with no way for
an app to request a specific analysis resolution for detection accuracy or
decode cost.

**Applies to**: Android only. iOS's stream honors `Resolution` via
`AVCaptureSessionPreset`/`AVCaptureSession` config, so this is an
Android-specific gap in the same frozen-contract neighborhood as
`cam-bgra-apple-only`.

**Why accepted**: the `openCamera` JNI contract is a frozen v1 surface (see
the module doc's *Backends*); threading a resolution parameter through it is
a contract change, not a barcode-specific fix, and was out of scope for the
barcode feature itself.

**Evidence**: `plugins/camera/src/android.rs`'s `AndroidSession::open`
(`resolution` accepted and not forwarded — "the frozen `openCamera(int
lensFacing)` contract carries no resolution parameter").

### `video-texture-android-gles-copy` — Android video texture mode copies through GLES

**Observed**: hardware decoders emit YUV and the importer is RGBA8-only, so a `VideoOutput::Texture`
session renders into a `SurfaceTexture` and a GLES2 copy on its own GL thread writes each frame into
an RGBA_8888 `ImageReader` (about 1.05 ms per 1080p frame measured on the host; device unmeasured).
The frame then travels as a zero-copy `AHardwareBuffer` when the importer is installed and API is 29
or later, else as a CPU copy.

**Applies to**: Android apps opting into `VideoOutput::Texture`; the native-view output (the
default) is unaffected.

**Why accepted**: sampling the decoder's YUV buffer directly needs a YUV import path the bus does not
have; the copy keeps the importer simple.

**Trigger for removal**: a YUV (external-format) import path.

**Evidence**: `plugins/video-player/src/android.rs`; `plugins/video-player/README.md`.

### `camera-texture-cpu-copy-only` — camera preview textures are CPU-copied

**Observed**: `preview_texture` on Android runs a second RGBA_8888 `ImageAnalysis` and copies each
frame to the CPU; there is no zero-copy path (Pixel 5: p50 13 ms, 94 of 120 frames over 16.7 ms).
Holding analysis images while the bus retires them would stall the analysis, so the zero-copy
hand-off is not used. The Apple producer is zero-copy (a second 32BGRA video data output, 20-24 fps
on an iPhone SE); a device may refuse that second output while an image stream runs, which is
logged and leaves the mailbox empty.

**Applies to**: Android apps opting into the camera's texture preview; the native preview (default)
is unaffected.

**Why accepted**: the CPU copy is the safe producer until the analysis pipeline can lend images
without stalling.

**Trigger for removal**: a camera producer that lends hardware buffers without stalling analysis.

**Evidence**: `plugins/camera/src/android.rs`, `texture.rs`.

### `video-mkv-webm-apple-unsupported` — Matroska/WebM plays on Android and not on Apple

**Observed**: `frust-video-player` forwards a source to the platform player
and reports what that player answers, so container/codec coverage is the
platform's, not the plugin's. Media3's ExoPlayer extractor set covers
Matroska/WebM (and the VP8/VP9 codecs usually inside them); AVFoundation's
does not, so the same `.mkv`/`.webm` source that plays on Android publishes
`VideoError::UnsupportedSource` on iOS and macOS (AVFoundation's "Cannot Open", code -11828). HLS runs the other way at the
artifact level: it is native on Apple and needs Android's separately
declared `media3-exoplayer-hls` artifact on the runtime classpath.

**Applies to**: iOS and macOS. The asymmetry is AVFoundation's own supported
format set, not something this plugin gates.

**Why accepted**: the alternative is bundling a software decoder (a very
large dependency, a battery cost, and no hardware path) or silently
transcoding — neither is a plugin-tier decision. MP4/H.264 and HLS are the
intersection that plays everywhere; an app targeting both platforms should
ship that and treat an `UnsupportedSource` error as a per-platform answer.

**Evidence**: platform format-matrix survey (Media3's extractor set vs
AVFoundation's); the crate's own `Backends`/format-asymmetry note. Seen on
hardware (2026-11-28, iPhone 13 mini on iOS 27.2 and a Mac on macOS 27.2.1,
the playground Video page at `7b299d189` with its two URL sources pointed at
an https `.webm` and an https `.mkv` for the run): both sources end in
`State: Error` with the message above, on both systems. The Android half
(that the same files play) was not run. See also
`video-web-windows-linux-unavailable-v1` below.

### `video-web-windows-linux-unavailable-v1` — no video backend on the web, Windows, or Linux

**Observed**: `VideoPlayer::open` reports `VideoError::NotSupported` on every
target that is not Android, iOS, or macOS — Windows and Linux desktop and
`wasm32` included. It fails soft (never a panic), so an app can hide the
control and degrade rather than crash, and `VIEW_TYPE` is the empty string
there, reserving no platform-view slot.

**Applies to**: Windows, Linux, and the browser tier. Not uniform in nature:
Windows and Linux have real system players a future backend could reach
(Media Foundation, GStreamer), so those are **deferrals** on mobile-first v1
scope, the shape `iap-desktop-unavailable-v1` records. The browser is a
different gap entirely — the whole platform-view mechanism is absent there
(`web-no-plugins-native-widgets-platform-views-v1`), so a web backend would
need a `<video>` element composited against the canvas, not just a session
backend. Texture mode has producers on Android, iOS, and macOS only, so
Windows, Linux, and the browser have none either.

**Why accepted**: mobile-first v1 scope plus one real desktop host (macOS)
to prove the desktop platform-view path. The unsupported arm is a
dependency-free module, not a stub around an unfinished backend, so a
Linux/Windows preview build runs its real code path and simply gets a typed
refusal.

**Evidence**: the crate's target-gated backend selection and its
`unsupported` module; `cargo check` on each target. No device run is owed
here — there is nothing to run.

### `video-no-auto-pause-in-background` — playback keeps running when the app backgrounds

**Observed**: sending an app to the background does not pause a video
session on any platform. Audio keeps playing; on returning, playback has
advanced.

**Applies to**: Android, iOS, and macOS alike. Neither host registers a
lifecycle observer of its own — Android's host explicitly registers no
`ActivityLifecycleCallbacks`, and the Apple backend hooks no
`UIApplication`/`NSApplication` notification.

**Why accepted**: audio-only continuation is a legitimate app choice (a
podcast-style player wants exactly this), and the plugin has no way to tell
that intent from an app that wants a hard pause. The API an app needs is
already there and non-blocking: call `pause`/`play` from your own lifecycle
handling. Whether the default should flip — and whether a background-audio
mode belongs in `PlayerOptions` — is an open ruling;
until it is decided the behaviour stays
uniform across the three platforms rather than differing per host.

**Evidence**: the Android host's own contract note and the absence of any
lifecycle observer in either backend. Not yet exercised on hardware.

### `desktop-platform-view-mode-a-only` — a desktop hosted view is opaque, captures its own input, and has no Mode B

**Observed**: on macOS a platform-view slot hosts a native `NSView` above
the window's content view. Anything frust paints *under* that slot is
covered rather than blended, so chrome stacked over a hosted view (a
transport bar over a video, say) is invisible; and every pointer, wheel and
scroll event inside the view's bounds is consumed by the native view, so a
frust scroll view underneath it never sees them — scrolling with the pointer
over a video does not scroll the page.

**Applies to**: every desktop host. macOS is the only one with an
implementation at all; Windows and Linux have no platform-view host, so a
slot there hosts nothing. On macOS, frust paint above a hosted view is possible
behind `FRUST_OVERLAYS` (default off): an overlay `CAMetalLayer` view sits above
its slot (both paint orders verified on macOS), while input stays with
the native view. Does not apply in texture mode, where frames are scene content frust draws and layers freely.

**Why accepted**: Mode A (composite an opaque native sibling above the
surface) is the whole desktop v1 contract — no translucent window, no
punched hole, no input forwarding. Mode B on the desktop would need a
translucent swapchain plus per-host z-order and hit-test plumbing, which is
a future plan rather than a missing line: the shield-rect channel the differ
already carries is passed empty here, and that is the single place input
forwarding would attach. With the macOS overlay knob off the rule for callers
is the one the plugin READMEs state — put controls **beside** the picture,
never on top of it (`docs/CODE_STANDARDS.md`'s Platform-View Conventions).

**Evidence**: the macOS host's own z-order strategy (`addSubview:positioned:
relativeTo:` above winit's content view, nothing made translucent anywhere)
and the desktop host passing no shield rects. Runtime confirmation on a Mac
is owed with the video-player device gate. macOS native-widgets demo gate
(2026-10-01, macOS 27.0 on an Apple M4, debug build 2b3ae58b, human-observed):
confirmed as documented — with the pointer over a native control the page does
not scroll, and a frust overlay painted over a native control is covered.

### `desktop-platform-view-frame-lead` — a desktop hosted view can lead its frust surroundings by one frame

**Observed**: the desktop shell applies a platform-view command batch on the
UI thread immediately after the scene it describes is submitted, i.e. before
that scene is presented. A hosted view therefore reaches its new geometry up
to one display frame ahead of the frust content it is pinned to — visible as
a hosted view leading its surroundings while a scroll or resize animates,
and invisible while it is static.

**Applies to**: macOS (the only desktop host with a platform-view
implementation). Both mobile shells are unaffected: they gate their release
on a presented frame id through `FramePairing`. Does not apply in texture mode: texture frames are scene content and have no platform-view lead.

**Why accepted**: the lead is bounded at ≤1 frame by construction — the
batch always describes the very scene being submitted, never an older one —
and closing it is not a local change. `FramePairing` needs the id of the
frame the render side actually *presented*, and the desktop frame executor
publishes only a presented-frame **count**, with no id travelling with a
submission; pairing would mean threading a new id channel through the
render split, which is a larger seam than this one.

**Evidence**: the desktop host's own timing contract and the executor's
presented-frame counter. Not yet observed on a running Mac — the desktop
half of the video-player device gate is owed, and that is where it would
first become visible.
