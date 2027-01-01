# Limitations: System services

App lifecycle, background tasks, timers and accessibility wrappers.

### `app-lifecycle-exit-request-desktop-only` — the exit request is asked only for a desktop close and the macOS and Windows Quit

**Observed**: `on_exit_requested` is asked for a desktop window close (including `WindowCommand::RequestClose`) and for the macOS and Windows menu Quit. It is never asked on Android, iOS or web. It is also not asked for a macOS Dock Quit, logout or shutdown, or a force quit: those reach the platform's application delegate, which does not route through the request. The answer is synchronous, unlike Flutter's `Future`.

**Applies to**: desktop only.

**Workaround**: on desktop, an app-initiated quit sends `WindowCommand::RequestClose`, which takes the close path and asks first. On mobile and web there is no cancelable exit to call.

**Why accepted**: Android and iOS exits are the OS's to decide and are not cancelable (`lifecycle.rs`, `ffi_glue.rs`), and a Dock, logout or force quit belongs to the OS. The request covers the exits frust owns.

**Evidence**: `crates/frust-shell-desktop/src/app_handler.rs` (`resolve_close_action`); `crates/frust-shell-macos/src/menu.rs` (*Quit is the exception*); `crates/frust-shell-windows/src/win32_glue.rs` (`post_close`); `crates/frust-core/src/window_control.rs` (`WindowCommand::RequestClose`).

### `app-lifecycle-no-exit-application` — the app cannot end the process itself

**Observed**: Flutter's `exitApplication(AppExitType)` has no frust counterpart. No `frust::` API lets app code end the process or the activity. The only app-initiated close is `WindowCommand::RequestClose` on desktop, which closes a window through the normal close path.

**Applies to**: every platform.

**Workaround**: on desktop, call `push_window_command(WindowCommand::RequestClose)`, which asks `on_exit_requested` first. On mobile, return control to the OS.

**Why accepted**: no mobile shell exposes an app-driven exit, and a desktop exit that skipped the close path would also skip the cancelable answer `on_exit_requested` exists to give.

**Evidence**: `crates/frust/src/lib.rs` (`push_window_command` and `WindowCommand::RequestClose` docs); `crates/frust-reactive/src/app_lifecycle.rs` (module docs).

### `app-lifecycle-ios-no-detached` — iOS never reaches `Detached`

**Observed**: the iOS shell pushes `Inactive`, `Paused` and `Resumed`, with `Hidden` synthesized between them. It never pushes `Detached`, so `on_detach` and an `on_state_change` for `Detached` never fire on iOS. The last state an iOS app is told about is `Paused`, the last state iOS announces before it may end the process.

**Applies to**: iOS only. Android pushes `Detached` from `onDestroy`.

**Workaround**: do teardown in `on_pause`, not in `on_detach`.

**Why accepted**: iOS gives the shell no notice before a process is ended, so there is no event to derive `Detached` from.

**Evidence**: `crates/frust-shell-ios/src/ffi_glue.rs` (the `pause` lifecycle mapping doc); `crates/frust-shell-android/src/lifecycle.rs` (`LifecycleFlags::target`); `crates/frust-shell-android/src/jni_glue.rs` (`destroyed` set in the `onDestroy` path).

### `time-no-firing-while-backgrounded` — timers, UI-thread futures and effects are not serviced regularly while the app is backgrounded (Android, iOS)

**Observed**: Android removes its frame callback at `onPause`; iOS pauses its display link at `willResignActive`.
The UI thread's local queue is then pumped only at some entry points (iOS `didEnterBackground` and memory
warnings, Android trim-memory), so a `spawn_local` or `spawn_local_scoped` future, a signal-driven effect, a
`ui_queue` update or a due `Timer` can stall until the app returns, though it may run earlier in one of those
pumps; do not rely on either. Work that must advance belongs on `spawn_blocking` or `spawn`, under a
`LongTask` grant too. `flush_on_background` runs a timer's callback synchronously at the first of Resumed to
Inactive or Inactive to Hidden (a timer armed while already Inactive runs at the Hidden edge: Android
`onStop`, iOS `didEnterBackground`), so it also fires on focus loss with no foreground exit: losing window
focus on desktop and web, the notification shade, a system dialog or unfocused split-screen on Android,
Control Center or a call on iOS. It is one-shot and consumed, so do not flag a timer whose delay must be
honoured while the app stays visible. Only synchronous work in the callback is sure to complete before
suspension; only a `BackgroundTask` with the plugin installed extends work it spawns (best effort on
Android). A desktop window that lost focus keeps running, so a plain timer fires on time.

**Applies to**: Android, iOS.

**Why accepted**: the shells' wakers are no-ops by design because the display tick already pumps;
background execution belongs to OS work managers.

**Trigger for removal**: both mobile shells pump the local queue regularly while backgrounded.

