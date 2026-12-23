# Frust - Code Standards

The shared conventions every crate in the workspace follows. Three unit-specific rule sets hang
off this index — read this plus the one that covers what you are touching:

| Unit | Spoke | Holds |
|------|-------|-------|
| PLUGINS + NATIVE_WIDGETS + AI | [PLUGINS_CODE_STANDARDS.md](PLUGINS_CODE_STANDARDS.md) | Plugin Conventions — backend gating, JNI attach scope, the platform/facade charter lines, theme-token folding, idempotent project mutation |
| WIDGETS | [WIDGETS_CODE_STANDARDS.md](WIDGETS_CODE_STANDARDS.md) | Child Lists — keyed-list uniqueness; Theming & Animation Conventions — token resolution/precedence (including `ThemeExtensions`), animation pacing, design-system installation |
| TUI | [TUI_CODE_STANDARDS.md](TUI_CODE_STANDARDS.md) | TUI Conventions — render/update layering, keyboard parity, the single command registry |

Detail lives in topic files under `docs/standards/`; each opens with its purpose, owning crates and a
"Read when" line. Read only the one your task touches.

## Language Idioms

- [unsafe-zones.md](standards/unsafe-zones.md) — the register of sanctioned `unsafe` zones. Read when adding or touching an `unsafe` block.
- [unsafe-zones-plugins.md](standards/unsafe-zones-plugins.md) — the sanctioned `unsafe` zones of the plugin crates. Read when adding or touching `unsafe` in a plugin.
- [ffi-and-platform-constants.md](standards/ffi-and-platform-constants.md) — no unwind across FFI, IME state-sync, UTF-16 indices, hand-rolled JSON, `&mut dyn Any` erasure, platform-private constants. Read when writing an FFI export or IME bridge.
- [erasure-and-authoring.md](standards/erasure-and-authoring.md) — erase at the API boundary (Language Idioms). Read when writing a helper that returns a view.

## Error Handling

- [errors-and-naming.md](standards/errors-and-naming.md) — `anyhow` versus `thiserror`. Read when adding a fallible API.

## Naming Conventions

- [errors-and-naming.md](standards/errors-and-naming.md) — crate, type, fake, JNI and platform-view `viewType` names. Read when naming a crate, type or JNI symbol.

## Plugin Conventions

Both plugin tiers under `plugins/` carry additional conventions of their own —
[PLUGINS_CODE_STANDARDS.md](PLUGINS_CODE_STANDARDS.md).

## Platform-View Conventions

- [platform-views.md](standards/platform-views.md) — Mode A/B hosting, hosted-view input, modals are never slots. Read when changing `platform_view` or a host seam.

## GPU / Render-Engine Rules

- [gpu-render-rules.md](standards/gpu-render-rules.md) — WGSL location, no compute, premultiplied alpha, no panics on the frame path. Read when touching `frust-gpu` or `frust-engine`.

## Anti-patterns

- [anti-patterns.md](standards/anti-patterns.md) — `ProcessRunner`, `wgpu` type leaks, design-system plugin internals, printing from a drive core. Read when spawning a process or exposing a GPU type.

## Interaction Semantics

- [interaction-events.md](standards/interaction-events.md) — press/release, primary button, controlled components, broadcasts, focus routing, coordinates, insets, `Cancel`, modifiers. Read when writing `Widget::event`.
- [hover-and-cursor.md](standards/hover-and-cursor.md) — hover claim/latch/self-correct, container claim order, cursor requests. Read when adding hover chrome or a cursor.

## Semantics Conventions

- [semantics.md](standards/semantics.md) — `Widget::semantics`, container forwarding, adapter generation gating. Read when writing `semantics` or an accessibility adapter.

## Instrumentation & Frame-Gate Conventions

- [instrumentation.md](standards/instrumentation.md) — `perf::enabled()`, `web_time::Instant`, devtools publish, frame-gate defaults. Read when adding a clock read or a frame-gate input.

## State & Reactivity Conventions

- [state-and-reactivity.md](standards/state-and-reactivity.md) — `thread_local!` budget, component state, cleanup, task routing, signals, tracked reads. Read when adding state or a background task.
- [erasure-and-authoring.md](standards/erasure-and-authoring.md) — authoring a custom `View`/`Widget` through `frust::authoring` (State & Reactivity Conventions). Read when writing an app crate manifest.

## Theming & Animation Conventions

Token resolution and precedence (including `ThemeExtensions` payloads), animation pacing, and
design-system installation are the WIDGETS unit's rules —
[WIDGETS_CODE_STANDARDS.md](WIDGETS_CODE_STANDARDS.md).

## Testing Patterns

- [testing-and-comments.md](standards/testing-and-comments.md) — fixtures, hook seams, `#[ignore]` reasons, recording fakes, strict templates. Read when writing a test.

## Comment Conventions

- [testing-and-comments.md](standards/testing-and-comments.md) — what a comment may cite, header and region budgets, the mechanical gates. Read when adding a source or manifest comment.
