# Lab 9 — Native Controls & the Platform-View Pipeline

**Concept:** Every lab so far ended at pixels *frust* drew. This one ends at
pixels the **OS** drew. `frust-native-widgets` renders eleven real platform
controls — `Button`/`Label`/`Switch`/`Slider`/`ProgressBar`/`Image`/`Spinner`/`DatePicker`, plus
`Segmented`, `Stepper` and `TabBar` where a platform has one — a genuine `android.widget.Switch`,
a genuine `UISwitch`, an AppKit control on macOS — driven entirely from Rust:
positioned by frust's layout, themed by frust's `Theme`, reporting taps into
frust's signals, never entering the engine's scene compiler or `RenderRoot::event`. This
lab follows one control from a builder call to a tapped native view, then asks
how React Native and Flutter answer the same question (very differently, and
both answers cost more).

Half of it runs on a desktop host: the differ and the theme fold are host-tested everywhere, and the
runtime on Linux or Windows, all with zero JNI/ObjC. The *visual* half needs a device or a Mac (see
`docs/development/known-issues.md` for the Simulator/emulator caveats). Anchors below are symbols,
not line numbers.

## Where it lives

| Thing | File | Symbols |
|---|---|---|
| The builders + the factory name they publish | `plugins/native-widgets/src/api/builders.rs` | `native_button` … `native_image`, `VIEW_TYPE`, `next_local_slot`, `ParamsBody`, `placeholder` |
| Identity encode — and the iOS registration trigger | `plugins/native-widgets/src/runtime.rs` | `with_identity`, `ensure_platform_factory`, `CONTROL_KEY`, `SLOT_KEY`, `Params` |
| The type-erased lifecycle engine | same | `NativeRuntime::{create, update_params, on_event, set_callback, take_matching}`, `with_runtime` |
| Event vocabulary + bit-packed `detail` codec | `plugins/native-widgets/src/events.rs` | `EventPayload`, `EVENT_KIND_*`, `pack_value_changed`/`unpack_value_changed` |
| Events-as-signals wrappers | `plugins/native-widgets/src/api/signals.rs` | `on_click`, `on_toggled`, `on_value_changed`, `EventCallback` |
| The iOS factory class (zero Swift) | `plugins/native-widgets/src/apple/factory.rs` | `FACTORY_CLASS_NAME`, `ensure_registered`, `dead_slot_view` |
| Theme fold L2 (platform-neutral, host-tested) | `plugins/native-widgets/src/api/theme.rs` | `resolve`, `ResolvedTheme` |
| Theme L1, per platform | `plugins/native-widgets/src/android/theme.rs` · `apple/theme.rs` · `appkit/theme.rs` | `night_qualified_context` · `apply_user_interface_style` · `apply_brightness` |
| The differ (paint frames → commands) | `crates/frust-shell-common/src/platform_view.rs` | `PlatformViewState::ingest`, `ViewCommand`, `EPSILON_PX`, `HIDE_AFTER_MISSING_FRAMES`, `DISPOSE_AFTER_MISSING_FRAMES`, `FramePairing` |
| Declared vs resolved surface mode | `crates/frust-shell-common/src/surface_mode.rs` | `declare_host_translucent_surface`, `resolved_surface_mode`, `ResolvedSurfaceMode` |
| Whether a surface actually resolved translucent | `crates/frust-gpu/src/surface.rs` | `resolve_alpha_mode`, `ConfiguredSurface::resolved_translucent` |
| The hole punch | `crates/frust-widgets/src/platform_view.rs` → `crates/frust-engine/src/compile/clear.rs` → `crates/frust-engine/src/schedule/mod.rs` | `PlatformViewWidget::paint`, `clear::punch_rect`, `schedule::cut_at`, `shield` |
| Host-side factory resolution (macOS looks the factory up in `frust_plugin::desktop`'s registry instead) | `crates/frust-shell-android/platform/android/frust-embedding/…/FrustViewHost.kt` · `crates/frust-shell-ios/platform/ios/FrustEmbedding/…/FrustViewHost.swift` | `resolveFactory`, `interactiveTargetAt` · `interactiveSlotContains` |
| A plugin author's own native subtree | `plugins/native-widgets/src/component.rs` | `NativeComponent`, `ComponentCtx`, `register_component`, `native_component` |
| The device-gate vehicle | `examples/native-widgets-demo/src/pages/stress.rs` | `page`, `STRESS_SLOT_COUNT`, `CYCLE_STEP_MS`, `cycle_phase`; `live_slot_count` comes from `plugins/native-widgets/src/api/mod.rs` |

## The pipeline, in seven stages

### 1. Builder → tree

`native_button("Save").on_press(…)` returns a plain `Clone`-able data struct
implementing `frust-core`'s `Component`, whose `Component::State` is a bare
`SlotId` — a `u64` from `next_local_slot()`, this plugin's **own** atomic
counter, deliberately *not* `frust_core::widget::next_slot_id()`. The builder
value is rebuilt fresh every frame; the slot id is retained, so the same id
round-trips through every create/update the platform ever sees for that widget
instance.

Props ride to the platform as **hand-rolled flat JSON** (`ParamsBody` writes
the body, `with_identity` prefixes it) carrying two reserved keys:
`__frustControl` (`CONTROL_KEY`) names the registered control kind, and
`__frustSlot` (`SLOT_KEY`) carries the slot id — the factory contract has no
parameter for it. No `serde` at the boundary: that's the repo-wide mobile-FFI
rule (`docs/standards/ffi-and-platform-constants.md`), and it keeps the wire
independent of any Rust-side type change. Eleven builders, one `platform_view`
slot each — "N controls = N slots".

### 2. Slot → commands (the differ)

Each control composes `frust-widgets`' `platform_view(VIEW_TYPE)` slot, which
publishes a `PlatformViewFrame` (rect, clip, visible, params generation) every
paint pass. `PlatformViewState::ingest` turns that per-pass snapshot into a
**generation-stamped, idempotent** `ViewCommand` backlog:

- new slot ⇒ `Create` **then** `Update`, in that order, in one batch;
- rect/clip/shield change past `EPSILON_PX` (0.5 logical px), a visibility flip or (with overlays)
  a painter-order change ⇒ `Update`; a smaller rect or clip change ⇒ nothing at all, so
  sub-pixel scroll jitter is free;
- `params_generation` bump ⇒ `UpdateParams`, independent of geometry;
- a live slot's `view_type` changing ⇒ `Dispose`, then a fresh `Create` + `Update`;
- missing for `HIDE_AFTER_MISSING_FRAMES` (2) ingests ⇒ `Update { visible: false }`;
- missing for `DISPOSE_AFTER_MISSING_FRAMES` (**30**) ⇒ `Dispose`.

That 30-frame streak is a *backstop*, not the main path: a torn-down widget
reports itself through `frust-core`'s retire list and `PlatformViewState::retire`
disposes immediately. The streak covers what teardown can't see — and a merely
scrolled-offscreen slot never reports a retire, which is what keeps a culled
camera preview alive. The backlog itself is dropped only on `acknowledge`, so a
host that misses a poll (surface recreation) re-polls and replays; `FramePairing`
+ `commands_up_to` then release only the prefix whose frust frame is already
presented, or a hosted view scrolls visibly ahead of the content it's pinned to.

### 3. FFI → host (finding the factory)

`VIEW_TYPE` is a compile-time constant per platform:
`dev.frust.nativewidgets.FrustNativeControlFactory` on Android (a Kotlin class
in the plugin's own Gradle module), the bare ObjC runtime name
`FrustNativeControlFactory` on iOS — a Rust `define_class!` class, **zero
Swift** — and, on macOS, the Android spelling as a key into `frust_plugin::desktop`'s factory
registry. Once shipped, the strings are frozen. The rest of this stage covers the two mobile hosts.

Both hosts resolve it defensively, and the **order** is the contract:

- **Android** `FrustViewHost.resolveFactory` checks (1) the `dev.frust.`
  package prefix, (2) `FrustPlatformViewFactory::class.java.isAssignableFrom`
  on the loaded *class object* — both **before**
  `getDeclaredConstructor().newInstance()` ever runs. Instantiating an
  attacker-influenced class name first would run a no-arg constructor's side
  effects unconditionally.
- **iOS** does the same shape with different primitives: `NSClassFromString`
  resolves the name, `class_conformsToProtocol` checks the protocol, and only
  then `cls.init()`.

Failure on either side is a **dead slot**, never a crash: Android throws into
`applyCreate`'s `catch (Throwable)`; iOS can't throw, so every failing path of
`createViewWithParamsJson:` returns an empty `dead_slot_view()`.

The iOS arm has one extra trap. objc2 registers a `define_class!` class
**lazily**, on the first Rust `ClassType::class()` call, and nothing on the
Swift side can trigger it — the host only asks by name, and `NSClassFromString`
returns nil for an unregistered class. So `ensure_platform_factory()` runs from
`with_identity`, on the same rebuild that publishes the slot, a whole frame
before the host's post-frame poll looks the class up. Get that ordering wrong
and every iOS control is silently invisible.

### 4. Lifecycle: create, update, dispose

`NativeRuntime` lives in thread-local state (`with_runtime`), not a `Mutex` global: a
control's state may hold main-thread-only handles (iOS's `Retained<UIView>` is
`!Send`), and every entry point already runs on the platform main thread.
`with_runtime` is also re-entrancy *tolerant* — Android's `setChecked` fires
its own listener synchronously, so a re-entrant call reports `None` and is
dropped with a warning rather than panicking on the borrow. Three properties
worth internalizing:

1. **The props diff gate is Rust-side.** `update_params` decodes the new params
   into the control's typed `Props` and compares them (`props_eq`, the vtable's
   `PartialEq`) *before* any platform call. An unchanged rebuild costs one
   decode plus one comparison and **zero** FFI crossings. Field-level diffing
   inside a changed struct is the control's own job — only it knows which setter
   is ~0.8 µs (invalidate-only) and which ~29 µs (the `setText` re-layout class).
