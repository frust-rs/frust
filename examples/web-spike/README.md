# web-spike

A throwaway spike for the web shell's first phase: does the render-engine graph build and render in
a browser, and what does it cost? **Read [`RESULTS.md`](RESULTS.md) first.** This file is a map into
it, not a substitute for it.

Not a shipping example: a standalone workspace (own `[workspace]` root, own `Cargo.lock`), excluded
from the root workspace graph via the root `Cargo.toml`'s `[workspace]` `exclude` list, so its
wasm32-only probe never resolves into the native workspace's lockfile, the same shape as
`examples/huddle`. `examples/web-gallery` is the app built on what this spike proved.

## What this spike has proven

| Question | Answer | RESULTS.md |
|---|---|---|
| Does the frust render-engine graph (`frust-scene`, `frust-text`, `frust-gpu`, `frust-engine`, `frust-render`) compile for `wasm32-unknown-unknown`? | Yes, with `frust-gpu`'s `fragile-send-sync-non-atomic-wasm` `wgpu` feature. No RUSTFLAGS, `--cfg` or other feature is needed for the graph itself. | § 8, § 9 |
| Does `frust-engine` render correctly in a real browser, on WebGPU and on WebGL2? | WebGPU: yes, shapes and shaped text. WebGL2: shapes yes, text no, as first measured: every glyph painted as a solid opaque box (see below). | § 1 to § 11 |
| Does a `frust_reactive` signal write wake exactly one repaint through a real `wasm32` `ReactiveRuntime`, with zero input events involved? | Yes, proven with the continuous redraw loop gated off so the signal path is the only possible cause. | § 15 |
| `.wasm` size (debug, release, `wasm-opt`), first-frame time and single-threaded strip and warm-up cost, per backend. Evidence only, no verdict. | Release + `wasm-opt`: 5.44 MiB raw, 1.93 MiB gzipped. First frame: WebGPU 113 ms median, WebGL2 2236 ms median, mostly this probe's own `Debug` logging (see below). Steady-state strip and submit cost: 0.6 to 1.4 ms on both backends. | § 16 |
| Why does WebGL2 paint every glyph as a solid box, and where does its bring-up time go? | `wgpu-hal` 30.0.1's GLES backend picks a texture's GL target from the texture descriptor alone, so a one-layer atlas array binds as `GL_TEXTURE_2D` under a `sampler2DArray` and reads GLES' incomplete-texture value `(0,0,0,1)`: a solid box for a glyph, an opaque black rect for an image (from wgpu 31 the engine states the view dimension, so the one-layer case is correct). About 1.5 to 1.8 s of the 2.1 s bring-up was this probe's own `Debug` console sink printing naga's trace. | § 17 |

