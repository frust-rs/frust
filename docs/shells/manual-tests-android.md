# Android Manual Tests: Deep Links, Edge-to-Edge, Google Play Quality, TalkBack, Memory

Person-driven Android checks: the deep-link cold and warm start, migrating a scaffolded app to
edge-to-edge, the Google Play adaptive quality checklist, the TalkBack hint and live-region checks,
and the memory-pressure triggers.

Owning crates: `frust-shell-android`, `frust-shell-ios`, `frust-shell-macos`

Read when: checking a deep link on a device, migrating an old scaffold's manifest theme, preparing
an app for Google Play's foldable requirements, changing how a hint or live region reaches TalkBack,
or exercising the memory-pressure levels.

## Deep-link manual test (Android)

A device/emulator gate for `nativeOnDeepLink` (each mobile shell holds one pending link until Rust
is ready, see [ios-shell.md](ios-shell.md)) on a project scaffolded with `--deeplink-scheme
<scheme> [--deeplink-host <host>] [--deeplink-https-host <host>]`, via `frust run -d <device>`:

```bash
# Cold start (app not running; queues until the native handle exists):
adb shell am force-stop <package>
adb shell am start -a android.intent.action.VIEW -d "<scheme>://<path>" <package>

# Warm (already foregrounded; singleTop routes via onNewIntent):
adb shell am start -a android.intent.action.VIEW -d "<scheme>://<other-path>" <package>
```

Confirm the app navigates to the linked route both times. iOS (`frust_on_deep_link`) has a Simulator
CLI trigger (`xcrun simctl openurl booted "<scheme>://<path>"`); a physical device uses `devicectl
... --payload-url`. A universal link needs a hosted association file and is not device-verified.
`[deeplink]` in `frust.toml` is informational: `--overwrite` or edit the platform files.

## Migrating an already-scaffolded app to edge-to-edge

