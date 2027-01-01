# The beUI Catalog

The beUI design-system plugin: its catalogs, overlay seam and the optional GPU-effects substrate.

Owning crates: `frust-beui`

Read when: changing `frust-beui` components, its motion layer, `gpu_fx` or its overlay hosts.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/beui` | The beUI design-system plugin (`frust-beui`), the tier's second external-origin catalog: a port of beUI v2 (81 upstream registry slugs — 42 `components`, 17 `agents`, 22 `blocks`, module-family-prefixed rather than flat re-exported) plus eight phone-content parts authored in this repository (`components::{alert, avatar, card, chip, choice_group, disclosure, grouped_list, key_value}`), its own `BeuiTokens` and `BeuiMetrics` (per-`Density` sizes; `theme_with_density`/`install_with_density`, or an app's own set through `theme_with_metrics`/`install_with_metrics`) extensions over an oklch-transcribed palette, three glass recipes, and catalog motion tokens (`SPRING_*`/`EASE_*`), an `overlay` hosting seam mirroring shadcn's (see *Design-System Plugins* below), a dedicated per-character text-cell substrate (`motion::chars`) and stagger/pointer/scroll-effect drivers making motion the catalog's distinguishing layer, its own bundled Geist + Geist Mono variable fonts (`plugins/beui/fonts`, OFL), and (behind the non-default `gpu-effects` feature) the `gpu_fx` perspective-quad substrate five components opt into (see *Design-System Plugins* below) |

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
  there the pull comes from the direct drag. The direct drag waits for `TOUCH_SLOP` (18 px) of
  downward travel and counts the pull from there; at that claim the content gets one `Cancel` and
  is released from the press. A pull stays up only while a drag that took the gesture, or an
  overscroll past the top, holds it. A release at or past the threshold calls `on_refresh` on
  either route. On the overscroll route it takes an `Up` ending a press during which the overscroll
  went further past the top: never a `Cancel`, a later press that deepened nothing, or while
  already refreshing. That route needs the scroll surface inside the container; a press that starts
  at the top is the direct drag. `disabled` turns off the pull; the content still gets every event.

- **`blocks::command_palette` scrolls its own list**, since no `ScrollView` may sit under its host:
  a wheel or trackpad over the panel, a drag past the touch slop (any primary pointer), and Up,
  Down, Home, End, PageUp and PageDown, which keep the highlight in view. Those keys no longer
  reach the query field. The offset lives in the widget: a new row set or a reopen starts at the
  top, a list that fits never scrolls, and there is no fling and no scrollbar. A row scrolled out
  of view keeps its accessibility node, without the click action. For assistive technology the
  list node publishes its offset and range and offers `ScrollDown`/`ScrollUp` (a page step) when it
  can move that way, and every row offers `ScrollIntoView`; neither moves the highlight.

- **Metrics are an app-attachable theme extension.** `theme_with_density`/`install_with_density`
  pick the `Comfortable` or `Touch` set; `theme_with_metrics(BeuiMetrics)` and
  `install_with_metrics(BeuiMetrics)` attach any set, so an app on a large desktop display starts
  from `BeuiMetrics::comfortable()`, raises rungs (`height_md`, `height_lg`, `height_input`,
  `text_sm`, `text_base`, `min_touch_target`) and installs the result (the recipe is in
  `install_with_metrics`'s rustdoc). `BeuiMetrics::resolve` answers the comfortable set for a theme
  that carries none. Text steps are the fields `text_xs`, `text_sm`, `text_base`, `text_lg`,
  `text_xl`, `text_2xl` and `text_3xl` (comfortable 12/14/16/18/20/24/30, touch
  13/15/17/19/22/26/32). Parts that follow the metrics: `alert`,
  `animated_badge`, `animated_toast_stack`, `avatar`, `button`, `card`, `checkbox`, `chip`,
  `choice_group`, `combobox`, `disclosure`, `grouped_list`, `input` (and `textarea`), `key_value`,
  `multi_select`, `radio`, `range_slider`, `select`, `switch`, `tabs` and `theme_toggle`, and the
  agents `message`, `message_bubble` and `prompt_input`; the rest keep their `style` constants
  (`beui-density-partial-coverage` in [LIMITATIONS.md](../LIMITATIONS.md)).
- **Status tints.** `tint(theme, StatusTone)` returns a `Tint { fill, border, ink }` for
  `Neutral`, `Info`, `Success`, `Warning` and `Danger`; `alert`, `status_badge` and `animated_badge`
  paint it, and an app's own notice row can call it to match. The fill is opaque (the tone's hue
  mixed into `surface` at 14 %), the border is the hue at 34 %, and the ink steps from the hue
  toward `on_surface` until it reaches 4.5:1 against the fill; if `on_surface` itself falls short
  (a custom scheme) the ink is black or white, whichever contrasts more. `Info` follows the
  scheme's `primary_container`, the accent.
- **Phone-content forms.** `input::textarea` is `input`'s multi-line form (rows grow between
  `TEXTAREA_MIN_ROWS` and `TEXTAREA_MAX_ROWS`, then scroll; Enter inserts a line break and
  Shift+Enter submits, flipped by `submit_on_enter`). `disclosure` is a header that shows or hides
  its content, Plain or Card, uncontrolled by default or driven with `.open(..)`; the header is
  the Tab stop (Enter, Space or a press toggles) and publishes a button with its expanded state.
  `choice_group` of `choice_card`s is a controlled single-select: one Tab stop, arrows move focus
  and select (wrapping, skipping disabled cards), Space and Enter select, `.columns_min_width(w)`
  lays cards in `grid()` columns, and it publishes a radio group with the selected card marked.
  `key_value::timeline` runs vertically by default or in a row with `.horizontal()`; a
  `TimelineStep` may carry `leading` and `trailing` views (a row centres both in the step's cell,
  the leading view over the label), and publishes its label, its state as the value and its
  `detail` line as the description.
- **Tab stops.** `button` (not while a stateful button is busy), `checkbox`, `radio`, `switch`,
  `range_slider`, the `select` trigger and `tabs` are Tab stops while enabled, as are a pressable
  `card`, `chip` or `grouped_list` row, `disclosure` and `choice_group`. Each reports its focused
  node and paints its ring for keyboard focus only; `button` fires on Enter and Space. The `tabs`
  strip is one stop whose roving trigger stays on an enabled tab, and Tab enters only the active
  panel. An overlay opened from a Tab stop returns focus to it on close; the catalog's other
  controls are no stop (`beui-focus-and-keys` in [LIMITATIONS.md](../LIMITATIONS.md)).

- **`frust-beui`'s three catalogs (`components`/`agents`/`blocks`) mirror upstream beUI's own
  registry split** — 42 `components` (incl. `shader_background`'s five WGSL variants), 17 `agents`,
  22 `blocks`, 81 slugs total; `components` also holds the eight parts authored here (50 modules in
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
  [external-passes-and-texture-bus.md](../render/external-passes-and-texture-bus.md)).
  `examples/beui-demo`'s GPU Effects page is the reference consumer, pairing every opt-in's 2D and
  3D path side by side.
