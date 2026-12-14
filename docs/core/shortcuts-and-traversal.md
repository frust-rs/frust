# Keyboard Shortcuts, Menu Commands and Traversal

Shortcut declaration, the declined-key chain, the app menu table, Tab traversal, host stops, the
focus ring, held modifiers and key release.

Owning crates: `frust-core`

Read when: changing `ShortcutDecl`, `Chord`, the declined-key chain, `MenuCommand`, traversal,
`FocusRingPolicy`, `set_modifiers` or `KeyUp`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-core::shortcuts` | `Chord` (spec parsing and display), `ShortcutDecl`/`ShortcutId`/`ShortcutScope`/`ShortcutHint` (the last two carry `group: Option<String>`), the app menu vocabulary (`MenuCommand`/`MenuTrigger`), the per-paint table of shortcut and menu-handler declarations the root matches declined keys and menu activations against, and the ambient `shortcut_hints()` reader — see Keyboard Shortcuts and Traversal |

## Keyboard Shortcuts and Traversal

**Declaration.** A widget declares a `ShortcutDecl` (id, `Chord`, label, `ShortcutScope`) from its
own `paint` through `PaintCtx::register_shortcut`, the same per-paint shape as an overlay entry: the
table is rebuilt every paint, so a declarer that stops (or unmounts) stops matching after the next
one, and a declaration counts as a paint publication so a retained page around it re-records. One
made while the root paints a floated pod is stamped with that pod's `OverlayKey`. `Chord::parse`
reads `"Mod+K"`-style specs with `Mod` fixed at compile time (Command on macOS/iOS, Ctrl elsewhere,
`wasm32` included) and accepts `F1`–`F24` (`NamedKey::F1..F24`) and `PageUp`/`PageDown` (also
`pgup`/`pgdn`; shown ⇞/⇟ on Apple, PgUp/PgDn elsewhere); `Chord::display` renders ⌘K or Ctrl+K by
the same rule. A symbol key — a character neither alphanumeric nor whitespace, such as `?` or `+` —
is Shift-insensitive, since shells report Shift for the keys that need it: `Chord::new` clears Shift
and `matches` ignores it, so `"Shift+?"` is `"?"`; letters, digits, Space and named keys compare
exactly. `RenderRoot::shortcut_hints(filter)`, `BuildCtx`/`PaintCtx::shortcut_hints()` and the
ambient `shortcut_hints()` (flat in the facade, for `Component::build` and handlers) return
the *previous* paint's declarations in paint order, masked and unreachable ones included, then each
enabled menu command's chord as `AppGlobal`, for a palette or help surface. A declaration's
optional `group` (`ShortcutDecl::group`, set by the widget crate's `ShortcutsView::group`, which
applies to the bindings added after it) rides on its `ShortcutHint` for the list to section by;
menu-derived hints have none, and a group change alone counts as a changed set. The snapshot is per
root: `RenderRoot` seeds its contexts with it and holds it as the ambient one during its rebuild,
event pass or menu activation (empty outside any). Reading the ambient one subscribes a tracked
build, which re-runs once a paint publishes a set that differs by value.

**The declined-key chain.** A `Key` no widget on the focus path handled (a `text_input` whose
`on_key` answers `SkipRemainingHandlers` declines it too) is offered on, each offer a full dispatch
of its own, until one is answered:

1. to the focus session's forward target — an owner calls `EventCtx::forward_declined_keys_to` so
   keys its focused editable declines (not those it leaves to the platform, below) reach its
   floated pod as `OverlayEventKind::Key` (bound to the session live after that pass, Interactive
   pods only), answered by
   `EventCtx::consume_overlay_key`; 2. an Escape, to the topmost **modal** pod the same way — one
   that is Interactive and either `OverlayKeys::Modal` or `OutsideTap::Notify { consume: true }`; a
   focused `TextInput` blurs on a bare Escape and declines it, so this step runs on the first
   press; 3. to the shortcut table in tier order — declarations stamped with the topmost Interactive
   pod, then main-tree `Local`, then `AppGlobal`, newest first within a tier, so a nested binding
   beats an enclosing one for the same chord; while a modal pod is open only its own tier is tried.
   Each candidate gets an `InputEvent::Shortcut(id)` broadcast (an `OverlayEventKind::Shortcut`
   through the owner's slot for a stamped one); its declarer answers that id alone `Handled`, which
   the `ChildPod` dispatch probe reports to the root past containers that return `Ignored`, and an
   unanswered delivery falls through to the next candidate; 4. to the app menu table (below): the
   first enabled item in table order whose chord it presses fires; 5. a bare Tab or Shift+Tab, to
   focus traversal — unless it is switched off (`RenderRoot::set_tab_traversal(false)` or the
   app-level setter below), which leaves it unhandled for the host.

**Keys left to the platform.** A widget handling a `Key` or `KeyUp` can call
`EventCtx::leave_key_to_platform()` and return `Ignored`, on any host. The pod reports the key taken
to its ancestors, so none acts on it; the root skips the whole declined-key chain, the key-forward
target included, and reports the press unhandled. `RenderRoot::key_left_to_platform()` reads that
back for the last key dispatch, and the release of a held key left this way is left too. The stock
`text_input` does it only where `EventCtx::platform_text_input()` is `Android` or `Ios`, for the
keys the platform text system types, deletes, edits or moves the caret with, and for every key
during a composition. So `forward_declined_keys_to` never sees such a key: only keys the focused
editable declines for its own reasons are forwarded.

**Menu commands.** A shell installs the app menu with `RenderRoot::set_menu_commands`: one
`MenuCommand` per item (id, label, optional chord, enabled, and `native` when the host menu consumes
the chord's key and reports an activation instead), with a chord shared by enabled items logged
there. `event` drops a `Key` pressing an enabled native item's chord, so it is never held or
offered. `activate_menu_item(id, MenuTrigger)` ignores an unknown or disabled id; an `Accelerator`
of a native item replays the chord's press and release through `event`, so the focus path and the
shortcut tiers see the key first (a focused field keeps its Copy) and the item fires only at step 4;
a `Pointer` activation, or one of a non-native item, fires it directly. Firing records the id
(`take_menu_activations`, drained by the desktop shell into `menu_events()`) and offers
`InputEvent::Shortcut(id)` to the handlers widgets declared with
`PaintCtx::register_menu_handler(id, item)` — the topmost pod's, then (unless a modal pod is open)
the main tree's, newest first — and answers the key or activation whether or not one handles it.

**Traversal.** The walk is pre-order over `Widget::visit_focus_children` (default: `visit_children`)
and stops on pods whose widget answers `Widget::is_focusable` (default `false`) or that bound a host
stop (below), the root included; `Box<dyn Widget>`, `Either`/`EitherOfN` and `shortcuts` forward
both, and a container showing only some children narrows the visit (WIDGETS_CODE_STANDARDS.md's
Keyboard Focus and Shortcuts). An open modal pod confines the walk; a Transparent pod is never a
stop, and a non-modal floated pod's stops follow its owner's (`OverlaySlot::visit_focus_pod`).
Movement wraps; with nothing focused Tab lands on the first stop and Shift+Tab on the last. Each
step delivers a grant (an `InputEvent::Shortcut` with an id private to the root, addressed to the
target pod) that the pod records like `EventCtx::request_focus`; only a landing grant releases the
old session, a stop it cannot reach is skipped, and when none lands Tab is reported unhandled with
the session untouched. A paint registering an Interactive `OverlayKeys::Modal` pod ends a main-tree
session at once, so a field behind it takes no more keys. Focus returns when a focus-return scope
closes (an Interactive `Modal` entry implicitly, or a widget's
`PaintCtx::register_focus_scope(FocusScopeKey)` every paint it is open): at the end of `event` and
in `rebuild` the root grants, once, the deepest stop of the last committed claim or Tab grant if it
is still in the walk (a user blur forgets it). A session started elsewhere is never taken over; one
still held inside the closing scope is replaced.

**Host stops.** A modal or popover host that is no Tab stop binds a handle with
`PaintCtx::bind_focus_host`: a request can grant its pod and the focus path runs through it, so keys
reach the host with no press, but Tab never lands on it. `AppearFocus` packages it: called every
paint before the content (inside the pod's content for a floated surface), it requests once per
closed-to-open edge and only while the host's path holds no session. The root applies the same
condition when it judges the request, so a field inside that is pressed or autofocuses before the
grant keeps the session, and an explicit `request()` on a host-bound handle is likewise a no-op
while a field inside holds. It must keep running with `open: false` while closed, or a reopen sees
no edge.

**Focus ring.** `PaintCtx::is_focused_for_ring()` is `has_focus` gated by the root's
`FocusRingPolicy` (`Never`, `KeyboardOnly` by default, `Always`;
`RenderRoot::set_focus_ring_policy`). Under `KeyboardOnly` it holds while the live focus came from a
landing traversal grant; a pointer `Down`, any claim honoured outside a grant and any session
release clear that flag — the analog of CSS `:focus-visible`. A ring change bumps the paint epoch,
so retained pages re-record. The facade re-exports this vocabulary flat and under
`frust::authoring`. App code sets the policy and Tab traversal for every root on the UI thread with
`set_app_focus_ring_policy`/`set_app_tab_traversal` (facade
`frust::set_focus_ring_policy`/`set_tab_traversal`; off the UI thread a no-op): each root applies
the latest at the top of its next event, menu activation, rebuild or paint, a repaint is requested,
and a root keeps its own setting until one is called.

## Held Modifiers and Key Release

**Held modifiers.** A shell pushes the chord it sees held with `RenderRoot::set_modifiers`
(`clear_modifiers` on focus loss); the store dirties nothing, requests no frame and dispatches no
event, so a modifier change alone reaches no widget. Modifier keys are never `Key` events, only the
chord. `EventCtx::modifiers()` is pass-scoped: a `Key`/`KeyUp` pass (and an overlay-forwarded key)
reads the key's own chord, any other `RenderRoot::event` pass the pushed set, a nested root dispatch
the open pass's value, and anything outside `event` (build, paint) `Modifiers::NONE`. `Modifiers`
has `NONE`/`SHIFT`/`CTRL`/`ALT`/`META` constants.

**Key release.** The root holds each key delivered as a non-repeat `Key` (characters compared
case-insensitively; 64 at most, a press past that releasing the oldest). A shell reports the release
as `InputEvent::KeyUp`, focus-routed to whatever holds focus at delivery and never offered on the
declined-key chain (a pod fed by `forward_declined_keys_to` sees only the press); a `KeyUp` for a
key not held is dropped, so a press is released at most once. Then, handled or not, the shortcut
that answered the press gets `ShortcutReleased(id)` (through the owner's slot for a pod-stamped one)
by the id recorded at the press, not a table re-match, so letting a modifier go first strands
nothing; containers forward it to every child. `KeyUp` means "no longer down", not "press
completed": the root synthesizes one, with no modifiers, for a fresh press of a key still held (a
lost release self-heals) and for every held key, oldest first, on `RenderRoot::cancel_held_keys`
(window focus loss). An auto-repeat never opens an entry: a repeat of a held key is offered to
shortcuts as usual, one of a key not held reaches the focus path and forward target but no shortcut
or menu item. A source with no release path sends the press and its release at once
(SHELLS_ARCHITECTURE.md's Cross-cutting host signals).

## Key Types

| Type | Purpose |
|------|---------|
| `Modifiers` / `Chord` / `ShortcutDecl` / `ShortcutId` / `ShortcutScope` / `ShortcutHint` / `FocusRingPolicy` | The held chord (flat in the facade too), the shortcut vocabulary (a key plus its exact modifiers, one declaration, its identity, its tier, and the read-only listing a palette shows) and when the focused widget draws a ring — see Keyboard Shortcuts and Traversal |
| `MenuCommand` / `MenuTrigger` | One app menu item as the root's menu table holds it (id, label, chord, enabled, native) and how an activation arrived (`Pointer`, `Accelerator`) — see Keyboard Shortcuts and Traversal's Menu commands |
