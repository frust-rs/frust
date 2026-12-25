# Limitations: Text rasteriser

Text drawn into an image on the CPU: `frust::text_raster::rasterize`, the facade feature `text-raster`.

### `text-rasterize-no-onscreen-parity` — a rasterised image is not pixel-identical to the same text on screen

**Observed**: the layout is the one a window uses, but the glyphs are drawn by different code. The engine hints glyphs on desktop-class GPUs, may round a cached glyph's horizontal position to a quarter pixel, and draws a synthetic slant only when its switch for that is on (off by default); the rasteriser never hints, draws every glyph where it lies and always draws the slant. The blending and gamma of a window's surface are not reproduced either.

**Applies to**: every platform.

**Workaround**: do not lay a rasterised image over live text and expect the edges to meet. For both to match, show the rasterised image in the preview too.

**Why accepted**: the function exists to make a picture without a GPU, a window or a running app. Reproducing a device's own hinting and surface would make its output depend on the device.

**Trigger for removal**: none planned; it would need the engine and the rasteriser to share one hinting, positioning and blending path.

**Evidence**: `crates/frust-text-raster/src/lib.rs` (`draw_run` calls `hint(false)`); `engine-text-hinting-policy`.

### `text-rasterize-no-bitmap-emoji` — bitmap colour glyphs are left out of the image and counted

**Observed**: a run is not drawn when its face draws from bitmaps first and has no `COLR` table: `CBDT` or `EBDT` strikes and no outlines, or an `sbix` table that does not ask for its outlines to be drawn, as in Apple Color Emoji. Every glyph of that run is added to `RasterizedText::skipped_glyphs`, and its place in the image stays empty. A `COLR` face is drawn in colour. A face with outlines that also has some bitmaps draws its outlines; a glyph in it that is only a bitmap is left out and not counted. `vello_cpu`'s `png` feature, which decodes bitmap glyphs, is off.

**Applies to**: every platform where the resolved emoji face has only bitmaps.

**Workaround**: read `skipped_glyphs` when the text may hold emoji. Register a `COLR` emoji font and name its family in the style.

**Why accepted**: drawing nothing and saying so is safer than a silent gap, and the feature would add an image decoder to the glyph path for fonts the app does not control.

**Trigger for removal**: the rasteriser decodes bitmap strikes, by enabling `png` or through a route of its own.

**Evidence**: `has_drawable_glyphs` in `crates/frust-text-raster/src/lib.rs`; its tests `bitmap_color_glyphs_are_counted_as_skipped`, `a_face_is_drawn_by_the_tables_it_has` and `colr_glyphs_draw_in_color`; the `vello_cpu_oracle` row in the root `Cargo.toml`.

### `text-rasterize-no-hvgl-faces` — some Apple system Han fonts are not drawn, so register a font for Chinese and Japanese

**Observed**: a run whose face has its outlines only in an `hvgl` table is not drawn. Every glyph of that run is added to `RasterizedText::skipped_glyphs`, and its place in the image stays empty. Some Apple system Han fonts (PingFang) are such faces, so Chinese and Japanese text that falls back to one cannot be drawn yet. Which system font answers differs by platform and version: on macOS 27.2.1 Chinese in the system font came out empty, and on an iPhone 13 mini with iOS 27.3 the system font drew it (2026-12-25). The same text in a window is drawn, because the engine asks CoreText for the outlines.

**Applies to**: iOS and macOS, where the system font that answers is such a face.

**Workaround**: register a font that covers the scripts with `TextContext::register_fonts` and name its family in the style. Read `skipped_glyphs` when the text may hold Chinese or Japanese.

**Why accepted**: `glifo`, the glyph renderer, cannot read `hvgl` and draws nothing without saying so; the count makes the gap visible. Reading the outlines through CoreText is separate work.

**Trigger for removal**: the rasteriser draws `hvgl` faces through CoreText.

**Evidence**: `has_drawable_glyphs` in `crates/frust-text-raster/src/lib.rs`; its tests `a_face_is_drawn_by_the_tables_it_has` and `text_of_only_skipped_glyphs_is_a_transparent_image`; the module docs of `crates/frust-engine/src/text/hvgl/mod.rs`.

### `text-rasterize-no-decorations` — underline and line-through are not drawn

**Observed**: a `TextStyle` with an underline or a line-through draws its glyphs without the line. Nothing in the result reports it.

**Applies to**: every platform.

**Workaround**: lay the text out with the same style and width through `TextContext::layout`, take `TextLayout::decoration_rects`, scale the rectangles as the image was, move them by `origin_x` and `origin_y`, and fill them in the pixels.

**Why accepted**: the layout reports decorations as rectangles, never as glyph runs, and the rasteriser draws glyph runs only.

**Trigger for removal**: `rasterize` fills the layout's decoration rectangles.

