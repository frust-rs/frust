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

Playground debug build on a OnePlus 9 (Android 15, API 35) and a Pixel 4 (Android 13, API 33).

- **Android — passed** (2026-12-24), share result: for a file and for text, a chosen target
  resolves `Completed` with the target's component name; Back and a tap outside the chooser resolve
  `Unknown` between 0.3 s and 1.0 s after the app is back in front (about 0.55 s on the OnePlus 9),
  with no callback from the system. The chooser's Copy action reports `copy` on API 35 and
  `Unknown` on API 33. Rotating the phone under an open chooser and then choosing still resolves
  `Completed`; two shares in a row each get their own result. Nothing is logged under `FrustShare`.
- **Android — passed** (2026-12-24), file lifetime: on the Pixel 4 the source file was deleted
  after the future resolved and the receiving app's copy was intact. On the OnePlus 9 no target
  that shows a file's content was available, so only the plugin's staged copy was confirmed.
- **Android — passed** (2026-12-24), writable folder: a folder picked for writing under
  `Documents` reads writable, and three writes under one name come back as `name.txt`,
  `name (1).txt`, `name (2).txt`. A 200 MB write cancelled part-way reports `Cancelled` and leaves
  no file. The picker refuses the storage root and `Download`. After a force-stop and relaunch the
  restored grant still writes. A later read-only pick of the same folder does not remove its write
  access.
- **Android — passed** (2026-12-24), paths: `temp_dir()` is `<cache dir>/tmp`; `available_bytes`
  matched `df` exactly on the OnePlus 9 and within 78 KB on the Pixel 4, and agreed with Settings.
- **Android — passed** (2026-12-24), photo library: a saved JPEG with trailing bytes (245 bytes)
  and an uncompressed TIFF (186 bytes) export byte for byte on both phones. A 200 MB save
  cancelled during the copy reports `Cancelled` and leaves no item; a cancel after the system has
  published the item returns the save's own result and the item stays.
- **Not run:** the chooser's Edit action and Copy for a file (neither phone offers them); a write
  through a grant from the read-only pick of a different folder (the playground has no control for
  it; the system shows that grant as read-only).
- **iOS — passed** (2026-12-24, iPhone 13 mini, iOS 27.3), share result: for a file and for text,
  Copy resolves `Completed` with `com.apple.UIKit.activity.CopyToPasteboard` and Save to Files with
  `com.apple.DocumentManagerUICore.SaveToFiles`; a tap outside the sheet and a swipe down resolve
  `Cancelled`. Choosing Mail and cancelling its composer returns to the sheet with the result still
  pending; it resolves `Cancelled` only when the sheet itself closes. Two shares in a row each get
  their own result, and the file saved through Save to Files arrived whole. On an iPad Pro 13-inch
  simulator (iOS 27.0) the sheets open as a popover at the anchor rect and resolve the same way.
- **iOS — passed** (2026-12-24), writable folder: a folder picked for writing under On My iPhone
  reads writable, and three writes under one name come back as `name.txt`, `name-1.txt`,
  `name-2.txt`. A 200 MB write takes about 0.85 s; cancelled about 0.6 s in, it reports `Cancelled`
  and leaves no file. After a terminate and relaunch the restored grant still writes. A folder in
  iCloud Drive picked for writing takes three files. The write-marker and bookmark unit tests pass
  on the Simulator (`frust-file-dialogs`, 82 library tests).
- **iOS — passed** (2026-12-24), photo library: with full access, a saved JPEG with trailing bytes
  (245 bytes) and an uncompressed TIFF (186 bytes) export byte for byte.
- **macOS — passed** (2026-12-24, macOS 27.2.1), share result: a chosen service resolves
  `Completed` with the service's title (`Copy`, `Notes`) at the moment of choice; Escape resolves
  `Cancelled` within 1 s; text resolves `CopiedToClipboard` and is on the clipboard.
- **macOS — passed** (2026-12-24), writable folder: three writes under one name come back as
  `name.txt`, `name-1.txt`, `name-2.txt`, each byte for byte the source. A 200 MB write cancelled
  at once reports `Cancelled` and leaves no file. After a relaunch the restored folder still
  writes.
- **macOS and iOS Simulator — passed** (2026-12-24), paths: `temp_dir()` is `$TMPDIR` on macOS and
  the device's `data/tmp` in the Simulator; `available_bytes` matched `df` exactly on both.
- **Not run on Apple platforms:** a save cancel that takes effect on iOS (a 200 MB save finishes in
  about 0.7 s, and a cancel sent at about that moment returned the save's own result); the save
  and compare with add-only photo access; a write through a grant from the read-only pick (the
  playground has no control for it); `temp_dir()` and `available_bytes` on a physical iPhone;
  dismissing the macOS picker by a click outside it; Mail and AirDrop as macOS services; a
  physical iPad.

## Writing a plugin outside this repository

The device gate (fixture scaffolded into a scratch app, steps 1 to 9, built from a checkout's
`frust` binary) is in the fixture README with its dated results: Android on a Pixel 4a (2026-11-18)
and iOS on an iPhone 13 mini (2026-11-19), checks 1 to 7 passing on both. Accepted gate findings
(`sync` counting one item fewer than `list`, the unchecked entitlement capability) are in
[LIMITATIONS.md](../LIMITATIONS.md).
