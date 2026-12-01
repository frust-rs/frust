# Input Routing: Events, Touch, Modifiers, Key Release, File Drop, Cursor

How every shell routes pointer, touch, wheel, modifier and key-release input into the framework,
plus desktop file drop and the cursor.

Owning crates: `frust-shell-common`, `frust-shell-desktop`, `frust-shell-android`,
`frust-shell-ios`, `frust-shell-web`

Read when: changing the reactive-owner event wrap, touch slot numbering, wheel-to-scale mapping,
`set_modifiers`, `KeyUp` pairing, `FileDrop` or `sync_cursor`.

## Data Flow

### Cross-cutting host signals

- **Event pass under root owner:** every shell routes input through `AppTree::event` inside a
  reactive `Owner.with` wrap (`frust-reactive`, a leaf, cannot wrap itself), so handlers see
  root-level contexts (`Theme`, `WindowMetrics`, root-component `init`-installed values) and,
  through `ComponentWidget::event`, their component's (see
  [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)). The pass is deliberately **not tracked** —
  entering a tracked scope resets dependencies and clears the dirty flag, which would unsubscribe
  the frame loop from pending wakes. Desktop forwards the secondary mouse button as
  `PointerButton::Secondary` through a delivery-latched gate — an Up dispatches iff its Down did —
  guaranteeing every Down/Up pair reaches `AppTree` paired even under pointer capture.
- **Event time:** each shell reports its clock to the root with `AppTree::advance_input_time`, so
  `EventCtx::input_time` is current even when no paint ran since the last event. Desktop and web
  stamp at the top of dispatch (web also in deliver) from the shell epoch; Android and iOS advance
  in `frame()` before the resampler drain. A mobile direct delivery (touch with the resampler off,
  hardware keys, IME, edit commands) reads the last paint's clock.
- **Touch contacts and resampling:** each mobile shell maps its platform's per-finger id onto a
  gesture-local `PointerId` slot (a gesture's first contact is always slot `0`) and delivers every
  contact as `InputEvent::PointerContact`, direct or `PointerResampler`-buffered (a
  `RawPointerSample` carries the same `pointer_id`; one resampler lane per contact). Every shell
  uses the same **lowest-currently-free-slot** rule — taken on `Down`, freed on `Up`/`Cancel`, never
  renumbering a live slot — implemented independently by Android's `TouchSlotMap`
  (`frust-shell-android::ffi_support`), iOS `FrustView`'s `freeSlots` and the web `TouchTracker`'s
  `free_slots`. Entries: `nativeOnTouch` (Android), `frust_dispatch_touch` (iOS); web has no
  resampler.
- **Desktop scale gestures:** ctrl+wheel (Linux/Windows) or ⌘+wheel (macOS) maps to
  `InputEvent::Scale` at the cursor, `scale_delta = exp(WHEEL_SCALE_RATE_PER_LINE × lines)` (0.1,
  ~10% per notch), so a widget never sees that chord as `Scroll`; a plain, Alt or Shift wheel stays
  `Scroll`. Winit's `PinchGesture` (macOS only at this pin) maps to the same stream with
  `scale_delta = 1.0 + delta`; see `desktop-pinch-linux-windows-unavailable` in
  [LIMITATIONS.md](../LIMITATIONS.md).
- **Modifiers:** desktop and web push the chord to the root on every `ModifiersChanged`
  (`RenderRoot::set_modifiers`, read as `EventCtx::modifiers`) and clear it on window focus loss;
  the mobile shells push it with each hardware key and, when it changed, ahead of a touch (so a
  Shift- or Command-tap reads it), and reset it on a key cancel. Regaining focus pushes nothing, so
  a modifier still down on return reads as not held until the OS reports a change (seen on macOS
  after a Cmd-Tab round trip). macOS itself turns a Shift plus notch wheel horizontal (`Lines(n, 0)`
  with Shift held); a Shift pixel scroll is not swapped.
- **Key release:** every shell records each delivered press's logical key under its physical key
  (`pressed_keys`; on mobile the Android key code or HID usage) and sends `InputEvent::KeyUp` with
  that key when the same physical key lifts, so a release names the key that went down whatever its
  own text says; a release with no recorded press (unmapped, composing-suppressed, pressed before
  focus, kept by the platform) sends nothing. Window focus loss forgets the pairings and calls
  `RenderRoot::cancel_held_keys`; web does so on the window `blur` and on page hide, not on the
  canvas's `Focused(false)`, which fires whenever the IME overlay takes DOM focus while typing
  continues. Safari and UIKit may send no release for a key pressed under Meta, so on a Meta lift
  web and iOS release every key still recorded under it: late, never lost (macOS desktop sends it
  while Cmd is still held). A source with no release path sends the press then its release at once:
  the Android and iOS soft-keyboard action (Enter), web's DOM-carried keys and devtools-injected
  text.

- **Desktop file drop:** winit's `HoveredFile`/`DroppedFile`/`HoveredFileCancelled` events map onto
  `InputEvent::FileDrop`'s three `FileDropPhase`s. Files arrive one event each with no "that's
  everything" signal, so only a hover's first arrival dispatches (`Hover`, empty `paths`) and a
  `FileDropAccumulator` batches one drop's files into a single `Drop`. `position` is the last known
  cursor position (a `FileHoverLatch` re-dispatches `Hover` on each `CursorMoved`);
  `HoveredFileCancelled`, `CursorLeft` and any real mouse button each unlatch and dispatch one
  `Cancel` (`CursorLeft` then clears hover, see Cursor).

- **Cursor:** desktop and web read `RenderRoot::cursor()` after every dispatch (`sync_cursor`,
  beside `sync_ime`) and push it through winit's `Window::set_cursor` (web: the canvas's CSS
  `cursor`) only on change, `winit_cursor_for` mapping each shape; mobile never reads it. On
  `CursorLeft` (web: a non-touch canvas `pointerout`) both call `RenderRoot::pointer_left`, re-sync
  the cursor and redraw if a hover ended. See [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)'s
  Hover and Cursor section.
