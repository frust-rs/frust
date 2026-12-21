# web-gallery

The browser gallery: an ordinary Frust app, authored through the `frust` facade's `web_app!` entry
point, that renders the shared `frust-gallery` case registry (`examples/gallery`) in the browser. It
is the live host behind the website's widget previews and the vehicle for the web shell's host
signals: pointer, touch, wheel and keyboard input, dark/light theme follow, resize and DPR change,
and a signal-driven repaint with no input event.

It is a standalone workspace (own `[workspace]`, `Cargo.lock` and `target/`), excluded from the
root workspace. It is `wasm32`-only: `fn main() {}` is an empty native stub and the app lives in a
`wasm32`-gated module. `frust-gallery` is a root-workspace member reached by a relative path
dependency. The `wasm-bindgen` pin is exact (`=0.2.128`, see `Cargo.toml`) and must equal the
installed `wasm-bindgen-cli`.

## What it shows

- `?case=<slug>` (for example `?case=button`, `?case=material/button`) renders that case alone,
  under a small `< Index` header row and title, inside a scroll view. The case is built from the
  registry's interactive constructor when one exists for the slug
  (`frust_gallery::find_interactive`), otherwise from the case's own `build`.
- No `?case=`, or a slug the registry does not carry, shows the index page: a window-metrics line,
  a filter box (matches slug or title), a virtualized scrollable list of every case, and a ticking
  counter. A background `frust::spawn_local` task writes an `RwSignal` once a second and the page
  reads it with a tracked `get`, so the counter advancing is a repaint with no input event. The
  header reports the registry size at run time ("N cases in the registry").
- A design-system case (any design other than `Base`) seeds that design's theme with
  `frust::set_default_theme`, so theme follow still works. `?theme=` pins one appearance instead.

Query parameters, all read in `src/main.rs` or `index.html`:

| Param | Values | Effect |
|---|---|---|
| `?case=<slug>` | any registry slug | render that one case |
| `?theme=<variant>` | `light` / `dark` | pin that appearance with `frust::set_app_theme`, overriding the host's own; any other value leaves the shell following the host |
| `?embed=1` | exactly `1` | drop all of this app's chrome (header, title, scroll view, padding) so only the case renders; any other value leaves the chromed page. The website's `WidgetPreview` iframe `src` is `?case=<slug>&embed=1` and must keep this spelling |
| `?log=<level>` | `off` `error` `warn` `info` `debug` `trace` | raise the console log ceiling above the facade's `Warn` default |
| `?arm=webgl` | present / absent | force the WebGL2 backend. Only this directory's own `index.html` reads it (see "Manual recipe"); the page `frust build web` stages ignores it |

`?embed=1` has no tap path back to the index, because the embedded view contains no tappable row.
A slug the registry does not carry still renders the chromed index page inside the frame. The
chrome matters for previews: the chromed page's header (about 55 to 60 px) and its 12/16 px
padding squeeze the widget inside a box the website sizes from the bare CPU poster.

## Build

Prerequisites: `rustup target add wasm32-unknown-unknown`, `wasm-bindgen-cli` at exactly 0.2.128,
and (optional) `wasm-opt`. See
[build-and-environment](../../docs/development/build-and-environment.md) § Prerequisites.

### Primary recipe: `frust build web`

From this directory, with a `frust` built from this checkout:

```sh
frust build web
```

