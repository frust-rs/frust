# Mobile UI Manual Tests: Safe Area, Keyboard, Back, Pinch

The person-driven checks for insets, the on-screen keyboard, back handling, density refresh and
multi-contact pinch and pan-zoom.

Owning crates: `frust-shell-android`, `frust-shell-ios`, `frust-shell-desktop`

Read when: changing insets, keyboard avoidance, back routing, touch contact routing, pen input, the
desktop scale-gesture mapping, the iOS IME reconcile, the accessibility wrapper or the rebuild-panic
notice.

## Safe-area / keyboard / back manual test (Android + iOS)

A device/emulator gate for the inset and back contracts (see
[lifecycle-and-signals.md](lifecycle-and-signals.md)), against an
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
desktop scale-gesture mapping (see [input-and-pointer.md](input-and-pointer.md)'s Touch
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

## Pen input manual test (Android and iOS)

No pen device has been available, and none of this has been run.

A device gate for pen contacts ([input-and-pointer.md](input-and-pointer.md)), on the **Pen area**
of the playground's Pointer page: an iPad with an Apple Pencil, and an Android tablet with a stylus.
The area reads one contact at a time, and the page scrolls: keep strokes short or sideways, since
the page's scroll view can take over a vertical drag, which cancels the contact.

- [ ] **Finger:** UNCHECKED. A finger shows `Tool: Finger`, `Pressure: none` and `Tilt: none`.
- [ ] **Pressure:** UNCHECKED. A pen shows `Tool: Pen`, and the pressure rises with force, on the
  first and last events of a stroke too (read the history).
- [ ] **Tilt:** UNCHECKED. Tilt reads near 0 with the pen upright and rises as it leans.
- [ ] **Orientation:** UNCHECKED. It is the direction the tip points along the screen, from the cap
  end toward the tip, positive clockwise. With the cap end toward the bottom edge (a hand below the
  contact holding the pen) it reads near 0; toward the left edge, near 90; toward the top edge,
  near 180 or -180; toward the right edge, near -90. These expectations are derived from the
  formulas and the platform documentation and have not been seen on a device.
- [ ] **Eraser (Android):** UNCHECKED. The eraser end shows `Tool: Eraser`.
- [ ] **Palm (Android API 33 or later):** UNCHECKED. With the pen away, rest a palm that starts
  inside the area, long enough for the system to reject it. The page cannot show a `Cancel` (the
  canvas fires nothing for one), so check that no lift is shown: after the palm leaves, the
  history has no `Up` line for it and the dot stays drawn. The palm must stay inside the area
  until it lifts, since a release outside it shows no `Up` either. A takeover by scrolling looks
  the same, so the page must not have scrolled.
- [ ] **Same angles:** UNCHECKED. The same poses give the same tilt and orientation on the iPad and
  the Android tablet.

Unverified on hardware, iOS:

- [ ] UNCHECKED. A real Pencil reports `.pencil`.
- [ ] UNCHECKED. The force scale, including the force on the first and last sample.
- [ ] UNCHECKED. Tilt and orientation values, direction and wrap.
- [ ] UNCHECKED. The accuracy of estimated force and azimuth (later updates are not read, as in
  Flutter).

Unverified on hardware, Android:

- [ ] UNCHECKED. Real stylus pressure, tilt and orientation.
- [ ] UNCHECKED. Eraser detection. Frust reads the eraser's tilt too, where Flutter's embedding
  sends `0.0` for it.
- [ ] UNCHECKED. A real palm on API 33 or later sets `FLAG_CANCELED`. The Android reference lists
  the flag for `ACTION_POINTER_UP` and `ACTION_CANCEL`; the code also tests `ACTION_UP`.

Also not run when this was written: an iOS-simulator clippy, any Swift build, and the iOS-gated and
Android-gated unit tests of each shell's `app/input.rs` (type-checked only).

## Pull to refresh, refused scaffold and bundle name

The iPhone results come from an iPhone 13 mini on iOS 27.2 with temporary scratch edits.

- [x] **beUI pull, direct drag (that iPhone):** a slow pull starting on a row fired the refresh and
  no row tap, and no row stayed pressed; taps on rows fired; press-and-move of 3, 6 and 12 points
  still tapped.
- [ ] UNCHECKED. beUI pull, the overscroll route.
- [ ] UNCHECKED. beUI pull, the feel by hand.
- [ ] UNCHECKED. beUI pull on Android.
- [x] **Second `native_scaffold` (that iPhone):** a strip about 54 points tall showed under the
  navigation bar with the refusal wording, and the page under it stayed usable (a tap pushed a
  detail page, which scrolled under the strip).
- [ ] UNCHECKED. The refusal strip on Android.
- [ ] UNCHECKED. The refusal strip when the holder is left over from an earlier tree.
- [x] **iOS bundle name (simulator build):** a freshly created app's built `Info.plist` read
  `CFBundleName` "My App" and `CFBundleExecutable` "Runner". The app was not launched.
- [ ] UNCHECKED. The name in the system sign-in prompt on a device.

## Rebuild-panic notice (Android and iOS)

A device check of what a debug build shows after a panic during a build or rebuild, provoked with a
temporary scratch line. The iPhone results come from an iPhone 13 mini on iOS 27.2.

- [x] **A page's build panics during a rebuild (that iPhone):** the page was replaced by the
  full-screen notice below the status bar, with the heading, the message and the closing line. The
  accessibility dump held only the notice's three texts, so the old tree was gone. The console
  showed the panic line, core's line and the shell's FFI-boundary line with the message. The app
  kept running and ignored a tap and a swipe.
- [x] **The root component's first build panics (that iPhone):** the notice showed on launch, on two
  launches, with the "while building" heading, and the console showed the shell's
  `panic caught in the first rebuild` line.
- [ ] UNCHECKED. A notice longer than the screen scrolls.
- [ ] UNCHECKED. An app with a `native_scaffold` at the root.
- [ ] UNCHECKED. The root component's build panics after start.
- [ ] UNCHECKED. All of the above on Android.

## Native views after a tab switch, status-bar icons (iOS)

The iPhone twins of the Android runs in
[gate-records-native-views.md](gate-records-native-views.md), on
`examples/native-widgets-demo`.

- [ ] **Tab switch:** UNCHECKED. One tap from Home to Controls leaves no Home native control drawn
  at 1 s or 5 s. With the Controls native controls in view, a tap on Dialogs leaves none of them
  drawn, and back on Home the button shows again.
- [ ] **Status-bar icons:** UNCHECKED. With a temporary toggle calling `set_status_bar_style` under
  a dark theme: `FollowTheme` shows light icons, `DarkIcons` dark, `LightIcons` light, each on the
  tap with no theme change, and the keyboard appearance does not change.

## Accessibility wrapper spoken pass (Android + iOS)

A person-driven check of what a screen reader speaks for `semantics(child)`, `TextView::heading`
and `ImageView::label` on the playground's A11y page. The accessibility trees are verified on both
phones (a `uiautomator` dump on a Pixel 4a, Android 16, and a OnePlus 9, Android 15, and an XCUITest
snapshot on an iPhone 13 mini, iOS 27.2, 2026-11-12, recorded in the playground README);
neither tool reports what is spoken. Not run, with TalkBack and with VoiceOver:

- **Spoken text:** the heading, the labelled image, the merged cell (label and value), the button
  tile and the labelled group with its two children each speak as one element, and a hidden subtree
  speaks nothing.
- **Hint and heading trait:** the hint is spoken after the label, and the heading is announced as a
  heading with its level.
- **Activation:** on Android, activating a tappable wrapper through the accessibility action runs
  its handler.
- **Adjustable wrapper:** stepping one (`on_increment` and its siblings) changes the value and
  announces it.

- [ ] **Live region (VoiceOver, iOS):** UNCHECKED. A `semantics(..)` status line marked `live(..)`
  is spoken when it appears and when its label changes, wherever focus is; `Assertive` interrupts
  and `Polite` waits; the same text twice is silent. The TalkBack checks are in
  [manual-tests-android.md](manual-tests-android.md).

## iOS IME reconcile legs owed (iOS)

The iOS IME reconcile path (`FrustViewController.swift`) is Swift-only, so no workspace gate
compiles or runs it. The 2026-11-28 iPhone 13 mini run (secure field traits, focus move from a
normal field to the password field, a focus request from a button handler, keyboard dismissal by
drag) is recorded in the playground README's *Forms* rows. Not run, per device:

- **Return or Next focus move:** a focus move made by the keyboard's Return or Next key with no
  touch on the surface. Needs a fixture with Return-to-next wiring: the Forms page's fields have
  none (Return on a single-line field submits and focus stays).
- **Mirror re-seed:** moving focus between two editables ends the composition and reseeds the
  mirror, so the first field's text cannot reach the second. Implemented and pinned by contract
  tests; the device check is owed.
- **Hosted sibling control:** a Mode B sibling native control holding first responder beside an
  active field, then a touch elsewhere on the surface (see `ime-ios-sibling-control-focus-retake`
  in [LIMITATIONS.md](../LIMITATIONS.md)). Needs a fixture with a hosted native control beside a
  field.
- **Cost:** the per-frame reconcile costs one `frust_ime_state_json` FFI call and one JSON parse per
  display-link tick; measure it.
- **Keyboard types:** the Numeric entry fields N1 to N8 and the Done bar for the Return-less pads on
  an iPhone (built with Xcode on 2026-12-01, not walked; see
  [manual-tests-clipboard-keyboard.md](manual-tests-clipboard-keyboard.md)).
