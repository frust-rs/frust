# Gate Records: Safe Area, Back, Hardware Keyboard, Pinch, Adjustable Controls

Dated device-gate results for the mobile safe-area, keyboard and back checks, the hardware-keyboard
and pinch runs, and the adjustable-controls screen-reader gate.

Owning crates: `frust-shell-common`, `frust-shell-desktop`, `frust-shell-macos`,
`frust-shell-windows`, `frust-shell-linux`, `frust-shell-android`, `frust-shell-ios`

Read when: judging what a mobile device gate has already shown, or recording a new run of one of
these gates.

## Safe-area / keyboard / back manual test (Android + iOS)

**Android: run 2026-11-12** on a Pixel 4a (Android 16), `adb`-driven with screenshots read by eye,
against `examples/playground` built from `0f55c1af`, then its Forms page from `bc46fc9b` (keyboard
state read from `dumpsys input_method`'s `mInputShown`). Pass: safe-area (portrait and both
landscape rotations clear the status bar and cutout; the tab bar sits above the gesture bar), back
(depth 3: the back key pops 3 → 2, the left-edge gesture 2 → 1, back at the root leaves to the
launcher), density refresh (`wm density 330` rescales in the same process), bar region, and keyboard
reopen (tap, back, tap again shows it; a caption tap does not raise it; also on a OnePlus 9,
Android 15). Open defects: `adb shell input text` inserted nothing into a focused field (the
hardware-key text fallback is built to commit it; not re-run), and the density change put the
playground back on its first page. Not run: moving focus with Return or Next (the page cannot move
focus from app code).

**Android: re-run 2026-11-12 after the keyboard edge and the caret reveal** on the same Pixel 4a
(Android 16), against `examples/playground` built from `ae10e573`, Forms page; all checks pass:
field D sits above the keyboard with its caption and caret, the content moving up, typed text
appears and dismissing keeps the scroll; with D focused a drag scrolls and keeps the keyboard (on
that build later keys did not reach the field; on `82c88a60` they do, and a downward drag from a
caption dismisses, an upward one does not); keyboard reopen and back (key 3 → 2, gesture 2 → 1)
pass; field C with three characters typed reports three bullets, `password="true"` and the name
"Field C", without the typed text.

**iOS: run 2026-11-12, does not pass** on an iPhone 13 mini (iOS 27.2), XCUITest-driven with the
hand-run legs noted, against `examples/playground` built from `355d6f1a` with Xcode 27.0 and a
third-party keyboard. Safe-area passes (portrait and landscape-left clear the notch and home
indicator, the layout switches to the side rail; landscape-right not tried). Keyboard is partial
(focus raises it, dismissing restores the layout; **not checked:** content clearing the keyboard, no
field near the bottom of a page). **Back fails:** Tabs page at depth 3, four synthetic edge drags
and a hand-run edge swipe left the depth at 3; the root leg was not reached. Density refresh not run
(no external display). Text input is partial: the Swift half builds, links and runs; typing reaches
the field; autocorrect and dictation work (hand-run); a re-tap brings back a dismissed
keyboard; **not run:** IME composition, a password-classified field, a direct field-to-field focus
move. The back failure is not yet attributed: the Tabs navigators sit 16 pt in from the screen edge
and the edge swipe arms only near the navigator's own left edge, so the fixture's geometry and a
real defect are not told apart.

**iOS: re-run 2026-11-12 on the Forms page, does not pass** on the same iPhone 13 mini (iOS 27.2),
against `examples/playground` built from `f36a8cbd`, with the Apple keyboard; every leg
XCUITest-driven, none by hand. **Fail:** keyboard over the bottom field: field D scrolled to the end
and tapped, the keyboard shows and D ends 171 pt below the keyboard's top edge; the content moves 34
pt down on focus, not up (seen twice from a clean launch). Keyboard reopen passes (a drag dismisses,
a tap brings it back). Back passes: full-width navigator at depth 3, edge drags from x = 3 and x = 1
pop to depth 1; on the Tabs page (navigators inset 16 pt) drags starting at x = 18 and x = 24 pop
one level when they start within the navigator's height, starts at x = 14, 40 or 3 do not. Text
input is partial: typed in A, tapped B, typed one character, B holds only that and A keeps its text;
field C draws dots, Dictate is disabled, the keyboard is left out of screenshots; the suggestion bar
was not seen; **not run:** IME composition, Return or Next between fields. The earlier back failure
is explained for the synthetic drags: they started below the Tabs navigator, whose hit area ends at
the bottom of its short content. The hand-run failure of that pass has not been repeated or
explained; a hand swipe low on that page would fail the same way.

