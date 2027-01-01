# native-widgets-demo

**The `frust-native-widgets` showcase and device-gate vehicle, shaped like the
GitHub app: native chrome (the top bar, the tab bar and a detail toolbar), native
main controls, and a frust-drawn body.** Every real OS control
(`android.widget` / UIKit / AppKit) renders from pure Rust beside its
frust-drawn peer, under one `Theme` and driven by one signal. It is not the
general plugin testing ground (see `examples/playground`) and not a
design-system catalog (see `examples/glyph-catalog`).

The app seeds the Glyph baseline theme, so the native controls' typeface ladder
has a design system's bundled faces to adopt (`NativeTypefaces`, ladder L3).
"Toggle brightness" in the bar's overflow menu re-themes the native controls,
the chrome and the frust-drawn peers together.

## What it shows

The principle: **native chrome + native main controls + frust body.** One
`NativeWidgetsDemoApp` whose `build` is a single `native_scaffold` tree over a
reach-gated `indexed_stack` of four tabs, each its own `navigator`:

- The **chrome** is the scaffold's: a top bar (avatar at Home's root, the tab's
  title, a back item and a title/subtitle on a pushed page, pull-down menus and a
  search action), a bottom tab bar (Dialogs carries an unseen-outcome badge)
  and, on a Home detail page, a toolbar with a primary Comment pill. It is never
  a native-widget slot.
- The **main controls** are native widgets in the body: the Favorites card's
  button on Home, every control on Controls.
- The **body** is frust: lists, cards, text, the detail page's table and composer.

At a navigator's root the bar shows the tab's title. A Home row pushes a detail
page shaped like a pull request (a table, bullets, code chips, a composer that
the toolbar's Comment toggles, lifted onto the keyboard by the scaffold). The
fallback chrome draws its tab icons untinted, so they read mid-grey on purpose.

## Tabs

One module per tab under `src/pages/` (shared helpers, the pair row, the demo
image and `AnchorProbe` live in `src/pages/common.rs`). Every tab header names
the platform and reads `live_slot_count()` back against the tab's documented
**native slots at rest** (`AT_REST_SLOTS` in `common.rs`), with a "Re-read" chip
(a new slot is created after the paint that published it, so the first frame can
still count the previous tab's slots).

| Tab | Module | Sections | Slots at rest |
|---|---|---|---|
| Home | `home.rs`, `detail.rs` | My Work rows pushing the detail page, a Favorites card with a native button, Shortcuts | 1 |
| Controls | `controls_tab.rs` | **Controls** (`controls.rs`): the six base builders, each REAL control beside its frust peer, with the native → signal → frust readout and the REJECT write-back affordance. **New** (`new_controls.rs`): spinner, segmented control, stepper, date picker. **Composite** (`composite.rs`): the plugin's `DemoCard`, one `NativeComponent`, one slot, three native children, behind a default-off toggle | 10 on iOS/macOS (6 + 4), 9 on Android (6 + 3), 8 on a desktop preview (6 + 2) |
| Dialogs | `dialogs.rs` | **Alerts** (`alerts.rs`): `show_native_alert_into`, an anchored action sheet, the busy refusal, programmatic dismiss. **Sheet** (`sheet.rs`): `show_native_sheet_into` with detents. **Menus**: what the bar's pull-downs and the detail toolbar are, with the last chrome event read back | 0 |
| Lab | `lab.rs` | The at-rest table, then **Stress** (`stress.rs`), **Sandwich** (`sandwich.rs`), **macOS** (`macos.rs`), **TabBar** (`tab_bar.rs`) | 5 on iOS, 4 elsewhere |

The slot counts above are what the headless suite asserts on the target it runs
on (`tests/smoke.rs`): the segmented control and stepper add a slot only where
the platform has a native arm (segmented: iOS, macOS, Android; stepper: iOS,
macOS; the tab bar: iOS only), and a refusal banner publishes none. The
Controls tab's momentary segmented pair sits behind a default-off checkbox, so
the at-rest counts are unchanged by it. The Lab's count is the macOS image pair
(2) plus the sandwich (2) plus the bare `UITabBar` (iOS only); the stress
cycler (+6) and 50-slot toggle (+50) are default-off. Counts are with the
**whole body visible**: a slot is published only while painted, so a body
clipped by a short window publishes fewer.

The **chrome publishes zero slots on every platform.** **Hidden tabs:** every
tab stays laid out but only the showing tab paints, so from the first frame
after a switch the published set is the new tab's alone; the host then disposes
the unpublished slots at its own pace (the live count may lag a switch) and
re-creates them when the tab returns.

The Lab also lists the pages it pushes. **Frust parts** (`frust_parts.rs`) puts frust-drawn parts
inside the native scaffold under a large native title: a beUI pull-to-refresh fed by the scroll
view's overscroll, a list of rows each ending in a `native_switch`, a bottom sheet mounted in a
`Stack` over the body, a text field and a masked last-row field that does not invite the password
manager, and an action bar pinned on the bottom inset and the keyboard that prints the insets it
sees. Back closes the sheet before it pops the page. The app keeps the Glyph theme; the beUI parts
are used without `frust_beui::install`.

The Lab is the gate harness: **Stress** proves the registry's teardown-retire
path (a mount/unmount cycler over its own six-control group, x5 and x100 at
150 ms per half-step, and a 50-slot `native_label` toggle); **Sandwich** paints
frust over and under native views (an Interleaved paint-order checkbox, and the
`FRUST_OVERLAYS=1` notes on opaque surfaces); **macOS** states which AppKit
class each builder mounts and the documented AppKit gaps, with a live
`Cover`/`Contain` image pair (macOS letterboxes both; the section is a reference
elsewhere, and on macOS the fallback chrome is what draws the bars); **TabBar**
is the bare embedded `UITabBar` — compare it with the app's real tab bar at the
bottom of the window.

### Per-platform expectations

**iOS / iPadOS:** the chrome is native UIKit (a navigation bar and `UITabBar`
with Liquid Glass on iOS 26). **Android:** the chrome is Material 3, which needs
a Material theme: the Activity's theme must descend from
`Theme.Material3.DayNight.NoActionBar` (a non-Material theme is refused with one
warning and frust-drawn bars, no crash). The Android arms also carry these facts:
the native sheet is a `BottomSheetDialog`, whose detents are limited (Medium is
half height, Large expanded, a custom detent is a half ratio, and only one half
ratio is draggable at a time); `native_segmented` is a
`MaterialButtonToggleGroup`; the detail toolbar is a floating action button above
the bottom navigation; and the bottom navigation hides while the keyboard is up
(the scaffold lifts the body so a composer sits on the keyboard). **macOS and
desktop:** the chrome is the plugin's frust-drawn fallback (a title bar, a
toolbar row and a tab row), and every native control is AppKit on macOS or an
empty slot on a Linux/Windows preview.

✓ = the real platform control/presentation; **banner** = the plugin's
frust-drawn refusal banner in place of a slot; **Unsupported** = the request
is refused `PresentError::Unsupported` and the page's status line says so;
**alert** = presented as an ordinary alert (style/anchor ignored); **drawn** =
drawn by Frust under the demo's `native_sheet_host` (no detents on the sheet; not
run in a window).

