# Multi-Contact Pointers, Scale Gestures and File Drop

Pointer contact identity, multi-touch capture rules, the scale gesture event and the desktop
file-drop event.

Owning crates: `frust-core`

Read when: changing `PointerId`, `capture_contacts`, `ScaleEvent`, or `FileDropEvent` handling.

## Data Flow

- **Multi-contact pointer routing.** A `PointerId` (`PointerSource::Mouse`/`Touch` plus a slot)
  names a live contact; `PointerEvent` itself carries no identity. A shell reports a non-mouse
  contact as `InputEvent::PointerContact { pointer_id, event }`; the root unwraps it and delivers
  the plain `InputEvent::Pointer` a widget already handles, with `EventCtx::pointer_id()` reporting
  which contact it was (`PointerId::MOUSE` for a bare `Pointer`). With no live capture, slot `0` is
  hit-tested exactly like the mouse and a capture taken on its `Down` latches that id as the
  claimant; slot ≥ 1 is dropped. While a capture is live, the claimant's events take the captured
  path as usual; another contact reaches only the captor — the widget that called
  `EventCtx::capture_contacts()` on its capturing `Down` — and nothing above it on the active path:
  each intervening container is handed an inert `InputEvent::Overlay` broadcast instead of running
  its own pointer handling, while the real event rides alongside, re-based into each pod's space
  (`ChildPod::event_child`/`walk_secondary`/`dispatch_local`); where a container does not forward
  broadcasts to its children (an overlay owner whose captured pod is a floated surface), the real
  event falls back to ordinary delivery to that child alone. Only the claimant's `Up`/`Cancel`
  releases the capture. A per-thread `ContactPass` guard brackets each root dispatch with the
  contact identity and opt-in flag so both survive a `ComponentWidget` boundary's fresh `EventCtx`.
  A container that takes a gesture over from a captured child releases it through
  `EventCtx::release_captured_child`, not `ChildPod::set_active(false)` directly: the claimant keeps
  the capture until its own `Up`/`Cancel`, but the captor's contact opt-in ends (`capture_contacts`
  clears) when the released subtree held it. `crates/frust-widgets/tests/contact_forwarding.rs`
  pins the contract, driven through a real `RenderRoot`: when several widgets on the active path
  call `capture_contacts` in the same capturing `Down`, the outermost is the captor and receives
  every other contact's real events with that contact's id, while an inner one hears nothing for
  them unless the captor forwards; a captor that re-delivers a secondary contact with `event_child`
  gives the child that contact's own `pointer_id`; `release_captured_child` called from the
  captor's own handler cancels the child and keeps the captor's routing, so a later contact still
  reaches it and the released child gets no claimant moves; and when a captor is removed mid-gesture
  nothing stays captured once the claimant lifts and a fresh `Down` reaches its replacement (the
  claimant latch itself lasts until the claimant lifts, which the tests do not assert).
- **Scale gestures.** `InputEvent::Scale(ScaleEvent { phase, scale_delta, focal, velocity,
  rotation_delta })`
  (`ScalePhase::Begin`/`Update`/`End`) is hit-tested and bubbles exactly like `Scroll`;
  `OverlayEventKind::Scale` is its floated-surface mirror, and `InputEvent::position`/`translated`/
  `transformed` cover both new variants alongside the existing ones. `rotation_delta` is radians,
  positive clockwise on screen, and `0.0` where the source has no rotation (wheel, trackpad pinch,
  `Begin`/`End`); the overlay variant carries the same field.
- **Desktop file drop.** `InputEvent::FileDrop(FileDropEvent { phase, position, paths })`
  (`FileDropPhase::Hover`/`Drop`/`Cancel`) is hit-tested and bubbles by `position` exactly like
  `Scroll`, so a container routes it with no change of its own. It is deliberately **not** routed
  through the overlay pre-pass: a native OS drag is a window-level signal with no floated-surface
  concept on the platform side, so it is hit-tested straight against the main tree — a drop target
  living inside a popover is a gap this does not close (see `file-drop-desktop-only` in
  [LIMITATIONS.md](../LIMITATIONS.md)). Only `frust-shell-desktop` publishes it today (see
  [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)); Android, iOS and web publish nothing. Every
  `Drop` or `Cancel`, handled or not — it may resolve over a region with no drop target, or be
  handled by one widget while the drag opened state in another — is followed by `RenderRoot::event`
  in the same call with `FileDropPhase::Ended`, a positionless broadcast (`is_broadcast()`), so all
  state the drag opened (`frust-widgets`' external drag sessions, one per coordinator) ends;
  answering it must be idempotent. Dropped `paths` arrive verbatim from the OS drag source and are
  untrusted input.

## Key Types

| Type | Purpose |
|------|---------|
| `PointerId` / `PointerSource` | A pointer contact's identity (device plus slot), riding beside a `PointerEvent` and read via `EventCtx::pointer_id()` — see Data Flow's Multi-contact pointer routing |
| `ScaleEvent` / `ScalePhase` | A pinch/zoom/rotate gesture event, hit-tested and bubbling like `Scroll` — see Data Flow's Scale gestures |
| `FileDropEvent` / `FileDropPhase` | A desktop OS file-drag event (`Hover`/`Drop`/`Cancel`), hit-tested and bubbling like `Scroll`, bypassing the overlay pre-pass, plus the root's broadcast-only `Ended` follow-up to every `Drop`/`Cancel` — see Data Flow's Desktop file drop |
