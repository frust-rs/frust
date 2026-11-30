# Golden Classes

The independent golden baseline classes, how CPU and engine output are held together, and the text
and filter families.

Owning crates: `frust-testing`, `frust-engine`, `frust-text`; baselines under `testing/goldens/`

Read when: adding a golden class, reading a class name in a failure, or widening a case tolerance.

## Golden Image Policy

### Golden Classes

Store independent baselines for:

- `cpu/`: deterministic `vello_cpu` 0.2.0 reference images — the committed, baseline-required class
  (`testing/goldens/cpu/`), and the P1 reference every `engine-`-prefixed class below is held
  against.
- `engine-vulkan-nvidia-t400/`: the T400 rig's engine class — base-corpus baselines promoted since
  Phase 4; the filter sub-family remains recording-only there pending review
  ([RENDER_DEVELOPMENT.md](../RENDER_DEVELOPMENT.md) § Golden / Oracle Tests). One reviewed adapter
  table (`crates/frust-testing/src/oracle_engine.rs`'s `ENGINE_CLASSES`) routes to this class and
  `engine-metal-macos/` below; an adapter with no reviewed entry lands in the non-promotable
  `engine-unclassified` staging class — it renders and probes every ignored run but records nothing
  to compare against.
- `engine-metal-macos/`: the Mac M4 rig's engine class — baselines promoted across the
  unit/widget/page/text corpus and, since the p6-d1 verification round, the filter family too.
- Phase 3 cases `unit-clip-path-star`, `unit-clip-path-concave` and `unit-backdrop-blur` have
  `cpu/`, `engine-metal-macos/` and `engine-vulkan-nvidia-t400/` baselines. The backdrop case
  compares with the clip rim eroded (the CPU oracle blurs its own canvas, exact for device σ <= 2).
  `wasm_goldens.rs` carries no row for these three yet — drift deferred, not fixed here.
- Stroke-style and fill-rule cases `unit-stroke-caps-joins` (caps, joins, miter limit) and
  `unit-fill-even-odd` have `cpu/`, `engine-metal-macos/` and `engine-vulkan-nvidia-t400/` baselines
  (the CPU oracle renders both); each engine class matches `cpu/` at 0 px.
- No independent `engine-webgl2-*` golden class exists, but the arm is covered:
  `crates/frust-testing`'s non-default `webgl` feature (`tests/wasm_goldens.rs`,
  `tests/wasm_binary_invariants.rs`) runs the unit corpus through `frust-engine` on a real
  `wgpu::Backend::Gl` adapter via `wasm-bindgen-test` in headless Chrome (chromedriver) — run recipe
  in [RENDER_DEVELOPMENT.md](../RENDER_DEVELOPMENT.md)'s `FRUST_ENGINE_DOWNLEVEL` row. It compares
  against the existing `cpu/` class above rather than owning one of its own: each baseline is
  `include_bytes!`'d straight from `testing/goldens/cpu/` (no filesystem in a browser), held to the
  same P1 bar `engine-vulkan-nvidia-t400/`/`engine-metal-macos/` are. The one residual upstream
  constraint is wgpu-hal's GLES binding of a one-layer array texture as plain 2D, hence the
  two-layer atlas floor.
- `android-emulator-api36-host/`: composed Android screenshots using host GPU.
- `android-emulator-api36-swiftshader/`: diagnostic software-GPU screenshots.
- Physical-device families only when a stable, owned device is part of the release fleet; never
  pretend one device represents every Android GPU/OEM.

CPU and GPU output are not required to be byte-identical — by how much is measured, not guessed.
`crates/frust-testing/tests/engine_goldens.rs` is the engine's primary correctness gate: every
corpus case the engine can draw is rendered by `EngineOracle` and held against TWO references, both
hard — `vello_cpu` 0.2.0 (P1) and the engine's own committed golden class above. Engine vs.
`vello_cpu` is near-exact (both rasterize the same geometry through the same `vello_common` 0.2.0
strip generator at the same flattening tolerance, only the fill differs): the bar is each case's own
tolerance (corpus default channel 2, alpha 2, zero mismatched pixels for most cases), widened only
through a reviewed `ESCALATIONS` row naming the measured number and the reason the disagreement is
two correct rasterizers rather than one wrong one — the threshold lives on the named test, never an
ad hoc retry path. That comparison is made in premultiplied space: straightening divides by the
pixel's own alpha, which amplifies a 1-level difference by up to 255× at hairline/dash coverage — a
diff there measures the conversion's information loss, not the rasterizers.
`testing/goldens/CALIBRATION.md` (the classic-vs-`vello_cpu` divergence band a prior phase measured
to size that tolerance) is history — its own recipe (`tests/calibration.rs`) was deleted alongside
the classic (vello) oracle it measured against.

Text has its own corpus family (`crates/frust-testing/src/corpus/text.rs`: Latin mixed sizes, RTL
Arabic joining, CJK, stacked combining marks, COLRv1 emoji, a gradient-brushed run, a clipped run,
and a `no_ref` 10k-glyph layout case) and its own font policy: every case shapes only against the
bundled subsets in `testing/fonts/` (Noto subsets; provenance in `testing/fonts/LICENSES.md`), and
the `foreign_font_runs` byte-identity gate fails any case whose codepoints leak to host-font
fallback — extend a subset rather than widening a case's text. Text is also the family where the two
arms legitimately diverge most: the engine hints on desktop-class adapters
(`SceneCompiler::for_caps`) while the `vello_cpu` reference oracle never hints, so the text cases
carry per-case `ESCALATIONS` rows whose measured numbers document a hinted-vs-unhinted edge shift,
not a rasterizer disagreement (see `engine-text-hinting-policy` in `docs/LIMITATIONS.md`).

Filters have their own family too, in a deliberately different shape
(`crates/frust-testing/src/corpus/filters.rs`): `frust-scene` carries no filter command (the scene
seam is a later plan), so `filter-blur-{2,8,32}`, `filter-drop-shadow` and `filter-blur-clipped`
are **engine-only** `FilterCase`s — the engine arm drives `push_filter_layer` and the filter
pipeline directly, and the reference arm is a real `vello_cpu` 0.2.0 render through its own
filter-capable `push_layer`, committed to the `cpu` class after visual inspection. Per-case
tolerances are measured and documented in `engine_goldens.rs` (decimation-pyramid rounding at large
sigma; AA at rounded corners under `filter-blur-clipped`); `filter-blur-oversized` is a host refusal
test, not a rendered case.

Native offscreen and Android screenshots are never cross-compared: Android adds density, platform
fonts, surface composition, system bars, color management, and potentially a different Vulkan
implementation.

The committed corpus lives in plain git (no LFS) under a budget enforced by `cargo test -p
frust-testing --test corpus_budget`: 8 MB total, 64 KB per PNG (`testing/goldens/README.md`).
