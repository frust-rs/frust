# Limitations: Desktop shells

Window, decoration, menu, installer and lifecycle limits of the macOS, Linux and Windows shells.

### `desktop-decorations-creation-time-only` — the window frame style is fixed when the window is created

**Observed**: `DesktopConfig::decorations` and `title_buttons` are read once, while the window
attributes are built. There is no runtime setter, so an app cannot switch between `Full`, `None`
and `NoTitleBar` after launch.

**Applies to**: every desktop shell.

**Why accepted**: the frame style changes the window's style mask, title-bar state and (on
Windows) shadow, and none of that is verified to survive a live switch on all three OSes. Every
known use picks one style at startup.

**Evidence**: `crates/frust-shell-desktop/src/config.rs` (`Decorations` docs);
`crates/frust-shell-desktop/src/app_handler.rs` (`apply_decorations`).

**Trigger for removal**: an app that needs a live switch, and a gate showing the switch is sound on
each OS.

### `desktop-title-buttons-macos-best-effort` — traffic-light placement under `NoTitleBar` is best effort

**Observed**: winit 0.30 has no API to place the macOS window buttons, so
`frust-shell-macos::title_buttons` moves the three `NSButton`s inside their title-bar view by an
AppKit technique AppKit does not support. It is re-applied on resize and fullscreen exit, skipped
in fullscreen, and a hierarchy that differs from the assumed one leaves the buttons at the OS
position with one warning.

**Applies to**: macOS apps passing `TitleButtons` under `Decorations::NoTitleBar`.

**Why accepted**: without it the buttons cannot be aligned with an app-drawn bar; the failure mode
is the OS default position.

**Evidence**: `crates/frust-shell-macos/src/title_buttons.rs` module docs.

**Trigger for removal**: a winit release that exposes window-button placement.

### `desktop-windows-menu-bar-undecorated-unverified` — a menu bar on an undecorated Windows window is not drawn

**Observed**: winit keeps `WS_CAPTION` on an undecorated window and zeroes its non-client area.
`frust-shell-windows` still installs the `HMENU` (`GetMenu` returns it) and warns once, but the
Windows gate saw no menu bar drawn, no space reserved, and nothing opening where it would sit.
(The id keeps its historical `-unverified` suffix because the runtime warning cites it.)

**Applies to**: Windows apps combining a native menu spec with `Decorations::None` or
`NoTitleBar`.

**Why accepted**: an app that draws its own title bar draws its own menu there; keyboard access to
the hidden `HMENU` is untested.

**Evidence**: Windows row of the decorations gate (`docs/shells/manual-tests-desktop.md` § Decorations and
window commands); `crates/frust-shell-windows/src/lib.rs` (`menu_on_undecorated` and its warning).

**Trigger for removal**: the shell skips the `HMENU` when undecorated, or the combination is
documented as unsupported in the API.

### `desktop-linux-wayland-minimized-unreported` — `WindowState.minimized` is always `false` on Wayland

**Observed**: Wayland gives a client no minimized state, so winit reports `is_minimized()` as
unknown and the desktop shell publishes `minimized: false`. `WindowCommand::Minimize` works (the
compositor hides the surface); restoring is the compositor's, not the app's.

**Applies to**: Linux Wayland sessions reading `use_context::<WindowState>()`.

**Why accepted**: a protocol limit, not a frust gap; X11, Windows and macOS report it.

**Evidence**: Linux Wayland row of the decorations gate (`docs/shells/manual-tests-desktop.md` § Decorations
and window commands); `crates/frust-shell-desktop/src/window_control.rs` (`is_minimized`).

### `desktop-macos-reopen-gap-already-active` — Dock-click reopen does not re-show an already-active hidden window

**Observed**: winit 0.30 owns `NSApplication`'s delegate and panics if replaced, so
`applicationShouldHandleReopen:` is unreachable; `frust-shell-macos` instead observes
`NSApplicationDidBecomeActiveNotification`. AppKit does not post that notification when the app is
already active — only on a genuine activation transition — so a Dock click on an already-active
app whose window is hidden does not re-show it. A `MenuSpec` app-item activated while the window is
hidden also stays queued (bounded at 64, oldest dropped with a warning) until some other event
produces a frame.

**Applies to**: macOS apps that hide (rather than close) their window and rely on Dock-click to
bring it back.

**Why accepted**: no public reopen hook exists in winit 0.30; the notification observer is the best
available substitute; the gap's exact shape was confirmed live on real hardware.

