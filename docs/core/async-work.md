# Async Work in an App

The runtime entry points an app uses for background work and how lifecycle listeners fit a custom
runtime.

Owning crates: `frust`, `frust-reactive`

Read when: loading data, spawning futures, or running a runtime of your own.

## Async work in an app

Frust runs its own multi-threaded tokio runtime on every non-wasm target, Android and iOS included.
The facade does not expose its handle. Use these entry points instead:

- `frust::use_task`: run work off the UI thread and deliver the result to a signal on the UI thread.
  This is the supported way to load data.
- `frust::spawn`: run a `Send` future on the runtime.
- `frust::spawn_blocking`: run blocking or CPU-bound work.
- `frust::spawn_local` and `frust::spawn_local_scoped`: run a `!Send` future on the UI thread.

Signals are written and read on the UI thread only. A read takes a signal's lock without waiting, so
a UI-thread read that meets another thread's write can panic with a message saying the signal was
disposed. `set` and `update` wait for readers. An untracked write does not: when it meets a read,
`try_update_untracked` drops the change and `update_untracked` panics. A worker reports through one
of two routes:

- `frust::use_task`, for one result per job.
- `frust::ui_queue`, for a stream of updates such as progress. Make the queue on the UI thread (in
  `Component::init` or an event handler, not in `build`) and move its `UiSender` to the worker; the
  `apply` closure runs on the UI thread, in send order, and writes the signal (see
  [reactive-runtime.md](reactive-runtime.md), "Data Flow").

The value of an `RwSignal::new_local` is pinned to the thread that made it: the handle can move,
but touching the value on another thread panics at runtime.

A scoped future or `frust::time::Timer` started in a component's event handler is bound to that
component and stops when the component is removed (see
[app-lifecycle-and-window.md](app-lifecycle-and-window.md), "Contexts are visible inside both build
and event passes"). Work that must outlive a page is started under a longer-lived owner or with
`frust::spawn`.

A timer armed from a call chain whose ambient owner is incidental (a controller- or app-lifetime
timer) uses `Timer::unowned(duration, callback)` instead: no owner cleanup reaches it, so it ends
only on drop, `cancel` or a `TimerCancel`, and its callback runs with no owner (no context reads,
no owned reactive state). `Timer::cancel_handle()` yields a `Send + Sync`, cloneable `TimerCancel`
that cancels from any thread: `Timer::is_active` reads `false` as soon as the cancel is visible,
and the callback (with what it captured) is dropped on the UI thread when the timer task is next
polled.

An app that needs its own runtime, for example for a long-lived gRPC channel, may create one on its
own thread. The framework does not pause or resume it. Register an `AppLifecycleListener`
(re-exported by `frust`; `frust::app_lifecycle()` reads the state) and close or re-establish
connections in `on_hide` and `on_resume`. The shell calls these on the UI thread, so hand the work
to your runtime rather than blocking there. Timers do not fire while the app is backgrounded
(`time-no-firing-while-backgrounded` in [LIMITATIONS.md](../LIMITATIONS.md)), and iOS never reports
`Detached` (`app-lifecycle-ios-no-detached`).

```rust
let _listener = frust::AppLifecycleListener::new()
    .on_hide(|| { /* close the channel */ })
    .on_resume(|| { /* reconnect */ });
```

Keep the listener alive: dropping it unregisters it.
