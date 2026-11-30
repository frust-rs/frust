# Canvas, Retained Boundaries, Glass and Semantics Wrappers

Custom painting, retained repaint boundaries, glass surfaces, and the semantics-only and adjustable
wrappers.

Owning crates: `frust-widgets`

Read when: changing `canvas`, `repaint_boundary`, `glass_surface`, `semantics(child)`, or an
adjustable control.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::canvas` | `CanvasView`/`CanvasWidget` — declarative custom painting over `PaintScene`, local-space, publishing accessibility nodes only through the opt-in `.semantics`/`.on_semantics_action` pair (`CanvasSemantics`, see *Data Flow*); `semantics(child)` (`label`/`value`/`hint`/`role`/`heading`/`merged`/`tappable`/`on_click`/`image`/`button`/`hidden`/`disabled`, and the adjustable `on_increment`/`on_decrement`/`on_set_value`/`numeric_value`/`step`/`slider`) and `semantics_label(text)` are the semantics-only counterpart, no painting |
| `frust-widgets::repaint_boundary` | `repaint_boundary(child)` (`.alpha(f32)`) and the shared `RetainedBoundary`: per frame `DrawRetained` when the subtree is clean, its transform's linear part unchanged, nothing inside published a paint and the ledger holds (key, extent, scale from `PaintScene::current_transform()`) and covers the serial it recorded under (runs of consecutive recordings at one origin, size and linear part; the first draw confirms; it must have recorded on the immediately previous paint; serial 0 = bare ctx skips the check); else `PushRetained`+body+`PopRetained` when recording is allowed and the body is visible, else direct paint (kill switch `FRUST_NO_RETAINED_LAYERS` → plain bodies). `motion::AnimatedOpacity::cached(bool)` opts an opacity animation in (`AnimatedScale` unchanged) |
| `frust-widgets::glass_surface` | `glass_surface(child)` (`.tier(GlassTier)`, `.corner_radius`, `.material`) paints one `GlassScale` tier behind its child: shadow (clipped outside the surface), rounded clip, `backdrop_blur` + fills, child, hairline; an explicit material beats the theme tier, and with neither it paints an opaque fill. Each surface spends one of the per-frame backdrops (RENDER unit); blur intent is sigma in logical px; the corner radius clamps like `ShapeScale::resolve` (infinite is a capsule, NaN or negative square), and under a transform the sigma follows its mean scale while the lens samples the rotated rectangle's device bounding box |

## Data Flow

- Canvas flow: `canvas(paint)` takes `Fn(&mut dyn PaintScene, Size, &PaintCtx)`; the widget
  translates to its own origin and clips to its bounds first, so painting happens entirely in local
  space. `.size(Size)`/`.expand()` (default) pick the sizing policy; `.on_hit(Fn(Point, Size) ->
  bool)` narrows hit-testing and gates `.on_tap`/`.on_pointer`; `.repaint_key(impl Hash)` requests a
  repaint when an external fingerprint changes, since the paint closure itself is not comparable
  across a rebuild; it also republishes `.semantics(|nodes, size| ..)`, whose
  `CanvasSemantics::node(role, rect, build)` declares local-space leaves clipped to the canvas.
  `.on_semantics_action(|state, index, action| -> bool)` answers a routed action by declaration
  index; an empty or outside rect publishes nothing but still uses up its index. A routed `Click`
  reaches it too, so a handler that returns true for every action swallows Click and no tap follows.

- Click flow: `semantics(child).on_click(f)` answers a routed accessibility `Click` on the wrapper's
  node (calling `f`, no pointer tap); without it a `tappable`/`button` wrapper gets the positional
  tap.

- Custom-action flow: `semantics(child).custom_action(id, label, handler)` publishes a custom action
  on the wrapper's node and runs `handler` when a routed `CustomAction` carries that id; an unknown
  id is not handled. `CustomAction` is re-exported in `frust::authoring`.

- Adjustable flow: an unroled `semantics(child)` with a step or set-value callback is a
  `Role::Slider` whose actions reach the wrapper itself, not as a tap; `on_set_value` gets a finite
  number clamped into a published `numeric_value` range (passed through with none or a NaN bound),
  and a disabled wrapper advertises nothing. The baseline `Slider` (`label`, `value_text`, `step`)
  and the shadcn slider, beUI range slider and Material slider, range slider and time-picker dial
  answer what they advertise, each stepping from the last value it reported since the last rebuild,
  so actions a shell drains in one batch all count; the Material range slider publishes a
  `Role::Group` over a start and an end `Role::Slider`. A faded-out `AnimatedOpacity` child still
  answers.
