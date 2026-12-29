# Input Routing: Events, Touch, Modifiers, Key Release, File Drop, Cursor

How every shell routes pointer, touch, wheel, modifier and key-release input into the framework,
plus desktop file drop and the cursor.

Owning crates: `frust-shell-common`, `frust-shell-desktop`, `frust-shell-android`,
`frust-shell-ios`, `frust-shell-web`

Read when: changing the reactive-owner event wrap, touch slot numbering, the pen contact entries,
mobile mouse and trackpad routing, wheel-to-scale mapping, `set_modifiers`, `KeyUp` pairing,
`FileDrop` or `sync_cursor`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-common::mouse_pointer` | `MousePointer`, the Android and iOS mouse and trackpad adapter: each method returns the `InputEvent` to dispatch (or `None`), holding the last position and the per-button delivery latches; `mouse_phase_from_code` / `mouse_button_from_code` decode the FFI codes (see Mouse and trackpad on mobile) |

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
  in `frame()` before the resampler drain. A contact that mobile `dispatch_touch` sends at once
  (pen, eraser, or a finger with the resampler off) first advances to the latest recorded frame
  tick, which skipped frames record too. Mouse, hosted touch, hardware keys, IME and edit commands
  do not stamp: they read the clock as the last paint, frame or direct contact left it.
- **Touch contacts and resampling:** each mobile shell maps its platform's per-finger id onto a
  gesture-local `PointerId` slot (a gesture's first contact is always slot `0`) and delivers every
  contact as `InputEvent::PointerContact`, direct or `PointerResampler`-buffered (a
  `RawPointerSample` carries the same `pointer_id`; one resampler lane per contact). Every shell
  uses the same **lowest-currently-free-slot** rule — taken on `Down`, freed on `Up`/`Cancel`, never
  renumbering a live slot — implemented independently by Android's `TouchSlotMap`
  (`frust-shell-android::ffi_support`), iOS `FrustView`'s `freeSlots` and the web `TouchTracker`'s
  `free_slots`. Entries: `nativeOnContact`, `nativeOnTouch`, `nativeOnMouseHover` /
  `nativeOnMouseButton` / `nativeOnMouseScroll` / `nativeOnMouseZoom` / `nativeOnMouseLeft`
  (Android); `frust_dispatch_contact`, `frust_dispatch_touch`, `frust_mouse_hover` /
  `frust_mouse_button` / `frust_mouse_scroll` / `frust_mouse_left` (iOS); web has no resampler. A
  mouse is not a touch contact: see Mouse and trackpad on mobile.
- **Pen contacts (Android, iOS):** never run against a pen; this follows the platform documentation
  and Flutter's embeddings. Each embedding sends every finger and pen contact on the main surface
  (not on a hosted platform view) through one entry:
  - iOS: `frust_dispatch_contact(handle, phase, pointer_id, x, y, tool, pressure, tilt,
    orientation)`. `tool` is `0` finger or `1` pen (`2` is reserved for an eraser, which iOS never
    sends; any code but `1` is a finger).
  - Android: `nativeOnContact(handle, action, pointerId, x, y, tool, pressure, tilt, orientation)`.
    `tool` is `0` finger, `1` pen or `2` eraser; an unknown code is a finger.
  - `phase` / `action`, the id and the position are the touch entry's. A negative `pressure` and a
    NaN `tilt` or `orientation` mean "not reported"; a finger reports none of the three.
    `frust_dispatch_touch` and `nativeOnTouch` remain and mean a finger reporting nothing.
  - iOS angles are radians from a Pencil: `tilt = PI/2 - altitudeAngle`,
    `orientation = azimuthAngle(in: nil) - PI/2`, wrapped into `(-PI, PI]`; pressure is
    `force / maximumPossibleForce`, not reported when the maximum is `0`.
  - Android sends `AXIS_TILT` and `AXIS_ORIENTATION` as they are, and `getPressure` clamped to
    `0..1`, for a stylus and for its eraser.
  - A pen or eraser contact is not resampled: each phase is sent at once as
    `InputEvent::PointerContactDetailed`, at the platform's callback rate (no coalesced, predicted
    or historical samples are read).
  - **Ordering:** before sending a pen or eraser contact, the shell delivers the finger samples
    still buffered, unresampled (`PointerResampler::flush`; a run of `Move`s becomes at most one, at
    its last raw position), so these contacts reach the tree in arrival order.
  - **Android cancelled lifts:** an `ACTION_UP` or `ACTION_POINTER_UP` carrying `FLAG_CANCELED`
    (set from API 33) is sent as a `Cancel` of that contact, and never counts as a tap.
  - Desktop and web report no pen details (`desktop-pen-has-no-tool-or-pressure` and
    `web-pen-is-the-mouse` in [LIMITATIONS.md](../LIMITATIONS.md)).

- **Mouse and trackpad on mobile (Android, iOS):** every event is a bare `InputEvent::Pointer` with
  the mouse identity (never a `PointerContact`), delivered directly, never resampled, through
  `mouse_pointer::MousePointer`; finger touches are unchanged. Coordinates are logical px.
  - **Hover** (`nativeOnMouseHover` / `frust_mouse_hover`) is a primary-button `Move`, with or
    without a button held: it makes the hover claim, and with the button down it is the drag.
    `nativeOnMouseLeft` / `frust_mouse_left` clear the remembered position and the shell calls
    `AppTree::pointer_left`, which ends the standing hover and drops the cursor shape without
    running widget code; the shell requests a frame when it returns `true`.
  - **Buttons** (`nativeOnMouseButton` / `frust_mouse_button`): phase code 0 down, 1 up, 2 cancel
    (the platform took the press back; it ends without a click, never as `Up`); button code 0
    primary, 1 secondary, 2 middle. Any other code drops the call. Primary always dispatches.
    Secondary and middle each pass a latch like desktop's Secondary gate (desktop drops middle):
    a `Down` under a live pointer capture is dropped, and its `Up` or `Cancel` dispatches iff its
    `Down` did.
  - **Scroll** (`nativeOnMouseScroll` / `frust_mouse_scroll`): `InputEvent::Scroll` with
    `ScrollDelta::Pixels` at the pointer, in frust's sense (a positive `dy` grows the scroll
    offset, so content moves up); the host converts, and a non-finite delta is dropped. Android
    negates `AXIS_VSCROLL` and scales by the platform scroll factors; iOS negates a pan
    recogniser's translation. Not delivered: momentum after the fingers lift (the recogniser
    ends at lift-off and the scroll event has no fling phase).
  - **Zoom** (`nativeOnMouseZoom`, Android): a wheel turn with Ctrl held is sent as
    `InputEvent::Scale` about the pointer instead of a scroll, with the desktop rate
    (`WHEEL_SCALE_RATE_PER_STEP` per notch), so content that does not zoom does not scroll either.
    Over an interactive native slot the event goes to that slot.
  - **Android accessibility:** `dispatchGenericMotionEvent` forwards a mouse hover to Rust and
    still passes it to `super`, so the accessibility hover listener and the view's hover state see
    it as before; finger and stylus hovers (touch exploration) are not forwarded. A hover exit
    while a button is down does not end the hover. On surface destroy Android calls
    `MousePointer::cancel_held`, a `Cancel` for each button the tree saw go down (primary first),
    since no release will follow.
  - **iOS:** hover and scroll come from gesture recognisers; a click arrives as an
    `.indirectPointer` touch only when the app's Info.plist sets
    `UIApplicationSupportsIndirectInputEvents` (the playground and the app template set it);
    without it a click is a direct touch and takes the finger path as a tap, never the mouse
    buttons. A Pencil hover is not the mouse and is skipped.
  - The statement that mobile never reads the cursor (see Cursor) still holds.

- **Stylus on Android:** a stylus is delivered as a touch contact that names its tool (see Pen
  contacts), except for a stroke that becomes handwriting (Android 14+). `FrustSurfaceView` arms a
  stroke that goes down in the focused editor's rectangle, grown by 10 dp sideways and 40 dp up and
  down as `EditText` does; the same down may be what focused the field. Its first move past the
  touch slop, before the long-press timeout, starts the session: the frust tree gets one `Cancel`
  and none of the rest of the gesture, so writing never scrolls, selects or drags a sheet. A second
  pointer disarms it, and a double tap that selected text keeps its drag. A stylus that lands after
  another pointer does not arm handwriting; it still reaches the tree as a touch-source contact with
  tool `Pen` and its pressure and tilt. The platform's automatic handwriting is off on both frust
  views, since it would start anywhere on the surface. Hosted surface views follow the same path.
  Keyboard rule and the rectangle query:
  [appearance-and-text-input.md](appearance-and-text-input.md).

- **Desktop scale gestures:** ctrl+wheel (Linux/Windows) or ⌘+wheel (macOS) maps to
  `InputEvent::Scale` at the cursor, `scale_delta = exp(WHEEL_SCALE_RATE_PER_STEP × lines)` (0.1,
  ~10% per notch), so a widget never sees that chord as `Scroll`; a plain, Alt or Shift wheel stays
  `Scroll`. Winit's `PinchGesture` (macOS only at this pin) maps to the same stream with
  `scale_delta = 1.0 + delta`. Winit's `RotationGesture` (macOS only) maps to a `Scale` event at the
  cursor with `scale_delta = 1.0` and `rotation_delta` the delta converted from degrees
  counterclockwise to radians clockwise (non-finite deltas are dropped). The gesture arrives as
  `Begin`, `Update` and `End` events and only an `Update` carries a non-zero `rotation_delta`. It
  bypasses the touch `PinchRecognizer`, so the touch rotation opt-in does not gate it; see
  `desktop-pinch-linux-windows-unavailable` in [LIMITATIONS.md](../LIMITATIONS.md).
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
  `cursor`) only on change, `winit_cursor_for` mapping each of the fourteen shapes; mobile never
  reads it. On `CursorLeft` (web: a non-touch canvas `pointerout`) both call
  `RenderRoot::pointer_left`, re-sync
  the cursor and redraw if a hover ended. See [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)'s
  Hover and Cursor section.
