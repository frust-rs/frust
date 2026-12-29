# The `frust::testing` Tester Driver

The headless interaction driver, moving a home-made rig onto it, and reading the current route in a
test.

Owning crates: `frust` (facade `test-support` feature, `frust::testing`), `frust-core`,
`frust-widgets`

Read when: writing or porting a T1 interaction test: taps, drags, keys, semantics, text-fit checks
or route reads.

## Test Tiers

### Headless interaction tests

`frust::testing::Tester<S, V>` (facade `test-support` feature) is a state-generic headless driver
over a real `RenderRoot`: it owns the view state and a manual clock, so a test drives gestures and
frames without a window or GPU. It is the T1 tool for "does this tap/drag/long-press do the right
thing"; the `removal_finals` and `gesture_removal` tests drive a widget's removal mid-gesture. Build
one with `Tester::new(state, build, size)`, `with_options` (`TesterOptions`: theme, scale, insets,
start time, `allow_refused_frames`), or `new_with(size, &options, setup)`, whose `setup` closure
runs inside the Tester's owner so signals and contexts it creates belong to that Tester.

| Flutter | Tester |
|---|---|
| `pump(dt)` | `pump(dt)` |
| `pumpAndSettle` | `pump_and_settle()` (two consecutive idle pumps, 600-frame cap) |
| `tap` / `longPress` | `tap` / `long_press` |
| `drag` / `timedDrag` | `drag` / `timed_drag` |
| `startGesture` | `start_gesture` (mouse), `start_touch(slot, at)` (touch contact) |
| `createGesture(kind: stylus)` | `start_pen(slot, at)`, `start_contact(slot, details, at)` |
| `TestPointer.hover` / `PointerScrollEvent` | `hover(at)` / `scroll_at(at, delta)` |
| `TestPointer.removePointer` (pointer leaves the window) | `pointer_leave()` (true when a hover ended; pump to see it); `cursor()` reads the shape |
| a held modifier (`sendKeyDownEvent(shift)`) | `set_modifiers(m)` / `with_modifiers(m, f)` |
| `sendKeyDownEvent` / `sendKeyUpEvent` / `sendKeyRepeatEvent` / `sendKeyEvent` | `key_down` / `key_up` / `key_repeat` / `key` (chord specs) |
| window focus loss with keys held | `cancel_held_keys()` |
| `find.text` / `find.byType` / `find.bySemanticsLabel` | `find::text` / `find::by_type::<W>()` / `find::label(role, s)` |
| `getSemantics` / `getRect` | `get_semantics` / `bounds` |

- The Tester installs a virtual `frust::time` clock before user code runs; Testers on one thread
  share it.
- `pump(dt)` drains the local queue (registering anything armed since the last pump), advances the
  clock by `dt`, drains again (firing what came due), then paints the frame. A sleep takes its
  deadline at its first poll, so a timer armed before a pump is measured from that pump's start. The
  advance steps through each deadline in order, draining at each, so a chain of sleeps or a re-armed
  timer inside `dt` fires at its own virtual time and `pump(a + b)` matches `pump(a); pump(b)` for
  local-queue work. A timer armed by a rebuild depends on where frames fall (one per pump, after its
  advance).
- A deferred callback delivered by the rebuild's housekeeping flush asks for its redraw on the frame
  after, so it still costs two pumps to settle (`pump_and_settle` waits for two quiet pumps).
- `pump_until(what, timeout, predicate)` is the only real-time wait, for `spawn_blocking` or
  background work; its real sleeps never move the virtual clock.
- Any future polled off the Tester's thread stays on wall time, explicitly including `frust::spawn`
  and `use_task` fetch futures.
- Events read the last pumped clock: `EventCtx::input_time` is the time of the last `pump`, so
  pump between events whose meaning depends on elapsed time.
- `tap` does not pump. Callbacks that fire on a frame (a long press, the callback owed by a
  `Cancel`, any other Housekeeping-delivered fire) need a pump; such a fire costs two pumps to
  settle.
