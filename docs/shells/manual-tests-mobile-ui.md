# Mobile UI Manual Tests: Safe Area, Keyboard, Back, Pinch

The person-driven checks for insets, the on-screen keyboard, back handling, density refresh and
multi-contact pinch and pan-zoom.

Owning crates: `frust-shell-android`, `frust-shell-ios`, `frust-shell-desktop`

Read when: changing insets, keyboard avoidance, back routing, touch contact routing or the desktop
scale-gesture mapping.

## Safe-area / keyboard / back manual test (Android + iOS)

A device/emulator gate for the inset and back contracts (see
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s cross-cutting host-signal flow), against an
installed app (`frust run -d <device>`) — no CLI trigger like the deep-link gate above, so each is a
person-driven check:

- **Safe-area:** rotate the device; confirm top/bottom-anchored content reflows around the status
  bar/notch/gesture-nav insets in both orientations.
- **Keyboard:** focus a bottom text field; confirm content shifts clear of the on-screen keyboard,
  then dismiss it and confirm the layout returns.
- **Back:** press hardware/gesture back on a pushed route; confirm it pops one level, and falls
  through to the platform's own default at the root.
- **Density refresh:** move a running app between displays of different density; confirm layout
  rescales rather than sticking to launch-time density.
- **Bar region (Android):** confirm no black band shows behind the status bar or gesture/nav bar in
  either orientation — `scripts/testing/android-smoke.sh` is the automated equivalent of this leg
  (see [TESTING.md](../TESTING.md) § Android Emulator GPU Lab).
- **iPad (iPadOS 26+):** run the playground on the iOS 27.0 iPad Simulator with a local, uncommitted
  opaque-surface flip (translucent Mode B rendered black on earlier Simulator runs and no longer
  reproduces; the opaque flip stays the deterministic recipe): set `translucentSurface` to `false`
  in `examples/playground/ios/Runner/SceneDelegate.swift`. Open Responsive: in a windowed scene the
  corner-insets line shows a non-zero TL (TR under RTL) and the home bar's brand slot sits clear of
  the window control; full screen reads zeros.

- **iPhone Duo (simulator):** needs Xcode 27.1+ and its Device Hub, whose poses (Closed, Partially
  Open, Open, and Rotate Right) `scripts/testing/ios-duo-poses.sh` walks, capturing `simctl io
  <device> screenshot --display=1` for the closed pose and `--display=3` for the inner display.
  Device Hub's device window must be on the current desktop (a full-screen app in front hides it
  from accessibility and the script fails), and the calling terminal needs the Accessibility
  permission. On the playground's Responsive page check: closed portrait 466x678 pt with a right
  inset of 84; open landscape 951x669 pt with a 40 pt fold at x 455.5; open portrait 669x951 pt
  with a top inset of 82. A Material navigation bar fills edge to edge with its destinations
  inside the side insets.

- **Theme chrome (iOS):** with the device in dark mode, force a light app theme; confirm dark
  status-bar glyphs and, on the next raised keyboard, a light keyboard. Mirror case: device light,
  app theme dark gives light glyphs and a dark keyboard. Swap the theme at runtime and confirm the
  status bar flips without a relaunch.

## Pinch / pan-zoom manual test (Android + iOS + desktop)

A device/emulator and desktop gate for the multi-contact pointer routing, touch ABI change, and
desktop scale-gesture mapping (see [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s Touch
contacts and resampling / Desktop scale gestures), using `examples/playground`'s Graph page (the
"Graph" section — a `pan_zoom`-wrapped `canvas`) as the vehicle.

- **Android (Pixel 5, Xiaomi 12):** two-finger pinch zooms the graph about the gesture's midpoint
  and drag-pans it with one finger; after lifting to one finger mid-gesture, panning continues with
  no jump.
- **Android — single-finger regression:** on an unrelated screen with an ordinary tap target and a
  `ScrollView`, confirm tap and single-finger scroll are unaffected by the touch-ABI change
  (`nativeOnTouch`'s added `pointerId` argument) — both devices.
- **iOS (device or Simulator):** a two-finger pinch zooms the graph about the gesture's midpoint; a
  single-finger drag pans it; a plain tap elsewhere is unaffected. Xcode 27 ships no Simulator app,
  so Option-drag is unavailable; `idb` drives single contacts only, and on Xcode 27 it needs
  `DEVELOPER_DIR` pointed at a copy whose `Library/PrivateFrameworks` links
  `SharedFrameworks/SimulatorKit.framework`. Pinch therefore needs a physical device.
- **Desktop (Linux, macOS, Windows):** ctrl+wheel (Linux/Windows) or ⌘+wheel (macOS) zooms the graph
  about the cursor; a plain unmodified wheel still scrolls where applicable; drag-pans with the
  primary button. macOS additionally: a two-finger trackpad pinch zooms the graph (winit's
  `PinchGesture`); Linux/Windows have no trackpad-pinch source yet
  (`desktop-pinch-linux-windows-unavailable` in [LIMITATIONS.md](../LIMITATIONS.md)) — ctrl/⌘+wheel
  is the only route there.

## Mouse and trackpad manual test (Android and iOS)

A device gate for the mobile mouse routing ([input-and-pointer.md](input-and-pointer.md)), with a
Bluetooth mouse or trackpad on an Android device and an iPad (the iOS app's Info.plist must set
`UIApplicationSupportsIndirectInputEvents`), on a page with a hover-reactive widget, a list and a
context-menu target. **Results:** Android (a phone on Android 14 with a virtual mouse,
2026-12-09): hover, the three buttons, press-drag-out, drag and horizontal scroll passed, also
with TalkBack on; a button held across backgrounding left the widget pressed (open). Not yet run:
iOS, a list's scroll direction, a context-menu target, touch exploration speech.

- **Hover:** moving the pointer over a hover-reactive widget shows its hover state and leaving the
  window or view clears it; finger touches show none.
- **Scroll:** a wheel turn or two-finger trackpad scroll moves a list in the direction a native
  list moves, under the system's scroll-direction setting; there is no momentum after the fingers
  lift on iOS; a horizontal scroll moves a horizontal list.
- **Buttons:** a primary click taps; a secondary (right) click opens the context menu once and no
  tap fires; a middle click reaches a middle-button handler. Press, drag out and release does not
  click. A press taken back (a system gesture, rotating the device) ends with no click.
- **Drag:** primary press and drag over a draggable item or a scroll surface drags it as a finger
  drag does.
- **Fingers unchanged:** taps, scrolls, long presses and pinch on the same page behave as before,
  with the mouse attached.
- **iOS without the key:** remove the Info.plist key; a click arrives as a tap, not a mouse button,
  while hover and scroll still work.
- **Android accessibility:** with TalkBack on, mouse hover still reaches the widgets, and
  touch exploration still announces what the finger passes over.
- **Android surface loss:** hold a button, send the app to the background and return: nothing
  reads pressed and no click fired.