**The WebGL2 text defect, and where it stands.** The first browser run named the wrong suspect, the
strip shader's `alphas_texture` `textureLoad`. The follow-up diagnosis (RESULTS.md § 17)
exonerates that read (naga's GLSL-ES lowering of it is correct) and finds the real cause in
`wgpu-hal`'s GLES backend (`src/gles/mod.rs:513`): `frust-engine`'s atlas array, a `D2` texture
with one array layer, is bound as `GL_TEXTURE_2D` while the shader samples a `sampler2DArray`, so
the sampler's texture is incomplete. A floor of two array layers makes wgpu-hal choose
`GL_TEXTURE_2D_ARRAY`, and WebGL2 then rendered text, images, gradients, blur and layers like WebGPU
(`screenshots/w0-07-webgl-paints-fixed.png`). That floor was the engine's
workaround until wgpu-hal honoured the view dimension; from wgpu 31 `atlas_texture_descriptor` in
`crates/frust-engine/src/gpu/atlas.rs` states `D2Array` itself and the floor is gone. RESULTS.md
records the state as measured before it landed.

**A correction to the bring-up headline.** The WebGL2 arm's roughly 2.1 s bring-up is mostly this
probe's own doing: at the default `Debug` log level, `console_log` prints naga's roughly 8,900-line
typifier trace across the wasm/JS boundary (the WebGPU backend never runs naga, so its console is 29
lines). Re-running the same build with `?log=info` drops WebGL2's first frame from about 2.2 to
2.6 s to about 0.44 to 0.76 s against WebGPU's 0.11 to 0.27 s, roughly 3 to 6 times, not 20 times.
What remains is naga's WGSL to GLSL translation plus ANGLE's shader compile and link, once at
bring-up; steady-state strip and submit cost is within about 1 ms of WebGPU's on both arms.
RESULTS.md § 17.5 has the tables and supersedes § 16.2 and § 16.3's WebGL2 rows.

## Running the probe

Native, render-less compile check only:

```sh
cd examples/web-spike
cargo check
```

Wasm32 compile check (no browser, no server):

```sh
cargo check --target wasm32-unknown-unknown
```

Full browser build and serve (debug or release; RESULTS.md § 16.1 explains why a
release build uses this crate's own `[profile.release]`, which applies
automatically):

```sh
cargo build --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg --out-name web_spike \
  target/wasm32-unknown-unknown/release/web-spike.wasm
./serve.sh 8931
```

`--out-name web_spike` is required, not cosmetic — see RESULTS.md § 2 for
why. Then open the page (or drive it with WebDriver: RESULTS.md § 2, § 6 and § 16.2 document the
chromedriver recipe used, headed on `DISPLAY=:20`; headless WebGPU canvas readback was blank on
that rig, § 4):

```
http://localhost:8931/?arm=webgpu                # WebGPU (default)
http://localhost:8931/?arm=webgl                 # WebGL2 (forced GL backend)
http://localhost:8931/?arm=webgpu&signal=timer   # signal->repaint proof, either arm
http://localhost:8931/?arm=webgl&probe=paints    # adds gradient, blurred rrect, layer, image
http://localhost:8931/?arm=webgl&log=info        # same build, naga's Debug trace silenced
```

`?probe=paints` and `?log=info` are off by default, so a plain `?arm=` run still
renders the frame the first browser run screenshotted and the size run timed. `?probe=paints`
adds the four commands that reach the strip shader's *other* texture bindings
(`encoded_paints_texture`, `gradient_texture`, `layer_input_texture` and — via
an ordinary image draw — the same `atlas_texture_array` a glyph reads), which
is what separated "the glyph path is broken" from "every texture binding is
broken". `?log=info` is the measurement control described above.

The naga GLSL-ES lowering inspector (RESULTS.md § 17.2) is a native cargo example and needs no
browser:

```sh
cargo run --example lower_strip -- fs_main   # or: -- vs_main
```

Optionally, run `wasm-opt` on the `wasm-bindgen` output afterward: **after** `wasm-bindgen`, never
before, and with the proposals named rather than `--all-features`. A bare `-O` refuses to parse this
toolchain's output (RESULTS.md § 16.1). Since binaryen 131, `--all-features` makes the optimizer
emit an import kind no browser instantiates, while still exiting 0 (the sizes in RESULTS.md were
measured on binaryen 130, where the two produce the same module). The named list is
`WASM_OPT_FEATURES` in `crates/frust-drive/src/web_build/mod.rs`:

```sh
wasm-opt -O \
  --enable-bulk-memory --enable-bulk-memory-opt \
  --enable-nontrapping-float-to-int --enable-sign-ext \
  --enable-mutable-globals --enable-multivalue --enable-reference-types \
  -o pkg/web_spike_bg.opt.wasm pkg/web_spike_bg.wasm
```

## `pkg/` is generated and gitignored

`.gitignore` (this directory) ignores `pkg/` — the `wasm-bindgen --target
web` output above. Never commit it; regenerate it with the commands above
whenever you need it.

## `Cargo.lock`

Committed, following the `examples/huddle` precedent (`git ls-files
examples/huddle/Cargo.lock` shows it tracked there too): a standalone
workspace's lockfile is part of its own reproducible build, not the root
workspace's.

## Files

| File | Purpose |
|---|---|
| `Cargo.toml` | Standalone workspace manifest: five engine-graph path deps, `kurbo`/`peniko`, the `wasm32`-gated browser rows (winit, wasm-bindgen, wgpu, web-sys and others), the `frust-reactive`/`reactive_graph` rows, and this crate's own `[profile.release]` (RESULTS.md § 16.1 explains why a standalone workspace needs its own copy of the root's release-profile flags). |
| `src/main.rs` | The probe. A target-independent scene and compile half, plus a `wasm32`-only `web` module: canvas, winit loop, backend-restricted context, retrying bring-up, frame loop, logging, the `?signal=timer` proof mode, the `performance.now()` timing instrumentation (`timing:` log lines), the `?probe=paints` scene, the `?log=info` control and the five-stage bring-up breakdown. |
| `index.html` | Host page. One page serves every arm and mode via `?arm=`, `?signal=`, `?probe=` and `?log=`; carries the `<pre id="log">` evidence mirror every `timing:`, `frame N` and `verdict:` line is mirrored into. |
| `serve.sh` | `python3 -m http.server` on 127.0.0.1, free high port or an explicit one. `.wasm` is served as `application/wasm`. |
| `examples/lower_strip.rs` | A native, dev-only naga inspector: lowers `frust-engine`'s `strip.wgsl` to GLSL ES 3.00 with the options `wgpu-hal`'s GLES backend uses, so RESULTS.md § 17.2 quotes the real lowered source. A cargo example on a `[dev-dependencies]` `naga`, so the shipped `.wasm` is byte-identical with and without it. |
| `screenshots/` | The PNGs RESULTS.md cites (§ 1, § 15, § 17.3, § 17.4). The size and timing run added none: it is a log and console-transcript measurement. |
| `RESULTS.md` | Full findings: the compile-probe flags table, the render and text findings with the browser-driving recipe, the signal-wake proof, the size and timing tables, and the WebGL2 glyph diagnosis, its fix and the corrected bring-up breakdown. |
| `Cargo.lock` | Committed, per the `examples/huddle` precedent above. |
| `pkg/` | `wasm-bindgen` output. Generated and gitignored. |
