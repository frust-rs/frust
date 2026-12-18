# Frust - SHELLS Architecture

## Overview

SHELLS is the seam between the platform-agnostic core+scene+render+text+theme+reactive stack and
each concrete host: `frust-shell-common` (platform-free plumbing), the shared winit desktop core
with three per-OS crates, the Android and iOS FFI shells, and the web shell.

The unit is an index (this file) plus topic files in `docs/shells/`. Each topic file opens with its
purpose, owning crates and a "Read when" line; read only the one your task touches.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how SHELLS relates to the other units.

- [layers-and-gating.md](shells/layers-and-gating.md) — the four host tiers, what each shell depends
  on, target gating, unsafe zones. Read when adding a dependency or touching facade selection.

## Module Structure

Each module is a row in the Module Structure section of the topic file for its subject:

- [shell-common.md](shells/shell-common.md) — app driver, frame gate, render split, resampler,
  signal-poll, devtools and GPU seams. Read when changing shared plumbing.
- [hardware-keyboard.md](shells/hardware-keyboard.md) — `pressed_keys`, `hardware_key`,
  `shortcut_publish`. Read when changing mobile hardware-key delivery or the published shortcut set.
- [input-and-pointer.md](shells/input-and-pointer.md) — `mouse_pointer`. Read when changing mobile
  mouse and trackpad routing.
- [native-view-hosting.md](shells/native-view-hosting.md) — the platform-view differ, the overlay
  core and the hosted-surface commands. Read when changing native-view hosting.
- [frame-pipeline.md](shells/frame-pipeline.md) — render-thread scheduling. Read when changing
  mobile thread priority.
- [desktop-extension-seam.md](shells/desktop-extension-seam.md) — `frust-shell-desktop` and its
  platform-view host. Read when changing the desktop core.
- [desktop-per-os.md](shells/desktop-per-os.md) — `frust-shell-macos`, `-windows`, `-linux`. Read
  when changing a per-OS crate.
- [android-shell.md](shells/android-shell.md) — `frust-shell-android`, pipeline cache, ADPF, frame
  sync. Read when changing the Android shell.
- [ios-shell.md](shells/ios-shell.md) — `frust-shell-ios`. Read when changing the iOS shell.
- [web-shell.md](shells/web-shell.md) — `frust-shell-web` modules. Read when changing the web shell.

## Layer Dependencies

- [layers-and-gating.md](shells/layers-and-gating.md) — layer rules, the hot-patch feature chain,
  target gating (a table of target to shell composition) and the sanctioned-unsafe zones. Read when
  adding a dependency or a target.

## The Desktop Extension Seam

- [desktop-extension-seam.md](shells/desktop-extension-seam.md) — the eleven `DesktopExtensions`
  hooks, `DesktopConfig`/`MenuSpec`, and the menu activation bridge. Read when adding a hook or a
  menu item.
- [desktop-per-os.md](shells/desktop-per-os.md) — the per-OS integration table. Read when changing
  what one OS does behind the seam.

## Data Flow

Flows sit in the Data Flow section of the topic file that owns the subject:

- [frame-pipeline.md](shells/frame-pipeline.md) — desktop and mobile frame paths, paced intervals,
  paint-only frames, texture and repaint wakes.
- [ios-shell.md](shells/ios-shell.md) — iOS render-thread split. [web-shell.md](shells/web-shell.md)
  — web frame path, IME bridge.
- [native-view-hosting.md](shells/native-view-hosting.md) — native-view hosting, Mode A/B, overlay
  hosts.
- [input-and-pointer.md](shells/input-and-pointer.md) — event pass, touch contacts, scale gestures,
  modifiers, key release, file drop, cursor.
- [hardware-keyboard.md](shells/hardware-keyboard.md) — Android and iOS hardware keys, offered to the tree first.
- [lifecycle-and-signals.md](shells/lifecycle-and-signals.md) — app lifecycle, window metrics,
  edge-to-edge, surface mode, devtools hop, kill switches.
- [appearance-and-text-input.md](shells/appearance-and-text-input.md) — theme, accessibility,
  reduced motion, text scale, IME hint flags, clipboard.

## Key Types

Each key type is a row in the Key Types section of the topic file that owns its subject:

- [shell-common.md](shells/shell-common.md) — `AppTree`, `FrameGate`, `RenderCommand`,
  `SurfaceMode`, `WindowMetricsPublisher`, the facade macros.
- [native-view-hosting.md](shells/native-view-hosting.md) — `PlatformViewState` / `ViewCommand`.
- [desktop-extension-seam.md](shells/desktop-extension-seam.md) — `DesktopExtensions` and its
  companions, `DesktopConfig` and `MenuSpec`.
- [desktop-per-os.md](shells/desktop-per-os.md) — `MacosExtensions` / `WindowsExtensions` /
  `LinuxExtensions`.

## Verification State

What each platform has been proven on, by hardware or by compilation only:

- [desktop-per-os.md](shells/desktop-per-os.md) — macOS, Windows, Linux, decorations and window
  commands, and the single-window scope.
- [hardware-keyboard.md](shells/hardware-keyboard.md) — the mobile hardware keyboard.

## See Also

- [SHELLS_DEVELOPMENT.md](SHELLS_DEVELOPMENT.md) — device gates and this unit's version pins
- [CODE_STANDARDS.md](CODE_STANDARDS.md) — sanctioned-unsafe register, no-unwind-across-FFI rule
- [LIMITATIONS.md](LIMITATIONS.md) — the accepted-limitation entries referenced above
