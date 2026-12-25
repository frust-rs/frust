# Text to an Image: `frust::text_raster::rasterize`

Draws one styled string into RGBA pixels on the CPU, with no window, no GPU and no running app: for
an app that puts text into a picture it builds or exports.

Owning crates: `frust-text-raster` (the facade re-exports it as `frust::text_raster`, behind the
non-default cargo feature `text-raster`)

Read when: drawing text into an image, changing `frust-text-raster`, or bumping `vello_cpu`.

## Data Flow

`rasterize(&mut TextContext, &str, &TextStyle, &RasterizeOptions)` runs five steps on the calling
thread:

1. **Layout.** `TextContext::layout` matches fonts, shapes and wraps, as it does for a window.
2. **Glyph runs.** `TextLayout::to_scene_runs` gives the same `GlyphRun`s a window's scene holds. A
   face that cannot be drawn is found here, and its glyphs are counted instead of drawn.
   `drop_costly_glyphs` then removes the glyphs over the work budget (see Fonts).
3. **Size.** `ink_bounds` computes a box around all the ink from the points of the outlines, and the
   image grows from the text's box to hold it (see Ink and padding).
4. **CPU fill.** `vello_cpu` fills the outlines into the transparent image, once. A run's variation
   coordinates, synthetic bold and synthetic slant are drawn; hinting is always off.
5. **Un-premultiply.** `vello_cpu` writes premultiplied pixels; they become straight alpha in place.

The layout is shared with the window, but the pixels are not promised to match on-screen text: see
[the limitation](../limitations/text-rasterize.md). In a translucent colour, glyphs that overlap
(joined Arabic letters do) are darker where they meet.

**Between CPUs.** For the same text, options and fonts, `width`, `height`, `origin_x`, `origin_y`,
`baseline`, `clipped`, `approximate_bounds` and `skipped_glyphs` are the same on every CPU, so a
caller can align by them. A colour channel may differ by one level, so compare the pixels of
different machines with a tolerance. `vello_cpu` draws with the best SIMD level the CPU has, and
those levels round differently. A fixed level is not an option: `fearless_simd` has no scalar level
on arm64 unless a cargo feature of its own is on.

## Key Types

`RasterizedText`:

| Field | Unit and meaning |
|-------|------------------|
| `width`, `height` | Pixels, ink outside the box and padding included |
| `rgba` | Straight RGBA8, row by row from the top left, `width * height * 4` bytes; a fully transparent pixel is all zeros |
| `baseline` | The first line's baseline, in pixels from the top of the image |
| `origin_x`, `origin_y` | The top left corner of the text's box in the image: the padding plus the room for ink that leaves the box on that side |
| `clipped` | Ink reaches past the image, so some may be missing (see Ink and padding) |
| `approximate_bounds` | A face's own box stood in for a glyph that cannot be measured, so ink may be cut off without `clipped` (see Ink and padding) |
| `skipped_glyphs` | Glyphs left out because their face cannot be drawn, or because one alone is over the work budget (see Fonts). A character no font covers is not counted: it is drawn as the missing-glyph box. Nor is a glyph that is only a bitmap in a face with outlines, or that `COLR` lacks in a face without: it draws nothing |

`RasterizeOptions`:

| Field | Default | Meaning |
|-------|---------|---------|
| `max_width` | `None` | Wrap width in the style's own units, before `scale` |
| `scale` | `1.0` | Pixels per layout unit; finite and above zero, else `InvalidScale` |
| `padding` | `0` | Transparent pixels on every side, added after `scale` |
| `max_pixels` | `DEFAULT_MAX_PIXELS` | The most pixels the image may have (see Limits) |

`RasterizeError` is `Empty` (no text, or whitespace only), `TooLarge` (see Limits) or
`InvalidScale`.

**Width rule.** With a `max_width` the text's box is `max_width * scale` pixels wide, rounded up,
even when every line is shorter; a line that cannot be broken (one long word) widens it. The style's
alignment is kept across that width. Without a `max_width` the box is as wide as the longest line,
and alignment only moves the shorter lines of a text with hard line breaks.