**Evidence**: runtime confirmation on a MacBook: a
Dock click on the already-active app with the window hidden did not re-show it (gap reproduced
exactly); the inactive-path reopen works.

### `desktop-macos-quit-skips-executor-drop` — ⌘Q, menu, Dock and logout Quit bypass the whole `ShellHandler` `Drop` chain

**Observed**: `frust-shell-macos`'s app-menu Quit (⌘Q) is a frust-owned item (`frust.app.quit`)
answered synchronously on the AppKit main thread, so it works while the window is hidden; it asks
`frust_reactive::request_app_exit()` and on `Exit` calls `-[NSApplication terminate:]`, the route
Dock Quit and logout also take. On that route winit dispatches `LoopExiting`, but
`run_app` never returns — AppKit tears the process down itself instead of returning control to
Rust, so none of `ShellHandler`'s locals unwind. That skips its entire `Drop` chain, not only the
frame executor: app `State`, `RenderRoot`, `TextContext`, the accesskit adapter, `FrameExecutor`
(render-thread join and final present), `MacosExtensions`' menu +
observer, and anything else reachable from app `State` — including cleanup that would normally ride
root-`Owner` disposal rather than a hand-rolled `Drop` (see
[docs/CODE_STANDARDS.md](../CODE_STANDARDS.md) § State & Reactivity Conventions). A window-close
request under the default policy (`CloseAction::Exit`) is unaffected and does take the full
drop-chain shutdown.

**Applies to**: macOS apps quitting via ⌘Q, the app menu's Quit item, Dock Quit or logout.

**Why accepted**: scoped to the frame executor only — it holds no pending cache write (the
desktop shell persists the pipeline cache once, after the surface install, and Metal has no
`PIPELINE_CACHE` anyway, per `frust-shell-desktop`'s own `cache` module docs), and nothing in the crate calls `std::process::exit`, so nothing observable is
lost there specifically. That scoping does **not** extend to the rest of the skipped chain: an app
holding an OS-resource-owning plugin handle in its `State` gets no chance to release it on this
route. `frust-camera`'s `AppleSession` (shared by macOS and iOS; its `Drop` releases the capture
device) is a real current instance of this, not a hypothetical one — a `CameraSession` reachable
from app `State` on this quit route leaves the camera device unreleased by any Rust-side cleanup.
Both routes were observed live on real hardware. A later fix would route termination through
`appkit_glue`'s `applicationShouldTerminate:` (`NSApplication.TerminateReply.terminateLater`, run
the graceful shutdown, then `terminateNow`) instead of the current
immediate `terminate:` call.

**Evidence**: `plugins/camera/src/apple.rs` (`AppleSession`'s `Drop`, module doc's macOS-shares-the-Apple-arm
note). Runtime confirmation on a MacBook:
the `terminate:` route (menu Quit and ⌘Q, including while the window was hidden) exits without
`run` returning; the close-window route returns from `run` cleanly (exit code 0).

### `desktop-macos-app-menu-title-process-name` — the bold application-menu title shows the process name, not `DesktopConfig::app_name`, for unbundled binaries

**Observed**: AppKit derives the bold application-menu *title* in the menu bar from the
bundle/process name and ignores the installed `NSMenu` item's title for unbundled binaries. A
`cargo run`-style dev binary named "Frust Gate" via `DesktopConfig` shows `frust-gate` (the
process name) as the bold menu title, while every item label inside it (About/Hide/Quit Frust
Gate) correctly carries the configured name. Verified live on a MacBook (2026-08-15).

**Applies to**: unbundled macOS dev-preview launches (`cargo run` / `frust run` fallback) using a
desktop shell.

**Why accepted**: no public API sets the application-menu title for an unbundled process — it is
sourced from the process/bundle name, not from any NSMenu item. A `.app` bundle ships
`CFBundleName` (from `DesktopConfig::display_name`) in every `Info.plist`, and a MacBook run
(2026-08-17) confirmed that a `frust build macos` bundle's bold menu title reads the display name.
The shell's default About/Hide/Quit item labels follow the same name — `resolve_app_name` prefers
the bundle's `CFBundleDisplayName`/`CFBundleName` over the executable stem when no
`DesktopConfig::app_name` is set. Only the unbundled bold title remains process-named, which is
AppKit's own behavior.

**Evidence**: MacBook runtime verification of the window title and application-menu name;
`crates/frust-shell-macos/src/lib.rs` (`resolve_app_name`), `src/appkit_glue.rs`
(`bundle_display_name`).

