# Interaction Semantics: Events, Focus Routing and Input

The `Widget::event` rules: press and release, primary-button gating, controlled components,
broadcasts, focus routing, coordinates, insets and `Cancel`.

Owning crates: `frust-widgets`, `frust-core`, design-system plugins

Read when: writing or changing a `Widget::event` implementation or a container that routes events.

## Interaction Semantics

Conventions for `Widget::event` implementations in every interactive `frust-widgets` widget:

- **Fire on up-inside, not down.** A press captures the pointer on `Down` and tracks a `pressed`
  visual on `Move`, but the callback fires only on `Up` and only if the release lands inside the
  widget's bounds; `Cancel` (platform gesture steal) clears the pressed state without firing:

  ```rust
  PointerPhase::Up => {
      if inside(p.position, ctx.size()) { (self.on_press)(ctx); }
      self.pressed = false;
  }
  ```

- **Only `PointerButton::Primary` starts a press/capture/activation.** A secondary press is a
  context gesture — for a context-menu trigger or the `TextInput` selection toolbar (it claims
  focus, moves no caret, toggles the bar) — never the widget's own `on_press`/`on_toggle`/
  `on_change`. A barrier or light-dismiss layer may consume any button to close but enters no press
  state from a non-primary one; focus/IME re-claims stay button-agnostic. Each widget tree keeps its
  own crate-private predicate (`frust_widgets::authoring::presses`, `frust_shadcn::hit::presses`,
  each catalog's `press::presses`), no cross-crate dependency.

- **Controlled components never self-mutate.** `Checkbox`/`Slider` report the *requested* value
  through `on_toggle`/`on_change` and leave `checked`/`value` untouched until the next `rebuild`
  feeds the app-confirmed value back down — never flip `self.checked` inline in a handler.
  `TextInput` is controlled too: `rebuild` applies the view's `value` set-if-different, so an app
  that rejects/transforms input in `on_change` sees its own value win next frame.

- **A container checks `InputEvent::is_broadcast()` before anything else.** A broadcast
  (`Housekeeping`, `Overlay`, `Shortcut`, `ShortcutReleased`, `Semantics`, a file drop's `Ended`) is
  not user input: routing helpers forward it ahead of the capture/focus/hit-test branches below,
  never consume or short-circuit it, and report `Ignored` whatever children returned. It
  reaches *every* child except a `Shortcut`, which a hidden or covered child must not receive; only
  the owner an `Overlay` quotes acts on it, a declarer answers only its own `ShortcutId` and a
  `Semantics` only where `EventCtx::semantics_slot()` is `Some`, never a blanket `Handled`
  (`docs/CORE_ARCHITECTURE.md`'s event-routing data flow).

- **Focus routes by recorded path, like capture; `Key`/`KeyUp`/`Ime`/`EditCommand` events never
  hit-test.** A container forwards them to its focused child; a `Down` that doesn't (re)claim focus
  on the child it hits blurs the chain. **A structural container rebuild clears capture and focus
  only where identity is actually lost** — per slot or key-matched, not a blanket clear (the
  positional rule is in [child lists](../widgets/child-lists-and-erasure.md)). A
  reconciler that tears down (or type-swaps) a focused pod has no `RenderRoot` handle inside a
  `BuildCtx` pass, so it marks the pod orphaned instead, gated on the *live* focus chain —
  `ctx.has_focus() && pod.is_focused()`, never the recorded `focused` flag alone, which a
  hand-rolled container's teardown can hit stale under an already-blurred ancestor; the root's
  cached focus/IME state releases on the same rebuild (`docs/CORE_ARCHITECTURE.md`'s Focus/IME
  Lifecycle). **The same gate binds a container that publishes a cleared IME surface** (the
  navigator's `needs_ime_clear` producers, `PatternSwitcher`'s): an inactive publish *is* a session
  release, so raise it only for an outgoing/covered subtree that was itself on the live chain — on a
  push, the page being **covered**. One severing path is registered: a type swap inside a wrapper
  re-boxing an `AnyView` (`docs/LIMITATIONS.md`, `focus-wrapper-erasure-swap-blind`). One is latent
  and unregistered: the hand-rolled navbar/tabbar item lists never clear a truncated item's focus
  link, harmless while nav items take no focus.

- **A focusable control answers `Widget::is_focusable` and activates only on a bare, non-repeat
  Space/Enter while focused;** its keyboard-focus look reads `PaintCtx::is_focused_for_ring`, while
  a text field keeps `has_focus`. It also calls `SemanticsCtx::set_focused` on its node when
  `has_focus` is true, so assistive technology follows focus at once (WIDGETS_CODE_STANDARDS.md's
  Keyboard Focus and Shortcuts).

- **Input constants have one source.** Gesture thresholds (`TOUCH_SLOP`, `MOUSE_SLOP`,
  `LONG_PRESS_MS`, `DOUBLE_TAP_MS`, `DOUBLE_TAP_SLOP`, `PAN_SLOP`), scroll/fling tuning
  (`WHEEL_LINE_PX`, `FLING_DECAY`, `FLING_STOP`, `VELOCITY_WINDOW_MS`), `VelocityTracker` and
  `TapCounter` live in `frust-core::input` (re-exported as `frust::input`). Import them, never copy
  them. A custom raw-pointer recogniser counts multi-taps with `TapCounter` rather than its own
  window arithmetic. Time reaches the event pass through `EventCtx::input_time`; two `FrameTime`s
  are only ever differenced, and `input_time` is differenced against another `input_time`.

- **Events are logical-coordinate by the time they cross `AppTree`.** Every platform boundary
  (winit, JNI `nativeOnContact` / `nativeOnTouch`, the C `frust_dispatch_contact` /
  `frust_dispatch_touch`) hands the tree logical pixels — widget/container code never divides by
  scale factor. The contact entries' tool numbers are defined twice per platform and change
  together: `CONTACT_TOOL_*` in `FrustSurfaceView.kt` and in `frust-shell-android`'s
  `app/input.rs`; `FrustContactCode` in `FrustView.swift` and `IosAppHandle::TOOL_FINGER` /
  `TOOL_PEN` in `frust-shell-ios`'s `app/input.rs`.

- **Insets follow the same physical-at-FFI, logical-inside rule as coordinates.** Android's physical
  `Insets` and iOS's logical `safeAreaInsets` meet in the FFI-boundary `logical_insets` helper, so
  widget code only ever sees a resolved `WindowInsets` in logical px.

- **A self-sizing chrome widget consumes its own window inset exactly once, in its own `layout`,
  never pre-inset by its container** (`Scaffold`'s R-B4-inset: `app_bar`/`bottom_bar` self-size for
  their top, bottom and, for the Material top and navigation bars and the Glyph app bar, left/right
  edges this way, so a bar that doesn't self-inset must wrap itself in `safe_area(...)` instead —
  see the Scaffold flow in [layout-and-overlays.md](../widgets/layout-and-overlays.md)).
  `safe_area` removes what it consumed, so wrapping a self-insetting bar in it is harmless but
  leaves the band unpainted — pick one.

- **A `Cancel` arm must never call `EventCtx::state_mut`.** It may only clear internal flags
  (`self.pressed`/`self.captured`/`self.armed`) and request a redraw. A rebuild can synthesize a
  `Cancel` to a still-captured child over a throwaway `()` state (`docs/CORE_ARCHITECTURE.md`'s
  event-routing data flow) — reaching for real state there panics on the `()` downcast, a tripwire.
  A closing callback owed when the widget is removed goes through `ctx.defer_final::<State>` from
  `View::teardown` instead.

- **Read `ctx.modifiers()` at the event that acts on it** — the `Down` that picks a mode, the `Move`
  that applies one — never from a `Cancel` arm and never cached across events: it is pass-scoped, so
  a stored chord goes stale on the next change and reads `NONE` outside `event`.

- **A container that suppresses routing to its children must cancel their capture, clear their
  focus, and publish a cleared IME surface — in that order, with no bypass.** This binds any
  container that stops forwarding events to an already-interactive child (the navigator's
  mid-transition input block is the reference impl); skipping it leaves a child armed or a stale
  focus/IME surface behind after the block lifts. A cleared surface is a full root focus/IME session
  release, not a value update (`docs/CORE_ARCHITECTURE.md`'s Focus/IME Lifecycle). The rule binds
  a container that suppresses all routing; a pointer-only suppressor cancels capture and hover and
  keeps focus and the IME surface (`ignore_pointer` is the reference).
