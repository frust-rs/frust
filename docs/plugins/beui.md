# The beUI Catalog

The beUI design-system plugin: its catalogs, overlay seam and the optional GPU-effects substrate.

Owning crates: `frust-beui`

Read when: changing `frust-beui` components, its motion layer, `gpu_fx` or its overlay hosts.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/beui` | The beUI design-system plugin (`frust-beui`), the tier's second external-origin catalog: a port of beUI v2 (81 upstream registry slugs — 42 `components`, 17 `agents`, 22 `blocks`, module-family-prefixed rather than flat re-exported) plus six phone-content parts authored in this repository (`components::{alert, avatar, card, chip, grouped_list, key_value}`), its own `BeuiTokens` and `BeuiMetrics` (per-`Density` sizes; `theme_with_density`/`install_with_density`) extensions over an oklch-transcribed palette, three glass recipes, and catalog motion tokens (`SPRING_*`/`EASE_*`), an `overlay` hosting seam mirroring shadcn's (see *Design-System Plugins* below), a dedicated per-character text-cell substrate (`motion::chars`) and stagger/pointer/scroll-effect drivers making motion the catalog's distinguishing layer, its own bundled Geist + Geist Mono variable fonts (`plugins/beui/fonts`, OFL), and (behind the non-default `gpu-effects` feature) the `gpu_fx` perspective-quad substrate five components opt into (see *Design-System Plugins* below) |

## Design-System Plugins

- **`frust-beui` carries a third, independently-shaped `overlay` seam** — its own `anchored`/`modal`
  hosts (not ported from `frust-shadcn`'s), staged by the catalog's own `motion::Presence` driver
  rather than `frust::motion::presence`, with the same *which-component-mounts-through-which-host*
  table discipline (`overlay/mod.rs`) and bounded-constraints/no-scroll-view mounting contract as
  shadcn/material's. Its `anchored` host takes the kept-mounted `.open(bool)` shape (a third
  `shadcn-anchored-exit-needs-kept-mounted` consumer), and its `modal` host's staged close
  removes the modal's own page by `PageToken` (`pop_page`), as `frust-material`'s does, so a
  page pushed while the exit ramp ran is left in place. A
  `select`/`multi_select` built with `.floating(true)` (default `false`, the inline host) floats its
  option panel into the root overlay layer, so it works inside a modal or a clipping container at
  the costs listed in `overlay/anchored.rs` (*What floating still costs*).

- **`pull_to_refresh(..)` takes the pull from two routes**: `overscroll(..)` (the scroll view's own
  past-edge travel) and a direct drag at the top. A `ScrollView` child must also pipe
  `scroll_offset(..)` (its `ScrollInfo::offset`), or the direct drag sees every downward drag first
  and the page can never be dragged back up. Android's default physics clamps at the edge, so
  there the pull comes from the direct drag.

- **`frust-beui`'s three catalogs (`components`/`agents`/`blocks`) mirror upstream beUI's own
  registry split** — 42 `components` (incl. `shader_background`'s five WGSL variants), 17 `agents`,
  22 `blocks`, 81 slugs total; `components` also holds the six parts authored here (48 modules in
  all; `components/mod.rs` names them); public symbols stay module-prefixed (`ButtonVariant`, not a
  bare `Variant`) since the families cover overlapping upstream ground. Motion is the catalog's
  distinguishing layer: `motion::chars` (per-character shaped text cells), `motion::stagger`/
  `pointer`/`scroll_fx` and `motion::presence` (the exit staging above) back nearly every component.
  `examples/beui-demo` (a standalone, phone-capable gallery app) is the reference consumer — see
  [ARCHITECTURE.md](../ARCHITECTURE.md)'s Examples table.

- **`frust-beui`'s non-default `gpu-effects` feature (`= ["frust/gpu"]`) adds `gpu_fx`, a
  perspective-quad GPU substrate reaching `wgpu` only through `frust::gpu`'s re-export — the crate
  carries no `wgpu` edge of its own.** `GpuFx::try_acquire` acquires the shell's live device and
  degrades to `None` (no device installed yet, or the crate's own `FRUST_BEUI_NO_GPU_FX` kill
  switch) so every consumer's 2D path stays both the default build's behaviour and the runtime
  fallback. `quad3d` is the one renderer (`QuadFace` solid/gradient/texture faces, optional depth
  test); `card3d`/`cylinder`/`fan` are three geometry families built on it that render a component's
  own already-computed 2D placement rather than a second one; `pool` quantises offscreen targets to
  256px and reaps them unseen after 120 frames; `schedule::FxPass` is the per-component
  `ExternalPass` the engine drains ahead of its own scene pass every frame (see
  [RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)'s GPU Seam).

- **Five components take an explicit, never-auto-on opt-in onto that substrate** —
  `TiltCardView::gpu_face`, `WalletCardView::gpu_fan`, `WheelPicker::gpu_drum`,
  `CylinderCarouselView::gpu_cylinder`, `ProjectFolderView::gpu_fan` — each compositing the
  projected face through `PaintScene::draw_scene_texture` alongside its existing 2D layout. The
  boundary holds everywhere it's used: a 3D face is a colour, a gradient, or a caller-owned texture
  the substrate itself renders, never a widget subtree — a component's own child content (text,
  captions, avatars) keeps compositing un-perspectived under `Affine`, on top of the composited face
  — and the composite is always blended, never opaque (see
  [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)'s `PaintScene` row and
  `engine-scene-texture-always-blended` in [LIMITATIONS.md](../LIMITATIONS.md)).
  `examples/beui-demo`'s GPU Effects page is the reference consumer, pairing every opt-in's 2D and
  3D path side by side.
