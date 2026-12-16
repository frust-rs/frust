# Animation, Time and Reduce-Motion Conventions

The two clocks, paint-driven animation controllers, motion-token timing and perpetual loops.

Owning crates: `frust-widgets`, `frust-core`

Read when: adding an animation, reading a frame time, requesting frames, or honouring reduce-motion.

## Animation Conventions

- **No `Instant::now()` in `frust-core`/`frust-widgets`.** Time enters the framework only from a
  shell, as the `FrameTime` passed into `RenderRoot::paint`/`PaintCtx::frame_time` — desktop reads
  its own `Instant` epoch; Android/iOS pass through the platform's frame clock. Widget code
  only *differences* two `FrameTime`s, never reads a wall clock directly. Two clocks: `frame_time()`
  is the scaled animation clock (`animation_time_scale`) and drives animation controllers;
  `input_time()` is the raw shell clock for gesture timers (long-press, double-tap windows, caret
  blink), velocity timestamps and auto-scroll, so a time scale never stretches the baseline's input
  timing. Some catalog widgets still time input on `frame_time()`, so under a scale other than 1.0
  (a devtools `set_animation_time_scale` call or an app's own) their gesture and dwell timing
  stretches or shrinks with the animation: beUI tooltip hover delay and `otp_input` caret blink,
  Glyph toast auto-dismiss hold, Material snackbar hold and the slider haptic scheduler, and the
  fling stamps of Material dismissible, carousel, sheet and overlay/modal, Glyph sheet, shadcn
  `message_scroller` and overlay/modal, and beUI `message_scroller`; the event pass reads the same
  raw clock through `EventCtx::input_time()`;
  `DragCoordinator::report_target_bounds` is stamped with `input_time()`, one clock for every
  reporter on a coordinator.

- **An animation controller advances during paint, not on a timer.** A widget holds an
  `anim::AnimationController`, calls `advance(ctx.frame_time())` once per paint and, while it
  returns `true`, calls `PaintCtx::request_frame()`. **A layout-affecting animation calls
  `request_layout()` instead** (implies `request_frame`) — reserve bare `request_frame` for a
  paint-only animation, or the mobile intra-frame layout skip leaves it unresized
  ([SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s frame-pipeline data flow).

- **A transition pattern's default timing resolves from `Theme.motion`, never a hand-rolled
  duration, and collapses under `reduce_motion`.**
  `PatternSwitcher`/`AnimatedOpacity`/`AnimatedScale` resolve `MotionScheme`'s
  duration/easing/spring tokens by default (an explicit `.timing(...)` call always wins); every
  pattern substitutes a short linear crossfade under `reduce_motion` instead of a bespoke variant.
  `reduce_motion` overrides an explicit `.timing(...)` too: `AnimatedOpacity` runs a linear fade of
  `MotionExtras::reduced_fade` (default 120 ms; 0 snaps; no enforced upper bound, the theme picks
  it) and `AnimatedScale` snaps to its target on the first paint with no frame request (a mid-flight
  flip lands on the next paint); `card_switcher` follows the same shape. A new motion pattern
  collapses its geometry, fades only alphas over `MotionExtras::of(theme).reduced_fade_duration()`
  (never a literal 120 ms) and ignores an explicit timing while reduced. A short linear reduced fade
  satisfies reduce-motion: widgets, `network_image` included, collapse to it rather than skipping.

- **A perpetual decorative loop calls `PaintCtx::request_frame_paced` (`TickClass::CosmeticLoop`),
  never bare `request_frame`.** `request_frame` stays `TickClass::Transition` (unpaced) — correct
  for a spring or any transition with a user-visible endpoint. A shimmer/spinner/pulse with no
  endpoint requests the paced class instead, letting the mobile frame gate throttle it to
  `MotionScheme::cosmetic_loop_rate`, and must still honor `reduce_motion` (freeze in place, stop
  requesting frames). **Input-driven frames are never paced.** A loop far slower than the cap (a
  ~500ms caret blink against a 30Hz shimmer) names its own cadence with
  `request_frame_paced_at(interval)` instead of the bare call — still `CosmeticLoop`-classified and
  still `reduce_motion`-honoring, just at an explicit interval rather than the theme's default rate.
  `TextInput`'s caret is the shipped example, with one deliberate exception to the freeze-in-place
  rule above: it freezes **visible** rather than hidden (a position cue must stay legible) while
  still dropping all frame requests when frozen.
