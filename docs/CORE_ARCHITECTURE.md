# Frust - CORE Architecture

## Overview

CORE is the framework's declarative-to-retained spine and public API surface. It covers five
crates: `frust-core` defines the `View`/`Widget` lifecycle, layout, event routing, and the
`Component` state boundary; `frust-scene` is the renderer-agnostic vector display-list seam;
`frust-reactive` is the leaf signals/tasks/executor substrate; `frust-paths` is a tiny leaf
resolving data/cache directories; and the `frust` facade curates all of the above into the one
declarative `app!`/`Component`/`View` API that application code depends on.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how CORE relates to the other units.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-core::view` / `widget` | `View` (per-frame declarative descriptor) and `Widget` (retained tree element: layout/paint/event) — the core declarative/retained trait pair |
| `frust-core::app` / `tree` | `RenderRoot` owns the widget tree and theme, driving the rebuild → layout → paint → event pass; `WidgetTree`/`RenderRoot::inspect()` expose a read-only pre-order snapshot for external tooling. `app/` splits into `metrics`, `config`, `session`, `rebuild`, `layout`, `paint`, `semantics` and `dispatch` (tests by family under `app/tests/`); `RenderRoot::event` in `dispatch.rs` is an orchestrator over named steps, the last of which offers a declined `Key` onward (see Keyboard Shortcuts and Traversal) |
| `frust-core::component` | `Component`/`ComponentView`/`ComponentWidget` — a stateful-widget analog with retained state and its own reactive `Owner`. Under the opt-in `hotpatch` feature `ComponentWidget` is `repr(C)` and carries a `SeamWitness` first (see the `hotpatch` row) |
| `frust-core::retained` | `RetainedLedger`/`RetainedEntry` (`from_entries`, keyed by `RetainedKey`) — the renderer's resident-key ledger (each retained page's key, extent and scale as rasterized), published by the shell after submit and threaded into every paint through `PaintCtx::with_retained_ledger`; empty until a shell publishes |
| `frust-core::hotpatch` (feature `hotpatch`) | The hot-patch seam. `build_erased::<C>` routes `Component::build` through the jump table and erases the view **inside** the hot function (L1: the return type crossing the patch boundary is the fixed `Result<AnyView<State>, LayoutMismatch>`; the call carries the `// erasure: keep hot-patch boundary type must be layout-fixed` tripwire marker). `init` never goes through it and never re-runs on a patch. A `SeamWitness` (size/align of `C::State` and `C`) is written by the image that creates the state and checked before any `C`-generic code touches it; on a difference the toucher calls `report_layout_mismatch` and backs off — `rebuild` is skipped, `teardown` does not proceed, and `Drop` disposes the owner but leaks the state box (`mem::forget`) because `ComponentWidget` stores it as `Option<Box<State>>`, keeping `frust-core` `unsafe`-free. This witness (L2) covers only components hosted in their own `Box<dyn Widget>` (including a typed child pod); inline hosts (`Either`/`EitherOfN`, an app `View` whose `Element` embeds a child element) are covered by the host's layout gate (L3) alone, and soundness rests on L1 plus L3, with L2 a backstop. `set_patch_listener(Arc<dyn Fn() + Send + Sync>)` registers a callback (appended, not replaced) that runs on the thread that applied the patch and must only signal; each shell supplies one, see [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md). `set_anchor` registers the app's `__frust_hotpatch_anchor` (defined by `frust::app!` in debug builds, registered through a `#[doc(hidden)]` facade fn that is a no-op without the feature) |
| `frust-core::sliver` | The sliver layout protocol, opt-in beside `Widget::layout` and never inside it: `SliverConstraints` in, `SliverGeometry` out (Flutter's `RenderSliver`), `ScrollAxis`/`GrowthDirection` (Forward only)/`ScrollDirection`, and the `SliverWidget` trait; consumed by WIDGETS' sliver viewport |
| `frust-core::event` / `animation` / `semantics` | Input/gesture routing, animation curve vocabulary, window insets (incl. window-control corners), and pull-based accesskit semantics (`RenderRoot::focus_info` -> `FocusInfo`, `SemanticsCtx::has_focus`: baseline Button, Checkbox, Radio and Slider publish their focused node; `SemanticsAction`, a platform action routed to the widget that published its target — see Data Flow's Accessibility actions). `event/` splits into `pointer`, `key`, `ime`, `input`, `flags`, `pass`, `contact` and `ctx` |
| `frust-core::shortcuts` | `Chord` (spec parsing and display), `ShortcutDecl`/`ShortcutId`/`ShortcutScope`/`ShortcutHint`, the app menu vocabulary (`MenuCommand`/`MenuTrigger`), the per-paint table of shortcut and menu-handler declarations the root matches declined keys and menu activations against, and the ambient `shortcut_hints()` reader — see Keyboard Shortcuts and Traversal |
| `frust-scene::scene` / `builder` | `Scene`/`SceneBuilder`/`Command` — the renderer-agnostic vector display list consumed by `frust-render`. `Command::SceneTexture { id, dest, transform }` draws a caller-owned GPU texture scaled to fill `dest`; `id` is opaque scene-layer data (the same precedent `ShaderProgram`'s own id sets) only the render backend resolves — an unregistered id draws nothing. `Command::ShaderQuad`'s fragment-shader output is treated as premultiplied alpha and rendered by the engine into such a texture ahead of the scene pass |
| `frust-scene::glyph` / `shader` | Carries shaped text and opaque WGSL shader handles from `frust-text` through the `Scene` |
| `frust-reactive::runtime` | Process-wide `ReactiveRuntime`: background executor, root `Owner`, and the `FrameWaker` rebuild-wake bridge |
| `frust-reactive::tracked` | `TrackedScope` — dependency tracking that wakes the shell when a tracked signal it read later changes |
| `frust-reactive::repaint_scope` | `RepaintScope` — `TrackedScope`'s sibling subscriber whose change only runs a callback: it never marks signals dirty and never fires the `FrameWaker`, so it forces no rebuild |
| `frust-core::repaint` | The process-wide repaint request: `request_repaint()` (any thread) advances a monotonic `repaint_generation()` and runs the shell's `set_repaint_hook` wake once per owed edge; the shell's `take_repaint_owed()` drain re-arms it |
| `frust-reactive::task` / `time` / `deep_link` / `back` / `app_lifecycle` | `AsyncValue`/`use_task` heavy-work idiom, `time`: main-thread sleep / Timer; callbacks under the arming owner, plus process-wide deep-link, back-press and app-lifecycle sources (`app_lifecycle` is a Flutter-parity state machine, see App Lifecycle) — each delivered `DeepLink` carries a monotonic per-process `sequence`; consumers dedupe a delivery by comparing `sequence`, not the URL text |
| `frust-paths::lib` | Per-platform data/cache-dir resolution (including a macOS legacy-XDG read-through fallback and an Android install slot the Android shell fills from `Context.getFilesDir()`/`getCacheDir()` at `nativeInitPlatform`) and an atomic-write helper for desktop and mobile shells; `data_dir`/`cache_dir`/`atomic_write` reach apps as `frust::paths` |
| `frust::lib` (facade) | Curates core/widgets/theme/reactive/shells into one flat API via `app!`/`run`/`Component`, plus `frust::authoring` — the widget-authoring vocabulary (trait lifecycle, child/event plumbing, geometry) an app needs to implement its own `View`/`Widget` pair without a direct dependency on `frust-core`/`frust-scene`/`frust-text`/`kurbo`/`peniko`, and `frust::paths` (the platform data/cache dirs and atomic write). The facade-only `test-support` feature (enabled from `[dev-dependencies]`) exposes `frust::testing`: `Tester`, a retained headless driver over the app's own state (the `frust-reactive` `test-support` virtual clock, `install_virtual_clock`/`advance`, driven by `pump`; scripted pointers; semantics finders), `Tester::repaint` (the headless paint-only frame), and the one-shot helpers `semantics_of` / `scene_of` / `scene_of_with`; a recorded `BackdropBlur` count is an upper bound on what counts toward the backdrop cap. The feature also forwards `frust-core/test-support` (`PaintCtx::for_test`), so an out-of-tree crate can test `Widget::semantics` and `paint`. With the `gpu` feature, `app!(Root, gpu_features = { .. }, ..)` (first key, combinable with `setup`/`desktop`) requests optional device features: desktop in the generated `main` before the run, web first in the state factory, Android/iOS through the `@pre_init` prefix of `android_app!`/`ios_app!` evaluated before shell init |

## Layer Dependencies

Within CORE, dependencies form a strict internal chain: `frust-paths` and `frust-reactive` are
leaves (no dependency on any other CORE crate); `frust-scene` depends only on `kurbo` and `peniko`;
`frust-core` depends on `frust-scene` plus `tree_arena`, `kurbo`, `peniko`, `accesskit`, and
`reactive_graph`, plus an optional edge to `frust-hotpatch` (feature `hotpatch`, opt-in and never default; the feature chain is in [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md) § Layer Dependencies); the `frust` facade sits on top, depending on `frust-core`, `frust-reactive`, and
(conditionally) the shell crates.

`frust-core`'s dependency on `reactive_graph` is direct rather than routed through `frust-reactive`
— the one CORE crate besides it touching the reactive library — keeping `frust-reactive` a true leaf
while `frust-core` drives the tracked-scope machinery its render loop needs.

`frust-scene` exposes only `kurbo`/`peniko` types in its public API; this is the CORE side of the
scene-layer purity boundary enforced against `frust-render` (see
[ARCHITECTURE.md](ARCHITECTURE.md)). `frust-paths` is consumed by shells, plugins and (through the
facade's `paths` module) apps; its leaf charter and cross-unit callers are in the index. On macOS,
`data_dir()`/`cache_dir()` resolve under `~/Library` (XDG vars never override it) and read through,
never migrating, to the legacy XDG location when only it holds the app's `app_stem()` directory;
`plugins/database` and the desktop pipeline cache use `legacy_data_dir()`/`legacy_cache_dir()` for
their own file-level read-through (only the database site has run against a real `~/Library`). On
Android they resolve the slot the shell installs at `nativeInitPlatform` (`install_android_dirs`,
first-wins, absolute paths only), answer `None` before it and never consult `HOME`/`XDG_*`. The
facade's dependency on WIDGETS and SHELLS crates is the facade/plugin boundary described in the
index; CORE itself never depends on either.

## Data Flow

- `Component::build` runs each frame inside a tracked reactive scope, producing a `View` tree that
  `RenderRoot` diffs into the retained `Widget` tree. It returns `impl View<Self::State>`;
  `ComponentView`/`ComponentWidget` erase the result with `AnyView::new` before storing it.
  - **Erasure sits at API boundaries, not call sites.** `AnyView::new`/`any()` is idempotent (an
    argument already an `AnyView<State>` is returned unchanged via a `'static` downcast), so
    `any(any(v))` is one box. Authoring code writes `any()` only where branches of different
    concrete types must unify; widget APIs take `V: View<State>` and erase internally (see
    WIDGETS_ARCHITECTURE.md's *Erasure at the API Boundary*).
  - **Child lists are sequences, erased once inside the container.** `ViewSeq<State, M>`
    (`frust-core`, re-exported as `frust::ViewSeq`) is implemented by a single `View`, a tuple
    of up to 12 views (nest tuples beyond 12), `Vec<V>`, `[V; N]`, `Option<V>` (`None` drops its
    slot, exactly like `.when_some()`), and `views(iter)` for an iterator; `M` is an inference
    marker callers never name (`fn children<M>(.., c: impl ViewSeq<State, M>)`). The container
    calls `extend_views` into its existing `Vec<AnyView<State>>`, so a tuple costs one
    allocation and each element is erased exactly once. Identity inside a tuple is positional —
    keyed reconciliation still needs a `Vec` of `keyed(..)` children.
  - **Two-arm bodies stay typed with `Either`.** `frust_widgets::Either<L, R>` /
    `either(cond, || l, || r)` (WIDGETS, re-exported by the facade) returns `impl View<State>`
    from an `if`/`else`; its `EitherWidget` delegates every pass to the live arm, an arm swap
    tears the old arm down and rebuilds (state dropped, `LAYOUT | PAINT`), and because both arms
    share one element type the view raises `mark_focus_orphaned` itself on a swap under focus.
    `EitherOf3`..`EitherOf8` give three to eight arms with the same swap semantics; nine or more
    stay `AnyView`.
  - **Driver closures erase explicitly.** The opaque `build` return captures the `&self`/
    `&mut State` borrows, so a closure that hands the result out (the facade's `run*` drivers, the
    `app!` android/ios/web arms, test drivers) wraps it: `move |s| AnyView::new(root.build(s))`.
  - **Reconciliation identity is unchanged:** position/key plus a downcast to the concrete element
    `TypeId`. That `TypeId` is the concrete widget type only while no wrapper view re-boxes an
    `AnyView` (`type Element = Box<dyn Widget>` forwarding to an inner `AnyView`; in-tree only
    `ReorderableListView`): such a wrapper hides inner type swaps from the check — see
    LIMITATIONS.md `focus-wrapper-erasure-swap-blind`.
- `RenderRoot::layout` threads box constraints down and sizes up through the widget tree, kept
  renderer- and text-crate-agnostic via a type-erased text context. Layout is skipped per pod:
  `ChildPod::layout_child` returns the recorded size without calling `Widget::layout` unless the
  pod is dirty, its constraints differ from last time's, the root's `layout_epoch` moved, or the
  window insets it sees changed. A pod (and every pod above it) turns dirty on a rebuild returning
  `LAYOUT` or a widget swap, `ChildPod::widget_mut` access (`widget_mut_for_rebuild` does not), a
  paint `request_layout`/`request_frame` (plus one trailing paint, so the landing frame is laid
  out), a consumed event or redraw request, and `EventCtx::request_layout`. Each of those channels
  also folds `LAYOUT` into the root's pending change flags (`RenderRoot::event` for the event-side
  marks, `RenderRoot::paint` for the paint-side ones), so a shell that runs layout only when
  `take_change_flags().needs_layout()` is true runs the pass that reaches the dirtied pods; the one
  exception is a paced-only (`TickClass::CosmeticLoop`) frame request, which marks its pods but
  folds nothing so frame-gate pacing keeps working (the next pass that runs lays those pods out),
  and the trailing landing paint folds once. The root bumps the
  epoch, forcing a full pass, on a theme swap, insets change, window-size change and a dirty
  floated overlay pod. `RenderRoot::set_layout_skip(false)` disables skipping;
  `set_layout_audit(true)` runs a debug two-pass comparison (skipped vs forced geometry), logging
  `layout-audit:` warnings and counting `layout_audit_mismatches()`. The widget-side contract is
  the `Widget::layout` rustdoc.
- A widget offers the sliver protocol through `Widget::as_sliver` (default `None`); `Box<dyn Widget>`
  and `ComponentWidget` forward it (a component answers as its own sliver face and lays out through
  its inner pod). A viewport calls `ChildPod::layout_sliver_child(ctx, &SliverConstraints)`: `None`
  for a box child (the caller adapts it, e.g. with `as_box_constraints()`); for a sliver it records
  the geometry (`ChildPod::sliver_geometry`) and sizes the pod to `(cross_axis_extent,
  paint_extent)` in axis terms, so contains, paint and semantics use the painted extent. It follows
  the same skip rule as `layout_child`; a layout under one protocol clears the other's key, and a
  geometry carrying `scroll_offset_correction` leaves the pod dirty. Debug builds check constraints
  and geometry with `debug_assert_valid` (Flutter's invariants, 1e-10 tolerance).
- `RenderRoot::paint` walks widgets into a renderer-agnostic `Scene`, later encoded for the GPU by
  `frust-render` (RENDER unit). `PaintCtx::origin` is the widget's **absolute window-space** origin:
  each `ChildPod::paint_child` accumulates it by adding the child's parent-relative offset to the
  parent's already-absolute origin; `ChildPod::origin` itself stays parent-relative.
- Paint dirtiness drives retained layers. Each pod tracks whether anything reached it since its last
  paint (a PAINT/LAYOUT rebuild, layout, a frame request, a consumed event) and the pass carries a global
  paint epoch (theme, insets, window size, surface translucency). `PaintCtx::subtree_clean(pod)` answers
  for the *child*, `retained_enabled()` says brackets are allowed (switch on and a ledger threaded), and
  `paint_publications()` counts paint-time side-channel publications (IME, platform view, input shield,
  overlay, shortcut, selection toolbar, hero) so a boundary can tell its body must repaint every frame.
  `RenderRoot::set_retained_layers` is the kill switch (a shell wires `FRUST_NO_RETAINED_LAYERS`; off,
  every pod is unclean and boundaries paint plain) and `set_retained_ledger` accepts the shell's ledger.
  `RenderRoot::paint` mints a monotonic paint serial (1 on first paint, +1 per paint), readable as
  `PaintCtx::paint_serial()` and reported on `PaintOutcome.paint_serial`. `RetainedLedger.frame` is the
  serial of the last scene whose retained commit the renderer completed (`RetainedLedger::covers(serial)`);
  `PaintCtx::retained_available(key, extent, scale, recorded_serial)` answers only when the ledger covers
  the serial the page was recorded under. A hover-link change (claimant pod) or focus-epoch advance bumps
  the paint epoch at the start of paint, so every boundary re-records once per transition (same-claimant
  moves cost nothing).
- `RenderRoot` keeps a **scaled animation clock**: `PaintCtx::frame_time()` is that clock and `PaintCtx::input_time()` the raw
  shell clock (gesture timers, velocity stamps, caret blink). The scale is one process-wide value, `set_animation_time_scale(f64)
  -> bool` / `animation_time_scale()`, accepting `MIN_ANIMATION_TIME_SCALE` (0.01) ..= `MAX_ANIMATION_TIME_SCALE` (100.0) and
  refusing anything else (tests override it per thread behind `cfg(test)`/`test-support`); after a run at another scale the
  scaled clock keeps a permanent offset from raw time. `AnimationController::velocity()` reports value units per second of scaled
  animation time at the last advance (0 idle, never NaN); `spring_to(target, SpringDesc)`/`spring_to_with_velocity` retarget from
  the current value carrying velocity (a non-finite input is a no-op; `forward()` always settles Completed and `reverse()`
  Dismissed); a gesture's release velocity is measured on the raw input clock, equal to the animation clock at scale 1.0.
- The `feedback` module is the haptic seam: a `#[non_exhaustive]` `HapticFeedback` vocabulary (`Selection`,
  `Light`, `Medium`, `Heavy`, `Success`, `Warning`, `Error`), a `HapticSink` fn pointer installed with the
  last-wins `set_haptic_sink`, and `perform_haptic()` (a no-op without a sink; `haptic_sink_installed()`
  probes). Core never links a platform plugin: the app wires one (see
  [PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md)). Re-exported flat from the facade and `frust::authoring`.
- A paint pass also carries a frame-request contract: `PaintCtx::request_frame` (`TickClass::Transition`, unpaced) marks the pass
  every-vsync (a max-lattice — any `Transition` request wins over a concurrent `CosmeticLoop` one);
  `request_frame_paced`/`request_frame_paced_at(interval)` (`TickClass::CosmeticLoop`) marks it merely throttleable and folds
  `interval` onto a separate MIN-lattice (tightest interval wins, so a fast shimmer beside a slow caret paces the frame at the
  shimmer's rate; a bare `request_frame_paced` folds in `Duration::ZERO`, meaning "at the theme's own rate"). Both aggregates
  surface on `PaintOutcome` (`needs_frame_paced_only`, `paced_interval`) for the shell's frame gate to resolve against the active
  theme's `cosmetic_loop_rate` (see SHELLS_ARCHITECTURE.md).
- `RenderRoot::event` routes input through the retained tree, tracking capture/focus without a separate registry. Events fall into
  three routing classes: hit-tested (pointer/scroll), focus-routed (`Key`/`KeyUp`/`Ime`/`EditCommand`, `is_focus_routed()`,
  delivered down the recorded focus path to whatever widget holds focus *at delivery* — a clipboard verb belongs here because it
  is *about the selection*, which lives wherever focus is), and **broadcast** — `Housekeeping`, `Overlay`, `Shortcut`,
  `ShortcutReleased`, `Semantics` and a file drop's `FileDropPhase::Ended` follow-up, events every container forwards ahead of its
  capture/focus/hit-test logic and never consumes. A broadcast reaches every child except `Shortcut`, which a container narrows to
  the children that take input (a navigator's Current page, an `IndexedStack`'s selected child) so a hidden declarer never
  answers. An unhandled `Key` goes on to the declined-key chain (see Keyboard Shortcuts and Traversal). Per pointer event,
  `ChildPod` records the smallest hit-testing pod (`Widget::hit_test_self`; layout wrappers opt out) for
  `EventCtx::track_pointer_hits`, a pass-scoped side channel.
- **Accessibility actions.** `RenderRoot::perform_accessibility_action_with_data` (`perform_accessibility_action` without data)
  synthesizes `Click` and `Focus` as pointer input at the node's centre; any other action is an `InputEvent::Semantics`
  broadcast of a `SemanticsAction { target, action, data }` that only the pod which published `target` answers, reading the
  node's push order in it from `EventCtx::semantics_slot()`. It is refused when the node is absent, does not advertise it, is disabled,
  or sits outside the topmost open modal surface; one inside rides `OverlayEventKind::Semantics` through the main tree to the
  owner's slot (component state and reactive owners apply), refused if no owner delivers it. `handled` means the owner answered.
- `RenderRoot::rebuild` dispatches a `Housekeeping` broadcast when a per-thread flag
  (`mark_pending_result_flush`/`take_pending_result_flush`) is set — the seam a widget uses to run a deferred callback that needs
  `&mut State` but was queued during the state-free view diff (a navigator's pop-result and `frust-widgets`' gesture long-press
  latch are the shipped producers; see WIDGETS_ARCHITECTURE.md). It then re-runs the root component's `build` + the view diff so
  the same frame reflects the mutated state, bounded at `MAX_PENDING_RESULT_FLUSH_PASSES` (3) passes; a remainder past the cap
  folds into `paint`'s `needs_frame`. A `needs_redraw` the dispatch reports folds into `ChangeFlags::PAINT` and the
  deferred-frame flag, so a flushed callback whose only effect is `EventCtx::request_redraw` still wakes the mobile frame gate and
  the desktop `Wait` loop; `has_pending_result_flush`, a non-draining peek, feeds the gate's `deferred_callbacks_pending` input.
- Every per-thread mark, registry and id counter in this crate is a field of one private `CoreLocals` struct behind a single
  `thread_local!` static (`thread_state.rs`; the reactive, widgets, facade, shell-common and native-widgets crates each keep
  one such struct): on Android each static takes one of the process's 128 pthread keys. Once a thread's teardown starts
  destroying the struct no field is reachable (`with` panics, `try_with` returns `None`), so a `Drop` path uses `try_with`.
  App and plugin code that needs per-thread state without a key declares `frust::thread_slot!` statics of `frust::ThreadSlot<T>`.
- A tracked signal write wakes the shell via the process-wide `FrameWaker`, triggering the next rebuild.
- `request_repaint()` asks for paint only: no build, no layout, no frame loop of its own. `RenderRoot::repaint_pending` peeks it; when the generation moved, `RenderRoot::paint` advances the paint epoch (every retained boundary re-records for that frame) and the semantics generation (semantics republish without a rebuild). It is not per-widget: every live root repaints its whole tree once. The facade's `repaint_on(read)` bridges signals to it — an owned `RepaintBinding` over a `RepaintScope` requests a repaint on every write to a signal `read` read, until dropped.
- `Component::init`/`teardown` creates/disposes a per-instance reactive `Owner` nested under its parent's.
- The `frust` facade re-exports core/widgets/theme/reactive as one flat API, bridging widgets and reactive via its own glue
  modules so neither depends on the other — e.g. `router_glue`'s `RouteObserver`, a `Copy`/`Send`/`Sync` reactive face over
  `frust-widgets`' signal-free route-state publish (`NavigatorView::on_route_change`), reachable via `provide_context` and
  attached with `.observe(view)`; `RouterDeepLinks::routes()` hands out the one wired to its own router.
- **Multi-contact pointer routing.** A `PointerId` (`PointerSource::Mouse`/`Touch` plus a slot) names a live contact;
  `PointerEvent` itself carries no identity. A shell reports a non-mouse contact as `InputEvent::PointerContact { pointer_id,
  event }`; the root unwraps it and delivers the plain `InputEvent::Pointer` a widget already handles, with
  `EventCtx::pointer_id()` reporting which contact it was (`PointerId::MOUSE` for a bare `Pointer`). With no live capture, slot
  `0` is hit-tested exactly like the mouse and a capture taken on its `Down` latches that id as the claimant; slot ≥ 1 is dropped.
  While a capture is live, the claimant's events take the captured path as usual; another contact reaches only the captor — the
  widget that called `EventCtx::capture_contacts()` on its capturing `Down` — and nothing above it on the active path: each
  intervening container is handed an inert `InputEvent::Overlay` broadcast instead of running its own pointer handling, while the
  real event rides alongside, re-based into each pod's space (`ChildPod::event_child`/`walk_secondary`/`dispatch_local`); where a
  container does not forward broadcasts to its children (an overlay owner whose captured pod is a floated surface), the real event
  falls back to ordinary delivery to that child alone. Only the claimant's `Up`/`Cancel` releases the capture. A per-thread
  `ContactPass` guard brackets each root dispatch with the contact identity and opt-in flag so both survive a `ComponentWidget`
  boundary's fresh `EventCtx`. A container that takes a gesture over from a captured child releases it through
  `EventCtx::release_captured_child`, not `ChildPod::set_active(false)` directly: the claimant keeps the capture until its own
  `Up`/`Cancel`, but the captor's contact opt-in ends (`capture_contacts` clears) when the released subtree held it.
- **Scale gestures.** `InputEvent::Scale(ScaleEvent { phase, scale_delta, focal, velocity })` (`ScalePhase::Begin`/`Update`/`End`)
  is hit-tested and bubbles exactly like `Scroll`; `OverlayEventKind::Scale` is its floated-surface mirror, and
  `InputEvent::position`/`translated`/ `transformed` cover both new variants alongside the existing ones.
- **Desktop file drop.** `InputEvent::FileDrop(FileDropEvent { phase, position, paths })` (`FileDropPhase::Hover`/`Drop`/`Cancel`)
  is hit-tested and bubbles by `position` exactly like `Scroll`, so a container routes it with no change of its own. It is
  deliberately **not** routed through the overlay pre-pass: a native OS drag is a window-level signal with no floated-surface
  concept on the platform side, so it is hit-tested straight against the main tree — a drop target living inside a popover is a
  gap this does not close (see `file-drop-desktop-only` in [LIMITATIONS.md](LIMITATIONS.md)). Only `frust-shell-desktop` publishes
  it today (see [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md)); Android, iOS and web publish nothing. Every `Drop` or `Cancel`,
  handled or not — it may resolve over a region with no drop target, or be handled by one widget while the drag opened state in
  another — is followed by `RenderRoot::event` in the same call with `FileDropPhase::Ended`, a positionless broadcast
  (`is_broadcast()`), so all state the drag opened (`frust-widgets`' external drag sessions, one per coordinator) ends; answering
  it must be idempotent. Dropped `paths` arrive verbatim from the OS drag source and are untrusted input.
- **Transformed pods.** `ChildPod::set_transform(Option<kurbo::Affine>)` places a child under an arbitrary affine, opt-in and
  unset by default. While set, `ChildPod::contains`/`event_child` map a point or a positioned event (`InputEvent::transformed`)
  through the inverse before hit-testing or delivery, paint brackets the child in `PaintScene::push_transform`/`pop_transform`,
  and `ChildPod::semantics_child` reports the subtree at the transformed rect's axis-aligned bounding box (an approximation — see
  `transformed-subtree-semantics-aabb` in [LIMITATIONS.md](LIMITATIONS.md)). `frust_core::hit::point_in_transformed_rect` is the
  public helper a canvas hit closure or a pan/zoom container tests against directly (see WIDGETS_ARCHITECTURE.md). A transform
  with no inverse (singular, non-finite) hits and paints nothing; a pod with no transform takes the exact pre-existing path.
- A compile-time `Send` assertion on `Scene` guards a future render-thread split.
- **Introspection is read-only and zero cost when unused.** `WidgetTree::roots()`/`children()` return the arena's own insertion
  order (the arena stays authoritative); `WidgetTree::inspect()` (and `RenderRoot::inspect()`, the same walk over the live tree)
  produce a plain, owned `InspectNode` snapshot per node — id, type name, debug label, absolute bounds, children — descending
  through both the arena's own children and each widget's `Widget::visit_children` (default-empty, so a container that hasn't
  opted in reads as a leaf), naming each node via `Widget::type_name` (vtable dispatch) and `ChildPod::inspect_id`. A
  `WidgetPod`'s type name is instead captured once at `WidgetPod::new_typed` construction, since a root pod's element type cannot
  swap. Core carries no serde or devtools-specific knowledge; the DEVTOOLS unit owns turning the snapshot into wire types (see
  DEVTOOLS_ARCHITECTURE.md).

## App Lifecycle

`frust-reactive::app_lifecycle` is the process-wide app-lifecycle source, a Flutter-parity state machine beside deep links and
back. `AppLifecycleState` is ordered `Detached`, `Resumed`, `Inactive`, `Hidden`, `Paused`. Each shell derives a target and calls
`push_app_lifecycle` (shell-facing, UI-thread-only); like Flutter's binding it generates the intermediate steps between the
current state and the target, so a listener sees every hop. `app_lifecycle().state()` is a tracked `RwSignal` read; an atomic
process mirror also answers before the runtime is initialised.

`AppLifecycleListener` registers per-transition callbacks (`on_show`, `on_resume`, `on_hide`, `on_inactive`, `on_pause`,
`on_restart`, `on_detach`, then `on_state_change`) that run synchronously on the UI thread. `request_app_exit` asks every
`on_exit_requested` listener without short-circuiting; any `AppExitResponse::Cancel` cancels the exit. Which shells push which
states, and which exits are asked, is in [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md). `BackgroundTask` is the
lifecycle-adjacent guard (backends from the background-task plugin: iOS assertion, Android short foreground service; no-op
otherwise).

`MemoryPressure` (`Moderate`: trim cheaply rebuilt caches; `Critical`: release everything off screen; `#[non_exhaustive]`) is a
separate event, independent of the state machine. Shells call `push_memory_pressure` (UI-thread-only);
`AppLifecycleListener::on_memory_pressure` listeners run in registration order, each under `catch_unwind`. It changes no state and
fires no lifecycle hook; `last_memory_pressure()` is a diagnostic mirror of the event, not state.

## Window Metrics and Context Delivery

`WindowMetrics` (logical size, device-pixel scale, derived orientation, and window insets) is delivered via `provide_context` as a
**plain value, not a signal** — exactly like `Theme` and `WindowInsets` already are. Only `deep_link`, `back` and `app_lifecycle`
are true `RwSignal`s in the host-signal layer; theme, insets, and now metrics are re-provided plain values each time they change.
A widget or component reads them inside `Component::build` via `use_context::<WindowMetrics>()` without any signal subscription.
`WindowMetrics.insets` carries the window-control corners too; a corner change republishes both `WindowInsets` and `WindowMetrics`
through the same guarded path.

**Window commands and `WindowState`.** An app-drawn title bar asks for window actions through a process-global queue
(`push_window_command` of a `WindowCommand`; bounded at 32, FIFO, overflow drops the oldest non-`RequestClose` entry), callable
from any UI-side context. Only the desktop shell drains it, so mobile and web never do; it serves the single desktop window.
`WindowState` (`maximized` — false while fullscreen — `fullscreen`, `focused`, `minimized`; `#[non_exhaustive]`) is a desktop-only
plain context, re-provided on change like `WindowMetrics`. Drain points: [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md).

**Contexts are visible inside both build and event passes.** A root-level `provide_context` (the shell's root `Owner`) makes its
context available to every `Component::build` **and** every `Widget::event` handler, since the shell runs both passes under the
same owner. This includes `Theme`, `WindowMetrics`, and a root component's own `init`-installed contexts. A handler runs under its
nearest enclosing component's owner (`ComponentWidget::event` enters it around the child dispatch), so it sees that component's
context and its ancestors'. Owner-scoped work armed there (`Timer`, `on_cleanup`, `spawn_local_scoped`) stops when the component
is disposed, not on rebuild; a disposed component dispatches without entering its owner. A child `frust::Owner` held in state
cancels a group of that work earlier; work meant to outlive the component is armed under a longer-lived owner.

**Orientation is derived, not platform-sourced:** a shell furnishes only `(width, height, scale)`, and `Orientation::from_size()`
answers portrait when `height >= width` (exact squares included), never tracking a device orientation-lock — a test-pinned rule.

**Context is not reactive.** `provide_context` is a plain insert that notifies nothing and `use_context` subscribes to nothing,
so a new value is seen only on the **next** rebuild, which the resize or inset change that produced it already drives; never
assume a context write triggers one (only `deep_link`, `back` and `app_lifecycle` are signals). The app default locale is not a
context either: it is a `frust-text` process value read on the shaping thread (see [RENDER_ARCHITECTURE.md](RENDER_ARCHITECTURE.md)).

A shell still re-provides only on actual change (`WindowMetricsPublisher`'s check), sparing a lock write plus an allocation every
mobile frame; a rebuild, when it runs, rebuilds the whole app, affordable only because builds are cheap by construction.

## Focus/IME Lifecycle

`RenderRoot` caches only two focus-adjacent values — `focus_active` (root-level mirror of "some widget holds focus") and
`ime_state` (the last-published IME surface) — and they are always either both cleared or paired into one **active** session;
there is no at-rest inactive surface. A widget publishing an *inactive* IME surface therefore reads as a full session release, not
a value update: one primitive clears `focus_active` and `ime_state` together, exactly like an outside-tap blur or an explicit
`EventCtx::release_focus`. A press that moves focus to a pod publishing no `ImeState` clears the surface at event time
(`commit_pointer`); a press no widget took focus on blurs at its `Up`, only if it was a tap (within slop of its `Down`, one
contact, not cancelled), so a drag keeps the keyboard up. `PaintCtx::focused_caret()` reads the stored caret.

A monotonic `focus_ime_generation` counter bumps exactly once per release (a paired clear counts as one edge, not two) and once
per focus/IME change otherwise. `RenderRoot::focus_ime_generation()` (exposed to shells via `AppTree::focus_ime_generation`) is
what the mobile frame gate caches and diffs each tick to derive `FrameInputs::focus_or_ime_changed` (see SHELLS_ARCHITECTURE.md) —
a same-value republish, such as the paint pass re-publishing an unchanged surface every frame a field stays focused, never moves
it.

**A session has an identity, not just a flag.** `RenderRoot` carries a `focus_epoch` — focus's analog of the hover epoch below —
and a `ChildPod` stamps it beside the link it records (`ChildPod::set_focused`), so a link names *which* session it belongs to. A
dispatch stamps claims with a candidate epoch ahead of the live one, committed only by an honoured claim, so every older link
strands by arithmetic: `ChildPod::holds_live_focus` is the falsifiable read every routing decision takes, while the raw
`is_focused` flag survives for a paint-time cull exemption or a container's own sweep. Arithmetic rather than a sweep is what makes
it work off-tree: a pod floated through the Overlay Portal is reachable by no container's blur sweep. The paint seed is composed
the same way per link: `paint_child` ANDs the pod's own flag, its stamp against the live epoch, and the ancestor chain.

A structural rebuild that tears down, type-swaps, or clears the `focused` flag of a pod holding the recorded focus path — *on the
live focus chain* — runs inside a state-free view diff with no `RenderRoot` handle to release the session itself. Liveness is
tracked through the rebuild pass by a `BuildCtx` effective-focus AND-chain (`has_focus`/`with_focus_link`), seeded at the root
from the session mirror (`focus_active || ime_state.is_some()`) and ANDed with each pod's live link (`holds_live_focus`, never the
raw flag), so a link the session already stranded marks nothing. A live loss instead raises a per-thread `mark_focus_orphaned`
flag — mirroring `mark_pending_result_flush` above, including the same idempotent, thread-affine, data-free shape — and
`RenderRoot::rebuild` drains it (`take_focus_orphaned`) after its deferred-callback loop and releases the session, so the root's
cached focus/IME state can never outlive the widget it described.

**Programmatic focus.** A `FocusHandle` (`focus_handle.rs`, re-exported flat by the facade) records an intent from app code:
`request()` or `release()`, the last call winning, safe from a handler, a build or before the control mounts. A focusable widget
binds it every paint with `PaintCtx::bind_focus_handle`, so the root learns the stop from the pod that painted it; an unbound
handle is inert and keeps its request. The root grants a request as one traversal pass, at the next rebuild or event-pass end,
and asks for the frame to get there: the grant clears the keyboard flag, replaces another stop's live session as a structural
release and beats an owed focus return. `release()` ends the session only if its stop holds it, and `is_focused()` is true only
for the holder itself, not a focusable ancestor. **A request is honoured or dropped by where it was made.** One made in an event
handler is judged against the tree that handler's state produces: the pass end keeps it while the stop is out of reach (outside a
trapping modal, disabled), and it is dropped only if the stop is still unreachable at the first rebuild after a paint, so closing
a dialog and focusing a field in one handler works. One made from a timer, an async callback or a housekeeping-delivered handler
is judged at the first rebuild. A request whose field the same rebuild unbinds stays pending until a field binds the handle again.

**Focus-change notice.** When a bound handle's state differs from the one the root last saw, the next rebuild's housekeeping
broadcast delivers `EventCtx::focus_changed()` to that stop's widget, with `has_focus()` read from the live session and
`&mut State` in scope; the notice is deferred, never raised from the grant itself. It reaches only widgets that bound a handle
(a handle unbound while its widget stays mounted gets none), needs every ancestor to forward the broadcast, and is forwarded
into floated overlay surfaces by their owner while `EventCtx::focus_notice_open()`.

**Focus-keeping presses.** `EventCtx::keep_focus()` on a pointer `Down` arms no blur and makes the root ignore any
`request_focus` on that press path, so the holder, its caret and its IME state stay as they are; call it before forwarding the
press, and `press_keeps_focus()` reads it. A field pressed inside the `keep_focus(child)` view (WIDGETS_ARCHITECTURE.md)
while another field holds focus takes no focus, and the holder itself keeps handling its own presses.

## Keyboard Shortcuts and Traversal

**Declaration.** A widget declares a `ShortcutDecl` (id, `Chord`, label, `ShortcutScope`) from its own `paint` through
`PaintCtx::register_shortcut`, the same per-paint shape as an overlay entry: the table is rebuilt every paint, so a declarer that
stops (or unmounts) stops matching after the next one, and a declaration counts as a paint publication so a retained page around
it re-records. One made while the root paints a floated pod is stamped with that pod's `OverlayKey`. `Chord::parse` reads
`"Mod+K"`-style specs with `Mod` fixed at compile time (Command on macOS/iOS, Ctrl elsewhere, `wasm32` included) and accepts
`F1`–`F24` (`NamedKey::F1..F24`) and `PageUp`/`PageDown` (also `pgup`/`pgdn`; shown ⇞/⇟ on Apple, PgUp/PgDn elsewhere);
`Chord::display` renders ⌘K or Ctrl+K by the same rule. A symbol key — a character neither alphanumeric nor whitespace, such as
`?` or `+` — is Shift-insensitive, since shells report Shift for the keys that need it: `Chord::new` clears Shift and `matches`
ignores it, so `"Shift+?"` is `"?"`; letters, digits, Space and named keys compare exactly. `RenderRoot::shortcut_hints(filter)`,
`BuildCtx`/`PaintCtx::shortcut_hints()` and the ambient `shortcut_hints()` (flat in the facade, for `Component::build` and
handlers) return the *previous* paint's declarations in paint order, masked and unreachable ones included, then each enabled
menu command's chord as `AppGlobal`, for a palette or help surface. The snapshot is per root: `RenderRoot` seeds its contexts
with it and holds it as the ambient one during its rebuild, event pass or menu activation (empty outside any). Reading the
ambient one subscribes a tracked build, which re-runs once a paint publishes a set that differs by value.

**The declined-key chain.** A `Key` no widget on the focus path handled (a `text_input` whose `on_key` answers
`SkipRemainingHandlers` declines it too) is offered on, each offer a full dispatch of its own, until one is answered:

1. to the focus session's forward target — an owner calls `EventCtx::forward_declined_keys_to` so keys its focused editable
   declines reach its floated pod as `OverlayEventKind::Key` (bound to the session live after that pass, Interactive pods only),
   answered by `EventCtx::consume_overlay_key`; 2. an Escape, to the topmost **modal** pod the same way — one that is Interactive
   and either `OverlayKeys::Modal` or `OutsideTap::Notify { consume: true }`; a focused `TextInput` blurs on a bare Escape and
   declines it, so this step runs on the first press; 3. to the shortcut table in tier order — declarations stamped with the
   topmost Interactive pod, then main-tree `Local`, then `AppGlobal`, newest first within a tier, so a nested binding beats an
   enclosing one for the same chord; while a modal pod is open only its own tier is tried. Each candidate gets an
   `InputEvent::Shortcut(id)` broadcast (an `OverlayEventKind::Shortcut` through the owner's slot for a stamped one); its declarer
   answers that id alone `Handled`, which the `ChildPod` dispatch probe reports to the root past containers that return `Ignored`,
   and an unanswered delivery falls through to the next candidate; 4. to the app menu table (below): the first enabled item in
   table order whose chord it presses fires; 5. a bare Tab or Shift+Tab, to focus traversal — unless it is switched off
   (`RenderRoot::set_tab_traversal(false)` or the app-level setter below), which leaves it unhandled for the host.

**Menu commands.** A shell installs the app menu with `RenderRoot::set_menu_commands`: one `MenuCommand` per item (id, label,
optional chord, enabled, and `native` when the host menu consumes the chord's key and reports an activation instead), with a chord
shared by enabled items logged there. `event` drops a `Key` pressing an enabled native item's chord, so it is never held or
offered. `activate_menu_item(id, MenuTrigger)` ignores an unknown or disabled id; an `Accelerator` of a native item replays the
chord's press and release through `event`, so the focus path and the shortcut tiers see the key first (a focused field keeps its
Copy) and the item fires only at step 4; a `Pointer` activation, or one of a non-native item, fires it directly. Firing records the
id (`take_menu_activations`, drained by the desktop shell into `menu_events()`) and offers `InputEvent::Shortcut(id)` to the handlers
widgets declared with `PaintCtx::register_menu_handler(id, item)` — the topmost pod's, then (unless a modal pod is open) the main
tree's, newest first — and answers the key or activation whether or not one handles it.

**Traversal.** The walk is pre-order over `Widget::visit_focus_children` (default: `visit_children`) and stops on pods whose
widget answers `Widget::is_focusable` (default `false`) or that bound a host stop (below), the root included; `Box<dyn Widget>`,
`Either`/`EitherOfN` and `shortcuts` forward both, and a container showing only some children narrows the visit
(WIDGETS_CODE_STANDARDS.md's Keyboard Focus and Shortcuts). An open modal pod confines the walk; a Transparent pod is never a
stop, and a non-modal floated pod's stops follow its owner's (`OverlaySlot::visit_focus_pod`). Movement wraps; with nothing
focused Tab lands on the first stop and Shift+Tab on the last. Each step delivers a grant (an `InputEvent::Shortcut` with an id
private to the root, addressed to the target pod) that the pod records like `EventCtx::request_focus`; only a landing grant
releases the old session, a stop it cannot reach is skipped, and when none lands Tab is reported unhandled with the session
untouched. A paint registering an Interactive `OverlayKeys::Modal` pod ends a main-tree session at once, so a field behind it
takes no more keys. Focus returns when a focus-return scope closes (an Interactive `Modal` entry implicitly, or a widget's
`PaintCtx::register_focus_scope(FocusScopeKey)` every paint it is open): at the end of `event` and in `rebuild` the root grants,
once, the deepest stop of the last committed claim or Tab grant if it is still in the walk (a user blur forgets it). A session
started elsewhere is never taken over; one still held inside the closing scope is replaced.

**Host stops.** A modal or popover host that is no Tab stop binds a handle with `PaintCtx::bind_focus_host`: a request can grant
its pod and the focus path runs through it, so keys reach the host with no press, but Tab never lands on it. `AppearFocus`
packages it: called every paint before the content (inside the pod's content for a floated surface), it requests once per
closed-to-open edge and only while the host's path holds no session, so a field inside that autofocuses wins; it must keep
running with `open: false` while closed, or a reopen sees no edge.

**Focus ring.** `PaintCtx::is_focused_for_ring()` is `has_focus` gated by the root's `FocusRingPolicy` (`Never`, `KeyboardOnly` by
default, `Always`; `RenderRoot::set_focus_ring_policy`). Under `KeyboardOnly` it holds while the live focus came from a landing
traversal grant; a pointer `Down`, any claim honoured outside a grant and any session release clear that flag — the analog of CSS
`:focus-visible`. A ring change bumps the paint epoch, so retained pages re-record. The facade re-exports this vocabulary flat and under `frust::authoring`.
App code sets the policy and Tab traversal for every root on the UI thread with `set_app_focus_ring_policy`/`set_app_tab_traversal`
(facade `frust::set_focus_ring_policy`/`set_tab_traversal`; off the UI thread a no-op): each root applies the latest at the top
of its next event, menu activation, rebuild or paint, a repaint is requested, and a root keeps its own setting until one is called.

## Held Modifiers and Key Release

**Held modifiers.** A shell pushes the chord it sees held with `RenderRoot::set_modifiers` (`clear_modifiers` on focus loss); the
store dirties nothing, requests no frame and dispatches no event, so a modifier change alone reaches no widget. Modifier keys are
never `Key` events, only the chord. `EventCtx::modifiers()` is pass-scoped: a `Key`/`KeyUp` pass (and an overlay-forwarded key)
reads the key's own chord, any other `RenderRoot::event` pass the pushed set, a nested root dispatch the open pass's value, and
anything outside `event` (build, paint) `Modifiers::NONE`. `Modifiers` has `NONE`/`SHIFT`/`CTRL`/`ALT`/`META` constants.

**Key release.** The root holds each key delivered as a non-repeat `Key` (characters compared case-insensitively; 64 at most, a
press past that releasing the oldest). A shell reports the release as `InputEvent::KeyUp`, focus-routed to whatever holds focus at
delivery and never offered on the declined-key chain (a pod fed by `forward_declined_keys_to` sees only the press); a `KeyUp` for a
key not held is dropped, so a press is released at most once. Then, handled or not, the shortcut that answered the press gets
`ShortcutReleased(id)` (through the owner's slot for a pod-stamped one) by the id recorded at the press, not a table re-match, so
letting a modifier go first strands nothing; containers forward it to every child. `KeyUp` means "no longer down", not "press
completed": the root synthesizes one, with no modifiers, for a fresh press of a key still held (a lost release self-heals) and for
every held key, oldest first, on `RenderRoot::cancel_held_keys` (window focus loss). An auto-repeat never opens an entry: a repeat
of a held key is offered to shortcuts as usual, one of a key not held reaches the focus path and forward target but no shortcut
or menu item.
A source with no release path sends the press and its release at once (SHELLS_ARCHITECTURE.md's Cross-cutting host signals).

## Hover and Cursor

Hover has no Enter/Leave phase in the core (app code wanting enter and exit callbacks wraps a child
in `mouse_region`, WIDGETS_ARCHITECTURE.md); it is an opt-in claim a widget records from its own
uncaptured `Move` handler (`EventCtx::claim_hover`). `RenderRoot` caches `hover_active` (the hover
analog of `focus_active`) and `hover_epoch` (the identity of the last completed hover pass), and every
`ChildPod` carries a stamp (`hover_epoch()`, no setter) rather than a flag: a claim stamps the live
epoch up the pod chain, and a link counts as hovered only while its stamp matches the live epoch,
ANDed with the chain exactly like focus. `RenderRoot::event` advances the epoch once per hover pass —
an uncaptured `Move` (which may record a claim) or the `Down`/`Up`/`Cancel` that ends a hover outright
— which strands the previous claimant's stamp with no leave event. Two endings have no hover pass: a
structural rebuild dropping the live claimant releases it through the focus-orphan mark/drain shape
(`mark_hover_orphaned`/`take_hover_orphaned`), and a pointer leaving the window reaches
`RenderRoot::pointer_left`, which a shell calls on the platform's cursor-left signal: it runs no widget
code and moves no focus, ends the link (returning `true` so the shell redraws) and resets the cursor.

What is recorded is a **path**, so `EventCtx::is_hovered`/`PaintCtx::is_hovered` answer "this
widget or a descendant of it holds the link" (CSS `:hover` semantics — an enclosing container reads
hovered while the pointer is over a claiming child; siblings and off-path widgets read `false`).
The paint-time read is authoritative, since a pointer that left a widget never delivers that widget
another event. A consumer's own latched hover flag, redraw-gated on its change, produces the frame
for hover *gain*; the root asks for the frame whenever the previous claimant lost the link (a hover
ending, or handed to another claimant), since the losing widget gets no event to ask with. See
`docs/CODE_STANDARDS.md`'s Interaction Semantics for the consumer contract. For retained pages only a
claimant change bumps the paint epoch (see Data Flow's paint-dirtiness bullet).

The cursor is hover's sibling channel and deliberately not derived from it: `EventCtx::set_cursor`
writes a per-pass, per-thread request that `RenderRoot::event` resolves into the cached `cursor`
field on any pointer `Move` (captured included, so a drag keeps its own shape), last writer wins,
and absence resolves to `CursorIcon::Default`. Every other pass leaves `cursor` standing;
`pointer_left` resets it to `Default` unless a captured drag holds the pointer. The request slot is
bracketed per pass by the shared `RequestPass` guard, so a dispatch that re-enters
`RenderRoot::event` resolves its own nested pass and hands the slot back to the enclosing one intact.
A shell reads the resolved cursor via `RenderRoot::cursor()` — see
[SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md) for the desktop and web apply paths.

The clipboard write and the paste request are the cursor's siblings in that same guard — one bracket
over every pass-scoped request channel, opened and closed per dispatch. `EventCtx::write_clipboard`
answers a `Copy`/`Cut` by putting the text in a last-writer-wins slot; `EventCtx::request_paste`
raises a data-free flag, since two widgets asking in one pass still owe exactly one host read. Both
resolve at the root and a shell drains them after every dispatch
(`RenderRoot::take_clipboard_write`/`take_paste_request`) — **destructive**, where `cursor()` is a
standing level, so a caller that drains and drops loses the edge. A paste is answered with a *new*
focus-routed `EditCommand::Paste(text)` dispatch rather than a return value, since the host read may
be asynchronous. That dispatch carries no identity of its own: focus routing hands it to whatever
field holds focus *at delivery*. An asynchronous read therefore binds its answer to the session
that asked, snapshotting `RenderRoot::focus_epoch` (a shell's `AppTree::focus_epoch`) at the request
and dropping an answer whose epoch no longer matches — never `focus_ime_generation`, which an edit
or a caret move inside one session also moves; a synchronous read needs no guard. See
[SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md) for which tier reads which way. A third channel is a
FIFO rather than a slot — `EventCtx::dispatch_edit_command`/`take_edit_commands`, pass-scoped,
order-preserving, and dropped rather than carried if nobody drains it (a stale `Cut` applied two
gestures later would destroy text). It exists because a floated toolbar and the field it acts on have
no container path between them (see Overlay Portal).

## Overlay Portal

A popover, menu, tooltip or selection toolbar must escape its owner's bounds three ways at once, and
`frust-core::overlay` splits those three between the owner and the root.

**Owner-hosted.** The surface is a plain `ChildPod` the owner builds, keeps and lays out loosely
against `LayoutCtx::window_size` — never against its own constraints, which say nothing about a box
the pod has left. Nothing is re-parented and no second tree exists: the pod keeps its widget state
and its place in the owner's reactive context.

**Root-painted.** The owner does not paint the pod. It registers an `OverlayEntry` from its own
`paint` (`PaintCtx::register_overlay`) carrying an absolute `window_rect` derived from
`PaintCtx::origin`, and `RenderRoot::paint` paints every registered pod *after* the main tree in
band order (`Floating` below `Tooltip`, registration order breaking ties inside a band). Painting
last is the only way a surface escapes its owner's paint order and every ancestor's clip;
recomputing the rect each paint is what makes an anchored surface follow its owner with no
subscription of any kind. Overlay paint outcomes merge into the frame's own, so an animating surface
keeps frames coming exactly like an animating widget in the tree.

An entry's rect need not derive from the owner's own paint origin, either: `OverlayAnchor::Window`
states it directly in window space — a point a caller updates from its own `event` pass rather than
waiting for the next `paint`, for content (a dragged ghost) whose position is itself only ever known
there. A pod registered `Transparent`/`Tooltip` this way is painted last but never hit-tested, so the
pointer riding under it still reaches whatever drop target or widget the main tree has underneath;
`frust-widgets`' drag ghost rides exactly this combination, keeping its session's real semantics on
the in-tree source/target nodes rather than the floated pod (see `drag-ghost-pod-no-semantics` in
[LIMITATIONS.md](LIMITATIONS.md)).

**Root-routed.** Hit testing is bounds-gated, so the root tests the registered rects **first**,
topmost band first, and on a hit dispatches `InputEvent::Overlay` as a broadcast in place of the
original event. The broadcast quotes the owner's `OverlayKey`; the owner alone consumes it and
forwards the window-space payload into its pod, and every other widget ignores it. Because a
broadcast is not user input at the root, the main tree's focus session is untouched — tapping a
popover does not blur the field that opened it — while a capture or focus claim raised inside the
pod bubbles through the owner like any other child's. An entry may declare itself `Transparent`
(painted, never hit-tested, what a tooltip wants) and may ask for the light-dismiss notification a
primary press outside *every* registered rect produces: `OutsideTap::Notify { consume }`, per
surface, where consuming closes the surface without also activating what sits under it and
non-consuming lets the press continue into the main tree.

Entries live exactly one paint pass (cleared when `RenderRoot::paint` opens, drained once the main
tree has painted): a kept-mounted exit animation keeps registering while it runs, an owner that stops
or unmounts drops out of routing after the next paint, and nothing can leak. Between passes the root
keeps the routing half only — key, band, input class, outside-tap policy, rect — never the pod, so a
pod's lifetime stays exactly its owner's.

An entry's `OverlayKeys` (default `Pass`) says whether it claims declined keys (see Keyboard Shortcuts and Traversal).
v1 deliberately excludes three things: no auto-focus (a modal pod masks shortcuts, confines traversal and ends a
main-tree session, but focuses nothing on open unless a host inside binds `AppearFocus`; focus returns on dismiss); no nesting (a
surface that itself needs one registers both from the single owner); and no visibility to `RenderRoot::inspect()` or
the semantics pass — the root walks no floated pod and devtools sees the owner, not the surface, so an assistive-technology
user reaches a floated surface only through nodes its owner publishes (a design system's anchored host publishes its pod's).

The selection toolbar is the first consumer. A field publishes one `SelectionToolbarRequest` per
paint (`PaintCtx::publish_selection_toolbar` — the selection's window-space anchor plus the verb set
that applies) under **both** routes, so the routes diverge downstream of one code path.
`SelectionToolbarPolicy` picks which: `Framework` floats a pod built by the process-wide
`SelectionToolbarBuilder` a design system installs, `Native` floats nothing and leaves the request
on `RenderRoot::selection_toolbar` with a generation a shell diffs to drive the platform's own edit
menu (see [SHELLS_ARCHITECTURE.md](SHELLS_ARCHITECTURE.md)). Both slots are process-global and
last-writer-wins; the builder additionally has a set-if-unset install, so two catalogs linked into
one binary cannot fight over it and an app's explicit choice survives a catalog initialising later.

## Key Types

| Type | Purpose |
|------|---------|
| `View<State>` / `Widget` | The declarative/retained pair every UI element implements |
| `RenderRoot<State, V>` | Owns the widget tree and theme; drives rebuild/layout/paint/event |
| `ChildPod` | Child slot a container lays out through; carries the skip state (`layout_dirty`, last box constraints/epoch/insets) and the last sliver constraints and geometry |
| `SliverConstraints` / `SliverGeometry` / `SliverWidget` | The sliver protocol's input, output and widget-side trait; re-exported by `frust::authoring` with `ScrollAxis`/`GrowthDirection`/`ScrollDirection` |
| `WidgetTree` / `InspectNode` | Read-only tree accessors (`roots`/`children`/`inspect`/`inspect_layout_dirty`) and the plain owned snapshot node (id, type name, debug label, absolute bounds, children) they produce |
| `Component` / `ComponentView` / `ComponentWidget` | Stateful widget analog with a per-instance reactive `Owner`; `build` returns `impl View<Self::State>` |
| `AnyView<State>` / `any()` | Type-erased `View` (`Element = Box<dyn Widget>`); construction is idempotent, so erasure happens once at an API boundary |
| `ViewSeq<State, M>` / `views()` | Child-sequence trait a container's list parameter takes (`impl ViewSeq<State, M>`, `M` an inference marker): a `View`, a tuple ≤ 12, `Vec`, array, `Option`, or `views(iter)`; `extend_views` erases each element once into the container's `Vec<AnyView>` |
| `EventCtx` / `EventOutcome` / `InputEvent` | Event-pass context, result, and input vocabulary — including the broadcast variants (`Housekeeping`, `Overlay`, `Shortcut`, `ShortcutReleased`, `Semantics` carrying a `SemanticsAction` its publisher reads with `semantics_slot`; a file drop's `Ended` phase also broadcasts) and the focus-routed `KeyUp` and `EditCommand` (see Data Flow), the pass-scoped `modifiers()` (see Held Modifiers and Key Release), declined-key forwarding (`forward_declined_keys_to`/`consume_overlay_key`), opt-in hover claiming (`claim_hover`/`is_hovered`), the multi-contact pair (`pointer_id`/`capture_contacts`), and the per-pass request channels (`set_cursor`, `write_clipboard`, `request_paste`, `dispatch_edit_command`) |
| `PointerId` / `PointerSource` | A pointer contact's identity (device plus slot), riding beside a `PointerEvent` and read via `EventCtx::pointer_id()` — see Data Flow's Multi-contact pointer routing |
| `ScaleEvent` / `ScalePhase` | A pinch/zoom gesture event, hit-tested and bubbling like `Scroll` — see Data Flow's Scale gestures |
| `FileDropEvent` / `FileDropPhase` | A desktop OS file-drag event (`Hover`/`Drop`/`Cancel`), hit-tested and bubbling like `Scroll`, bypassing the overlay pre-pass, plus the root's broadcast-only `Ended` follow-up to every `Drop`/`Cancel` — see Data Flow's Desktop file drop |
| `frust_core::hit::point_in_transformed_rect` / `checked_inverse` | Hit-testing helpers for content drawn under an arbitrary `Affine` — what `ChildPod::set_transform` uses internally, exposed for a canvas hit closure or pan/zoom container |
| `EditCommand` | The four clipboard/selection verbs a shell or a floated toolbar hands the focused editable: `Copy`/`Cut` carry nothing (the widget owns the selection and answers into the clipboard slot), `Paste(text)` carries text already read by the shell, `SelectAll` is pure selection. `Debug` redacts the paste payload |
| `OverlayEntry` / `OverlayKey` / `OverlayBand` / `OverlayInput` / `OutsideTap` / `OverlayKeys` | One floated surface's registration and the five rules the root reads back from it — owner identity, z-band, whether it hit-tests at all, what a press outside every surface delivers (see Overlay Portal), and whether it is modal for keys |
| `OverlayEvent` / `OverlayEventKind` | What a routed overlay broadcast carries, always in absolute window space: `Pointer`, `Scroll`, `Scale`, the positionless `OutsideDown` light-dismiss notification, the key-side `Shortcut`/`ShortcutReleased`/`Key` deliveries (see Keyboard Shortcuts and Traversal) and `Semantics`, an accessibility action aimed into the topmost modal surface (see Data Flow) |
| `Modifiers` / `Chord` / `ShortcutDecl` / `ShortcutId` / `ShortcutScope` / `ShortcutHint` / `FocusRingPolicy` | The held chord (flat in the facade too), the shortcut vocabulary (a key plus its exact modifiers, one declaration, its identity, its tier, and the read-only listing a palette shows) and when the focused widget draws a ring — see Keyboard Shortcuts and Traversal |
| `MenuCommand` / `MenuTrigger` | One app menu item as the root's menu table holds it (id, label, chord, enabled, native) and how an activation arrived (`Pointer`, `Accelerator`) — see Keyboard Shortcuts and Traversal's Menu commands |
| `SelectionToolbarRequest` / `SelectionToolbarActions` / `SelectionToolbarPolicy` | What a field with a selection publishes each paint (window-space anchor plus the enabled verb set) and who draws the bar for it — a `Framework` pod or the platform's `Native` menu |
| `PaintCtx` / `PaintScene` / `PaintOutcome` | Paint-pass context and the renderer-agnostic paint target; `PaintCtx::is_hovered` is the authoritative hover read, `PaintCtx::origin` the absolute window-space origin (see Data Flow). `PaintScene` additionally carries `fill_rounded_rect_radii`/`push_clip_rounded_radii`/`stroke_path_dashed` — default, delegating methods, so no third-party sink is forced to implement per-corner rounding or dashing itself. `draw_scene_texture(id, dest)` composites an externally bound texture, `id` a `SceneTextureId::get()` from the `frust::gpu` `ExternalPass` seam (see RENDER_ARCHITECTURE.md); an unbound id draws nothing and is warned once by the engine, the paint is always blended, and the method is itself defaulted to a no-op. The retained and clip/blur methods default too: `push_retained`/`pop_retained`/`draw_retained` (the default pair emulates a bracket as transform plus layer; `SceneBuilder` records `PushRetained`/`PopRetained`/`DrawRetained`), `current_transform()` (`None` unless the sink tracks one; `SceneBuilder` answers its own), `push_clip_path(origin, &BezPath)` (default: the path's bbox as a rect clip) and `backdrop_blur(origin, size, radius)` (default no-op). Contract: a renderer that does not retain and never publishes a ledger paints every `PushRetained` body inline and is never sent `DrawRetained`; a renderer that publishes a ledger must serve every key it lists or refuse the frame |
| `DiscardScene` | frust-core's all-no-op `PaintScene` sink: runs a subtree's paint pass purely for its side effects (hero-rect capture through `PaintCtx::with_hero_registry`, paint-time widget state) with no scene command emitted — see WIDGETS_ARCHITECTURE.md's "Alpha-zero paint redirect" for the consumer-side detail |
| `CornerRadii` / `DashPattern` / `TextAlign` / `TextOverflow` | Re-exported through `frust-core` and `frust::authoring`; the per-corner-rounding, dashed-stroke, and text-overflow vocabulary `PaintScene`/`frust-text` consume (see RENDER_ARCHITECTURE.md) |
| `CursorIcon` | Non-exhaustive pointer-shape request vocabulary of twelve shapes (`Default`/`Pointer`/`Text`/`Grab`/`Grabbing`/`ColResize`/`RowResize`/`NotAllowed`/`Crosshair`/`Move`/`ZoomIn`/`ZoomOut`) a widget asks for via `EventCtx::set_cursor`, resolved into `RenderRoot::cursor()` |
| `Scene` / `SceneBuilder` / `Command` | The renderer-agnostic vector display list |
| `GlyphRun` / `ShaderProgram` | Shaped-text carrier and opaque shader handle riding through `Scene` |
| `ReactiveRuntime` / `TrackedScope` / `FrameWaker` | Process-wide reactive substrate and its rebuild-wake bridge |
| `request_repaint` / `repaint_on` / `RepaintBinding` | Paint-only repaint request (flat and under `frust::authoring`) and its rebuild-free signal bridge |
| `AsyncValue<T>` / `use_task` / `spawn_blocking` | Blessed heavy-work idiom over the reactive substrate |
| `App` / `app!` / `run` / `Component` | The facade's canonical entry surface binding a root `Component` to all platforms |
| `WindowMetrics` / `Orientation` | Window shape delivered as a plain `provide_context` value (not a signal) — see "Window Metrics and Context Delivery" |
| `RwSignal` / `Memo` (re-exported) | Facade-flat reactive primitives app state is typed with |
| `RouteObserver` | Facade-level reactive face over a navigator's published route stack — see Data Flow |
| `ImeState` / `ImeContentType` / `EditingState` | IME surface state: focus, caret, editing text, a content-type hint (Normal/Password/NoSuggestions/Terminal) the shell uses to configure the platform IME, and `suppress_soft_keyboard` (default `false` — a publisher that says nothing behaves exactly as before). A shell that raises an on-screen keyboard must, when this is set, keep the IME surface wired (editing and clipboard routes) while raising none of it. **Residual exposure:** the core publishes the real text even for secret fields; leak-closure depends on shells honouring `content_type` and has not yet been device-verified. No shell reads `suppress_soft_keyboard` yet either. `Debug` impl redacts text to prevent accidental logging. |
