# Golden Inputs, Comparison, Baseline Updates and Coverage Catalog

The inputs a golden case must pin, the comparison rules, how a baseline is promoted, and the visual
case catalog.

Owning crates: `frust-testing`, `frust-text` (bundled fonts), `testing/goldens/`, `testing/fonts/`

Read when: writing a golden case, promoting or updating a baseline, or choosing which visual states
to cover.

## Golden Image Policy

### Deterministic Inputs

A golden case must fix all inputs that can affect pixels:

- Viewport in logical and physical pixels and the scale factor.
- Light/dark theme, design language, accent, locale, text direction, and font scale.
- Animation/frame time; use explicit timestamps rather than wall clock.
- App state, random seed, data fixtures, image bytes, and network results.
- Pointer/focus/pressed/disabled/error/loading state.
- Safe-area and keyboard insets.
- Font files and fallback order.
- Base color and texture format.

Text golden portability is enforced, not assumed: `testing/fonts/` bundles five subsetted OFL/Apache
faces (Latin, Arabic, Thai, CJK, COLR emoji — provenance, subset commands, and checksums in
`testing/fonts/LICENSES.md`; the CBDT bitmap-strike emoji subset beside them is engine host tests
only, not in `test_fonts()`), `frust_testing::fonts::register_test_fonts` registers only those,
`frame::pin_type_scale` rewrites the theme's type scale onto the bundled family, and
`frame::foreign_font_runs` rejects any captured glyph run whose font bytes are not a bundled face.
Widget-internal text is therefore pinnable when its family comes from the theme's type scale — a
widget that resolves its family from `Theme::type_scale`, a `Text` or `TextInput` opted in with
`.themed_family(..)` / `.themed_mono_family()` — and not when the family is fixed in code rather
than taken from the theme (`TextStyle::default()`'s `FontFamily::SystemUi`, or a hardcoded stack).
Golden cases empty or avoid the string slots of the second kind and supply real text through view
slots or as plain page content instead; the corpus modules' docs
(`crates/frust-testing/src/corpus/page.rs`, `widget.rs`) record which slots, and why. Every
catalog's own chrome and controls opt in this way too — Material's app bar, navigation-bar labels
and dialog title/body; Cupertino's nav bar title, tab items and button; shadcn's buttons and card
title; and Glyph's tag label — and are still passed empty (or the widget avoided) only because their
committed baselines were captured that way, not because the family can't be pinned (tracked as an
open action item). Separately, font registration lands in a process-global list (`frust_text`'s
`TextContext::register_fonts`/`APP_FONTS`), so two `TextContext`s built at different points in the
same test process can drift once another test has registered fonts in between — lay both sides of a
layout comparison out through the same context.

### Comparison

Each comparison reports, at minimum:

- Mismatched-pixel count and percentage.
- Maximum and mean absolute channel error.
- Bounding box of changed pixels.
- Expected, actual, and amplified-diff PNG artifacts.

Use exact comparison for deliberately integer-aligned solid geometry on the same CPU backend. Use
reviewed, fixed tolerances for antialiased edges, text, gradients, and GPU output. Thresholds belong
to the golden class or named test, not an ad hoc retry path. A test must fail deterministically when
its threshold is exceeded.

### Baseline Updates

Baseline updates must be explicit, for example `UPDATE_GOLDENS=1`; normal test runs must never write
expected files. A baseline change is reviewed with its expected/actual/diff artifacts and a reason.
Store PNGs and compact metadata, not opaque driver caches. Never promote output from a machine that
failed the adapter/font/environment preflight.

Promoting a class on the Linux T400 (`testing/goldens/engine-vulkan-nvidia-t400`):

```
WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=T400 FRUST_GOLDEN_EXPECT_ADAPTER=T400 \
  UPDATE_GOLDENS=1 cargo test -p frust-testing --test engine_goldens -- --ignored --test-threads=1
```

`UPDATE_GOLDENS=1` writes every scoped case that passes the probes and the cross-arm comparison;
there is no per-case filter (a libtest name filter runs nothing). Review the new pairs, revert the
sidecar commit/timestamp churn on cases whose PNG is byte-identical, then re-run without
`UPDATE_GOLDENS`. Escalation rows name the measured number with no margin: `page-material-home` sits
on its red-channel edge, so any later drift is a real change to investigate, not a flake.
`testing/goldens/CALIBRATION.md` records the measurements.

## Coverage Catalog

The golden catalog should cover representative states without replacing semantic tests:

| Area | Required visual cases |
|---|---|
| Primitives | Solid/gradient fill, stroke, path, arc, rounded rect, clip, layer alpha, transform nesting, shadow |
| Text | Latin, RTL/bidi, CJK, combining marks, emoji/color emoji, wrapping, ellipsis, weights/styles, selection/composition |
| Images/icons | PNG/JPEG, fit modes, scaling, clipping, alpha, generated Material icons |
| Layout | Row/column flex, keyed reorder, padding/alignment, stack, constraints, overflow boundaries |
| Inputs | Rest/hover/pressed/focused/disabled/error for button, checkbox, radio, slider, switch, text input |
| Material | Navigation, app bar, cards, chips, dialogs, sheets, FAB/menu, lists, progress, toolbar/button groups |
| Cupertino | Navigation/tab bars, buttons, switch/slider, dialogs/sheets, glass opaque/translucent fallbacks |
| Navigation | Push/pop transitions, hero midpoint/endpoints, edge-swipe states, deep-linked destination |
| Scrolling | Initial/scrolled/overscroll/refresh/pagination states and clipped content |
| Insets/theme | Safe areas, keyboard inset, light/dark, Material/Cupertino, accent variations |
| External GPU pass | An app's own `ExternalPass` rendered through `frust::gpu::headless::HeadlessRenderer::render_with_passes`; the probe example is `examples/playground/tests/gpu_pass_headless.rs` (ignored, run from `examples/playground`). The playground's "GPU pass" section is the on-device gate vehicle (verified on a Pixel 4a, an iPhone 13 mini and a windowed macOS run) |
| App screens | Stable Huddle home/feed/thread/search/profile/settings states and loading/empty/error variants |

Interaction behavior (tap, drag, long press, multi-touch, settle) is covered by `Tester` tests, not
goldens; see [Headless interaction tests](tester-driver.md#headless-interaction-tests).

Animations should use a small set of meaningful fixed timestamps: start, midpoint,
threshold/crossover where relevant, and settled/end. Do not snapshot every frame.
