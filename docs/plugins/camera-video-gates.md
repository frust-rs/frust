# Camera and Video-Player Gates

Manual device gates for the camera and video-player plugins.

Owning crates: `frust-camera`, `frust-video-player`

Read when: verifying preview, capture, scanning, playback or the macOS video host on hardware.

## Camera manual test (Android + iOS)

A device gate for `frust-camera` (`plugins/camera`), against an app depending on the plugin per
`plugins/camera/README.md`:

- **Permission + preview:** grant, deny, then re-grant via settings; confirm a live Mode B preview
  inside app chrome in both orientations.
- **Capture + stream:** still capture produces an orientation-correct JPEG; the stream toggle shows
  a live fps readout ([LIMITATIONS.md](../LIMITATIONS.md)'s `cam-bgra-apple-only`).
- **A6 keep-alive:** scroll the preview slot off-screen and back; confirm it resumes without
  reopening the camera.
- **Torch:** toggle on/off on the back lens from playground's camera page; confirm
  `torch_available()` is false on the front lens; confirm torch survives starting/stopping the
  barcode scan strip.
- **Scan:** policy mode detects the dense muxr:// screen-QR once (NoDuplicates), timing mode shows
  decode ms + attempts/s for MEASUREMENTS.md.
- **Add Plugin dialog:** clean scaffold, both platforms build with zero hand edits.

## Video-player manual test (Android + iOS + macOS)

A device gate for `frust-video-player` (`plugins/video-player`), against an app depending on the
plugin per `plugins/video-player/README.md`, with `examples/playground`'s **Video** page as the
vehicle (three sources: an https MP4, an HLS playlist, and the bundled `frust-video-sample.mp4`
asset). Nothing below has been run on hardware yet.

- **Sources, all three platforms:** each source loads, plays, pauses, seeks (scrubber), and reports
  position/duration/video-size; a rate and a volume change take effect; loop restarts instead of
  reporting `Ended`.
- **Fit:** `Contain` letterboxes; `Cover` fills. Confirm on Android whether `Cover` actually crops —
  a `SurfaceView`'s compositor layer was observed on device (camera plugin) to ignore an ancestor's
  clip, in which case `Cover` spills over the surrounding chrome.
- **Slot lifecycle:** scroll the slot off-screen and back, and rotate — the picture reattaches to
  the same session rather than reopening it; closing the session leaves the slot empty, not stale.
- **Audio (iOS):** playback is audible with the ringer switch silenced, and `mix_with_others` ducks
  alongside another app's audio instead of interrupting it.
- **Background:** playback deliberately continues when the app backgrounds — confirm it does, and
  that an app pausing from its own lifecycle works.
- **macOS (`cargo run` from the repo, plus a `frust build macos` bundle):** the `NSView` appears
  above the frust surface and tracks the slot as the window resizes and the page scrolls; controls
  below the slot keep working while the picture is opaque over anything drawn under it; a
  pointer/scroll gesture over the picture does not reach the frust scroll view beneath; closing the
  window removes the hosted view rather than leaking it. An unbundled `cargo run` has no `NSBundle`
  to resolve an asset name against, so the playground's Asset button falls back to a file beside the
  executable — copy the sample clip there first.
- **Overlay chrome (Android/iOS only):** the state chip over the slot is square-cornered on purpose
  — a rounded fill was found to composite incorrectly at a punched-hole edge (an engine-side
  defect). Do not "fix" it to the design system's rounding as part of this gate.
- **Add Plugin dialog:** clean scaffold builds with zero hand edits on both mobile platforms.