### `desktop-installer-runtime-partial` — some installer formats are refused, and some have never run for real

**Observed**: `frust build <os> --installer` shells out to a pinned `cargo-packager` over an
already-assembled bundle. An app author can hit four limits:

1. **`.rpm` is not a supported output.** `cargo-packager` 0.11 builds only `.deb`/AppImage/pacman on
   Linux, so a requested `.rpm` is a typed `InstallerError::RpmNotSupported` refusal naming
   `tauri-bundler`'s documented `.rpm` path (or `alien` over the `.deb`) as the workaround.
2. **AppImage requires a square configured icon.** An absent or non-square `[desktop] icon` surfaces
   as `cargo-packager`'s own typed refusal ("Could not find a square icon to use as AppImage icon")
   rather than a bundle with no icon, unlike a plain `frust build linux`, where a bad icon only
   downgrades to a `BundleNote`.
3. **`--installer appimage` fails on a host whose `binutils` emits a `.relr.dyn` section.** The
   `strip` step of `cargo-packager` 0.11.8's vendored `linuxdeploy` rejects that relocation section,
   so the build ends in `InstallerError::PackagerFailed`. The `.deb` path is unaffected. It is an
   upstream tool mismatch, not a Frust defect, and host-conditioned: the same config shape has built
   an `.AppImage` on another host.
4. **Runs that were never made.** Windows NSIS `.exe` and WiX `.msi` assembly is unit-tested against
   a faked process runner only. A macOS `.dmg` has been built and mounted with an `Apple Development`
   identity (MacBook, 2026-08-17), but never with a `Developer ID Application` identity, and no
   `[macos] notarize = true` run has reached Apple's `notarytool`, so the packager's re-sign, its
   secure timestamp, the pre-notarization `spctl` verdict and a real notarization are unproven.

**Applies to**: `frust build <os> --installer`, and any macOS `.dmg` distributed outside the building
machine.

**Why accepted**: the `.rpm` and square-icon rules are `cargo-packager`'s own limits, each surfaced as
a typed refusal rather than a silent failure. The AppImage failure is a host tool-version mismatch
with a proven typed-error path, not an unverified code path; it closes on a host with older or
compatible `binutils`, or on an upstream `linuxdeploy` fix, neither of which this pipeline
controls. The unmade runs need a Windows installer pass and a
Developer ID identity with Apple credentials; both lanes stay opt-in and unit-tested until then.

**Evidence**: `crates/frust-drive/src/desktop_build/installer.rs` (`InstallerFormat::for_target`,
`RpmNotSupported`, the square-icon refusal test); a MacBook run of the `.dmg` lane, 2026-08-17; a
Linux run of `--installer appimage` on a host with newer `binutils` that failed in the vendored
`strip` step with `PackagerFailed` while `--installer deb` produced a genuine Debian package.

### `desktop-single-window` — desktop shells support exactly one window

**Observed**: `frust-shell-macos`/`-windows`/`-linux` and the shared `frust-shell-desktop` core
create and manage a single `winit::window::Window`; there is no multi-window API at the facade or
any per-OS shell.

**Applies to**: every desktop shell, on every OS.

**Why accepted**: a deliberate scope choice, not a defect — revisit only if a future winit brings first-class multi-window
support worth exposing through `DesktopConfig`.

**Evidence**: `crates/frust-shell-desktop/src/app_handler.rs` (the one `create_window` call);
`DesktopConfig` has no multi-window field.

### `desktop-contributions-v1-scope` — three named scope limits on the plugin desktop-contribution seam

**Observed**: three deliberate v1 narrowings on the desktop-contribution feature, each
enforced structurally rather than accidental:

1. **No Windows variant.** `Contribution` has no Windows-lane desktop variant at all —
   `desktop_build::contributions::applies_to` filters every existing variant out on a Windows
   build, by an exhaustive (non-wildcard) match naming this explicitly.
2. **Boolean-true-only entitlements.** `Contribution::MacosEntitlement` carries only a key and a
   comment — `<key>k</key>`/`<true/>` is the only shape a plugin can contribute; a value-carrying
   entitlement is not representable.
3. **Base-contributions-only detection.** `frust_drive::plugin::desktop_contributions` scans only a
   plugin's base `Contribution`s — one gated behind an opt-in `FeatureSpec` is invisible to it even
   when a project selected that feature, since `add_plugin`'s `features` argument is never
   persisted anywhere durable for this function to read back.