| Family | iOS / iPadOS | Android | macOS | Linux/Windows preview |
|---|---|---|---|---|
| App chrome | ✓ UIKit bars | ✓ Material 3 bars (Material theme required) | fallback bars | fallback bars |
| Controls (six builders) | ✓ UIKit | ✓ `android.widget` | ✓ AppKit | empty slots (no host) |
| macOS image pair | ✓ (Cover crops) | ✓ (Cover crops) | ✓ (Cover letterboxes) | empty slots |
| New: spinner, date picker | ✓ | ✓ | ✓ | empty slots |
| New: segmented | ✓ | ✓ `MaterialButtonToggleGroup` | ✓ | banner |
| New: stepper | ✓ | banner | ✓ | banner |
| Alerts: alert | ✓ `UIAlertController` | ✓ `AlertDialog` | ✓ `NSAlert` window sheet | drawn |
| Alerts: action sheet | ✓ (iPad: popover at the anchor) | alert | alert | drawn (centred alert) |
| TabBar | ✓ bare `UITabBar` | banner | banner | banner |
| Sheet | ✓ `UISheetPresentationController` | ✓ `BottomSheetDialog` (limited detents) | drawn | drawn |
| Composite | ✓ | ✓ | ✓ | recorded stand-in, no view |
| Stress | ✓ | ✓ | ✓ | empty slots |

A Mode B iOS surface whose translucency the platform refused renders every
builder as a frust-drawn placeholder (no slot), so the at-rest counts read 0
there.

## Deep links

`native-widgets-demo://section/<label>` opens the tab an old section label now
lives on and scrolls to that section (case-insensitive): `Controls`, `New` and
`Composite` on Controls; `Alerts` and `Sheet` on Dialogs; `macOS`, `TabBar`,
`Stress` and `Sandwich` on Lab. `native-widgets-demo://section/frust-parts` pushes the Frust parts
page on Lab (case-insensitive; `tab/frust-parts` is an unknown label).
`native-widgets-demo://tab/<slug>` opens a tab without scrolling: `home`, `controls`, `dialogs`,
`lab`. An unrecognized
`<label>` shows a toast instead — the raw label is untrusted external text, so
it is echoed into the toast only when it is ASCII alphanumerics/`-`, 32
characters or fewer (otherwise a fixed "Unknown section in deep link" message;
either way the raw label's first 128 characters still reach the log,
`{:?}`-escaped after the cut — never sliced inside a multi-byte character —
plus the original byte length). The toast queue is an append-only log the toast
host walks by index: nothing is dropped from the front (that would shift entries
under its cursor) and nothing is collapsed (a repeated message is a new request
the host must show again); growth is bounded at the source by rate-limiting
unknown-label toasts, the only toast an outside process can trigger, to at most
one per ~2 seconds. Deliveries dedupe by `DeepLink::sequence`, not URL text. On
Android:

```
adb shell am start -a android.intent.action.VIEW \
  -d native-widgets-demo://section/sheet it.f0x.native_widgets_demo
```

## Plugin wiring

