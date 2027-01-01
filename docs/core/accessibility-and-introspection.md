# Accessibility Actions and Tree Introspection

How a platform accessibility action reaches a widget and how the read-only tree snapshot is
produced.

Owning crates: `frust-core`

Read when: changing `perform_accessibility_action`, `SemanticsAction`, `WidgetTree::inspect` or
`InspectNode`.

## Data Flow

- **Accessibility actions.** `RenderRoot::perform_accessibility_action_with_data`
  (`perform_accessibility_action` without data) offers `Click` first as a routed `SemanticsAction`
  under the same modal rule; the pointer tap at the node's centre is the fallback when no widget
  answers it, the node does not advertise it, is disabled, or sits outside the modal. `Focus` stays
  synthesized as pointer input at the centre. A node recorded by
  `SemanticsCtx::without_tap_fallback` gets neither: the action is reported not handled. Any other
  action is an `InputEvent::Semantics` broadcast of a `SemanticsAction { target, action, data }`
  that only the pod which published `target` answers, reading the node's push order in it from
  `EventCtx::semantics_slot()`. It is refused when the node is absent, does not advertise it, is
  disabled, or sits outside the topmost open modal surface. With no modal open, a plain action
  (`Click` included) is also forwarded into the pod of every shown non-modal float, which a
  control in it answers itself; the owner's tree sees it as well. One inside a modal rides
  `OverlayEventKind::Semantics` through the main tree to the owner's slot (component state and
  reactive owners apply), refused if no owner delivers it. `handled` means the owner answered. A
  widget that answers the routed `Click` (the baseline `Button`, `checkbox`, `radio`,
  `icon_button`, a `rich_text` link and a `drag_target` that accepts a click-drop do) is activated
  without a synthesized tap. The desktop shell runs its after-event syncs after an action, so a
  clipboard verb reaches the system clipboard in the same turn.

- **Expanded state.** `semantics(..).expanded(..)`, like a widget that owns its disclosure, sets
  the node's expanded flag; it adds no action. The pinned iOS and Windows adapters announce it
  (iOS where the system supports it, iOS 18 or later); the Android, macOS and Linux ones do not
  (`android-expanded-state-not-announced`, `desktop-expanded-state-not-announced`,
  `desktop-windows-expanded-replaces-invoke` in [LIMITATIONS.md](../LIMITATIONS.md)).

- **Floats in the semantics walk.** `SemanticsCtx::floats_only` is a walk that keeps only the pods
  published at an absolute origin (`ChildPod::semantics_child_at`); the navigator uses it for the
  pages it paints but routes no input. `SemanticsCtx::without_tap_fallback` scopes nodes that get
  no synthesized press, with the same ids and tree. `ChildPod::is_floated` is set by the root for
  the surfaces its most recent paint registered, and `OverlaySlot::is_shown` reads it.

- **Hosted surface semantics.** A drawable `HostedSurface` publishes its subtree as a float inside a
  container whose `author_id` starts `frust.hosted-surface:` (`HostedSurfaceId::author_id`), with
  bounds that are surface-local and no synthesized tap. `hosted_surface_nodes(update, id)` returns
  the container first, then its subtree in pre-order, and is empty while the surface is not
  drawable. A shell serves them from the surface's own accessibility host (see
  [native-view-hosting.md](../shells/native-view-hosting.md)).

- **Introspection is read-only and zero cost when unused.** `WidgetTree::roots()`/`children()`
  return the arena's own insertion order (the arena stays authoritative); `WidgetTree::inspect()`
  (and `RenderRoot::inspect()`, the same walk over the live tree) produce a plain, owned
  `InspectNode` snapshot per node — id, type name, debug label, absolute bounds, children —
  descending through both the arena's own children and each widget's `Widget::visit_children`
  (default-empty, so a container that hasn't opted in reads as a leaf), naming each node via
  `Widget::type_name` (vtable dispatch) and `ChildPod::inspect_id`. A `WidgetPod`'s type name is
  instead captured once at `WidgetPod::new_typed` construction, since a root pod's element type
  cannot swap. Core carries no serde or devtools-specific knowledge; the DEVTOOLS unit owns turning
  the snapshot into wire types (see DEVTOOLS_ARCHITECTURE.md).

- **Republishing semantics.** The semantics generation moves on a rebuild, on `request_repaint()`
  (with a whole-tree repaint) and on `request_semantics_refresh()` (semantics only, no repaint; see
  [paint-and-frames.md](paint-and-frames.md)). It also moves when the widget that made the live
  focus claim changes: another widget takes the session, an ancestor of the holder or the root
  widget claims over it, a session starts or ends, or a focus return lands. An edit or the holder's
  own re-claim is no change of holder, so it does not move it on that account. A shell therefore
  pushes the newly focused node to assistive technology at once. The condition is not
  `focus_holder_epoch`'s: an ancestor's press claim moves this generation and leaves that one alone
  (see [focus-and-ime.md](focus-and-ime.md)). The root widget's semantics read `has_focus` while a
  session is active, so a focusable root widget can report its own focus. A widget whose published
  geometry moves in paint or events, outside a rebuild, raises the refresh when that motion comes to
  rest, not per frame: `DetentController` does when a drag, settle or placement ends, and the scroll
  surfaces when a drag, fling or controller motion stops.

## Label, Value and Hint per Platform

`semantics(..).hint(..)` sets the node's description. It is for secondary spoken text, such as why
a control is unavailable.

| Platform | Label | Value (text) | Description (`hint`) |
|---|---|---|---|
| iOS | `accessibilityLabel` | `accessibilityValue` | `accessibilityHint` |
| Android | content description | text; state description beside a label (API 30+, not editable) | text field: hint text; other nodes: end of the content description, after ", " |
| macOS | `accessibilityTitle` | `accessibilityValue` | `accessibilityHelp` |
| Windows | UIA `Name` | UIA `Value` pattern | UIA `FullDescription` |
| Linux (AT-SPI) | name | not exposed (only a numeric value is) | description |

A `Role::Label` node's value is its text and takes the label's place. The pinned adapters provide
every column except Android's description, which the vendored delegate adds
([appearance-and-text-input.md](../shells/appearance-and-text-input.md)); the delegate also moves
the Android value to the state description. An Android node with no label puts its text before the
hint in the content description, and a leaf with neither gets the hint alone; a node that is itself
a live region, and a node with children and no label or text of its own, get no hint (a node inside
a live region keeps its own). On API 29, the lowest
the embedding supports, a node with a label and a value reads "label, hint" and the value stays in
the text. On macOS the desktop shell clears the text value of a node that steps a number.

## Key Types

| Type | Purpose |
|------|---------|
| `WidgetTree` / `InspectNode` | Read-only tree accessors (`roots`/`children`/`inspect`/`inspect_layout_dirty`) and the plain owned snapshot node (id, type name, debug label, absolute bounds, children) they produce |
