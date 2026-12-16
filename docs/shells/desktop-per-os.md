# Per-OS Desktop Shells and Their Verification State

What the macOS, Windows and Linux shell crates implement behind the extension seam, and how far each
has been proven.

Owning crates: `frust-shell-macos`, `frust-shell-windows`, `frust-shell-linux`

Read when: changing a per-OS menu, icon, identity, decorations or window-command behaviour, or
judging what is hardware-verified.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-macos` | AppKit integration: the native menu bar (a standard application menu plus the app's own spec, qualifying chords as key equivalents), hide-on-close and Dock-reopen lifecycle, the reopen observer in its `appkit_glue` unsafe zone, and the platform-view host below |
| `frust-shell-macos::platform_view` | The AppKit (Mode A) native-view host: resolves a slot's `view_type` to a plugin factory, parents the returned `NSView` above winit's content view, and places/shows/disposes it from every later command. Its slot bookkeeping, geometry mapping and retain accounting sit behind a `NativeViewOps` seam and compile on every host; only the AppKit implementation is `cfg(target_os = "macos")` |
| `frust-shell-windows` | Win32 integration: taskbar identity, window/taskbar icons, an `HMENU` menu bar with chord accelerators, and titlebar brightness — every `unsafe` and every `windows-sys` call confined to `win32_glue` |
| `frust-shell-linux` | Wayland `app_id`/X11 `WM_CLASS` plus the X11 window icon, through winit's own cross-platform API. Deliberately thin: no GTK/X11 binding, no native menu bar (menu chords fire through the core's key path), no `unsafe`, one hook implemented |

### Per-OS desktop integration

| Concern | macOS | Windows | Linux |
|---------|-------|---------|-------|
| App identity | resolved app name titles the application menu (configured name → bundle display name → executable stem → default) | `app_id` becomes the process AppUserModelID, claimed before the first window exists so the taskbar honors it | `app_id` becomes the Wayland `app_id` and X11 `WM_CLASS`, via winit's `with_name` |
| Icon | not attached (macOS wants an application icon, which the bundle carries) | both `ICON_SMALL` (titlebar/alt-tab) and `ICON_BIG` (taskbar) | X11 window icon; Wayland has no window-icon protocol and sources it from the `.desktop` entry instead |
| Menu | always builds the standard application menu (About/Hide/Hide Others/Show All/Quit) and appends the app's spec after it, so even a menu-less app gets a conventional bar with a working ⌘Q; qualifying chords become key equivalents; runtime enabled/label changes reach the native items in the extension `pump` | builds only the app's own spec, qualifying chords becoming `TranslateAcceleratorW` accelerators; a role this platform cannot perform is dropped rather than faked, and the quit role is realized by the shell itself (an owned item mapped to `WM_CLOSE` — muda's predefined quit is inert under winit); runtime enabled/label changes apply before the next activation is taken | no native menu bar; every app item's chord fires through the core's key path; forwarded runtime item changes stay undrained |
| Theme | winit handles it | titlebar brightness follows the app's resolved theme through winit's `Window::set_theme`, re-issued on every change the core signals; a resolution arriving before the window exists is held pending | winit handles it |
| Close / quit | `quit_on_last_window_closed = false` hides the window and keeps the loop running; a Dock re-activation brings it back | default exit-on-close | default exit-on-close |
| Activation policy | winit's, deliberately: it sets `NSApplicationActivationPolicy` while launching, so a competing call here could only disagree with it | n/a | n/a |
| Decorations | `None`: borderless + resizable; `NoTitleBar`: transparent title bar + full-size content view, traffic lights kept and placed from `TitleButtons` via `NSWindow` (skipped in fullscreen) | frame removed by winit's `WM_NCCALCSIZE`; the shell adds the undecorated DWM shadow | X11 Motif hints / Wayland client-side mode; nothing shell-side |
| Window commands | the `frust-core` queue is drained after each dispatch and per frame: `BeginMove`/`BeginResize` become `drag_window`/`drag_resize_window` (winit refuses `BeginResize` on macOS, where AppKit keeps its own edge resizing; the core logs it once), `RequestClose` takes `on_close_requested`; `WindowState` is republished on seed/`Resized`/`Focused`/`Occluded`/after commands | same | same |

Two macOS shapes are load-bearing. **Reopen** is observed through
`NSApplicationDidBecomeActiveNotification` on a notification observer registered beside winit's
delegate, because winit owns `NSApplication`'s delegate and `applicationShouldHandleReopen:` is
therefore unreachable. **Quit** is a frust-owned item answered synchronously on the main thread (so
it works while the window is hidden and no frames are produced) that ends in AppKit's `terminate:`,
which skips the whole handler `Drop` chain. Both carry accepted limitations
(`desktop-macos-reopen-gap-already-active`, `desktop-macos-quit-skips-executor-drop`, and
`desktop-macos-app-menu-title-process-name` for the unbundled menu title) in
[LIMITATIONS.md](../LIMITATIONS.md).

Every per-OS crate compiles **inert off its own target**: native bindings sit in a `cfg(target_os)`
dependency table and each native entry point pairs its real body with a do-nothing stand-in, so the
workspace builds on any host while only the platform-free halves (menu planning, the titlebar latch,
the lifecycle state machine) stay host-testable. Failure is always degradation: a refused menu
install or unattachable icon logs and the app runs without it; a chord the menu cannot take stays on
the key path.

## Key Types

| Type | Purpose |
|------|---------|
| `MacosExtensions` / `WindowsExtensions` / `LinuxExtensions` | The three per-OS implementations, each built from a borrowed `DesktopConfig` and installed by the facade under its own target `cfg` |

## Verification State

The desktop tier is unevenly proven, and the gap is tracked rather than assumed closed:

| OS | Proven |
|---|---|
| **macOS** | Runtime-verified on hardware: real windows, the app-named menu bar, ⌘Q by both menu and accelerator, Hide/Show All, and close-then-Dock-click reopen. Menu chords, with synthetic input (macOS 27.2.1, Apple M4): a key equivalent runs its handler once per press and repeats while held; ⌘C in a focused field with a selection copies and fires no item, while a click on the item runs it; an item chosen with the arrows and Return runs directly; a key-path `?` item loses to the app's own `?` binding and fires by click. Keyboard access to the menu bar (Ctrl+F2) is unverified |
| **Windows** | Runtime-verified on hardware: titlebar/taskbar icon, AppUserModelID identity, titlebar theming, menu-bar activation delivery, accelerators, and quit. An accelerator enters the `HACCEL` only if its submenu is attached before the item is appended (documented at its `menu.rs` site). The chord-accelerator policy, trigger tagging and core routing are host-tested only: no Windows gate has run them |
| **Linux** | X11 runtime-verified on hardware (2026-09-13: `WM_CLASS`, the `.desktop` pairing, the window icon); Wayland proven by cross-target compilation only, plus every native call site read against its vendored source. Menu chords on the key path are host-tested only. Owed: a non-headless Wayland `app_id`/icon pass ([manual-tests-desktop.md](manual-tests-desktop.md)) |
| **Decorations / window commands** | Linux (X11, Wayland), Windows and macOS gates all passed ([gate-records-desktop.md](gate-records-desktop.md) § Decorations and window commands); open: `desktop-windows-menu-bar-undecorated-unverified` |

Multi-window is out of scope: every desktop shell manages exactly one window
(`desktop-single-window`).
