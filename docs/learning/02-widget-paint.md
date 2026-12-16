# Lab 2 — Paint Your Own Pixels (the widget seam)

**Concept:** A widget is the thing that *emits* chapter 1's commands. The
whole contract is four methods on one trait (two you must write, two with defaults;
the trait also carries optional tooling and focus hooks), and this repo already contains
graded examples from trivial (`Icon`) to full custom canvas (the S1
bubble-chart scenario's chart widget). This lab makes you a producer, not a
reader.

## Where it lives

| Thing | File |
|---|---|
| `Widget` trait — `layout`/`paint`/`event`/`semantics` | `crates/frust-core/src/widget.rs` |
| `PaintScene` — what `paint` records into; only `fill_rect` and `draw_text` are required | `crates/frust-core/src/widget.rs` |
| Paint-assertion fakes — there is no shared one; a test module declares its own private fake (often named `RecordingScene`) | e.g. the test module of `crates/frust-core/src/widget.rs`, `crates/frust-widgets/src/icon.rs` |
| Smallest real paint impl: `IconWidget` (scaled path fill or strokes) | `crates/frust-widgets/src/icon.rs` |
| Animation-driven repaint: `LoadingIndicatorWidget` | `plugins/material/src/loading_indicator.rs` |
| Full custom canvas: the S1 bubble chart | `benchmarks/frust_bench/src/scenarios/s1_animation/chart.rs` |
| Custom widgets in an *app* (escape hatch) | `examples/huddle/src/ui/{fill_box,swipeable,sheet,toast}.rs`; see the `frust` dependency comment in `examples/huddle/Cargo.toml` |

The signatures you implement:

```rust
fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size;
fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene);
fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult;  // default: Ignored
fn semantics(&self, ctx: &mut SemanticsCtx);                                 // default: no-op
```

Layout is Flutter's model: constraints flow down, your chosen `Size` flows
up. Paint receives the `PaintScene` you met in chapter 1.

## The animation contract (learn it once, here)

`LoadingIndicatorWidget::paint` (in `plugins/material/src/loading_indicator.rs`)
calls a private `step(ctx.frame_time())`, which calls
`self.cycle_timer.advance(now)` on its `AnimationController`; unless the theme
sets `reduce_motion` (which freezes the animation), it ends by calling
`ctx.request_frame_paced()`, **not** the bare `request_frame()` — a
perpetually-looping morph is exactly the decorative case `request_frame_paced()`
exists for. That's the entire scheme:

- **No timers.** Time enters only as `PaintCtx::frame_time()` (shell-fed). A std
  `Instant::now()` panics on the browser tier, so the wasm clock gate rejects it
  (`docs/standards/instrumentation.md`).
- **Repaint is requested, not assumed:** `request_frame()`/`request_frame_paced()`
  bubble up as `PaintOutcome::needs_frame`, and the shell schedules exactly one
  more frame. Forget it and your animation freezes the moment input stops —
  try it below.
- **Bare vs. paced isn't just a naming choice.** `request_frame()` tags the
  request `TickClass::Transition` — always every-vsync, on both desktop and
  mobile. `request_frame_paced()` tags it `TickClass::CosmeticLoop`: if
  *every* frame-request this paint made is `CosmeticLoop` (no concurrent
  `Transition`, e.g. a scroll fling), the mobile frame gate may throttle the
  follow-up to the theme's `MotionScheme::cosmetic_loop_rate` instead of every
  vsync; desktop paces the same way via a delayed wake rather than a skip gate
  (chapter 3). A spinner that never stops is the textbook case for
  `_paced` — nobody notices if its redraw lands a few ms later.

## Experiments

### 2.1 — Break the S1 bubble chart, on purpose

`benchmarks/frust_bench/src/scenarios/s1_animation/chart.rs` is a physics
canvas painting a play-area-derived field of radial-gradient circles +
strokes + two text runs each, every frame. Warm up:

```bash
cd benchmarks/frust_bench && cargo run
```

Then edit `chart.rs` and re-run after each change:

1. Find the bubble fill and swap the radial gradient for a solid
   `Brush::Solid` — how does the FPS readout move? (You just measured
   gradient cost at the engine's strip fragment shader
   (`crates/frust-engine/shaders/strip.wgsl`), which evaluates paints per
   fragment from encoded paint records
   (`crates/frust-engine/src/gpu/paint_texture.rs`) —
   [14-engine-paints-images-filters.md](14-engine-paints-images-filters.md).)
2. Raise the bubble count: `bubble_count_for` in `physics.rs` derives it from the
   play area and clamps it to `BUBBLE_COUNT_CAP`. At what count does your machine drop below 60? Below 30?
3. Find where the widget requests the next frame and comment it out. The
   simulation freezes — until some other event (a button press) repaints. Explain why using the
   frame-loop vocabulary (chapter 3: dirty-driven desktop shell).

### 2.2 — Assert paint output with zero GPU

`PaintScene` has only two required methods (`fill_rect`, `draw_text`); every other
method defaults to a no-op. So a test declares a small private fake that overrides what
it asserts on. The test module in `crates/frust-core/src/widget.rs` has a
`RecordingScene` that pushes `(origin, size)` / `(origin, text)` tuples into `Vec`s, and
`crates/frust-widgets/src/icon.rs` has one that records `fill_path` and `stroke_path`
calls. Copy the shape for any `frust-widgets` widget: build it, `layout` it with tight
constraints, `paint` it into your fake, assert what got recorded. This is test tier T1
(`docs/TESTING.md`) and it runs in milliseconds.

### 2.3 — Write a widget from scratch

Huddle documents the exact pattern for app-local custom widgets — read the
escape-hatch comment above the `frust` dependency in `examples/huddle/Cargo.toml`, then
pick the smallest model: `examples/huddle/src/ui/fill_box.rs` (a rounded-rect
`View`/`Widget` pair in about 170 lines).

Build a `Sparkline` widget in `frust_bench` or huddle:

- `layout`: return `bc.constrain(Size::new(120.0, 32.0))`.
- `paint`: keep a `VecDeque<f64>` of the last N FPS samples (the S1 scenario
  already computes FPS — feed it through a prop), then `stroke_path` a
  `kurbo::BezPath` polyline through them.
- Bonus: animate new samples in with an `AnimationController` +
  `request_frame`, per the contract above.

You now know: constraints, sizing, path building, brushes, the repaint
contract — i.e., everything chapter 1's commands needed a producer for.

## What to notice before moving on

- `IconWidget::paint` (`crates/frust-widgets/src/icon.rs`) opens with the
  `Affine::scale`/centering math from design-box to laid-out size, then hands the
  scaled path to `fill_path`, `stroke_path` or `stroke_path_dashed`. Real widgets are
  mostly *geometry math*, not API ceremony.
- Nothing you wrote touched `frust-engine` or wgpu. Chapter 4 shows where
  your commands cross that line.
