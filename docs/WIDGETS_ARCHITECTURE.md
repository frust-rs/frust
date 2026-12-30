# Frust - WIDGETS Architecture

## Overview

WIDGETS covers `frust-widgets`, the baseline widget set (layout, controls, text, gestures,
navigation, platform-view slots), built over `frust-core`/`frust-scene`/`frust-text`/`frust-theme`
through a shared authoring toolkit; and its sibling `frust-theme`, a design-token crate bundling
color/type/shape/elevation/motion/glass values into a `Theme` that widgets recover from context and
app code reads reactively. The built-in design systems are sibling plugin crates in PLUGINS
(`frust-glyph`/`frust-material`/`frust-cupertino` and the two external-origin ports, see
[PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md)) on the same public authoring toolkit.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how WIDGETS relates to the other units.

The unit is documented as an index (this file) plus topic files in `docs/widgets/`. Each topic file
opens with its purpose, owning crates and a "Read when" line; read only the one your task touches.

## Module Structure

Each module is a row in the Module Structure section of the topic file for its subject:

- [authoring-and-baseline.md](widgets/authoring-and-baseline.md) — `authoring`, the baseline containers and leaves, `clip`, `keep_focus`, `platform_view`, `mouse_region`, `window_drag_region`. Read when adding or changing a baseline widget or container.
- [theme-and-design-systems.md](widgets/theme-and-design-systems.md) — `frust-theme`. Read when touching the `Theme` crate or a design-system seam.
- [scroll-physics.md](widgets/scroll-physics.md) — `physics`, `scroll_controller`, `scrollbar`. Read when changing scrolling feel or programmatic scroll.
- [slivers.md](widgets/slivers.md) — `page_view`, `item_strip`, `viewport`/`slivers`. Read when changing the sliver viewport or a strip.
- [navigation.md](widgets/navigation.md) — `nav`. Read when changing the navigator, router or page transitions.
- [motion.md](widgets/motion.md) — `motion`. Read when changing implicit animation, `presence` or `detent`.
- [canvas-and-surfaces.md](widgets/canvas-and-surfaces.md) — `canvas`, `shader_view`, `repaint_boundary`, `glass_surface`. Read when changing custom painting, the shader view or retained layers.
- [gestures.md](widgets/gestures.md) — `pinch`, `pan_zoom`, `drag`. Read when changing drag-and-drop, pinch or pan-zoom.
- [layout-and-overlays.md](widgets/layout-and-overlays.md) — `overlay`, `two_pane`. Read when changing anchored overlay placement or the fold-aware split.

## Layer Dependencies

`frust-widgets` depends on `frust-core` (`View`/`Widget` traits, layout, paint/event context,
semantics), `frust-scene` (renderer-agnostic draw commands), `frust-text` (text layout/editing
engine backing `frust-theme`'s typography tokens), `frust-theme` (design tokens bundled into
`Theme`), `peniko`/`kurbo` (shared color/geometry primitives), and the `image` crate (image decode
path). `frust-theme` is `frust-widgets`' primary consumer. The one reverse edge, `frust-theme` →
`frust-core`, is context-accessor sugar only and creates no cycle into `frust-widgets`.

Every container and interactive widget is built through the crate's own public authoring toolkit,
not `frust-core` primitives directly. The crate graph enforces this: the three built-in design
systems (`frust-glyph`/`frust-material`/`frust-cupertino`, PLUGINS unit) depend only on the `frust`
facade (`default-features = false`) plus `kurbo`/`peniko`, so they cannot reach a `frust-core`
primitive `frust` doesn't re-export: the seam any third-party design system builds against
(see *External Design-System Contract*).

## Data Flow

Flows sit beside the module they drive, in the Data Flow section of:

- [theme-and-design-systems.md](widgets/theme-and-design-systems.md) — theme delivery, resolution precedence, design-system layering.
- [text-display.md](widgets/text-display.md) — text scale. [authoring-and-baseline.md](widgets/authoring-and-baseline.md) — introspection and platform-view flows.
- [motion.md](widgets/motion.md) — motion flow.
- [navigation.md](widgets/navigation.md) — navigation flow, retained pages, observation, pop results, route state, `shell_route`.
- [back-and-dismiss.md](widgets/back-and-dismiss.md) — edge-swipe policy, `overlay_host()`, back ranking and reach, `IndexedStack`.
- [layout-and-overlays.md](widgets/layout-and-overlays.md) — safe-area, scaffold and overlay flows.
- [gestures.md](widgets/gestures.md) — drag-and-drop, pinch and pan-zoom flows.
- [canvas-and-surfaces.md](widgets/canvas-and-surfaces.md) — canvas, shader and adjustable flows.

## Key Types

Each key type is a row in the Key Types section of the topic file that owns its subject (theme tokens:
`theme-and-design-systems`; authoring and icons: `authoring-and-baseline`; scroll and list types:
`scroll-physics`, `list-view`, `slivers`; navigation: `navigation`, `back-and-dismiss`; scaffold:
`layout-and-overlays`). Search the directory for the type name.

## Architectural Facts & Constraints

Each fact keeps its original heading in the topic file that owns it:

- External Design-System Contract — [theme-and-design-systems.md](widgets/theme-and-design-systems.md). Read when writing a catalog outside the workspace.
- Erasure at the API Boundary, Reactive-Free Design, Icon Generation — [authoring-and-baseline.md](widgets/authoring-and-baseline.md). Read when changing widget parameters or `icons/mod.rs`.
- Text Widget Alignment, Rich Text: Spans, Links and Selection — [text-display.md](widgets/text-display.md). Read when changing `Text` or `rich_text`.
- Text Selection and the Clipboard, Read-only Text Fields, Text Field Contract — [text-input.md](widgets/text-input.md). Read when changing `TextInput`.
- Scroll Physics — [scroll-physics.md](widgets/scroll-physics.md). Read when changing scroll feel, nested scroll or `ScrollController`.
- Card Switcher — [motion.md](widgets/motion.md). Read when changing the app-switcher stage.
- Virtualized ListView (baseline) — [list-view.md](widgets/list-view.md). Read when changing `ListView`.
- Slivers and the viewport — [slivers.md](widgets/slivers.md). Read when changing the viewport or a sliver.
