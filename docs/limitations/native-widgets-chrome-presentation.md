# Limitations: Native widgets: chrome and presentation

Native scaffold chrome, tab bar, search, alerts, sheets and toasts.

### `native-chrome-android-material3-theme-required` — Android chrome, sheet, segmented and the toolbar FABs need a Material3-derived Activity theme, which an older or reverted app lacks

**Observed**: the Material views are built under the Activity's manifest theme
(the Kotlin-internal `FrustMaterialContext.wrap`), because `create_control`'s night-qualified context
carries the framework default theme. `frust plugin add native-widgets` gives a generated app that
theme: the template's manifest names the app-owned `@style/FrustAppTheme` and the add sets that
style's parent to `Theme.Material3.DayNight.NoActionBar` (`Contribution::AndroidThemeParent`). An
app with a stock theme still reaches the run-time path: one generated before the template defined
`FrustAppTheme` (the add refuses it with `PluginAddError::AndroidAppThemeMissing`, naming the two
manual edits, and writes nothing), or one whose theme was put back to a platform parent afterwards
(by hand, or by `frust create --overwrite`). There, Material's theme enforcement throws: the
chrome install answers `INSTALL_REFUSED` → `ChromeError::Refused`, the slot pins the generation to
the frust-drawn fallback bars and logs the fix once; a segmented control logs and takes the host's
dead-slot path; the sheet fails with `PresentError::Platform`. Never a crash. `frust doctor`'s
`Plugins` block and `frust plugin list` report the pending theme edit, and the doctor row cites
this id.

The Material chrome also costs a landscape phone roughly half its height to the top bar and
`BottomNavigationView`; there is no `NavigationRail` arm yet.

**Applies to**: Android apps using native-widgets whose activity theme is in none of the
`Theme.Material3`, `Theme.Material3Expressive` and `Theme.MaterialComponents` families: apps
generated before the theme contribution existed, and apps that revert it. An activity on an app
style of its own that descends from one of those families works at run time, but the add refuses it
and the doctor row stays (both read the activity theme by name).

**Why accepted**: Material's own enforcement is the only reliable signal, and the fallback keeps
the app usable; the fix is one theme parent in the app, which a re-run of
`frust plugin add native-widgets` writes when the app has `FrustAppTheme`.

**Evidence**: `plugins/native-widgets/src/android/chrome.rs`'s *Install, refusal and the theme
requirement*; `crates/frust-drive/src/plugin/mod.rs`'s `Contribution::AndroidThemeParent` and
`PluginAddError::AndroidAppThemeMissing`; `crates/frust-drive/src/doctor/plugins.rs`
(`THEME_LIMITATION`) and its tests; `controls/segmented.rs`'s Android arm; `platform/android/build.gradle.kts` (THEME
REQUIREMENT); device gates on iPhone SE (iOS 26.7.1), Xiaomi 12 (Android 16), Pixel 5 (Android 14)
and macOS; release APK cost: the Material pin alone is +116,211 B (the figure in
`platform/android/build.gradle.kts`); the whole gate app (Material plus chrome code, demo code and
gate icons) is +1.44 MB universal against a build without them (resources.arsc +594 KB, dex +166 KB,
arm64 .so +141 KB), and R8 binds.

### `native-chrome-android-bitmap-icons` — Android chrome icons are bitmaps; symbol-only icons and menu-item icons are not drawn

