# Frust - Architecture

## Overview

Frust is a Rust-native, declarative, mobile-first UI framework: apps author a `View` tree each
frame from `Component` state, which diffs into a retained `Widget` tree driving layout, paint,
and a GPU render pipeline — the frust-owned `frust-engine` strip renderer on `wgpu`. Signals-based
reactivity (`frust-reactive`) wakes the host shell on state change. Android, iOS, and desktop shells embed the same core and render pipeline;
a plugin tier bridges OS capabilities and native controls; standalone CLI/TUI tooling scaffolds,
builds, and drives real devices.

This is the root index. It holds only the shared, cross-unit shape; each unit's internals live in
its own spoke — read this to orient, then follow one link. Spokes are index docs that link to
topic files in one directory per unit; the directory map and byte budgets are in
[DOC_POLICY.md](DOC_POLICY.md).

## Doc Map

| Unit | Packages | Responsibility | Spoke |
|------|----------|-----------------|-------|
| CORE | `frust-core`, `frust-scene`, `frust-reactive`, `frust-paths`, `frust-assets`, `frust` (facade) | View/Widget lifecycle, layout, event routing, the Component state boundary; renderer-agnostic scene display-list seam; leaf signals/tasks executor; leaf data/cache-dir resolution; leaf run-time reader of bundled assets; facade curating all of the above into one app!/Component/View API | [CORE_ARCHITECTURE.md](CORE_ARCHITECTURE.md) · topics `core/` |
| RENDER | `frust-render`, `frust-text`, `frust-text-raster` | wgpu GPU backend presenting a scene to a surface through the frust-owned `frust-engine` strip renderer, plus per-surface shader effects; Parley-based text shaping/layout/IME editing engine | [RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md) · topics `render/` |
| WIDGETS | `frust-widgets`, `frust-theme` | Baseline widget set (layout, controls, text, gestures, navigation, platform-view slots) over a shared authoring toolkit; sibling design-token crate bundled into the `Theme` widgets recover from context — the three built-in design systems now live in PLUGINS as sibling plugin crates | [WIDGETS_ARCHITECTURE.md](WIDGETS_ARCHITECTURE.md) · topics `widgets/` |
| SHELLS | `frust-shell-common`, `frust-shell-desktop`, `frust-shell-macos`, `frust-shell-windows`, `frust-shell-linux`, `frust-shell-android`, `frust-shell-ios`, `frust-shell-web` | The seam to each host: owns the event loop/frame callback, drives rebuild→layout→paint→encode→present, and translates native input/lifecycle/theme/insets/IME/deep-link/back/platform-view signals; desktop is a shared winit core plus three thin per-OS native-integration crates, and hosts plugin-provided native views above its window through the macOS platform-view host; the browser tier sits on `frust-shell-common` directly, rendering through `frust-engine` on WebGPU with a WebGL2 fallback | [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md) · topics `shells/` |
| PLUGINS | `frust-plugin`, `plugins/shared-preferences`, `plugins/secure-storage`, `plugins/camera`, `plugins/clipboard`, `plugins/haptics`, `plugins/iap`, `plugins/video-player`, `plugins/url-launcher`, `plugins/auth-session`, `plugins/share`, `plugins/file-dialogs`, `plugins/oauth-native`, `plugins/qr`, `plugins/charts`, `plugins/network-image`, `plugins/clean-signals-frust`, `plugins/database`, `plugins/i18n`, `plugins/material-i18n`, `plugins/connectivity`, `plugins/device-info`, `plugins/permissions`, `plugins/photo-library`, `plugins/background-task`, `plugins/notifications`, `plugins/native-widgets`, `plugins/glyph`, `plugins/material`, `plugins/cupertino`, `plugins/shadcn`, `plugins/beui` | Shared plugin substrate (Android platform handles, desktop view-factory registry); OS-capability plugins (preferences, secure storage, camera, clipboard, haptics, purchases, video playback into a platform-view slot, URL launch, auth sessions, share sheet, native file dialogs, device memory query, OS permissions, photo and video picking, notifications), each one platform-independent API over per-platform backends; pure-Rust plugins with no OS backend (embedded SQL, Fluent+ICU4X internationalization, an RFC 8252 OAuth native-client helper, a QR code view, a cached network image view); facade-tier glue for an external clean-architecture core; five design-system plugins (Glyph/Material/Cupertino/shadcn/beUI) built on `frust::authoring` alone — shadcn and beUI are external-origin ports of third-party catalogs rather than in-tree extractions | [PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md) · topics `plugins/` |
| NATIVE_WIDGETS | `frust-native-widgets` (`plugins/native-widgets`) | A platform plugin rendering real OS controls plus plugin-authored native view hierarchies, driven through exactly one generic factory/listener per platform; its **theme ladder** folds `Theme` into control props every frame (diff-gated) and degrades bundled fonts to the platform system font when unavailable | [NATIVE_WIDGETS_ARCHITECTURE.md](NATIVE_WIDGETS_ARCHITECTURE.md) · topics `native-widgets/` |
| AI | `frust-models` (`plugins/models`), `frust-onnx` (`plugins/onnx`) | On-device models in the plugin tier: a model store with a verified, resumable Hugging Face Hub/HTTPS downloader, and ONNX inference over ONNX Runtime (linked into the app; desktop, arm64 Android and arm64 iOS device and Simulator, iOS 15.1 or later) with subject-mask, face and depth tasks; each has `frust-api`-gated reactive handles, and `frust-onnx`'s catalog depends on `frust-models` | [AI_ARCHITECTURE.md](AI_ARCHITECTURE.md) · topics `ai/` |
| CLI | `frust-cli`, `frust-drive`, `frust-mcp`, `frust-dap` | Thin clap front-end plus the framework-free drive library: scaffolds projects, validates toolchain, discovers devices, drives Android/iOS run/build/clean pipelines; `frust-mcp` exposes the same driving/diagnosis surface to AI agents over an MCP Streamable HTTP server; `frust-dap` is a launch-orchestration DAP library with no process of its own — `frust-tui` is its only host | [CLI_ARCHITECTURE.md](CLI_ARCHITECTURE.md) · topics `cli/` |
| TUI | `frust-tui` | Mouse-first ratatui TEA terminal workbench supervising `frust-drive` sessions (scaffold/build/run/doctor/clean); can embed an `frust-mcp` server and a `frust-dap` server, both over the same sessions, so an AI agent or an IDE debugger drives what the user sees | [TUI_ARCHITECTURE.md](TUI_ARCHITECTURE.md) · topics `tui/` |
| DEVTOOLS | `frust-devtools-protocol`, `frust-devtools` | Sanctioned dependency-free wire-protocol leaf plus the in-app loopback debug service (widget-tree inspection, frame stats, input injection) a shell hosts for `frust-drive`/`frust-tui` | [DEVTOOLS_ARCHITECTURE.md](DEVTOOLS_ARCHITECTURE.md) · topics `devtools/` |
| GPU | `frust-gpu`, `frust-engine`, `frust-coretext` | The wgpu substrate (`frust-gpu`: device/surface/pipeline lifecycle, pipeline cache, shader loading, resource pool/arena, encoder, headless testing, downlevel design-rule lints) and the frust-owned strips-on-wgpu render engine built on it (`frust-engine`), with CoreText outlines for `hvgl`-only fonts (`frust-coretext`); documented under RENDER | [RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md) · topics `render/` |

