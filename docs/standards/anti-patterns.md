# Anti-patterns

The BAD/GOOD pairs: process spawning, `wgpu` type leaks, design-system dependencies and printing
from a drive core.

Owning crates: `frust-drive`, `frust-cli`, `frust-render`, design-system crates

Read when: spawning a process, exposing a GPU type in a public API, writing a design-system crate
manifest, or printing from a build/run core.

## Anti-patterns

### Shelling out directly instead of through `ProcessRunner`

**BAD:**
```rust
let out = std::process::Command::new("rustc").arg("--version").output()?;
```
Untestable without invoking `rustc`; every caller re-implements spawn-failure handling.

**GOOD:**
```rust
fn validate(&self, ctx: &DoctorCtx) -> Validation {
    match ctx.runner.run("rustc", &["--version"]) { /* ... */ }
}
```
Every external tool invocation (`rustc`, `adb`, `xcrun`, `cargo ndk`, …) goes through
`ProcessRunner`, so `doctor`/`devices` logic tests via `FakeProcessRunner`.

### Leaking `wgpu` types outside `frust-render`/`frust-gpu`/`frust-engine`

**BAD:** a `frust-scene` or `frust-text` public function taking or returning a `wgpu::*` type.

**GOOD:** public APIs above `frust-render` speak only `kurbo`/`peniko`; this is what lets the GPU
backend be swapped later without touching widget or text code. **The one named exception:**
`frust-render::DetachedSurface` is a deliberate **opaque** escape valve — its only accessor,
`into_surface`, is crate-private, so the wrapped `wgpu::Surface` is never nameable outside
`frust-render`; follow it for any future crossing.

### Reaching into a design-system plugin's internals from a design-system crate

**BAD:** a `crates/frust-drive/templates/design-system/`-derived crate's `Cargo.toml` declaring a
dependency on `frust-glyph`/`frust-material`/`frust-cupertino` to reach one convenience symbol, or
depending on `frust-widgets`/`frust-core` directly instead of the facade.

**GOOD:** depend on `frust::authoring` only (`frust`, `default-features = false`), and file a gap
against `authoring` instead. `frust` carries no catalog cargo feature at all — the three built-ins
are ordinary sibling plugin crates ([PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)'s
Design-System Plugins). `design-system-sample`'s `cargo tree -e features -i frust -p sample-app`
gate (see [DEVELOPMENT.md](../DEVELOPMENT.md)) proves out-of-tree resolution realism.

### Printing directly from a `frust-drive` build/run core

**BAD:** a `println!`/`print!` inside `android_build`/`ios_build`/ `android_run`/`ios_run` — reaches
the caller's stdout unconditionally, garbling a TUI session's raw-mode terminal with raw pipeline
output.

**GOOD:** thread an `on_line: &mut dyn FnMut(&str)` sink through the core — the CLI prints it, the
TUI routes it into a session's log tab. `frust-drive/tests/print_free_cores.rs` (a source-scan test)
enforces this outside a small CLI-entry allowlist.
