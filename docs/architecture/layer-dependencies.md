# Cross-Unit Layer Dependencies

The dependency rules that bind more than one unit: leaf crates, scene-layer purity, tooling
isolation, the facade/plugin boundary and the GPU-substrate boundary.

Owning crates: workspace-wide (`frust-core`, `frust-scene`, `frust-reactive`, `frust-paths`,
`frust-assets`, `frust-coretext`, `frust-text-raster`, `frust-gpu`, `frust-engine`,
`frust-hotpatch`, tooling crates)

Read when: adding or changing a crate dependency edge, or checking which side of a layer boundary a
crate sits on.

- **Scene-layer purity** — `frust-scene` and `frust-text` expose only `kurbo`/`peniko` types; `wgpu`
  is confined to `frust-render`/`frust-gpu`/`frust-engine`, `frust-testing`'s engine oracle and the
  facade's optional `gpu` seam below. No widget or core code depends on a GPU crate directly.
- **`frust-reactive` is a leaf** — depends only on `reactive_graph`, `any_spawner`, `futures`,
  `log`, `tokio`, `libc` (Android/Linux/Apple) and `wasm-bindgen-futures`/`js-sys`/`web-sys` (wasm);
  nothing in core, scene, render, or a shell may appear in its dependency graph.
- **`frust-core`'s one documented exception** — `frust-core` depends on `reactive_graph` directly
  (alongside `frust-scene`, `tree_arena`, `kurbo`, `peniko`, `accesskit`) rather than through the
  `frust-reactive` wrapper; this is the single sanctioned bypass of the reactive seam.
- **`frust-paths` leaf charter** — no `frust-*` dependencies; it takes `log`, plus `libc` (unix) or
  `windows-sys` (Windows) for the free-space query. Every shell and plugin that needs a data/cache
  directory calls into it rather than resolving paths itself (`frust-text`'s oracle cache is a
  consumer: a leaf-only edge, no cycle). The `frust` facade re-exports `data_dir`, `cache_dir`,
  `atomic_write`, `temp_dir` and `available_bytes` as `frust::paths`, the route apps take.
- **`frust-assets` leaf** — its only `frust-*` dependency is `frust-paths`; it also takes `log`, and
  `ndk`/`ndk-sys` on Android and the `wasm-bindgen` family on wasm32. Consumed by the `frust` facade
  (as `frust::assets`) and by `frust-shell-android`, which installs the asset manager.
- **`frust-coretext` leaf** — CoreText glyph outlines for `hvgl`-only fonts. No `frust-*`
  dependency; it takes `kurbo`, `peniko` and, on Apple targets, `objc2-core-foundation`,
  `objc2-core-graphics` and `objc2-core-text`. Consumed by `frust-engine` and `frust-text-raster`.
- **`frust-text-raster` leaf** — draws a styled string into pixels on the CPU. Its only `frust-*`
  dependencies are `frust-text`, `frust-scene` and `frust-coretext`; it also takes `vello_cpu`,
  `glifo`, `read-fonts`, `kurbo`, `peniko` and `thiserror`. It never depends on `wgpu`, `frust-gpu`,
  `frust-engine` or `frust-render`, so it runs with no GPU and no window. It is the only crate
  outside `frust-testing` that names `vello_cpu`. Its one consumer is the facade, through an
  optional edge behind the non-default `text-raster` feature (as `frust::text_raster`).
- **Tooling isolation** — `frust-cli`, `frust-drive`, `frust-tui`, `frust-mcp`, and `frust-dap`
  depend on NO framework crate EXCEPT the `frust-devtools-protocol` leaf (`serde`/`serde_json`
  only); otherwise they only shell out to `cargo`/platform toolchains. `frust-mcp` is a fourth
  tooling front-end under this rule (an MCP server for AI agents, not `frust-devtools` — never a
  dev-dependency on it either); `frust-dap` is not a fifth front-end of its own — it is a
  launch-orchestration DAP *library* with no process entry point, embedded exclusively by
  `frust-tui`. Tooling MAY depend on the `frust-mcp` tooling crate itself — `frust-tui`'s dependency
  set is `frust-drive` + `frust-devtools-protocol` + `frust-mcp` + `frust-dap`, embedding both
  servers inside the workbench over the same session backend (see
  [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)); `frust-dap` is the second such crossing, consuming
  `frust-mcp`'s `SessionBackend` trait — not `SessionEngine` — so a DAP client and the workbench's
  own UI supervise the same sessions rather than each owning a world of their own (see
  [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)) — both crossings stay entirely within tooling and
  drag in no framework crate. `frust-cli` itself has **no direct dependency** on `frust-mcp` or
  `frust-dap` — no `mcp` subcommand, no `dap` subcommand — but both enter its graph **transitively**
  through `frust-tui`, which `frust-cli` depends on directly and calls in-process (not as a
  subprocess) for `frust tui` and bare `frust`; `frust-tui` remains the sole embedding boundary — an
  MCP or DAP client reaches a session only through a running `frust-tui`. `frust-devtools` (the
  framework-side debug service a shell hosts) is the mirror rule: it depends on no framework or
  tooling crate either — the two sides of the devtools wire meet only at the protocol leaf. See
  [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md).
