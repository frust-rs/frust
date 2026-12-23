# Notifications Gate

The manual device gate for the notifications plugin and its dated results.

Owning crates: `frust-notifications`, `frust-shell-ios`, `examples/playground`

Read when: verifying notifications, or checking what has run on which device and what is owed.

## Notifications manual test (Android + iOS)

Run it from the playground's Notifications page. Limitations named below are in
[LIMITATIONS.md](../LIMITATIONS.md).

### Record, 2026-12-23 (debug build of the playground)

Devices: iPhone 13 mini (iOS 27), iPhone Simulator (iOS 27), Pixel 5 (Android 14), Android emulator
(API 36).

**Passed on the iPhone, the Pixel and the emulator:**

- permission prompt, deny and grant;
- show (iOS also shows a banner with the app in the foreground);
- a tap with the app in the background delivers `Tapped { id, payload }` once;
- a tap after the process was killed starts the app, and `take_launch_notification` returns the tap
  once;
- a 10 s schedule fires with the app in the background, and its tap is delivered;
- a cancelled schedule never appears.

**Passed on Android:** channels are listed with name and importance; the small icon is drawn as a
solid shape from the app icon; showing on a channel before `create_channel` is `UnknownChannel`.

**Passed on the emulator only:** a pending schedule is lost on reboot, and its stored entry is
dropped at the next start.

**Passed on the Simulator with a simulated remote notification** (`xcrun simctl push`): a tap from
the background and a tap that starts the app both deliver `NotificationId::REMOTE` and the
`userInfo` as JSON, once.

**Launch hook:** the console printed `frust_did_finish_launching: ran 1 launch hook(s)` on the
Simulator and on the iPhone.

### Re-check after two iOS fixes, 2026-12-23

The fixes: the shell answers the background remote-notification callback only when
`UIBackgroundModes` lists `remote-notification`, and `show` and `schedule` return
`PermissionDenied` when notifications are not allowed.

- **Passed on the Simulator:** the UIKit launch notice is no longer printed, the launch hook line
  still prints, and a simulated remote tap from the background still delivers.
- **Passed on the iPhone:** with Allow Notifications off, `show` and `schedule` each return
  `PermissionDenied`.

### Gate 2: actions, remote data and the headless handler, 2026-12-23

Debug builds of the playground on a Pixel 5 (Android 14), an iPhone 13 mini (iOS 27) and the iOS
Simulator.

**Passed on the Pixel and the iPhone:**

- a local notification with the test category shows its three action buttons (the iPhone draws the
  destructive one in the destructive style);
- a foreground action with the app in the background opens the app and delivers `ActionTapped` with
  the action id and payload;
- a foreground action with the app killed or terminated starts the app and delivers the action once;
- a background action with the app in the background does not bring the app forward, the
  notification goes away and the headless handler runs once;
- the same with the process killed (Android) or the app terminated (iOS): the handler's log line is
  there on the next launch; on Android the action receiver started the killed process with no
  Activity;
- a handler that sleeps 30 s, past its budget, crashes neither phone: Android logs that the handler
  did not return in time and keeps the notification, and on iOS the handler finishes under the
  background task;
- showing twice with one tag leaves one notification.

**Passed on the Pixel only:** no trampoline warning in logcat for any action.

**Passed on the Simulator with simulated pushes** (`xcrun simctl push`), in a build with the
`push-background` registry feature applied locally:

- an alert push with `aps.category` to a backgrounded app shows the category's buttons; its
  background action runs the headless handler with the push's data keys, and its foreground action
  opens the app with `ActionTapped` carrying the data map and the id `NotificationId::REMOTE`;
- the same push in the foreground delivers `RemoteReceived` with title, body and the data map.

What this gate did not run is in the table below
(`notifications-actions-headless-not-device-run`).

### Not run

| Path | What a run needs |
|------|------------------|
| APNs token and a real remote push | a push-capable signing profile and a server that sends to APNs (`notifications-apns-not-run`) |
| The whole Firebase path: token, delivery, tray tap | a real Firebase project (`notifications-fcm-not-run`) |
| The badge number on the app icon | a look at the icon; the calls only returned `Ok` |
| An Android tap after the Activity was destroyed with the process alive | a restart in a surviving process |
| An app built without the plugin | a build of such an app |
| Reboot on a physical phone | the reboot row on a phone |
| Any release build | a release build on each platform |
| An `authentication_required` action on a locked device | a phone with a secure lock that the run can lock and unlock: the Pixel has no secure lock, and the test driver cannot lock and unlock the iPhone |
| A silent `content-available` push | a real push: `simctl` refuses a payload with no visible content (`UNErrorDomain` 1401) |
| Notification threads (grouping) | a run that posts notifications in one thread |
| The action and remote-data rows on the Android emulator | the gate 2 rows on an emulator |
| A real remote push in any app state, and with the app force-stopped on Android | an APNs or Firebase token and a server that sends to it |