**Ink and padding.** Ink can leave the box: an accent stacked over a capital, a tight line height, a
synthetic slant, an overhanging glyph. The image grows on that side to hold it, and `padding` is
added outside it. The room for such ink is one em on each side, or less when the limits below leave
less; ink that reaches past it and the padding sets `clipped`. To place the image over a layout, put
`origin_x`, `origin_y` at the box's corner.

The ink is computed in plain `f64` from the outlines, never read back from the pixels: whether the
faintest edge pixel rounds to zero depends on the CPU. The computed box holds the ink and may be
larger, so rows or columns at an edge can be empty. The tests allow 2 px plus a twelfth of an em on
a side, the room a variable font needs; a stand-in box can add up to one em:

- `glyf`, `CFF ` and `CFF2` outlines are measured point by point, plus a margin of one font unit and
  1/32 px. In a variable `glyf` face a whole outline gets the largest movement of any of its points.
- Synthetic bold adds the most a sharp corner can grow, four times the growth of a straight edge.
- A `COLR` glyph uses its clip box or its layers' outlines.
- **Stand-in box.** The face's own box from `head` stands in for a glyph that is not measured: any
  glyph of a face with `VARC`, a composite placed by matching points, a version 1 `COLR` glyph
  without a clip box, one whose clip box varies (its default is held too), and an outline that does
  not parse. A paint can move or scale a shape out of that box, and the box itself can be wrong, so
  ink may be lost without `clipped`: `approximate_bounds` is set instead. For such a font, add
  `padding` or draw with a larger `line_height`.

## Fonts

Whether a run is drawn depends on the tables of the face the layout chose:

| Face | Result |
|------|--------|
| Outlines (`glyf`, `CFF ` or `CFF2`), with or without bitmaps beside them | Outlines drawn |
| `COLR` | Drawn in colour |
| `sbix` that does not ask for its outlines to be drawn (Apple Color Emoji), no `COLR` | Counted |
| Only bitmaps (`CBDT`, `EBDT`) | Counted |
| Outlines only in `hvgl` | Counted |
| Does not parse, or has no usable `head` | Counted |

**Chinese and Japanese on Apple platforms.** Some Apple system fonts keep their outlines in
`hvgl`, which the CPU renderer cannot read. Text that falls back to one is not drawn: its place
stays empty and its glyphs are in `skipped_glyphs`. Which system font answers differs by platform
and version (observed results: [gate-records.md](gate-records.md)). To be sure, register a font
that covers the scripts (`TextContext::register_fonts`) and name its family in the style.

**The work budget.** Composites, `CFF` subroutines and `COLR` paints can nest, each level using the
next one twice, so a few hundred bytes of font data can keep the glyph renderer busy for hours. The
work of each distinct glyph is counted first, without drawing it: components, points, deltas,
charstring bytes, paints and `VARC` conditions. One over `WORK_BUDGET` (about a million units; the
largest glyph of the fonts in this repository takes 3,836) is never given to `vello_cpu`. Only that
glyph is left out and counted in `skipped_glyphs`; the rest of its run is drawn. The count uses no
clock, so every machine skips the same glyphs.

Broken data does not end the count early. The font reader under `glifo` draws a shape without its
deltas when they are bad, and tries some paints again after an error, so the count goes on past
whatever it cannot read and may come out higher than the real work. A glyph whose work cannot be
told is left out too: `VARC` conditions nested more than 32 deep, and a `VARC` component that sets
its own coordinates over variable `CFF2` outlines. When bumping `glifo` or `read-fonts`, compare
`Reader` and `CffReader` with the new reader's walks.

The glyphs inside a face that parses are not checked for damage, and a corrupt one can still panic:
register only font files you trust.

## Threading

`rasterize` blocks until the image is done, so call it on a worker (`frust::spawn_blocking`), not in
`build` or an event handler. It takes `&mut TextContext`, so each thread owns its own context.
Creating one per job works; a worker that draws many strings should keep its context, which caches
shaping and font fallback. `spawn_blocking` panics on the web, which has no worker threads.

Fonts registered by the app are recorded for the whole process: a context built after the
registration resolves them, on any thread. A context that is already running picks up later ones
with `TextContext::sync_app_fonts`.

## Limits

`rasterize` refuses a larger image with `TooLarge`, before any pixel is allocated:

