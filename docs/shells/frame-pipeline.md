# Frame Pipeline: Desktop, Mobile, Wakes

The desktop and mobile frame paths, the run/skip inputs, paced intervals and paint-only frames, and
how texture and repaint requests wake each shell.

Owning crates: `frust-shell-common`, `frust-shell-desktop`, `frust-shell-android`, `frust-shell-ios`

Read when: changing `FrameInputs`, a paced or paint-only frame, a frame wake hook or render-thread
scheduling.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| Render-thread scheduling (`schedule_render_thread`, Android and iOS) | Each mobile `render_loop` starts by putting its thread in `frust_reactive::thread_policy`'s `Frame` class (Android: nice `min(inherited, -4)`, so the UI thread's inherited -10 is kept; iOS: `QOS_CLASS_USER_INTERACTIVE`); Android logs `thread_policy::runtime_policy_summary()` there. The background runtime keeps tokio's blocking-pool size (no cap, no thread-start hook) and lowers only blocking-pool threads, once each on their first job, inside the `spawn_blocking` facade (`Background`: nice reference + 10 / `QOS_CLASS_UTILITY`; idle keep-alive `BLOCKING_KEEP_ALIVE`, 10 s); its async workers keep what they inherit. `FRUST_NO_THREAD_TUNING` restores the fixed render-thread priority (Android's -4 written over the inherited value) and tokio's defaults; desktop and web have no render-thread step (the blocking-pool lowering is the platform shim's, so it applies on Linux and macOS desktops too) |

## Data Flow

### Desktop frame path

winit events drive `AppTree`'s rebuild → layout → paint, then hand the scene across the render-split
channel for the render thread to encode and present (or run the tail inline, under the
`FRUST_NO_RENDER_THREAD` kill switch). The loop is dirty-driven, not continuous: a frame runs when
something asks for one, and a paced request resolves its next wake from that paint's outcome.

The desktop shell persists a pipeline cache through `frust-paths` after each surface install, so
later launches skip pipeline compilation on adapters that advertise `PIPELINE_CACHE` (in wgpu 30.0.1
any Vulkan adapter, never Metal or DX12); loading is best-effort, reading through to a legacy macOS
cache base. See [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md).

### Mobile frame path

Both mobile shells gather an identical `FrameInputs` OR-list each tick — input-for-input comparable
across platforms — and consult the shared `frame_gate` for a run/skip decision before rebuild →
layout → paint → present. Android drives it from a Choreographer callback, iOS from a CADisplayLink
tick. Every shell gates layout on the drained change flags or a force (first layout, surface
size/scale change, iOS surface reinstall); the frame gate alone decides whether a frame runs.

`focus_or_ime_changed` is an *edge* (from a focus/IME generation counter, cached per handle,
committed only on a frame that actually runs), not a level: a steady focus session neither forces a
frame every tick nor blocks pacing, so a paced (`CosmeticLoop`) frame like a blinking caret
throttles to the theme's `cosmetic_loop_rate` even while focused, while a focus/IME transition owes
exactly one frame (during a paced loop, the loop's next paced frame carries it).
`deferred_callbacks_pending` is the other run-forcing input, a peek at CORE's pending-result-flush
flag so a Housekeeping flush owed with nothing else dirty still runs. `repaint_owed` (from the
required `AppTree::repaint_pending`, gathered before the gate decides) is a run-forcing input too,
and a disqualifier for `is_paced_only_frame`, so a repaint request is never held to the paced
interval; `take_repaint_owed` drains once the frame is committed to run. When it is the sole input
(`is_repaint_only_frame`) and no layout is forced, both shells run a **paint-only frame**: no
tracked rebuild, change-flag drain, layout or pre-paint semantics publish, while presented-frames,
the retained ledger, paint, the `needs_frame` latches and platform-view ingest still run, and
semantics publish after paint whenever paint moved the semantics generation. There is no wake hook
on mobile: the Choreographer/CADisplayLink tick every active frame.

**Per-request paced interval:** a paced request may name its own cadence
(`PaintOutcome::paced_interval`, core's MIN-fold over the pass). Each mobile shell latches it for
the *next* tick's pre-paint decision; desktop reads it straight into its next wake. Both resolve it
through `max(cap, requested)`: the theme's `cosmetic_loop_rate` is a **ceiling, not a target**. The
mobile pacing anchor re-anchors to `now` when the interval changes, so a flip cannot double-fire,
and a tick carrying the focus/IME edge tightens pacing back to the bare theme cap (see
[LIMITATIONS.md](../LIMITATIONS.md)).

**iOS render loop.** Every iteration of the iOS `render_loop` runs inside an autorelease pool, with
the wait for the next message outside it, because that thread has no run loop and nothing it
autoreleases would otherwise be drained.

### Wake requests

**Texture wake.** A texture-sink push owes a frame (`frust::texture::request_frame`; see
[RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)): mobile frame gates OR
`texture_bus::take_frame_owed` beside `take_retained_repaint`, desktop's `set_frame_request_hook`
posts `ShellUserEvent::TextureFrameOwed` (one shell per process assumed), and web does not poll it
yet.

**Repaint wake.** `frust_core::request_repaint` (see
[CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md)) is woken the same way: desktop and web install
`set_repaint_hook` posting `ShellUserEvent::RepaintOwed` (desktop clears it beside the texture
hook), and `take_repaint_owed` runs at the top of the frame. Desktop pushes semantics again after
paint on every frame whose paint moved the semantics generation, and runs a frame paint-only (no
rebuild, IME re-sync, change-flag drain, layout or pre-paint semantics push) exactly when
`FrameCauses::paint_only` holds: a repaint pending and no other cause — no window or user event
other than the repaint wake, nor self-requested redraw, since the last completed frame
(`other_frame_cause`), tracked scope clean, no pending change flags or result flush, the last paint
asked for no further frame, layout current. Web wakes on it but its rebuild stays unconditional.

**Unpresented-frame retry (Android).** A main-surface frame that presented nothing because its
swapchain was reconfigured or no image could be acquired raises the same process-wide flag as a
refused retained page (`frust_shell_common::render_split::request_retained_repaint`), so the next
Choreographer tick's gate runs one more frame. It does so only while the surface is still ready and
the engine did not refuse the frame (`wants_another_frame`). The retry is not capped: a ready
surface whose acquire keeps failing is asked again every vsync tick. iOS, and Android's hosted and
overlay surfaces, do not do this yet (see [LIMITATIONS.md](../LIMITATIONS.md)).

**Follow-up frame for a missing native view (Android and iOS).** The platform-view differ hides a
view after two frames without it and disposes it after thirty
([native-view-hosting.md](native-view-hosting.md)). When a shown view was missing from the frame
just drawn, the shell requests one more frame, so a view no longer painted but not torn down (a
hidden `indexed_stack` tab) is hidden without further input. That disposes nothing: on an idle app a
mounted tab's view stays hidden, though 30 frames without it still dispose it. The desktop shells do
not request this frame.
