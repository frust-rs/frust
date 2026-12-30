# Canvas, Shaders, Retained Boundaries, Glass and Semantics Wrappers

Custom painting, the fragment-shader view, retained repaint boundaries, glass surfaces, and the
semantics-only and adjustable wrappers.

Owning crates: `frust-widgets`

Read when: changing `canvas`, `shader_view`, `repaint_boundary`, `glass_surface`,
`semantics(child)`, or an adjustable control.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::canvas` | `CanvasView`/`CanvasWidget` — declarative custom painting over `PaintScene`, local-space, publishing accessibility nodes only through the opt-in `.semantics`/`.on_semantics_action` pair (`CanvasSemantics`, see *Data Flow*); `semantics(child)` (`label`/`value`/`hint`/`role`/`heading`/`merged`/`tappable`/`on_click`/`image`/`button`/`hidden`/`disabled`, and the adjustable `on_increment`/`on_decrement`/`on_set_value`/`numeric_value`/`step`/`slider`) and `semantics_label(text)` are the semantics-only counterpart, no painting |
| `frust-widgets::shader_view` | `shader_view(program)` (`ShaderView`/`ShaderViewWidget`) — a leaf that fills its box with an app's WGSL fragment shader through `PaintScene::draw_shader_with`; it publishes no accessibility node (see *Data Flow*) |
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

- Shader flow: `shader_view(program)` takes the largest size its constraints allow, so give it a
  bounded box inside a scroll view; put widgets over it with `stack()`, and wrap it in
  `semantics(..)` if the picture carries meaning. Make the `ShaderProgram` in `Component::init`, not
  in `build` ([paint-and-frames.md](../core/paint-and-frames.md)); a new program also restarts the
  time. A source that fails to compile draws nothing, so put a colour behind the view.

  | Builder | Default | Effect |
  |---------|---------|--------|
  | `.set_float(index, value)` | zeros | Value 0 to 7, read as `frust_u.params[index / 4][index % 4]`; a larger index is ignored |
  | `.animating(bool)` | runs, unless `motion.reduce_motion` is on | `true` runs even under reduced motion; `false` paints one still frame per change, at `.time` |
  | `.time(seconds)` | `0.0` | The `time` a view that is not animating shows; an animating view ignores it |
  | `.time_scale(f32)` | `1.0` | Scales all the time since the first paint, so a change moves `time` at once |
  | `.unpaced(bool)` | `false` | `true` asks for every display frame, not the cosmetic loop rate ([animation-and-time.md](animation-and-time.md)) |

  While animating, `time` is the scaled seconds since the program's first paint. It wraps to 0 at
  one hour of scaled time (30 minutes at `time_scale(2.0)`). Turning the animation back on continues
  from the first paint, not from the held frame. Views holding clones of one program all show the
  first one's `time` and values: give each view its own `ShaderProgram::new`
  (`shader-program-shared-values`). The uniforms a source reads are in
  [gpu-pipelines-and-pools.md](../render/gpu-pipelines-and-pools.md)'s Shader Source Contract.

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