2. **Dispose resolves by native-view identity, not slot id.** Neither platform
   hands its dispose entry point a slot id, so `take_matching` scans for the
   view object. A late dispose arriving after a replacement `Create` reused the
   id finds nothing and is a silent no-op — it can never delete the live
   control.
3. **A callback can be registered before its instance exists.** The api layer
   calls `set_callback` during the rebuild that mounts the slot; `create`
   happens on the *next* post-frame poll. A registration with no live instance
   parks in `pending_callbacks` and is taken by `create`, never dropped —
   nothing schedules a retry frame on an idle screen, so dropping it would
   leave a visible, tappable, permanently dead control.

### 5. Compositing: Mode A vs Mode B

Frust never captures the native view into a texture. The OS composites it as a
**sibling** of the GPU surface, in one of exactly two arrangements, chosen once
at surface creation by the host: `FrustActivity.translucentSurface` on Android and
`FrustViewController.translucentSurface` on iOS (both default to `false`, the opaque surface), and
always Mode A on macOS:

- **Mode A** — opaque GPU surface, native siblings inserted *above* it.
  `PlatformViewWidget::paint` deliberately paints **nothing** in the slot: the
  native view covers the region anyway, so punching would only risk erasing
  real content. Input hits the native view at the OS level; frust never sees it.
