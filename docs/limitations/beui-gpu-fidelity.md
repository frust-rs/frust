# Limitations: beUI GPU effects and fidelity

Not-ported components, backdrop blur, per-character text, 3D approximations and gpu_fx fidelity.

### `beui-components-not-ported` — sixteen `shader_background` variants, and named gaps across eight other components

**Observed**: `frust-beui` (beUI v2 port) leaves several upstream pieces out, each named at the
point it was found:

- `shader_background` ports 5 of 21 upstream shader slugs (`mesh-gradient`, `dot-grid`, `waves`,
  `static-radial-gradient`, `static-mesh-gradient`); the other 16 —
  `grain-gradient`, `dot-orbit`, `warp`, `water`, `voronoi`, `swirl`, `smoke-ring`, `neuro-noise`,
  `metaballs`, `god-rays`, `spiral`, `dithering`, `pulsing-border`, `color-panels`,
  `simplex-noise`, `perlin-noise` — are `DEFERRED_VARIANTS`: each is a distinct hand-written WGSL
  fragment program not yet written. The five that *are* ported are semantic
  approximations of `@paper-design/shaders-react`'s GLSL, not pixel ports — that source is neither
  vendored nor readable from here — and `dot-grid`'s cell/dot metrics are device pixels (the shader
  reads the target's texel resolution, not the window's scale factor), where upstream's grid is CSS
  px.
- `smooth-scroll`/`scroll-to`'s Lenis provider is not ported at all — frust owns its own scroll
  physics (`crate::physics`, see WIDGETS_ARCHITECTURE.md) and a second physics engine bolted on top
  would fight it; `scroll_to` ports only the eased-value half (see
  `scroll-view-no-external-offset-seam` in [scroll-physics.md](scroll-physics.md)).
