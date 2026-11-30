# Native View Composition: Mode A and Mode B

How hosted native views composite with the frust surface, overlays and shields.

Owning crates: `plugins/native-widgets`, `frust-shell-common`, `frust-shell-macos`

Read when: changing how a native slot composites, overlay cuts, shields or the translucent-surface
refusal.

## Composition

The shell composites hosted views in one of two modes; the table in
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md) § Native-view hosting is canonical for which
platform runs which.

- **Mode B** (translucent surface, views below it; Android/iOS on host opt-in): a slot is only
  visible if the frust surface above it actually resolves translucent. The engine never refuses a
  translucent surface itself (see [RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)), but a
  platform compositor with no translucent alpha mode surfaces as `frust::resolved_surface_mode() ==
  ResolvedSurfaceMode::RefusedTranslucent`, on which every builder renders a frust-drawn placeholder
  (`placeholder` in `api/builders.rs`) instead of an invisible, untappable slot.
- **Mode A** (opaque surface, views above it; macOS always, Android by default): there is no
  translucency concern, but frust content under a slot is covered, never blended. The macOS host
  ignores a slot's `interactive` flag, because AppKit's responder chain delivers pointer, wheel and
  scroll input inside a hosted control's bounds to that control directly
  ([LIMITATIONS.md](../LIMITATIONS.md)'s `desktop-platform-view-mode-a-only`).
- **Overlays:** frust paint recorded *after* a slot's view (a popover, a badge over a native slider)
  cannot show on a Mode A surface, so the differ cuts the frame's commands at each visible slot and
  the host draws each cut onto a translucent surface stacked above that slot's view. The differ
  computes them for every host; Android, iOS and macOS realise them behind `FRUST_OVERLAYS` (default
  off) and Mode B hosts already show that content. The host mechanics are in SHELLS_ARCHITECTURE.md;
  one limit is visible here: an Android on-top overlay sits above every native view, so frust
  content interleaved *between* two slots covers the later slot
  (`android-overlays-cover-later-slots`). The Apple hosts insert each overlay directly above its own
  slot's view, so the same content stays under the later native control. A cut starts one command
  after a leading Mode B hole-punch at the slot's index, so the punch stays on the main surface;
  plain hosting (knob off) emits no rank-only updates; and content an overlay cannot serve
  (retained, external-texture, backdrop blur) stays under the native view
  (`overlay-unservable-content-stays-on-main`).
- **Shields are input-only:** a slot's `shields` list marks where frust content painted over the
  slot keeps winning pointer input; since overlays carry the visual half, shields no longer imply
  anything about paint.
- **The `sandwich` demo page** (deep link `native-widgets-demo://section/sandwich`) puts frust paint
  under and over native views, with an "Interleaved" checkbox that shows the limit above.