- **Mode B** — translucent surface, native siblings *below* it. Now frust owns
  every touch, and the slot must **actively** clear its rect
  (`PaintScene::clear_rect`, gated on `PaintCtx::is_translucent`) so the hole
  survives an opaque app backdrop painted underneath. The engine hoists that
  `ClearRect` to the frame root and lowers it to destination-out coverage —
  `dst' = dst·(1−src.a)` — issued through the dedicated `StripDestOut`/
  `StripDepthDestOut` GPU pipelines and their `DEST_OUT_BLEND` blend state
  (`crates/frust-engine/src/gpu/pipelines.rs`), weighted by the punch's own
  antialiased coverage so a pixel-aligned edge lands pixel-exact. Deliberately
  *not* a whole-tile clear op: a tile-granularity clear bleeds the punch past a
  tile-unaligned rectangle edge, which destination-out's per-pixel weighting
  avoids (`crates/frust-engine/src/compile/clear.rs`'s module docs spell out
  the hoisting and the reasoning).

Mode B also arbitrates input. An `interactive()` slot (`Button`, `Switch`,
`Slider`, `DatePicker`, `Segmented`, `Stepper`, `TabBar`) hands a touch-DOWN inside its rect to the native sibling — *except*
inside a **z-shield**, a rect reported by frust chrome painted over the slot
(`frust-widgets`' `shield` wrapper, auto-collected each paint and intersected
against each slot by the differ). Display-only slots (`Label`, `ProgressBar`,
`Spinner`, `Image`) never set `interactive`, ship an empty shield list, and never take a
touch at all.