- **Area:** `RasterizeOptions::max_pixels`, by default `DEFAULT_MAX_PIXELS` (64 million pixels,
  256 MB of RGBA). Raise it only for a size the device can hold: a phone may let the allocation
  succeed and then end the app.
- **Peak memory:** the image is held once, so 4 bytes for each of its pixels (4 x `max_pixels` at
  most), plus the renderer's working memory: 8 to 33 % more in the measured cases.
- **Sides:** `MAX_WIDTH` and `MAX_HEIGHT`, which no option raises. Both were measured for
  `vello_cpu` 0.2.0: one pixel wider and it paints wrong pixels, one pixel taller and it panics.
  Measure them again on every bump of that pin.

Dated device results and measured costs are in [gate-records.md](gate-records.md).

What is not drawn, and the other accepted gaps, are in
[limitations/text-rasterize.md](../limitations/text-rasterize.md).

## Example

Enable the feature in the app:

```toml
frust = { package = "frust-ui", version = "0.6", features = ["text-raster"] }
```

`frust::text_raster` also re-exports `TextContext`, `TextStyle` and `Color`, so one `use` is enough;
the other style types (family, weight, alignment) are in `frust::authoring::text`.

```rust
use frust::text_raster::{
    Color, RasterizeError, RasterizeOptions, RasterizedText, TextContext, TextStyle, rasterize,
};
use frust::{
    Component, Get, Image, ImageSource, RwSignal, Set, View, button, column, spawn_blocking,
    spawn_local_scoped, text,
};

struct CaptionPage;

struct CaptionState {
    status: RwSignal<String>,
    image: RwSignal<Option<ImageSource>>,
}

impl Component for CaptionPage {
    type State = CaptionState;

    fn init(&self) -> CaptionState {
        CaptionState {
            status: RwSignal::new("Nothing drawn yet.".to_string()),
            image: RwSignal::new(None),
        }
    }

    fn build(&self, state: &mut CaptionState) -> impl View<CaptionState> {
        let page = column()
            .child(button("Draw", |state: &mut CaptionState| {
                Self::start(state.status, state.image);
            }))
            .child(text(state.status.get()));
        match state.image.get() {
            Some(source) => page.child(Image(source).label("Caption")),
            None => page,
        }
    }
}

impl CaptionPage {
    /// Starts the job; the result lands in the signals, on the UI thread.
    fn start(status: RwSignal<String>, image: RwSignal<Option<ImageSource>>) {
        status.set("Drawing".to_string());
        spawn_local_scoped(async move {
            match spawn_blocking(|| Self::caption("Xin chào")).await {
                Ok(Ok(drawn)) => {
                    status.set(format!("{} x {} px", drawn.width, drawn.height));
                    let source = ImageSource::from_rgba8(drawn.rgba, drawn.width, drawn.height);
                    image.set(Some(source));
                }
                Ok(Err(error)) => status.set(error.to_string()),
                Err(error) => status.set(error.to_string()),
            }
        });
    }

    /// Runs on the worker, which owns its own `TextContext`.
    fn caption(words: &str) -> Result<RasterizedText, RasterizeError> {
        let mut cx = TextContext::new();
        let style = TextStyle::new(32.0, Color::BLACK);
        let options = RasterizeOptions::new().with_scale(2.0);
        rasterize(&mut cx, words, &style, &options)
    }
}
```

The playground's Images page has the same shape in its *Rasterise* group.

## Tests

`cargo test -p frust-text-raster` runs the unit tests and the golden images in
`crates/frust-text-raster/tests/goldens/` (Latin, Vietnamese, Han, Thai, Arabic). The goldens are
compared with a tolerance, because pixels may differ by one level between CPUs; their sizes and
baselines are compared exactly. The unit tests draw the same scripts at every SIMD level of the
machine, at several sizes, and hold the computed box to the ink that is drawn. No font in the
repository has `CFF2` outlines, so that box is not tested for one.
`every_machine_computes_the_same_sizes_and_positions` compares each size and position with the
numbers in `FIGURES`; CI also runs it on arm64 macOS. Two goldens are in
mid-tone colours, one translucent, so an error in the un-premultiply step shows. To regenerate them
after an intended change, run
`UPDATE_GOLDENS=1 cargo test -p frust-text-raster --test goldens` and look at every PNG.