`frust-native-widgets` is wired through `frust-drive`'s Add Plugin applier —
the same edits `frust tui`'s Add Plugin makes to a user's app: the Cargo path
dependency, the `:frust-native-widgets` include/projectDir/build-dir block in
`android/settings.gradle.kts`, and `implementation(project(..))` in
`android/app/build.gradle.kts`. iOS needs nothing beyond the Cargo row. The
plugin's non-default `demo-components` feature is hand-added on top (the
registry has no optional feature that produces it).

## Run

This is a standalone workspace excluded from the root graph — run everything
from this directory.

- **macOS desktop:** `cargo run` — with `DYLD_LIBRARY_PATH` unset, or image
  slots stay empty (`native-widgets-macos-imageio-dyld-shadow`). The desktop
  shell has no launch-time deep link, so debug builds read
  `FRUST_DEMO_SECTION=<label or tab slug>` (a section label such as `alerts`, or
  a tab slug such as `lab`; case-insensitive) once at startup to open that page —
  e.g. `env -u DYLD_LIBRARY_PATH FRUST_DEMO_SECTION=alerts cargo run`. Unset,
  empty or unknown values are ignored; release builds never read it.
- **Android:** `frust run -d <device>` (a device or emulator from `frust
  devices`; the platform follows the device), or `frust build apk --profile`
  for an installable profile APK. The app's theme must be Material 3 (see
  above).
- **iOS / iPadOS:** `frust run -d <device>` (a connected device, or a
  simulator — see below).

### iOS surface mode: `FRUST_DEMO_OPAQUE`

`ios/Runner/SceneDelegate.swift` runs the app in Mode B (translucent surface)
by default, like `examples/playground`. The iOS Simulator renders a frust
surface only in Mode A, so for simulator runs set `FRUST_DEMO_OPAQUE=1` in the
Xcode scheme's environment (Product > Scheme > Edit Scheme > Run > Arguments >
Environment Variables); any value selects Mode A. Leave it unset on a device.

From the command line, `frust run -d <sim>` never reads the Xcode scheme, so
use `SIMCTL_CHILD_FRUST_DEMO_OPAQUE=1 frust run -d <sim>` instead — `xcrun
simctl launch` forwards every `SIMCTL_CHILD_<NAME>` variable in its own
environment to the app as `<NAME>`.

## Tests

```
cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check
```

`tests/smoke.rs` mounts the four tab bodies and the full shell headless (no
GPU, no window), at a phone and a desktop size under both brightnesses. It
asserts that every tab paints, that text colours track brightness, that each
tab publishes exactly its documented at-rest number of native slots when laid
out with its whole body visible (a tall viewport) for the target the test runs
on, that the full shell mounts with the fallback chrome (title, four tab labels
and no native slot), that the toolbar row shows on a Home detail page and not on
Home's root, that the composer row is the detail column's last child, that a
`section/sheet` deep link selects Dialogs and sets the anchor, and that
`AnchorProbe` records the window rect its child painted at. It proves
structural soundness only; how the native controls and the chrome actually look
and behave is the on-device gate below.

## Assets

