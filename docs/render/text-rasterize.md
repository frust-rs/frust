# Text to an Image: `frust::text_raster::rasterize`

Draws one styled string into RGBA pixels on the CPU, with no window, no GPU and no running app: for
an app that puts text into a picture it builds or exports.

Owning crates: `frust-text-raster` (the facade re-exports it as `frust::text_raster`, behind the
non-default cargo feature `text-raster`)

Read when: drawing text into an image, changing `frust-text-raster`, or bumping `vello_cpu`.

## Data Flow

`rasterize(&mut TextContext, &str, &TextStyle, &RasterizeOptions)` runs four steps on the calling
thread:

1. **Layout.** `TextContext::layout` matches fonts, shapes and wraps, as it does for a window.
2. **Glyph runs.** `TextLayout::to_scene_runs` gives the same `GlyphRun`s a window's scene holds. A
   face that cannot be drawn is found here, and its glyphs are counted instead of drawn.
3. **CPU fill.** `vello_cpu` fills the outlines into transparent pixels, once, with a margin around
   the image. A run's variation coordinates, synthetic bold and synthetic slant are drawn; hinting
   is always off.
4. **Crop.** The ink found in the margin says how far the image must grow; the rest is cut away.
5. **Un-premultiply.** `vello_cpu` writes premultiplied pixels; they become straight alpha in place.

The layout is shared with the window, but the pixels are not promised to match on-screen text: see
[the limitation](../limitations/text-rasterize.md). A colour channel may also differ by one level
between CPUs, so compare images from different machines with a tolerance. In a translucent colour,
glyphs that overlap (joined Arabic letters do) are darker where they meet.

## Key Types

`RasterizedText`:

| Field | Unit and meaning |
|-------|------------------|
| `width`, `height` | Pixels, ink outside the box and padding included |
| `rgba` | Straight RGBA8, row by row from the top left, `width * height * 4` bytes; a fully transparent pixel is all zeros |
| `baseline` | The first line's baseline, in pixels from the top of the image |
| `origin_x`, `origin_y` | The top left corner of the text's box in the image: the padding plus the ink that leaves the box on that side |
| `clipped` | Ink reached the edge of the area drawn, so some may be missing (see Ink and padding) |
| `skipped_glyphs` | Glyphs left out because their face cannot be drawn (see Fonts). A character no font covers is not counted: it is drawn as the missing-glyph box |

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
less; ink that reaches the end of it sets `clipped`. To place the image over a layout, put
`origin_x`, `origin_y` at the box's corner.

## Fonts

The rule is per run, by the tables of the face the layout chose:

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
and version: Chinese came out empty on macOS 27.2.1 and was drawn on an iPhone 13 mini with
iOS 27.3. To be sure, register a font that covers the scripts (`TextContext::register_fonts`) and
name its family in the style.

The glyphs inside a face that parses are not checked, and a corrupt one can panic: register only
font files you trust.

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
  256 MB of RGBA). The pixels drawn, margin included, stay inside it. Raise it only for a size the
  device can hold: a phone may let the allocation succeed and then end the app.
- **Sides:** `MAX_WIDTH` and `MAX_HEIGHT`, which no option raises. Both were measured for
  `vello_cpu` 0.2.0: one pixel wider and it paints wrong pixels, one pixel taller and it panics.
  Measure them again on every bump of that pin.

What it cost in an experiment, one 160 px line at three widths:

| Image width | Raster time | Heap peak |
|-------------|------------:|----------:|
| 2,000 px | 0.5 ms | 3.3 MiB |
| 9,000 px | 2.9 ms | 15 MiB |
| 20,000 px | 7.2 ms | 33 MiB |

OnePlus 9 (Snapdragon 888, Android 15), release build, median of 15, measured 2026-12-25. The times
are the raster step alone, from an experiment that came before the crate: they are not a benchmark
of `rasterize`, which also lays out and un-premultiplies.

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
compared with a tolerance, because pixels may differ by one level between CPUs. Two of them are in
mid-tone colours, one translucent, so an error in the un-premultiply step shows. To regenerate them
after an intended change, run
`UPDATE_GOLDENS=1 cargo test -p frust-text-raster --test goldens` and look at every PNG.

## Device results

Android, 2026-12-25, OnePlus 9 (Android 15, API 35), playground debug build, Images page,
*Rasterise* group. The line drawn is Latin, Vietnamese, Cyrillic, Han, Thai and Arabic at 24 px,
scale 2, wrapped at 300 units.

- **Passed:** every script drew through the system's fallback fonts with no missing-glyph box, the
  Vietnamese and Thai marks in place and the Arabic joined. The status line read 608 x 134 px,
  baseline 48.0, 0 skipped glyphs.
- **Passed:** five presses took 85.0 ms (the first), then 36.7, 25.6, 27.2 and 21.9 ms. Each press
  builds a new `TextContext`; the time covers `rasterize` alone.
- **Passed:** no crash, ANR or StrictMode line in the log, and the process kept its id.
- **Not run:** a 160 px export-size line (the demo has no size control; a separate experiment drew
  160 px lines on this phone, see Limits). Drawing while the app is in the background: the app was
  sent Home in the same instant as a press and showed a fresh result on return, but a draw this
  short cannot be shown to have run after the app left the foreground. Japanese kana are not in the
  demo line.
