# Design-System Authoring Conventions

Rules for design-system and catalog code: the authoring seam, introspection, installation, state
layers and glass.

Owning crates: `frust-widgets`, design-system plugins

Read when: writing a catalog or design-system crate, a new container, state-layer chrome or a glass
surface.

## Design-System Conventions

- **Design-system code targets `frust_widgets::authoring` (reached as `frust::authoring`), never a
  sibling design-system crate.** A baseline widget never imports `frust-glyph`/`frust-material`/
  `frust-cupertino`; the container/callback plumbing, event routing, and callback erasure every
  widget needs live in the public `authoring` module instead — the same surface the three built-in
  design-system plugins themselves consume, enforced structurally now (each is a separate crate
  whose only production dependency is `frust`, so it cannot reach anything `authoring` doesn't
  re-export); `PRESSED_OPACITY`'s `frust_material::state_layer` re-export is compatibility-only.
  `PageTransition::Custom` needs an explicit `Timing::Duration`/`Timing::Spring`
  (`Timing::ThemeDefault` falls back to the M3 default, 300ms + `Curve::Emphasized`);
  `reduce_motion` collapses it to `ReducedCrossfade` on both a programmatic pop and an interactive
  edge-swipe pop (the drag drives the alpha, and the release settles on a spring derived from the
  resolved reduced fade), and the `Custom` fn is called on neither path.

- **A new container implements `Widget::visit_children` via `authoring::visit_children!`, never by
  hand-writing an empty override.** The default (`Widget::visit_children`'s no-op) makes a container
  that skips this invisible to `WidgetTree::inspect`/devtools — its children exist in the retained
  tree but never show up in an inspector. Name every `ChildPod`-holding field to the macro
  (`visit_children!(leading, children)`); a field shape behind its own row/slot struct implements
  the toolkit's `VisitPods` trait for that struct instead and stays on the same seam (see
  WIDGETS_ARCHITECTURE.md's Data Flow).

- **A widget with a begin/end callback pair closes it from `View::teardown` with
  `ctx.defer_final::<State>`, and clears its owed flags when it does.** Fire what a cancel would
  fire, once; a removed widget gets no further event, so an unpaired begin callback otherwise leaves
  the app's state open. Only `state_mut` and `request_redraw` take effect there (see
  `docs/core/view-and-component.md`).

- **A design system installs itself via `set_default_theme` + (if it bundles fonts)
  `register_app_fonts` from an `app!` `setup` block — never `Component::init` (no kept ordering
  contract) or `set_app_theme` (pins brightness, breaking platform dark/light following); the
  app-side call that does not pin is `set_app_theme_following_platform`.** Each built-in
  design-system crate's `install()` is a caller; which of them also register fonts is recorded
  once, in [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)'s Design-System Plugins.

- **State-layer opacity has one source: `frust_material::state_layer`'s constants**
  (`HOVER_OPACITY`/`FOCUS_OPACITY`/`PRESSED_OPACITY`/ `DRAGGED_OPACITY`, M3 `StateTokens`,
  `plugins/material`) — a design-system widget imports them rather than hardcoding overlay opacity,
  taking the **maximum** of concurrently-active states, never their sum. `frust_material::list_item`
  is the reference consumer for the hover state specifically, and shows all three parts of the
  contract: it claims hover from its own uncaptured `Move` arm, latches the same hit test into
  `StateLayer::set_hovered` with a redraw gated on its changed-return, and re-syncs that flag from
  `PaintCtx::is_hovered` every paint (see `docs/CODE_STANDARDS.md`'s Interaction Semantics for the
  full convention).

- **Paint glass through `glass_surface` (or its recipe order), never a hand-rolled blur.** A
  material's `blur_radius_intent` is a Gaussian sigma in logical px, passed through unconverted: CSS
  `blur(Npx)` is sigma N, so a design source's radius-family number is converted before it lands in
  a `GlassMaterial`. Keep glass out of opacity layers (`AnimatedOpacity`, a fading ancestor): the
  blur is dropped there and only the washes paint. Each surface spends one of the per-frame
  backdrops, and a frame past the cap (`set_max_backdrops_per_frame`, default 4) is refused whole.
  Cost scales with sigma as well as count; budget both, and see `backdrop-blur-bound` in
  [LIMITATIONS.md](../LIMITATIONS.md) for measured numbers.