`assets/demo-image.png` (128×128, 2103 bytes) is the image every image demo and
the tab bar's byte icon show — a byte-for-byte copy of
`examples/playground/assets/logo.png`, the bytes the playground's native image
pair used, so the image pair stays comparable with earlier gates. It is frust
project artwork (committed with the playground's scaffold) covered by the
repository licence, MIT OR Apache-2.0; no third-party licence applies and the
playground carried no separate notice. `assets/logo.png` is this app's own icon from
`frust create` (`frust.toml`'s `icon`), not used by any page.

`assets/icons/` holds the four tab icons (`home`, `controls`, `dialogs`, `lab`),
the Home avatar and the bar action icons (`plus`, `search`, `more`), generated by
`scripts/gen_tab_icons.py`. Apple targets show SF Symbols instead of the PNGs; every other
platform shows the PNGs.

The `[profile.release]` and cold-set `[profile.release.package.*]` blocks in
`Cargo.toml` are byte-synced with the root `Cargo.toml`;
`crates/frust-cli/tests/profile_sync.rs` (run by `cargo test -p frust-cli` at the
repo root) fails if they drift.

## Device status

Gates of the Apple expansion, build `2b3ae58b`, 2026-09-30/10-01; the overlay rows are later device
runs, dated in the row.

| Platform | Device / OS | Result |
|----------|-------------|--------|
| macOS | Apple M4, macOS 27.0, debug build | All 11 lines pass (Ed-driven). The first `cargo run` launch painted nothing until relaunched — filed. |
| iOS | iPhone SE (2nd gen), iOS 26.7, debug build | Every line passes with the platform-view seam off, except VoiceOver (skipped late in the session; to be run in the next Apple gate round). The black screen seen as shipped with `synchronizesPresentWithPlatformViews` armed no longer reproduces: the sandwich page presents with present-sync armed on an iPhone 13 mini (iOS 26.7.1, 2026-10-21, row below); the playground renders under the same seam. |
| iPadOS | iPad Pro 13-inch (M5) simulator, iPadOS 26.2, built with `xcodebuild -sdk iphonesimulator` and launched with `SIMCTL_CHILD_FRUST_DEMO_OPAQUE=1 xcrun simctl launch` (because `frust run -d <booted simulator>` currently matches the simulator twice, filed as a CLI minor) | All 7 legs pass (Ed-driven). Light host appearance shows the theme toggle out of sync with the shell-applied appearance — filed. |
| Android | Pixel 5, Android 14 (UP1A.231105.001.B2), profile build | Alerts, refusal banners, Unsupported sheet and the stress cycler pass. **No native control is composited** (Mode A host, the scaffold default; filed, major), and an active accessibility client plus a rotation aborts the process inside `accesskit_android` (filed, critical). A page's native slots linger for about a minute after navigating away (filed as a minor); the Lab's at-rest table states the hidden-tab rule, and on the rewritten demo the same lag applies to a tab you leave. |
| iOS (overlays) | iPhone 13 mini, iOS 26.7.1, debug build with `FRUST_OVERLAYS=1` and `FRUST_DEMO_OPAQUE=1`, driven by an XCUITest runner; iPhone 17 Pro simulator, iOS 26.2, with Main Thread Checker loaded (2026-10-21) | Sandwich page in Mode A: toolbar, popover and badge drawn over the native field and slider; Interleaved toggled 11 times quickly, home→foreground and landscape→portrait: every disposed overlay view is removed once Rust hands its layer back, no withdraw waits on the render thread, live native slots return to 2; present skew avg 0.19 ms / max 0.41 ms with present-sync armed; Main Thread Checker reports nothing for overlay attach or resize; 0 wgpu errors. Interleaved keeps the card under the slider. |
| iOS (app chrome) | iPhone SE (2nd gen), iOS 26.7.1, debug build of a throwaway gate app (this demo inside `native_scaffold`, four tabs), Mode B, driven by an XCUITest runner (2026-10-22) | Tab bar (Liquid Glass, icons, badge), navigation bar (avatar, title, subtitle, `+` pull-down menu, search), select and reselect, back, alerts and sheets over the chrome, rotation and a running-app deep link all pass; native body controls are recreated after a tab round trip. The body scrolls under both glass bars (insets top 74, bottom 83) and the keyboard arrives as an IME inset (260) and clears on dismiss. **Scroll mirror fails in both modes**: the hidden scroll view tracks the body offset exactly, yet UIKit neither minimizes the tab bar nor draws a scroll-edge effect, and the appearance flip is invisible because iOS 26 bars are transparent by default, so content runs under the title unblurred (filed). Profile build not run. Follow-ups the same day: a frust-drawn edge fade replaced the scroll mirror, and tab switches were made native and instant without a black frame. |
| Android (app chrome) | Xiaomi 12, Android 16, and Pixel 5, Android 14: debug build of a throwaway gate app (this demo inside `native_scaffold`, four tabs, bitmap icons), Mode B; release APK minified with R8 (2026-10-22) | Material 3 toolbar (title, subtitle, actions) and bottom navigation (icons, badge) on both phones; frust gets top/bottom insets 0 under the bars and the landscape cutout; tab, `+` PopupMenu and search events arrive; the bar lifts on scroll; rotation keeps the tab and app state; the app's own dark/light flips the bars while the system stays dark; the keyboard hides the bottom navigation and the scaffold lifts its body so a composer sits on the keyboard (also on iPhone). A non-Material theme is refused with one warning and frust-drawn bars, no crash. The minified release APK binds the natives; it is 1.44 MB larger than the Phase 0 build (~0.6 MB Material resources, 0.17 MB dex, 0.14 MB arm64 native). An Activity relaunch (font-scale change) re-installs the bars once. The known accesskit rotation abort still reproduces with an accessibility client attached. |
| macOS (overlays) | Apple M4 MacBook (2x Retina) plus an external display set to a 1x mode, macOS 27.0, debug build with `FRUST_OVERLAYS=1` (2026-10-21) | Interleaved toggled 11 times quickly: every withdrawn overlay is removed, including the ones withdrawn mid-frame, with no UI-thread wait; live resize keeps the overlays aligned (present skew avg 0.02 ms / max 0.23 ms with two overlays); moving the window 2x→1x→2x keeps the overlay text as sharp as the main surface's at each scale; 0 wgpu errors. |
| Android (overlays) | OnePlus 9, Android 15, debug build with `FRUST_OVERLAYS=1` (2026-10-16) | Sandwich page in Mode A: toolbar, popover and badge drawn over the native field and slider through overlay surfaces; Interleaved toggle on/off and home→foreground each followed by an idle wait show the over-paint (or its restoration) with no further input; slider drags pass through the overlay; present skew avg 0.43 ms / max 0.77 ms with two overlays; landscape and back intact; Mode B ignores the overlay ops and composites the same content on one surface; 0 wgpu errors. The card still covers the slider when interleaved (`android-overlays-cover-later-slots`). Re-run on a Pixel 5 (Android 14, 2026-10-21) after the overlay table became shared and withdraw stopped waiting on the render thread: Interleaved toggled 10 times quickly, then home→foreground, each with a 3 s idle: the over-paint is drawn or restored with no input, no overlay surface outlives its view (SurfaceFlinger lists only the live ones), no ANR, 0 wgpu errors. |
| Rewritten demo | iPhone SE (2nd gen), iOS 26.7.1, Mode B; Xiaomi 12, Android 16; Pixel 5, Android 14; macOS 27 `cargo run` — debug builds of this demo (2026-10-22) | iPhone: all four tabs, the detail push (back, title, subtitle, `…` menu), scrolling under the glass bars, alerts and the page sheet, rotation, the brightness toggle and the `section/` and `tab/` deep links (cold and running) pass. On a detail page the tab bar hides and the native toolbar (Info, Comment) takes the bottom; it hides again while the composer is open. Android: Material 3 bars with bitmap action icons, the FAB toolbar, the composer on the keyboard with the bottom navigation hidden, back to Home then exit, the bottom sheet (medium, `select_detent` to large, programmatic dismiss) and the native segmented control (three equal segments, taps reach the app) pass. macOS: the fallback bars draw bitmap icons and the first launch paints at once. Three gate findings were fixed and re-checked before sign-off: the toolbar sat behind the tab bar, the segmented control was built against a context without the Material theme, and the fallback bars drew SF Symbol names as letters. Stock-theme refusal not re-run (passed in the Android app-chrome row above). |
| Android (chrome additions) | OnePlus 9, Android 15, debug builds of this demo (2026-11-21); gesture navigation; only an English keyboard installed | Final pass on a clean launch: the bell's count badge appears, its tap reports, and it clears; the prominent action is tinted and the symbol-plus-bytes icons draw; a pushed page shows the collapsing large title with its subtitle and the floating toolbar with the labelled primary, and the bar collapses on scroll; the search field opens, filters the list as it is typed into, submits and closes; a toast with an action sits above the bottom navigation; in landscape the bars stay clear of the cutout and the body sits between them. Seen in the same day's builds of the same code: a restyled `native_button` matches a fresh one in all five styles; an alert opens over a sheet and each resolves once, the alert first when the sheet is dismissed under it; a second sheet, a second alert and a sheet over an alert report `Busy`; toasts time out (short about 1.6 s, long about 3.1 s), report their action, are swiped away, replace each other, and sit above the floating toolbar and above the keyboard; the toolbar and the bottom navigation hide with the keyboard; the keyboard moves between the search field and a frust text field in both directions; a tab switch or a pushed page ends the search; a search the user closed stays closed through a bar rebuild. **Back gesture:** the system shows its plain back arrow, with no predictive preview of the page underneath (the embedding does not opt in), and one swipe pops one page. **Edge fade:** none on Android, where the Material bars do not overlap the body. **Limits seen:** a toast draws behind a sheet or alert dialog; in landscape the two bars leave a short body; with other actions in the bar a long search placeholder is cut short; under a Material 3 Expressive theme `native_segmented` draws separate pills with clipped labels. **Not run:** Japanese or Korean composition, the frust-drawn fallback bars, TalkBack. |
| iOS (chrome additions) | iPhone 13 mini, iOS 27.2, debug builds of this demo, Mode B, driven by an XCUITest runner (2026-11-21); Gboard, Apple English and Japanese Romaji keyboards | The bell's count badge shows 1, then 3, its tap reports, and it clears; the prominent `+` is tinted and the avatar and the symbol-plus-bytes icons draw. All five `native_button` styles render and fire, the two glass styles in the system glass material, and a restyled live button matches a fresh one in every style, including back to Plain. An alert opens over a sheet and each resolves once; a second sheet, a second alert and a sheet over the alert report `Busy`; the sheet's event row keeps the sheet up; with the sheet dismissed under its alert the alert resolves `Cancelled` first, then the sheet `Dismissed(Programmatic)`. Toasts sit above the tab bar and, with a field focused, above the on-screen keyboard; they time out (short and long), report their action, replace each other (the first reads `Dismissed`), are swiped away downwards, and draw as glass or as a plain blur by the flag. The search field opens, filters the list as it is typed into (also with a Japanese composition, reported while it is still marked text), submits and closes; "Close, keep the query" keeps the list filtered and reopening shows the query again; a bar rebuild leaves an open search open and a closed one closed; a tab switch or a pushed page ends the search; with the search keyboard up, tapping a frust text field moves the keyboard to it and leaves the search open, and tapping the search field takes it back. **Edge swipe:** a swipe from the left edge pops the pushed page; the body follows the finger and shows the page underneath dimmed, while the native bars keep the pushed page's back button, large title and toolbar until the pop commits. **Edge fade:** content dims under both bars, but row text stays readable behind the bar's title, and with the inline search field the body shows behind and just below the field. **Fixed during this run:** a toast shown with the keyboard up was hidden behind it (the capsule followed the window's keyboard guide, which does not track the keyboard here; it now follows the root controller view's), re-checked on the same phone. **Limits seen:** a toast draws behind a sheet; the styled buttons use the system font, not the theme's, and their capsules sit in a black slot rectangle; after "Close, keep the query" the closed native field shows its placeholder. **Not run:** iOS 26, VoiceOver's toast announcement, a toast under an alert, a search installed already active, the macOS `cargo run` leg. |
| Android (pthread keys) | OnePlus 9, Android 15, debug builds of this demo (2026-11-22) | Each `thread_local!` static takes one of the process's pthread keys on Android; this pass measures them after the framework moved each crate's per-thread state into one static. `scripts/ci/tls-key-count.sh` on the arm64 library: 33 thread-local statics, 7 of them from the framework's crates (84 and 57 at `8841378d0`, 2026-11-21). The debug startup log reads `19 in use, 111 free` at library load (the platform's own share on this phone, unchanged) and `47 in use, 83 free` after the first frame (60 free before). After a full walk (all four tabs scrolled to the end, an alert, an action sheet, a sheet and a toast, the Issues detail, typing in the composer, search opened and closed, rotation and back, background and foreground) 82 keys are free (40 before), with no abort. A throwaway build with 60 extra `thread_local!` statics, all touched at startup, runs the same walk without aborting and ends with 22 free; its startup log warns at 23 free after the first frame. The same 60 statics on `8841378d0` fill the table by the first frame and the app aborts (SIGABRT) on opening the Controls tab. Cold launch of the debug build: `am start -W` TotalTime 452 to 470 ms over five launches; no before/after profile timing was taken. |
| Android and iOS (register checks) | Pixel 5, Android 14, profile build; iPhone 13 mini, iOS 27.2, profile build driven by an XCUITest runner; both from `7b299d189` (2026-11-28) | Pixel 5, system in dark mode and the demo set to its light theme: the three-role alert is drawn dark over the light page (`native-widgets-android-alert-theme-from-activity`). Pixel 5, a scratch build whose detail-page floating toolbar has four titled items (Info, Reviewers, Changes, History) and the labelled primary: the pill spans the 393 dp screen, History is squeezed to a few letters a line and the primary is not on screen (`native-chrome-android-floating-toolbar-overflow`). Also seen once on the Pixel 5: after leaving the detail page and switching to Controls, Home's native Add Favorites button stayed drawn over the Controls page for at least two seconds, and was gone after the theme was toggled; not reproduced, filed. iPhone: three presses of Notify put a red count badge reading 3 on the top bar's bell (`native-chrome-ios-badge-navigation-bar-only`). |

Each line and leg is a recorded gate row of the per-platform checklists (macOS, iPhone and iPad,
Android).

### Frust parts page (Android, 2026-12-14)

OnePlus 9, Android 15, debug build of this demo from `1dd21fc78`; gesture navigation unless a row says otherwise; stock Android keyboard (`com.android.inputmethod.latin`), no other keyboard installed. Opened with `native-widgets-demo://section/frust-parts`.

| Row | Result | Evidence |
|-----|--------|----------|
| 1 Pull-to-refresh under the large title | FAIL | The indicator runs Pull, Release, Refreshing, the counter goes up, and the large title neither jumps nor fights the pull; it collapses to the inline title on scroll and returns at the top. But the native switches do not move with the pull: mid-pull one sits on the "Re-read live count" button and the others beside the wrong lines, until the release. |
| 2 Bottom action bar on the insets | PASS | Sits directly on the bottom navigation with no gap or overlap in both gesture and three-button navigation; the bar reads bottom padding 0 and keyboard 0, as the page's Android caption predicts; with the keyboard open the bar sits directly on the keyboard at its normal height. |
| 3 Masked field as the last row | PASS | Focusing it scrolls it above the bar and the keyboard; typing shows dots only; the stock keyboard's suggestion strip stays empty and no password-manager prompt appears. After closing the keyboard the page could not scroll back up (see row 4). |
| 4 Switch rows | FAIL | At rest all eight switches sit in their rows and none is drawn over the bar; a toggle flips the native switch and the readout (3 of 8 to 2 of 8); leaving and re-entering shows them again. On the first frames of a slow scroll that collapses the title the switches trail their row text by about a third of a row, then track it. After the keyboard closed (row 3) the scroll view treated a mid-page offset as its top: a drag down started pull-to-refresh, the first five rows were unreachable and the switches stayed put while the rows moved, until the page was left. |
| 5 Bottom sheet | FAIL | Opens over the body below the native top bar with its buttons clear of the bottom navigation; Back closes it and keeps the page; a drag down dismisses it. The native switches stay drawn on top of the sheet's scrim, because frust can paint above a native view only through `FRUST_OVERLAYS`, off by default. |
| 6 Navigation stress | PASS | Ten rounds of Home, the Issues detail and back, Controls, Dialogs, Lab, Frust parts and back, with landscape and back in rounds 5 and 10: no native control missing and none left drawn over another page; Lab reads 4 of 4 after every round. Dialogs keeps reading Lab's 4 slots for at least 15 s, the known slot linger in the Android row above. In landscape the title, the two-button bar and the tabs leave no room for the page body. |
| 7 Avatar action | PASS | The trailing "FD" circle draws untinted at the leading avatar's size in dark and in light; a tap shows `ActionTapped(ActionId("account"))` in Home's chrome-event readout; its accessibility node is labelled "Account". TalkBack speech NOT RUN. |

Re-check of rows 1 and 4 after the pull-to-refresh fixes (OnePlus 9, Android 15, debug build from `313967238`, 2026-12-14): **PASS**. Mid-pull the switches move down with their rows and none is left above the list; a pull from the top still shows Release, refreshes and bumps the counter. After scrolling to the end, typing in the masked field and closing the keyboard, a drag down scrolls the page back up (it no longer starts a refresh mid-page) and a second drag reaches the top with the large title restored; the switches track their rows throughout. On Android the scroll view's default physics clamps at the edge, so a pull there comes from the direct drag at the top, not from overscroll. Rows 2, 3, 6 and 7 were not re-run; row 5 (switches over the sheet's scrim without `FRUST_OVERLAYS`) is unchanged.

