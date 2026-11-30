# GPU and Render-Engine Rules

The downlevel design rules that bind every change to `frust-gpu` and `frust-engine`.

Owning crates: `frust-gpu`, `frust-engine`, `frust-render`

Read when: adding a shader, a render pass, a present-side conversion or an error path on the frame
path.

## GPU / Render-Engine Rules


Downlevel design rules (E1-E18, `crates/frust-gpu/src/lint.rs`) bind `frust-gpu`/`frust-engine` —
the frust-owned strip pipeline `frust-render` always contains, not a cargo feature. Four bind every
change to either crate:

- **WGSL lives in a `.wgsl` file under `crates/frust-engine/shaders/`, reached via `include_str!` —
  never an inline string literal.** The downlevel lint (`frust_gpu::lint::lint_wgsl_dir`) only scans
  that directory; an inline shader string compiles but escapes the scan unseen.
- **No compute shaders, no storage buffers/textures, anywhere on the frame path (E1/E2).** The
  tier's whole downlevel posture assumes a WebGL2/GLES3.0 ceiling that offers neither — even a
  present-side format conversion (`frust-engine::gpu::present::UnpremultiplyPass`) is an ordinary
  `RENDER_ATTACHMENT` fragment write, never a compute dispatch.
- **Every draw pipeline blends and writes premultiplied alpha; convert only at present, never in a
  draw pass.** A pass emitting straight alpha belongs in `gpu::present` alone — converting anywhere
  else double-corrects a Metal `PostMultiplied` swapchain (`docs/LIMITATIONS.md`'s
  `engine-metal-postmultiplied-truth-bug`).
- **A render-path error returns `EngineError`; it never panics (E17).** Every module on the frame
  path — compile, schedule, cache, filters, the renderer itself — treats a refused frame as a value
  the caller skips cleanly, never an `unwrap`/`expect`/`panic!` (a source-scan test greps `cache/`,
  `compile/`, `filters/`, `gpu/`, `text/`, `schedule/`, and `renderer.rs` for it).
