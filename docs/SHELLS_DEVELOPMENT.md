# Frust - SHELLS Development

Device/emulator gates owned by the SHELLS unit (`frust-shell-common`, `frust-shell-desktop`,
`frust-shell-macos`, `frust-shell-windows`, `frust-shell-linux`, `frust-shell-android`,
`frust-shell-ios`, plus the in-repo platform embedding modules). Shared prerequisites, build/run
commands, the standard verify gate, the mobile compile gates, and the version-pin policy live in
[DEVELOPMENT.md](DEVELOPMENT.md); the unit's design lives in
[SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md).

No gate below has an automated counterpart — each is a person-driven check against an installed app
(`frust run -d <device>` on mobile, a real desktop session otherwise).

The embedding modules a gate exercises live under `platform/` in `frust-shell-android`,
`frust-shell-ios` and `frust-shell-web`; a project reaches them through `packages::locate` plus
`platform_wiring::sync` (Android `frust.embedding.dir` in `android/local.properties`, the
`ios/FrustEmbedding` symlink, the web embedder lookup). `frust run`/`frust build` with `-d
android|ios` refresh the wiring before building, so after editing a checkout's embedding in path
mode just rebuild; the mechanism is in [CLI_DEVELOPMENT.md](CLI_DEVELOPMENT.md).

Detail lives in topic files under `docs/shells/`; each opens with its purpose, owning crates and a
"Read when" line. Dated results are in the gate-records files.

## Deep-link manual test (Android)

- [manual-tests-android.md](shells/manual-tests-android.md) — cold and warm `adb` starts, iOS
  triggers. Read when checking a deep link.

## Overlay and surface-mode manual test (Android)

- [manual-tests-overlays.md](shells/manual-tests-overlays.md) — the `sandwich` page,
  `FRUST_OVERLAYS`, forcing the surface mode. Read when verifying an Android overlay change.

## Apple overlay manual test (macOS + iOS)

- [manual-tests-overlays.md](shells/manual-tests-overlays.md) — macOS, iPhone and Simulator recipes
  with the proving log lines. Read when verifying an Apple overlay change.

## Migrating an already-scaffolded app to edge-to-edge

- [manual-tests-android.md](shells/manual-tests-android.md) — the manifest theme fix and its
  verification. Read when an old scaffold shows black bars.

## Safe-area / keyboard / back manual test (Android + iOS)

- [manual-tests-mobile-ui.md](shells/manual-tests-mobile-ui.md) — the legs. Read when changing
  insets, keyboard avoidance or back.
- [gate-records.md](shells/gate-records.md) — the dated Android and iOS runs. Read when judging what
  has passed.

## Clipboard manual test (Android + iOS)

- [manual-tests-clipboard-keyboard.md](shells/manual-tests-clipboard-keyboard.md) — Android and iOS
  legs. Read when changing a clipboard route.

## Hardware keyboard manual test (Android and iOS)

- [manual-tests-clipboard-keyboard.md](shells/manual-tests-clipboard-keyboard.md) — legs per device.
  Read when changing mobile key routing.
- [gate-records.md](shells/gate-records.md) — the run state. Read when judging what has been run.

## Pinch / pan-zoom manual test (Android + iOS + desktop)

- [manual-tests-mobile-ui.md](shells/manual-tests-mobile-ui.md) — the legs per platform. Read when
  changing touch contacts or scale gestures.
- [gate-records.md](shells/gate-records.md) — the iOS and Android pass records.

## Text field focus, composition and long-press drag manual test (Android + iOS + macOS)

- [gate-records-text-and-modal.md](shells/gate-records-text-and-modal.md) — the eleven-step result
  table. Read when changing text-field focus or composition.

## Adjustable controls screen-reader gate (macOS + Android + iOS)

- [gate-records.md](shells/gate-records.md) — the macOS VoiceOver results and the unrun legs.

## Per-OS desktop shell gate (macOS + Windows + Linux)

- [manual-tests-desktop.md](shells/manual-tests-desktop.md) — checks per host. Read when changing
  per-OS native integration.

## Desktop window geometry (macOS + Windows + Linux)

- [manual-tests-desktop.md](shells/manual-tests-desktop.md) — geometry precedence, the state file,
  and the decorations and window-command API (Decorations and window commands). Read when changing
  window geometry.
- [gate-records-desktop.md](shells/gate-records-desktop.md) — the Linux, macOS and Windows gate
  results.

## Modal dismiss and focus return manual test (desktop)

- [manual-tests-desktop.md](shells/manual-tests-desktop.md) — the six steps. Read when changing
  modal dismiss.
- [gate-records-text-and-modal.md](shells/gate-records-text-and-modal.md) — the Windows and macOS
  runs.

## Browser manual gate (web)

- [manual-tests-web.md](shells/manual-tests-web.md) — the browser checklist. Read when changing
  `frust-shell-web`.

## Google Play adaptive quality (Android)

- [manual-tests-android.md](shells/manual-tests-android.md) — the Tier 3 checklist per Google test
  id, dates and screenshot sizes. Read before publishing an app or changing fold or resize handling.
- [gate-records.md](shells/gate-records.md) — the foldable emulator run.

## Memory-pressure gates

- [manual-tests-android.md](shells/manual-tests-android.md) — iOS Simulator, Android and macOS
  triggers. Read when checking memory-pressure delivery.

## Version Pins

The pins this unit owns, under [DEVELOPMENT.md](DEVELOPMENT.md)'s Version-Pin Policy; each topic
file carries its own table.

- [version-pins-desktop.md](shells/version-pins-desktop.md) — `muda`, `windows-sys`,
  `dispatch2`/`block2`, plus the `arboard` and `objc2-app-kit` notes. Read when bumping a desktop
  binding.
- [version-pins-web.md](shells/version-pins-web.md) — `wasm-bindgen` family, `web-time`,
  `console_log`, `wasm-bindgen-test`. Read when bumping a browser-toolchain pin.

The Android embedding's own Gradle pin:

| Pin | Why | Tripwire |
|---|---|---|
| `androidx.window:window` and `androidx.window:window-java` 1.5.1 (move together) | Folds and hinges for display features. 1.5.1 is the newest stable release; the 1.6 line is alpha and deprecates the callback adapter used here (`WindowInfoTrackerCallbackAdapter`). `implementation`, not `api`: no `androidx.window` type is public. Size: the arm64 release APK grew 59,714 bytes over all four foldables phases, this dependency included (computed; [gate-records.md](shells/gate-records.md)) | `cargo test -p frust-shell-android --test display_features_kotlin_contract`, which pins both Gradle lines; then a Gradle build and `scripts/testing/android-foldable-poses.sh` on a foldable emulator |

## See Also

- [DEVELOPMENT.md](DEVELOPMENT.md) — prerequisites, build/run/test gates, version-pin policy
- [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md) — the unit's design
- [TESTING.md](TESTING.md) — test tiers, golden images, emulator runbook
