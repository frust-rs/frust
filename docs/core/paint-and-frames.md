# Paint, Retained Layers, Scene and Frame Requests

The paint pass, retained-layer bookkeeping, the display-list seam, the repaint request and the
frame-request contract.

Owning crates: `frust-core`, `frust-scene`

Read when: changing `PaintCtx`, retained boundaries, `request_repaint`, `Scene`/`Command`, or frame
pacing.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-core::retained` | `RetainedLedger`/`RetainedEntry` (`from_entries`, keyed by `RetainedKey`) — the renderer's resident-key ledger (each retained page's key, extent and scale as rasterized), published by the shell after submit and threaded into every paint through `PaintCtx::with_retained_ledger`; empty until a shell publishes |
| `frust-scene::scene` / `builder` | `Scene`/`SceneBuilder`/`Command` — the renderer-agnostic vector display list consumed by `frust-render`. `Command::SceneTexture { id, dest, transform }` draws a caller-owned GPU texture scaled to fill `dest`; `id` is opaque scene-layer data (the same precedent `ShaderProgram`'s own id sets) only the render backend resolves — an unregistered id draws nothing. `Command::ShaderQuad`'s fragment-shader output is treated as premultiplied alpha and rendered by the engine into such a texture ahead of the scene pass; the command carries the draw's `time` and its `ShaderParams` |
| `frust-scene::glyph` / `shader` | Carries shaped text from `frust-text`, opaque WGSL shader handles (`ShaderProgram`) and the values of one shader draw (`ShaderParams`) through the `Scene` |
| `frust-core::repaint` | The process-wide repaint request: `request_repaint()` (any thread) advances a monotonic `repaint_generation()`, and `request_semantics_refresh()` a separate `semantics_refresh_generation()`; either runs the shell's `set_repaint_hook` wake once per owed edge, and the shell's `take_repaint_owed()` drain re-arms it |

## Data Flow

- `RenderRoot::paint` walks widgets into a renderer-agnostic `Scene`, later encoded for the GPU by
  `frust-render` (RENDER unit). `PaintCtx::origin` is the widget's **absolute window-space** origin:
  each `ChildPod::paint_child` accumulates it by adding the child's parent-relative offset to the
  parent's already-absolute origin; `ChildPod::origin` itself stays parent-relative.
- Paint dirtiness drives retained layers. Each pod tracks whether anything reached it since its last
  paint (a PAINT/LAYOUT rebuild, layout, a frame request, a consumed event) and the pass carries a
  global paint epoch (theme, insets, window size, surface translucency).
  `PaintCtx::subtree_clean(pod)` answers for the *child*, `retained_enabled()` says brackets are
  allowed (switch on and a ledger threaded), and `paint_publications()` counts paint-time
  side-channel publications (IME, platform view, input shield, overlay, hosted surface record,
  shortcut, selection toolbar, hero) so a boundary can tell its body must repaint every frame.
  `RenderRoot::set_retained_layers` is the kill switch (a shell wires `FRUST_NO_RETAINED_LAYERS`;
  off, every pod is unclean and boundaries paint plain) and `set_retained_ledger` accepts the
  shell's ledger. `RenderRoot::paint` mints a monotonic paint serial (1 on first paint, +1 per
  paint), readable as `PaintCtx::paint_serial()` and reported on `PaintOutcome.paint_serial`.
  `RetainedLedger.frame` is the serial of the last scene whose retained commit the renderer
  completed (`RetainedLedger::covers(serial)`); `PaintCtx::retained_available(key, extent, scale,
  recorded_serial)` answers only when the ledger covers the serial the page was recorded under. A
  hover-link change (claimant pod) or focus-epoch advance bumps the paint epoch at the start of
  paint, so every boundary re-records once per transition (same-claimant moves cost nothing).

- `RenderRoot` keeps a **scaled animation clock**: `PaintCtx::frame_time()` is that clock and
  `PaintCtx::input_time()` the raw shell clock (gesture timers, velocity stamps, caret blink; some
  catalog widgets still read `frame_time()`, `catalog-input-timers-follow-time-scale` in
  [LIMITATIONS.md](../LIMITATIONS.md)). The
  event pass reads the same raw clock through `EventCtx::input_time()`: paint assigns the root's
  input clock, shells move it forward at event receipt with `RenderRoot::advance_input_time`
  (forward only, so an event never reads a time before the last paint), and it is
  `FrameTime::ZERO` outside a root dispatch. The
  scale is one process-wide value, `set_animation_time_scale(f64) -> bool` /
  `animation_time_scale()`, accepting `MIN_ANIMATION_TIME_SCALE` (0.01) ..=
  `MAX_ANIMATION_TIME_SCALE` (100.0) and refusing anything else (tests override it per thread behind
  `cfg(test)`/`test-support`); after a run at another scale the scaled clock keeps a permanent
  offset from raw time. `AnimationController::velocity()` reports value units per second of scaled
  animation time at the last advance (0 idle, never NaN); `spring_to(target,
  SpringDesc)`/`spring_to_with_velocity` retarget from the current value carrying velocity (a
  non-finite input is a no-op; `forward()` always settles Completed and `reverse()` Dismissed); a
  gesture's release velocity is measured on the raw input clock, equal to the animation clock at
  scale 1.0.

- A paint pass also carries a frame-request contract: `PaintCtx::request_frame`
  (`TickClass::Transition`, unpaced) marks the pass every-vsync (a max-lattice — any `Transition`
  request wins over a concurrent `CosmeticLoop` one);
  `request_frame_paced`/`request_frame_paced_at(interval)` (`TickClass::CosmeticLoop`) marks it
  merely throttleable and folds `interval` onto a separate MIN-lattice (tightest interval wins, so a
  fast shimmer beside a slow caret paces the frame at the shimmer's rate; a bare
  `request_frame_paced` folds in `Duration::ZERO`, meaning "at the theme's own rate"). Both
  aggregates surface on `PaintOutcome` (`needs_frame_paced_only`, `paced_interval`) for the shell's
  frame gate to resolve against the active theme's `cosmetic_loop_rate` (see
  SHELLS_ARCHITECTURE.md).

- `request_repaint()` asks for paint only: no build, no layout, no frame loop of its own.
  `RenderRoot::repaint_pending` peeks it; when the generation moved, `RenderRoot::paint` advances
  the paint epoch (every retained boundary re-records for that frame) and the semantics generation
  (semantics republish without a rebuild). It is not per-widget: every live root repaints its whole
  tree once. The facade's `repaint_on(read)` bridges signals to it — an owned `RepaintBinding` over
  a `RepaintScope` requests a repaint on every write to a signal `read` read, until dropped.
  `request_semantics_refresh()` (any thread) is the narrower request: it moves only
  `semantics_refresh_generation()`, never the repaint generation, and wakes a frame the same way.
  `RenderRoot` reads it before and after paint and bumps just the semantics generation, so the
  accessibility tree republishes with no retained boundary re-recorded.

- A shader draw is `PaintScene::draw_shader_with(&program, dest, time, params)` (the same method is
  on `SceneBuilder`), recorded as one `Command::ShaderQuad`. `ShaderParams` holds eight `f32` values
  whose meaning is between the app and its shader (`ShaderParams::new([..])`, or `.with(index,
  value)` on another set); `draw_shader(&program, dest, time)` passes zeros. Both methods default to
  a no-op, so a sink that records shaders implements both. Call `ShaderProgram::new` once, in
  retained state such as `Component::init`, and clone the handle: the compiled pipeline is cached by
  the program's id and every `new` mints one, so a program made in `paint` or in a `Component`'s
  `build` compiles again each time. What the fragment source reads is in
  [gpu-pipelines-and-pools.md](../render/gpu-pipelines-and-pools.md)'s Shader Source Contract, one
  program drawn twice in a frame in
  [engine-pipelines-and-schedule.md](../render/engine-pipelines-and-schedule.md)'s Data Flow, and
  the ready-made widget, `shader_view`, in
  [canvas-and-surfaces.md](../widgets/canvas-and-surfaces.md).

- A compile-time `Send` assertion on `Scene` guards a future render-thread split.

## Key Types

| Type | Purpose |
|------|---------|
| `PaintCtx` / `PaintScene` / `PaintOutcome` | Paint-pass context and the renderer-agnostic paint target; `PaintCtx::is_hovered` is the authoritative hover read, `PaintCtx::origin` the absolute window-space origin (see Data Flow). `PaintScene` additionally carries `fill_rounded_rect_radii`/`push_clip_rounded_radii`/`stroke_path_dashed` — default, delegating methods, so no third-party sink is forced to implement per-corner rounding or dashing itself. `draw_scene_texture(id, dest)` composites an externally bound texture, `id` a `SceneTextureId::get()` from the `frust::gpu` `ExternalPass` seam (see RENDER_ARCHITECTURE.md); an unbound id draws nothing and is warned once by the engine, the paint is always blended, and the method is itself defaulted to a no-op. The retained and clip/blur methods default too: `push_retained`/`pop_retained`/`draw_retained` (the default pair emulates a bracket as transform plus layer; `SceneBuilder` records `PushRetained`/`PopRetained`/`DrawRetained`), `current_transform()` (`None` unless the sink tracks one; `SceneBuilder` answers its own), `push_clip_path(origin, &BezPath)` (default: the path's bbox as a rect clip) and `backdrop_blur(origin, size, radius)` (default no-op). Contract: a renderer that does not retain and never publishes a ledger paints every `PushRetained` body inline and is never sent `DrawRetained`; a renderer that publishes a ledger must serve every key it lists or refuse the frame |
| `DiscardScene` | frust-core's all-no-op `PaintScene` sink: runs a subtree's paint pass purely for its side effects (hero-rect capture through `PaintCtx::with_hero_registry`, paint-time widget state) with no scene command emitted — see WIDGETS_ARCHITECTURE.md's "Alpha-zero paint redirect" for the consumer-side detail |
| `CornerRadii` / `DashPattern` / `TextAlign` / `TextOverflow` | Re-exported through `frust-core` and `frust::authoring`; the per-corner-rounding, dashed-stroke, and text-overflow vocabulary `PaintScene`/`frust-text` consume (see RENDER_ARCHITECTURE.md) |
| `Scene` / `SceneBuilder` / `Command` | The renderer-agnostic vector display list |
| `HostedSurface` / `HostedSurfaceFrame` / `HostedSurfaceId` | A subtree painted into a scene of its own for a shell-placed surface, its per-paint record and its identity (see [overlay-portal.md](overlay-portal.md)) |
| `GlyphRun` / `ShaderProgram` / `ShaderParams` | Shaped-text carrier, opaque shader handle and the eight values of one shader draw, riding through `Scene` |
| `request_repaint` / `request_semantics_refresh` / `repaint_on` / `RepaintBinding` | Paint-only repaint request and its semantics-only sibling (flat and under `frust::authoring`), and the rebuild-free signal bridge |