- `start_gesture`, `start_touch`, `start_pen` and `start_contact` return a `Gesture`; drive it with
  `move_by`, `move_to`, `up`, `cancel` on the Tester. `drag` sends a 37 px lead-in move past the
  slop first, so the drag updates add up to exactly `delta` while the pointer ends lead-in past
  `at + delta`; use `start_gesture` + `move_to` to land on an exact point. `long_press` holds past
  the 500 ms threshold plus one frame, then pumps once more before Up.
- `start_pen` puts down a `Pen` contact with pressure `0.5` and no tilt; `start_contact` takes any
  `PointerDetails`. Both use touch slots, shared with fingers. `Gesture::set_pressure`, `set_tilt`
  and `set_details` change what the next event carries (nothing is sent by the setter), and
  `details()` reads it. A mouse gesture always sends a bare `Pointer`, so details set on it reach no
  widget.
- A touch in slot >= 1 reaches only a widget that captured and opted into the gesture's other
  contacts (`pan_zoom`, pinch); use it for multi-touch tests.
- The key, hover and scroll helpers do not pump. `set_modifiers` sends no event; it holds a chord
  later events read (`EventCtx::modifiers`, gesture details' `modifiers`), while a key helper's
  event carries its own chord's. Type text with `send` of a `Key::Character` (`Chord::parse`
  lowercases). `hover` is a bare `Move`: pump before asserting hover chrome.
- `find::text` matches a label or a value; also `value`, `label_text`, `role`, `by_type_name`. A
  `Finder` or a `NodeId` is accepted by `perform_action` (Click and Focus as pointer input, any
  other advertised action routed to the publishing widget; `perform_action_with` adds data) and as a
  gesture `Target`; `set_metrics` / `resize` support rotation tests; `scene`, `semantics`,
  `inspect`, `send` expose the raw surfaces.
- A frame the engine would refuse fails the test. Every frame the Tester paints (`new`, `pump`,
  `scene`) is checked with `frust_render::validate_frame_plan` at the extent a shell hands the
  renderer, the logical size times the scale. It runs the scene checks (the target size, non-finite
  transforms and geometry, and the per-frame backdrop-blur cap, a process-wide limit, not per
  Tester), then compiles the scene and runs the frame scheduler at fixed capabilities
  (`TierCaps::fake(DownlevelProfile::Full)`, the default `PageConfig`, an empty retained store), so
  a layer shape the scheduler refuses also fails. A refusal panics at the call that painted the
  frame, naming the frame and the engine's error, which names the command. A test that produces one
  on purpose sets `TesterOptions::allow_refused_frames(true)`; the frames are then kept in
  `Tester::refused_frames()` as `RefusedFrame { frame, error }`, the construction frame being `0`.
  The check cannot see the adapter's texture size ceiling, retained-page residency refusals, or
  refusals raised while encoding on a device.
- Ownership: each Tester owns a child `Owner` of the ambient owner (if the test set one) or of the
  runtime root, and disposes its signals and contexts on drop. There is no process-wide lock, so
  Tester tests run in parallel like any other; construct and pump a Tester on one thread.

- Text runs: `text_runs()` lists every text run in the retained tree as a `TextRun` (text, bounds,
  parent bounds, line count, and the layout flags), including labels merged into a control that have
  no semantics node. `text_overflows()` returns the runs that are cut off (`did_exceed_max_lines`
  without `ellipsized`), wider than their box (`overflows_width`), or `outside_parent` (any
  ancestor, 0.5 px per edge). Ellipsized alone is not an overflow: the ellipsis is the intended fit.
  `assert_no_text_overflow()` panics listing each offender with its size, parent size and flags. A
  widget reporting `InspectDetail::Clip` (scroll, list and page views, viewports and their slivers,
  pan/zoom, the navigator) bounds what is visible: a run it hides entirely is `hidden` and never an
  overflow, so a tall scrolled screen passes; a run it hides in part is `clipped` and is still
  judged on its own flags and on the containment of its visible part. A clip pushed by any other
  widget is not consulted, and `TextInput` reports its clip but its own text runs are not listed
  (`testing-text-runs-engine-clips` in [LIMITATIONS.md](../LIMITATIONS.md)).