`frust build web` defaults to release mode (`--debug` and `--profile` are accepted and skip
`wasm-opt` unless `frust.toml`'s `[web]` section turns it on), and `--features` is refused. In
order it runs `cargo build --target wasm32-unknown-unknown` with the mode's profile flag,
`wasm-bindgen --target web` into `build/web/pkg/`, `wasm-opt` (a release default; skipped with a
note if the tool is missing or fails), then stages a host page over the result
(`crates/frust-drive/src/web_build/mod.rs`).

This crate has no `web/` host-page directory, so the build stages the framework's page
(`crates/frust-shell-web/platform/web/index.html` and `frust_web.js`) and names the module
`pkg/app.js` / `pkg/app_bg.wasm`. This directory's own `index.html` is never read by this recipe.
`frust_web.js` is staged into `build/web/`, so that directory is self-contained.

### Manual recipe

```sh
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg --out-name web_gallery \
  target/wasm32-unknown-unknown/release/web-gallery.wasm
wasm-opt -O \
  --enable-bulk-memory --enable-bulk-memory-opt \
  --enable-nontrapping-float-to-int --enable-sign-ext \
  --enable-mutable-globals --enable-multivalue --enable-reference-types \
  -o pkg/web_gallery_bg.opt.wasm pkg/web_gallery_bg.wasm
cp pkg/web_gallery_bg.opt.wasm pkg/web_gallery_bg.wasm   # ship the optimized module
```

This produces the `pkg/web_gallery.js` and `pkg/web_gallery_bg.wasm` that this directory's
`index.html` imports by that fixed `--out-name`. That page imports `mount` from
`../../crates/frust-shell-web/platform/web/frust_web.js`, so it must be served from the repository
root (see "Serve"). It is the only page that honours `?arm=webgl`.

`wasm-opt` runs after `wasm-bindgen`, never before. The proposals are named, as above, and not
`--all-features`: since binaryen 131 that flag makes the optimizer emit a compact-imports import
kind no browser instantiates (`CompileError: ... Invalid import kind 126`) while still exiting 0.
`frust build web` runs the same list (`WASM_OPT_FEATURES` in
`crates/frust-drive/src/web_build/mod.rs`); keep the two together. A bare `-O` refuses to parse
this toolchain's output (`examples/web-spike/RESULTS.md` § 16.1).

`pkg/`, `build/` and `target/` are generated and covered by this directory's `.gitignore`.

## Serve

Any static server that sends `.wasm` as `application/wasm` works; `python3 -m http.server` does
(`.wasm` has been mapped since Python 3.9, and `--directory` needs 3.7 or later).

```sh
# primary recipe
python3 -m http.server 8931 --bind 127.0.0.1 --directory build/web
# open http://127.0.0.1:8931/index.html?case=button

# manual recipe: the root must be the repository root
python3 -m http.server 8931 --bind 127.0.0.1 --directory ../..
# open http://127.0.0.1:8931/examples/web-gallery/index.html?case=button
```

## Embedding

The height contract belongs to the framework, not this crate. `mount()` in
`crates/frust-shell-web/platform/web/frust_web.js` posts `{type: "frust:height", height}` to
`window.parent` (`document.documentElement.scrollHeight`, target origin `"*"`) once the canvas is
ready, once `init()` resolves, and on every window `resize`. Both pages put this app on that
contract: the framework page that `frust build web` stages, and this directory's `index.html`,
which imports `mount` directly rather than carrying a copy. `mount()` also reparents winit's canvas
into the host element and keeps its size in step with the host (the fix recorded under "Resize").

## Boot smoke

`cargo check` cannot see a `wasm32` runtime panic, so `scripts/ci/web-smoke.sh` boots the real
build (CI job `web-smoke`):

```sh
scripts/ci/web-smoke.sh                                    # lenient
FRUST_WEB_SMOKE_REQUIRE_SURFACE=1 scripts/ci/web-smoke.sh  # strict
scripts/ci/web-smoke.sh --dist <dir>   # smoke a prebuilt tree (skips the build; never written)
scripts/ci/web-smoke.sh --out <dir>    # logs and screenshots go here (default: a kept mktemp dir)
scripts/ci/web-smoke.sh --no-browser   # build, stage and bind only
scripts/ci/web-smoke.sh --self-test    # exercise the log assertions on fixtures
```

It builds this crate for `wasm32-unknown-unknown`, runs `wasm-bindgen` (exactly 0.2.128) into a
temp dist with the framework host page, serves it on 127.0.0.1 and boots it twice in headless
Chrome with `?case=button&theme=light&embed=1&log=info`, reading the console from
`--enable-logging=stderr`. Both modes fail on a panic, a `RuntimeError`, a `[frust-web]` error line
or a missing `wasm module initialized`. Lenient reports `no compatible GPU adapter` as a warning;
strict also requires `frust: render surface online`. Exit codes: 0 pass, 1 assertion failure, 2
usage or toolchain error.

The two boots load pages the script writes into its own serve directory, beside links to the dist
(which it never writes): copies of the framework's `index.html` with classic scripts inserted
before the module script. Both log `[web-smoke] canvas context: <type>` for each canvas context
created, which names the backend (`webgpu` or `webgl2`); a release build logs no backend line of
its own. The `default` boot only reports the backend. The `webgl` boot first shadows
`navigator.gpu` with an own `undefined` property, as this directory's `index.html` does for
`?arm=webgl`, so wgpu takes its GL backend; it fails if a `webgpu` context appears and, strict, if
no `webgl2` one does. The framework, the shell and the app have no backend choice.

Which flags expose a headless GPU adapter differs per Chrome build, so each boot walks a ladder of
flag sets (SwiftShader WebGL, SwiftShader GLES, SwiftShader Vulkan for WebGPU, bare WebGPU, none)
until one logs `render surface online`; `FRUST_WEB_SMOKE_GPU_FLAGS="<flags>"` pins one set.
`--no-sandbox` is passed only when `CI` is set or `FRUST_WEB_SMOKE_NO_SANDBOX=1`. Without `CHROME`
the script looks for `google-chrome`, `google-chrome-stable`, `chromium` and `chromium-browser` on
`PATH`, then the macOS `/Applications/Google Chrome.app` binary. The smoke proves boot, the first
surface and the backend, not pixels; the `frust-testing` `webgl` golden gate stays the manual pixel
gate.

## What does not work on the web

- **Text in the `Monospace`, `Serif` and `Emoji` generics resolves no glyph.** `wasm32` has no
  system fonts (`fontique` ships a dummy backend there), and the web shell maps only
  `SystemUi` and `SansSerif`, to a bundled Inter Variable face
  (`crates/frust-shell-web/src/fonts.rs`). A named family in front of a generic is fine once
  somebody registers its faces. Register entry: `web-generic-family-partial-fallback` in
  [docs/limitations/web-shell.md](../../docs/limitations/web-shell.md). That file also lists the
  other web-tier gaps (IME, accessibility, clipboard, plugins).
- **Design-system faces are not registered by the plugins here.** The registry builds its
  design-system cases without each plugin's `install()`, the only seam that registers fonts, so
  this app registers the bundled faces itself (`register_design_system_fonts` in `src/main.rs`)
  before `run_app` builds the shell. It does not call `install()`, which would also set a default
  theme and fight the per-case seeding.

| Design | Font stack | Bundled faces | Registered here |
|---|---|---|---|
| Glyph | both type faces are `[Space Mono \| IBM Plex Mono] + Monospace` | yes, `font_data` at the crate root | yes |
| shadcn | mono slot `[JetBrains Mono] + Monospace`; body tails `SansSerif` | yes, `font_data` at the crate root | yes |
| beUI | mono slot `[Geist Mono] + Monospace`; body tails `SansSerif` | yes, `font_data` at the crate root | yes |
| Material | one stack, `[Roboto Flex] + SansSerif`, which the shell maps | yes, but `tokens` is private and the root re-exports no `font_data` | no: no `Monospace` slot, and no public accessor |
| Cupertino | named SF Pro stack ending in `SystemUi`, which the shell maps | none: no font files | no: nothing to register |

Registering a named face does not map a generic. Text that resolves to a bare `Monospace`,
`Serif` or `Emoji` with no registered face in front still renders nothing.

This app's own chrome names `"Inter Variable"` (`LABEL_FONT_BYTES`, `include_bytes!` of
`plugins/shadcn/fonts/inter/InterVariable.ttf`). The shell's fallback and shadcn's registration
now cover it; it is kept so the chrome does not depend on a plugin's bundle. Identical
`include_bytes!` constants merge, so retiring it frees no bytes. Measured by probe: three
4096-byte samples from 1/4, 1/2 and 3/4 through `InterVariable.ttf` each match exactly once in
the shipped module (as the single-site `SpaceMono-Regular` control does), and `RobotoMono.ttf`,
bundled by Material and never registered, matches zero times, which shows the probe tells present
from absent.

