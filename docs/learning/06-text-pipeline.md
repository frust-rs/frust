# Lab 6 — Text: String → Glyphs (`frust-text`)

**Concept:** Text is the pipeline's side road: a string is *shaped* (font
matching through frust's own font oracle, ligatures and bidi through
`parley_engine`), *line-broken* to a width by frust's own line layout, then
flattened into the positioned `GlyphRun`s you met in chapter 1. Frust's one
big trick here is a cache boundary: shaping is width-independent and
expensive; line-breaking is width-dependent and cheap — so they're split,
and only the cheap half re-runs when your window resizes.

## Where it lives (all under `crates/frust-text/src/` unless noted)

| Thing | File |
|---|---|
| `TextContext::layout(text, style, max_width)` — the entry | `context.rs` |
| Font oracle — per-cluster OS fallback, one backend per OS (`apple.rs`, `fontconfig.rs`, `dwrite.rs`, `android.rs`, `web.rs`) | `oracle/mod.rs` |
| The shaping call: `ShapeContext::shape(oracle, text, style)` → width-independent `Shaped`, via `parley_engine` | `shape/mod.rs` |
| Shape caches — a bounded LRU (`DEFAULT_CAPACITY`, 128 entries) keyed `ShapeKey` (text + style, **no width**), one for laid-out text (`LayoutCache`) and one for bare `Shaped` | `shape_cache.rs` |
| `ShapeCacheStats { shapes, line_breaks, hits, evictions }`, read through `TextContext::shape_cache_stats` | `shape_cache.rs`, `context.rs` |
| Line breaking over the shaped atoms (greedy), then `reorder`, `align`, truncation | `layout/break.rs`, `layout/reorder.rs`, `layout/align.rs`, `layout/truncate.rs` |
| `TextLayout::to_scene_runs(origin)` — conversion to `GlyphRun`s; the origin rides the run's `transform` | `layout/mod.rs` |
| Layout → `frust_scene::GlyphRun` coordinate contract | `convert.rs` |
| `GlyphRun` → `glifo` lowering inside the engine | `crates/frust-engine/src/text/mod.rs` (`lower_glyph_run`) |
| `TextEditor` (frust's own editing engine for `TextInput`/IME, over the same layout; no `PlainEditor`) | `editor/mod.rs` (+ `cursor.rs`, `selection.rs`, `compose.rs`) |
| Where render meets text: GlyphRun compilation into strips + glyph atlas | `crates/frust-engine/src/compile/mod.rs` (`compile_glyph_run`) |
| A widget using all of it: `Text`  | `crates/frust-widgets/src/text.rs` |

The purity rule holds here too: no `parley_engine` or `fontique` type is in `frust-text`'s public
API (see the `lib.rs` exports); inside the crate only `shape/` names `parley_engine` or `fontique`
(the font oracle replaced fontique's backends and mentions it only in comments). Widgets see
`TextStyle` in, `GlyphRun` out.

## Experiments

### 6.1 — Shape text with no GPU, no window

`crates/frust-text/tests/emoji.rs` (`emoji_cluster_engages_fallback_font_with_real_glyphs`) is a
complete standalone pipeline run: `TextContext::new()` → `layout(..)` → `to_scene_runs(origin)` →
assertions on glyph IDs and advances. (It needs a host emoji font; off macOS it prints a `SKIPPED`
line without one.)

```bash
cargo test -p frust-text -- --nocapture
```

Copy it into a scratch test and poke: shape `"fi"` vs `"f\u{200B}i"` (does
the ligature split?), a mixed Arabic/Latin string (watch run count jump),
`letter_spacing` changes. Print `run.glyphs` — those `(id, x, y)` triples
are exactly what chapter 1's `Command::GlyphRun` will carry.

### 6.2 — Catch the shape cache working

The design claim: resizing a window re-runs **line-breaking only**, never
re-shaping. Verify it instead of believing it. The shell does not expose its `TextContext`, so
use a scratch test, `crates/frust-text/tests/cache_probe.rs` (delete it afterwards):

```rust
use frust_text::{TextContext, TextStyle};
use peniko::Color;

#[test]
fn cache_probe() {
    let mut cx = TextContext::new();
    let style = TextStyle::new(16.0, Color::BLACK);
    let text = "Hello from Frust, the pure Rust mobile UI toolkit";
    for width in [200.0, 180.0, 160.0, 160.0] {
        let _ = cx.layout(text, &style, Some(width));
        println!("{width}: {:?}", cx.shape_cache_stats());
    }
    let _ = cx.layout("a different string", &style, Some(160.0));
    println!("new text: {:?}", cx.shape_cache_stats());
}
```

Run `cargo test -p frust-text --test cache_probe -- --nocapture`. Predict the counters first:

- `shapes` is 1 after the first call and stays 1 through the width changes;
- `line_breaks` climbs by one with every new width;
- the repeated `160.0` is a full reuse: `hits` climbs, nothing else moves;
- the different string is a new key, so `shapes` climbs.

If you only do one experiment in this chapter, do this one — it's the cache boundary made visible
in a few counters. (`same_text_two_widths_shapes_once` in `context.rs` pins the same claim.)

### 6.3 — From glyphs to pixels

Read `compile_glyph_run` in `crates/frust-engine/src/compile/mod.rs`. Its `route:
Option<RunRoute>` argument has exactly two variants (`RunRoute` in
`crates/frust-engine/src/text/atlas_policy.rs`): `RunRoute::Atlas(AtlasRun)` or
`RunRoute::Outline(OutlineReason)`. The route is decided once per run, per frame, by
`classify_runs` in the collect phase, and re-tested by `admit_run` when the run is drawn
(`take_run_route` calls it); the re-test can only narrow an Atlas route to Outline, never the
reverse. On an Atlas route, glyphs sample the glyph atlas, but a glyph the atlas had no room for
still draws as an outline — so the pixel path differs per glyph (the `AtlasPass` that
`AtlasPolicy::build` returns counts them in `unrasterizable` and `no_room`), not one route per run
for every glyph. A bitmap-first face (colour emoji strikes) and an `hvgl`-only face never reach
glifo at all; see [`15-engine-text.md`](15-engine-text.md) idea 1 for them and for the route
narrowing at draw time. An outline run does not leave the CPU as bare outlines and positions for
the GPU to rasterize — glifo drives `EngineGlyphSink`
(`crates/frust-engine/src/text/backend.rs`), which itself rasterizes it into strips through the
compiler's own `StripGenerator`, the same machinery every other draw goes through. (A `COLR` face
is classified `ColorFont` and never reaches the atlas; see `crates/frust-engine/tests/atlas_churn.rs`'s
`a_colour_face_never_reaches_the_atlas_and_its_glyphs_still_draw` test. Colour glyphs draw as
outlines via `crates/frust-engine/src/text/color.rs`'s layer recombination.)

### 6.4 — One theme-contract gotcha worth meeting early

`Text` bakes its resolved glyph *color* into the shaped layout at **layout**
time; paint just replays the brush (`docs/architecture/data-flow.md`, Theme delivery).
That only stays correct because `RenderRoot::set_theme` forces
`ChangeFlags::LAYOUT`. Test your understanding: toggle
light/dark while huddle runs. Why would text color lag one frame if
`set_theme` marked only `PAINT`? (Chapter 7's Android layout-skip is the
context where this contract earns its keep.)

## What to notice before moving on

- `TextEditor` (`editor/mod.rs`) is the same shaping and line-layout pipeline plus edit ops and
  IME state-sync — read it when you touch `TextInput`, not before.
- Shaping cost is why S6 ("text shaping stress") exists in the benchmark
  suite — chapter 8 lets you measure what you just learned.

## Chapter 15 — Where GlyphRun enters the engine

The layout pipeline outputs positioned `GlyphRun`s; [`15-engine-text.md`](15-engine-text.md) follows a `GlyphRun` through compilation and rendering in the strip pipeline.