**Evidence**: the crate docs of `crates/frust-text-raster/src/lib.rs`; `rasterize` reads `to_scene_runs` only.

### `text-rasterize-max-size` — an image has at most 64 million pixels by default, and its sides are limited

**Observed**: a larger image returns `RasterizeError::TooLarge` with the size it would have had. `RasterizeOptions::max_pixels` limits the area and defaults to `DEFAULT_MAX_PIXELS` (256 MB of RGBA). `MAX_WIDTH` and `MAX_HEIGHT` limit the sides and cannot be raised: they were measured for `vello_cpu` 0.2.0, which paints wrong pixels one pixel past the first and panics one pixel past the second. Near a limit there is less room for ink outside the text's box, and `RasterizedText::clipped` says when some may be missing.

**Applies to**: every platform.

**Workaround**: lower `scale`, set a `max_width`, or split the text and draw the pieces one by one. Raise `max_pixels` only for a size the device can hold: a system that overcommits memory may end the process instead of failing the allocation.

**Why accepted**: `vello_cpu` takes 16-bit image sides, and a refusal is better than wrong pixels or an app the system ends for its memory use.

**Trigger for removal**: a `vello_cpu` bump that lifts the side limits. Measure both again on every bump of that pin. The area limit stays, as an option.

**Evidence**: `image_size` and `Canvas::new` in `crates/frust-text-raster/src/lib.rs`; its tests `the_size_limits_are_exact`, `the_pixel_budget_refuses_sides_that_are_each_legal`, `raising_the_pixel_budget_admits_the_image` and `the_widest_image_still_holds_its_last_glyph`.

### `text-rasterize-corrupt-glyph-panics` — a corrupt glyph inside a font that parses can panic

**Observed**: a face that does not parse, has no `head` table or has zero units per em is skipped and counted. So is a glyph that would take far more work to draw than any real one (`WORK_BUDGET`), which could otherwise keep the renderer busy for hours; this holds when its tables are corrupt too, because the count goes on past what it cannot read. A `VARC` glyph with a component that sets its own coordinates over variable `CFF2` outlines is skipped as well, since its work cannot be told. The glyphs inside a face that does parse are not checked for damage: `glifo`, the glyph renderer, can still panic on a corrupt outline, on one with more than 65,535 points in all its components, and on corrupt `COLR` data. In a build with `panic = "abort"` that ends the app.

**Applies to**: every platform; only fonts the app registers from outside its own bundle are a realistic source.

**Workaround**: register only font files you trust.

**Why accepted**: the crate walks each glyph with `read-fonts` to measure it and to count its work, but `glifo` draws through `skrifa`, whose checks are its own. To know that a glyph will not panic, the crate would have to repeat them all and follow every change to them, or take `skrifa` as a direct runtime dependency, which the pin policy forbids ([version-pins.md](../render/version-pins.md)).

**Trigger for removal**: `glifo` returns an error for an outline or a `COLR` glyph it cannot read.

**Evidence**: `drawable_face`, `drop_costly_glyphs` and the crate docs (*Fonts that cannot be drawn*) in `crates/frust-text-raster/src/lib.rs`; its tests `unparsable_font_data_is_skipped`, `a_registered_font_with_a_broken_head_does_not_panic`, `a_glyph_that_would_take_hours_is_skipped_and_the_rest_is_drawn` and `bad_deltas_before_a_costly_part_do_not_hide_it`.

### `text-rasterize-cpu-pixel-variance` — pixels may differ by one level between CPUs

**Observed**: `vello_cpu` runs at the best SIMD level the CPU has. In one experiment a phone (OnePlus 9, Snapdragon 888, Neon) and an x86 Linux desktop at its detected level gave byte-identical output for twelve test images; the same desktop held at its baseline level differed from the phone in three of them, by one colour level in at most 8 bytes of about 2 MB. Scalar and AVX2 output on one desktop matched for the five golden images. Only the pixels differ: the size, the origin, the baseline, `clipped` and `approximate_bounds` are computed from the outlines and are the same on every CPU.

**Applies to**: every platform; only code that compares or hashes images from different machines.

**Workaround**: compare with a tolerance of one level, and do not use a hash of the pixels as an identity across machines.

**Why accepted**: one level cannot be seen. Drawing at the scalar level would give every CPU the same pixels, but that level cannot be selected on arm64 with the features this workspace enables: `fearless_simd` 0.4.1 offers it there only with its feature `force_support_fallback`, which would need a dependency row of its own. Sizes and positions do not depend on the level.

**Trigger for removal**: `vello_cpu` guarantees the same output at every SIMD level, or offers its scalar level on every CPU.

**Evidence**: `rasterize` (`Level::try_detect`) in `crates/frust-text-raster/src/lib.rs`; its test `the_cpu_level_changes_no_size_and_no_position`; the tolerance in `crates/frust-text-raster/tests/goldens.rs`; the comparison above, measured 2026-12-25.