## Examples

Consumers of the framework, not units — each keeps its own README, not an ARCHITECTURE.md
(`examples/showcase` is the exception and has both):

| Example | What it shows |
|---------|---------------|
| `examples/huddle` | clean-signals clean-architecture showcase; standalone workspace |
| `examples/shadertoy` | Fragment-shader effects showcase — `draw_shader` records a `Command::ShaderQuad`, rendered by the engine's shader-quad pre-pass (see [RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md)'s GPU Seam) |
| `examples/glyph-catalog` | Glyph design-system showcase (theme only) |
| `examples/playground` | Plugin functionality, platform views, responsiveness, and general testing showcase; a standalone workspace |
| `examples/native-widgets-demo` | `frust-native-widgets` showcase and device-gate vehicle — every native control beside its frust-drawn peer, one page per widget family; standalone workspace |
| `examples/showcase` | Sample portfolio app: OS tabs, an OS sheet and OS controls around Frust-drawn screens, charts and a `shader_view` launch screen; standalone workspace |
| `examples/design-system-sample` | Out-of-tree design-system proof, built on `frust`'s public API alone; standalone workspace |
| `examples/shadcn-demo` | `frust-shadcn` catalog gallery (desktop-only); root-workspace member |
| `examples/material3-demo` | `frust-material` catalog gallery — Material 3 Expressive design system; standalone workspace |
| `examples/beui-demo` | `frust-beui` catalog gallery (20 pages), phone-capable with Android and iOS host projects; standalone workspace |
| `examples/custom-titlebar` | Drawing your own window chrome with baseline widgets, `window_drag_region` and `WindowCommand`; root-workspace member |
| `examples/gallery` | The shared widget case registry the widget-snapshot generator and `examples/web-gallery` read; a dev-only library, root-workspace member |
| `examples/web-gallery` | The browser gallery app over that registry, entered through `web_app!`; standalone workspace |
| `examples/web-spike` | Throwaway browser-shell spike, not a showcase; standalone workspace |
| `examples/hotpatch-spike` | Throwaway hot-patch measurement app on the `hotpatch` feature; standalone workspace |
| `examples/onnx-vision` | `frust-models` + `frust-onnx` reference app — download the catalog models, then subject mask, faces and depth on a sample or picked photo off the UI thread ([AI_ARCHITECTURE.md](AI_ARCHITECTURE.md)); Android and iOS host projects, standalone workspace |