**iOS: re-run 2026-11-12 after the keyboard edge, the caret reveal and the accessibility fix** on
the same iPhone 13 mini (iOS 27.2), against `examples/playground` built from `26a3dfb7`, Forms page,
XCUITest-driven; nothing by hand. Pass: field D ends 89 pt above the keyboard (tab bar directly
above it, content up 245 pt) and typed text appears; field C with `pw1` typed exposes no value
anywhere, shows three bullets, disables Dictate and is left out of screenshots; a caption tap
dismisses; back pops 3 → 2 → 1 by edge drags; two-field input lands in B only (**not verified:**
autocorrect, composition). **Scroll while typing failed on this build, passes on `1799e148`:** keys
typed after a drag did not reach the field and it drew the unfocused border; on `1799e148` an upward
drag from a filler row keeps the keyboard and the next character appends (`abcx`), and a downward
drag from a filler row or the focused field dismisses. Outside the checks: a scroll drag that begins
on an unfocused text field focuses it, the keyboard opens, and the field can end below the shrunken
page body until a key is typed.

**iOS: status bar and keyboard appearance from the app theme, run 2026-12-04** on an iPhone 13 mini
(iOS 27.2), XCUITest-driven with screenshots read by eye, against `examples/playground` built from
`199c5469` with Xcode 27.2; the theme was switched with the app bar's brightness button
(`set_app_theme`) and the device appearance through Siri. The Swift compiled with no fix. Pass:
device dark with a forced light theme (dark status-bar glyphs, light keyboard); device light with a
forced dark theme (light glyphs, dark keyboard); a run-time theme switch flips the status bar with
no relaunch; after a switch the next keyboard raised matches the new theme, both directions, and
text typed before the switch stays in the field; with no forced theme (cold launch) the theme,
status bar and keyboard follow the device, both appearances; the style holds after a rotation to
landscape and back and after background and foreground. Keyboard results are from the system
keyboard: a third-party keyboard kept its own dark keys after the device went light while the
system strip under it followed the app. **Not observed:** the keyboard keeping its appearance while
it stays up across a switch, because in the playground any tap outside a field (the theme button,
the title) dismisses the keyboard.

**iOS: iPhone Duo simulator run 2026-12-04** on an iPhone Duo simulator (iOS 27.2, Xcode 27.2
(27B52)), `scripts/testing/ios-duo-poses.sh` (12 frames per app), screenshots read by eye.
Playground Responsive page readout: closed portrait 466x678 pt, vertical bar edge right, status
strip cutout 382,0 84x174 (right inset 84); closed landscape 678x466, edge right; open landscape
951x669, edge right, fold 455.5,0 40x669 inactive, status cutout 867,0 84x124; open portrait
669x951, edge none, fold 0,455.5 669x40, top cutout 525,0 144x82 (top inset 82); partially open: the
same geometry with the fold reported active. material3-demo: the navigation bar fills edge to edge
with its destinations inside the safe span in closed portrait, closed landscape (strip on either
side) and open landscape, and a bottom sheet reaches the window bottom in the closed pose.
Closed-pose screenshots of glyph-catalog, beui-demo and native-widgets-demo show content clear of
the status strip. Open defects: the playground shell still wraps its bars in `safe_area`, so their
fills stop at the status strip; one beui-demo description line clips at the closed width. Not run:
design-system-sample (no `frust.toml`, so `frust run` cannot launch it), huddle, onnx-vision, the
Glyph app bar with a centred title on the simulator, detail pages and modals in the open and
partially open poses, and any physical device.

