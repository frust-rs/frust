# Gate Records: Desktop Window Geometry and Decorations

Dated hardware results for the window-geometry persistence gate and the decorations and
window-command gates on macOS, Windows and Linux.

Owning crates: `frust-shell-desktop`, `frust-shell-macos`, `frust-shell-windows`,
`frust-shell-linux`

Read when: judging which desktop OS has passed the geometry or decorations gate, or recording a new
run.

## Desktop window geometry (macOS + Windows + Linux)

Gate, against `examples/playground` (480×320 minimum, persistence on; its README's gate table is the
record):

- **Linux — passed** (2026-10-18, linux-native rig): resize and move saved after the debounce, a
  300×200 request held at the 480×320 minimum, close wrote the final state, relaunch restored size
  and position.
- **macOS — owed:** relaunch restore and the minimum size.
- **Windows — passed** (2026-10-18, dell_mini_pc over RDP): relaunch restored a resized and moved
  window exactly, a corner drag stopped at the 480×320 minimum, a position edited to 5000,5000
  relaunched on-screen, a maximized close relaunched maximized. Open: after a maximize the saved
  normal geometry is the maximized rect, not the last un-maximized one (action item).
- **Any OS — owed (manual):** multi-monitor hot-unplug while running (saved monitor disconnected
  before close).

The same README table records the Linux re-run of the Shortcuts page's F2, `?`, single-Escape and
press-focus legs (2026-10-18) and still owes them as part of the macOS and Windows Shortcuts rows.

### Decorations and window commands

Gates, against `examples/custom-titlebar` (each gate card flips its bullet):

- **macOS — passed 2026-10-24** (macOS 27, Apple M4, 2x built-in plus an external display switched
  to 1x): under `NoTitleBar` the traffic lights sit at leading 16 / band 40 (pixel-measured) after
  edge resize, two fullscreen round-trips, zoom and a 2x→1x→2x display move, and AppKit shows its
  own buttons while fullscreen. Drag from the bar or the title works; a press-release does not move
  the window; double-click zooms to the visible frame and restores; controls in the bar never start
  a drag. AppKit edge resize, the focus readout and close (`quit_on_last_window_closed(false)`
  hides, ⌘Q quits) all pass, and so does the playground row. `None`: no frame, shadow present; drag,
  double-click and edge resize pass. An undecorated window reads `maximized` from its frame, because
  winit's style-mask probe cancels AppKit's resize.
- **Windows — passed 2026-10-24** (Windows 11, 96 dpi): no caption; DWM shadow and rounded corners;
  drag and Aero Snap (the OS move loop); double-click maximize/restore (80–250 ms press to press);
  all eight strips; maximize to the work area, minimize, fullscreen round-trip, close and the focus
  readout pass; playground Window row passes. A menu bar on an undecorated window is installed but
  not drawn (`desktop-windows-menu-bar-undecorated-unverified`).
- **Linux X11 — passed 2026-10-24** (KWin, Xorg, NVIDIA T400): Motif hints remove the frame; drag
  (`_NET_WM_MOVERESIZE`), double-click maximize/restore, all eight strips, maximize to the work
  area, minimize, fullscreen round-trip, close and the focus readout act; no shadow is drawn for the
  frameless window. A press released within a few ms can leave KWin in a sticky move (synthetic
  input only). Playground Window row passes.
- **Linux Wayland — passed 2026-10-24** (nested KWin 6.7): no frame; drag (`xdg_toplevel.move`),
  double-click, five strips (`xdg_toplevel.resize`), maximize, minimize, fullscreen, close and focus
  act; `minimized` stays `false` (`desktop-linux-wayland-minimized-unreported`). Playground Window
  row passes. GNOME not run.
