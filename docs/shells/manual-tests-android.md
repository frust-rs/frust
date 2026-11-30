# Android Manual Tests: Deep Links, Edge-to-Edge Migration, Memory Pressure

Person-driven Android checks: the deep-link cold and warm start, migrating a scaffolded app to
edge-to-edge, and the memory-pressure triggers.

Owning crates: `frust-shell-android`, `frust-shell-ios`, `frust-shell-macos`

Read when: checking a deep link on a device, migrating an old scaffold's manifest theme, or
exercising the memory-pressure levels.

## Deep-link manual test (Android)

A device/emulator gate for `nativeOnDeepLink` ([SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s
cross-cutting host-signal flow, deep-link) on a project scaffolded with `--deeplink-scheme <scheme>
[--deeplink-host <host>] [--deeplink-https-host <host>]`, via `frust run -d <device>`:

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
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s cross-cutting host-signal flow) — but it keeps
logging one `frust`-tagged warning naming this section until the manifest theme actually moves.

**Verify** (against a debug APK — `frust-insets` logs only under `cfg!(debug_assertions)`, at Info,
the Android logger's default; `adb shell setprop debug.frust.log <level>` moves it):

```bash
adb logcat -s frust               # frust-insets view_padding ... t=<nonzero> ... b=<nonzero> ...
adb shell dumpsys window windows  # the app's window fl= carries DRAWS_SYSTEM_BAR_BACKGROUNDS
```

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
