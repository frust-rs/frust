# Semantics Conventions

What `Widget::semantics` reports, how containers forward it, and how adapters gate their pushes.

Owning crates: `frust-widgets`, `frust-core`

Read when: writing `Widget::semantics`, a container that gates input, or a platform accessibility
adapter.

## Semantics Conventions

Conventions for `Widget::semantics` (see `docs/CORE_ARCHITECTURE.md`'s `semantics` module):

- **The method defaults to a no-op.** Only override it if the widget has a role/label/state worth
  reporting; a widget with nothing to say about itself needs no impl at all.
- **A container MUST forward to every child via `ChildPod::semantics_child`**, never by calling a
  child's `semantics` directly. Skipping a child here silently drops its whole subtree from the
  accessibility tree with no compile-time or test signal, so every new container widget needs a
  `semantics` impl even a transparent one that just forwards (`self.child.semantics_child(ctx)`).
- **The one carve-out: a container that gates input may forward only the children input can reach.**
  The navigator (rule R23) contributes no node of its own and forwards the main-tree nodes of
  *exactly* the pages `NavigatorWidget::event` would route to (`input_routed_pages()`), omitting
  covered pages and the page under a modal rather than flagging them `hidden` (which needs a
  synthetic wrapper node and publishes the stale bounds of a page `layout` skipped). A covered
  page that is still painted contributes only the floats it keeps shown, which do take input,
  through `SemanticsCtx::floats_only`; nothing else of it is published. The justification is
  **input parity**, not "it isn't painted": offering a screen reader a control the user cannot
  activate is worse than omitting it. A container that does *not* gate input has no such
  exception — forward every child.
- **A `Role::Label` node carries its text in the value, not the label.** The platform bridges read
  the value for static text and ignore a label on one; `Text` does this. A `Button`, `ListItem` or
  `Status` node keeps its label.
- **Keep it minimal: role, label, value, state and bounds, plus only the actions the widget
  answers.** Focus arrives as pointer input; `Click` is offered as `Semantics(Click)` first and
  falls back to a tap at the node's centre when unanswered. A widget that advertises Click on its
  own node SHOULD answer the routed Click at its slot with the callback and gating the tap runs, or
  a float drawn over it takes the activation (`Button` is the model; the widgets that do not yet
  are in the limitations register); it MUST when a node's bounds centre does not hit its own press
  target (sub-nodes sharing the widget rect). A widget that acts on a routed action SHOULD return
  Handled: inside a float an Ignored answer is followed by the synthesized tap. A widget that
  publishes several nodes SHOULD give each its own rect with `set_bounds` inside its `push_node`
  closure. An owner that hosts a selection toolbar MUST drain the queued edit commands after
  the slot returns `None` as well as `Some`. A node
  published inside `SemanticsCtx::without_tap_fallback` gets no synthesized press; an
  owner publishes a float that takes no pointer input there (`OverlaySlot` does). Any other
  advertised action arrives in `Widget::event` as `InputEvent::Semantics` and must be answered
  there, since an action offered and then ignored is worse than none. A custom action has a per-node
  stable id, is answered at the slot that published it, and re-checks its enabled state when it
  arrives. A handler MUST return Ignored for actions it does not recognise. A multi-node widget maps
  `semantics_slot()` to its parts by push order and binds the two with a test.
- **A live region is marked with `SemanticsView::live(Live::Polite | Live::Assertive)`.** The spoken
  text is the node's label. The documented form of a status line is
  `semantics(child).label(text).merged(true).live(..)`, with `merged(true)` because descendants
  inherit the live setting. An announcement happens when the node appears or its text changes.
  Adapter wiring lives in a shell; how label, value and `hint` reach each platform is in
  [core/accessibility-and-introspection.md](../core/accessibility-and-introspection.md).
- **A disclosure publishes whether it is expanded** (`Node::set_expanded`). A widget that owns a
  disclosure publishes that state itself. App code that builds one from a row or button uses
  `semantics(..).expanded(..)`: `true` is expanded, `false` collapsed, and `None` (the default)
  publishes nothing. It publishes state only, changing neither role nor merging and opening
  nothing, so set it on a wrapper that is an element in its own right (such as
  `.button().label(..)`) and pass the new value on each rebuild. Not every adapter announces it (see
  [core/accessibility-and-introspection.md](../core/accessibility-and-introspection.md)).
- **A platform adapter gates its pushes on `semantics_generation`**, comparing the last-seen
  generation before rebuilding a `TreeUpdate`, never pushing every frame unconditionally.
