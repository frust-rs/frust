# Desktop Manual Tests: Shell Gate, Window Geometry, Decorations, Modal Dismiss

The person-driven checks for per-OS native integration, window geometry and persistence, decorations
and window commands, and modal dismiss with focus return.

Owning crates: `frust-shell-desktop`, `frust-shell-macos`, `frust-shell-windows`,
`frust-shell-linux`

Read when: changing per-OS menus or icons, window geometry or persistence, decorations, window
commands, or modal dismiss and focus return on desktop.

## Per-OS desktop shell gate (macOS + Windows + Linux)

A hardware gate for the native integration the shared winit core cannot cover, run against an app
configured with an app name, reverse-DNS id, window icon and menu spec. macOS, Windows, and
Linux/X11 are closed (Windows 2026-08-19, `examples/shadcn-demo` on MSVC; Linux 2026-09-13 on X11);
the Wayland `app_id` pairing remains owed.
Per host:

- **macOS:** menu bar shows the app-named application menu; ⌘Q and the menu Quit both exit;
  Hide/Show All work; closing with `quit_on_last_window_closed = false` hides the window and a Dock
  click from the *inactive* state brings it back; the zero-config preview is unchanged.
- **Windows:** titlebar and taskbar icons; taskbar grouping under the configured AppUserModelID;
  titlebar brightness follows an app-forced theme flip; the native menu bar and each declared
  accelerator activate their item.
- **Linux:** `WM_CLASS` matches the app id and the `.desktop` pairing via `StartupWMClass`, plus the
  X11 window icon — done on X11 (KDE on Xorg, NVIDIA T400, 2026-09-13: `WM_CLASS` matched the app
  id, the `.desktop` entry paired via `StartupWMClass`, and `_NET_WM_ICON` rendered in the titlebar
  and taskbar); the Wayland `app_id` pairing is still owed, so whether the compositor groups the
  window under the app's entry and icon is unconfirmed (the call site was read against vendored
  winit 0.30.13).

## Desktop window geometry (macOS + Windows + Linux)

`DesktopConfig`'s geometry fields — `initial_size`, `min_size`, `max_size` (logical pixels) and the
opt-in `persist_window_state` — shape the shared core's window
([desktop-extension-seam.md](desktop-extension-seam.md) § Configuration vocabulary);
`min_size`/`max_size` are the window's resize limits. Creation geometry resolves lowest to highest
precedence:

1. the shell default, 800×600;
2. `initial_size` (an invalid size is ignored);
3. the saved state (size, position, maximized), only when persistence is on;
4. `FRUST_WINDOW_SIZE` (size only) and `FRUST_WINDOW_MAXIMIZED` (maximized only; `0` un-maximizes a
   saved maximized state) — [DEVELOPMENT.md](../DEVELOPMENT.md) § Instrumentation;
5. the extension's pre-create hook, which may override any attribute.

The state file is `<data_dir>/frust/window_state_<app_stem>.txt`: versioned `key=value` lines
(`version=1`, `width`, `height`, `maximized`, optional `x`/`y`/`monitor`). Another version or a
malformed line is ignored; a failed read logs at debug, the first failed write per process at warn
and later ones at debug, and none fails startup. A run with a valid `FRUST_WINDOW_SIZE` or any
`FRUST_WINDOW_MAXIMIZED` set reads and applies the saved state but never writes it; window creation
logs `frust-shell-desktop window persist=on`, `off (knob)` or (not opted in) `off` once. Saves are
debounced 500 ms after the last resize or move, with a final save on close request and on exit. The
normal (un-maximized) geometry is seeded from the creation geometry and tracked on every
un-maximized change, so a window maximized before its first save still records it; a minimized or
fullscreen window records nothing, and fullscreen is never restored. A restored state is fitted to
the connected monitors first: the position is dropped (the OS places the window) when the saved
monitor is gone or the rectangle overlaps no monitor, the size is fitted to that monitor (the
primary once the position is dropped), then `max_size` and `min_size` apply in that order, so the
minimum wins. Wayland reports no position, so only size and maximized state restore there.

### Decorations and window commands

API (all desktop-only; `examples/custom-titlebar` is the worked app):
`DesktopConfig::with_decorations` (`Decorations::{Full, None, NoTitleBar}`) and
`with_title_buttons(TitleButtons::new(leading, band_height))` (macOS `NoTitleBar` only);
`frust::push_window_command` with `WindowCommand` (`BeginMove`, `BeginResize(ResizeEdge)`,
`SetMaximized`, `ToggleMaximized`, `Minimize`, `SetFullscreen`, `RequestClose`); the `WindowState`
context (`maximized`, `fullscreen`, `focused`, `minimized`); and the `window_drag_region` widget,
which turns a primary press its child ignored into `BeginMove` (a second one into `ToggleMaximized`)
or, with `.resize(edge)`, `BeginResize`.

