# Limitations: Notifications

Remote-notification forwarding and launch hooks on iOS.

Owning crates: `frust-shell-ios`, `frust-plugin`

Read when: handling a remote notification, registering a launch hook or changing `FrustAppDelegate`.

### `notifications-ios-fetch-completion-immediate` — a remote-notification subscriber gets no background time

**Observed**: the iOS shell calls the remote-notification fetch completion handler with `.noData` as soon as the subscribers return, whether or not anything subscribed. A subscriber cannot take over the completion or report new data, and work it starts for later has no background time from this callback.

**Applies to**: iOS.

**Workaround**: do only quick work in the subscriber. An app that needs the background time overrides `application(_:didReceiveRemoteNotification:fetchCompletionHandler:)`, calls `super` with a closure that ignores its argument, and calls the real handler itself when done.

**Why accepted**: subscribers are synchronous callbacks with no completion of their own, and a handler that is never called is worse than an early one.

**Trigger for removal**: `frust_plugin::apple` gives a subscriber a way to hold the completion.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustAppDelegate.swift` (`didReceiveRemoteNotification`); `crates/frust-plugin/src/apple.rs` (`subscribe_app_delegate`).

### `notifications-ios-delegate-methods-always-implemented` — every iOS app implements the remote-notification delegate methods

**Observed**: every iOS app built on the shell implements the three remote-notification application-delegate methods through `FrustAppDelegate`, whether or not it uses notifications. This may produce a UIKit console notice in an app without the `remote-notification` background mode, and an App Store notice about a missing push-notification entitlement. Neither has been observed or ruled out in this repository.

**Applies to**: iOS.

**Workaround**: none in the shell. An app that receives either notice and uses push adds the background mode or the entitlement it names.

**Why accepted**: UIKit delivers these callbacks only to the application delegate, which the shell owns, and no plugin can add a method to it from Rust.

**Trigger for removal**: the methods are added only to apps that use notifications, or a store upload and a device console log show that neither notice appears.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustAppDelegate.swift`.

### `notifications-ios-launch-hook-rules` — launch hooks register at the app crate root, in no defined order

**Observed**: `launch_hook!` compiles only in the app crate's root module, so a plugin cannot register its own hook and the app must invoke the plugin's macro there. The order between hooks is fixed per build but unspecified. A panicking hook does not stop the others in a debug build; a release build (`panic = "abort"`) aborts the app at launch.

**Applies to**: iOS.

**Workaround**: invoke each hook macro in the root module, keep hooks independent of one another, and let no hook panic.

**Why accepted**: the linker takes only the objects of a static library that define a needed symbol, so an entry placed elsewhere may not be linked; linker-section entries carry no ordering.

**Trigger for removal**: a registration mechanism that links a plugin's own entry and defines an order.

**Evidence**: `crates/frust-plugin/src/apple.rs` (module doc *Launch hooks*, `launch_hook!`, `run_launch_hooks`).

### `notifications-ios-forwarding-not-device-run` — launch hooks and app-delegate forwarding have not run on iOS

**Observed**: neither the launch hooks nor the app-delegate forwarding has been run on a device or a simulator. They are verified by build, link inspection and source-contract tests only.

**Applies to**: iOS.

**Workaround**: check the path on a device before relying on it.

**Why accepted**: the code is verified as far as a host can verify it, and the first consumer of the events exercises the rest.

**Trigger for removal**: a recorded device run covering a launch hook, the token callback and a received remote notification.

**Evidence**: `crates/frust-shell-ios/tests/swift_contract.rs`; `crates/frust-plugin/src/apple.rs` (tests).
