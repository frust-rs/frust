# frust-gpu Tests and Adapter Pins

The host-only and real-adapter test arms of `frust-gpu`, the external-pass suites and the downlevel
lints.

Owning crates: `frust-gpu`, `frust-render`

Read when: running `frust-gpu` or ExternalPass tests, pinning an adapter, or touching
`test_device_limits`.

## GPU Substrate (`frust-gpu`, `frust-engine`)

`frust-gpu` is the wgpu substrate under the frust-owned render engine (device/surface/ pipeline
lifecycle, pipeline cache, shader loading, resource pool/arena, encoder, headless testing). It
carries its own test/adapter-pin split, same shape as `frust-testing` above:

```bash
# Host-only arm, no GPU/environment needed:
cargo test -p frust-gpu

# Real-adapter arm, pinned runner (a multi-adapter host must pin explicitly, e.g. the
# reference Linux rig also enumerates an Intel iGPU alongside the discrete T400; on a Mac
# the pin is Metal's default adapter):
WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=T400 cargo test -p frust-gpu -- --ignored
```

`tests/warm_up.rs`'s driver-blob test needs `PIPELINE_CACHE`, i.e. Vulkan: on any other adapter
(Metal on a Mac) it prints one skip line and passes, and libtest captures that line, so add
`--nocapture` to see it (`cargo test -p frust-gpu --test
warm_up -- --ignored --test-threads=1 --nocapture`).

`tests/metal_surface_teardown.rs` (macOS) guards the Apple surface-configure rule: every configure
commits its Core Animation transaction, because wgpu's Metal configure enrols the layer in the
calling thread's implicit transaction and a thread with no run loop never commits it. Its
regression test, `configured_surface_layer_is_freed_on_run_loop_less_thread`, checks that a
configured surface's layer is freed on such a thread (it skips with a message when no Metal adapter
exists); `metal_surface_teardown_probe` is the ignored footprint probe (`cargo test -p frust-gpu
--test metal_surface_teardown -- --ignored --nocapture`).

`tests/device_identity.rs` (generation, loss latch, feature request) is another ignored arm: `cargo
test -p frust-gpu --test device_identity -- --ignored --test-threads=1`.

`frust-render`'s ExternalPass suites are ignored GPU arms too: `cargo test -p frust-render --test
external_pass --test headless_external_pass -- --ignored --test-threads=1` (`frust-testing`'s
`--test engine_external_pass` likewise; the app-crate probe `gpu_pass_headless` runs from
`examples/playground`).

Every device-suite fixture — this crate's own `--ignored` arm, `frust-engine`'s, and
`frust-testing`'s `EngineOracle::new` — requests its device limits through
`frust_gpu::test_device_limits(&adapter, &caps)`, the same derivation `create_device` uses for the
production device request (WebGL2 downlevel defaults on that profile, else the adapter's own
limits), never a bare `wgpu::Limits::default()`. This is what lets the seam suites run on the iOS
Simulator's 15-inter-stage-variable Apple2 adapter; see the iOS Simulator engine gate below.

`bytemuck` (`derive` feature) is a `[workspace.dependencies]` row for `frust-gpu`'s plain-old-data
GPU vertex/uniform types (`Pod`/`Zeroable`); `derive` is the only feature the workspace needs.

`crates/frust-gpu/src/lint.rs` plus `tests/downlevel_rules.rs` are downlevel (WebGL2/GLES3.0)
design-rule lints — a WGSL source scan for disallowed compute/storage/bit-intrinsic/
depth-textureLoad usage, plus pipeline-layout bounds and WebGL2 limits checks — that run inside
`cargo test -p frust-gpu`, i.e. the ordinary `cargo test --workspace` gate; they run against
`frust-engine`'s shipped `shaders/` directory (`strip.wgsl`, `filter.wgsl`, `blend.wgsl`, and the
rest) and are load-bearing today.