- **Creation-time only:** `decorations` and `title_buttons` are read when the window is built; there
  is no runtime setter (`desktop-decorations-creation-time-only`).
- **The app owns the controls:** under `None`/`NoTitleBar` it must draw at least a drag region and a
  close control, or the window can be neither moved nor closed. A refused drag logs once per kind.
- **Drain points:** after every input dispatch (macOS starts a move drag only from the event being
  handled, so a move pushed outside one is ignored) and once per frame, top of redraw, for pushes
  from timers and tasks. `RequestClose` takes the OS close-button path (`on_close_requested`).
- **Push contract:** one desktop window, no window id; push from UI-thread contexts. A push does not
  wake the loop: it runs at the end of the current dispatch or the next frame. Off desktop nothing
  drains the queue.
- **Per OS:** macOS `BeginResize` is a no-op (winit's `drag_resize_window` is unsupported there and
  AppKit keeps its own edge resizing; hide resize strips there and while maximized or fullscreen)
  and the traffic-light placement is best effort (`desktop-title-buttons-macos-best-effort`);
  Windows adds the DWM shadow to an undecorated window and warns once about a menu bar on one
  (`desktop-windows-menu-bar-undecorated-unverified`); Linux uses X11 Motif hints or Wayland
  client-side mode.
- **`WindowState.minimized` is unreliable** on Wayland (always `false`: the compositor reports no
  minimization) and on macOS relies on the `Occluded` event.

## Modal dismiss and focus return manual test (desktop)

A desktop gate for the beUI and shadcn modal hosts' dismiss veto (`on_dismiss_request`),
`escape_leaves_field_first` and `return_focus`, on the "Draft dialog" section of the Overlays page
of `examples/beui-demo` (a Stack-mounted `center_morph_modal`) and `examples/shadcn-demo` (a
`show_dialog` page). Use a window tall enough that the page does not scroll.

1. Type a draft, press Escape: the field blurs and the dialog stays. Click the backdrop: it stays.
2. With the draft still there and no click inside the panel, press a main-window shortcut or Tab.
3. Clear the draft, press Escape: the dialog closes and focus is back on the invoker.
4. Open with the pointer, close with Discard: focus is on the invoker, with no ring.
5. Veto off, "Escape leaves the field first" on: the first Escape only blurs the field, the second
   closes.
6. "Return focus on close" off: nothing holds focus after the close.

## Drawn alert and plain sheet manual test (desktop and web)

A gate for the alert and plain sheet Frust draws
([drawn-presentations.md](../native-widgets/drawn-presentations.md)). On desktop use the Alerts and
Sheet pages of `examples/native-widgets-demo`; in a browser, an app that places
`native_sheet_host` and requests both. Only the two macOS items have been run; the Linux, Windows
and browser items have not.

- [ ] UNCHECKED. Linux: the alert and the plain sheet each open in light and dark themes, and a
  button, Escape and a barrier press resolve them as the topic file states.
- [ ] UNCHECKED. Linux: Enter, Space, Tab and Shift-Tab stay in the dialog; focus returns to its
  previous holder on close.
- [ ] UNCHECKED. Linux: an alert opened from a sheet's event row draws above the sheet, which takes
  no input until the alert resolves.
- [x] macOS: the plain sheet opens and resolves as above, and the alert stays the native
  `NSAlert`, above the drawn sheet. Observed 2027-01-01, macOS 27.3, `ace0f3226`,
  `examples/native-widgets-demo`, dark theme, synthetic mouse clicks and Escape: the sheet opens,
  Escape resolves `Dismissed(User)`, focus returns to the trigger, and the `NSAlert` shows above the
  sheet. Not run: a same-turn `show_native_sheet`, a sheet over native controls,
  `drawn_presentations(false)`, light theme.
- [x] macOS: end a drawn sheet (through its handle) while the native alert is over it;
  the alert closes and resolves `Cancelled` before the sheet's outcome. Observed 2027-01-01, macOS
  27.3, `ace0f3226`, same run as above: the alert resolved `Cancelled`, then the sheet
  `Dismissed(Programmatic)`.
- [ ] UNCHECKED. Windows: the alert and the plain sheet open and resolve as above.
- [ ] UNCHECKED. A browser: the alert and the plain sheet open and resolve as above.
