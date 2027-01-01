# Plugin Substrate and the Layering Charter

The shared `frust-plugin` substrate, the dependency charter every plugin follows and the conventions
that hold across plugins.

Owning crates: `frust-plugin`, every plugin crate

Read when: adding a plugin, touching `frust-plugin`, or deciding which crates a plugin may depend
on.

## Overview

PLUGINS is the leaf plugin tier sitting beside the `frust` facade. `frust-plugin` is the shared
substrate, with three meeting points between shells and plugins: the Android platform-handle slot
(JavaVM/Context) a shell writes and a JNI-reaching plugin reads, the desktop view-factory registry a
plugin writes and a desktop shell reads, and `apple`, whose app-delegate events the iOS shell
dispatches and plugins subscribe to, with launch hooks the app crate registers. On top of it sit the
independent OS-capability plugins — `shared-preferences`, `secure-storage`, `camera`, `clipboard`,
`haptics`, `iap`, `video-player`, `url-launcher`, `auth-session`, `share`, `file-dialogs`,
`connectivity`, `device-info`, `permissions`, `photo-library`, `background-task` and
`notifications` — each exposing one platform-independent public API behind a per-platform backend.

See [ARCHITECTURE.md](../ARCHITECTURE.md) for how PLUGINS relates to the other units; the model
plugins (`plugins/models`, `plugins/onnx`) are the AI unit,
[AI_ARCHITECTURE.md](../AI_ARCHITECTURE.md).

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `crates/frust-plugin` | Android platform-handle substrate (JavaVM/Context) plus a scoped JNI-attach helper, and the process-global desktop view-factory registry a plugin publishes a native-view factory into and a desktop shell resolves a `view_type` through. The registry is std-only and compiles on every target; the Android slot is inert off Android. The `apple` module is std-only, without `objc2`, and compiles on every target: `subscribe_app_delegate` (plugin side) and `dispatch_app_delegate` (shell side) carry `AppDelegateEvent`s, and `launch_hook!` registers a `fn(&LaunchInfo)`, invoked from the app crate's root module (a plugin wraps it in a macro of its own), that the shell runs with `run_launch_hooks`. Only the iOS shell dispatches and runs them; hooks are registered on Apple targets only. An OS completion handler travels as a one-shot `CompletionToken`, answered with a `CompletionResult`: the shell offers a remote notification's with `offer_fetch_completion` and `withdraw_fetch_completion`, a subscriber takes it with `AppDelegateEvent::take_completion`, and a plugin wraps a handler of its own with `CompletionToken::new`. Its leaf `texture` mailbox (`TextureSink`, `TextureFrame`, `TextureFormat::Rgba8`, `FramePayload::{Cpu, Native}`, `NativeHandle`) is the plugin-side half of the texture bus: a producer pushes frames, the facade's source side takes the latest |

## Layer Dependencies

Each of `shared-preferences`, `secure-storage`, `camera`, `clipboard`, `haptics` and `iap` depends
on `frust-plugin` and, where it needs a data directory, `frust-paths`, plus its own target-gated FFI
crates: `jni`/`ndk-context` on Android; `objc2` and the matching `objc2-*` crates (foundation,
security, local-authentication, av-foundation, ui-kit, etc.) on Apple; `keyring-core` plus a
secret-service/Credential-Manager backend for `secure-storage`'s desktop/Linux/Windows path;
`arboard` for `clipboard`'s desktop text backend (macOS shares this arm rather than its Apple one,
since `UIPasteboard` is UIKit-only).

