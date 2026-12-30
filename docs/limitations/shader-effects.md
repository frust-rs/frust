# Limitations: Shader effects

Fragment shaders drawn with `shader_view`, `draw_shader` and `draw_shader_with`: a program shared by several draws, headless rendering and the first-frame warning.

### `shader-program-shared-values` — draws that share a `ShaderProgram` show one set of time and values per frame

**Observed**: when one `ShaderProgram` (or clones of it) is drawn more than once in a frame, every draw shows the `time` and `params` of the first quad that is rendered, in painter order. The values of the later draws are not used, and nothing is logged. A zero-size quad and a clipped one count as rendered. So does an off-screen one, because the window renderer never calls `ShaderQuadPass::set_frame_target_extent`: a view scrolled out of sight can decide what a visible one shows.

**Applies to**: every platform; several `shader_view`s on one program, and `draw_shader` or `draw_shader_with` called more than once with it.

**Workaround**: make one `ShaderProgram` (`ShaderProgram::new`) for each view that needs its own time or values, and keep each in retained state. Each program compiles once.

**Why accepted**: a program renders once per frame into one target, and the compiler finds that target from the program's id alone. A target for each draw would need a key both halves agree on, and one render pass for each draw.

**Trigger for removal**: the pre-pass renders a target for each set of values, or for each draw.

**Evidence**: `crates/frust-engine/src/effects/shader_quad.rs` (module docs, "One target per program per frame"; `frame_demands`).

### `shader-quads-not-drawn-headless` — a headless render draws no shader, and the CPU oracle draws a dark placeholder

**Observed**: `HeadlessRenderer` never runs the shader pre-pass, so a shader quad has no rendered target and draws nothing: what is behind it shows, or the base colour. The CPU oracle in `frust-testing` has no GPU to run the shader, so it fills the quad's rectangle with an opaque dark colour and counts it in `SkipReport::shader_quads`; a widget snapshot records that count in its manifest entry.

**Applies to**: `HeadlessRenderer` renders, golden cases and widget snapshots of a screen that holds a shader. A window draws the shader.

**Workaround**: check the recorded `Command::ShaderQuad` (program, `time`, `params`) in a test, and check the picture itself in a window.

**Why accepted**: not built for the headless renderer; the CPU oracle cannot run WGSL.

**Trigger for removal**: `HeadlessRenderer` runs `ShaderQuadPass::prepare` before it encodes the scene. The CPU oracle's placeholder stays.

**Evidence**: `crates/frust-render/src/headless.rs` (`render_inner` records external passes and then the scene, with no `ShaderQuadPass`); `crates/frust-testing/src/oracle_cpu.rs` (`SHADER_PLACEHOLDER`, `SkipReport`); `crates/frust-testing/src/snapshot.rs` (*Fidelity is reported, never silent*, `skip_labels`). Read from the code.

### `shader-quad-first-frame-warning` — "ShaderQuad draws nothing" is logged once for a healthy shader, and a later real miss is then silent

**Observed**: the first frame that draws a shader logs `ShaderQuad draws nothing: fragment program N has no rendered target` although the frame is drawn correctly. The window renderer plans the frame before it acquires the surface texture, and the shader pre-pass that registers the program's target runs after that, so the plan finds no target and warns. The registration then drops the plan, and the frame is planned again with the target in place. The warning is limited to one per process, so it is spent on this frame and a later quad that really has no target is not reported by it.

**Applies to**: a shader drawn on a window's main surface, on every platform.

**Workaround**: ignore this message when the shader is visible. For a shader that does not show, look for `shader program N failed to compile`, a separate warning.

**Why accepted**: the frame on screen is right; only the log misleads.

**Trigger for removal**: the warning is raised when the frame is recorded, not when it is planned, or a program's first plan is exempt from it.

**Evidence**: `crates/frust-engine/src/compile/mod.rs` (`note_shader_quad_unrendered`, `SHADER_QUAD_SKIP_WARNING`); `crates/frust-render/src/renderer.rs` (`encode` plans through `plan_engine_frame`; `submit` calls `shader_quads.prepare`, then `encode_prepared_traced`); `crates/frust-engine/src/renderer.rs` (`bind_texture_with` drops a held plan when the registration changes). Read from the code.