**Android: foldable emulator run 2026-12-26**, Phases 1 to 4 of the foldables work at `d6debe280`
against `8c6836677` (before them), `scripts/testing/android-foldable-poses.sh`, screenshots read by
eye. Emulator 37.1.11 on Linux with SwiftShader (frame timing means nothing), Android 15
(`android-35` google_apis x86_64), profiles 7.6in Foldable, 8in Foldable and pixel_tablet (Google's
T-Config_Orientation names 1:1 and 4:3 foldables, which need a newer emulator). The emulator numbers
its fold states one higher than the image does, so a closed device looks half open until the script
runs with `--align-device-states`. Screenshots stay on the test host.

- Relaunch: pass. Before, closing, reopening, density and split-screen relaunched the activity;
  after, all 12 steps keep one process with no relaunch.
- State: pass at `86019f309`: list offset, text and pushed route survive every step (split resize
  with text: read by eye). The first run lost offset and route.
- Fill: pass, every pose and both orientations, tablet included; no bars.
- Display features: pass. Open: fold inactive. Half open: active, `book` in portrait (336.8,0
  0.4x841.1), `tabletop` in landscape. Closed: no fold, width Medium to Compact. Emulated cutouts
  match the system's rects. The 8in profile has no half-open pose.
- Unfocused half: pass; lifecycle Inactive, charts keep moving.
- Camera (emulated): pass; upright in each pose, given back after another camera app.
- Keyboard and mouse: pass for typing, click, wheel, Ctrl+wheel zoom, attach and detach (virtual
  devices).
- Density with a native view on screen: pass, stays aligned.
- Two pane: pass at `86019f309`. Book splits at the fold, tabletop once scrolled onto it; else only
  `first` shows (box under 840 dp; side by side not seen).
- Size: arm64 release APK 36,277,573 to 36,337,287 bytes (+59,714, all four phases). Computed by
  subtracting stale x86_64 libraries; a clean build after measured 36,330,026.
- Store shots: pass; `--shot-size` gives exact 2106x2106, 2688x2016 and 1260x2016 captures, app
  filling each.
- Stylus (simulated): pass; handwriting reaches fields with and without focus, not the password
  field. Afterwards finger keys typed nothing, in other apps too, until the keyboard app's data
  was cleared.

Open defects, also in the older build: the blank surface below; a hardware key reopens the keyboard
after leaving a page whose field had focus; a scroll drag starting on a field focuses it. Not
covered: foldable hardware, a real pen or camera.

**Android: blank surface after a resize, 2026-12-26**, same emulator, 10 unfolds and 10 rotations
per case. Under 30 busy host processes the surface was blank 9 s later in 5 unfolds and 4 rotations
(one began blank) and stayed so with no input; without load in none. OnePlus 9, 8 busy loops: 0 of
10 rotations. By 30 s frust had presented its newest frame at the new size in 8 of the 9; in one its
render thread still waited for the GPU. SwiftShader took up to 133 s a frame; the emulator's
composer waits 3 s. The frame is lost below frust.

## Hardware keyboard manual test (Android and iOS)

**Run state:** Android RUN 2026-11-30 with a physical Bluetooth keyboard (Xiaomi 12, Android 17,
Gboard; result and what was not covered in the playground README's row). **NOT RUN** on an iPad with
a hardware keyboard and an iPhone with a Bluetooth keyboard: host-side evidence only there, the
shell's source-scan contract tests, the iOS device and simulator checks, and an Xcode 27.2 (iOS
SDK 27) build of the playground for a device and a simulator with no Swift or header warnings
(nothing installed or run).

## Pinch / pan-zoom manual test (Android + iOS + desktop)

