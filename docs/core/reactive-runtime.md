# Reactive Runtime, Tasks and Per-Thread State

The process-wide reactive substrate, tracked scopes, host-signal sources and the per-thread state
rule.

Owning crates: `frust-reactive`, `frust-core`

Read when: changing `ReactiveRuntime`, `TrackedScope`, `FrameWaker`, `use_task`, or adding
per-thread state.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-reactive::runtime` | Process-wide `ReactiveRuntime`: background executor, root `Owner`, and the `FrameWaker` rebuild-wake bridge |
| `frust-reactive::tracked` | `TrackedScope` — dependency tracking that wakes the shell when a tracked signal it read later changes |
| `frust-reactive::repaint_scope` | `RepaintScope` — `TrackedScope`'s sibling subscriber whose change only runs a callback: it never marks signals dirty and never fires the `FrameWaker`, so it forces no rebuild |
| `frust-reactive::long_task` | `LongTask` beside the `BackgroundTask` guard: its request, grant and stop types, the `LongTaskState` shared with the `LongTaskBackend` seam, and the two installers. `LongTask::available`, `begin` and the installers are UI-thread-only once the runtime exists; the other calls and drop work on any thread. One task is live per process: a second `begin` gets `LongTaskGrant::None` and never reaches the backend |
| `frust-reactive::ui_queue` | `ui_queue` and its `UiSender`: an ordered queue of updates from any thread, applied on the UI thread (see Data Flow) |
| `frust-reactive::task` / `time` / `deep_link` / `back` / `app_lifecycle` | `AsyncValue`/`use_task` heavy-work idiom, `time`: main-thread sleep / Timer; callbacks under the arming owner, plus process-wide deep-link, back-press and app-lifecycle sources (`app_lifecycle` is a Flutter-parity state machine, see App Lifecycle) — each delivered `DeepLink` carries a monotonic per-process `sequence`; consumers dedupe a delivery by comparing `sequence`, not the URL text |

## Data Flow

- Every per-thread mark, registry and id counter is a field of one private struct behind a single
  `thread_local!` static per crate (`CoreLocals` in `frust-core`, `ReactiveLocals` in
  `frust-reactive`, `WidgetLocals` in `frust-widgets`, `BackLocals` in the facade, `MarkerQueues` in
  `frust-shell-common`, `PluginLocals` in native-widgets): on Android each static takes one of the
  process's 128 pthread keys. Once a thread's teardown starts destroying the struct no field is
  reachable (`with` panics, `try_with` returns `None`), so a `Drop` path uses `try_with`. App and
  plugin code that needs per-thread state without a key declares `frust::thread_slot!` statics of
  `frust::ThreadSlot<T>`. The input clock of the root dispatch in flight is one such field of
  `CoreLocals` (`event_input_time`), published by a save/restore guard per dispatch and read through
  `EventCtx::input_time`.
- A tracked signal write wakes the shell via the process-wide `FrameWaker`, triggering the next
  rebuild.

- `Component::init`/`teardown` creates/disposes a per-instance reactive `Owner` nested under its
  parent's.
- **Effects (`use_effect`).** `use_effect(deps, effect)` called in `Component::init` of a hosted
  component registers a dirty flag and a closure over `&mut State` with `frust-core::effects`
  (`register_effect`); a `RepaintScope` tracks `deps`, and `effect` runs only when the value
  differs from the last run, and once with the first value after the component's first build. An
  effect that writes a signal its own `deps` read runs again until the value stops changing; each
  frame bounds that to `MAX_PENDING_RESULT_FLUSH_PASSES` and carries the rest to the next frame
  (`crates/frust/src/effect_glue.rs`). A write on the component's thread raises that thread's
  pending-result flush; a write from another thread owes the registering thread its pass
  (`mark_effects_owed(thread)`) and wakes the frame loop, so the effect still runs on the next
  frame. That wake path does not make an off-thread signal write safe (next bullet). A ROOT
  component's `init` registers nothing (logged).
- **Writes from a worker.** Signals are written only on the UI thread: a read takes a signal's lock
  without waiting, so a concurrent off-thread write can make a UI-thread read panic ("disposed"). A
  tracked write (`set`, `update`) waits for readers. An untracked one does not: when it meets a
  read, `try_update_untracked` drops the change and `update_untracked` panics. `ui_queue(apply)`,
  made on the UI thread (it panics off it or before runtime init), returns a `UiSender` whose `send`
  works on any thread and never waits for the UI thread. `apply` runs on the UI thread, in send
  order, under the owner that made the queue. The queue ends once every sender is dropped and the
  waiting updates are applied, or when that owner is cleaned up, which drops them. A backgrounded
  phone app services the queue only occasionally, so updates can pile up, unbounded, until it
  returns, and are then cleared a batch at a time. One queue applies at most 1024 waiting updates
  and then pauses briefly so a frame can be drawn. The bound is per queue and is a guard, not a
  hard per-frame limit. A queue thus drains about 1024 updates per pause and pump, so a sender
  faster than that should coalesce even when `apply` is cheap.
- **`LongTask::on_change`.** The callback reports a `LongTaskChange` (the first stop request, or a
  new grant) on the thread that made the change: any thread, possibly while the app is in the
  background; a stop requested before registration runs it at once, on the registering thread. It
  never writes a signal (send through a `ui_queue` made earlier), and it returns quickly without
  waiting for another thread. It may read the task, report progress or text, and finish or drop it,
  on Android and iOS alike. `LongTask::available()` stays UI-thread-only, so read `grant()` there.
  Capture a cancel token or a `Weak` to the task: a strong reference makes a cycle that keeps the
  task alive and defeats finish-on-drop. A panic in it is caught and logged where panics unwind;
  with `panic = "abort"` it still ends the app.
- **Shell-fed sources.** `push_deep_link`, `push_back_press` and `push_menu_event` drop a call made
  before runtime init, on any thread, with a warning on stderr. After init, an off-UI-thread call
  panics.

## Key Types

| Type | Purpose |
|------|---------|
| `ReactiveRuntime` / `TrackedScope` / `FrameWaker` | Process-wide reactive substrate and its rebuild-wake bridge |
| `AsyncValue<T>` / `use_task` / `spawn_blocking` | Blessed heavy-work idiom over the reactive substrate |
| `UiSender<U>` / `ui_queue` | A worker's stream of updates, applied on the UI thread |
| `RwSignal` / `Memo` (re-exported) | Facade-flat reactive primitives app state is typed with |