### View sheet page (Android, 2026-12-19)

Pixel 5, Android 14, debug build of this demo from `4cf260816`; gesture navigation; stock keyboard. Driven over adb from the Dialogs tab, Sheet section; accessibility through a UiAutomation probe, not TalkBack. One phone only.

| Row | Result | Evidence |
|-----|--------|----------|
| 1 Form sheet opens at medium | PASS | The grabber reads "Half expanded"; the body starts directly under the native title with no gap. |
| 2 Typing in a field | PASS | A tap on "Form name" raises the keyboard and the sheet moves up so the field stays above it; "alice" lands once; "Form secret" shows six dots for six characters. |
| 3 A composed entry | NOT RUN | No composing keyboard was used. |
| 4 Save | PASS | The sheet closes, the keyboard is gone, the page reads `Saved name "alice", secret "s3cret"` and `Dismissed(Programmatic)`. |
| 5 List sheet | PASS | A tap on a row updates the readout in the sheet and on the page. From medium an upward drag expands the sheet, then scrolls the list. A drag in the middle of the list scrolls it and the sheet stays. A drag down at the list's top moves the sheet, and releasing it hides the sheet with `Dismissed(User)`. |
| 6 Plain body | PASS | With no scroll view, a drag on the body moves the sheet up to expanded and down to dismiss. |
| 7 Ways to close | PASS | Back and a drag down read `Dismissed(User)`; the Close button, which dismisses through the handle, reads `Dismissed(Programmatic)`. |
| 8 Ten open and close cycles | PASS | Every open drew its body; no crash. `dumpsys meminfo` Graphics: 77.9 MB before, 131.9 MB with the sheet open, 78.3 MB after the tenth close. |
| 9 Accessibility | PASS | With the form sheet open the tree lists the body text, both fields and Save at their on-screen bounds, and none of the page's buttons; an accessibility Click on Save closes the sheet; the page's buttons are listed again after. |
| 10 Rotation | PASS | Rotated to landscape and back with the list sheet open: the body follows both times and keeps its readout. |
| 11 Plain native sheet | PASS | "Show sheet" still opens the native sheet with its title, message and buttons; Back closes it. |
| 12 Overlays not requested | PASS | This build sets no `FRUST_OVERLAYS`; every row above ran that way. |

