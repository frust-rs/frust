# frust-background-task

Keeps a short piece of work alive after your app leaves the screen. Backs
`frust::BackgroundTask` with a real platform service; without this plugin the
guard is a no-op. It also backs `frust::LongTask`, for one long, user-started
job: see [Long tasks](#long-tasks).

More about Frust: <https://frust.dev> and <https://github.com/frust-rs/frust>.

Like every frust **platform plugin**, this crate is added to your app's own
`Cargo.toml` alongside `frust`; the `frust` facade does not re-export it.

## Add it

Run `frust` with no arguments in your project to open the workbench, and add
`background-task` from its Add Plugin dialog (or run `frust plugin add background-task` from a shell). That adds the Cargo dependency and,
on Android, wires the Gradle module. Then call
`install()` once, from the app's setup block or the root `Component::init`:

```rust
frust::app!(MyApp, setup = {
    frust_background_task::install();
});
```

Both places run on the UI thread after the reactive runtime exists. `install()`
returns whether a backend was installed, so a repeat call after Activity
recreation returns `false` harmlessly. A `BackgroundTask::begin` before
`install()` is the core no-op guard.

## Use it

For short work, app code only touches `frust::BackgroundTask`. Take the guard on the UI
thread, inside a flush-on-background callback, and move it to the blocking work:

```rust
let task = BackgroundTask::begin("Saving");
spawn_blocking(move || {
    write_to_disk();
    drop(task);
});
```

| Platform | `install()` | Backend |
|---|---|---|
| Android | `true` | a `shortService` foreground service |
| iOS | `true` | a UIKit background-task assertion per guard |
| desktop, web | `false` | none: the guard stays the core no-op |

## Android

One foreground service covers every live guard. It starts with the first guard
and stops when the last one ends. Android may display the task name in a
notification, so it must not contain user data (the notification itself is marked
secret on the lock screen).

**Notification.** A low-importance notification on channel
`frust_background_work` (app icon, app label, task name). It asks for deferred
display, so on Android 12+ the system may hold it back for up to 10 seconds, and
a short task finishes first. That is not guaranteed. Android 10 and 11 (API
29-30) have no deferral, so a brief flash is possible there.
`POST_NOTIFICATIONS` is not requested: the service runs either way, and the
notification is simply hidden when the permission is denied.

**Refusal.** Android refuses a foreground-service start in some states, for
instance from the background. Then `begin` reports `is_granted() == false` and
`expired()` reads `true`; the work runs anyway, unprotected.

Protection on Android is best effort. A flush-on-background callback normally
runs at the Inactive edge (`onPause`, app still visible), where a
foreground-service start was allowed on a Pixel 5 (Android 14, targetSdk 36). A
timer armed while already Inactive, or armed by an Inactive flush, runs at the
Hidden edge (`onStop`); a start there right after leaving the foreground was also
allowed, under the system's activity-visibility grace period. Later than that, a
start is expected to be refused on targetSdk 31+ (not exercised); then
`is_granted()` is false and the work runs unprotected.

A refusal that only arrives once the service runs (`startForeground`
throwing) shows up as `expired()`.

**Time limit.** A 150-second watchdog runs from the first `startForeground`. It is
re-armed only when a later guard's `startForeground` succeeds, so a guard begun
in the background that is covered by a running service does not re-arm it and
may get less than the full 150 s. It sits below the system's 3-minute `shortService`
limit, and is the only limit before Android 14. When it or the system's own
timeout fires, `expired()` turns `true` and the service stops. `expired()` is
your signal to cut the work short; nothing cancels it for you.

## Google Play declaration

The plugin's manifest adds `android.permission.FOREGROUND_SERVICE` and the
`shortService` service to your app. Play requires apps targeting Android 14+ to
declare every foreground service type they use in the Play Console, and lists
no exemption for `shortService`, so file that declaration before you ship.

## Opting out on Android

To keep the plugin (say, for another platform) without the services or the
declaration, remove these entries from your app's manifest. The last one exists only
with the [`long-task` feature](#long-tasks):

```xml
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    xmlns:tools="http://schemas.android.com/tools">
    <uses-permission
        android:name="android.permission.FOREGROUND_SERVICE"
        tools:node="remove" />
    <application>
        <service
            android:name="dev.frust.backgroundtask.FrustBackgroundTaskService"
            tools:node="remove" />
        <service
            android:name="dev.frust.backgroundtask.FrustLongTaskService"
            tools:node="remove" />
    </application>
</manifest>
```

Every `begin` is then refused, for short and long tasks, and the work runs
unprotected. If you added the `long-task` feature, also delete the two
`FOREGROUND_SERVICE_*` permission lines it wrote to your manifest.

Removing only the `FOREGROUND_SERVICE` permission is a refusal too, not a crash:
`begin` starts no service, `is_granted()` is `false` and the refusal is logged once
per process by the host and once by the plugin. The service entries stay in your app, though, so
remove them as well to drop the Play declaration.

## Wiring the Gradle module by hand

The Add Plugin dialog does this for you. To wire it by hand instead:

```kotlin
// android/settings.gradle.kts
include(":frust-background-task")
project(":frust-background-task").projectDir =
    frustLocalDir("frust.plugin.frust-background-task.dir")

// android/app/build.gradle.kts
implementation(project(":frust-background-task"))
```

If the module is missing, `install()` logs a warning and returns `false`.

## Long tasks

`frust::LongTask` is one piece of work the user started and expects to go on
after they leave the app: an export, a large download. The platform is asked to
keep the app running, shows the task with its progress, and can tell the app to
stop. `BackgroundTask` is different: it silently covers a write of a few seconds
with no progress and no way for the user to stop it. A `LongTask` runs nothing
itself; your code does the work and reports on it.

### Setup

```sh
frust plugin add background-task --feature long-task
```

Then call `frust_background_task::install()` as above. The feature adds:

- the Android module `:frust-background-task-long`, which holds the foreground
  service, kept apart so only apps with this feature ship it;
- three permission declarations: `FOREGROUND_SERVICE_MEDIA_PROCESSING`,
  `FOREGROUND_SERVICE_DATA_SYNC` and `POST_NOTIFICATIONS`;
- `$(PRODUCT_BUNDLE_IDENTIFIER).frust-long-task` in the `Info.plist` array
  `BGTaskSchedulerPermittedIdentifiers`, with no `UIBackgroundModes` entry;
- the `BackgroundTasks` framework link on iOS.

An `Info.plist` that already has `BGTaskSchedulerPermittedIdentifiers` is not
changed: add the identifier to its array by hand. The long service also needs the
base module's `FOREGROUND_SERVICE`, so the opt-out above refuses long tasks too:
without that permission `LongTask::available()` is `None` on every Android version and
the service is never started.

### Use it

`LongTask` comes from `frust`. Begin it on the UI thread and move it to the work. The
thread that does the work owns the task and finishes it:

```rust
use frust::{
    Component, Get, LongTask, LongTaskRequest, RwSignal, Set, View, button, column, spawn_blocking,
    text, ui_queue,
};

#[derive(Default)]
struct Export;

struct ExportState {
    status: RwSignal<String>,
}

impl Component for Export {
    type State = ExportState;

    fn init(&self) -> ExportState {
        ExportState {
            status: RwSignal::new("Idle".to_string()),
        }
    }

    fn build(&self, state: &mut ExportState) -> impl View<ExportState> {
        column()
            .child(text(state.status.get()))
            .child(button("Export", |state: &mut ExportState| {
                Self::start(state.status)
            }))
    }
}

impl Export {
    fn start(status: RwSignal<String>) {
        let request = LongTaskRequest::new("export", "Exporting").subtitle("100 parts");
        let task = LongTask::begin(&request);
        status.set(format!("Exporting, grant {:?}", task.grant()));
        // Only shows the result. In the background it may wait; the job does not.
        let results = ui_queue(move |end: &str| status.set(end.to_string()));
        spawn_blocking(move || {
            let done = Self::export(task);
            results.send(if done { "Exported" } else { "Stopped" });
        });
    }

    fn export(task: LongTask) -> bool {
        for part in 1..=100 {
            if task.stop_requested().is_some() {
                task.finish(false);
                return false;
            }
            Self::write_part(part);
            task.set_progress(part, 100);
        }
        task.finish(true);
        true
    }

    fn write_part(_part: u64) {
        // Your work.
    }
}
```

`set_progress(done, total)` and `set_text(title, subtitle)` work from any thread,
as do `finish` and dropping the task. Dropping an unfinished task reports failure.
`set_progress` and `set_text` are ignored once the task has ended. On Android the
notification is updated at most twice a second.

### What runs in the background

While a phone app is in the background, the UI thread's local queue is serviced
only occasionally, at moments the system chooses, whatever the grant. Do not count
on `spawn_local` and `spawn_local_scoped` futures, timers, signal-driven effects
or `ui_queue` updates advancing before the app returns.

So everything the job needs under a `Long` grant must run off the UI thread, in
`spawn_blocking` or `spawn`: each step, starting the next job, and `finish`. If the
work waits on a `spawn_local` future, it stops when the user leaves; if only such a
future calls `finish`, the task stays open after the work is done. Run a queue of
jobs under one `LongTask`, because `LongTask::begin` works only on the UI thread.

### Learn of a stop at once

A loop can check `stop_requested()` between steps. Work that waits, such as a
download, can register `on_change` instead of polling. This example uses
`CancellationToken` from `tokio-util`:

```rust
let cancel = CancellationToken::new();
let on_stop = cancel.clone();
task.on_change(move |change| {
    if let LongTaskChange::Stop(_) = change {
        on_stop.cancel();
    }
});
spawn(async move {
    let done = tokio::select! {
        () = cancel.cancelled() => false,
        done = download() => done,
    };
    task.finish(done);
});
```

- `Stop` arrives once, with the first reason. If a stop was already requested, the
  callback runs during registration. `Grant` arrives when the grant changes; read
  `task.grant()` for a change made before you registered.
- A task has one callback: a second `on_change` replaces the first. Changes after the
  task ended are not reported.
- The callback runs on the thread that made the change. It may be any thread, and the
  app may be in the background. Write signals only from the UI thread: make a
  `ui_queue` there first and send to it from the callback.
- Signal the work and return quickly, without waiting for another thread: platform code
  is waiting, and on iOS it may be the main thread with the last of the grace running out.
- The callback may read `grant()` and `stop_requested()`, call `set_progress`,
  `set_text` and `finish`, and drop the task. `LongTask::available()` still works only on
  the UI thread and panics elsewhere, so read `grant()` instead. On a `Stop`, let the
  worker call `finish(false)` once it has stopped, as above: finishing ends the protection
  the worker still needs.
- Capture only what you signal, such as a cancel token, or a `Weak` to the task. The task
  owns its callback, so a callback holding an `Arc` of the task keeps both alive, and
  dropping your own `Arc` no longer ends the platform task.
- A panic in the callback is caught and logged, and later changes are still reported.
  The release profile of a scaffolded app sets `panic = "abort"`; there a panic ends the
  app, as anywhere else.

### Grants

`task.grant()` says how much protection the task has. It can change after
`begin`: read it again when it matters, or register `on_change`.

| Grant | When |
|---|---|
| `Unrestricted` | desktop, which does not suspend the app |
| `Long` | Android: the long-task module is in the app, `FOREGROUND_SERVICE` and the service-type permission this version needs are declared (no type permission before Android 14) and the service start is accepted. iOS 26+: the identifier is permitted, `BackgroundTasks` is linked and the system takes the request |
| `ShortGrace` | iOS before 26; iOS 26+ without the identifier or the framework, or in the three cases below. A UIKit background assertion covers the task |
| `None` | a second task while one is live, on any platform; Android without the module, without either permission, or when the service is refused (the refusal can arrive after `begin`); iOS when the background assertion is refused too; Android or iOS without `install()`; web |

On iOS 26+, with the identifier and the framework in place, three causes of
`ShortGrace` remain:

- the system refuses the task: the submit fails or the registration is refused;
- the task began after an earlier one was finished but before the system had started
  that earlier one. It keeps `ShortGrace` to its end;
- the system took the request but did not start the task within 3 seconds. The grant
  becomes `Long` if the system starts it later. When the task began within about 5
  seconds of another one completing, the system may have dropped the request, so the
  plugin submits it once more while the app is in the foreground. This retry and a late
  start are covered by host tests only; neither has been seen on a device.

The work is yours to run in every case, `None` included. `LongTask::available()`
is the grant to expect before you begin: `Long` or `None` on Android, `Long` or
`ShortGrace` on iOS. It cannot predict a refusal and does not count a task that
is already live. On an iPhone 13 mini (iOS 27.3), 2026-12-24, a
job got `Long`, kept its pace in the background and ran to completion there; a
build without the identifier got `ShortGrace` and `Expired` 26.5 s after
backgrounding. iOS 26.x and older iOS were not run. If the app
is killed while a task is live, iOS keeps a "Task failed" row in Notification
Center that the app cannot remove.

### Rules

- Begin from a user action, while the app is visible.
- One long task per process.
- Report progress regularly.
- Do the work, and call `finish`, off the UI thread.
- When `stop_requested()` returns a value or `on_change` reports `Stop`, stop the
  work, then call `finish(false)` from the worker.

| `stop_requested()` | Reported on |
|---|---|
| `UserCancelled` | Android: the notification's Cancel action. The service stays until you finish |
| `Expired` | Android: the system's time for the service ran out; the service is already stopped. iOS `ShortGrace`: the background assertion ran out |
| `CancelledOrExpired` | iOS `Long`: the system does not say which of the two happened |

A task with `Unrestricted` or `None` from the start is never asked to stop.

### Android

The service type is `mediaProcessing` on Android 15+ and `dataSync` below. On
Android 15+ the system limits a type to 6 hours in 24, shared across all of the
app's services of that type; when it runs out, the task reports `Expired`.

Play requires apps targeting API 34+ to declare in the Play Console the
foreground service types they use, and both `mediaProcessing` and `dataSync` can
apply.

### The notification

The feature declares the notification permission, but nothing requests it.
Without the runtime grant, on Android 13+ the job still runs, but the notification
is not in the drawer: the task is listed only under quick settings' "Active apps",
and a notification your app posts when the job ends is not shown either.
`frust_permissions::request(Permission::Notifications)` requests it:

```sh
frust plugin add permissions --feature notifications
```

A message when the job ends is your app's call to `frust_notifications::show`
(`frust plugin add notifications`); the long task posts none.

### Android, as checked on devices

The playground debug build on a OnePlus 9 (Android 15, API 35) and a Pixel 4
(Android 13, API 33), both on USB power (2026-12-24):

- the grant was `Long`. With the app in the background for about 210 s and the
  screen off for over two minutes of it, the job advanced one step per second and
  the service stayed in the foreground;
- the service type read `mediaProcessing` on the OnePlus 9. The Pixel 4's system
  dump does not print the type, so `dataSync` is not confirmed directly there;
- with the notification permission granted, the drawer showed the title, subtitle,
  an advancing bar and Cancel. With it denied, the job still ran, nothing was in
  the drawer, the task showed only under "Active apps", and the app's own end
  notification was not posted;
- Cancel reported `UserCancelled` and the service was gone within a second. A job
  that finished in the background removed its notification and service, and the
  app's end notification appeared. A second job while one ran got `None`;
- expiry, on the OnePlus 9 only, with the system's media-processing time limit set
  to 20 s for the test: the limit did not count while the app was on top and fired
  20 s after it left. The job reported `Expired` and the service stopped, with no
  crash or ANR;
- a build without the two service-type permissions: on Android 15 `available`
  was `None`, no service started, one refusal line was logged and the app did not
  crash. On Android 13 the same build reported `Long` and ran, because those
  permissions do not exist before Android 14;
- an app scaffolded without the feature had no long-task service in its merged
  manifest; with it, the manifest had the service and the three permission
  declarations. The short task still passed.

Not run: a phone on battery in deep Doze, and a denied-permission job in the
background.

### iOS, as observed

On an iPhone 13 mini with iOS 27.3 (2026-12-24), in the playground built with
the framework:

- a job got `Long`, advanced in the background at its foreground pace and ran to
  completion there;
- the system showed a status-bar pill and a Notification Center row with the
  title, subtitle, a progress ring and a stop button; that button reported
  `CancelledOrExpired`;
- a finished job, or one stopped from the app, removed its row;
- no `UIBackgroundModes` entry was needed;
- without the identifier a job got `ShortGrace` and `Expired` 26.5 s after the app
  left the foreground.

From a probe app on the same phone, not repeated in the framework build: the
system expired a stalled task about 47 s after progress last advanced in the
background (so report progress at least every 30 s or so), and after an expiry it
kept a "Task failed" row showing the request's original title.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