**Applies to**: any future plugin wanting a Windows desktop integration point, a value-carrying
entitlement, or a desktop contribution behind an optional feature bundle.

**Why accepted**: all three are named, structural v1 boundaries in the code they live in (an
exhaustive match, a doc-commented shape, a doc-commented scan scope), not gaps found later — each
is future work gated on a real need materializing (a plugin wanting the wider shape) rather than
spec'd speculatively ahead of one.

**Evidence**: `crates/frust-drive/src/desktop_build/contributions.rs`'s `applies_to` (Windows
match arm); `crates/frust-drive/src/plugin/mod.rs`'s `Contribution::MacosEntitlement` doc comment;
`crates/frust-drive/src/plugin/apply.rs`'s `desktop_contributions` doc comment.

### `shell-one-pending-deep-link` — each shell keeps only one pending deep link before the runtime is ready

**Observed**: a link that arrives before the Rust side is ready is held in a single slot per shell (Android, iOS); a second link before then replaces the first. A link dropped before the runtime exists is logged by scheme and length only.

**Applies to**: Android and iOS shells at cold start.

**Workaround**: none needed for the usual single launch link.

**Why accepted**: a launch carries one link; queueing more would add state for a case the OSes do not produce.

**Trigger for removal**: a shell receives several links before startup completes in practice.

**Evidence**: `FrustSurfaceView.kt`'s `pendingDeepLink` (Android shell) and `FrustViewController.swift`'s `pendingDeepLink` (iOS shell).

### `desktop-pinch-linux-windows-unavailable` — trackpad pinch has no desktop `Scale` source on Linux or Windows