This is an architectural charter, not just current practice: a plugin depends on `frust-plugin`
(plus `frust-paths` where needed) and FFI crates only if it reaches the OS through one, never
another `frust-*` framework crate (`device-info` takes only `frust-plugin` and `log` plus
`jni`/`libc`/`objc2`/`objc2-foundation`/`windows-sys` target rows and reads `/proc/meminfo` itself
rather than depending on `frust-engine`'s `device_memory_bytes`); and the facade never depends on
or re-exports a plugin —
the dependency always runs from an app's own manifest into the plugin, never through the facade. The
substrate is directional at each meeting point — **shells write platform handles and plugins read
them; plugins write desktop view factories and desktop shells read them; the iOS shell dispatches
app-delegate events and plugins subscribe; the app crate registers launch hooks and the iOS shell
runs them** — which keeps `frust-plugin` a leaf, with neither shell nor plugin naming the other.

Each plugin's backends are cfg-gated modules (`apple`/`android`/`file`/`desktop`/`unsupported`)
behind one platform-independent public API, with FFI dependencies target-gated rather than
unconditional.

A few cross-plugin conventions hold as boundary facts rather than mere style: pre-init detection is
a plain atomic flag checked first, so a `NotInitialized` error holds even under `panic=abort`; a JNI
attach is always scoped per call, never held permanently; and a store shared with the OS namespaces
its keys so plugin keys cannot collide with another library's. Plugin Kotlin/Swift host code may
ship warn-level store/host-failure logs in release builds — release-lean governs Rust's own `log`
output only, and payload-content hygiene (truncation/redaction) is a separate concern: `iap`'s
`Purchase`/`PurchaseInput`/`ActiveSubscription` redact their bearer token in `Debug`, and
host-payload excerpts embedded in error strings are capped at `PAYLOAD_EXCERPT_BYTES`.
`AppDelegateEvent`'s `Debug` prints the device token and the notification payload as lengths only (a
registration-failure message is printed whole).
`frust-reactive`'s `spawn_blocking` is the documented pairing for every plugin's blocking or gated
call (biometric prompts, camera permission/capture, every `iap` store round trip except
`request_purchase`/`set_purchase_listener`) — see [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md).

## Data Flow

- The OS can start an app's process with no UI (an Android receiver or service, an iOS background
  notification). A plugin reaches Rust there through its own JNI native, after
  `dev.frust.FrustNativeLibrary.ensureLoaded`, or through `frust_plugin::apple`. Such code gets no
  frust runtime, signals, executors or UI (nothing from `frust-reactive` or a widget crate); std,
  `frust-plugin`'s handles, `frust-paths` and the platform plugins built on them are allowed. It
  may run on any thread, concurrently with itself, inside the OS's time limit, and must not let a
  panic cross the FFI boundary.
- Android requires an explicit platform-handle init (JavaVM/Context, via `frust_plugin::android`)
  before any plugin can reach the OS, done through scoped, per-call JNI attaches; Apple needs no
  init step since `objc2` reaches the ObjC runtime globally. `camera`, `iap`, `video-player`, and
  `auth-session` each ship their own Android `ContentProvider`-based init provider, installing the
  process's `Context` before `Application.onCreate` runs — four independent users of the same
  bootstrap pattern; `camera`, `iap`, and `auth-session` additionally cache the resumed `Activity`
  via `ActivityLifecycleCallbacks`, since billing/capture/Custom-Tab-launch flows all need one to
  launch a platform sheet, while `video-player` registers no such callback. `url-launcher` needs
  neither: its Android backend runs off the process-lifetime application `Context` the shell already
  installs.
- Each plugin exposes one platform-independent public API (`SharedPreferences`/`SecureStorage`/
  `Camera`/`Clipboard`/`Haptics`/`Iap`) that dispatches to a per-platform backend implementation; a
  shared conformance suite validates all backends uniformly, including a test-only file/desktop
  harness (`haptics` has no desktop backend to conform, being unavailable there by design; `iap`'s
  suite runs only against a `cfg(test)` in-memory fake store, since neither mobile backend can run
  host-side at all).

- Blocking or gated calls (secure-storage's biometric gate, camera's permission/capture, every `iap`
  store call except `request_purchase`) fail fast with a typed UI-thread error rather than parking
  when invoked on the platform UI thread; callers re-issue the call via
  `frust_reactive::spawn_blocking`.

## Key Types

| Type | Purpose |
|------|---------|
| `PlatformHandleError` | Error reported when platform handles aren't yet installed or a JNI attach fails |
| `DesktopViewFactory` / `DesktopViewHandle` | `frust-plugin`'s desktop-registry vocabulary: the main-thread-only create/update-params/dispose trait a plugin registers per `view_type`, and the `!Send`, +1-retained native-view pointer handed to a desktop shell on create and given back on dispose |
| `AppDelegateEvent` / `AppDelegateSubscription` | One application-delegate callback the iOS shell forwards (launch finished, APNs token, registration failure, remote notification as JSON), and the guard that keeps a subscriber registered until dropped; earlier events are not replayed |
| `CompletionToken` / `CompletionResult` | An OS completion handler answered exactly once, with new data, no data or failed; it answers no-data by itself when dropped or when its cap runs out (`BACKGROUND_COMPLETION_CAP` for the shell's offer) |
| `LaunchInfo` | What UIKit said about the launch (`remote_notification`), passed to every launch hook |
