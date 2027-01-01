# Native Presentations: Alerts, Sheets and Toasts

Host-owned UI requested imperatively: the substrate, the per-platform arms, slots and outcomes.

Owning crates: `plugins/native-widgets` (`present/`)

Read when: changing `show_native_alert`, `show_native_sheet`, `show_native_toast`, a presentation
slot or an outcome.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `present/mod.rs` | The presentation substrate, platform-independent: `AlertSpec`/`SheetSpec` and their outcome types, `PresentError`, the `Presentation<T>` future and its generation-guarded one-shot channel (`oneshot.rs`), the two process-wide slots (one sheet, one alert above it), `SheetSender` (a sheet's resolver, which cancels the alert over it first), and the `AlertHost`/`SheetHost` seams selected per OS by `cfg` — including `UnsupportedSheet`, the refusing sheet arm |
| `present/toast.rs` | The toast kind, outside both slots: `ToastSpec`/`ToastDuration`/`ToastOutcome`, the `ToastHost` seam, the single `CURRENT` record a newer toast replaces, and the outcome mapping |
| `present/apple_host.rs` | Shared by every Apple arm: `on_main` (the main-queue hop), `presenting_anchor` (host discovery — the topmost view controller on iOS, the key/main/first-visible non-sheet window on macOS), the `LIVE` generation-tagged guard, and the `LivePresentation::dismiss(then)` seam that takes down a presentation displaced by a newer request before the newer one presents (`displaced_action` is its pure decision) |
| `present/apple_alert.rs` / `present/apple_sheet.rs` / `present/apple_toast.rs` | The iOS/iPadOS arms: a `UIAlertController` (an iPad action sheet anchored as a popover), a plugin-owned controller presented as a page sheet under `UISheetPresentationController` (for a view sheet it also places the shell's hosted surface view in a container below the title), and a plugin-owned capsule view in the key window above the root view controller's view |
| `present/appkit_alert.rs` | The macOS alert arm: an `NSAlert` presented as a window sheet |
| `present/android_host.rs` + `present/android_alert.rs` | The Android alert arm: the Kotlin `FrustNativePresenter` object (tracking the resumed `Activity` via the manifest-declared `FrustNativePresenterInitProvider`) building a framework `android.app.AlertDialog`, answered through its one `nativeOnOutcome` export; at most one live entry per `LiveKind` (alert, sheet, toast) |
| `present/view_sheet.rs` | The platform-neutral plumbing of a view sheet: the process-wide registry of the placed host and the live body, the `native_sheet_host` view that mounts the body as a hosted surface, and `ViewSheetPlatformHost`, the arm a view sheet presents through (the Android or the iOS sheet arm, else `UnsupportedSheet`) |
| `present/android_sheet.rs` | The Android sheet arm: a Material `BottomSheetDialog` built by the same `FrustNativePresenter` (`showSheet`/`dismissSheet`/`selectSheetDetent`), resolved through `nativeOnOutcome`; a detent change (`OUTCOME_DETENT`) and an event row's tap (`OUTCOME_ROW`) are non-terminal; for a view sheet it also hosts the body's surface view in the dialog and returns it when the sheet ends |
| `present/android_toast.rs` | The Android toast arm: a Material `Snackbar` the presenter shows (`showToast`/`dismissToast`, plain statics, so the export set is unchanged) in its own `ToastLayer` above the chrome, anchored above `FrustNativeChrome.toastAnchor` while a bar shows |
| `present/unsupported.rs` | The alert arm off Android/iOS/macOS without `frust-api` (desktop Linux, Windows, web) and the toast arm off Android/iOS (macOS included) |

## Data Flow

- **Native presentations** (`present/`): submit → validate the spec → claim a process-wide slot and
  stamp a fresh, never-zero generation → on its main thread (the Apple arms hop there, the Android
  runtime is already confined to it), the platform host discovers its presenting host and parks the
  live presentation under that generation → exactly one terminal outcome returns through the
  generation-guarded one-shot, and any callback for another generation is dropped → the slot is
  released before the caller is woken, so its continuation may present again. There are two slots,
  one sheet and one alert above it: an alert requested while a sheet is live presents over that
  sheet (the confirmation a sheet row opens), and everything else — a second alert, a second sheet,
  a sheet while an alert is live — answers `Busy` at once, with no queueing. When a sheet ends with
  its alert still up, the sheet's resolver (`SheetSender`) has the alert arm cancel it first
  (`AlertHost::cancel`), so the alert resolves `Cancelled` before the sheet's own outcome. Dropping
  the `Presentation` future frees the slot but not the platform UI; a later request takes that
  displaced presentation down first, its outcome discarded, so two of a kind never show stacked (on
  iOS the newer one presents from the displaced one's dismissal completion).
  On iOS one race is accepted (`native-widgets-alert-drop-leaves-platform-ui` in LIMITATIONS.md):
  a successor that arrives while the user's swipe is still animating a displaced sheet away
  resolves it at once (`DisplacedAction::ResolveAndContinue`), so the successor can find UIKit
  mid-transition and resolve `PresentError::NoHost`, and if that swipe is then cancelled the old
  sheet is back on screen with no live entry, removable only by another swipe. A sheet's detent
  changes stream to `SheetSpec::on_detent`, and taps on the rows `SheetSpec::on_row_tap` names
  stream to their listeners (Android `OUTCOME_ROW`, row key `action<i>Event`) while the sheet
  stays up; neither is an outcome.

  | Platform | Alert dismissal | Alert action mapping | Alert `style`/`anchor` |
  |----------|-----------------|----------------------|------------------------|
  | macOS | Return → the first action; Escape → the Cancel-role action; no click-away: `Cancelled` only when a sheet ends | one `NSAlert` button per action, in spec order | ignored — no action-sheet idiom |
  | iOS/iPadOS | `Cancelled` only on an iPad popover's outside tap | UIKit places the Cancel-role action itself | `ActionSheet` on iPad requires `anchor` (`InvalidSpec` without one) |
  | Android | back key / outside tap → `Cancelled`, only when `cancelable` | Cancel → negative, then neutral, then positive; Default/Destructive → positive, then neutral, then negative | ignored — `android.app.AlertDialog` has no action-sheet idiom |

  The Android sheet (`BottomSheetDialog`, one half-expanded ratio at a time; `largest_undimmed` and
  `scrolling_expands` ignored) resolves the same outcomes through `nativeOnOutcome`. Material-backed
  views (sheet, segmented) are built under the Kotlin-internal `FrustMaterialContext.wrap` (not on
  the JNI-facing factory): a `ContextThemeWrapper` of the Activity's manifest theme with the
  night-qualified configuration that `create_control` hands Kotlin (which has no Material theme of
  its own). The iOS sheet resolves `Action(id)` after it has finished dismissing itself,
  `Dismissed(User)` on a swipe-down (only when `dismissible`), `Dismissed(Programmatic)` through its
  `SheetHandle`, and `HostLost` when its scene disconnects or its presenter is torn down. Custom
  detents need iOS 16 (older systems substitute the nearest medium/large detent). A page sheet in a
  regular-width iPad window is a centered form sheet that ignores detents
  ([LIMITATIONS.md](../LIMITATIONS.md)'s `native-sheet-ipad-regular-width-detents`).

  A toast (`show_native_toast`) is the third kind and takes neither slot: it is never `Busy` and
  never waits for or takes down an alert or a sheet. At most one is current; a newer toast replaces
  it, the replaced one resolving `Dismissed` once the platform accepted the new one. It resolves
  `TimedOut` when its duration runs out (`OUTCOME_TIMED_OUT` on Android), `Action` on its one
  action, and `Dismissed` on a swipe, `dismiss` or host loss; durations cross the FFI as
  milliseconds, a custom one clamped to `ToastDuration::MIN`..`MAX`. Both phone arms draw above the
  plugin's chrome and the keyboard and below a presented dialog or sheet: Android's `Snackbar` in
  its own `ToastLayer`, iOS's capsule in the key window above the root view controller's view.

  Where a kind has no native arm, an alert (Linux, Windows, web) and a plain sheet (those and
  macOS) are [drawn by Frust](drawn-presentations.md); a toast there, or either without a host or
  `frust-api` or with drawing off, resolves `PresentError::Unsupported` and warns once per kind and
  process.

Row looks and `Detent::Content`: [sheet-actions-and-detents.md](sheet-actions-and-detents.md).

## Sheets with Frust Content

A native sheet's own content is a title, a message, an image and action rows. A sheet whose body is
a frust view is a second form (Android and iOS):

- **View sheet.** `show_native_sheet_view` / `show_native_sheet_view_into` take a `SheetSpec` with a
  title, detents and the grabber (a message, image or action row beside the body is `InvalidSpec`)
  and a builder for a `View<()>`. The body mounts under `native_sheet_host(child)`, which the app
  places once above its navigator (none placed: `PresentError::NoViewHost`), and is drawn on a
  hosted surface placed in the Material `BottomSheetDialog` on Android, or in a clipping container
  filling the safe area below the title of the page sheet on iOS (see
  [native-view-hosting.md](../shells/native-view-hosting.md)). macOS and every other target answer
  `Unsupported`. Two `Platform` errors name no platform: a shell without hosted surfaces refuses
  before presenting (on iOS, no `FrustViewHost` class answering the hosted-surface class messages),
  and a surface not ready within two seconds closes the sheet with the timed-out error. Dropping
  the `Presentation` dismisses the sheet.
- **View sheet lifecycle.** One process-wide slot holds the placed host's token and the live body
  (at most one sheet is live, so one body slot suffices); each change is generation-checked and
  requests a frame, whose rebuild lets the host follow. The body builder runs only in the host's
  build on the UI thread. A request with no host placed resolves `NoViewHost` and presents nothing;
  otherwise it takes the sheet slot like a plain sheet (`Busy` while one is live) and mounts the
  body once the arm accepted it. Either half of the presentation's channel ending releases the slot
  and unmounts the body; dropping the `Presentation` before it resolves dismisses the native sheet
  and unmounts the body, so a sheet never stays up empty.
- **What stays native.** The title, the grabber, the detents and every way to close the sheet
  (Back, a drag down, `dismiss`) belong to the Material sheet; the body draws only below the title.
  An OS control or an overlay inside the body is not shown
  ([`native-sheet-view-nested-views-not-shown`](../limitations/native-widgets-chrome-presentation.md)).
  A close ends the sheet as `Dismissed(User)` or, through the handle, `Dismissed(Programmatic)`.
  On iOS the arm asks the shell for the body's view about every 16 ms after presenting, keeps it
  hidden until its container has a size, and hands it back before the outcome on every ending.
- **Keyboard and screen reader.** The body's text fields take the keyboard. On Android the sheet
  moves up to keep a focused field above it; on iOS the sheet stays put and the body's layout height
  is shortened by the keyboard's overlap, so at a small detent controls below the focused field stay
  covered until the sheet is enlarged (`native-sheet-view-ios-keyboard-shortens-layout`). While the
  sheet is open the accessibility tree is the body's (text, fields, buttons) and the page's own
  controls are not listed; a platform `Focus` or `Click` on a body node reaches it as pointer
  events. Checked on a Pixel 5 (Android 14, 2026-12-19, rows 2, 4 and 9 of the View sheet page table
  in `examples/native-widgets-demo/README.md`); row 9 used a UiAutomation probe, not TalkBack
  speech, and a composed (Japanese) entry was not run. On iOS the tree is the body's too, under the
  hosted view's own element, and the body's nodes carry their on-screen frames. Checked on an
  iPhone 13 mini (iOS 27.2, 2026-12-20, "View sheet page (iPhone, 2026-12-20)" in the same
  README), including a composed romaji entry; VoiceOver speech was not run.
- **Scrolling.** On Android an upward drag expands the sheet before the body scrolls; a drag the
  body cannot take moves the sheet. A scroll view at its edge hands it over under the default
  clamping physics; bouncing physics keeps the pull as overscroll, and `yield_drag_at_edge()` also
  skips the edge stretch. On iOS the hosted view's drag recognizer begins when frust consumed scroll
  past the touch slop and fails otherwise, so the sheet's own pan takes the drag: a list scrolls
  with the sheet at its detent, a list at its top moves the sheet with the finger, and a body with
  no scroll view moves the sheet between detents. A slow edge drag released short of a dismissal
  springs back and a flick dismisses, which is UIKit's own sheet behaviour.

Alternatives:

- **The native sheet for confirmations.** The message may carry composed text.
- **beUI `bottom_sheet` inside the scaffold body** (`plugins/beui`), for macOS and desktop, where a
  view sheet is `Unsupported`, or a sheet that must live in the page. It is frust-drawn, so it
  cannot cover the native bars, and over native controls it shows them through its scrim unless
  `FRUST_OVERLAYS` is on (`native-controls-frust-modal-under-native-views`). Mounted in a `Stack` it
  gets no back press of its own. On a page pushed onto a navigator a `back_fallback` alone is not
  enough, because the navigator takes Back first: push the page with `PushOptions::can_pop` (false
  while the sheet is up) and `dismiss_signal`, and keep a `back_fallback` for a page with no
  navigator. The demo's Frust parts page is the worked example (OnePlus 9, Android 15, 2026-12-14,
  row 5 of the Frust parts table in `examples/native-widgets-demo/README.md`).
- **A pushed page** when the content needs the whole screen, or the app runs where a view sheet
  is `Unsupported` (everything but Android and iOS).

## Key Types

| Type | Purpose |
|------|---------|
| `show_native_alert` / `show_native_alert_into` | App-facing alert entry points: the awaitable form, and the events-as-signals form writing the outcome into an app `RwSignal` once |
| `show_native_sheet` / `show_native_sheet_into` / `show_native_toast` / `show_native_toast_into` | The same two forms for a sheet and a toast |
| `show_native_sheet_view` / `show_native_sheet_view_into` / `native_sheet_host` | The two forms for a sheet with a frust view body, and the host view that mounts the body |
| `AlertSpec` (+ `AlertAction` / `ActionRole` / `AlertStyle` / `AnchorRect`) | A native alert's request: title, message, up to three actions, cancelable, centered-alert-vs-action-sheet style, and the popover anchor an iPad action sheet points from |
| `SheetSpec` (+ `SheetContent` / `SheetAction` / `Detent`) | A native sheet's request: constrained native content (title, message, image, up to three action rows), its detents (`Medium`/`Large`/`Custom(fraction)`/`Content`), selected detent, grabber, dismissibility, detent listener and `on_row_tap` event rows |
| `ToastSpec` (+ `ToastDuration`) / `ToastOutcome` | A toast's request (message, at most one action, `Short`/`Long`/`Custom` duration, the iOS glass flag) and its outcome: `TimedOut`/`Action`/`Dismissed` |
| `AlertOutcome` / `SheetOutcome` / `DismissReason` | The one terminal outcome: an alert's `Action`/`Cancelled`/`Dismissed`/`HostLost`; a sheet's `Action`/`Dismissed(DismissReason)`/`HostLost`, where `DismissReason` is `User` or `Programmatic` |
| `PresentError` | Why a presentation could not be shown or complete: `Busy`/`NoHost`/`NoViewHost`/`Unsupported`/`InvalidSpec`/`Platform` |
| `Presentation<T>` / `PresentationHandle` / `SheetHandle` | The awaitable future every request answers with, the handle naming it for `dismiss`, and a sheet's handle adding `select_detent` |
