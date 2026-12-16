# Golden and Oracle Tests, Filter Goldens and the iOS Simulator Gate

The `frust-testing` CPU-arm gate, the filter golden family and the iOS Simulator engine gate.

Owning crates: `frust-testing`, `frust-engine`

Read when: isolating the golden gate, adding a filter golden, or running the iOS Simulator engine
gate.

## Golden / Oracle Tests

`frust-testing`'s CPU-arm gate rides the standard `cargo test --workspace` chain in
[DEVELOPMENT.md](../DEVELOPMENT.md); the commands below isolate it and cover the GPU-gated arms:

```bash
# CPU arm only, no GPU/environment needed — includes tests/goldens.rs and
# tests/adversarial.rs, the unit/adversarial corpora's `cpu/`-class gate:
cargo test -p frust-testing

# material3-demo's own standalone page-golden gate (CPU arm, no GPU needed):
(cd examples/material3-demo && cargo test --test page_goldens)
```

The unit/adversarial corpora have no separate GPU arm of their own any more: `tests/goldens.rs` and
`tests/adversarial.rs` are entirely CPU-oracle gates (`cpu/`, baseline-required), and their GPU
coverage lives in `tests/engine_goldens.rs` above instead, over the engine's own `engine-`-prefixed
golden classes.

The filter golden family (`crates/frust-testing/src/corpus/filters.rs`'s `FilterCase`s, exercised by
`crates/frust-testing/tests/engine_goldens.rs`) is engine-only: `frust_scene` carries no filter
command, so a case is not a `CorpusCase` and is rendered directly on each arm rather than through
`EngineOracle`. The engine arm drives `push_filter_layer`/`Schedule`/`FilterResources` the same way
`frust-engine`'s own `tests/filters.rs` does; the CPU arm is a REAL `vello_cpu` 0.2.0 render through
`RenderContext::push_layer`'s own `filter` parameter, cropped to the layer's own device-space bounds
so the two arms compare pixel-for-pixel. `cpu`-class baselines are committed after visual
inspection; the pinned T400 rig's engine class is recording-only until a reviewed baseline is
promoted. Each case's measured engine-vs-`vello_cpu` tolerance is documented in `engine_goldens.rs`.

**iOS Simulator engine gate** (gate: `engine-p6-ios-simulator-renders`;
`crates/frust-testing/tests/ios_sim.rs`, `#![cfg(target_os = "ios")]`): the one automated proof that
the engine tier renders correct, non-black pixels on exactly the adapter vello classic was black on
by construction (the Simulator's Apple2 Metal feature set lacks `INDIRECT_EXECUTION`). Drives
`EngineRenderer` directly against the Simulator's own real adapter and compares seven unit-corpus
cases against the embedded `testing/goldens/cpu/` baseline (`include_bytes!`, not a filesystem read
— the Simulator process has no path back to this checkout); no new golden class. Its own device
request already uses the same `test_device_limits` derivation the GPU Substrate section above
describes, as do the seam suites, which also run on the Simulator with the same runner (`cargo
test --target aarch64-apple-ios-sim -p frust-engine --test scene_texture --test shader_quad` plus
`--test shared_encoder`, then `-p frust-gpu --test shared_encoder`, each with
`-- --include-ignored`). Run recipe:
[compile-and-manual-gates.md](../development/compile-and-manual-gates.md)'s Manual/gated tests.

`docs/TESTING.md` is the canonical golden-image/oracle/class runbook; the commands above are the
render-stack-specific reproduction recipes for the pins and knobs this spoke owns.
