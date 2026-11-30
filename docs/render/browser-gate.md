# WebGL Browser Gate

The headless-Chrome gate that renders the golden corpus through `frust-engine` on a WebGL2 adapter.

Owning crates: `frust-testing`, `frust-engine`

Read when: running or changing `wasm_goldens`, `wasm_binary_invariants` or the `webgl` feature.

## Instrumentation (render path)

**Browser gate** (`crates/frust-testing`'s non-default `webgl` feature; headless Chrome via
`wasm-bindgen-test-runner`/chromedriver): `tests/wasm_goldens.rs` renders every unit-corpus case
through `frust-engine` on a real `wgpu::Backend::Gl` adapter and holds each to the same
`vello_cpu` 0.2.0 bar the host engine gate uses, plus a pixel-exact check of the browser's own
`vello_cpu` arm against the committed `testing/goldens/cpu/` baseline;
`tests/wasm_binary_invariants.rs` covers the shipped module's own byte size. Both PASSED on the
Linux rig.

```bash
CHROMEDRIVER_REMOTE=http://localhost:9517 \
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test -p frust-testing --target wasm32-unknown-unknown \
    --features webgl --release --test wasm_goldens --test wasm_binary_invariants
```

Measured (`examples/web-spike/RESULTS.md` § 17.5, `?log=info` to exclude the probe's own
console-logging cost): a WebGL2 first frame of ~0.44-0.76s against ~0.11-0.27s on WebGPU on the same
rig, roughly 3-6x, spent in naga's WGSL→GLSL-ES translation and ANGLE shader compilation — both of
which a WebGPU build skips entirely; steady-state per-frame strip/submit cost is 0.6-1.4ms on both
backends, within ~1ms of each other.
