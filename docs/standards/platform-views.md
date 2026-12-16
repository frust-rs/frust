# Platform-View Conventions

Mode A and Mode B hosting rules, input routing for hosted native views, and the no-slot rule for
modals.

Owning crates: `frust-widgets`, `frust-shell-macos`, `frust-shell-android`, `frust-shell-ios`,
`frust-native-widgets`

Read when: changing `platform_view`, a host translucent-surface seam, or a native control hosted on
a desktop.

## Platform-View Conventions


- **Mode B is a build-time host configuration, never an app Rust opt-in, and Android/iOS only.** The
  embedding module's overridable `translucentSurface` seam (Android: `FrustSurfaceView`'s
  constructor parameter, fed by `FrustActivity`'s `open val`; iOS: `FrustViewController`'s `open
  var`) must drive the window pixel format, the host's native-sibling z-order and the
  `declare_host_translucent_surface` call *together*, in the same branch — splitting them ships
  black rectangles. App Rust has no matching call; only the two mobile shells' own FFI glue may
  declare it (see the Platform-view flow in
  [data-flow.md](../architecture/data-flow.md)).
- **A desktop host is Mode A: `DesktopExtensions`' platform-view hooks, never an FFI poller.** It
  resolves a slot's `view_type` through `frust_plugin::desktop` rather than naming a plugin crate,
  leaves rects and clips in **logical points**, and treats `on_platform_views_suspended` as
  remove-not-hide — the surface-recreate replay is the way back.
- **A desktop-hosted `NSControl` owns its input; `interactive` means nothing there.** AppKit's
  responder chain routes it, so `frust-shell-macos`' Mode-A host ignores `interactive` and shields —
  add no shielding or hit-test forwarding for `plugins/native-widgets/src/appkit/`'s controls.
- **Mode B paint contract: an unpainted region is a window, not a compositor bug.** `platform_view`
  punches its own slot rect automatically; any other chrome region a Mode B host leaves unpainted
  shows raw OS content — pair translucency with an opaque app-root background (`AppBackground`).
- **A `platform_view` slot never receives `Widget::event` (v1).** Native-view input is OS-routed
  through the host's own view hierarchy, not `EventCtx` — there is no hit-test/dispatch seam for a
  hosted view; don't add pointer handling to `PlatformViewWidget`.
- **A modal is never a slot.** An alert or sheet is host-owned, imperatively requested modal UI — no
  `platform_view` slot, rect or Mode, and no slot inside it
  (`plugins/native-widgets/src/present/mod.rs`).