**Symptom:** black bands behind the status bar and gesture/nav bar, and `frust-insets` reporting a
zeroed `view_padding` — on Android 14 (API 34) and below only (API 35+ enforces edge-to-edge
regardless of the app's theme).

**Fix:** change `android:theme` on both the `<application>` and `<activity>` elements in
`android/app/src/main/AndroidManifest.xml` from the legacy `@android:style/Theme.NoTitleBar` to
`@android:style/Theme.Material.NoActionBar` (the parent of the scaffold's `@style/FrustAppTheme`).

Rebuilding against the current embedding already fixes the bars and the insets even on the legacy
theme — `FrustActivity.onCreate` adds `FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS` itself on API < 35 (see
[lifecycle-and-signals.md](lifecycle-and-signals.md)'s Android edge-to-edge entry) — but it keeps
logging one `frust`-tagged warning naming this section until the manifest theme actually moves.

**Verify** (against a debug APK — `frust-insets` logs only under `cfg!(debug_assertions)`, at Info,
the Android logger's default; `adb shell setprop debug.frust.log <level>` moves it):

```bash
adb logcat -s frust               # frust-insets view_padding ... t=<nonzero> ... b=<nonzero> ...
adb shell dumpsys window windows  # the app's window fl= carries DRAWS_SYSTEM_BAR_BACKGROUNDS
```

## Google Play adaptive quality (Tier 3) checklist for a frust app

Google Play sets these dates
([announcement](https://developer.android.com/blog/posts/google-play-adaptive-quality-standards),
[Tier 3 tests](https://developer.android.com/docs/quality-guidelines/adaptive-app-quality/tier-3)):

- **April 2027:** new apps and updates must meet Tier 3 on foldables and include three foldable
  screenshots. An app that is not updated stays downloadable.
- **August 2027:** new apps and updates must target API 37 (`android-target-sdk-36` in
  [LIMITATIONS.md](../LIMITATIONS.md)).
- **Games:** Tier 3 from August 2027 under their own guidelines; the screenshots from April 2027.

What frust does was checked on emulators only ([gate-records.md](gate-records.md), the foldable
emulator run), so run each test on your own app.

| Google test id | What frust does | What the app author does |
|---|---|---|
| T-Config_Orientation | Fills the window in every pose and orientation; the scaffold restricts neither orientation nor resizing | Add no such restriction. Check that no page overflows at any size. Google names its 1:1 and 4:3 foldable emulators for this test |
| T-Config_State | Keeps the activity through rotation, folds, resizing and density changes, so state is not rebuilt | Have the full `android:configChanges` list ([android-shell.md](android-shell.md)). Keep scroll position, route and typed text above any layout branch, and check that media keeps playing |
| T-Config_Combinations | The same, step after step | Run `scripts/testing/android-foldable-poses.sh` with a `--marker` text, then combine the changes by hand on each page |
| T-Multi-Window_Functionality | Publishes the new size, insets and folds on every resize | Make each page usable at the `Compact` width; branch on `WindowMetrics::size_class()` |
| T-Multi-Window_Focus | Keeps drawing while the other app has focus; the lifecycle reads `Inactive` | Do not stop playback, downloads or live content on `Inactive`; stop on `Paused` |
| T-Multi-Window_Resources | `frust-camera` gets its camera back after another app used it (emulated camera) | Test your own camera and microphone use, and show a state for the time without them |
| T-Camera_Preview | `frust-camera` keeps the preview upright in each pose (emulated camera) | Test on hardware; choose the lens again after a fold if the app needs the other one |
| T-Media_Projection | Has no projection API | Nothing, unless the app adds its own; then test it in each pose |
| T-Keyboard_Input | Takes hardware keys, and attaching or detaching a keyboard does not relaunch the app | Have the `keyboard`, `keyboardHidden` and `navigation` tokens; type into each field with both keyboards |
| T-Mouse_Trackpad_Basic | Click, wheel scroll and Ctrl + wheel zoom (hover and drag selection in an earlier phone run) | Give custom widgets a click path and check every scrollable, horizontal ones too |
| T-Stylus_Basic | Treats a stylus as touch | Test scrolling, pickers and custom gestures with a pen |
| T-Stylus_Text_Input | Android 14+: writing in a text field enters text and the soft keyboard stays down; checked with a simulated pen only | Test with a real pen and keyboard app; limits are in `stylus-handwriting-android-scope` ([LIMITATIONS.md](../LIMITATIONS.md)) |

### Foldable screenshots

At least three (at most eight) are required beside the phone screenshots: one of a 1:1 inner screen,
one landscape 4:3 inner screen and one portrait 10:16 outer screen. The ratios must be exact. Play
Console's [help page](https://support.google.com/googleplay/android-developer/answer/9866151) wants
each side between 960 and 3,840 px, as PNG or JPEG up to 8 MB. Google's [capture
guide](https://developer.android.com/google/play/requirements/screenshots-android-cli) gives lower
minimums and these usual sizes: 2106x2106, 2688x2016 and 1260x2016. With the app installed on a
running foldable emulator:

```bash
scripts/testing/android-foldable-poses.sh --serial emulator-5554 --package <application id> \
  --shot-size 2106x2106 --shot-size 2688x2016 --shot-size 1260x2016 --align-device-states
```

Each `--shot-size` overrides the display size for one capture and resets it, and implies
`--play-shots`, which also saves the emulator's own unfolded and folded screens and prints a
`play-ratio` line per ratio. Those lines check the capture guide's bounds; a `WARN` line separately
names each saved shot with a side under 960 px, without changing the exit status.
`--align-device-states` needs an image that allows `adb root`. Emulator setup:
[android-emulator-lab.md](../testing/android-emulator-lab.md).

## TalkBack hint and live-region checks

The node-info results were observed on a OnePlus 9 (LE2115, Android 15) on 2027-01-01, in a profile
build of `examples/playground` at commit `9c6416e4e`, its accessibility tree read and driven by a
shell-side UiAutomation client. TalkBack was not enabled and nobody listened to anything, so every
spoken item is unticked. API 29 and a second phone were not run. The unticked items need a scratch
page with these `semantics(..)` wrappers, and the spoken ones a device with TalkBack.

- [x] **App start** (OnePlus 9, Android 15, `9c6416e4e`, 2027-01-01): no missing-native error and
  no crash in logcat; TalkBack not enabled.
- [x] **Labelled button with a hint** (OnePlus 9, Android 15, `9c6416e4e`, 2027-01-01): content
  description "Arrow up, Hold or drag to repeat".
- [x] **Merged cell with a hint** (OnePlus 9, Android 15, `9c6416e4e`, 2027-01-01): content
  description "Battery, Double tap to open details", state description "80 percent".
- [x] **Custom actions** (OnePlus 9, Android 15, `9c6416e4e`, 2027-01-01): "Letter E" lists "Send
  É" and "Send È" beside Click; "Send É" returned true and the page then read "Last key: É".
- [x] **Drag sources** (OnePlus 9, Android 15, `9c6416e4e`, 2027-01-01): each of six reads
  "Draggable", with no "Press Enter to lift".
- [x] **Disabled button with a hint** (Pixel 5, Android 14, an earlier build with the first form
  of the hint rule, undated, by `uiautomator` dump): content description "label, hint" with
  `enabled=false`.
- [x] **Live node** (that Pixel 5 run): the content description followed its changing text.
- [ ] UNCHECKED. App start with TalkBack on: no missing-native error and no crash.
- [ ] UNCHECKED. An unlabelled wrapper with children and a hint: it gets no content description.
- [ ] UNCHECKED. A tooltip wrapper around a child: the wrapper gets no content description.
- [ ] UNCHECKED. A live region with a hint: the content description has no hint.
- [ ] UNCHECKED. A hinted button inside a live region: its content description is "label, hint".
- [ ] UNCHECKED. A text field with a hint: the node's hint text is the hint alone.
- [ ] UNCHECKED. A hosted surface: its nodes show hints and custom actions as the main one does.
- [ ] UNCHECKED. A disabled button with a hint: TalkBack speaks the label, the state and the hint.
- [ ] UNCHECKED. A list row with a label and a hint: both are spoken.
- [ ] UNCHECKED. A node with label, value and hint: all three are spoken.
- [ ] UNCHECKED. A text field with a hint: the hint is spoken with the field's label.
- [ ] UNCHECKED. A `Live::Polite` region waits for the current speech, then speaks its new label.
- [ ] UNCHECKED. A `Live::Assertive` region interrupts the current speech.
- [ ] UNCHECKED. The same text set twice is silent the second time.

## beUI pull-to-refresh and command palette checks

A scratch page on a device. Android's default physics clamps at the edge, so give the scroll view in
the first two checks `.physics(Bouncing::new())` and wire it into `pull_to_refresh` through
`on_scroll`, `.overscroll(..)` and `.scroll_offset(..)`.

- [ ] UNCHECKED. A list inside `pull_to_refresh`: scroll a little down, then in one drag pull past
  the top and release beyond the threshold. `on_refresh` runs once.
- [ ] UNCHECKED. The same drag released short of the threshold: the pull returns to rest with no
  further touch.
- [ ] UNCHECKED. `command_palette` with more commands than fit, with TalkBack on: the screen
  reader's scroll gesture scrolls the list in both directions.
- [ ] UNCHECKED. In the same palette, TalkBack can reach an off-screen row: the row is brought into
  view and can be activated.

## Memory-pressure gates

The playground GPU pass page shows `memory pressure: N (last: L)` and logs `memory pressure:
<Level>`.

- iOS Simulator: Debug > Simulate Memory Warning; expect `Critical`.
- Android (foreground): `adb shell am send-trim-memory <package>
  RUNNING_MODERATE|RUNNING_LOW|RUNNING_CRITICAL` expects Moderate, Moderate, Critical. Background
  the app first for `BACKGROUND` (Moderate) and `COMPLETE` (Critical); the OS refuses `COMPLETE` for
  a foreground process. Rendering recovers on reopen. Observed on a Pixel 4a (Android 16) and a
  OnePlus 9 (Android 15): the `RUNNING_*` levels are still delivered through `am` on API 36;
  `onLowMemory` (forwarded as `COMPLETE`) was not exercised.
- macOS: `sudo memory_pressure -S -l warn`, then `-l critical` (`-S` simulates without real
  pressure); expect Moderate, then Critical.
