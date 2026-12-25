# Gate Records

Dated device-gate results and run records for the plugin manual tests.

Owning crates: plugin crates and `examples/playground`

Read when: checking what has run on which device, or what is still owed.

## File-dialogs manual test (desktop + Android + iOS)

- **Desktop — passed** (2026-10-18): the open, open-multi and save-as round trips on Linux (host
  xdg-desktop-portal-gtk, the suggested name pre-filled; with neither a portal nor `zenity` the call
  returns no selection, `file-dialogs-linux-runtime-deps` in [LIMITATIONS.md](../LIMITATIONS.md)),
  macOS (`NSOpenPanel`/`NSSavePanel`, a sheet on the app window) and Windows (`IFileOpenDialog`; no
  owner window, `file-dialogs-windows-app-modal`).
- **iPhone SE 2nd gen (iOS 26.7.1, profile build) and Pixel 5 (Android 14, debug build) — passed
  (2026-11-09):** open copies into the app cache; Export through Files / the system UI; Pick folder
  and Scan with a relaunch that restores the folder without asking. Release on the iPhone, Cancel
  during a load on the Pixel. Android also passed force-stop, reboot and lost access (grant revoked:
  "Pick folder again"). Plain *Clear storage* removes the stored token, so a lost-access test must
  restore it. An iCloud pick waits inside the iOS picker
  (`file-dialogs-ios-icloud-download-in-picker`).
- **macOS and Windows — passed (2026-11-09):** Export file, Pick folder and Scan with a relaunch
  that restores the folder.
- **Owed:** Export file, Pick folder and Scan on Linux; Cancel on every desktop; GPS through an
  Android folder read (`photo-library-android-location-redacted`).

## Charts manual test (desktop + Android + iOS)

The device record below predates the families and does not cover them.

Device record, 2026-11-19 and 2026-11-20: the Android build and the iPhone and macOS build differ
only by a heat-grid layout fix.

| Check | Pixel 4a, Android 16 (2.75x) | iPhone 13 mini, iOS 27.2 (3x) | macOS 27.0.1 (2x) |
|-------|------------------------------|-------------------------------|-------------------|
| 1 Live (about twice a second) | PASS (60 encoded frames per 30 s) | PASS | PASS |
| 2 No build (`builds:` still 60 s) | PASS (still 62 s, advances on a control tap) | PASS | PASS |
| 3 Pushed page, Back | PASS | PASS | not run |
| 4 Idle when paused | PASS, coarse: screen identical 90 s, under 60 frames (zero not proven); CPU 3.5 % paused vs 9-10 % running | PASS for frames: screen identical 30 s, no frame log line; CPU 1.3-1.7 % vs 3.9-6.0 %; about 125 wakeups/s in both states | PASS: 0.0 % CPU, about 1 wakeup/s paused; 1.2-1.7 % running |
| 5 Gaps (line and fill break) | PARTIAL (break shown; isolated sample not produced) | PASS (isolated block column after the gap) | PASS |
| 6 Crispness | PASS at 2.75x | PASS at 3x | not run |
| 7 Dim | PASS | PASS | not run |
| 8 Tap-through (`chart taps:`) | PASS | PASS | PASS |
| 9 Lifecycle (30 s background, rotation) | PASS | PASS | not applicable |
| 10 Accessibility | PARTIAL (labelled images; TalkBack speech not listened to) | PARTIAL (same, from an accessibility snapshot; VoiceOver not run) | not run |

Findings, all open:

- macOS: `builds:` climbs by thousands per second while the page scrolls or a button animates (about
  16,900 for one scroll down and up, about 7,800 per button click); the data path causes none.
- Phones: scrolling the page rebuilds it about once per frame.
- Rotation re-creates the Charts page, so its counters and feed restart.
- iPhone: the idle wakeup rate does not drop when the feed is paused.
- Accessibility: charts carry a label but no value; meters expose unrounded float values.
- The pushed page's title draws under the status bar; corner labels can overlap data at extremes.
- The playground page cannot produce an isolated sample between two gaps on demand.