Not checked here: a window marked `FLAG_SECURE` (nothing in this demo sets it), a real TalkBack gesture with speech, and a second phone.


### View sheet page (iPhone, 2026-12-20)

iPhone 13 mini, iOS 27.2, debug build of this demo from `092b89c00`; Japanese romaji keyboard. Driven by an XCUITest driver from the Dialogs tab, Sheet section; the driver waits for the app to settle after each tap, so it cannot see the first frames of an open.

| Row | Result | Evidence |
|-----|--------|----------|
| 1 Form sheet opens at medium | PASS | The body starts under the native title, over the system sheet material; both fields and Save are laid out at the sheet's width. |
| 2 Typing in a field | PASS | A tap on a field raises the keyboard and the body shifts so the focused field sits just above it. Text lands once; "Form secret" shows three dots for three characters. A tap on the other field moves the focus there. |
| 3 A composed entry | PASS | With the romaji keyboard, typed letters show as a composition with candidates and the return key commits them into the field. |
| 4 Save | PASS | At medium with the keyboard up Save is covered; after dragging the grabber to large it is reachable. The sheet closes, the keyboard is gone, the page reads `Saved name "bobyz", secret "abc"` and `Dismissed(Programmatic)`. |
| 5 List sheet | PASS | A tap on a row updates the readout in the sheet and on the page. A drag in the list scrolls it and the sheet stays at medium, both ways. With the list at its top, a downward drag moves the sheet with the finger; released slowly it springs back, flicked it closes with `Dismissed(User)`. |
| 6 Plain body | PASS | With no scroll view, a drag on the body moves the sheet up to large and back down to medium. |
| 7 Ways to close | PASS | A swipe down on the title, a flick down at the list's top and a tap outside the sheet read `Dismissed(User)`; Save and Close, which dismiss through the handle, read `Dismissed(Programmatic)`. |
| 8 Ten open and close cycles | PASS | Nine plain sheets and a list sheet in a row: every open drew its body, no crash, the live native slot count reads 0 at rest. Memory was not measured. |
| 9 Accessibility tree | PASS | With a sheet open the tree lists the body text, the fields with their values and the buttons at their on-screen frames, under the hosted surface's own element; the driver taps them by label. |
| 10 No flash on open | PASS | Watched by a person on the phone: the body does not appear outside the sheet or jump when a sheet opens. The driver cannot see the first frames of an open; its settled screenshots show no misplaced body. |