**And Mode B can be refused.** The `frust-engine` render path itself never refuses a translucent
surface — every backend/alpha-mode pair renders straight into the acquired swapchain or, on a
straight-alpha compositor, through one un-premultiply pass on the way out
(`choose_engine_render_path`, [RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)'s Data Flow).
What can still refuse is the *platform*: when its own compositor offers no translucent alpha mode
for the surface frust requested, the surface resolves opaque regardless of what the engine could
have drawn — `ResolvedSurfaceMode::RefusedTranslucent` from `resolved_surface_mode()`
(`crates/frust-shell-common/src/surface_mode.rs`). Every builder consults it and renders a
labelled frust-drawn `placeholder` rather than an invisible, untappable slot; the refusal is
logged **once**, crate-wide.

#### Overlays: frust paint above a Mode A view

Mode A has one gap: the native view sits above the whole surface, so frust content painted *after*
the slot in the same frame (a popover, a badge over a native slider) is hidden behind it. The
differ closes it. Every command recorded at or past a slot's `command_index` paints over that
slot, so `PlatformViewState::ingest_scene` cuts the frame's command list at the visible slots; a
cut holding at least one drawing command (`Command::is_drawing`) becomes an overlay, announced with
`ViewCommand::Overlay` (its slot, rect and command range) and disposed with `DisposeOverlay`. The
renderer then compiles the frame once, draws the main segment (everything outside the cuts) to the
base surface and each cut onto its own translucent surface (`SurfaceRenderer::encode_segmented`),
with one submit per frame.

Android, iOS and macOS realise these behind the default-off `FRUST_OVERLAYS` knob, and only on an
opaque surface (a Mode B host already shows that content). Android's Kotlin host stacks a
translucent, input-transparent `SurfaceView` above each slot's view; the limit to know is that an
on-top overlay covers *every* native view, so frust content between two slots covers the later one.
The Apple hosts add a non-opaque `CAMetalLayer` view directly above each slot's own view
(`FrustOverlayView` on iOS, `FrustOverlaySurfaceView` on macOS), so the same content stays under the
later native control; the frame is still one submit, with main presented first and the overlays
after it. On iOS with present-sync armed the UI thread presents them together inside one
`CATransaction`. The recorded device outcomes are in `docs/shells/manual-tests-overlays.md`.

### 6. Events-as-signals

The platform listener (Android's one `FrustNativeListener`, iOS's and macOS's target-action)
fires on the platform main thread — the same thread the rest of frust runs on.
`NativeRuntime::on_event` routes by slot id, the control decodes a raw
`(kind, detail)` pair into a typed `EventPayload`, `api::signals`' wrapper
unwraps that into the plain closure shape the builder took, and the closure
writes an `RwSignal`. One write wakes exactly one frame. `RenderRoot::event` is
**bypassed entirely, by design**: no pointer capture, no focus, none of frust's
fire-on-up-inside press semantics — a native control's interaction is
platform-owned end to end.

The wire is primitive, not JSON: `detail` is a `jlong` with the value in the
low 32 bits and `fromUser` in bit 32 (`pack_value_changed`). A slider listener
fires at drag rate, and allocating a JSON string per event on the main thread
is what the no-JSON-on-the-hot-path rule exists to prevent. The `EVENT_KIND_*`
constants are pinned against their Kotlin twins by
`plugins/native-widgets/tests/kotlin_conformance.rs` — drift fails the test run.

### 7. The theme ladder

`api::theme::resolve` folds the ambient `Theme` into packed primitives (`u32`
ARGB, `f32` dp/sp) written into `params_json` every rebuild — so stage 4's diff
gate makes an unchanged theme cost zero FFI. The fold is **selective per
control**:

| Token | Folded into |
|---|---|
| `dark` | all eleven controls |
| corner radius | `Button` (the plain style) |
| text size | `Button`, `Label` |
| typeface, from the `NativeTypefaces` theme extension a design system attaches (the Glyph baseline does); no extension ⇒ the platform's own face | `Button` (button face), `Label` and `Switch` (body face) |
| accent ink and fill | `Button` (the fill on the plain style only), `Switch`, `Slider`, `ProgressBar`, plus `Spinner`, `Segmented`, `Stepper`, `DatePicker` and `TabBar` where the platform exposes the property |
| explicit background | `Label`, `ProgressBar` (and the `TabBar`'s bar) only — an explicit fill would replace `Switch`/`Slider`'s ripple drawable |

The mapping table in `api/theme.rs`'s module docs is canonical. `Image` folds `dark` and nothing
else: tinting an app-supplied photo would corrupt its content.

Now the asymmetry that is *not* a bug. L1 — the platform's own chrome (ripple
colour, thumb/track resting colour) — bakes at construction on Android:
`night_qualified_context` builds a night-qualified `Context`, and a `Context`
is consumed once, at `new Button(context)`. A live brightness flip re-themes
L2's explicit setters but leaves L1 chrome pinned to whichever brightness the
control was born under. iOS has no such constraint —
`overrideUserInterfaceStyle` is a plain mutable `UIView` property, so
`apply_user_interface_style` runs from **both** create and update and iOS
re-themes live; macOS re-pins each control's `NSAppearance` on every update the same way. `docs/plugins/native-widgets-and-catalog-conventions.md` states the rule: *a platform
capability gap is recorded per-platform, never "corrected" onto the platform
that doesn't have it.* Mirroring one platform's constraint onto the other
already caused a real device defect — a recreated `UISwitch` pinned to a stale
brightness among its peers.

### Textures instead of views

A native *view* is the wrong tool when the app wants the picture inside the scene (rounded
corners, an overlay of frust chrome, no gesture lead). A plugin can instead push frames onto the
texture bus: it owns a `TextureSink` (`frust-plugin`'s leaf mailbox), a facade-side bridge
registers a source with `frust::texture::register_texture_source`, and the widget `texture_view`
draws the registered id as ordinary scene content. A CPU frame is uploaded; a native frame (an
`AHardwareBuffer` on Android, imported behind `FRUST_ANDROID_HWBUFFER_IMPORT`) is wrapped without
a copy and its release waits until the GPU is done with it. On Apple a native frame is a
32BGRA IOSurface-backed `CVPixelBuffer` that `MetalImporter` wraps through a `CVMetalTextureCache`
(NV12 stays on the CPU path). The video player's `VideoOutput::Texture` and the camera's
`preview_texture` are the two producers; both hand frames on zero-copy on iOS and macOS when the
importer is installed. A push owes the shell one frame (`frust::texture::request_frame`), which the mobile frame gates and
the desktop loop take; the web shell does not, so a web page showing a `texture_view` needs a
painted frame requester of its own (`texture-bus-no-wake-on-push`).

## How the other two frameworks solve this

External facts below were **retrieved 2026-08-06** — treat versions and
defaults as of that date.

### React Native (Fabric)

RN inverts the question: native views **are** the primitives. Fabric (the
default renderer since 0.76, October 2024) runs three phases — *Render* (JS
builds an immutable C++ shadow tree), *Commit* (layout on a background thread),
*Mount* (diff the trees, then apply native mutations **synchronously** on the
UI thread). JSI's synchronous JS↔C++ access replaced the old asynchronous JSON
bridge, so a mount is no longer a serialized message hop. It still isn't 1:1
with the host tree, though: **View Flattening** merges layout-only `<View>`s so
no host view is created for them, and nested `<Text>` collapses into a single
`NSAttributedString`/`SpannableString`. RN pays frust's problem in reverse —
the whole tree is native views, and the optimization work is *avoiding*
creating them.

### Flutter (PlatformViews)

Flutter is the near-neighbour: widgets self-draw (Skia/Impeller), and native
views arrive only through a PlatformView — the awkward case. Android alone has
**four** modes:

- **Virtual Display** — deprecated; renders the view to a texture, which broke
  touch and accessibility;
- **Hybrid Composition** — a real view in the hierarchy, but pre-Android-10 it
  copied memory GPU↔main every frame, and it merges the raster thread onto the
  platform thread;
- **TLHC** (Texture Layer Hybrid Composition, SDK 23+) — a `FrameLayout` whose
  drawing is redirected into a Flutter `Texture`. `SurfaceView`s bypass the
  redirect and draw *over* Flutter, with automatic fallback only when the
  `SurfaceView` already exists at platform-view creation time;
- **Hybrid Composition++** — opt-in in Flutter 3.44, API 34+ with
  Vulkan/Impeller, giving each view its own `Surface` composited by
  SurfaceFlinger.

iOS is always hybrid: a real `UIView`, a hole punched in the Flutter surface,
and a *mutator stack* replaying Flutter's clips/transforms onto `CALayer`s.

### Where Frust sits

Frust self-draws everything like Flutter — but hosts native controls as OS
**sibling views**, over the GPU surface (Mode A) or under it with a
`DestOut`-punched hole (Mode B). No per-frame texture capture, no thread
merging; the costs land elsewhere instead — surface-mode constraints
(`ResolvedSurfaceMode::RefusedTranslucent`, when the platform's own compositor
offers no translucent mode), explicit input arbitration (shields), and stage 3's
one-frame create-timing dance.

| | React Native (Fabric) | Flutter | Frust |
|---|---|---|---|
| Rendering model | Native views are the primitives | Self-drawn (Skia/Impeller) | Self-drawn (frust-engine/wgpu) |
| Native-widget mechanism | The whole tree; synchronous UI-thread mount from a C++ shadow tree | PlatformView: texture capture, hybrid composition, or a per-view Surface | OS sibling view over/under the GPU surface; Rust-side differ emits create/update/dispose |
| Known costs | Tree isn't 1:1 (view flattening, text collapsing); JSI/UI-thread coupling | Mode zoo, per-frame copies or thread merging, `SurfaceView` z-order surprises | Mode B needs a translucent surface (refusable); input arbitration is explicit; lazy iOS class registration must be forced a frame early |

## Experiments

### 9.1 — Watch the props diff gate, with no device

```bash
cargo test -p frust-native-widgets --lib
```

The runtime's tests compile only on a host with no platform arm (Linux or Windows): on macOS the
AppKit arm replaces the host stand-ins they need, so run this lab there.

Read two of those with the source open:
`runtime::tests::unchanged_props_never_reach_the_platform` and
`changed_props_apply_once_and_rebase_the_gate`. The test `NativeCtx` records
every platform call into a `Vec<String>`, so the gate's whole guarantee is an
assertion on an empty vector — no emulator, no JNI. Now break it: delete the
`props_eq` early return in `NativeRuntime::update_params` so every update
applies unconditionally, re-run, and watch those assertions fail. That vector is
what a real device would spend an FFI crossing per control per frame on.

### 9.2 — Bend the differ's two constants

```bash
cargo test -p frust-shell-common platform_view
```

These are pure logic. Set `EPSILON_PX` to `0.0` and watch `sub_epsilon_rect_change_emits_nothing`
fail — that's every sub-pixel scroll frame becoming a native-side `Update`. Set
`DISPOSE_AFTER_MISSING_FRAMES` to `2` and
`a_merely_culled_slot_is_never_disposed_by_the_retire_path` fails (its loop now runs a single
missing frame, so the slot is never hidden). In the app, a slot missing for two frames is now hidden
and disposed in the same batch: you just made a scrolled-offscreen camera preview tear down and
restart. Revert both.

### 9.3 — Mode A vs Mode B, on a device

`examples/native-widgets-demo` is the vehicle — a standalone workspace, run from its own directory:

```bash
cd examples/native-widgets-demo
frust run -d <device-id>          # then open the Controls tab
```

Its Android activity keeps the default opaque surface (Mode A); its iOS `SceneDelegate` ships Mode B
unless `FRUST_DEMO_OPAQUE` is set. The Controls tab shows the real controls beside their frust-drawn
twins, same size, same `Theme`, same signals, and the tab header reads `live_slot_count()` back
against the slots the tab should hold at rest (`AT_REST_SLOTS` in `src/pages/common.rs`). Now flip the
mode. On Android, a debuggable build accepts one launch-time intent extra (force-stop between modes,
because the mode latches at the first surface):

```bash
adb shell am force-stop it.f0x.native_widgets_demo
adb shell am start -a android.intent.action.VIEW -d native-widgets-demo://section/sandwich \
  --ez dev.frust.translucentSurface true it.f0x.native_widgets_demo
```

On iOS, set `FRUST_DEMO_OPAQUE` in the Xcode scheme for Mode A, or leave it unset for Mode B. In Mode B
the slot emits `clear_rect` and the natives composite *under* the frust surface; in Mode A the slot
paints nothing, the natives sit *above* it, and any frust chrome you drew over a control vanishes
behind it. The Lab tab's Sandwich section paints frust under and over native views, and its Stress
section mounts and unmounts a group of controls (`CYCLE_STEP_MS`) and toggles
`STRESS_SLOT_COUNT` slots while the same readout follows `live_slot_count()`. The
composite `NativeComponent` card on the Controls tab is one slot however many native children it owns.

**Overlays:** on macOS, run `env -u DYLD_LIBRARY_PATH FRUST_OVERLAYS=1 FRUST_DEMO_SECTION=sandwich
cargo run` inside the demo directory. On Android, build with `frust run --define FRUST_OVERLAYS=1`
in Mode A and open the sandwich page; the popover and badge show over the native views, and the
"Interleaved" checkbox shows the cover-later-slots limit. On iOS, build with
`--define FRUST_OVERLAYS=1` and launch with `FRUST_DEMO_OPAQUE=1`.
`docs/shells/manual-tests-overlays.md` has the full recipes and the recorded device outcomes.

**Desktop note:** on macOS the desktop preview (`cargo run` in the demo directory) hosts the controls
as AppKit views above the surface (Mode A). On Linux and Windows there is no host and no factory: the
slot lays out and publishes a `PlatformViewFrame` every paint that nobody consumes, so every native
control renders *nothing*. `platform_view(…).debug_fill()` (debug builds only) paints translucent
magenta so you can see where it went.

### 9.4 — The refusal fallback, and the factory trust check

`ResolvedSurfaceMode::RefusedTranslucent` fires only when the platform's compositor offers no
translucent alpha mode for the surface (stage 5), so on a phone that supports translucency you will
not see it. Read the fallback instead: `placeholder()` in
`plugins/native-widgets/src/api/builders.rs`, and the builder tests that drive `build_with_mode` with
the mode forced. Each builder renders the frust-drawn banner, and logcat or the console carries
exactly one warning naming `RefusedTranslucent`.

To watch the trust check, change
Android's `VIEW_TYPE` in `api/builders.rs` to a name outside the `dev.frust.`
prefix (`com.example.Factory`), rebuild, and read logcat — `resolveFactory`
rejects it at step (1), before any class is loaded and long before any
constructor runs, and the slots go dead instead of crashing the frame loop.
Revert; that constant is frozen for a reason.

### 9.5 — Feel the theme ladder's platform asymmetry

On the Controls tab, use `theme_toggle_demo`'s local light/dark row. On **every**
platform the L2 folds re-theme live through the ordinary `UpdateParams` path —
text colour, accent tints, corner radius, background — no remount, no flicker
of a fresh view.

Now watch platform-owned chrome: press-and-hold a native `Switch` or drag the
`Slider` either side of a flip. On **iOS** the ripple/thumb resting colours
follow, because `apply_user_interface_style` re-pins on every update. On
**Android** they stay pinned to the brightness the control was *created* under
— flip the theme, scroll it off screen for longer than `DISPOSE_AFTER_MISSING_FRAMES` painted
frames and back (a recreate through the differ's dispose/create path), and it snaps to the new
brightness. That's L1's
`Context` consumed once at construction: documented behaviour, not a bug.

## What to notice before moving on

- The stage-4 diff gate and the stage-2 epsilon are one idea at two layers:
  *never cross a boundary you don't have to*. Together they're why a native
  control costs nothing on an idle frame — which is what lets Mode B keep its
  zero-frames-at-rest property while hosting native siblings.
- Lab 7's frame gate sits upstream of all of it: the shell calls `ingest` only
  on a `Run`, so a `Skip` produces no commands by construction — and an
  unmounted control's missing streak only advances on frames that actually ran.
- The `NativeComponent` seam (`component.rs`) lets a **plugin author** mount a
  whole native subtree through this same runtime as one slot. An app crate
  can't implement it — that means naming raw `jni`/`objc2-ui-kit` types the
  plugin doesn't re-export — so app code stays on the builders, the boundary
  [NATIVE_WIDGETS_ARCHITECTURE.md](../NATIVE_WIDGETS_ARCHITECTURE.md) charters.
- The comparison cuts both ways: RN's flattening and Flutter's four Android
  modes exist because *their* default made the other case hard. Frust's sibling
  model makes the common case cheap and pushes the hard part into surface
  configuration — which is why `resolved_surface_mode()` is app-facing at all.
