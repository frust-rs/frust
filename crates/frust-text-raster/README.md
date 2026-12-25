# frust-text-raster

`frust-text-raster` draws one styled string into RGBA pixels on the CPU. It uses Frust's own text layout (`frust-text`: font matching, fallback, shaping, wrapping) and needs no window, no GPU and no running app, so it works in a background thread, a command-line tool or a server.

```rust,no_run
use frust_text::{TextContext, TextStyle};
use frust_text_raster::{RasterizeOptions, rasterize};
use peniko::Color;

let mut cx = TextContext::new();
let style = TextStyle::new(32.0, Color::WHITE);
let options = RasterizeOptions::new().with_scale(2.0).with_padding(4);
match rasterize(&mut cx, "Hello", &style, &options) {
    Ok(image) => println!("{} x {}, baseline {}", image.width, image.height, image.baseline),
    Err(err) => eprintln!("no image: {err}"),
}
```

## The image

- `rgba` is straight (not premultiplied) RGBA8, row by row from the top left. Fully transparent pixels are `(0, 0, 0, 0)`.
- The size is the layout's size times `scale`, rounded up, plus `padding` on every side. `baseline` is the first line's baseline in pixels from the top.
- **Padding.** Ink can leave the layout box: a tall fallback face, a synthetic slant or an overhanging glyph may cross an edge, and what crosses it is cut off. Padding is 0 by default; give a few pixels when the edge matters.
- **Limits.** An image wider than 65,408 px or taller than 65,532 px is refused with `RasterizeError::TooLarge`.
- **Not drawn.** Underlines and strike-throughs are not drawn. Bitmap colour glyphs (a `CBDT` or `sbix` face with no `COLR` table) are not drawn either: they are counted in `skipped_glyphs`, so check it when the text may hold emoji. `COLR` colour glyphs are drawn.
- **Hinting.** Glyphs are never hinted, on any platform, so the output does not depend on the platform's hinting policy.
- **Reproducibility.** The rasterizer uses the CPU's best vector instructions, and a colour channel may differ by one level between CPUs. Do not compare images from different machines byte for byte.
- **Fonts.** A face that cannot be parsed is skipped and counted. The outlines inside a face that does parse are not validated: do not register font files from an untrusted source.

- Website: https://frust.dev
- Repository: https://github.com/frust-rs/frust

## License

Licensed under either of Apache License, Version 2.0 (`LICENSE-APACHE`) or MIT license (`LICENSE-MIT`) at your option (SPDX: `MIT OR Apache-2.0`).