A shorter run on a later build (`06a3becef`, the same day) repeated the list, form and plain sheets and ten open and close cycles with the same results.

Not checked here: VoiceOver with speech, rotation, an iPad, a cancelled swipe, memory over repeated opens, and a second iPhone.


### Frust parts page (iPhone, 2026-12-15)

iPhone 13 mini, iOS 27.3, debug build of this demo from `676280b2b` (`frust run -d`), Mode B. This was the first Swift build of the embedding and of the plugin's Apple arm with these changes: both compile with no source change. Driven by an XCUITest runner, not a finger; opened with `native-widgets-demo://section/frust-parts` and by the Lab button. Japanese Romaji and English keyboards. Rows are numbered as in the Android table.

| Row | Result | Evidence |
|-----|--------|----------|
| 1 Pull-to-refresh under the large title | FAIL | The pull runs Release, Refreshing, the counter goes from 0 to 1, the content starts below the large title and the switches move down with their rows. After scrolling down, a drag back up scrolls the page and starts no refresh. But the indicator is drawn at the top of the screen, under the status bar and between the bar's buttons, not below the title, and the large title neither stretches nor collapses: rows scroll under it and show through its text. |
| 2 Bottom action bar on the insets | FAIL | At rest the bar reads bottom padding 83 and keyboard 0 and sits on the tab bar with no gap and no double padding. With the keyboard open it reads 0 and 0 and its bottom edge is the keyboard's top edge (both at 475 pt). With the keyboard open a dark fade covers the bar: the primary button is dimmed and the secondary one is almost invisible. The tab bar stays on this pushed page although the page's caption says it hides. |
| 3 Masked field with `password_autofill(false)` | FAIL | Focusing it scrolls it above the bar and the keyboard; six typed characters show as six dots; the keyboard is left out of screenshots, as for any secure field. The QuickType bar shows one button, "Passwords", and the plain Notes field beside it shows the same bar with a key icon. The playground's plain `password(true)` field (an older installed build) shows the identical button, so the flag changes nothing visible here. No save-password prompt appeared after leaving the page with the six characters in the field. A scroll drag that starts on a field focuses it. |
| 4 Switch rows | PASS | Eight `UISwitch`es sit in their rows at rest, each in a black slot rectangle (the known limit in the chrome additions row); a tap flips the switch and the readout (3 of 8 to 4 of 8). They track their rows in every captured frame of a slow and a fast scroll and of the pull, dim under the top edge fade and are clipped at the action bar. After leaving and re-entering, the switches, the count, the refresh counter and the masked field's text are unchanged. Right after a re-entry the live-slot line reads 13 or 14 until it is re-read, then 8. |
| 5 Bottom sheet | PASS with one minor | Opens inside the body below the navigation bar, its buttons clear of the tab bar; no native switch is drawn over it. A swipe from the left edge closes the sheet and keeps the page; a drag down on the handle dismisses it. Minor: while open, everything above the sheet is solid black instead of a dimmed page, and a drag that starts on the sheet's text does not move it. |
| 6 Navigation stress | PASS | Ten rounds of Home, the Issues detail and back, Controls, Dialogs, Lab, Frust parts and back, in the light theme: every tap found its target, no native control was missing or left over another page, and after round 10 the page reads 8 live slots, 4 of 8 on and the same refresh count. After these rounds the page came up with an inline title instead of the large one (the same large-title finding as row 1). Landscape not run. |
| 7 Avatar action | PASS | The trailing "FD" circle is 32 x 32 pt, the same as the leading avatar, grey and untinted in dark and in light; a tap shows `ActionTapped(ActionId("account"))` in Home's chrome-event readout; its accessibility element is a button labelled "Account". VoiceOver speech NOT RUN: nobody listened. |

