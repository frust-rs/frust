# Desktop Core and the Extension Seam

The shared winit core, the `DesktopExtensions` hooks, the `DesktopConfig`/`MenuSpec` vocabulary and
the menu activation bridge.

Owning crates: `frust-shell-desktop`

Read when: adding or changing a `DesktopExtensions` hook, `DesktopConfig`, a menu item, chord or
activation route.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-desktop` | The shared winit core: event loop, UI-thread/render-thread surface split, accessibility adapter, paced wake, pipeline-cache and window-state persistence — plus the `DesktopExtensions` seam and the `DesktopConfig`/`MenuSpec` vocabulary the per-OS crates read. Also the zero-config dev-preview entry point |
| `frust-shell-desktop::platform_view` | The OS-neutral desktop platform-view host: owns the shared differ, ingesting each paint's frames right after `RenderRoot::paint` and draining the batch to the per-OS hook right after the frame is submitted, then acknowledging it; plus the two lifecycle resets (replay on surface re-create, drop-everything on suspend) |

## The Desktop Extension Seam

`DesktopExtensions` is an eleven-hook trait, every method defaulted to a no-op, invoked where a
native integration has something to say. `NoExtensions` implements none and is what the zero-config
preview installs, so that path pays nothing for the seam.

| Hook | When | Motivating use |
|------|------|----------------|
| `on_event_loop_builder` | before the loop is built | builder-only winit extensions — the Windows accelerator message hook |
| `on_window_attributes` | before the window is created | attributes winit accepts only at creation: Linux's `with_name`, a window icon |
| `on_window_created(&Arc<Window>)` | once, after creation, before the window is shown | attaching a native menu to the live handle; retaining the window |
| `native_accelerator(&Chord) -> bool` | once per menu item chord, after `on_window_created`, as the core builds its menu table | saying the native menu consumes that chord, so the core leaves its key to the menu |
| `pump` | once per frame, at the top of the redraw pass | draining the extension's own queue so what it delivers is visible to *this* frame's rebuild |
| `take_menu_activation() -> Option<MenuActivation>` | once per frame, right after `pump` | handing the core one native activation (item id plus `MenuTrigger`) to route |
| `on_theme_brightness_changed` | whenever the resolved brightness actually moves | Windows titlebar theming |
| `on_platform_view_commands(&Arc<Window>, scale, &[ViewCommand])` | once per frame, right after the frame is submitted | placing plugin-provided native views — macOS's AppKit host |
| `on_platform_views_suspended` | the window or its surface is going away | removing every hosted native view before it is orphaned |
| `on_close_requested() -> CloseAction` | on a close request | macOS hide-instead-of-quit |
| `window_maximized(&Window) -> Option<bool>` | wherever the core reads maximized: each resize-driven publish and the persistence snapshot | a macOS undecorated window reads it from its frame, so winit's `is_maximized` does not cancel AppKit's edge resize |

Two contracts shape it. **Static dispatch, not `dyn`:** the builder hook hands out a
`DesktopEventLoopBuilder` that a platform crate extends through winit's own `EventLoopBuilderExt*`
traits (object safety would bite); there is one extension per binary anyway. **Only three hooks
receive the window:** `on_window_created` (an `&Arc` the extension retains if a later hook needs
it), `on_platform_view_commands` (fires in the frame path and must parent into that exact window),
and `window_maximized` (a borrowed `&Window`). The other eight stay unit-testable with no live loop.

`CloseAction::Exit` (the default) exits the loop, running the real shutdown path: `run_app` returns,
the frame executor drops, the render thread joins after a final present and its best-effort cache
persist. `CloseAction::KeepRunning` leaves the eventual exit to the extension.

### Configuration vocabulary

`DesktopConfig` (app name, reverse-DNS id, window icon, menu spec, last-window-close policy,
initial/min/max window size, opt-in window-state persistence, `decorations`
(`Full`/`None`/`NoTitleBar`, creation-time only), macOS `title_buttons`) and the
`MenuSpec`/`MenuItemSpec`/`MenuRole` tree are plain data defined in `frust-shell-desktop` — the
lowest crate both the core and the per-OS shells (which build a native menu from the spec) share.
They cannot live in the facade, which depends on the shell crates and never the reverse; the
facade **re-exports** them instead. `IconData` is re-exported *renamed* as `DesktopIconData`,
because the facade already carries `frust-widgets`' `IconData` (an in-UI vector icon).

An app item's shortcut is a `Chord` in the shortcut grammar (`MenuItemSpec::with_shortcut("Mod+O")`,
which panics on a spec that does not parse, or `with_chord`); `MenuSpec::app_items` lists the app
items depth-first and `accelerator_shorthand` spells a chord for muda. A per-OS shell installs
natively only the chords its menu can take without stealing typed keys — macOS a Command or Control
chord or a function key; Windows Ctrl plus a letter, digit, Space or named key (no Win key, Ctrl+Alt
or symbol key), or a function key other than bare F10 and Alt+F4. Every other chord (all of them on
Linux, the BSDs and the zero-config preview) stays on the core's key path, with no menu shortcut
shown.

The core consumes the title, geometry and `decorations` fields (`window_state` persists size,
position and maximized state; precedence, file and clamp:
[SHELLS_DEVELOPMENT.md](../SHELLS_DEVELOPMENT.md) § Desktop window geometry; `decorations` is
applied in `window_attributes` before the extension's pre-create hook); the rest, `title_buttons`
included, is carried for the per-OS shells, and `DesktopConfig::default()` reproduces the
zero-config preview window exactly. An icon is a decoded, tightly-packed RGBA8 buffer whose
dimensions are checked at construction — this tier carries no image decoder (decoding is the tooling
tier's job, see [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)).

### Menu activations

Menus are built with `muda` — an `NSMenu` tree on macOS, an `HMENU` on Windows — and activations
travel a **push bridge**, not a poll: the dirty-driven core takes an activation only in a redraw, so
draining muda's channel alone would leave one sitting until an unrelated event produced a frame
(Windows accelerators are the sharp case: winit sees no event to wake on). Each per-OS crate
installs muda's handler, filters the activation against its own spec's ids, tags its `MenuTrigger`
(macOS: AppKit's current event is a key press; Windows: `TranslateAcceleratorW` is running), queues
it (bounded, oldest dropped) and requests a redraw through a `MenuWaker`; `take_menu_activation`
hands out one per frame and re-wakes while more remain. macOS and Windows keep separate copies of
this strategy — each owns its platform's menu vocabulary — and must not diverge in behavior.

**The desktop core is the single producer of `menu_events()`.** At window creation it installs every
app item into the root (`RenderRoot::set_menu_commands`, `native` from `native_accelerator`), so
with no native menu a chord still fires its item once the focus path and the app's shortcuts decline
the key ([CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)'s Keyboard Shortcuts and Traversal). It
routes a native activation through `RenderRoot::activate_menu_item` (an accelerator is replayed down
the focus path first, a click runs the item's handlers directly), queues the fired ids (64, oldest
dropped) and pushes exactly one per frame to `frust_reactive::push_menu_event`: the menu source is a
single-slot signal, so a batch would coalesce. App code reads the facade's `menu_events()` (compiled
on **every** target): a `MenuEvent` is the item id plus a monotonic sequence, so the same item twice
reads as two. The spec is read once, at window creation; an item's label and enabled state change
only through *Menu item updates* below. An item stays selectable while a modal pod is open
(reported, with the main tree's handlers masked).

**Edit items.** `MenuItemSpec::Edit` (`MenuEditCommand`: Cut, Copy, Paste, Select All; no
Undo/Redo) is a frust-owned item, never `muda`'s predefined one: a predefined item sends an AppKit
selector to the first responder, which is not a field frust draws. Each carries a reserved
`frust.edit.*` id and its fixed `Mod` chord, and joins the root's menu table after every app item
(`menu_commands`), so an app item sharing an edit chord is first in the table and the core's
duplicate-chord rule fires it on the key path. Firing one acts on the focused widget (Cut, Copy and
Select All as an `EditCommand` pass) and records no activation or `menu_events()` entry; Paste
raises the clipboard request for any focused widget, one that takes pasted text without a
text-input session included. An app item whose id is in the reserved space is dropped.

**Menu item updates.** The app queues a change with `set_menu_item_enabled` or
`set_menu_item_label`; the desktop core is the only drainer of that queue
(`RenderRoot::apply_queued_menu_item_updates`), applying it to the root's table before each input
event's pass, at the frame top, after the frame's rebuild and after the event pass, so a chord
reads the item as the app last set it. Only a change that moves a row (a restated value moves
none and owes no frame) is forwarded, in a bounded queue, to the per-OS shell, which applies it to
the native item once per frame: macOS in the extension `pump`, Windows in `take_menu_activation`,
before it takes the next activation. Linux and mobile leave the forwarded queue undrained. An id the
table does not hold is ignored with a debug line. A shell unit test holds `MenuQueueTestGuard`
across its push and event so another test's drain cannot take the change; facade tests call the
root method directly.

## Key Types

| Type | Purpose |
|------|---------|
| `DesktopExtensions` / `NoExtensions` / `CloseAction` / `DesktopEventLoopBuilder` / `MenuActivation` | The per-OS desktop seam: its eleven hooks — including `on_platform_view_commands` (the per-frame native-view batch), `on_platform_views_suspended` (remove every hosted view) and the `native_accelerator`/`take_menu_activation` menu hand-off — the whole-set no-op, the close verdict, the builder type a platform crate extends, and one native activation (item id plus `MenuTrigger`, re-exported from `frust-core`) |
| `set_menu_item_enabled` / `set_menu_item_label` / `MenuEditCommand` | Facade functions queueing a runtime enabled or label change by item id (drained only by the desktop core, see Menu item updates), and the four frust-owned edit commands behind `MenuItemSpec::Edit` |
| `DesktopConfig` / `MenuSpec` / `MenuItemSpec` / `MenuRole` / `IconData` | Platform-independent desktop identity and native-menu vocabulary (an item's shortcut a `Chord`; `MenuSpec::app_items`, `accelerator_shorthand`), re-exported by the facade (`IconData` as `DesktopIconData`) |
