# Limitations: Text rasteriser

Text drawn into an image on the CPU: `frust::text::rasterize`, the facade feature `text-raster`.

### `text-rasterize-no-onscreen-parity` — a rasterised image is not pixel-identical to the same text on screen

**Observed**: the layout is the one a window uses, but the glyphs are drawn by different code. The engine hints glyphs on desktop-class GPUs, may round a cached glyph's horizontal position to a quarter pixel, and draws a synthetic slant only when its switch for that is on (off by default); the rasteriser never hints, draws every glyph where it lies and always draws the slant. The blending and gamma of a window's surface are not reproduced either.

**Applies to**: every platform.

**Workaround**: do not lay a rasterised image over live text and expect the edges to meet. For both to match, show the rasterised image in the preview too.

**Why accepted**: the function exists to make a picture without a GPU, a window or a running app. Reproducing a device's own hinting and surface would make its output depend on the device.

**Trigger for removal**: none planned; it would need the engine and the rasteriser to share one hinting, positioning and blending path.

**Evidence**: `crates/frust-text-raster/src/lib.rs` (*No parity with on-screen text*; `draw_run` calls `hint(false)`); `engine-text-hinting-policy`.

### `text-rasterize-no-bitmap-emoji` — bitmap colour glyphs are left out of the image and counted

**Observed**: a run whose face has a `CBDT` or `sbix` table and no `COLR` table is not drawn. Every glyph of that run is added to `RasterizedText::skipped_glyphs`, and its place in the image stays empty. A `COLR` face is drawn in colour. `vello_cpu`'s `png` feature, which decodes bitmap glyphs, is off.

**Applies to**: every platform where the resolved emoji face has only bitmaps.

**Workaround**: read `skipped_glyphs` when the text may hold emoji. Register a `COLR` emoji font and name its family in the style.

**Why accepted**: drawing nothing and saying so is safer than a silent gap, and the feature would add an image decoder to the glyph path for fonts the app does not control.

**Trigger for removal**: the rasteriser decodes bitmap strikes, by enabling `png` or through a route of its own.

**Evidence**: `drawable_units_per_em` in `crates/frust-text-raster/src/lib.rs`; its tests `bitmap_color_glyphs_are_counted_as_skipped` and `colr_glyphs_draw_in_color`; the `vello_cpu_oracle` row in the root `Cargo.toml`.

### `text-rasterize-no-decorations` — underline and line-through are not drawn

**Observed**: a `TextStyle` with an underline or a line-through draws its glyphs without the line. Nothing in the result reports it.

**Applies to**: every platform.

**Workaround**: lay the text out with the same style and width through `TextContext::layout`, take `TextLayout::decoration_rects`, scale and pad the rectangles as the image was, and fill them in the pixels.

**Why accepted**: the layout reports decorations as rectangles, never as glyph runs, and the rasteriser draws glyph runs only.

**Trigger for removal**: `rasterize` fills the layout's decoration rectangles.

**Evidence**: the crate docs of `crates/frust-text-raster/src/lib.rs` (*What the pixels are*); `rasterize` reads `to_scene_runs` only.

### `text-rasterize-max-size` — an image is at most 65,408 px wide and 65,532 px tall

**Observed**: a larger image returns `RasterizeError::TooLarge` with the size it would have had. The limits were measured for `vello_cpu` 0.2.0: from 65,409 px wide a release build paints wrong pixels and reports nothing, and from 65,533 px it panics. An image inside the limits can still take many gigabytes (65,408 x 65,532 px is about 17 GB). A failed allocation returns `TooLarge` too, but a system that overcommits memory may end the process instead.

**Applies to**: every platform.

**Workaround**: lower `scale`, set a `max_width`, or split the text and draw the pieces one by one.

**Why accepted**: `vello_cpu` takes 16-bit image sides, and a refusal is better than wrong pixels.

**Trigger for removal**: a `vello_cpu` bump that lifts the bounds. Measure both limits again on every bump of that pin.

**Evidence**: `MAX_WIDTH` and `MAX_HEIGHT` in `crates/frust-text-raster/src/lib.rs`; its tests `the_size_limits_are_exact`, `an_oversized_image_is_refused` and `the_widest_image_still_holds_its_last_glyph`.

### `text-rasterize-corrupt-glyph-panics` — a corrupt glyph inside a font that parses can panic

**Observed**: a face that does not parse, has no `head` table or has zero units per em is skipped and counted. The outlines inside a face that does parse are not checked: `glifo`, the glyph renderer, can panic on a corrupt one. In a build with `panic = "abort"` that ends the app.

**Applies to**: every platform; only fonts the app registers from outside its own bundle are a realistic source.

**Workaround**: register only font files you trust.

**Why accepted**: checking each glyph first would need `skrifa` as a direct runtime dependency, which the pin policy forbids ([version-pins.md](../render/version-pins.md)).

**Trigger for removal**: `glifo` returns an error for an outline it cannot read.

**Evidence**: `drawable_units_per_em` and the crate docs (*Fonts that cannot be drawn*) in `crates/frust-text-raster/src/lib.rs`; its tests `unparsable_font_data_is_skipped` and `a_registered_font_with_a_broken_head_does_not_panic`.

### `text-rasterize-cpu-pixel-variance` — pixels may differ by one level between CPUs

**Observed**: `vello_cpu` runs at the best SIMD level the CPU has. In one experiment a phone (OnePlus 9, Snapdragon 888, Neon) and an x86 Linux desktop at its detected level gave byte-identical output for twelve test images; the same desktop held at its baseline level differed from the phone in three of them, by one colour level in at most 8 bytes of about 2 MB. Scalar and AVX2 output on one desktop matched for the five golden images.

**Applies to**: every platform; only code that compares or hashes images from different machines.

**Workaround**: compare with a tolerance of one level, and do not use a hash of the pixels as an identity across machines.

**Why accepted**: one level cannot be seen, and a fixed baseline level would slow every image down.

**Trigger for removal**: `vello_cpu` guarantees the same output at every SIMD level.

**Evidence**: `draw_runs` (`Level::try_detect`) in `crates/frust-text-raster/src/lib.rs`; the tolerance in `crates/frust-text-raster/tests/goldens.rs`; the comparison above, measured 2026-12-25.