`benchmarks/` is separate from the examples above: flutter-vs-frust comparative benchmarking
only (S1–S8, D1–D2 per `benchmarks/PROTOCOL.md`), not a framework showcase.

## Cross-Unit Layer Dependencies

Which crate may depend on which: the leaf crates, scene-layer purity, tooling isolation, the
facade/plugin boundary and the GPU-substrate boundary, with a layer diagram. Full rules in
[architecture/layer-dependencies.md](architecture/layer-dependencies.md).

## Cross-Unit Data Flow

The flows that cross unit boundaries: rebuild wake, render encode, theme delivery, window metrics,
the Android and iOS frame pipelines, the CLI flow and platform views. Full flows in
[architecture/data-flow.md](architecture/data-flow.md).

## Key Types

| Type | Purpose |
|------|---------|
| `View` / `Widget` | The declarative tree authored each frame (`View`), diffed into the retained render tree (`Widget`) |
| `Component` | The state + `build()` boundary run inside a tracked reactive scope |
| `RenderRoot` | Owns the retained `Widget` tree; drives layout and paint from a `View` diff |
| `Scene` / `SceneBuilder` | The renderer-agnostic vector display list — the stable widget↔GPU seam (`frust-scene`) |
| `Theme` | The design-language token bundle (color/type/shape/elevation/motion) recovered from context |
| `ReactiveRuntime` / `FrameWaker` | The leaf signal/task executor and the wake signal it raises on a tracked write |
| `SurfaceRenderer` | `frust-render`'s per-surface encode/present owner, driving the `frust-engine` renderer direct into the acquired swapchain |

## See Also

- [DEVELOPMENT.md](DEVELOPMENT.md) — build, run, test, environment
- [CODE_STANDARDS.md](CODE_STANDARDS.md) — coding conventions and patterns
- [TESTING.md](TESTING.md) — test strategy and coverage
- [LIMITATIONS.md](LIMITATIONS.md) — known gaps and constraints
- [PERFORMANCE_BASELINES.md](PERFORMANCE_BASELINES.md) — release profile, size and build-time baselines
- [REVIEW_FOCUS.md](REVIEW_FOCUS.md) — review priorities and hot spots
- [DOC_POLICY.md](DOC_POLICY.md) — the doc structure/budget decision record