**Evidence**: (2026-11-09) device gate on a Pixel 5 and an iPhone 13 mini: a plain 10 s timer stayed
silent in the background and fired on resume (16744 ms on the Pixel 5, 17557 ms on the iPhone); a flagged
timer's marker file written at backgrounding survived killing the process about 2 s later on both. On
desktop a plain timer fired on time (10001 ms measured). `examples/playground/src/pages/network.rs`
(Timers block).

### `background-task-no-op-platforms` — `BackgroundTask` protects work only with the plugin, on iOS and Android

**Observed**: without the `frust-background-task` plugin installed, `frust::BackgroundTask` is a no-op on every platform
that reports itself granted and unexpired, so a write begun when the app leaves the foreground races process death.
With the plugin it is real on iOS and Android and still a no-op on desktop and web (`install()` returns `false`);
`spawn_blocking` panics on web, so the flush pattern does not apply there. On iOS Apple documents no numeric budget
(about 30 s per Apple DTS), and the system may revoke the assertion early; `expired()` reports that loss, and also a refusal.
Android limits are in `background-task-android-refusal-cases`.

**Applies to**: all platforms without the plugin; desktop, web (no protection even with it); iOS (unspecified, revocable budget).

**Workaround**: install the plugin, keep the guarded write short, write it atomically (`frust::paths`' atomic write), and
check `expired()` when the work can be abandoned or retried.

**Why accepted**: only iOS and Android offer an in-process mechanism of this kind; background execution elsewhere belongs
to OS work managers.

**Evidence**: (2026-11-09) device gate on an iPhone SE and a Pixel 5: a 200 ms database write begun from a flush
callback finished and survived killing the process about 5 s after backgrounding, on the iPhone with the guard and with
no `task expired`. A control without the guard also survived, because a write this short fits the normal suspension
delay, so the gate shows the guard works rather than that this write needed it. (2026-11-10) iPhone SE with the plugin: a
40 s guarded write begun at Home read `task expired` and finished only when the app resumed at about 48 s, so the budget
ended before 40 s; the unguarded twin also finished only on resume. `examples/playground/src/pages/network.rs` (Timers
block); `plugins/background-task`.

### `background-task-android-refusal-cases` — Android refuses or limits the `BackgroundTask` foreground service

**Observed**: the Android backend is a `shortService` foreground service. A flush-on-background callback normally runs at
the Inactive edge (`onPause`, app still visible), where a start was allowed. A timer armed while already Inactive, or
armed by an Inactive flush, runs at the Hidden edge (`onStop`); a start there right after leaving the foreground was also
allowed, under the system's `ACTIVITY_VISIBILITY_GRACE_PERIOD`. Later than that a start is expected to be refused on
targetSdk 31+ (not exercised); `begin` then reports `is_granted() == false`, never throws, and the work proceeds
unprotected. API 29-33 have no system `onTimeout`, so only the plugin's watchdog (about
150 s) ends the service there. On Android 12+ a short guard normally shows no notification (display may be deferred up to
10 s, not guaranteed); on API 29-30 a brief one may flash. Apps targeting Android 14+ must declare the foreground service
type in the Play Console.

**Applies to**: Android (start refusal on targetSdk 31+; watchdog-only on API 29-33; Play declaration on targetSdk 34+).

**Workaround**: begin the guard while the app is still visible (the Resumed-to-Inactive edge), check `is_granted()` and
`expired()`, and keep the guarded work short and atomic.

**Why accepted**: the restrictions are platform policy; the plugin degrades to the no-op guard rather than failing the app.

**Evidence**: (2026-11-10) Pixel 5, Android 14, targetSdk 36, debug and profile builds. A 40 s write begun in `onPause`
was granted and finished with the service foreground (`types=0x800`). A begin in `onStop` was granted. Twenty 25 ms
save-shaped legs plus twenty rapid ones and ten shade pulls were all granted, with no `ForegroundServiceDidNotStartInTime`,
`RemoteServiceException` or ANR. `begin` took p50 3.6 ms, max 17.1 ms in profile. A 200 s write expired at 150.04 s, the
service stopped, no ANR. `am force-stop`, `cmd activity stop-app` and `kill -9` during an in-transaction hold left
`integrity_check` ok and no row. Unguarded, 20 of 20 25 ms writes and a 40 s write also landed on this phone, so the sample
shows the guard works, not that it was needed. Notification display was not observed: the test app does not declare
`POST_NOTIFICATIONS`, so none can appear on API 33+. API 29-33 and a start after the grace period were not exercised.
`plugins/background-task`.

### `long-task-ios-short-grace-before-26` — before iOS 26 a `LongTask` gets only a short grace

**Observed**: on iOS before 26 a `frust::LongTask` holds only a UIKit background assertion and reports `LongTaskGrant::ShortGrace`: an unspecified short time after backgrounding, then `Expired`. iOS 26+ falls back the same way when the identifier is not permitted, `BackgroundTasks` is not linked, or the system refuses the task or does not start it within 3 seconds (a late start while the task is still live makes it `Long`). Seen on an iPhone 13 mini (iOS 27.3) without the identifier: `Expired` 26.5 s after backgrounding.

**Applies to**: iOS.