## Recorded results

Snapshots from the dates shown. None is a constant: re-measure before citing one elsewhere.

### Binary size (2026-09-09)

This crate's own `[profile.release]` (`lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`,
`panic = "abort"`). Tools: `wasm-bindgen-cli` 0.2.128, `wasm-opt` 132, `cargo` 1.98.1. The
history table below is `build/web/pkg/app_bg.wasm` from `frust build web`.

| Stage | Before the font registration | After the font registration |
|---|---|---|
| `wasm-bindgen` output | 11,535,394 B | 12,760,170 B (+1,224,776 B, +10.6%) |
| after `wasm-opt` | 10,730,018 B | 11,951,777 B (+1,221,759 B, +11.4%) |
| gzip `-9` of the `wasm-opt` module | 4,467,316 B | 5,027,473 B (+560,157 B, +12.5%) |

Measured on the manual recipe, same host, same base, back to back. The growth is the font bytes that
were bundled but unlinked: the three plugins bundle 2,543,516 B of TTFs, of which 1,321,172 B were
already reachable through each plugin's `native_typefaces`, leaving 1,222,344 B, within 585 B of the
measured growth after `wasm-opt` (about 1.22 MB uncompressed and 0.53 MiB gzipped). Registering
fewer faces (each family's Regular only) is the lever if that proves too dear; dropping a family
reopens the blank-text defect for its pages.

Earlier builds of unchanged source through the same pipeline did not produce identical bytes, and
no cause was found. The 2026-09-09 row is 846 B larger unoptimized, 929 B larger after `wasm-opt`
and 105 B larger gzipped than the 2026-09-08 embed-mode row, with no source change between them:

| Date | Build | Unoptimized | `wasm-opt` | gzip |
|---|---|---|---|---|
| 2026-09-09 | deployed artifact, before the font registration | 11,524,399 B (10.99 MiB) | 10,724,099 B (10.23 MiB) | 4,466,947 B (4.26 MiB) |
| 2026-09-08 | embed-mode branch | 11,523,553 B | 10,723,170 B | 4,466,842 B |
| 2026-09-08 | the commit before the embed-mode branch | 11,523,550 B | 10,723,407 B | 4,466,224 B |
| 2026-09-08 | before `?theme=` | 11,535,811 B | 10,730,424 B | 4,465,581 B |
| before 2026-09-08 | before the web IME bridge and CLI web build | 9.34 MiB | 8.72 MiB | 3.69 MiB |

The glue (`app.js` / `web_gallery.js`) was 162,358 to 162,382 B uncompressed. For scale,
`examples/web-spike`'s render-engine probe (no widgets, no `frust-gallery`) measured 5.44 MiB and
1.93 MiB gzipped at `wasm-opt`.

Verdict recorded then: a module of about 10.2 MiB (4.3 MiB gzipped, measured before the font
registration) is too large to load eagerly per preview, so previews load lazily and share one
cached module. Splitting the registry per design system is the lever that would shrink a
single-design preview; it would restructure `frust-gallery`.

### Text measured in the browser (2026-09-09)

Real Chrome (Playwright, `channel: "chrome"`, headed, DPR 1, light scheme) loaded
`?case=<slug>&embed=1&theme=light` from the manual recipe and screenshotted the canvas. The figure
is horizontal-edge density (fraction of pixels whose luminance differs from the next pixel's by
more than 24/255), for the live capture and for the case's committed CPU poster. It is a fraction
of the whole canvas, so compare the before/after pair and the ratio, never an absolute across
viewport sizes: measuring the same cases at 900x700 returns roughly a seventh of these figures.
Live and poster are not expected to match: the embed view anchors a case top-left
and the poster centres it, so the `Base` control's own ratio (0.386) is the ceiling.

| Case | Viewport (CSS px) | Live before | Live after | Poster | Live/poster before to after |
|---|---|---|---|---|---|
| `glyph/term-block` | 360x240 | 0.0011 | 0.0139 | 0.0343 | 0.033 to **0.405** |
| `glyph/list` | 360x420 | 0.0019 | 0.0107 | 0.0300 | 0.062 to **0.358** |
| `beui/code-block` | 420x280 | 0.0010 | 0.0067 | 0.0183 | 0.054 to **0.366** |
| `shadcn/questionnaire` | 420x320 | 0.0097 | 0.0099 | 0.0278 | 0.350 to **0.356** |
| `button` (`Base` control) | 360x240 | 0.0078 | 0.0078 | 0.0203 | 0.385 to **0.386** |

Before, `glyph/term-block` drew its chrome over an empty body; after, all four transcript lines
appear. `beui/code-block` went from a header over an empty code area to line numbers plus three
coloured lines. `shadcn/questionnaire` barely moves, correctly: only its three shortcut badges are
mono. The `Base` control does not move.

### Chrome on macOS, `frust build web` output in a cross-origin iframe (2026-09-08)

Playwright `chromium.launch({channel: "chrome"})`, headed, Apple M4. Safari 26 was not run: no
Safari automation was available, and a bundled WebKit would not stand for it. That pass needs a
macOS device gate.

| Check | Result |
|---|---|
| WebGPU, `?case=button` | loads; canvas reparented under `#frust-host`; two `{"type":"frust:height","height":700}` messages (canvas-ready, then post-`init()`) equal to the iframe's CSS height; shapes and text render |
| forced WebGL2, `?case=button&arm=webgl` | loads on the GL arm (`ANGLE (Apple, ANGLE Metal Renderer: Apple M4, ...)`, Naga GLSL in the console under `?log=debug`); canvas adoption and the height pair as above; case labels render legibly, as on WebGPU |
| `?theme=dark` and `?theme=light` | both load and post height; backgrounds differ (near-black and near-white) with no OS dark-mode emulation |
| the manual recipe's own `index.html` | posts the same two height messages |

The page `frust build web` stages does not read `?arm=webgl` (see the query table), so reproduce
the WebGL2 row from the manual recipe. This run exercised only `Base` cases, so it did not show
the blank `glyph/*` text fixed later (see the edge-density table).

### Milestones on a Linux rig (2026-09-07)

Headed Chrome 151.0.7922.108 with chromedriver 151.0.7922.108 (port 9517, `DISPLAY=:20`, in a
container), driven over the raw W3C WebDriver protocol (`--no-sandbox --disable-dev-shm-usage
--enable-unsafe-webgpu`; headless canvas readback was blank on that rig). A cold page's first
`navigator.gpu.requestAdapter()` sometimes resolved `null` once; `frust-render`'s
`SurfaceRenderer` retry absorbed it. Screenshots were not committed.

| Milestone | Result |
|---|---|
| Mouse click | a row in the index list navigated to that case; `< Index` navigated back; both on WebGPU and forced WebGL2 |
| Wheel scroll | a `pointerMove` plus `wheel` (`deltaY: 1200`) in one actions call scrolled the list; a `wheel` action alone did not register (a chromedriver quirk) |
| Touch drag | a five-waypoint touch `pointerMove` over about 500 ms scrolled the list, in mobile emulation (400x800 @2x) and in a desktop session; a single-jump down-move-up did not register as a scroll |
| Keyboard | typing `flex` into the filter narrowed the list to the single `flex` row (35 cases then) |
| Theme follow | `Emulation.setEmulatedMedia(prefers-color-scheme: dark)` flipped the running app on the next frame with no reload |
| Resize | after the canvas fix below, a window resize 1000x900 to 700x650 at DPR 2 moved the backing store 1920x750 to 1384x1006, the CSS box 960x375 to 692x503, and the in-app metrics line followed on the next frame |
| DPR | `--force-device-scale-factor=2` at launch gave `window: 400x300 @ 2.00x scale` and a backing store exactly 2x the CSS box; live zoom does not fire `ScaleFactorChanged` there |
| Signal-driven update | the `ticks` counter advanced with no input (2, 28, 70, 149, 167 across one session) |

Resize finding. The shell's canvas did not track a live window resize on a bare page, though
`crates/frust-shell-web/src/app_handler.rs` handles `WindowEvent::Resized`. winit sets the canvas's
inline `style.width`/`style.height` in pixels from `DEFAULT_CANVAS_SIZE` (800x600), which no
stylesheet rule (even `!important`) overrides. Assigning `canvas.style.width = "100vw"` from script
replaces the inline value, the browser then recomputes it on each resize, and winit's
`ResizeObserver` reports it. A page-local `MutationObserver` did this first; `mount()` in
`frust_web.js` now does the same, generalized to an arbitrary host element.

### WebGL2 text (2026-09-07)

`RenderContext::new()` takes `wgpu::Backends::from_env()`, which reads the `WGPU_BACKEND`
process variable, absent on `wasm32`, so the default mask `BROWSER_WEBGPU | GL` applies and
`crates/frust-shell-web/src/render.rs` has no backend seam. The Chrome flag
`--disable-features=WebGPU` did not work (`navigator.gpu` stayed defined and the adapter request
failed on all 8 attempts, Chrome 151.0.7922.108). The page-level switch did: with `?arm=webgl`,
`index.html` runs `Object.defineProperty(navigator, "gpu", { value: undefined, configurable: true
})` before the module loads; wgpu's probe finds no WebGPU and falls to the `GL` bit.

On that build the GL arm drew shapes, layout and colours identically to WebGPU but every glyph as a
solid opaque box, with the console warning that `wgpu-hal` 30.0.1 "assumed that the view dimension
will be equal to `D2` rather than `D2Array`" (diagnosed in `examples/web-spike/RESULTS.md` § 17).
That no longer holds at this revision: the engine first allocated its atlas array with at least two
layers as a workaround, and from wgpu 31 it states the view dimension instead
(`crates/frust-engine/src/gpu/atlas.rs`, `atlas_texture_descriptor`), so the floor is gone;
`docs/render/engine-knobs.md` records WebGL2 text as pixel-correct. The fix landed on 2026-09-08 and
`frust build web` exists only in builds that contain it, so the macOS run above (recorded later the
same day, from `frust build web` output) is a run after the fix: case labels render legibly on the
forced-WebGL2 arm there. `docs/render/browser-gate.md` also records the WebGL2 golden gate (every
unit-corpus case on a GL adapter) as passed on the Linux rig.

## Files

| File | Purpose |
|---|---|
| `Cargo.toml` | the `frust` facade, `frust-gallery` and the three font-bearing plugin path deps, the `wasm32`-gated `wasm-bindgen`/`web-sys`/`js-sys`/`wasm-bindgen-futures`/`frust-shell-web` rows, and this crate's own `[profile.release]` |
| `src/main.rs` | the app: `AppState`, query resolution (`?case`, `?theme`, `?embed`, `?log`), font registration, `CaseHost`, `case_view` / `embedded_case_view` / `index_view`, and the `frust::web_app!` invocation |
| `index.html` | host page for the manual recipe: the `?arm=webgl` script, the load-failure `<pre id="log">`, and the `mount()` import; no canvas of its own |
| `pkg/`, `target/`, `build/` | generated, not committed |