## Export helpers: share result, writable folder, paths, save cancel

Playground debug build; OnePlus 9 (Android 15, API 35), Pixel 4 (Android 13, API 33). Dated
2026-12-24 unless a bullet says otherwise.

- **Android — passed**, share result: for a file and for text, a chosen target resolves `Completed`
  with its component name; Back and a tap outside the chooser resolve `Unknown` 0.3 s to 1.0 s
  after the app is back in front (about 0.55 s on the OnePlus 9), with no callback from the
  system. The chooser's Copy action reports `copy` on API 35 and `Unknown` on API 33. Choosing after
  a rotation under an open chooser still resolves `Completed`; two shares in a row each get their
  own result. Nothing is logged under `FrustShare`.
- **Android — passed**, file lifetime: on the Pixel 4 the source file was deleted after the future
  resolved and the receiving app's copy was intact. On the OnePlus 9 no target shows a file's
  content, so only the plugin's staged copy was confirmed.
- **Android — passed**, writable folder: a folder picked for writing under `Documents` reads
  writable; three writes under one name come back as `name.txt`, `name (1).txt`, `name (2).txt`. A
  200 MB write cancelled part-way reports `Cancelled` and leaves no file. The picker refuses the
  storage root and `Download`. After a force-stop and relaunch the restored grant still writes. A
  later read-only pick of that folder keeps its write access.
- **Android — passed**, paths: `temp_dir()` is `<cache dir>/tmp`; `available_bytes` matched `df`
  exactly on the OnePlus 9, within 78 KB on the Pixel 4, and agreed with Settings.
- **Android — passed**, photo library: a saved JPEG with trailing bytes (245 bytes) and an
  uncompressed TIFF (186 bytes) export byte for byte on both phones. A 200 MB save cancelled during
  the copy reports `Cancelled` and leaves no item; a cancel after the system published the item
  returns the save's own result and keeps the item.
- **Android — passed** (2026-12-25), re-check on the OnePlus 9 after the review fixes: four shares
  with a chosen target each resolve `Completed`; Back and a tap outside resolve `Unknown` about 0.5
  s after the app is back in front. Three writes under one name and a write with a restored grant
  pass. The cancelled 200 MB write above was judged by the folder listing alone: removing the
  document after its stream closed lost a race with the media scan in 4 of 6 cancels across two
  builds, leaving the name unusable and later large writes failing. Removed before the close, 11 of
  11 cancels left no file and no name (by `stat`); the next large write took the plain name.
- **Android — passed** (2026-12-25, OnePlus 9, follow-up fixes): without `FOREGROUND_SERVICE` the
  short task crashed the app 2 of 2 times before the fix, 0 of 3 after (refused). Eight 200 MB
  writes cancelled within 40 ms of the copy's end: two `Cancelled` with no file, six kept whole.
- **Not run:** the chooser's Edit action and Copy for a file (neither phone offers them); a write
  through a grant from the read-only pick of a different folder (no playground control; the system
  shows that grant as read-only); a failing copy, `copy_to` and a cancelled export (no playground
  control).
- **iOS — passed** (iPhone 13 mini, iOS 27.3), share result: for a file and for text, Copy resolves
  `Completed` with `com.apple.UIKit.activity.CopyToPasteboard` and Save to Files with
  `com.apple.DocumentManagerUICore.SaveToFiles`; a tap outside the sheet and a swipe down resolve
  `Cancelled`. Choosing Mail and cancelling its composer returns to the sheet with the result
  pending; it resolves `Cancelled` only when the sheet closes. Two shares in a row each get their
  own result, and the file saved through Save to Files arrived whole. On an iPad Pro 13-inch
  simulator (iOS 27.0) the sheets open as a popover at the anchor rect and resolve alike.
