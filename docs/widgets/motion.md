# Motion, Presence and Card Switcher

Implicit-animation vocabulary, reduce-motion handling, `presence` and the card switcher stage.

Owning crates: `frust-widgets`, `frust-theme`

Read when: changing animated widgets, `presence`, `detent`, `card_switcher`, or reduce-motion
behaviour.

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
  playground Sheet section is the in-tree consumer; the feel constants are untuned on devices
  (`detent-feel-constants-untuned`, `detent-sheet-handle-only`).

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
