# Views, Widgets and Components

The `View`/`Widget` pair, `RenderRoot`, the `Component` state boundary, the erase-once rule and the
deferred-callback flush.

Owning crates: `frust-core`

Read when: changing `View`, `Widget`, `Component`, `AnyView`, `ViewSeq`, `Either` arms, or the
rebuild pass.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-core::view` / `widget` | `View` (per-frame declarative descriptor) and `Widget` (retained tree element: layout/paint/event) — the core declarative/retained trait pair |
| `frust-core::app` / `tree` | `RenderRoot` owns the widget tree and theme, driving the rebuild → layout → paint → event pass; `WidgetTree`/`RenderRoot::inspect()` expose a read-only pre-order snapshot for external tooling. `app/` splits into `metrics`, `config`, `session`, `rebuild`, `layout`, `paint`, `semantics`, `held_keys` and `dispatch` (tests by family under `app/tests/`); `RenderRoot::event` in `dispatch.rs` is an orchestrator over named steps, the last of which offers a declined `Key` onward (see Keyboard Shortcuts and Traversal) |

## Data Flow

- `Component::build` runs each frame inside a tracked reactive scope, producing a `View` tree that
  `RenderRoot` diffs into the retained `Widget` tree. It returns `impl View<Self::State>`;
  `ComponentView`/`ComponentWidget` erase the result with `AnyView::new` before storing it.
  - **Erasure sits at API boundaries, not call sites.** `AnyView::new`/`any()` is idempotent (an
    argument already an `AnyView<State>` is returned unchanged via a `'static` downcast), so
    `any(any(v))` is one box. Authoring code writes `any()` only where branches of different
    concrete types must unify; widget APIs take `V: View<State>` and erase internally (see
    WIDGETS_ARCHITECTURE.md's *Erasure at the API Boundary*).
  - **A type swap drops the old widget last.** Rebuilt as a different concrete type, the old widget
    is torn down, the new view is built, then the old widget is dropped (also when the build
    panics). The old widget is alive while the new view builds, so a replacement can claim what the
    old view gives up in `teardown` and adopt what the old widget would release in `Drop`. An
    exclusive claim is given up in `teardown`; a release in `Drop` runs after the replacement's
    build and must check that it still owns what it releases.
  - **Child lists are sequences, erased once inside the container.** `ViewSeq<State, M>`
    (`frust-core`, re-exported as `frust::ViewSeq`) is implemented by a single `View`, a tuple of up
    to 12 views (nest tuples beyond 12), `Vec<V>`, `[V; N]`, `Option<V>` (`None` drops its slot,
    exactly like `.when_some()`), and `views(iter)` for an iterator; `M` is an inference marker
    callers never name (`fn children<M>(.., c: impl ViewSeq<State, M>)`). The container calls
    `extend_views` into its existing `Vec<AnyView<State>>`, so a tuple costs one allocation and each
    element is erased exactly once. Identity inside a tuple is positional — keyed reconciliation
    still needs a `Vec` of `keyed(..)` children.
  - **Two-arm bodies stay typed with `Either`.** `frust_widgets::Either<L, R>` / `either(cond, ||
    l, || r)` (WIDGETS, re-exported by the facade) returns `impl View<State>` from an `if`/`else`;
    its `EitherWidget` delegates every pass to the live arm, an arm swap tears the old arm down and
    rebuilds (state dropped, `LAYOUT | PAINT`), and because both arms share one element type the
    view raises `mark_focus_orphaned` itself on a swap under focus. `EitherOf3`..`EitherOf8` give
    three to eight arms with the same swap semantics; nine or more stay `AnyView`.
  - **Driver closures erase explicitly.** The opaque `build` return captures the `&self`/ `&mut
    State` borrows, so a closure that hands the result out (the facade's `run*` drivers, the `app!`
    android/ios/web arms, test drivers) wraps it: `move |s| AnyView::new(root.build(s))`.
  - **Reconciliation identity is unchanged:** position/key plus a downcast to the concrete element
    `TypeId`. That `TypeId` is the concrete widget type only while no wrapper view re-boxes an
    `AnyView` (`type Element = Box<dyn Widget>` forwarding to an inner `AnyView`; in-tree only
    `ReorderableListView`): such a wrapper hides inner type swaps from the check — see
    LIMITATIONS.md `focus-wrapper-erasure-swap-blind`.

- `RenderRoot::rebuild` dispatches a `Housekeeping` broadcast when a per-thread flag
  (`mark_pending_result_flush`/`take_pending_result_flush`) is set — the seam a widget uses to run a
  deferred callback that needs `&mut State` but was queued during the state-free view diff (a
  navigator's pop-result and `frust-widgets`' gesture long-press latch are the shipped producers;
  see WIDGETS_ARCHITECTURE.md). It then re-runs the root component's `build` + the view diff so the
  same frame reflects the mutated state, bounded at `MAX_PENDING_RESULT_FLUSH_PASSES` (3) passes; a
  remainder past the cap folds into `paint`'s `needs_frame`. A `needs_redraw` the dispatch reports
  folds into `ChangeFlags::PAINT` and the deferred-frame flag, so a flushed callback whose only
  effect is `EventCtx::request_redraw` still wakes the mobile frame gate and the desktop `Wait`
  loop; `has_pending_result_flush`, a non-draining peek, feeds the gate's
  `deferred_callbacks_pending` input.
- **Component effects.** A hosted `ComponentWidget` drains the effects its `init` registered with
  `use_effect` (see [reactive-runtime.md](reactive-runtime.md)) in its own `Housekeeping` pass,
  never in `build`; the writer owes that pass, so the diff does not re-raise the flush for a dirty
  effect. A drain runs each dirty effect once per pass; one that re-dirties itself is bounded by the
  same pass cap, with a rate-limited warning. Effects are dropped with the component; a ROOT
  component's `init` registers none.
- `BuildCtx::defer_final::<State>(f)` queues a closing callback on the build context during a diff.
  The root drains its context after each diff and each `Component` drains its own against its own
  state; a final that changed state is re-diffed in the same rebuild, up to the pass cap above. A
  dying `Component`'s finals run in its teardown, before `on_cleanup`. Each entry is tagged with its
  state type: a unit-tagged one runs over a fresh `()`, any other mismatch is dropped, counted and
  logged. Only `state_mut` and `request_redraw` take effect on a final's `EventCtx`. Delivery needs
  a context the root or a `Component` drains: a pod dropped without teardown, a hot-patch witness
  mismatch or a build context made elsewhere delivers nothing.

## When a Build or Rebuild Panics

In an unwinding build, a panic in the app's build closure (where the root `Component::build` runs)
or in a view's build or rebuild poisons the root. `RenderRoot::rebuild` (`app/rebuild.rs`) records
a `RebuildFailure` (the message, cut at 1024 bytes with its line breaks kept, and a `RebuildStage`:
`Build` while no tree exists, else `Rebuild`), logs it on one line, leaves a repaint pending and
resumes the unwind, so the panic still reaches the caller. `RenderRoot::rebuild_failure` reads the
record.

The next `rebuild` cleans up, once: it runs the previous view's teardown, takes the old root out
with `WidgetTree::remove_root` and drops it, ends focus, IME, hover, pointer capture and held keys,
and installs the notice widget as the root. Finals the teardown queues are dropped unrun. A panic
in the teardown, a drop or the notice builder is contained and logged, so it does not stop the
notice. Until the clean-up, events reach no widget. Later rebuilds return no change, and the app's
build closure is never run again: only a new process recovers.

`set_rebuild_failure_notice` sets the process-wide builder of that widget; with none installed the
poisoned root is blank. The widget must be static, since it outlives the app's view. The facade
installs its own (`crates/frust/src/rebuild_notice.rs`) from the `app!` Android and iOS closures,
and from the desktop and web start paths, where a panic ends the app first. An app replaces it with
`frust::set_rebuild_failure_notice`, before or after start.

Release profiles set `panic = "abort"`: the process ends at the panic and none of this runs. Which
shells reach the notice is in [shell-common.md](../shells/shell-common.md); what is not covered is
`rebuild-panic-notice-scope` in [LIMITATIONS.md](../LIMITATIONS.md).

## Key Types

| Type | Purpose |
|------|---------|
| `View<State>` / `Widget` | The declarative/retained pair every UI element implements |
| `RenderRoot<State, V>` | Owns the widget tree and theme; drives rebuild/layout/paint/event |
| `Component` / `ComponentView` / `ComponentWidget` | Stateful widget analog with a per-instance reactive `Owner`; `build` returns `impl View<Self::State>` |
| `FinalCallbacks` / `FinalOutcome` | The queue `BuildCtx::defer_final` fills and its drain result (`ran`, `skipped`, `needs_redraw`) |
| `AnyView<State>` / `any()` | Type-erased `View` (`Element = Box<dyn Widget>`); construction is idempotent, so erasure happens once at an API boundary |
| `ViewSeq<State, M>` / `views()` | Child-sequence trait a container's list parameter takes (`impl ViewSeq<State, M>`, `M` an inference marker): a `View`, a tuple ≤ 12, `Vec`, array, `Option`, or `views(iter)`; `extend_views` erases each element once into the container's `Vec<AnyView>` |