- **iOS — passed**, writable folder: a folder picked for writing under On My iPhone reads writable;
  three writes under one name come back as `name.txt`, `name-1.txt`, `name-2.txt`. A 200 MB write
  takes about 0.85 s; cancelled about 0.6 s in, it reports `Cancelled` and leaves no file. After a
  terminate and relaunch the restored grant still writes. A folder in iCloud Drive takes three
  files. The write-marker and bookmark unit tests pass on the Simulator (82 `frust-file-dialogs`
  library tests).
- **iOS — passed**, photo library: with full access, a saved JPEG with trailing bytes (245 bytes)
  and an uncompressed TIFF (186 bytes) export byte for byte.
- **macOS — passed** (macOS 27.2.1), share result: a chosen service resolves `Completed` with its
  title (`Copy`, `Notes`) at the moment of choice; Escape resolves `Cancelled` within 1 s; text
  resolves `CopiedToClipboard` and is on the clipboard.
- **macOS — passed**, writable folder: three writes under one name come back as `name.txt`,
  `name-1.txt`, `name-2.txt`, each byte for byte the source. A 200 MB write cancelled at once
  reports `Cancelled` and leaves no file. The restored folder writes after a relaunch.
- **macOS and iOS Simulator — passed**, paths: `temp_dir()` is `$TMPDIR` on macOS and the device's
  `data/tmp` in the Simulator; `available_bytes` matched `df` exactly on both.
- **Apple, run again after the review fixes** (2026-12-24 and 25): on the iPhone, three writes under
  one name took the plain name, then two numbered names, a cancelled 200 MB write left no visible
  entry, a write after a relaunch worked, and the awaited share reported Copy and, on a swipe down,
  `Cancelled`. On macOS, with `write_file(source, name, options)`, the awaited file share reported
  `Completed` with `Copy` three times and `Cancelled` on Escape twice, and the plain file share
  showed its picker; no share reported a missing presenter while its picker was on screen. Folder
  writes took the numbered names with matching bytes and left existing files alone, a cancelled 200
  MB write left no partial, and a read-only folder reported `NotWritable` with nothing created. On
  2026-12-25 at main the iPhone wrote three files into a restored folder and a new empty one under
  the expected names, cancelled a large write first try with no visible entry, and passed the
  awaited share and photo byte check. Not run: a write to a volume without hard links.
