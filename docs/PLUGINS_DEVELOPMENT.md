# Frust - PLUGINS Development

Device gates and version pins owned by the PLUGINS unit (`frust-plugin` plus the `plugins/`
capability crates). Shared prerequisites, build/run commands, the standard verify gate, the
Android/iOS compile gates, and the version-pin *policy* live in [DEVELOPMENT.md](DEVELOPMENT.md);
the unit's design lives in [PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md), its conventions in
[PLUGINS_CODE_STANDARDS.md](PLUGINS_CODE_STANDARDS.md). The model plugins (`plugins/models`,
`plugins/onnx`) keep their gates, manual tests and pins in [AI_ARCHITECTURE.md](AI_ARCHITECTURE.md).

A plugin's Android module and Swift package are reached through `packages::locate` and wired by
`platform_wiring::sync` (`frust.plugin.<module>.dir` in `android/local.properties`, an
`ios/<Package>` symlink). Re-running Add Plugin, or `frust run`/`frust build` with `-d android|ios`,
re-syncs.

Each gate or pin group below lives in a topic file under `docs/plugins/`; read only the one you need.

## Shared-preferences manual test (desktop + Android + iOS)

[storage-gates.md](plugins/storage-gates.md) — kill-and-relaunch persistence gate. Read when verifying shared-preferences.

## Secure-storage manual test (desktop + Android + iOS)

[storage-gates.md](plugins/storage-gates.md) — persistence, biometric and Linux-fallback gate. Read when verifying secure-storage.

## Camera manual test (Android + iOS)

[camera-video-gates.md](plugins/camera-video-gates.md) — permission, preview, capture, torch and scan gate. Read when verifying the camera.

## IAP manual test (Android + iOS)

[device-services-gates.md](plugins/device-services-gates.md) — pointer to the plugin README checklist. Read when verifying purchases.

## Video-player manual test (Android + iOS + macOS)

[camera-video-gates.md](plugins/camera-video-gates.md) — sources, fit, slot lifecycle, audio and macOS host. Read when verifying video playback.

## URL-launcher manual test (desktop + Android + iOS)

[links-and-auth-gates.md](plugins/links-and-auth-gates.md) — launch, return legs and maps buttons. Read when verifying the URL launcher.

## File-dialogs manual test (desktop + Android + iOS)

[file-dialogs-share-gates.md](plugins/file-dialogs-share-gates.md) — gate scope and compile tripwires. Read when verifying dialogs or folder grants.
[gate-records.md](plugins/gate-records.md) — dated results and owed legs.

## Share manual test (desktop + Android + iOS)

[file-dialogs-share-gates.md](plugins/file-dialogs-share-gates.md) — per-platform share legs. Read when verifying the share sheet.

## QR manual test (desktop + Android + iOS)

[charts-qr-gates.md](plugins/charts-qr-gates.md) — scan the tile. Read when verifying the QR view.

## Charts manual test (desktop + Android + iOS)

[charts-qr-gates.md](plugins/charts-qr-gates.md) — live, gap, idle, dim and families checks. Read when verifying charts.
[gate-records.md](plugins/gate-records.md) — the dated device record and open findings.

## Auth-session manual test (Android + iOS + macOS)

[links-and-auth-gates.md](plugins/links-and-auth-gates.md) — callback, cancel, busy, ephemeral and Gradle tripwires. Read when verifying auth-session.

## i18n manual test (desktop + Android + iOS)

[i18n-gates.md](plugins/i18n-gates.md) — the device checklist. Read when verifying localisation.

## Network-image manual test (desktop + Android + iOS)

[photo-library-and-images-gates.md](plugins/photo-library-and-images-gates.md) — cold load, offline and fixture legs. Read when verifying the image cache.

## Device-info manual test (desktop + Android + iOS)

[device-services-gates.md](plugins/device-services-gates.md) — memory figures per platform. Read when verifying device-info.

## Photo-library manual test (Android + iOS + desktop)

[photo-library-and-images-gates.md](plugins/photo-library-and-images-gates.md) — pick, browse, originals, decode and thumbnail legs. Read when verifying the photo library.

## Permissions manual test (Android + iOS + macOS)

[device-services-gates.md](plugins/device-services-gates.md) — per-permission legs and robustness. Read when verifying permissions.

## Background task manual test (Android + iOS)

[device-services-gates.md](plugins/device-services-gates.md) — guarded write legs on Android and iPhone. Read when verifying the background task.

## Notifications manual test (Android + iOS)

[notifications-gates.md](plugins/notifications-gates.md) — the playground's Notifications page and the dated record. Read when verifying notifications.

Send a test push to the Simulator with `xcrun simctl push booted <bundle id> push.apns`; example
payloads are in the plugin's [README](../plugins/notifications/README.md).

## Reaching the JavaVM and Context from an app crate (Android)

[android-host-access.md](plugins/android-host-access.md) — `frust_plugin::android` from an app crate, and the TLS trust store. Read when writing app-side JNI or network code.

## Material asset regeneration

[maintenance-recipes.md](plugins/maintenance-recipes.md) — regenerating icons and fonts. Read when changing Material assets.

## Locale test lock

[maintenance-recipes.md](plugins/maintenance-recipes.md) — the shared `LocaleSlotGuard`. Read when a plugin test touches the default locale.

## Writing a plugin outside this repository

[external-plugins.md](plugins/external-plugins.md) — layout, discovery, keep rules, entitlements and commands. Read when authoring an out-of-tree plugin.
[gate-records.md](plugins/gate-records.md) — the fixture's dated device gate.

## Version Pins

Pins sit in the Version Pins section of the topic file for their family, under [DEVELOPMENT.md](DEVELOPMENT.md)'s Version-Pin Policy:

- [pins-platform-and-os.md](plugins/pins-platform-and-os.md) — Android handle slot, Apple ObjC bridge, secure storage, clipboard, file dialogs, database.
- [pins-native-widgets.md](plugins/pins-native-widgets.md) — UIKit/AppKit bindings and Material Components.
- [pins-camera-video-iap.md](plugins/pins-camera-video-iap.md) — CameraX, Media3, AVAudio, OpenIAP.
- [pins-auth.md](plugins/pins-auth.md) — authentication services, browser, activity, the OAuth crates.
- [pins-i18n.md](plugins/pins-i18n.md) — Fluent, ICU4X, jiff. [pins-network-image.md](plugins/pins-network-image.md) — reqwest, rustls, WebP.

## See Also

- [DEVELOPMENT.md](DEVELOPMENT.md) — prerequisites, build/run/test gates, version-pin policy
- [PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md) — the unit's design
- [PLUGINS_CODE_STANDARDS.md](PLUGINS_CODE_STANDARDS.md) — the unit's conventions
- [NATIVE_WIDGETS_ARCHITECTURE.md](NATIVE_WIDGETS_ARCHITECTURE.md) — the native-control plugin
