# iOS Shell

The iOS C-ABI boundary and CADisplayLink frame pipeline, and the render-thread split that overlaps
startup.

Owning crates: `frust-shell-ios`

Read when: changing the iOS FFI glue, deep-link forwarding, the startup span recorder or iOS frame
pacing.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-ios` | Sanctioned-unsafe C-ABI FFI boundary, app-binding macro, and CADisplayLink-driven frame pipeline, with optional present-sync gating against platform-view geometry. `FrustSceneDelegate` forwards a web-browsing `NSUserActivity` (a universal link) through the same `handleDeepLink` path as a custom-scheme link, cold start and running; each mobile shell holds ONE pending link until the Rust side is ready (Android forwards any intent data URI the same way). `frust_app_is_dark` exports the app's resolved brightness; the view controller polls it per tick and drives the status-bar style and keyboard appearance from it |

## Data Flow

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
