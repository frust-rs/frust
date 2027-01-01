# iOS Shell

The iOS C-ABI boundary and CADisplayLink frame pipeline, and the render-thread split that overlaps
startup.

Owning crates: `frust-shell-ios`

Read when: changing the iOS FFI glue, deep-link or app-delegate forwarding, launch hooks, the
startup span recorder or iOS frame pacing.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-ios` | Sanctioned-unsafe C-ABI FFI boundary, app-binding macro, and CADisplayLink-driven frame pipeline, with optional present-sync gating against platform-view geometry. `FrustSceneDelegate` forwards a web-browsing `NSUserActivity` (a universal link) through the same `handleDeepLink` path as a custom-scheme link, cold start and running; each mobile shell holds ONE pending link until the Rust side is ready (Android forwards any intent data URI the same way). `frust_app_is_dark` exports the app's resolved brightness and `frust_status_bar_icons_are_light` the status bar's icon colour; the view controller polls both per tick, driving the keyboard appearance from the first and the status-bar style from the second. `FrustViewHost` also serves hosted surfaces (one `FrustHostedSurfaceView` per id, six `frust_hosted_*` exports; see [native-view-hosting.md](native-view-hosting.md)) |

## Data Flow

### App-delegate forwarding and launch hooks

`ios_app!` emits six app-delegate exports that take no handle, all called by `FrustAppDelegate`:
`frust_did_finish_launching`; the forwarders `frust_on_remote_notification_token`,
`frust_on_remote_notification_registration_failed` and `frust_on_remote_notification`; and
`frust_offer_fetch_completion` and `frust_withdraw_fetch_completion` around the third forwarder.
At launch, `didFinishLaunchingWithOptions` runs the linked launch hooks and then dispatches
`AppDelegateEvent::DidFinishLaunching`, all before `frust_init`. None of the six starts the frust
runtime; each installs the shell's logger first.

For a remote notification the delegate offers the fetch completion handler, forwards the event
and withdraws the offer. A subscriber may take it during the dispatch
(`AppDelegateEvent::take_completion`, which returns a `CompletionToken`); it then answers, or the
token answers no-data after `BACKGROUND_COMPLETION_CAP` (25 s). When nobody takes it, the
delegate answers `.noData` itself as soon as the subscribers return. UIKit gets that background
callback only when Info.plist `UIBackgroundModes` lists `remote-notification` (the delegate's
`responds(to:)`, which covers a subclass override too). Plugins hear these events through
`frust_plugin::apple::subscribe_app_delegate`. A panicking subscriber or
hook is contained, counted and logged, except in release builds, which abort on panic. An app's
`AppDelegate` override of any of these methods must call `super`, or the event is not forwarded and,
for `didFinishLaunchingWithOptions`, no hook runs. See
[substrate-and-charter.md](../plugins/substrate-and-charter.md).

### iOS render-thread split

`frust-shell-ios`'s default (split) executor overlaps startup: the render thread is spawned and
starts GPU bring-up (adapter/device/renderer-ready) *before* the UI thread joins the background
font-preinit thread, so the two longest serial stretches of cold start run concurrently. Both share
one startup-span recorder (`SharedStartupSpans`) that locks only for its own record/take, never
across the blocking GPU tail (drawable acquire plus submit), a UIKit watchdog hazard; after the
first present the render thread drops to a lock-free handle. The threads race onto one startup line,
so read each span's own delta, not its position.

Frame pacing is unchanged (two frames in flight, `crates/frust-gpu/src/surface.rs`); pre-acquiring a
drawable was rejected, as one parked across a `Pause` is a watchdog hazard. A `perf-trace`-only
`FRUST_PACE_TRACE` dial emits one `frust-perf ios-pace` line per rendered frame (wake/idle/acquire/
submit/loop time plus `p2p_us`, the submit-to-submit cadence). `FramePasses::total` sums the UI and
render threads' concurrent spans, so it is a cost, not an interval to read a dropped vsync out of.

### iOS display features and scene-screen reads

`frust_set_display_features` and `frust_set_vertical_bar_edge` (declared in `frust_ffi.h`) deliver
the reserved regions and the vertical-bar edge into `IosAppHandle` (iOS 27.1+; see
[lifecycle-and-signals.md](lifecycle-and-signals.md)). The host reads no `UIScreen.main`: the
scale comes from the trait collection (a display-scale observer follows the scene between
screens), the refresh rate from the scene's screen, and the keyboard frame is converted from the
scene screen's coordinate space.
