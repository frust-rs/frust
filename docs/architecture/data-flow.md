# Cross-Unit Data Flow

The flows that cross unit boundaries: rebuild wake, render encode, theme delivery, window metrics,
the Android and iOS frame pipelines, the CLI flow and platform views.

Owning crates: workspace-wide (`frust-core`, `frust-reactive`, `frust-render`, shells,
`frust-widgets`, plugins, `frust-cli`)

Read when: tracing a signal write to a presented frame, or a value that crosses from a shell into
widgets or plugins.

- **Rebuild wake flow** — a tracked signal write notifies the process-wide `FrameWaker`, which the
  active shell consults to schedule its next frame. See
  [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md).
- **Render encode flow** — a `frust-scene` `Scene` built by `Component`/widget paint is compiled by
  `frust-engine` into GPU strip data, then `SurfaceRenderer` records it into the acquired swapchain
  view and presents, direct on every backend/alpha-mode pair (with a one-pass un-premultiply
  conversion on a straight-alpha translucent swapchain). See
  [RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md).
- **Theme delivery** — the shell owns the active `Theme`; widgets recover it type-erased from the
  paint/layout context; app code reads a cloned `Theme` reactively. `native-widgets` folds it into
  control props every frame, diff-gated against the platform FFI. See
  [WIDGETS_ARCHITECTURE.md](../WIDGETS_ARCHITECTURE.md) and
  [NATIVE_WIDGETS_ARCHITECTURE.md](../NATIVE_WIDGETS_ARCHITECTURE.md).
- **Window metrics** — the shell publishes `WindowMetrics` (logical size, scale, derived
  orientation, and insets snapshot) as a plain `provide_context` value (not a signal) whenever the
  window shape changes, guarded to avoid unconditional per-frame re-provides. Widgets adapt layout
  and visuals to the shape without a separate reactive subscription. See
  [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md) and
  [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md).
- **Android frame pipeline** — a Choreographer callback consults `frame_gate` to run or skip the
  frame, then rebuild → conditional layout → paint → render-thread present. See
  [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md).
- **iOS frame pipeline** — a CADisplayLink tick consults the same `frame_gate`, then
  rebuild/layout/paint/present, with an optional present-sync against platform-view geometry. See
  [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md).
- **CLI flow** — `Cli` (clap) parses an **optional** `Command`; `main` resolves the TTY-gated
  default (bare `frust` in a terminal → the TUI) before `commands::dispatch` builds the one
  `RealProcessRunner`. Cores stay print-free — only the CLI and TUI front-ends print. See
  [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md).
- **Platform-view** — paint-time view frames feed the `platform_view` differ; a mobile shell's FFI
  layer polls the resulting command backlog and applies it frame-paired with present, while the
  desktop shell pushes the same backlog in-process to its per-OS host once the frame is submitted.
  See [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md).