**Workaround**: read `grant()`, keep the work resumable, and stop on `stop_requested()`.

**Why accepted**: continued processing tasks exist from iOS 26 only.

**Trigger for removal**: iOS 26 becomes the minimum, which leaves only the refusal cases.

**Evidence**: `plugins/background-task/src/apple_long.rs` and its host tests; iPhone 13 mini (iOS 27.3), 2026-12-24.

### `long-task-ios-stop-reason-merged` — iOS does not say who stopped a long task

**Observed**: iOS does not say whether the user or the system stopped a `Long` task, so `stop_requested()` returns `CancelledOrExpired`. The `ShortGrace` fallback reports `Expired`. Seen on an iPhone 13 mini (iOS 27.3): the system row's stop button gave `CancelledOrExpired`.

**Applies to**: iOS.

**Workaround**: treat every value as "stop, then `finish(false)`", and do not tell the user they cancelled.

**Why accepted**: the system's expiration handler carries no reason.

**Trigger for removal**: iOS reports the reason.

**Evidence**: (2026-12-24) probe app on an iPhone 13 mini, iOS 27.3: a user stop and a stall expiry reached the app the same way; `plugins/background-task/src/apple_long.rs` (`watch_expiry`).

### `long-task-one-per-process` — one `LongTask` is live per process

**Observed**: a `LongTask::begin` while another task is live returns one with `LongTaskGrant::None`. It never reaches the platform, shows nothing, and nothing queues it.

**Applies to**: all platforms.

**Workaround**: run several pieces of work under one task, or begin the next after the first ends.

**Why accepted**: iOS silently drops a request submitted while a task is live, and the Android backend runs one service and one notification.

**Trigger for removal**: every backend can show and stop tasks independently.

**Evidence**: (2026-12-24) `crates/frust-reactive/src/long_task.rs` (`a_second_task_is_refused_until_the_first_ends`); Android device checks: a second job got `None`.

### `long-task-android-budget-and-declaration` — Android limits, declares and may hide a long task

**Observed**: on Android 15+ the system allows each service type 6 hours in 24, shared across the app's services of that type; then the task reports `Expired`. With the limit shortened for a test, it did not count while the app was on top. Start a task only while the app is in the foreground. Play requires a declaration for both types, `mediaProcessing` and `dataSync`. Without the notification permission the progress notification is not in the drawer, the task shows only under quick settings' "Active apps", and the app's own end notification is not posted either.

**Applies to**: Android (time limit on 15+; Play declaration on targetSdk 34+; notification permission on 13+).

**Workaround**: begin from a user action, request the notification permission, and keep the work resumable.

**Why accepted**: these are platform policy.

**Trigger for removal**: Android lifts the limit and the declaration, and shows the notification without the permission.

**Evidence**: (2026-12-24) OnePlus 9 (Android 15) and Pixel 4 (Android 13), debug build on USB power; expiry on the OnePlus 9 only. Not exercised: a background start, a phone on battery in deep Doze, a denied-permission job in the background. The `dataSync` type is not confirmed directly on Android 13, whose system dump does not print it. `plugins/background-task/README.md`.

### `a11y-click-is-positional` — an accessibility tap action lands at the centre of the node for widgets that do not answer it

**Observed**: a click action from a screen reader (an activate on TalkBack or VoiceOver) is offered to the publishing widget first as a routed `Semantics(Click)`; it is positional, a pointer tap at the centre of the node's bounds, only when no widget answers it (or the node does not advertise it, is disabled, or sits outside the open modal). A tappable child that does not cover the node's centre, or a node whose centre is covered by another view, then receives no tap. Focus is synthesized the same way.

**Applies to**: `tappable`/`button` wrappers on `semantics(child)` without `on_click`; `draggable`; catalog widgets that push several Click nodes sharing the widget's bounds (a design-pass script flagged about 60 such sites, mostly in beUI, as leads, not verified bugs); nodes inside a non-modal floated pod whose widget has no routed handler (the beUI select, tooltip and popover, the shadcn tooltip and hover card).

**Workaround**: `semantics(child).on_click(..)`, or answer `Click` in the widget at its slot; otherwise make the tappable child cover the node's centre.

**Why accepted**: a click that nothing answers still goes through the same hit-testing path as a finger, so a tappable widget works with no action handling of its own; each remaining widget is moved to the routed path as it is found. The baseline `Button`, `checkbox`, `radio`, `icon_button`, `rich_text` links and a click-accepting `drag_target` already answer it; the selection toolbar's items now answer it too, since a shown float is sent a plain routed action.

**Trigger for removal**: every in-tree Click node, including those in floats, answers the routed Click or has bounds of its own.

**Evidence**: `crates/frust-core/src/app/semantics.rs` (click delivery) and `crates/frust-widgets/src/semantics.rs` (`on_click`, `tappable`); the "A11y activation" rows of the gate table in `examples/playground/README.md` (TalkBack on an Android device, VoiceOver on an iPhone and on macOS: "Arrow up" answers the activation, "Plain tile" falls back to a tap).
