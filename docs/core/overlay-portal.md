# Overlay Portal

How a floated popover, menu, tooltip or selection toolbar escapes its owner through the root.

Owning crates: `frust-core`

Read when: changing `frust-core::overlay`, `OverlayEntry`, overlay routing, or the selection-toolbar
policy.

## Overlay Portal

A popover, menu, tooltip or selection toolbar must escape its owner's bounds three ways at once, and
`frust-core::overlay` splits those three between the owner and the root.

**Owner-hosted.** The surface is a plain `ChildPod` the owner builds, keeps and lays out loosely
against `LayoutCtx::window_size` — never against its own constraints, which say nothing about a box
the pod has left. Nothing is re-parented and no second tree exists: the pod keeps its widget state
and its place in the owner's reactive context.

**Root-painted.** The owner does not paint the pod. It registers an `OverlayEntry` from its own
`paint` (`PaintCtx::register_overlay`) carrying an absolute `window_rect` derived from
`PaintCtx::origin`, and `RenderRoot::paint` paints every registered pod *after* the main tree in
band order (`Floating` below `Tooltip`, registration order breaking ties inside a band). Painting
last is the only way a surface escapes its owner's paint order and every ancestor's clip;
recomputing the rect each paint is what makes an anchored surface follow its owner with no
subscription of any kind. Overlay paint outcomes merge into the frame's own, so an animating surface
keeps frames coming exactly like an animating widget in the tree.

An entry's rect need not derive from the owner's own paint origin, either: `OverlayAnchor::Window`
states it directly in window space — a point a caller updates from its own `event` pass rather than
waiting for the next `paint`, for content (a dragged ghost) whose position is itself only ever known
there. A pod registered `Transparent`/`Tooltip` this way is painted last but never hit-tested, so
the pointer riding under it still reaches whatever drop target or widget the main tree has
underneath; `frust-widgets`' drag ghost rides exactly this combination, keeping its session's real
semantics on the in-tree source/target nodes rather than the floated pod (see
`drag-no-custom-accessibility-actions` in [LIMITATIONS.md](../LIMITATIONS.md)).

**Root-routed.** Hit testing is bounds-gated, so the root tests the registered rects **first**,
topmost band first, and on a hit dispatches `InputEvent::Overlay` as a broadcast in place of the
original event. The broadcast quotes the owner's `OverlayKey`; the owner alone consumes it and
forwards the window-space payload into its pod, and every other widget ignores it. Because a
broadcast is not user input at the root, the main tree's focus session is untouched — tapping a
popover does not blur the field that opened it — while a capture or focus claim raised inside the
pod bubbles through the owner like any other child's. An entry may declare itself `Transparent`
(painted, never hit-tested, what a tooltip wants) and may ask for the light-dismiss notification a
primary press outside *every* registered rect produces: `OutsideTap::Notify { consume }`, per
surface, where consuming closes the surface without also activating what sits under it and
non-consuming lets the press continue into the main tree.

Entries live exactly one paint pass (cleared when `RenderRoot::paint` opens, drained once the main
tree has painted): a kept-mounted exit animation keeps registering while it runs, an owner that
stops or unmounts drops out of routing after the next paint, and nothing can leak. Between passes
the root keeps the routing half only — key, band, input class, outside-tap policy, rect — never the
pod, so a pod's lifetime stays exactly its owner's.

An entry's `OverlayKeys` (default `Pass`) says whether it claims declined keys (see Keyboard
Shortcuts and Traversal). v1 deliberately excludes three things: no auto-focus (a modal pod masks
shortcuts, confines traversal and ends a main-tree session, but focuses nothing on open unless a
host inside binds `AppearFocus`; focus returns on dismiss); no nesting (a surface that itself needs
one registers both from the single owner); and no visibility to `RenderRoot::inspect()` or the
semantics pass — the root walks no floated pod and devtools sees the owner, not the surface, so an
assistive-technology user reaches a floated surface only through nodes its owner publishes (a design
system's anchored host publishes its pod's).

The selection toolbar is the first consumer. A field publishes one `SelectionToolbarRequest` per
paint (`PaintCtx::publish_selection_toolbar` — the selection's window-space anchor plus the verb set
that applies) under **both** routes, so the routes diverge downstream of one code path.
`SelectionToolbarPolicy` picks which: `Framework` floats a pod built by the process-wide
`SelectionToolbarBuilder` a design system installs, `Native` floats nothing and leaves the request
on `RenderRoot::selection_toolbar` with a generation a shell diffs to drive the platform's own edit
menu (see [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)). Both slots are process-global and
last-writer-wins; the builder additionally has a set-if-unset install, so two catalogs linked into
one binary cannot fight over it and an app's explicit choice survives a catalog initialising later.

## Key Types

| Type | Purpose |
|------|---------|
| `OverlayEntry` / `OverlayKey` / `OverlayBand` / `OverlayInput` / `OutsideTap` / `OverlayKeys` | One floated surface's registration and the five rules the root reads back from it — owner identity, z-band, whether it hit-tests at all, what a press outside every surface delivers (see Overlay Portal), and whether it is modal for keys |
| `OverlayEvent` / `OverlayEventKind` | What a routed overlay broadcast carries, always in absolute window space: `Pointer`, `Scroll`, `Scale`, the positionless `OutsideDown` light-dismiss notification, the key-side `Shortcut`/`ShortcutReleased`/`Key` deliveries (see Keyboard Shortcuts and Traversal) and `Semantics`, an accessibility action aimed into the topmost modal surface (see Data Flow) |
| `SelectionToolbarRequest` / `SelectionToolbarActions` / `SelectionToolbarPolicy` | What a field with a selection publishes each paint (window-space anchor plus the enabled verb set) and who draws the bar for it — a `Framework` pod or the platform's `Native` menu |