**Observed**: Android tab, action and leading icons travel as PNG bytes (`setIcon`). A
`TabIcon::Bytes`, or the bytes half of a `TabIcon::AppleSymbolWithBytes`, draws on Android, in a
tab, an action, a toolbar entry or `Leading::Icon`. An Apple SF Symbol alone has no Android
rendering, so a `TabIcon::AppleSymbol` tab or action shows its title alone and `Leading::Symbol`
(or `Leading::Icon` with a symbol-only icon) shows no leading item (encoded `"none"`). A bottom item
has one icon (a tab's selected-state icon is unused) and a menu item's icon is not shown.

**Applies to**: `native_scaffold` on Android, for symbol-only icons and menu items.

**Why accepted**: there is no cross-platform symbol vocabulary to map; apps give a symbol plus
bytes (`TabIcon::apple_symbol_with_bytes`) or bytes alone for Android, and the title keeps every
item reachable.

**Evidence**: `plugins/native-widgets/src/android/chrome.rs`'s *Icons*;
`chrome/mod.rs`'s `Leading::Symbol` and `Leading::Icon` docs; `api/builders.rs`'s
`TabIcon::AppleSymbolWithBytes`; the OnePlus 9 (Android 15) chrome-additions row of
`examples/native-widgets-demo/README.md` (the symbol-plus-bytes icons draw).

### `native-chrome-single-surface-containment` — one frust surface serves every chrome tab; iOS navigation controllers have no stack

**Observed**: the iOS chrome re-roots the window into a `UITabBarController` of
`UINavigationController`s and moves the one frust `UIViewController` into the selected page, so tab
state lives in the frust tree, not in per-tab UIKit stacks: there is no native push animation and
`Leading::Back` is a custom item reporting `BackPressed`. Tab selection is native and optimistic:
a tap selects at once and stays pending for a ~250 ms settle window; if the app's spec names
another tab by then, the bar snaps back to it, so an app must confirm in `on_tab_select`. While a
toolbar is shown the iOS tab bar is hidden.

**Applies to**: iOS `native_scaffold`. Android and the frust-drawn fallback are fully controlled
(no optimism, no settle).

**Why accepted**: frust owns routing and its single surface cannot be duplicated per
tab; native selection is what keeps the Liquid Glass lens animation. The toolbar hide is chosen
because frust pushes never hide the tab bar the native way and the toolbar would sit behind it.

**Evidence**: `plugins/native-widgets/src/apple/chrome.rs`'s *Selection*, *Toolbar* and
*Limitations* sections; a device gate on iPhone SE (iOS 26.7.1).

### `native-tab-bar-bare-no-liquid-glass` — `native_tab_bar` is a bare `UITabBar`, so it never gets iPadOS 18+'s top placement or the Liquid Glass scroll-edge effect

**Observed**: `native_tab_bar` builds and drives a bare `UITabBar` directly from Rust —
deliberately never a `UITabBarController` (`plugins/native-widgets/src/controls/tab_bar.rs`'s module doc, *A bare bar, never a
`UITabBarController`*): frust owns screen ownership and routing, so the bar reports a tap and
nothing more. iPadOS 18's top-placed tab bar and the floating glass bar both live on
`UITabBarController`'s adaptive presentation, which a bare `UITabBar` has no access to — on iPadOS
this control stays a bottom bar with no Liquid Glass regardless of OS version, exactly as
`plugins/native-widgets/README.md`'s tab-bar paragraph already states. The delegate wiring
(`UITabBarDelegate.tabBar:didSelectItem:` on the one target class,
`plugins/native-widgets/src/apple/events.rs`) is the whole surface UIKit gives a bare bar —
nothing there can opt into the controller-level chrome either.

**Applies to**: `native_tab_bar` on iPadOS, every OS version; the bar always renders at the bottom,
never atop content, and never gains the translucent glass material a `UITabBarController` gets
automatically on iPadOS 18+/26.

**Why accepted**: adopting `UITabBarController` to get the adaptive placement would hand it screen
and navigation ownership frust's own `Router` already owns — the whole
reason this control is a bare bar in the first place. Nothing about the bare-bar shape can be
patched onto the controller-only chrome without reversing that decision.

**Evidence**: `plugins/native-widgets/src/controls/tab_bar.rs`'s module doc, *A bare bar, never a
`UITabBarController`*; `plugins/native-widgets/README.md`'s tab-bar paragraph ("On
iPadOS the bare bar stays at the bottom and gets no Liquid Glass — the iPadOS 18 top tab bar and
the floating glass bar are `UITabBarController` features");
`plugins/native-widgets/src/apple/events.rs`'s `UITabBarDelegate`/`tabBar:didSelectItem:` wiring.

### `native-widgets-alert-busy-slot-unobserved-host-teardown` — a presenting host torn down through a path the arm cannot observe leaves the alert's Busy slot held indefinitely

**Observed**: both Apple alert arms document a teardown path their resolution mechanism cannot see: macOS's `NSWindowWillCloseNotification` fires only on a real window close, not `orderOut:` (hidden, not closed — `appkit_alert.rs`'s *Not observed*); on iOS the app replacing the presenting controller chain outside UIKit's own dismissal path removes the alert with no callback the arm can see (`apple_alert.rs`'s *Not observed*). In both cases the presentation stays pending in its slot of `present::ACTIVE` (the process-wide Busy slots: one sheet, one alert above it) until `present::dismiss` resolves it `Dismissed` or the caller drops the `Presentation` future. With the alert slot held, every later `show_native_alert`/`show_native_alert_into` and every `show_native_sheet`/`show_native_sheet_into` answers `PresentError::Busy` until then (a Busy refusal is logged at warn with the live presentation's generation and age); toasts take no slot and are unaffected.

**Applies to**: `show_native_alert`/`show_native_alert_into` on macOS and iOS/iPadOS — an app that hides rather than closes its presenting window (macOS `orderOut:`) or replaces a presenting controller chain outside UIKit's dismissal path (iOS) while an alert is live.

**Why accepted**: no watchdog by design — a long-lived alert (a slow user decision) is legitimate, so a timeout would misfire on the common case to guard the rare one; `dismiss` and dropping the future are the caller's two ways out.

**Evidence**: `plugins/native-widgets/src/present/appkit_alert.rs` *Not observed*; `plugins/native-widgets/src/present/apple_alert.rs` *Not observed*; `plugins/native-widgets/src/present/mod.rs` module doc (the contract's slot-release bullet).

**Workaround**: close (not hide) the presenting window on macOS while an alert may be live; call `dismiss` before tearing down a presenting controller chain on iOS.

### `native-widgets-android-alert-theme-from-activity` — the Android alert's light/dark appearance follows the hosting `Activity`'s theme, not the app's `Brightness`

**Observed**: `FrustNativePresenter.kt` builds the dialog with `AlertDialog.Builder(activity)`; the framework dialog's light/dark styling resolves from the hosting `Activity`'s own theme attributes, not from `frust::Theme`'s `Brightness`, unlike the native-widgets controls (whose theme ladder reads `frust::Theme` directly).

**Applies to**: `show_native_alert`/`show_native_alert_into` on Android.

**Why accepted**: the arm is framework-only by decision (no AppCompat/Material theming), and `android.app.AlertDialog` offers no per-dialog brightness without a themed context this crate does not construct.

**Evidence**: `plugins/native-widgets/platform/android/src/main/kotlin/dev/frust/nativewidgets/FrustNativePresenter.kt` (`AlertDialog.Builder(activity)`); `plugins/native-widgets/src/present/android_alert.rs` module doc. Seen on a Pixel 5 (Android 14, `7b299d189`, 2026-11-28): with the system in dark mode and the demo set to its light theme, the three-role alert is drawn dark over the light page (`examples/native-widgets-demo/README.md`, *Device status*).

### `native-widgets-alert-drop-leaves-platform-ui` — on iOS a successor that displaces a sheet mid-swipe can get `NoHost`, and a cancelled swipe leaves a sheet nobody can answer

**Observed**: dropping a `Presentation` frees its Busy slot but not the platform UI, and a later request takes the abandoned one down first (stated in `docs/native-widgets/presentations.md` and in the *A displaced presentation* module docs of `apple_alert.rs` and `apple_sheet.rs`). On iOS that hand-off has one accepted race: a successor request arriving while the user's swipe is still animating a displaced sheet away resolves it at once (`DisplacedAction::ResolveAndContinue`, `apple_host.rs`) without waiting for that animation, so the successor's own presentation attempt can find UIKit still mid-transition and resolve `PresentError::NoHost` instead of showing. If the user's swipe is then cancelled, the old sheet is back on screen with no live entry to answer it, and only another swipe removes it: a further programmatic `dismiss` cannot.

**Applies to**: iOS/iPadOS apps that drop a sheet's future (or replace a sheet) while the user may be swiping it away.

**Workaround**: keep the sheet's `Presentation`, take it down with `dismiss` on its handle, and present the successor only after that future resolves (it resolves `Dismissed(User)` if the user's swipe finishes first). A successor requested before then is refused `Busy` instead of displacing the sheet. Read from the code, not run on a device.

**Why accepted**: waiting for the platform's dismissal animation would block the successor on a transition the user controls; the race is narrow and the common path (dismiss, then present) is unaffected.

**Evidence**: `plugins/native-widgets/src/present/apple_host.rs` (`DisplacedAction`, `displaced_action`, the `LivePresentation::dismiss` doc); `apple_alert.rs`'s and `apple_sheet.rs`'s `take_down`; the contract in `present/mod.rs`; `docs/native-widgets/presentations.md`.

### `native-sheet-ipad-regular-width-detents` — a page sheet in a regular-width iPad window ignores detents

**Observed**: UIKit presents a page sheet in a regular-width iPad window as a centered form sheet at a fixed size, not at any of its configured detents; only an edge-attached presentation — compact width, or compact height with `prefersEdgeAttachedInCompactHeight` — rests at its detents. The arm configures `sheetPresentationController.detents` regardless (they take effect the moment the window turns compact — Slide Over, Split View) and never fakes parity between the two idioms.

**Applies to**: `show_native_sheet`/`show_native_sheet_into` on iPadOS whenever the presenting window is in regular width (full-screen or a large Split View pane).

**Why accepted**: the API never promises detent parity across idioms; it is a UIKit presentation-controller rule, not a bug this crate's arm can route around without abandoning `UISheetPresentationController` (and the page-sheet chrome that comes with it) for a hand-built modal.

**Evidence**: `plugins/native-widgets/src/present/apple_sheet.rs`'s module doc, *iPad in regular width ignores detents*; `plugins/native-widgets/src/present/mod.rs`'s `Detent` doc.

**Workaround**: none — design sheet content to read well at both a compact edge-attached presentation and a regular-width centered form sheet; never rely on detent changes firing on an iPad in regular width.

### `native-toast-android-behind-dialog` — an Android toast shown while a sheet or alert is up draws behind it, and its timer keeps running

**Observed**: `show_native_toast` on Android shows a Material `Snackbar` in a layer added to the
Activity's content view. A sheet (`BottomSheetDialog`) or an alert (`AlertDialog`) is its own
window above that view, so a toast shown while one is up draws behind the dialog window: under its
dim, hidden where the dialog covers it, and out of reach of a tap until the dialog goes. The toast takes no slot and its duration is not paused: it can time out (resolving
`ToastOutcome::TimedOut`) while hidden.

**Applies to**: `show_native_toast`/`show_native_toast_into` on Android while a native sheet or
alert is live. iOS draws its capsule in the key window; that arm has not yet been run on a device.

**Why accepted**: the toast is deliberately independent of both slots (never `Busy`, never waiting),
and a toast above a dialog would need a window of its own.

**Workaround**: show the toast after the sheet or alert resolves, or put the message in the
dialog.

**Evidence**: `plugins/native-widgets/platform/android/src/main/kotlin/dev/frust/nativewidgets/FrustNativePresenter.kt`'s
*The toast* ("a toast shown while one is up draws behind it"); `plugins/native-widgets/src/present/toast.rs`'s
*The contract*; the OnePlus 9 (Android 15) chrome-additions row of `examples/native-widgets-demo/README.md` ("a toast draws behind a sheet or alert dialog").

### `native-toast-phones-only` — `show_native_toast` is unsupported on macOS and every desktop and web target

**Observed**: the toast has two arms, Android (`android_toast`, a Material `Snackbar`) and
iOS/iPadOS (`apple_toast`, a plugin-owned capsule). Every other target, macOS included, answers
`PresentError::Unsupported` at once, from both `show_native_toast` and `show_native_toast_into`.

**Applies to**: `show_native_toast`/`show_native_toast_into` on macOS, Linux, Windows and web.

**Why accepted**: macOS has no system toast idiom to wrap; a frust-drawn toast serves those targets.

**Evidence**: `plugins/native-widgets/src/present/toast.rs`'s *Platform arms*;
`plugins/native-widgets/src/present/unsupported.rs`; the host test
`the_toast_forms_are_unsupported_off_android_and_ios_and_never_busy` in
`plugins/native-widgets/src/api/present.rs`.

### `native-chrome-ios-badge-navigation-bar-only` — iOS shows action badges only on top-bar actions, and only on iOS 26 and later

**Observed**: `ActionItem::badge` on iOS sets `UIBarButtonItem.badge`, which UIKit draws in
navigation bars only and which exists from iOS 26. The arm looks the API up at run time
(`respondsToSelector`) and shows no badge where it is missing, logging that once at debug level. A
badge on a toolbar entry is therefore not shown on iOS. Android (a Material badge on the top-bar
item or the toolbar button) and the frust-drawn bars show both. The top-bar half is seen on a
device (iPhone 13 mini, iOS 27.2): the bell's badge draws its count. A toolbar badge and a phone
before iOS 26 are read from the code and UIKit's documentation.

**Applies to**: `native_scaffold` on iOS/iPadOS: toolbar badges on every version, and every badge
before iOS 26.

**Why accepted**: the badge is UIKit's own; drawing one over a bar item by hand would fight the
system bar's layout.

**Evidence**: `plugins/native-widgets/src/apple/chrome.rs`'s *Badges, prominence and icons*;
`plugins/native-widgets/src/chrome/mod.rs`'s `ActionItem::badge` doc; the iPhone 13 mini rows of `examples/native-widgets-demo/README.md`'s *Device status* (2026-11-21 and 2026-11-28).

### `native-search-placement-limited` — no bottom search placement, and the placement hint has no effect on Android

**Observed**: `SearchPlacement` has two values, `Automatic` and `NavigationBar`, both in the top
bar; there is no bottom (toolbar) placement. iOS maps `NavigationBar` onto the integrated
navigation-bar placement (iOS 16 and later); the Android arm (a collapsible search action in the
top bar) and the frust-drawn bars have one presentation each and ignore the hint. On Android, with
other actions in the bar, a long placeholder is cut short.

**Applies to**: `native_scaffold(..).search(..)`, every platform for the missing bottom placement,
Android and the frust-drawn bars for the ignored hint.

**Why accepted**: the top-bar field is the one presentation every arm has; a bottom search field
would need a toolbar arm on each platform.

**Evidence**: `plugins/native-widgets/src/chrome/mod.rs`'s `SearchPlacement` doc;
`plugins/native-widgets/src/android/chrome.rs`'s *Search*; the OnePlus 9 (Android 15) chrome-additions row of `examples/native-widgets-demo/README.md` ("a long search placeholder is cut
short").

### `native-chrome-android-floating-toolbar-overflow` — the Android floating toolbar has no overflow, so several text items squeeze the last one and push the primary off a narrow phone

**Observed**: with `ToolbarStyle::Floating`, the Android arm lays every secondary entry out in one
horizontal row inside a Material 3 `FloatingToolbarLayout`, a text button per titled entry and an
icon button per icon, each at its natural width, with no overflow menu and no scrolling. On a narrow
phone the row does not fit: on a Pixel 5 (393 dp wide) with four titled items (Info, Reviewers,
Changes, History) and a labelled primary, the pill spans the screen, the last item is squeezed to
a few letters a line (`His` / `tor` / `y`), and the primary is not on screen at all. One item and
a labelled primary fit.

**Applies to**: `ToolbarSpec::style(ToolbarStyle::Floating)` on Android with several titled items.

**Why accepted**: the floating toolbar is meant for a few actions; an overflow would duplicate the
top bar's own.

**Workaround**: give the items icons (`ActionItem::icon`), keep to a few, or use the default
`ToolbarStyle::Buttons`.

**Evidence**: `plugins/native-widgets/platform/android/src/main/kotlin/dev/frust/nativewidgets/FrustNativeChrome.kt`'s
`addFloatingToolbar`; the OnePlus 9 (Android 15) chrome-additions row of `examples/native-widgets-demo/README.md` (the floating toolbar with the labelled primary); the Pixel 5 (Android 14) row of 2026-11-28 in the same table (four titled items, a scratch build of the demo at `7b299d189`).

### `native-segmented-android-expressive-pills` — under a Material 3 Expressive theme, Android `native_segmented` draws separate pills with clipped labels

**Observed**: `native_segmented` on Android is a `MaterialButtonToggleGroup` of equal-width,
single-line segments, styled by the activity theme. Under a `Theme.Material3Expressive` theme the
group draws its buttons as separate pills, and the segment labels are clipped.

**Applies to**: Android apps using `native_segmented` whose activity theme is in the
`Theme.Material3Expressive` family (accepted by `frust plugin add`, which then leaves the theme
alone).

**Why accepted**: the theme the add writes, `Theme.Material3.DayNight.NoActionBar`, draws the
connected segments; the plugin does not override an app's chosen theme.

**Workaround**: use a `Theme.Material3` activity theme, or a frust-drawn segmented control.

**Evidence**: the OnePlus 9 (Android 15) chrome-additions row of `examples/native-widgets-demo/README.md` ("under a Material 3 Expressive theme `native_segmented` draws separate pills
with clipped labels"); `plugins/native-widgets/src/controls/segmented.rs`'s Android arm.

### `native-chrome-android-large-title-snaps` — the Android large title snaps between its heights instead of following the finger

**Observed**: `.large_title(true)` on Android is Material 3's medium collapsing top bar. The arm
collapses and expands it from the scroll state the scaffold mirrors (`.scroll(controller)`):
`setScroll` derives a lifted state, and a change of that state animates the bar to the other height.
It does not track the scroll offset, so the bar snaps rather than following the finger, and without
`.scroll(..)` it stays expanded.

**Applies to**: `native_scaffold(..).large_title(true)` on Android. iOS's large title is the
navigation bar's own and follows the finger through a mirrored scroll view.

**Why accepted**: the frust body is not an Android scrolling view, so the `CoordinatorLayout`
scroll behaviour that tracks the finger has nothing to follow; the mirrored state is what the arm
has.

**Evidence**: `plugins/native-widgets/src/android/chrome.rs`'s *Large title*; the OnePlus 9 (Android 15) chrome-additions row of `examples/native-widgets-demo/README.md` ("the bar
collapses on scroll").

### `native-sheet-view-macos-desktop-unsupported` — a native sheet with a frust view body exists on Android and iOS only

**Observed**: `show_native_sheet_view` and `show_native_sheet_view_into` resolve
`PresentError::Unsupported` on macOS, desktop and web once a `native_sheet_host` is placed;
nothing is mounted.

**Applies to**: every platform but Android and iOS.

**Why accepted**: only the Android and iOS shells host hosted surfaces; the macOS shell ignores the
hosted-surface commands, and the plugin's macOS sheet arm does not read the spec's hosted surface.

**Workaround**: a native sheet with constrained content, or a frust-drawn sheet in the page body.

**Evidence**: `plugins/native-widgets/src/present/view_sheet.rs` (`ViewSheetPlatformHost`);
`docs/shells/native-view-hosting.md` § Hosted surfaces.

### `native-sheet-view-skip-collapsed-hides` — a downward drag released at a list's top hides a dismissible view sheet

**Observed**: the sheet is built with `skipCollapsed`, so Material's behaviour applies to a drag
that frust's scroll hands over at its leading edge: released there, the sheet is hidden, which
dismisses it when `dismissible` is true. The body does not get to keep a downward drag at its top.

**Applies to**: Android sheets from `show_native_sheet_view` with `dismissible` true.

**Why accepted**: it is `BottomSheetBehavior`'s own rule for a nested-scrolling child.

**Workaround**: `.with_dismissible(false)`, or a bouncing physics, which keeps the pull in the body.

**Evidence**: `plugins/native-widgets/platform/android/src/main/kotlin/dev/frust/nativewidgets/FrustNativePresenter.kt`
(`skipCollapsed`, `SheetBodyFrame`); `FrustHostedSurfaceView.kt`'s *Nested scrolling*.

### `native-sheet-view-drag-control-taken` — a vertical drag control in a view sheet's body that is not a scroll is taken by the sheet

**Observed**: the hosted view offers a vertical drag to the sheet whenever frust consumed nothing
for it past the touch slop. A slider, a reorder handle or any vertical drag widget that does not
report scroll consumed therefore loses the drag to the sheet after the slop, and frust gets a
`Cancel`.

**Applies to**: vertical drags inside the body of an Android view sheet.

**Why accepted**: the shell only learns of consumption through the event pass's `scroll_consumed`,
which scroll surfaces report and other drag widgets do not.

**Workaround**: keep such a control out of a view sheet's body, or use a horizontal control.

**Evidence**: `FrustHostedSurfaceView.kt`'s *Nested scrolling*; `EventCtx::report_scroll_consumed`
(`crates/frust-core/src/event/ctx.rs`).

### `native-sheet-view-single-pointer` — a view sheet's body receives one pointer, so pinch and other multi-touch widgets do not work there

**Observed**: the hosted view forwards a single finger to the body. A second finger is not delivered,
so a pinch, a two-finger rotate or any other multi-touch widget in the body sees one contact only.

**Applies to**: the body of an Android view sheet. The iOS hosted view forwards its first contact
the same way.

**Why accepted**: on Android the sheet's bottom-sheet behavior arbitrates one touch stream, and the
body's events are replayed to frust as one pointer; on iOS the hosted view forwards one contact
per gesture.

**Workaround**: keep multi-touch widgets out of a view sheet's body, or offer single-finger controls.

**Evidence**: `FrustHostedSurfaceView.kt`'s *Nested scrolling*; the rustdoc of
`show_native_sheet_view`.

### `native-sheet-view-device-unchecked` — four view-sheet paths are not checked on a device

**Observed**: the view sheet page was checked on one Pixel 5 (Android 14, 2026-12-19; see the
"View sheet page" table in `examples/native-widgets-demo/README.md`), including a body with no
scroll view. Not checked there: Japanese composition in a text field in the sheet, a real TalkBack
gesture with speech (the accessibility row ran through a UiAutomation probe), a window marked
`FLAG_SECURE`, and any second phone. These are covered by host tests of the shell and plugin
contracts only.

**Applies to**: Android view sheets.

**Why accepted**: the device checks are owed; this entry is deleted when they pass.

**Evidence**: the dated table above; `crates/frust-shell-android/tests/hosted_surface.rs`,
`crates/frust-shell-android/tests/ime_editor_contract.rs`,
`crates/frust-widgets/tests/hosted_semantics_actions.rs`.

### `native-sheet-view-ios-keyboard-shortens-layout` — with the keyboard up in a small-detent iOS view sheet, controls below the focused field are covered

**Observed**: the hosted view has no inset channel. The keyboard's overlap with the view is taken
off the layout height reported to the body, so the body shortens and scrolls its focused field
above the keyboard. At the medium detent with the keyboard up, a control below the focused field
(the demo's Save button) is covered until the sheet is dragged to large.

**Applies to**: iOS sheets from `show_native_sheet_view` whose body has a text field, at a detent
the keyboard overlaps.

**Why accepted**: the shell reports one size per hosted view and has no keyboard-inset report for
a hosted body.

**Workaround**: put the fields at the top of the body, or open the sheet at the large detent.

**Evidence**: `FrustHostedSurfaceView.swift`'s *Size*; row 4 of the iPhone table in
`examples/native-widgets-demo/README.md`.

### `native-sheet-view-ios-touch-not-resampled` — touches in an iOS view sheet's body are delivered as they arrive, not resampled to the frame

**Observed**: the main surface's touches are buffered and resampled to the display frame when the
resampler is on. A touch on the hosted view is delivered at once, synchronously, because the
caller needs the consumed scroll in the answer. A drag in the body therefore moves at the touch
rate, not the frame-aligned rate.

**Applies to**: the body of an iOS view sheet.

**Why accepted**: the sheet's drag hand-off decides on each move from what frust consumed, which a
buffered delivery cannot answer.

**Evidence**: `crates/frust-shell-ios/src/ffi_glue.rs` (`dispatch_hosted_touch`);
`FrustHostedSurfaceView.swift`'s *Drag hand-off*.

### `native-sheet-view-ios-device-unchecked` — four iOS view-sheet paths are not checked on a device

**Observed**: the view sheet page was checked on one iPhone 13 mini (iOS 27.2, 2026-12-20; see the
"View sheet page (iPhone, 2026-12-20)" table in `examples/native-widgets-demo/README.md`). Not
checked there: VoiceOver with speech (the accessibility row read the tree through a driver),
rotation, an iPad, and memory over repeated opens (ten open and close cycles left no native
slot, but memory was not measured). A cancelled swipe and a second iPhone were not run either.

**Applies to**: iOS view sheets.

**Why accepted**: the device checks are owed; this entry is deleted when they pass.

**Evidence**: the dated table above; `crates/frust-shell-ios/tests/hosted_surface.rs`,
`crates/frust-shell-ios/tests/swift_contract.rs`.

### `native-sheet-view-nested-views-not-shown` — an OS control or an overlay inside a view sheet's body is not shown

**Observed**: an OS control (`native_segmented`, `native_date_picker` or any other platform view) placed in the body of `show_native_sheet_view` takes its layout space and shows nothing. An overlay opened from inside the body is not shown either. Neither case panics or logs a line.

**Applies to**: the Frust body of an OS sheet, on Android and iOS.

**Workaround**: draw the control with Frust widgets, or show that screen as an ordinary pushed page, where OS controls and overlays work.

**Why accepted**: the body is a hosted surface, painted into a scene of its own. Overlays registered inside it are dropped, and its platform views and input shields are not published to the shell. This is outside the first version of hosted surfaces.

**Trigger for removal**: hosted surfaces publish the platform views and the overlays of their subtree.

**Evidence**: `crates/frust-core/src/hosted_surface.rs` (module docs, "Not in v1"); `crates/frust-core/src/widget.rs` (`absorb_hosted`, `register_overlay`); [core/overlay-portal.md](../core/overlay-portal.md).
