//! Backs `frust::BackgroundTask` with a platform service, for apps that opt in. On Android
//! it also backs `frust::LongTask` when the app includes the optional long-task module; on
//! iOS it always does.
//!
//! Call [`install`] once, from `frust::app!(setup = { .. })` or the root
//! `Component::init`. Both run on the UI thread after the reactive runtime exists, and a
//! repeat call after Activity recreation returns `false` harmlessly. A guard begun before
//! `install` is the core no-op.
//!
//! - **Android**: a `shortService` foreground service holds the process while any guard
//!   is live. Protection is best effort. A flush-on-background callback normally runs at
//!   the Inactive edge (`onPause`, app still visible), where a foreground-service start was
//!   allowed on a Pixel 5 (Android 14, targetSdk 36). A timer armed while already Inactive,
//!   or armed by an Inactive flush, runs at the Hidden edge (`onStop`); a start there right
//!   after leaving the foreground was also allowed, under the system's activity-visibility
//!   grace period. Later than that, a start is expected to be refused on targetSdk 31+ (not
//!   exercised); then `is_granted()` is false and the work runs unprotected. The task name may appear in a notification, so keep user
//!   data out of it. Adding this plugin puts `FOREGROUND_SERVICE` and the service in the app's
//!   manifest, so the Play Console needs a foreground-service declaration. An app can
//!   strip both with `tools:node="remove"`; `begin` is then refused and the work runs
//!   unprotected. See the README.
//! - **iOS**: `beginBackgroundTask`/`endBackgroundTask` hold a UIKit assertion per guard;
//!   nothing is added to the app's manifest or `Info.plist`. A `frust::LongTask` runs as a
//!   continued processing task on iOS 26 and later, if the app's `Info.plist` permits its
//!   identifier and the app links BackgroundTasks.framework; otherwise it gets the same
//!   short assertion and reports `LongTaskGrant::ShortGrace`.
//! - **Everything else**: [`install`] returns `false`.
//!
//! `BackgroundTask::expired` is the app's signal on Android. It reads `true` when the
//! system refused the service, which `begin` reports through `is_granted`, and when the
//! protection ended: a 150 s watchdog (below the system's 3-minute `shortService` limit)
//! or the system's own timeout. The work is never cancelled for you.

#[cfg_attr(
    not(target_os = "android"),
    allow(dead_code, reason = "only the Android backend tracks live tasks")
)]
mod registry;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod android_long;
#[cfg(target_os = "android")]
use android as platform;

#[cfg(target_os = "ios")]
mod apple;
#[cfg(any(target_os = "ios", test))]
mod apple_long;
#[cfg(target_os = "ios")]
use apple as platform;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod unsupported;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use unsupported as platform;

/// Install this platform's `frust::BackgroundTask` backend. Returns whether it was
/// installed: `false` on a repeat call, on a platform with no backend, and on Android when
/// the plugin's Gradle module is missing from the app. UI-thread-only once the reactive
/// runtime exists.
///
/// On Android this also installs the `frust::LongTask` backend if the app includes the
/// optional long-task module, and on iOS always; neither affects the result.
pub fn install() -> bool {
    platform::install()
}