Re-check after the iOS fixes (iPhone 13 mini, iOS 27.3, debug build from `8c23a507e`, 2026-12-15, same runner):

- **Row 1, indicator: PASS.** During a pull the indicator and its "Release to refresh" / "Refreshing" line are drawn below the large title, above the first line of the page, at full strength; the counter goes from 0 to 1. The large title still does not stretch or collapse (unchanged).
- **Row 2, action bar: PASS.** With the keyboard open the bar sits on the keyboard and both buttons are drawn at full strength. At rest the top fade under the navigation bar and the bottom fade under the tab bar look as before.
- **Row 3, masked field: PASS with a workaround.** At `8c23a507e` the "Passwords" button is still there, and it also shows on the plain Notes field when that is focused after the masked one. With the masked field's content type set to one-time code (this branch), neither field shows the button, the keyboard stays the normal letter layout, typing is masked and no strong-password offer appears. A plain `password(true)` field (playground Forms, field C, fresh build of the same tree) still shows "Passwords" and masks. Not tested: whether iOS offers a code from an incoming message on such a field, and whether a focus change blinks the keyboard (a secure field's keyboard is left out of screenshots).
- **Row 1, large title: PASS with one limit.** With a scroll view UIKit can track (this branch), the large title sits above the page at rest, scrolls away with it, becomes the inline title with the bar's own background, and returns at the top; a pull leaves it in place with the indicator below it. Ten rounds of tab switches and push/pop always came back to the large title. Limit: the body's content jumps up by the title's height at the moment the title collapses, because the safe area it pads by shrinks then.

Second re-check of row 1 (iPhone 13 mini, iOS 27.3, debug build from `99b696d5a`, 2026-12-15, same runner): **PASS.** With the finger held after a 100 pt drag that takes the title from large to inline, the page content has moved 78 pt (the drag less the touch slop) and stays there: no extra jump by the title's height. A 60 pt drag held mid-collapse moves it 41 pt. The title still collapses to the inline title and returns at the top, and a pull shows the indicator between the title and the page with the counter going up. After the finger lifts the page coasts on, as it does on a tab with no large title.