Run: `cargo test -p frust-ui --features test-support --lib`.

### Moving a home-made headless rig to frust::testing

`frust-testing` is not published (`publish = false`). An app's public route is the facade's
`test-support` feature and `frust::testing`, which re-exports `Tester`, `TesterOptions`,
`PumpOutcome`, `Finder`, `Gesture` and `TextRun`. A rig built by hand on `frust-core` or
`frust-widgets` `test-support` (a `RenderRoot`, rebuild, layout, paint and `event` calls) maps as
follows.

| Rig piece | Tester call |
|---|---|
| Mount a root: `RenderRoot::new`, rebuild, layout | `Tester::new(state, build, size)`; `with_options(state, build, size, &options)` for theme, scale, insets, start time; `new_with` when setup must run in the Tester's owner |
| Run one frame at a clock value | `pump(dt)`; `pump_and_settle()` until idle; `pump_until(what, timeout, predicate)` for background work |
| Change the window | `set_metrics(metrics)`, `resize(size)` |
| Read or change app state | `state()`, `state_mut()` (shows from the next pump) |
| Pointer events built by hand | `tap`, `press`, `long_press`, `drag`, `timed_drag`, `hover`, `scroll_at`, `pointer_leave`; `start_gesture` then `move_by`, `move_to`, `up`, `cancel`; `cursor()` reads the requested shape |
| Key presses, releases and held modifiers | `key_down`, `key_up`, `key_repeat`, `key`, `cancel_held_keys`; `set_modifiers`, `with_modifiers` |
| Any other `InputEvent`, such as typed text | `send(&event)` |
| Accessibility action | `perform_action(target, action)`; `perform_action_with(target, action, data)` for a `SetValue` number |
| Read the semantics tree | `semantics()`; `find(&finder)`, `get_semantics`, `bounds`, `texts` |
| Read the recorded scene | `scene()` |
| Walk the retained tree | `inspect()` |
| Check text fit | `text_runs()`, `text_overflows()`, `assert_no_text_overflow()` |
| Drive time | `pump(dt)` advances a virtual clock |

`semantics_of(build, size)` builds a stateless view and returns its tree without a Tester.

An integration test file that uses `frust::testing` must start with `#![cfg(feature =
"test-support")]` and be run with `--features test-support`; without the feature the module does not
exist. Under `test-support` a lifecycle or memory-pressure push reaches only the listeners created
on the pushing thread, so parallel tests do not see each other's pushes. The same holds for a Back
press: `push_back_press` and the handles-back flag are per thread for the whole build, so a press
reaches only the Testers on the pushing thread (two Testers on one thread still share it,
`back-press-per-thread-under-test-support` in [LIMITATIONS.md](../LIMITATIONS.md)).
`tester.semantics().focus_id()` reports focus only for widgets that publish it (in the baseline set
`TextInput`, `Button`, `Checkbox`, `Radio`, `Slider` and a selectable `RichText`, plus the
design-system plugins' focusable controls); for anything else it returns the root node.

### Reading the current route in a test

A test reads where a router-driven app is with what exists today, no helper needed. With the
`RouterDeepLinks` the component keeps in its state (built in `init`, as in the router docs), the
navigator controller's published stack gives the topmost page that has a route, and the observer
wired to the navigator gives the same path as a tracked read:

```rust
// `state` holds the app's `RouterDeepLinks` as `router_links`; `build` is the component's build.
let mut tester = Tester::new(state, build, Size::new(390.0, 844.0));
tester.pump_and_settle();
let links = &tester.state().router_links;
let stack = links.router().controller().route_stack();
assert_eq!(stack.current_route().map(|l| l.path.as_str()), Some("/"));
assert_eq!(links.routes().path(), "/"); // "" before the first publish
```

`current_route` skips a route-less overlay or dialog page on top, so a dialog never changes the
answer; `route_stack().entries()` shows every page. After a tap or deep link that navigates,
`pump_and_settle()` before reading so the rebuild that publishes the stack has run.