**iOS: passed 2026-10-02** on an iPhone SE (iOS 26.7, human-run, all legs) and the iOS Simulator
(iOS 26.2, single-contact legs only; pinch not run), against `8a263d79` built with Xcode 27.0 —
per-leg results in `examples/playground/README.md`'s gate checklist. The iPhone SE re-ran the pinch
legs at `f47a9828` (after the multi-contact scroll veto) and passed: a pinch that starts on a node
keeps the gesture through vertical travel, and a one-finger drag still scrolls the page. **Android:
passed 2026-10-02** on a Pixel 5 (Android 14; human-run pinch legs, `adb`-driven single-contact
legs; Xiaomi 12 not run) — same checklist. **Desktop: not run yet.**

## Adjustable controls screen-reader gate (macOS + Android + iOS)

On `examples/playground`'s A11y page, *Adjustable controls* section (fixtures, captions and gate
rows in its README). macOS ran on macOS 27.2.1 (Apple M4) with VoiceOver driven by synthetic
Control+Option keys and speech read from its caption panel (nobody listened to the audio); some
steps went through the accessibility API directly.

| Platform | Result |
|---|---|
| macOS stepping | PASS after a fix: each number-valued slider steps one unit per VoiceOver command both ways, quick and held repeats all counting, and the Material time-picker hours dial steps while its dialog is open. The first walk failed: the macOS adapter published a value text as `AXValue` in place of the number, and VoiceOver sent no decrement (over 0..1, a stray set-value of 0.05). With the desktop shell's fix ([appearance-and-text-input.md](appearance-and-text-input.md) Accessibility) every text-valued fixture steps one unit per command both ways with no set-value; the Accessibility Inspector check passes |
| macOS speech | VoiceOver speaks the percent of the range, never the value text: "58.7%" for an exposure of +0.35 EV, "58.3%" for a hue of 210 of 0..360, "30%" for "3 of 10", "90.9%" for the hours dial at 11 of 1..12. The disabled slider is spoken "no action available" and the section heading as a heading with no level. The non-adjustable groups "Battery" / "80 percent" and "Volume" / "40 percent" keep their text in the tree, but VoiceOver speaks only "Battery, group"; not known to be new |
| Android (TalkBack) | NOT RUN: needs a person to hear the speech |
| iPhone and iPad (VoiceOver) | NOT RUN: needs a person to hear the speech; no iPad attached |

### Activation gate (A11y page, "Arrow up" and "Plain tile")

Rows in the playground README's gate table. A routed Click reaches `on_click` (Key sends rises,
  Hints shown does not); a finger tap or mouse click only shows the hint. Android: PASS for the
  action path (OnePlus 9, Android 15, TalkBack 17.1, 2026-11-30), Clicks sent from a shell-side
  `UiAutomation` driver; "Plain tile", which advertises none, still records a tap. OWED: TalkBack
  gestures by hand. iPhone VoiceOver (iPhone 13 mini, iOS 27.2): PASS for activation, scripted,
  nobody listening. macOS VoiceOver (27.2.1): PASS, scripted; "Plain tile" has an empty action list
  and VO-Space still taps it. OWED on both Apple legs: speech (iPhone also Voice Control, Switch
  Control).

### Custom-action gate (A11y page "Letter E"; "A11y selectable text")

Rows in the playground README's gate table. Android: PASS for the action path (OnePlus 9, Android
  15, TalkBack 17.1, 2026-11-30), invoked from a shell-side `UiAutomation` driver with TalkBack
  running. "Letter E" lists "Send É" and "Send È" beside Click, each sets `Last key` to its letter,
  and an unpublished id is refused. Selectable text offers "Select all", then "Copy" once all is
  selected (TalkBack says "Text copied"); on the Forms fields Paste, Select all, Copy and Cut each
  work. OWED: picking an action from TalkBack's Actions menu by hand (injected touches do not reach
  TalkBack on Android 15). iPhone VoiceOver (iOS 27.2) and macOS VoiceOver (27.2.1): custom actions
  not exposed, plain activation works, scripted. OWED: the iPhone Actions rotor, macOS VO-Space on
  the key, and the iPhone selectable-text leg.

