# Native Widgets: Layering and the FFI Boundary

The plugin charter, dependency edges, frozen JNI exports and Kotlin classes, and the Material and
thread-key constraints.

Owning crates: `plugins/native-widgets`

Read when: adding a dependency, a JNI export, a Kotlin class or a `thread_local!`, or extending
`NativeComponent`.

## Layer Dependencies

NATIVE_WIDGETS depends on `frust-plugin` (Android JavaVM/Context handle install, the desktop
view-factory registry), `thiserror`/`log`, `jni` on Android, and the `objc2` family on the Apple
arms: iOS takes `objc2-ui-kit`/`objc2-quartz-core`/`objc2-core-text`/`objc2-core-foundation`, macOS
`objc2-app-kit`/`objc2-quartz-core`/`objc2-core-graphics`/`objc2-core-text`/
`objc2-core-foundation`, and both take `block2`/`dispatch2` for the presentation substrate (every
block-based handler and the main-queue hop). Pin rows and feature lists ride
[PLUGINS_DEVELOPMENT.md](../PLUGINS_DEVELOPMENT.md)'s Version Pins. The default-on `frust-api`
feature additionally pulls in `frust`/`frust-core`/`frust-theme`/`kurbo` for the app-facing layer;
with it off the crate is a bare leaf plugin, and `present/` still compiles (it names no framework
type).

On Android and iOS the plugin integrates with `frust-shell-common`'s `platform_view` Mode-B differ
and platform-view-factory contract (see [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)); on
macOS it registers a `DesktopViewFactory` that `crates/frust-shell-macos`' Mode-A host resolves by
`view_type` string — a different integration seam, not a Cargo dependency either way.

This is a chartered leaf plugin: `frust-plugin` + FFI only with default features off, pinned by a
no-default-features conformance gate. The one-generic-factory/one-generic-listener shape per
platform is permanent: a new control extends the existing dispatch, and a control that reports
through a delegate protocol (the tab bar) gains that conformance on the existing target class rather
than a second one. Two chartered exceptions add a host per platform rather than riding the control
dispatch. Native presentations add one presenter — on Android a third frozen Kotlin class,
`FrustNativePresenter` (which tracks every live Activity and picks the one hosting a
`FrustSurfaceView`), plus one frozen JNI export,
`Java_dev_frust_nativewidgets_FrustNativePresenter_nativeOnOutcome`. App chrome adds a fourth frozen
Kotlin class, `FrustNativeChrome`, with four frozen exports,
`Java_dev_frust_nativewidgets_FrustNativeChrome_nativeOnChromeEvent` (`generation, kind, detail`),
`..._nativeOnChromeLost` (`generation`), `..._nativeOnChromeSearch` (`generation, kind, text`) and
`..._nativeOnChromeSearchFocus` (`generation`); its JSON keys, `INSTALL_*` codes, `ICON_SLOT_*` (0
tab, 1 action, 2 leading, 3 toolbar) and `CHROME_MENU_STRIDE`/reselect shift are pinned by
`tests/kotlin_conformance.rs`. The Android module also takes Material Components (`api` scope, so
the consuming app's theme resolves Material3 attributes): the app theme must derive from
`Theme.Material3.*` or `Theme.MaterialComponents.*`, and a stock theme makes chrome fall back to
frust-drawn bars and the sheet/segmented fail soft (`PresentError::Platform` / dead slot), never
crash; adding the plugin gives the app-owned `FrustAppTheme` a Material 3 parent (the
`AndroidThemeParent` contribution, [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)). On Android every
Rust `thread_local!` static takes one pthread key from a process-wide limit of 128 shared with the
rest of the process, so the plugin keeps its per-thread state in one `PluginLocals` struct
(`thread_state.rs`) and a new static must pass the `thread_local_budget` guard test;
`scripts/ci/tls-key-count.sh` counts the statics linked into an Android library. Once shipped, JNI
export symbol names and Kotlin package/class names are frozen; each Apple arm gates on its own
`target_os` (`"ios"` for `apple/`, `"macos"` for `appkit/`), never `target_vendor = "apple"` — UIKit
does not exist on macOS, and `coretext.rs` is the one module compiled for both; and the FFI boundary
uses hand-rolled flat-JSON params instead of `serde`, keeping the wire format independent of any
Rust-side type change.

That same FFI boundary caps who can practically extend `NativeComponent`: an app crate cannot
implement it, because doing so means naming raw `jni`/`objc2-ui-kit`/`objc2-app-kit` types this
plugin does not re-export, so its audience is plugin authors who take the FFI dependency directly —
app code stays on the builders.