- **Facade/plugin boundary** — the `frust` facade never depends on or re-exports a plugin. Plugins
  (`frust-plugin` substrate, `native-widgets`, `clean-signals-frust`, and the five design-system
  plugins `frust-glyph`/`frust-material`/`frust-cupertino`/`frust-shadcn`/`frust-beui`) sit *beside*
  the facade in an app's own dependency list, never inside it — `frust`'s only default feature is
  `complex-scripts` (text segmentation), and it has no catalog feature to toggle.
- **GPU-substrate layer boundary** — `frust-gpu` depends on no other frust crate: `wgpu`,
  `kurbo`, `peniko`, `bytemuck`, `anyhow`, `log` and `web-time`, plus per-target import crates
  (`ash`, `ndk-sys`, `android_system_properties` on Android; `objc2*` on Apple). It owns
  the device/surface foundation (adapter/device creation, surface lifecycle, pipeline-cache framing)
  that `frust-render` re-exports under its own names so no shell file has to know where any of it
  moved to; `frust-engine` depends on `frust-gpu`, `frust-scene` and `frust-coretext` for the
  scene-to-strip compiler and GPU pipelines; nothing above RENDER depends on `frust-gpu` or
  `frust-engine`. The one sanctioned exception: the facade's non-default `gpu` feature adds an
  optional `frust-gpu` edge, re-exported flat as `frust::gpu`, forwarded by the three shell crates
  so `frust::gpu::with_context` can read back a shell-published device handle (plus
  `frust::gpu::headless`, the offscreen renderer an app golden-tests its own pass with) — see
  [RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)'s GPU Seam.
- **Hot-patch edges** — `frust-core → frust-hotpatch` and `frust-shell-common → frust-hotpatch`
  exist only under the opt-in `hotpatch` feature (Debug hot runs; never default); detail in
  [CORE](../CORE_ARCHITECTURE.md), [SHELLS](../SHELLS_ARCHITECTURE.md),
  [DEVTOOLS](../DEVTOOLS_ARCHITECTURE.md) and [CLI](../CLI_ARCHITECTURE.md).

```
frust-reactive (leaf)              frust-paths/-assets (leaf)   tooling: frust-cli/-drive/-tui/-mcp/-dap
        │                                  │                                 (no framework crate)
frust-scene/frust-text ──► frust-core ──► frust-widgets/frust-theme ──► frust (facade)
   (kurbo/peniko only)         │                                              │
        │                      └──────────► frust-render (frust-engine/wgpu) ◄┘
        │                                     └──► frust-gpu ──► wgpu
        ▼                                                                    │
   shell-desktop ──► shell-{macos,windows,linux}                             │
        │                                                                    │
        ▼                                                                    │
   shells (desktop tier above; shell-android; shell-ios) ◄────────────── uses facade
        │
        ▼
  plugins (frust-plugin, native-widgets, clean-signals-frust, glyph/material/cupertino, ...)
                                                    — beside the facade, never inside it

frust-scene/frust-text ──► frust-text-raster ──► vello_cpu (no wgpu)
                                  └──► frust (facade), optional: feature `text-raster`

frust-coretext (leaf) ──► frust-engine, frust-text-raster
```

Desktop tier: `frust` target-gates all three of `frust-shell-{macos,windows,linux}` (each depends on
`frust-shell-desktop`); `frust-shell-windows` also pulls `frust-theme`, and `frust-shell-macos`
also `frust-reactive`, `frust-shell-common` and `frust-plugin`.
