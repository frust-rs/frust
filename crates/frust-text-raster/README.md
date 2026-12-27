# frust-text-raster

`frust-text-raster` draws one styled string into RGBA pixels on the CPU. It uses Frust's own text layout (`frust-text`: font matching, fallback, shaping, wrapping) and needs no window, no GPU and no running app, so it works in a background thread, a command-line tool or a server.

```rust,no_run
use frust_text::{TextContext, TextStyle};
use frust_text_raster::{RasterizeOptions, rasterize};
use peniko::Color;

let mut cx = TextContext::new();
let style = TextStyle::new(32.0, Color::WHITE);
let options = RasterizeOptions::new().with_scale(2.0);
match rasterize(&mut cx, "Hello", &style, &options) {
    Ok(image) => println!("{} x {}, baseline {}", image.width, image.height, image.baseline),
    Err(err) => eprintln!("no image: {err}"),
}
```

## The image

- `rgba` is straight (not premultiplied) RGBA8, row by row from the top left. Fully transparent pixels are `(0, 0, 0, 0)`.
- The size is the text's box times `scale`, rounded up, grown on each side by the ink that leaves the box, plus `padding`. That ink is computed from the glyphs' outlines, not read from the pixels, so the image may be larger than what is drawn: a little as a rule, on a side up to 2 px plus a twelfth of an em for a variable font, and up to one em when `approximate_bounds` is set. `baseline` is the first line's baseline in pixels from the top; `origin_x` and `origin_y` are the top left corner of the text's box.
- **Width and alignment.** With a `max_width` the box is exactly that wide, even when every line is shorter; only a line that cannot be broken to fit (one long word) widens it. Without one it is as wide as the longest line. Lines are aligned across the box.
- **No parity with on-screen text.** The layout is the one a window uses, but the pixels are not promised to match the same text drawn on screen. The GPU engine hints glyphs on desktop-class GPUs and may round a glyph's horizontal position to a quarter pixel, and it draws a synthetic slant only when its switch for that is on (off by default); here glyphs are never hinted, lie at their exact position, and are always slanted, except in a font drawn through the system (`hvgl`, below), which gets neither a synthetic slant nor a synthetic bold. The blending and gamma of a window's surface are not reproduced either.
- **Ink outside the box.** A stacked accent, a synthetic slant or an overhanging glyph may cross the box's edge. The image grows to hold it, up to one em on each side; `clipped` says when ink may be missing. For a few kinds of glyph the size cannot be computed and the font's own bounding box stands in: `approximate_bounds` is then set, and ink that leaves that box may be cut off without `clipped`.
- **Limits.** `RasterizeOptions::max_pixels` limits the image's area (`DEFAULT_MAX_PIXELS` is 256 MB of pixels), and `MAX_WIDTH` and `MAX_HEIGHT` limit its sides whatever that option says. A larger image is refused with `RasterizeError::TooLarge` before any pixel is allocated. The image is held in memory once; the renderer needs a little more while it draws.
- **Not drawn.** Underlines and strike-throughs are not drawn. Glyphs of a face with nothing to draw are counted in `skipped_glyphs`, bitmap emoji fonts among them. A font with outlines only in an `hvgl` table, as some Apple system fonts for Chinese are, is drawn on Apple platforms through the system, when the system confirms the face, and is counted as skipped elsewhere. Registering a font that covers the script (`TextContext::register_fonts`) is still the way to get the same glyphs on every platform. `COLR` colour glyphs are drawn.
- **Hinting.** Glyphs are never hinted, on any platform, so the output does not depend on the platform's hinting policy.
- **Reproducibility.** For the same text, options and fonts, the size, `origin_x`, `origin_y`, `baseline`, `clipped`, `approximate_bounds` and `skipped_glyphs` are the same on every CPU. The pixels are drawn with the CPU's best vector instructions, and a colour channel may differ by one level. Do not compare images from different machines byte for byte.
- **Fonts.** A face that cannot be parsed is skipped and counted. The glyphs inside a face that does parse are not checked: a corrupt outline or corrupt `COLR` data can **panic** inside the glyph renderer, and a font built to be malicious can also make drawing **hang** or use a great deal of time and memory. The on-screen renderer reads fonts through the same library and is exposed in the same way. `rasterize` runs on the caller's thread and has no timeout. Register only fonts you trust.

- Website: https://frust.dev
- Repository: https://github.com/frust-rs/frust

## License

Licensed under either of Apache License, Version 2.0 (`LICENSE-APACHE`) or MIT license (`LICENSE-MIT`) at your option (SPDX: `MIT OR Apache-2.0`).
