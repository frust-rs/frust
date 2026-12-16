# Motion, Presence and Card Switcher

Implicit-animation vocabulary, reduce-motion handling, `presence` and the card switcher stage.

Owning crates: `frust-widgets`, `frust-theme`

Read when: changing animated widgets, `animated_size`, `presence`, `detent`, `card_switcher`, or
reduce-motion behaviour.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::motion` | Implicit-animation and transition vocabulary, `card_switcher` (see *Card Switcher*), `detent` (pure `Detents` snap-point math, driving the shadcn and Material modals, + a headless `DetentController`, whose first in-tree consumer is the playground Sheet section) and `presence(open, child)` (`.timing`, `.on_exited`): kept-mounted and owner-controlled — always built and laid out, painted only while visible, input only while open, semantics only while visible; `on_exited` rides the next Housekeeping flush and fires only once an exit is painted (a cleanup cue); core retains no absent view. `MotionExtras` (`extended` 800, `reduced_fade` 120 ms; 0 snaps) sets every reduce-motion collapse |

## Data Flow

- Motion flow: implicit-animation and transition widgets resolve default timing from `Theme.motion`,
  collapsing to a short crossfade under `reduce_motion`; decorative loops request paced frames.
  `reduce_motion` is a floor, not an assignment: every baseline defaults it `false`, and a mobile
  shell OR's the OS accessibility preference over the theme's (`effective = authored || os`, sensors
  in SHELLS_ARCHITECTURE.md) — an authored `true` is never un-reduced by an OS report of `false`.
- Detent flow: `Detents` holds the pure snap-point math. `DetentRules` (`Floor`, `Overdrag`,
  `ReleaseTargeting`) opts the `_with` methods into a floor above closed, a resisted drag past the
  bounds (`RubberBand`, at the scroll code's 0.5) and a projected release
  (`DEFAULT_FLING_PROJECTION`, about 0.499 s of the release velocity); the default rules
  reproduce the plain methods, which
  the shadcn and Material modal hosts still use alone. `DetentController` drives that math from a
  drag (`begin_drag`, `drag_by`, `release`) and from `animate_to` / `release_to` (a `DetentTarget`),
  `set_detents` and `set_reduce_motion` (a bool on the controller: moves land at once). `advance`
  runs only while it settles, with the paint frame time; the release velocity is read on the raw
  input clock (`EventCtx::input_time`). Under rubber band `progress()` can exceed `1.0`. The
  playground Sheet section is the in-tree consumer; the feel constants (rubber-band resistance,
  projection time) are community approximations that no device judgement has checked yet (the Sheet
  section's manual checks in the playground README; `detent-sheet-handle-only` in
  [LIMITATIONS.md](../LIMITATIONS.md)).

## Animated Size

`animated_size(child)` (`AnimatedSize` is the PascalCase alias; `motion/animated_size.rs`): a
single-child box that animates its own width and/or height between fixed extents while the child
stays mounted. `.width(px)` / `.height(px)` name a target per axis (a negative or non-finite value
reads as `0`); an axis with none takes the child's size, and with neither set it is a transparent
wrapper. The first mount sits at the target; a later change animates from the current extent,
value-continuous mid-flight, on the theme's `default_spatial` timing unless `.timing(..)` is set.
`.clip(bool)` (default `true`), `.alignment(..)` (default top-left) and `.on_end(..)` (once per
landed transition, a `reduce_motion` snap included, from the pass after the landing paint) are the
other knobs.

- **Cost:** paint advances the extent and layout reads it, so paint requests a relayout every frame
  an axis moves; the child is laid out tight to the extent on animated axes and the parent
  relayouts its siblings. The `animated_size` test records the child laid out at most once per
  frame, exactly once per frame whose extent moved, and never at rest; it records no timing.
- **A custom layout follows an animation** the same way: the widget advances its own controller in
  `paint` and calls `PaintCtx::request_layout` while it moves, reading the value in `layout`
  (`animation-and-time.md`). `PresenceWidget::driver()` hands out the `Presence` for inspection
  only.
- **Zero size:** at extent 0 the child stays mounted with its state, laid out at 0 and clipped; the
  box takes no pointer input and is left out of semantics and focus traversal while its area is
  zero, even for a child that overflows.
- **`reduce_motion`:** the box snaps to the target in one relayout and requests no further frames;
  `.timing(..)` is ignored.

## Card Switcher

`motion/card_switcher.rs` (`card_switcher`, `CardSwitcherView`): an app-switcher stage over one live
child. The child shrinks through `ChildPod::set_transform` about the centre under a parent-space
rounded clip, with the shadow and scrim painted at the pattern's own scope; input to the shrunken
child is blocked (a tap closes) but only within the pattern's bounds (`blocked_pointer`). It owns
its ramp (a `make_driver` + `Tween`; `reduce_motion` snaps geometry and cross-fades alphas over
`MotionExtras::reduced_fade`). Peers sit in a horizontal `ScrollSurfaceCore` strip on
`PageSnap::extent(stride)` over the default physics (Android clamps the ends) with tap-only
selection: a fling never selects, taps during a centring tween are ignored, a wheel does not scroll
it, and it registers no nested claim. `expanding(i)` fades the slots while a peer opens (the
`on_select` handshake), `.dots_for(count, current)` fills the indicator slot and
`.on_center_changed` follows the strip a Housekeeping pass late. Bounds in
`card-switcher-blocking-bounded`, `card-switcher-tap-only-selection` and
`card-switcher-android-strip-ends-clamp`.
