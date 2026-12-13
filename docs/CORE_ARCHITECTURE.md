# Frust - CORE Architecture

## Overview

CORE is the framework's declarative-to-retained spine and public API surface. It covers five crates:
`frust-core` defines the `View`/`Widget` lifecycle, layout, event routing, and the `Component` state
boundary; `frust-scene` is the renderer-agnostic vector display-list seam; `frust-reactive` is the
leaf signals/tasks/executor substrate; `frust-paths` is a tiny leaf resolving data/cache
directories; and the `frust` facade curates all of the above into the one declarative
`app!`/`Component`/`View` API that application code depends on.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how CORE relates to the other units.

The unit is documented as an index (this file) plus topic files in `docs/core/`. Each topic file
opens with its purpose, owning crates and a "Read when" line; read only the one your task touches.

## Module Structure

Each module is a row in the Module Structure section of the topic file for its subject:

- [view-and-component.md](core/view-and-component.md) — `view`/`widget`, `app`/`tree`. Read when changing the view/widget pair, `RenderRoot` or the rebuild pass.
- [layout-and-slivers.md](core/layout-and-slivers.md) — `sliver`. Read when changing layout skipping or the sliver protocol.
- [hotpatch-seam.md](core/hotpatch-seam.md) — `component`, `hotpatch`. Read when changing `Component` or the hot-patch seam.
- [paint-and-frames.md](core/paint-and-frames.md) — `retained`, `repaint`, `frust-scene`. Read when changing paint, retained layers or the scene.
- [event-routing.md](core/event-routing.md) — `event`/`animation`/`semantics`. Read when changing event routing or semantics.
- [shortcuts-and-traversal.md](core/shortcuts-and-traversal.md) — `shortcuts`. Read when changing shortcut, menu or Tab-traversal behaviour.
- [reactive-runtime.md](core/reactive-runtime.md) — `frust-reactive` modules. Read when changing the reactive substrate or tasks.
- [feedback-and-facade.md](core/feedback-and-facade.md) — `frust-paths`, `frust` facade. Read when changing the facade or the platform dirs.

## Layer Dependencies

Within CORE, dependencies form a strict internal chain: `frust-paths` and `frust-reactive` are
leaves (no dependency on any other CORE crate); `frust-scene` depends only on `kurbo` and `peniko`;
`frust-core` depends on `frust-scene` plus `tree_arena`, `kurbo`, `peniko`, `accesskit`, and
`reactive_graph`, plus an optional edge to `frust-hotpatch` (feature `hotpatch`, opt-in and never
default; the feature chain is in [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md) § Layer
Dependencies); the `frust` facade sits on top, depending on `frust-core`, `frust-reactive`, and
(conditionally) the shell crates.

`frust-core`'s dependency on `reactive_graph` is direct rather than routed through `frust-reactive`
— the one CORE crate besides it touching the reactive library — keeping `frust-reactive` a true leaf
while `frust-core` drives the tracked-scope machinery its render loop needs.

The scene-layer purity boundary, `frust-paths` platform behaviour and the facade/plugin boundary are in [feedback-and-facade.md](core/feedback-and-facade.md).

## Data Flow

Flows sit beside the module they drive, in the Data Flow section of:

- [view-and-component.md](core/view-and-component.md) — build and erasure, `ViewSeq`, `Either`, the deferred-callback flush.
- [layout-and-slivers.md](core/layout-and-slivers.md) — per-pod layout skipping and the sliver protocol.
- [paint-and-frames.md](core/paint-and-frames.md) — paint origin, retained layers, animation clock, frame requests, repaint.
- [event-routing.md](core/event-routing.md) — routing classes and transformed pods. [pointer-contacts-and-gestures.md](core/pointer-contacts-and-gestures.md) — multi-contact, scale, file drop.
- [accessibility-and-introspection.md](core/accessibility-and-introspection.md) — accessibility actions and tree introspection.
- [reactive-runtime.md](core/reactive-runtime.md) — per-thread state, the frame waker, `Component::init` owners.
- [feedback-and-facade.md](core/feedback-and-facade.md) — the haptic seam and facade glue.

## App Lifecycle

[app-lifecycle-and-window.md](core/app-lifecycle-and-window.md) — the lifecycle state machine, listeners, memory pressure. Read when changing `app_lifecycle`.

## Window Metrics and Context Delivery

[app-lifecycle-and-window.md](core/app-lifecycle-and-window.md) — `WindowMetrics`, window commands, context visibility. Read when changing context delivery.

## Focus/IME Lifecycle

[focus-and-ime.md](core/focus-and-ime.md) — the focus session, epochs, `FocusHandle`, focus-keeping presses. Read when changing focus or IME state.

## Keyboard Shortcuts and Traversal

[shortcuts-and-traversal.md](core/shortcuts-and-traversal.md) — declaration, the declined-key chain, menu commands, traversal, host stops, focus ring. Read when changing keyboard routing.

A widget on a mobile shell (`EventCtx::platform_text_input()`: `None`, `Android` or `Ios`, set on
the render root by the shell) can call `EventCtx::leave_key_to_platform()` while handling a `Key` or
`KeyUp` and return `Ignored`. The pod then reports the key taken to its ancestors, and the root
skips the whole declined-key chain (forward pod, modal Escape, shortcut tiers, menu item, Tab
traversal) and reports the press unhandled; `RenderRoot::key_left_to_platform()` reads that back,
and the release of a held key left this way is left too.

## Held Modifiers and Key Release

[shortcuts-and-traversal.md](core/shortcuts-and-traversal.md) (section of the same name) — held modifiers and `KeyUp`. Read when changing key release.

## Hover and Cursor

[hover-cursor-clipboard.md](core/hover-cursor-clipboard.md) — hover claims, the cursor channel, clipboard and edit-command channels. Read when changing hover or cursor.

## Overlay Portal

[overlay-portal.md](core/overlay-portal.md) — owner-hosted, root-painted, root-routed floated surfaces and the selection toolbar. Read when changing overlays.

## Key Types

Each key type is a row in the Key Types section of the topic file that owns its subject (views and
components: `view-and-component`; layout: `layout-and-slivers`; paint and scene: `paint-and-frames`;
events: `event-routing`, `pointer-contacts-and-gestures`, `hover-cursor-clipboard`; overlays:
`overlay-portal`; shortcuts: `shortcuts-and-traversal`; IME: `focus-and-ime`; reactive:
`reactive-runtime`; facade: `feedback-and-facade`; window shape: `app-lifecycle-and-window`;
introspection: `accessibility-and-introspection`). Search the directory for the type name.
