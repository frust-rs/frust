# Device-Services Gates

Manual device gates for the IAP, device-info, permissions and background-task plugins.

Owning crates: `frust-iap`, `frust-device-info`, `frust-permissions`, `frust-background-task`

Read when: verifying purchases, memory figures, thermal state, low-power mode, the device model, a
permission flow or a background-task guard on a device.

## IAP manual test (Android + iOS)

A device/emulator gate for `frust-iap` (`plugins/iap`), against an app depending on the plugin per
`plugins/iap/README.md` §1 — the full checklist (Add Plugin scaffold builds clean both platforms; a
StoreKit-Testing smoke round trip needing no store account; a store-account-gated purchase/finish
flow once a Play listing or App Store Connect product exists) is that README's §6, not repeated
here.

## Device-info manual test (desktop + Android + iOS)

A device gate for `frust-device-info` (`plugins/device-info`), against the playground's **Memory**
section (deep link `frustplay://section/memory`): press *Query* and compare the figures per
platform:

- **Android:** `total` from `totalMem`; `low_ram` false on an 8-12 GB phone; `system_available` a
  fraction of total; `system_low` false; headroom none.
- **iPhone:** `total` just under 4 GiB on a 4 GB device; headroom positive and well below total;
  `system_available` none.
- **Mac:** `total` equals `hw.memsize`; headroom and `system_available` none.
- **Log:** grep `frust-gate device-memory:` (`adb logcat`, the iOS console, macOS `log show`).
- **Android re-query:** `adb shell am send-trim-memory <pkg> RUNNING_CRITICAL` produces a
  `pressure=Critical` line followed by a fresh query line.
- **Record:** the gate table in `examples/playground/README.md`.

By-hand checks for `thermal_state()`, `low_power_mode()` and `device_model()`. The playground's
Memory section does not show these reads; the iPhone results came from temporary scratch readouts in
the playground, on an iPhone 13 mini (iOS 27.2).

- [x] **iPhone, thermal state:** read `Nominal`, and later `Serious`.
- [x] **iPhone, low-power mode:** read `false`, and `true` after the mode was switched on.
- [x] **iPhone, model:** read `"iPhone14,4"`.
- [x] **iPhone, after the `objc2-foundation` change:** 2027-01-01, iPhone 13 mini, iOS 27.2,
  `6773c2f34`: `thermal_state()` `Some(Nominal)`, `low_power_mode()` `Some(false)`, model
  `"iPhone14,4"`. A Mac (macOS 27.3) read `Some(Nominal)` and `Some(false)`, the same values as
  before the change.
- [ ] **Android, thermal state:** follows the status-to-state mapping on a phone.
- [ ] **Android, battery saver:** `low_power_mode()` follows the system switch.
- [ ] **Android, model:** manufacturer and model match the phone; the SoC fields are filled on API
  31 and later and `None` below.
- [ ] **macOS, by hand:** thermal state, Low Power Mode on and off, and the model identifier.

## Permissions manual test (Android + iOS + macOS)

A device gate for `frust-permissions` (`plugins/permissions`), against the playground's **Photos**
section (deep link `frustplay://section/photos`, its `PermissionsPanel`): per row *Refresh* re-reads
the status, *Request* asks, *Open settings* opens the app's settings page. Install fresh (uninstall
first; on Android `adb shell pm clear <pkg>` also resets every grant).

- **Photos (read/write):** iOS *Limit Access* then 2 photos reads `Limited`, a second *Request*
  answers without a prompt. Android *Select photos* reads `Limited`, *Request* again reopens the
  selection UI, *Allow all* reads `Granted`.
- **Photos (add-only):** Android reads `Granted` on a fresh install (no read permission needed). iOS
  prompts only when no read-write grant exists: after a read-write grant the row goes straight to
  `Granted` (run it first on a fresh install to see the prompt).
- **Camera:** deny reads `Blocked` on iOS; on Android the first denial reads `Denied`, the second
  `Blocked` with no dialog. *Open settings*, enable, *Refresh* reads `Granted`.
- **Microphone:** the prompt shows the playground's usage text; *Allow* reads `Granted`.
- **Media location:** Android with full photo access reads `Granted` with no dialog of its own; with
  no or partial photo access (*Select photos*) the system refuses it silently and the row reads
  `Denied`, never `Blocked`. iOS follows Photos: `NotDetermined` until Photos is asked, then the
  Photos read-write answer, with no prompt of its own. macOS `Unsupported`. This is location stored
  in photos, never device position.
- **Blocked without the asked flag (Android):** `adb shell pm set-permission-flags <pkg>
  <permission> user-fixed` on a never-asked permission, then *Request*: the system answers at once
  and the row reads `Blocked` after that one request.
- **Robustness:** rotate while a dialog is up (the answer still arrives); `pm clear` then relaunch
  (rows `NotDetermined`); no crash or plugin exception in `adb logcat`.
- **macOS:** an unbundled `cargo run` has no Info.plist, so *Request* on Camera/Microphone reports
  the missing usage description without aborting; Photos rows read `Unsupported`; *Open settings*
  lands on Privacy & Security.
- **Open:** the API 30 emulator leg (the `READ_EXTERNAL_STORAGE` path) has not been run. The macOS
  entitlement keys are cited in the registry (Apple's audio-input entitlement page; the App Sandbox
  entitlement key reference for camera).

## Background task manual test (Android + iOS)

A device gate for `frust-background-task` (`plugins/background-task`) on `examples/playground`'s
Network page (Timers block): the guarded and plain write legs, the save-shaped leg, and the refusal
leg. `install()` may run from `setup` or the root `Component::init`. Android shows no notification
for a short guard on 12+ (deferred up to 10 s; API 29-30 may flash one) and never requests
`POST_NOTIFICATIONS`.

- **Pixel 5:** `adb shell dumpsys activity services <pkg>` shows the `shortService` while a guard is
  live; `adb shell cmd activity stop-app <pkg>` kills the process mid-write; `adb shell pm revoke
  <pkg> android.permission.POST_NOTIFICATIONS` leaves the service running, notification hidden.
- **iPhone:** run the 40 s leg, background the app, and confirm the write finishes or `expired()` is
  reported.
- Device results are in `docs/LIMITATIONS.md` (`background-task-android-refusal-cases`).
