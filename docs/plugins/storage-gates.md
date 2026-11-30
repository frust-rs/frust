# Storage Plugin Gates

Manual device gates for the shared-preferences and secure-storage plugins.

Owning crates: `frust-shared-preferences`, `frust-secure-storage`

Read when: verifying persistence, the biometric gate or the old-scaffold error on a device or
desktop.

## Shared-preferences manual test (desktop + Android + iOS)

A kill-and-relaunch persistence gate for `frust-shared-preferences` (`plugins/shared-preferences`),
against a fresh `frust create` app: add `frust-shared-preferences` to its `Cargo.toml`, persist the
root component's count in `src/lib.rs` through it:

- **Persistence:** bump the count, kill the app, relaunch it, and confirm it survived — desktop
  preview, an installed Android device, and an installed iPhone.
- **Old-scaffold graceful error:** a project scaffolded *before* the plugin existed must still boot
  with empty state rather than crash (`PrefsError::PlatformNotInitialized`, caught by the app's load
  path).
- **macOS storage-location caveat:** the unbundled desktop preview (no `CFBundleIdentifier`) writes
  `NSUserDefaults` to the global defaults domain rather than an app-specific plist — a
  storage-location difference, not a behavioral one.

## Secure-storage manual test (desktop + Android + iOS)

A device/emulator gate for `frust-secure-storage`, against an app that depends on the plugin
per **only** `plugins/secure-storage/README.md`:

- **Persistence:** store a value, kill/relaunch the app, confirm it reads back — desktop, an
  installed Android device, and an installed iPhone.
- **Biometric round-trip (physical device only):** open a store with `AuthPolicy::Required`
  following *only* the README's steps; confirm Face ID/Touch ID (iOS) or `BiometricPrompt` (Android
  API 28+) gates each call.
- **Linux without a Secret Service (debug only):** `FRUST_SECURE_STORAGE_INSECURE_FILE=1 cargo run`
  stores and reads back across relaunches; confirm the one-time `warn!` line per process and the
  plaintext file at `data_dir()/frust-secure-storage/insecure-store.json`; a release build must
  refuse the fallback and use the native backend.
- **Old-scaffold graceful error:** a pre-plugin scaffold must surface a typed
  `PlatformNotInitialized`, never crash.
- **Add Plugin dialog:** clean scaffold builds with zero hand edits.
- **`--overwrite` caveat:** `frust create --overwrite` re-renders the project and drops every
  addition above; recovery is re-running Add Plugin (idempotent).
