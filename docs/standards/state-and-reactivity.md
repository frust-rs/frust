# State and Reactivity Conventions

Where local state lives, teardown and cleanup, heavy-work routing, signals in `State` and tracked
reads.

Owning crates: `frust-core`, `frust-reactive`, `frust`

Read when: adding a `thread_local!`, a `Component` with state, cleanup, a background task, or an
untracked read.

## State & Reactivity Conventions


- **No new `thread_local!` static in a framework crate** (each takes a pthread key on Android).
  Per-thread state is a field of the crate's one per-thread struct, keeping its own `Cell`/`RefCell`
  (no outer `RefCell`); a `Drop` that can run at thread exit uses `try_with`. Any new static is
  listed under `crates/frust/tests/thread_local_budget/`, within budget.
- **Local state lives in the retained `Component` element, not signals, unless it needs cross-tree
  reactivity.** `Component::State` is plain data `ComponentWidget` retains across rebuilds — reach
  for an `RwSignal` field only when something outside the component's own `build` (a UI-thread
  task, a sibling, a nested component) needs to observe a write.
- **Teardown disposes the component's `Owner`; register cleanup via `on_cleanup`, not `Drop`.**
  `ComponentWidget::teardown` tears down the child element, then disposes the owner (running every
  `on_cleanup` registered under it since `init`) before dropping `State`. Register disposal (timers,
  controller/subscription teardown) with `on_cleanup` inside `init`/`build` — never hand-roll a
  `Drop` impl on `State`; `Drop` order across the state/element/owner triple is not a contract,
  `on_cleanup` is. That guarantee is itself route-dependent: a process-exit shutdown (macOS AppKit
  `terminate:`) runs neither `on_cleanup` nor `Drop` — see `docs/LIMITATIONS.md`'s
  `desktop-macos-quit-skips-executor-drop`. A plugin handle that owns an OS resource (e.g.
  `frust-camera`'s `AppleSession`) must not assume Drop-at-exit on macOS when held in app `State`.
- **A `Cancel` arm still never touches state, even the component's own** — the
  Cancel-never-mutates-state rule above binds every handler a component hosts, including one reading
  `ComponentWidget`'s own `State` (a synthesized `Cancel` crossing a component boundary carries real
  state, unlike the throwaway `()` at the root, but the contract is identical).
- **Heavy work routes by shape: `spawn` (async IO) / `spawn_local` (UI-thread `!Send`) /
  `spawn_blocking` (one-off CPU) / rayon (an app-level choice, not bundled).** Calling `spawn_local`
  off the UI thread panics; a backgrounded iOS app pauses `CADisplayLink`, so a `spawn_local` timer
  stalls until `frust_resume`'s next pump. `use_task` composes `AsyncValue<T>` over this routing: a
  UI-thread coordinator hands work to `spawn`/`spawn_blocking` and is the sole signal writer; owner
  cleanup aborts it and its `JoinHandle`.
- **Write signals only on the UI thread, and read them there.** A read takes a signal's lock without
  waiting, so a UI-thread read that meets another thread's write can panic with a message saying the
  signal was disposed. `set` and `update` wait for readers. An untracked write does not: when it
  meets a read, `try_update_untracked` drops the change and `update_untracked` panics. From a
  worker, use `use_task` for one result per job, or `frust::ui_queue` for a stream of updates (make
  it on the UI thread, move its `UiSender` to the worker, and write the signal in `apply`). The
  value of an `RwSignal::new_local` is pinned to the thread that made it: the handle can move, but
  touching the value on another thread panics at runtime.
- **`Component::State` holds `RwSignal`s directly; app code depends on the `frust` facade only,
  never `reactive_graph`/`any_spawner`/`frust-reactive` directly.** A reactive field is typed
  `RwSignal<T>`, read/written through the facade's `Get`/`Set`/`Update` traits.
- **A rebuild must run inside a `TrackedScope` for a signal write to wake it later — an untracked
  read is a silent wake hazard, not a stale value.** `.get()` subscribes only from *inside* a live
  `TrackedScope::track` closure; both shells guarantee this for their per-frame rebuild. A
  render-relevant read taken via `*_untracked`/`get_untracked` anywhere in that path never
  subscribes, so a later write flips no dirty flag and the shell may never repaint — reserve
  `*_untracked` for genuine non-rendering reads, never a value a `build` return depends on.
