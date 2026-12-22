# Dev Loop and Release Builds

Hot-patch watch runs, their restart rules, and the release-build command shapes.

Owning crates: `frust-cli`, `frust-drive`, `frust-tui`

Read when: using `frust run --watch`, diagnosing a restart, or producing a signed or archived
release build.

## Dev Loop

```bash
frust run --watch
```

A debug `--watch` run — the desktop preview, or `-d <device>` for an Android device or a booted iOS
simulator — watches the workspace graph's path classes (every member and local non-member `src/`,
each package's `Cargo.toml`/`build.rs`, `Cargo.lock`, `frust.toml`, `rust-toolchain*`,
`.cargo/config*`; [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)) and **hot-patches** each settled
save-burst (100ms debounce) into the running process: `patched in N ms`, app state and PID kept. It
relaunches from a fresh build only on `restart required: <reason>` (a layout change, a build-input
edit, a path-dependency edit on a device, the patch budget — the classes are under
`no-hot-reload-restart-is-a-rebuild` in [LIMITATIONS.md](../LIMITATIONS.md)). On the desktop,
`--no-hot`, a profile/release build or a `--features` passthrough keeps the plain kill-and-relaunch
loop (`cargo run`, incremental, one relaunch per burst, state reset; it watches only `src/` +
`Cargo.toml`). With `-d <device>` a non-debug build or `--features` is refused, so `--no-hot` is the
only flag that picks the device relaunch loop; a hot run whose setup fails, or that reports it
cannot patch, prints `hot reload unavailable: ...; relaunching on change instead` and falls back to
that same loop, watching only `src/` + `Cargo.toml`. Kill/relaunch and Ctrl-C exit both reach the
whole `cargo run` tree — Unix process-group kill, Windows `taskkill /T /F` (`frust_drive::process`,
shared by every kill path below). Web, a physical iOS device and other devices are not watched
(`--watch` + `-d` refuses them). Measured baselines:
[PERFORMANCE_BASELINES.md](../PERFORMANCE_BASELINES.md) § Dev loop.

**TUI equivalents.** `R` restarts the active workbench session the same way — rebuild + relaunch,
never state-preserving; `o` opens the run dialog. A debug launch of a desktop, an Android device or
a booted iOS simulator runs hot by default, and the dialog's 'Auto-apply on save' (default on) arms
the watcher: each settled save-burst (100ms debounce, shared with `frust-cli` via
`frust_drive::hotpatch::watch`) hot-patches with a `patched in N ms` toast, and the app relaunches
only on `restart required: <reason>`. `r` hot-patches now whatever changed (the way to apply with
auto-apply off); 'Watch: hot patch on save' (`W`) toggles the watcher, and a session not launched
hot relaunches into a hot session on its first watched save. A physical iOS device's `R` reruns
build → install → launch and watch is refused there (mechanism and refusals:
[TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)).

## Release Builds

```bash
# Android: signed release APK (needs resolvable signing material, not just a file's
# existence — the `[signing]` gate in docs/CLI_ARCHITECTURE.md)
frust build apk --release

# For your own device only: release build signed with the Android debug key, never distribute it
# (rules: docs/cli/signing-and-desktop-bundles.md)
frust build apk --release --debug-signed
frust run --release --debug-signed

# Other Android artifact shapes
frust build apk --debug
frust build apk --profile
frust build apk --release --split-per-abi --target-platform android-arm64,android-x64
frust build appbundle --release --build-name 1.2.3 --build-number 7

# iOS: signed device build, unsigned device build, App Store archive
frust build ios
frust build ios --no-codesign
frust build ipa --export-method app-store-connect

# Remove build output (cargo clean + build/, see Build Output Layout above)
frust clean
```

`--flavor <name>` needs a `[flavors.<name>]` in `frust.toml`, or a native Gradle flavor / Xcode
scheme+configuration of that name, not both; see [CLI_DEVELOPMENT.md](../CLI_DEVELOPMENT.md) §
Identifiers and flavors. R8 minification, 16KB alignment, release-lean mode and the debug-signed
`frust_bench` size-matrix APK (never distribute it):
[PERFORMANCE_BASELINES.md](../PERFORMANCE_BASELINES.md) § Release artifacts.
