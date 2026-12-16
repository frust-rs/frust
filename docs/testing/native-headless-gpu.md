# Native Headless GPU Rendering and the Runner

How the engine renders without X, the preflight and adapter pin, the run metadata, and the GPU
runner operations.

Owning crates: `frust-render` (`HeadlessRenderer`), `frust-gpu` (`HeadlessTarget`), `frust-engine`

Read when: setting up or debugging a T3 GPU run, selecting an adapter, or recording what a promoted
baseline needs.

## Native Headless GPU Rendering


### Why X Is Not Required

`frust-engine` renders with ordinary vertex/fragment render passes into a `RENDER_ATTACHMENT`
texture — no compute pass, no storage buffer/texture, by downlevel design rule. A native headless
test (`frust_gpu::HeadlessTarget`) creates a wgpu instance and adapter without a compatible surface,
renders to `Rgba8Unorm`, copies the texture into a map-readable buffer, removes row padding, and
optionally encodes a PNG. It never creates a `wgpu::Surface` or swapchain.

wgpu provides
[`InstanceDescriptor::new_without_display_handle_from_env`](https://docs.rs/wgpu/latest/wgpu/struct.InstanceDescriptor.html),
and an ordinary render pass into an offscreen texture does not require presentation machinery
either. A GPU, working kernel driver, Vulkan loader/ICD, and device-node permissions are required; a
monitor, desktop session, Xorg, and Xvfb are not.

### Preflight

Run these from the same Unix user and service environment that will execute the tests:

```bash
nvidia-smi
vulkaninfo --summary
test -r /dev/nvidia0
test -r /dev/dri/renderD128 || true
```

`vulkaninfo` printing `DISPLAY environment variable not set; skipping surface info` is expected.
Failure to enumerate the NVIDIA physical device is not.

On the current dual-GPU host, both the NVIDIA T400 and Intel UHD 770 are valid Vulkan adapters.
Golden runs must select one deliberately. The strongest Linux isolation is to expose only the NVIDIA
ICD:

```bash
env -u DISPLAY -u WAYLAND_DISPLAY \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/nvidia_icd.json \
  WGPU_BACKEND=vulkan \
  cargo test -p frust-render --test gpu_smoke -- --ignored --nocapture
```

NVIDIA PRIME offload is an alternative when the loader must retain all ICDs:

```bash
__NV_PRIME_RENDER_OFFLOAD=1 \
__VK_LAYER_NV_optimus=NVIDIA_only \
WGPU_BACKEND=vulkan \
cargo test -p frust-render --test gpu_smoke -- --ignored --nocapture
```

NVIDIA documents `__VK_LAYER_NV_optimus=NVIDIA_only` as the way to restrict a Vulkan application's
visible devices to NVIDIA GPUs in a PRIME configuration: [PRIME Render
Offload](https://download.nvidia.com/XFree86/Linux-x86_64/495.44/README/primerenderoffload.html).

`frust_render::HeadlessRenderer` (which `gpu_smoke` uses) and `EngineOracle` (which the goldens use)
both render into a `frust_gpu::HeadlessTarget`, and each resolves its adapter via
`wgpu::util::initialize_adapter_from_env_or_default` (`crates/frust-render/src/headless.rs`,
`crates/frust-testing/src/oracle_engine.rs`), so `WGPU_ADAPTER_NAME` works alongside
`WGPU_BACKEND`/`VK_DRIVER_FILES` — on this dual-GPU host, `WGPU_ADAPTER_NAME=T400` is the standard
pin. As a backstop, `FRUST_GOLDEN_EXPECT_ADAPTER` / `FRUST_GOLDEN_EXPECT_BACKEND` make a run fail
before rendering when the resolved adapter or backend differs from the expectation, so a golden can
never silently wear another adapter's label. ICD/layer isolation above remains available but is no
longer required.

### GPU Run Metadata

Every promoted GPU baseline and failing artifact must record:

- Git commit and dirty-state marker.
- Rust toolchain, target triple, and build profile.
- `frust-engine`/`frust-gpu`, wgpu, and image-decoder versions.
- GPU name, PCI ID, driver version, Vulkan API/driver IDs, and ICD path.
- Image dimensions and pixel format.
- Font bundle identity, locale, theme, scale factor, and animation time.
- Test name, golden schema version, and comparison thresholds.

Do not silently refresh baselines after a driver, wgpu, engine, shader, font, or color-space change.
Review that migration as an intentional visual change.

## Headless Runner Operations

The GPU runner should use a dedicated unprivileged service account with only the device/group
permissions it needs. Serialize T400 golden and emulator jobs initially: 4 GB of VRAM is sufficient
for these suites, but parallel emulator, engine, and benchmark jobs create avoidable memory and
scheduling noise.

Pin and record:

- OS/kernel and NVIDIA driver packages.
- Vulkan loader and NVIDIA ICD.
- Rust toolchain and Cargo lockfiles.
- Android command-line tools, emulator, platform-tools, NDK, and system image.
- AVD config/data seed and test font/assets.

Use bounded timeouts and guaranteed cleanup for emulator, ADB, Xorg/Xvfb, and test processes. Expose
ADB/emulator control ports only on localhost or a protected network. Treat promoted goldens and
their metadata as versioned test inputs.