**Observed**: winit 0.30.13 emits `WindowEvent::PinchGesture` only on macOS (and iOS, which has no desktop shell); it never emits that variant on Linux or Windows at this pin, so a two-finger trackpad pinch there produces no `InputEvent::Scale`. The ctrl/⌘+wheel mapping (`frust-shell-desktop`'s `map_wheel_scale_delta`) is the only desktop zoom-gesture source on those platforms.

**Applies to**: `frust-shell-linux` and `frust-shell-windows`; macOS is unaffected.

**Why accepted**: the gesture is winit's to emit, not this crate's; widening it would mean reading raw trackpad/touchpad events per platform (XInput2/libinput on Linux, a raw-input precision-touchpad API on Windows) outside winit's abstraction, which this unit does not do today.

**Trigger for removal**: winit gains `PinchGesture` support on Linux and/or Windows, or this unit adds a platform-specific trackpad-gesture source feeding the same `InputEvent::Scale`.

**Evidence**: `crates/frust-shell-desktop/src/app_handler.rs`'s `WindowEvent::PinchGesture` arm comment.

**Rotation**: the same holds for trackpad rotation. `WindowEvent::RotationGesture` is mapped to a `Scale` event with `rotation_delta` on macOS only; Linux and Windows deliver none, and iPadOS trackpad rotation is not mapped by the iOS shell. Touch rotation is the opt-in two-finger recogniser and is unaffected. Removal needs the same trigger, or an iOS shell mapping for the indirect-pointer rotate gesture.

### `memory-pressure-not-reported-on-windows-linux-web` — no memory-pressure event on Windows, Linux or web

**Observed**: `on_memory_pressure` never fires on Windows, Linux or web, since those shells have no source. iOS, Android and macOS report it. The render caches are trimmed only on iOS and Android Critical, and the app is never told about a low-memory condition on the other hosts.

**Applies to**: `frust-shell-windows`, `frust-shell-linux`, `frust-shell-web`, and the shared desktop core.

**Workaround**: an app that must shed memory there trims on its own signal. `push_memory_pressure` is public, so an embedding host with its own platform hook can deliver the event itself (on the UI thread).

**Why accepted**: each needs its own platform signal (Windows `CreateMemoryResourceNotification`, Linux PSI) that no shell wires yet; the event and `push_memory_pressure` seam are ready for it.

**Evidence**: `push_memory_pressure` (`crates/frust-reactive/src/app_lifecycle.rs`) is called only from `crates/frust-shell-ios/src/ffi_glue.rs` (`memory_warning`), `crates/frust-shell-android/src/jni_glue.rs` (`native_on_trim_memory`) and `crates/frust-shell-macos/src/lib.rs` (`pump`); `frust-shell-desktop`, `frust-shell-windows`, `frust-shell-linux` and `frust-shell-web` have no caller.

### `desktop-exit-wait-unexplained` — a slow desktop exit has no cause beyond the wait that logged it

**Observed**: after the event loop returns, the desktop shell waits on two things in turn: the
clipboard shutdown handshake and the join of the render thread. Neither wait is bounded, so an
exit that hangs or drags can sit in either with no cause given. Each wait now logs at `info`:
`frust-shell-desktop: exit: event loop returned`, `exit: clipboard shutdown took <n> ms`,
`exit: joining the render thread`, `exit: render thread joined after <n> ms` and
`exit: shell returned`; a render thread still running after 2 s adds one `warn`, `exit: still
waiting for the render thread after 2000 ms`, and the wait carries on. The lines say where the time
went, not why the render thread or the clipboard manager is slow. They are never written on macOS
when the app quits through Cmd+Q, the menu's Quit item, Dock Quit or logout, which end the process
without returning from the loop (see `desktop-macos-quit-skips-executor-drop`).

**Applies to**: Linux, Windows and macOS apps that exit by closing the window, or by a quit that
returns from the event loop.

**Workaround**: read the last `exit:` line in the log; the wait that follows it is the slow one.

**Why accepted**: forcing the exit would skip the render thread's final present, so the
shell logs and keeps waiting rather than guess which waits are safe to cut.

**Trigger for removal**: a cause is found for the slow wait and fixed, or the waits are bounded.

**Evidence**: `crates/frust-shell-desktop/src/app_handler.rs` (the `exit:` lines after `run_app`),
`crates/frust-shell-desktop/src/render.rs` (`join_render_thread`, `RENDER_JOIN_WARN_AFTER`).

### `desktop-expanded-state-not-announced` — on macOS and Linux a screen reader is not told that a disclosure is expanded or collapsed

**Observed**: the expanded state on a semantics node, from `semantics(..).expanded(..)` or from a widget that owns a disclosure, is in frust's tree, but the pinned macOS and Linux accessibility adapters do not map it, so it is not announced. The Windows adapter announces it.

**Applies to**: macOS and Linux.

**Workaround**: also say it in words, for example with `semantics(..).value(..)`.

**Why accepted**: the gap is in the pinned adapters, not in the published tree.

**Trigger for removal**: the adapters or the shell map the expanded state.

**Evidence**: the rustdoc of `SemanticsView::expanded` (`crates/frust-widgets/src/semantics.rs`); `accesskit_macos` 0.27.2 and `accesskit_atspi_common` 0.21.1 read no expanded state. From source, not a device run.

### `desktop-windows-expanded-replaces-invoke` — on Windows a node with an expanded state offers expand and collapse in place of invoke

**Observed**: the pinned Windows adapter gives a node with an expanded state the expand/collapse pattern and withholds the invoke pattern. `semantics(..)` answers neither expand nor collapse, so those requests from assistive technology do nothing on a wrapper with `.expanded(..)`. Among the catalog widgets only the Material FAB menu and split button advertise Expand, and none advertises Collapse.

**Applies to**: Windows.

**Workaround**: set `.expanded(..)` only where the state matters more than invoking; elsewhere say it with `.value(..)`.

**Why accepted**: the pattern choice is the adapter's, and the wrapper publishes state only.

**Trigger for removal**: the adapter keeps invoke beside expand/collapse, or the wrapper and the widgets answer expand and collapse.

**Evidence**: the rustdoc of `SemanticsView::expanded`; `accesskit_consumer` 0.39.2 (`is_invocable`, `supports_expand_collapse`) and `accesskit_windows` 0.35.2 (`set_expanded`). From source, not run with a Windows screen reader.

### `desktop-pen-has-no-tool-or-pressure` — a pen on desktop reports no tool or pressure

**Observed**: the desktop shell builds pointer events from mouse events only and handles no winit `Touch` event. On macOS and Linux a pen reaches the tree only as the mouse the system emulates. On Windows the pinned winit reports a pen as a `Touch` event and does not pass the message on, so a pen there may reach nothing at all.

**Applies to**: macOS, Linux and Windows shells.

**Why accepted**: the desktop shells read no touch or tablet input.

**Trigger for removal**: the desktop shell maps touch and tablet input.

**Evidence**: `crates/frust-shell-desktop/src/app_handler.rs`; winit 0.30.13's Windows `WM_POINTER` handler. From source, not run with a pen.