- `message_bubble` ships no `MessageBubbleCollapsible` (needs a line-cap-over-arbitrary-subtree or
  a mask brush, neither of which the framework's text stack exposes) and no `render`-slot/
  interactive bubble.
- `message_scroller` ships no preview rail (no seam to read a rendered child subtree's text back
  out of a widget tree).
- `prompt_input` ships no model selector and no prompt-actions popover.
- `streaming_response` ships no completion action row (needs a clipboard seam the framework does
  not publish) and no sources disclosure (upstream folds `citations`' components into its footer;
  here `citations` composes above `streaming_response` instead, as its own slug).
- `approval_card` ships the review surface but not the multi-step question wizard (a distinct,
  larger surface left out of the port).
- `button` ships no `ButtonLink` — frust has no anchor element, so upstream's link-flavoured
  button variant is out; a navigation button here is a callback like any other.
- `knockout_bracket` ships no `knockout-wheel` — the registry bundles a second, 1,100-line
  radial-layout component behind the same slug; porting it would be a second component behind
  one name, so it is not carried.

**Applies to**: `frust_beui::components::shader_background` and the eight components above
(`scroll_animation`, `message_bubble`, `message_scroller`, `prompt_input`, `streaming_response`,
`approval_card`, `button`, `knockout_bracket`). Smaller feature- or prop-level "not ported" notes
elsewhere in the catalog (for example popover's hover-trigger mode, wheel_picker's tick sound,
tooltip's tap-to-toggle) are degradations of a shipped component, not a missing sub-component or
surface, and are out of scope for this entry.

**Why accepted**: each is a named dependency or scope boundary recorded at the point it was found,
not a regression — sixteen more hand-written WGSL programs (each needing its own GPU verification),
a second scroll-physics engine, a multi-step wizard surface, an anchor-element button variant, and
a second radial-layout component are all real follow-up scope, not oversights baked into the ones
that shipped.

**Evidence**: `plugins/beui/src/components/shader_background.rs` module docs and
`DEFERRED_VARIANTS`; `plugins/beui/src/components/scroll_animation.rs`,
`plugins/beui/src/agents/message_bubble.rs`, `message_scroller.rs`, `prompt_input.rs`,
`streaming_response.rs`, and `approval_card.rs` module docs' "Degradations" sections;
`plugins/beui/src/components/button.rs:42-43`; `plugins/beui/src/blocks/knockout_bracket.rs:46`.

### `beui-backdrop-blur-degraded` — no blur filter anywhere in the port, catalog-wide

**Observed**: `PaintScene::backdrop_blur` and the baseline `glass_surface` widget now give a plugin
a real backdrop blur (see `backdrop-blur-bound` for its limits), but `frust-beui` has not adopted
them, and no layer-filter blur exists (`filter: blur(...)` on a widget's own content; the engine's
internal filter passes are not exposed as a `frust_scene::Command`). Every one of upstream's
`backdrop-filter`/`filter: blur(...)` effects therefore still degrades the same way catalog-wide: a frosted backdrop (drawer, bottom sheet, morphing
modal, center-morph modal, command palette, expandable action bar, project folder, wallet card,
morphing search) becomes a flat wash with no blur behind it; a text/badge/number roll's blur half
(animated badge, number ticker, action-swap's `Blur` variant, checkbox exit, tooltip, select item
entrance, text-reveal/chromatic-reveal, preview rail entrance, adaptive stepper) is dropped and the
opacity/scale/translate half is kept; and the filter-driven merge effects — adaptive stepper's
upstream `Liquid` surface, popover's gooey neck and loader's `metaballs` (each an SVG blur +
contrast filter fusing shapes into one blob) — lose the soft fuse, since the scene has no filter
primitive: adaptive stepper paints each pill on its own, popover keeps the neck's geometry as one
hard-edged rounded rect, and loader draws an explicit capsule bridge between its two circles.
`morphing_tabs` is not a blur casualty: upstream's `morphing-tabs.tsx` has no gooey SVG filter to begin with, so the port's analytic
rounded-rect morph path is not a degradation of anything upstream actually did.

**Applies to**: every `frust-beui` component whose upstream source names a `filter`/
`backdrop-filter` CSS property — dozens across `components`, `agents`, and `blocks`; see each
component's own "Degradations" section for its specific blur.

**Why accepted**: adopting `glass_surface` for the frosted backdrops is a port-side change not yet
made, and `frust-shadcn`'s and `frust-material`'s drawer/sheet/dialog/popover scrims accept the same
flat wash (no LIMITATIONS entry exists for those catalogs' own instances yet, since no gate has
needed one); a layer-filter blur needs a scene-level `Command` that does not exist yet
(`frust-engine::filters` already builds and schedules the passes internally), not something a
facade-only plugin can add.

**Evidence**: `plugins/beui/src/components/adaptive_stepper.rs`, `loader.rs`, `drawer.rs`, `bottom_sheet.rs`,
`popover.rs`, `morphing_modal.rs`, `center_morph_modal.rs`, `theme_toggle.rs`,
`components/animated_badge.rs`, `number.rs`, `action_swap.rs`, `checkbox.rs`, `tooltip.rs`,
`select.rs`, `text_animation.rs`, `preview_rail.rs`; `plugins/beui/src/blocks/command_palette.rs`,
`expandable_action_bar.rs`, `project_folder.rs`, `wallet_card.rs`, `morphing_search.rs`,
`overflow_actions.rs`, `not_found.rs`, `feedback_widget.rs`, `dynamic_island.rs`,
`availability_scheduler.rs`, `swap.rs`, `expandable_tabs.rs`, `infinite_masonry.rs`,
`prediction_market.rs`, `otp_input.rs` (each "No blur" or "No backdrop blur" degradation);
`plugins/beui/src/blocks/morphing_tabs.rs` (the gooey-filter premise correction);
`docs/RENDER_ARCHITECTURE.md`'s GPU Substrate table (`frust-engine::filters`).

### `beui-per-char-text-shaping` — cross-cell typographic relationships are lost in effect text

**Observed**: `motion::chars` shapes every grapheme cell independently so it can be individually
transformed, which means every cross-cell typographic relationship a single shaped run would keep
is lost: kerning pairs no longer tighten, ligatures no longer form, and a cursive or complex script
(Arabic, Devanagari) loses the joining/reordering that makes it legible. This is inherent to the
effect, not an implementation shortcut, and the module docs restrict its own use to short display
strings for exactly this reason — never body text.

**Applies to**: `motion::chars::CharCells`/`CharCellsView` and every component built on it (the
per-letter `action_swap` cascade and `text_animation`'s `Reveal`/`Cascade` arms).

**Why accepted**: the shaping compromise is structural — the effect requires independently
transformable letters, and a single shaped run has none — and upstream (`inline-block` spans per
letter) carries the identical compromise for the identical reason.

**Evidence**: `plugins/beui/src/motion/chars.rs` module docs ("The shaping compromise, stated
plainly").

### `beui-3d-degradations` — the 2D approximation is the default build's behaviour and every opt-in's runtime fallback; five components lift it behind `gpu-effects`

**Observed**: `tilt_card` (perspective tilt) paints an affine shadow slide instead of a true
perspective transform; `wheel_picker` (an iOS-style drum) and `cylinder_carousel` render a 2D
cylinder projection rather than a real 3D drum; `project_folder`'s file fan and `wallet_card`'s
account-switcher fan are 2D approximations of upstream's layered/perspective originals — none
composites a real depth buffer or a perspective projection matrix. That is still every one of the
five's only behaviour in a default build and the runtime fallback of every opt-in: the non-default
`gpu-effects` feature (`plugins/beui/src/gpu_fx`) adds a genuinely projected quad substrate, and
each component takes it only through an explicit, never-auto-on opt-in
(`TiltCardView::gpu_face`, `WheelPicker::gpu_drum`, `CylinderCarouselView::gpu_cylinder`,
`ProjectFolderView::gpu_fan`, `WalletCardView::gpu_fan`). What stays true even with the feature on
and a device reachable: a widget subtree is never perspective-transformed — the substrate tilts
only a face it renders itself (a colour, a gradient, or a caller-owned texture), so every
component's own text, avatars, and captions keep compositing flat under `Affine`, opt-in or not.

Turning an opt-in on also changes what four surfaces are, each a consequence of that face boundary.
`wheel_picker::gpu_drum` and `cylinder_carousel::gpu_cylinder` seat a plate behind every row or ball
that upstream's CSS 3D scene never paints (a transparent drum or wall would project nothing), and
the wheel's plate and its 2D label projection disagree by a few percent near the cutoff, where both
are masked to near-zero alpha, because the plate is projected by the substrate's camera and the
label is scaled by the component's `PERSPECTIVE` constant. `project_folder::gpu_fan` composites
every sheet's plate into one target before painting captions over it, so a caption a nearer
sheet's translucent fill would dim in the flat pile reads at full strength once the fan is
projected. `wallet_card::gpu_fan` fans the account switcher's open-panel rows, since upstream has
no card stack to fan.

**Applies to**: `frust_beui::components::tilt_card`/`wheel_picker`/`cylinder_carousel`,
`frust_beui::blocks::project_folder`/`wallet_card`, and their `gpu_face`/`gpu_drum`/`gpu_cylinder`/
`gpu_fan` opt-ins.

**Why accepted**: a widget subtree cannot be perspective-transformed by any path this substrate
offers — that boundary is structural, not a scoping gap — and the 2D approximations read correctly
on their own at the sizes and interaction distances these components are used at, which is why the
3D surface stays an opt-in enhancement rather than becoming the default. Rig coverage is uneven:
proven on Linux, an NVIDIA T400 over Vulkan, by `plugins/beui`'s own `#[ignore]`d GPU read-back
tests (`gpu_fx::card3d`/`cylinder`/`fan`/`quad3d` test modules);
`examples/beui-demo/README.md` records the GPU Effects page's own run as owed. Metal is expected to behave the same — the
substrate reaches the GPU only through `frust::gpu`, with no backend-specific code of its own — but
unverified until a Mac runs it. beUI keeps acquisition closed on Android and iOS, where every shell
publishes a device but its passes and target pool do not yet rebuild on a device change, so every gpu-effects variant renders its 2D
path there.

**Evidence**: `plugins/beui/src/components/tilt_card.rs`, `wheel_picker.rs`,
`cylinder_carousel.rs`, `plugins/beui/src/blocks/project_folder.rs`, `wallet_card.rs` module docs'
"Degradations"/"The true-3D ..." sections (`wheel_picker.rs`: "The drum grows a surface it did not
have", "The plate and its text disagree slightly at the horizon"; `cylinder_carousel.rs`: "The stage
grows a wall it did not have"; `project_folder.rs`: "An overlapped caption stops being dimmed";
`wallet_card.rs`: "A premise correction"); `plugins/beui/src/gpu_fx/mod.rs` module docs ("What it
still cannot do"); `examples/beui-demo/README.md`'s
"GPU Effects" section (T400 substrate coverage, Metal owed).

**Trigger for removal**: the widget-subtree boundary is permanent (a new renderer capability,
not a fix, would lift it) and stays out of scope for removal; the rig-coverage half closes once
`gpu_fx` rebuilds its passes and target pool on a device change, so `GpuFx::availability` stops
answering `NoDevice` on Android and iOS, and a Mac records a Metal pass of the GPU Effects page.

### `beui-gpu-fx-face-fidelity` — every `gpu_fx` face is logical-resolution, square-cornered, and glare is a linear ramp

**Observed**: three fidelity limits hold across every `gpu-effects` opt-in, all substrate-wide
rather than per component: (1) a target is allocated in logical pixels — one texel per logical
pixel, with no scale-factor axis at the paint seam — so the composite upscales like any other
unscaled raster on a HiDPI surface; placement is texel-exact only when the card's own sides are
integral — `card3d::target_for` forces each axis's overscan margin to an even texel count
(`even_margin`, which rounds the card's own side up (`original.ceil()`) before taking the margin,
so the margin comes out an even texel count even for a fractional side), so a zero-tilt face's
texel grid lands on the device pixel grid with no half-texel offset when the card's side is
already integral — but flex layout can hand a component a fractional side, and for one of those
the composite resamples like any other fractional-origin paint; (2) a face is a
`QuadFace::Solid`/`Gradient`/`Texture` fill only, and always square-cornered, since a rounded clip
is a rectangle in scene space and a tilted or turned face is not one; (3) `tilt_card`'s
pointer-tracking glare has no radial-gradient `QuadFace` to reach for, so it degrades to a linear
ramp aimed at the pointer rather than a true radial falloff.

**Applies to**: every `gpu_fx`-rendered face (`tilt_card::gpu_face`, `wheel_picker::gpu_drum`,
`cylinder_carousel::gpu_cylinder`, `project_folder::gpu_fan`, `wallet_card::gpu_fan`) for (1) and
(2); `tilt_card`'s glare specifically for (3).

**Why accepted**: each is a primitive limit of the substrate itself, not a per-component
shortcut — `PaintScene` publishes no HiDPI-aware scale factor at the external-texture seam,
`QuadFace` has no rounded-rect clip that survives a projective transform, and `QuadFace` has no
radial-gradient variant — and at card/plate scale the differences (a HiDPI upscale, a squared-off
corner behind whatever rounded 2D clip sits around it, a linear rather than radial glare) read
close enough that a bespoke fix per component was not justified.

**Evidence**: `plugins/beui/src/gpu_fx/card3d.rs` module docs ("One target texel is one logical
pixel", "and why a face is still pixel-exact at rest" — the integral-side qualifier, "The glare is
a linear ramp, not a radial one") and `target_for`/`even_margin` (the even-margin,
no-half-texel-offset guarantee, and `even_margin`'s `original.ceil()` before taking the margin);
`plugins/beui/src/gpu_fx/quad3d.rs`'s `QuadFace` enum; `plugins/beui/src/components/tilt_card.rs`
("The face is rendered at logical resolution", "The face has square corners");
`plugins/beui/src/components/wheel_picker.rs`, `plugins/beui/src/components/cylinder_carousel.rs`,
`plugins/beui/src/blocks/project_folder.rs` (each "The plate(s) have square corners").

**Trigger for removal**: a paint-seam scale-factor axis for offscreen targets, a projective
rounded-rect clip in the substrate, and a `QuadFace::RadialGradient` variant — three independent
renderer additions, none currently planned.

### `beui-gpu-fx-depth-and-pooling` — a translucent face writes depth like an opaque one, and the target pool over-allocates small faces

**Observed**: three mechanics bound every `gpu_fx` scene.

- **(a) Translucent faces write depth.** A `Quad3dScene::depth` attachment writes depth for a
  translucent face as it would for an opaque one, so a scene wanting faces to blend has to submit
  them in the right order. The wheel drum, carousel wall and wallet switcher sort nearest-first (a
  far-then-near submission would blend a translucent plate twice and darken every overlap); the
  folder fan keeps the caller's back-to-front order, because a nearer sheet blends over a further
  one and that order is the only signal the pile has.
- **(b) One binding per pass, not per surface.** With two engine-tier surfaces live, the second
  surface's `record` sees the generation the first already recorded, so that surface never receives
  the bind and composites nothing under its `SceneTextureId`.
- **(c) A coarse, per-component target pool.** `pool::TargetPool` rounds every offscreen target up
  to a 256 px square, so a small face still occupies a full 256 px texture, reaps a key unused for
  120 frames, and refuses a target past `min(4096, max_texture_dimension_2d)` or one the device
  rejects. A component commits to the 3D path in paint, on the UI thread, against the 4096 policy cap
  alone; the device-limit refusal comes later on the render thread, so such a face silently never
  appears, with no 2D fallback for that extent. Each component owns its own pool with no aggregate
  budget, so a colour plus `Depth24Plus` target at the 4096 px ceiling (on the order of 100 MB) is a
  per-component worst case. `Quad3dRenderer` is built once per component instance, so two live
  instances each pay their own pipeline-compile cost on their first frame.

**Applies to**: every `gpu_fx` consumer; (a)'s nearest-first sort to `cylinder_carousel::gpu_cylinder`,
`wheel_picker::gpu_drum` and `wallet_card::gpu_fan`, its back-to-front order to
`project_folder::gpu_fan`; (b) only when a process drives two engine-tier surfaces.

**Why accepted**: (a) the order is geometry-specific by design, so no single rule serves both. (b)
every shipped shell drives one engine-tier surface per process. (c) the 256 px quantization and
120-frame reap mirror `frust_gpu::effects`' own texture pool, a refused target draws nothing instead
of panicking, the device limits are not published through the facade for a paint-side check, no
shipped component drives more than a handful of targets, and sharing one renderer per device would
serialize concurrent `record` calls.

**Evidence**: `plugins/beui/src/gpu_fx/cylinder.rs` and `fan.rs` module docs; `card3d.rs`
(`fan_scene`, `target_for`); `quad3d.rs` ("Depth", `Quad3dRenderer`); `schedule.rs` (`PassState`,
`ExternalPass::record`); `pool.rs` (`TARGET_QUANTUM`, `MAX_UNSEEN_FRAMES`, `MAX_TARGET_SIDE`,
`TargetPool::acquire`, `create_target`).

**Trigger for removal**: none planned for (a) or the pool's quantization, reap and per-instance
compile. The render-thread refusal in (c) ends when the facade exposes the live device's limits to
widgets; (b) ends with a per-surface `Binding` keyed by `ExternalFrame::drain_id`, or the first
shell that keeps two engine-tier surfaces live.