- **Not run on Apple platforms:** a save cancel that takes effect on iOS (a 200 MB save finishes in
  about 0.7 s; a cancel sent then returned the save's own result); the save and compare with
  add-only photo access; a write through a grant from the read-only pick (no playground control);
  `temp_dir()` and `available_bytes` on a physical iPhone; dismissing the macOS picker by a click
  outside; Mail and AirDrop as macOS services; a physical iPad.

## Writing a plugin outside this repository

The device gate (fixture scaffolded into a scratch app, steps 1 to 9, built from a checkout's
`frust` binary) is in the fixture README with its dated results: Android on a Pixel 4a (2026-11-18)
and iOS on an iPhone 13 mini (2026-11-19), checks 1 to 7 passing on both. Accepted gate findings
(`sync` counting one item fewer than `list`, the unchecked entitlement capability) are in
[LIMITATIONS.md](../LIMITATIONS.md).

## Long background task (Android + iOS)

- **iOS probe — passed** (2026-12-24): iPhone 13 mini, iOS 27.3. A continued-processing task
  registered at first use (not at launch) started and ran to completion in the background with no
  `UIBackgroundModes` key; the `$(PRODUCT_BUNDLE_IDENTIFIER).frust-long-task` entry in
  `BGTaskSchedulerPermittedIdentifiers` was expanded by Xcode; the same identifier could be
  submitted again after completion. Submitting before registering, and registering twice, abort
  the process. A user stop and a stall expiry (about 47 s without progress) are indistinguishable
  to the app. Not checked: system load, an iOS 26.x device, a frust-built app.
- **Android — passed** (2026-12-24): playground debug build on a OnePlus 9 (Android 15, API 35)
  and a Pixel 4 (Android 13, API 33). With the app in the background for about 210 s, the screen
  off for over two minutes of it (on USB power), the job advanced one step per second and the
  service stayed in the foreground. The service type reads media processing on the OnePlus 9; the
  Pixel 4's `dumpsys` does not print the type. With the notification permission granted, the
  progress notification is in the drawer with title, subtitle, a bar that advances and Cancel;
  denied, the job still runs and shows only under "Active apps" in quick settings, and the app's
  own end notification is not posted. Cancel in the notification reports `UserCancelled` and the
  service is gone within a second. A job that finishes in the background removes its notification
  and service, and the app's end notification appears. A second job while one runs gets `None`.
- **Android — passed** (2026-12-24), expiry and refusal on the OnePlus 9: with the media
  processing time limit set to 20 s for the test, the limit did not count while the app was on
  top and fired 20 s after it left; the job reported `Expired`, the service stopped, and there was
  no crash or ANR. A build without the two service type permissions shows `None`, starts no
  service and logs one refusal line; the same build on the Pixel 4 shows `Long` and runs, as those
  permissions do not exist before Android 14. An app scaffolded without the feature has no
  long-task service in its merged manifest. The short task still passes on both phones.
- **Android — passed** (2026-12-25), opt-out on the OnePlus 9: three playground debug builds whose
  manifest removes `FOREGROUND_SERVICE` and the short-task service. Before the fix, with the long
  service still declared, the page showed `Long` and starting a job killed the app
  (`ForegroundServiceDidNotStartInTimeException`). With the fix the same manifest shows `None`,
  the job gets `None` and runs unprotected, no service starts, one refusal line is logged and the
  app stays up. With the README's snippet, which also removes the long service, the result is the
  same. Not run on the Pixel 4.
- **Not run:** a phone on battery in deep Doze; a denied-permission job in the background.
- **iOS — passed** (2026-12-24): playground debug build on an iPhone 13 mini, iOS 27.3. The app
  links `BackgroundTasks` and its built `Info.plist` carries the expanded identifier. `available`
  is `Long` and a job gets `Long`. In the background the job advanced 120 steps in 125 s, the same
  rate as in the foreground, and one ran its last 171 s to completion there. The system shows a
  pill in the status bar and a row in Notification Center with the title, the subtitle, a progress
  ring and a stop button. A job that finishes, or is stopped from the app, removes its row; the
  row's stop button reports `CancelledOrExpired`. The app's own end notification appears in
  Notification Center after a background end and as a banner after a foreground end. A new job
  starts after a finished one; a second job while one runs gets `None`. The short task still
  passes.
- **iOS — passed** (2026-12-24), robustness and refusal on the same phone: no abort in stop and
  restart (seven times, the shortest gap 2.2 s), in leaving the page and starting again, or in
  killing the app with a live job and starting again after relaunch. A build without the
  identifier shows `ShortGrace`, logs one warning, runs the job under the short assertion with no
  system row, and reports `Expired` 26.5 s after the app left the foreground.
- **iOS, system behaviour:** after the app is killed with a live job, Notification Center keeps a
  "Task failed" row and the pill; it was still there 15 minutes later, and a later job's row
  stacks under it.
- **iOS, run again after the late-launch and restart changes** (2026-12-24, same phone): the long
  grant, the background pace, the system stop, the refused second job, a start after leaving the
  page and after killing the app, and the build without the identifier all passed again. Twenty
  stop-and-start cycles with gaps of 2.2 to 2.4 s each got `Long` at once, so the fallback, the
  resubmit and the late-launch upgrade were not seen on the device. A separate probe app showed
  that two submits of one identifier in a row give one launch, with no error.
- **Not run on iOS:** a restart within one second of a stop; a job with the notification
  permission denied; an iOS 26.x device; a stall expiry in a framework-built app.
