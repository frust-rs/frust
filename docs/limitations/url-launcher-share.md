# Limitations: URL launcher, share, storage, deep links

The url-launcher, share, secure-storage and IAP plugins and deep-link hand-off.

### `iap-desktop-unavailable-v1` — every `frust-iap` call errors on desktop, by deferral not by absence

**Observed**: `Iap`'s desktop (macOS/Linux/Windows) backend reports
`IapError::NotAvailable(Unavailability::UnsupportedPlatform)` for every store call, and
`IapError::NotSupportedOnPlatform` for the three platform-specific ones (`acknowledge_purchase`,
`consume_purchase`, `get_pending_transactions`) —
there is no in-app-purchase backend on any desktop target in v1.

**Applies to**: macOS, Linux, and Windows, but not uniformly in nature. macOS
ships the Mac App Store's own StoreKit and Windows ships the Microsoft
Store's API, so a real desktop backend on either is a buildable future
addition kept out only by mobile-first v1 scope — a **deferral**. Linux
alone has no store API to route to at all, the same genuine capability gap
`frust-haptics`'s desktop arm documents.

**Why accepted**: mobile-first v1 scope. The desktop arm is dependency-free
by design (`plugins/iap/Cargo.toml`'s desktop-stanza comment) rather than a
stub around an unfinished backend, so an app's desktop preview build runs
its real store-code path and simply gets nothing back — the same fail-soft
shape every sibling plugin uses.

**Evidence**: `plugins/iap/src/desktop.rs`'s module doc; `plugins/iap/Cargo.toml`'s
desktop-stanza comment; IAP plugin implementation.

### `url-launcher-ios-open-failure-unobservable` — an iOS launch failure has nothing left to report back to

**Observed**: `UrlLauncher::open_external` on iOS dispatches the lookup-and-open sequence onto `dispatch_get_main_queue()` asynchronously (`DispatchQueue::exec_async`) and returns `Ok(())` immediately, before that closure has run. The closure's own call, `UIApplication::openURL_options_completionHandler`, passes `None` for the completion handler, so even a successful dispatch reports nothing back into Rust once it runs. A "no handler for this URL" or "app suspended" failure on this path is therefore unobservable to the caller — once a URL passes validation, `open_external` always returns `Ok(())` on iOS regardless of what actually happens; only a URL the validator refuses gets `InvalidUrl`.

**Applies to**: iOS only; every call to `UrlLauncher::open_external` on that platform.

**Why accepted**: a synchronous main-thread bounce (blocking until the dispatched closure completes) would violate this crate's fire-and-forget, never-block-the-caller contract if `open_external` is ever called from a background thread — `exec_async` is the only shape that holds that contract regardless of caller thread, and there is no result channel back into an already-returned stack frame from a `dispatch_get_main_queue()` closure.

**Trigger for removal**: none anticipated without a callback-based `open_external` API (the crate currently returns before dispatch completes) — a redesign of the crate's synchronous shape.

**Evidence**: `plugins/url-launcher/src/apple.rs`'s module doc (*Main-thread dispatch*, *`unsafe`*) and its `open_on_main`/`open_external` functions.

### `url-launcher-desktop-no-deep-link-return` — a desktop browser launched by `frust-url-launcher` cannot hand a result back

**Observed**: `desktop::open_external` spawns `open`/`xdg-open` (macOS/Linux) or calls `ShellExecuteW` (Windows) and returns as soon as the OS accepts the launch; none of the three has any way for the resulting browser tab to hand a result back to the launching process. `frust-url-launcher` itself offers no return channel.

**Applies to**: macOS, Linux, and Windows alike; an app that uses this plugin alone to start a browser-mediated round trip (for example an OAuth authorization request) on desktop. A desktop OAuth round trip is covered by `frust-auth-session`'s loopback listener (`LoopbackSession`) with the protocol half in `frust-oauth-native`; use those instead of this plugin for that case.

**Workaround**: use `frust-auth-session`'s loopback session for a redirect-based flow; for anything else, a manually pasted code.

**Why accepted**: this plugin's charter is opening a URL, nothing more. Mobile's equivalent return leg goes through `frust::deep_links()`, which has no desktop analogue.

**Trigger for removal**: this plugin grows a completion path of its own, or a desktop deep-link channel ships in the framework.

**Evidence**: `plugins/url-launcher/src/desktop.rs`'s module doc; `plugins/url-launcher/README.md` §3 (*Desktop has no deep-link callback*); `plugins/auth-session/src/loopback.rs` (`LoopbackSession`).

### `url-launcher-desktop-no-association-unobservable` — a macOS/Linux opener that runs but finds no handler reports nothing back

**Observed**: `UrlLauncher::open_external` on macOS/Linux spawns `open`/`xdg-open` and returns as soon as the spawn itself succeeds. The only failure it can classify is spawn-time: `io::ErrorKind::NotFound` (the opener **binary** is absent from `PATH`) maps to `NoHandler`, other spawn errors to `Platform`. The opener's own verdict — `xdg-open` exits nonzero, e.g. `EXIT_FAILURE_OPERATION_IMPOSSIBLE`, when nothing is registered for the URL — arrives only as an exit status on the detached reaper thread, strictly after `open_external` has already returned `Ok(())`. A host with `xdg-open` present but no registered `http`/`https` handler therefore receives `Ok(())` while nothing opened.

**Applies to**: macOS and Linux only. Windows is unaffected (`ShellExecuteW` is synchronous and its return code encodes `SE_ERR_NOASSOC`/`SE_ERR_ASSOCINCOMPLETE`); Android is unaffected (`ActivityNotFoundException` is caught and mapped to `NoHandler`).

**Why accepted**: reading that exit status means waiting for the opener to exit, and `open_external` must not block its caller — the crate's fire-and-forget contract. There is no channel back into a call that has already returned; adding one (callback, channel, polled flag) would change the crate's synchronous shape for one platform alone. `UrlLauncherError::NoHandler`'s doc comment is narrowed to state exactly what each platform detects rather than promising a detection this backend cannot deliver. Directly parallel to `url-launcher-ios-open-failure-unobservable`.

**Related, same code path**: the reaper is a plain `std::thread::spawn`, which panics if the OS cannot create a thread. Under extreme thread exhaustion `open_external` can therefore panic where the pre-fix spawn-and-drop code could not. Judged acceptable (a desktop URL-open path is not a plausible thread-exhaustion site) and recorded rather than hidden; `std::thread::Builder::spawn` would degrade instead of panicking if this ever matters.

**Trigger for removal**: the crate grows an asynchronous completion shape (a callback or awaitable outcome) that can carry a post-return verdict to the caller — for example if the sibling `auth-session` work introduces one that this crate can share.

**Evidence**: `plugins/url-launcher/src/desktop.rs` (the `#[cfg(not(target_os = "windows"))]` arm and its module doc's *Why a reaped exit status can't sharpen `NoHandler` here* section); `plugins/url-launcher/src/lib.rs`'s `NoHandler` doc comment.

### `share-desktop-clipboard-fallback` — desktop has no text share sheet, so `frust-share` copies text and URLs to the clipboard

**Observed**: `Share::text`/`url` on macOS, Linux, and Windows copy the payload through `frust-clipboard` and return `ShareOutcome::CopiedToClipboard`; no sheet appears. Files are separate: macOS opens an `NSSharingServicePicker`, Linux and Windows are `share-files-linux-windows-unsupported`.

**Applies to**: macOS, Linux, and Windows; `Share::text`, `text_anchored` and `url`.

**Why accepted**: no desktop OS exposes a uniform share sheet worth a per-platform backend; a clipboard copy keeps the API usable in desktop previews, and the outcome variant tells the caller which path ran.

**Trigger for removal**: a desktop text share-sheet backend (e.g. a macOS `NSSharingServicePicker` for text) ships.

**Evidence**: `plugins/share/src/desktop.rs`; `plugins/share/README.md`.

### `share-ipad-popover-anchor-optional` — the iPad popover anchor is optional and the playground passes a fixed rect

**Observed**: on iPad the activity sheet is a popover; `Share::text_anchored` takes a `ShareAnchor` rect, and without one the popover is centred with `permittedArrowDirections = 0` (no arrow). The widget tier has no laid-out-rect seam, so the playground's URL page passes a fixed, known-position rect (`SHARE_ANCHOR_RECT`) that drifts if the page layout changes. Unverified on iPad until the share device gate runs.

**Applies to**: iPad only; apps whose share button position is not known in window coordinates.

**Why accepted**: the popover needs a source rect and the framework does not yet surface a widget's laid-out rect to app code; centred-without-arrow is a safe default that never raises.

**Trigger for removal**: the widget tier exposes a laid-out-rect seam the playground (and apps) can read.

**Evidence**: `plugins/share/src/apple.rs` (*iPad popover*); `examples/playground/src/pages/url_launcher.rs` (`SHARE_ANCHOR_RECT`).

### `url-launcher-native-maps-desktop-unsupported` — native map schemes have no desktop handler

**Observed**: `UrlLauncher::open_maps_native` (allowlisted `geo`/`maps`/`comgooglemaps`/`google.navigation`) reuses the Android `ACTION_VIEW` and iOS `openURL` backends and returns `NoHandler` on desktop. On Android, `geo:` resolves under Android 11+ package visibility (Pixel 5, Android 14, playground share/maps device gate).

**Applies to**: macOS, Linux, and Windows.

**Why accepted**: desktops have no registered handler for these schemes; `Maps::directions` / `directions_to` / `show` are the https path that works everywhere.

**Trigger for removal**: a desktop native-maps route.

**Evidence**: `plugins/url-launcher/src/deeplink.rs`; `plugins/url-launcher/src/maps.rs`.

### `url-launcher-mailto-not-launchable` — `mailto:` (and every other non-web scheme) is refused

**Observed**: `UrlLauncher::open_external` runs every URL through `url.rs`'s validator, which accepts only an `http`/`https` scheme immediately followed by `//`. A `mailto:` link — like `tel:`, `sms:` or any custom scheme — returns `UrlLauncherError::InvalidUrl` before any backend runs, and `open_maps_native`'s allowlist covers map schemes only.

**Applies to**: every platform; any app wanting to open a mail composer through the plugin.

**Why accepted**: a security posture, not an omission. The narrow allow-list is what keeps an advisory "open this in the browser" call from ever reaching a script, intent or file handler; widening it is a per-scheme decision with its own validation rules.

**Trigger for removal**: an explicitly allowlisted `mailto:` arm with its own validator, in the shape of `open_maps_native`.

**Evidence**: `plugins/url-launcher/src/url.rs` (rule table and the scheme check); `plugins/url-launcher/src/deeplink.rs`.

### `secure-storage-insecure-file-debug-only` — the plaintext file fallback is debug-desktop-only and not hardened

**Observed**: `frust-secure-storage`'s `insecure_file` backend (opt in via `StoreOptions::with_insecure_file_fallback()` or `FRUST_SECURE_STORAGE_INSECURE_FILE=1`) stores values as plaintext JSON at `data_dir()/frust-secure-storage/insecure-store.json` (0600 on unix, atomic writes). It is compiled only in debug builds on desktop; release builds and mobile log an error and use the native backend. The lock is in-process only, with no cross-process locking, and biometric-gated opens answer `NotAvailable(UnsupportedPlatform)`. Linux and Windows behaviour is verified by host tests and cross-target checks only, not on a device.

**Applies to**: debug builds on macOS, Linux, and Windows that opt in.

**Why accepted**: it exists so `cargo run` previews work on a box without a keyring; confining it to debug builds keeps plaintext secrets out of shipped apps.

**Trigger for removal**: none anticipated; the fallback stays a development aid.

**Evidence**: `plugins/secure-storage/src/insecure_file.rs`.

### `secure-storage-linux-no-secret-service` — Linux without a Secret Service daemon cannot open a secure store

**Observed**: `frust-secure-storage`'s Linux backend goes through `keyring-core` and a Secret Service daemon; on a host with none (a bare session or container), store init fails. Debug builds can opt into the plaintext fallback (see `secure-storage-insecure-file-debug-only`); the error text hints `FRUST_SECURE_STORAGE_INSECURE_FILE=1`. Release builds have no fallback.

**Applies to**: Linux hosts without a running Secret Service (e.g. gnome-keyring, KeePassXC).

**Why accepted**: a secure store without an OS keyring would be plaintext; the debug-only fallback covers development, and production hosts are expected to run a keyring.

**Trigger for removal**: a hardened non-keyring Linux backend, or a documented headless provisioning path.

**Evidence**: `plugins/secure-storage/src/desktop.rs`; `plugins/secure-storage/src/insecure_file.rs`.

### `deep-link-fragment-not-in-route` — a deep link's `#fragment` is not part of the route the router sees

**Observed**: `normalize_deep_link` drops everything from the first `#` before the router parses the link, for every link form; the query is kept. The raw URL, fragment included, stays in `frust::deep_links()` (on both phones the playground's readout shows the whole link).

**Applies to**: any app that routes by deep link and puts data in a fragment.

**Workaround**: read the fragment from `deep_links()`.

**Why accepted**: by design: the router's `Location` has no fragment, and folding it into the last segment or query value would corrupt the route.

**Trigger for removal**: `Location` gains a fragment.

**Evidence**: `crates/frust/src/router_glue.rs`'s `normalize_deep_link`.

### `share-files-linux-windows-unsupported` — `Share::files` has no backend on Linux and Windows

**Observed**: `Share::files` and `files_anchored` return `ShareError::Unsupported` on Linux and Windows (and on web and other targets); only Android, iOS and macOS open a share UI for files. Argument validation (`EmptyPayload`, `TooManyFiles`, `InvalidFile`) still runs first.

**Applies to**: Linux, Windows; every file share.

**Workaround**: reveal the file or copy its path yourself; text and URLs still work through `share-desktop-clipboard-fallback`.

**Why accepted**: neither OS has a share sheet worth a per-platform backend, and a file cannot be meaningfully "shared" to a clipboard the way text can.

**Trigger for removal**: a Linux or Windows file-share backend ships.

**Evidence**: (2026-11-08) `plugins/share/src/lib.rs`, `plugins/share/src/files.rs`; `plugins/share/README.md`.

### `share-android-files-async-staging` — on Android `Share::files` returns `Ok` when the share is enqueued, not when a chooser shows

**Observed**: `Share::files` on Android validates the paths and returns `Ok(Presented)` without blocking on file size; a background thread then copies each file (a snapshot taken at that moment, never a link) into `cacheDir/frust-share/<uuid>/` and starts the chooser. A staging or launch failure is logged under tag `FrustShare` (error class only) and shows no chooser. A chooser Android refuses because the app moved to the background shows nothing and logs nothing. Staging copies are kept at least 24 hours, because a receiver may read the content URI late: each later share deletes the staging directories older than 24 hours (`MAX_AGE_MS`) before staging its own, so with no later share they stay until the system clears the app's cache.

**Applies to**: Android; every `Share::files` / `files_anchored` call.

**Workaround**: use `Share::files_with_result` and await it. It resolves `Err` when staging or the chooser launch fails, and `Completed` with the chosen target's flattened component name when the user picks one. Android sends nothing when the chooser ends silently (Back, or a tap outside it), so the result is then `Unknown`, never `Cancelled`, about half a second after the app is back in front (0.53 to 0.55 s on a OnePlus 9, Android 15; between 0.3 s and 1.0 s on a Pixel 4, Android 13). A chooser Android refuses because the app moved to the background raises no error, so by the code that share also ends `Unknown` once the app is back in front (not checked on a device). The chooser's Copy action for text reports `copy` on API 35 and `Unknown` on API 33. Keep the source files until the future resolves. Shares started while the app stays in the foreground do not meet the refused chooser.

**Why accepted**: staging a large file before returning would block the caller for as long as the copy takes, and a receiver needs the copy to outlive the call.

**Trigger for removal**: a staging lifetime tied to receiver completion. The outcome callback half is met by `Share::files_with_result`; the sync `Share::files` still returns at enqueue.

**Evidence**: (2026-11-08) `plugins/share/platform/android/src/main/kotlin/dev/frust/share/FrustShareHost.kt` (`shareFiles`, `stageAndLaunch`, `prune`); device gates on Pixel 5 (Android 14) and Xiaomi 12 passed for the enqueue-and-chooser path. (2026-12-24) `FrustShareHost.kt` (`shareFilesForResult`, `SilentEnd`); playground debug build on a OnePlus 9 (Android 15, API 35) and a Pixel 4 (Android 13, API 33) for the awaited results above.

### `share-android-silent-end-needs-resume` — on Android a dismissed chooser is noticed only at the app's next resume

**Observed**: Android reports nothing when the chooser is dismissed, so an awaited share ends `Unknown` only after an Activity of the app has resumed and stayed resumed for 500 ms. In split screen, freeform or desktop windowing the chooser may open outside the app's area and the app may never pause, so no resume follows and a dismissed chooser can leave the future pending until a later pause and resume. Traced by reading; not run on a device.

**Applies to**: Android; `Share::files_with_result` and `Share::text_with_result` in multi-window modes.

**Workaround**: do not block the UI on the future; let the user share again or carry on while it is pending.

**Why accepted**: the platform sends no callback for a dismissed chooser, so the app's return to the front is the signal the plugin has.

**Trigger for removal**: Android reports a dismissed chooser, or the host gains a signal that does not need a resume.

**Evidence**: (2026-12-24, traced by reading) `plugins/share/platform/android/src/main/kotlin/dev/frust/share/FrustShareHost.kt` (`SilentEnd`).

### `share-macos-result-before-transfer` — on macOS a share resolves at the choice, and a closed window may leave it pending

**Observed**: `Share::files_with_result` resolves `Completed` when a service is chosen, before the service has read the files; whether it then finishes is not reported. The future otherwise waits for the picker's delegate callback, so a picker whose window closes under it may never report. A picker AppKit silently declines to show from a visible window is not detected either, and that future can stay pending. Escape was checked and resolves `Cancelled`; a click outside the picker and a window close were not run.

**Applies to**: macOS; `Share::files_with_result`.

**Workaround**: keep the source files until the service has finished, not only until the future resolves; do not block the UI on the future.

**Why accepted**: `NSSharingServicePicker` reports the choice alone, and does not say whether showing it worked.

**Trigger for removal**: the backend follows the chosen service to its end and detects a picker that closed or never showed.

**Evidence**: (2026-12-24) `plugins/share/src/macos.rs` (`present_on_main`, `PickerDelegate`); on macOS 27.2.1 a chosen service resolved at the moment of choice and Escape resolved `Cancelled` ([gate record](../plugins/gate-records.md)). The window-close and declined-picker cases are traced by reading.
