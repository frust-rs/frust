# Keyboard Focus Conventions

Baseline Tab stops, focus narrowing in containers, appear-focus for overlay hosts and focus-link
routing.

Owning crates: `frust-widgets`, `frust-core`

Read when: changing a Tab stop, a container that paints some children, an overlay host, a focus
ring, or a router.

## Keyboard Focus and Shortcuts

- **Baseline Tab stops.** `Button` (unless disabled), `Checkbox`, `Radio`, `Slider` and `TextInput`
  (when enabled) answer `is_focusable`. While focused, `Button`/`Checkbox`/`Radio` activate on
  `is_activation`, `Slider` steps 0.05 on the arrows and jumps on Home/End, and `TextInput` declines
  Tab, the function keys and every chord it does not decode (it still decodes Ctrl/Meta + c/x/v/a
  and the legacy Insert/Delete chords; Alt is never a chord modifier), so app chords reach the
  registry while a field has focus; a bare Escape blurs it and is declined too, so a modal around it
  closes on the same press. A primary **mouse** press on the four controls requests focus
  (pointer-sourced, so `KeyboardOnly` paints no ring) and the next Tab continues from there; a touch
  tap activates without claiming focus (the root still reads an unclaimed tap as a blur at its Up,
  so a plain sibling field blurs as before; a dialog or sheet that re-claims focus on its chrome
  keeps the field's input surface and focus holder, but typed keys stop reaching the field until
  it is tapped again, `dialog-chrome-press-strands-field-keys` in
  [LIMITATIONS.md](../LIMITATIONS.md)). A custom widget that claims focus on a press either
  publishes its `ImeState` in that pass or accepts that the root drops the standing surface, unless
  the widget already held a live link; a `TextInput` publishes on every primary press for that
  reason. `Button`, `Checkbox`, `Radio` and `Slider` paint a keyboard-focus ring (`focus_ring.rs`,
  under `PaintCtx::is_focused_for_ring`); `TextInput` paints its focus border.

- **A control that takes keyboard focus is a Tab stop only while it can act.** It answers
  `is_focusable` while enabled, declines Tab and every key it does not use so traversal moves on,
  calls `SemanticsCtx::set_focused` on its node when `has_focus` (so a control reached by Tab or a
  focus return is the focused node at once), and draws its ring under
  `PaintCtx::is_focused_for_ring` (a text field keeps `has_focus`, below). A group that is one stop
  with a roving item keeps that item on an enabled one and is no stop when none is enabled.

- **A container that paints only some children narrows `visit_focus_children` and forwards
  `Shortcut`/`Key` only to those.** A kept-mounted panel visits its content only while open.
  `NavigatorWidget` visits its Current page and routes keys to its input-routed page(s), none while
  a transition runs; `IndexedStackWidget` takes its selected child, `TwoPaneWidget` the pane or
  panes it shows, a pattern switcher its incoming child (the frozen exiting one paints but never
  answers), `Either`/`EitherOfN` its live arm, and `AnimatedOpacity` settled at opacity 0 answers no
  chord or key. `Stack` paints every child, so every child receives them.

- **An overlay host takes focus as it appears through `AppearFocus`, never a hand-rolled request.**
  Hold one per host and call `AppearFocus::paint(ctx, open)` every paint before painting the content
  (so an `autofocus` field inside binds later and wins, as does one the user presses first), from
  the floated pod's own content paint when the surface floats, and with `open: false` while closed,
  or a reopen never requests (a host that replaces its panel per open may use a fresh one instead).
  A modal host always takes focus; an anchored host takes it only when its caller opts in with
  `focus_on_appear(true)` (default `false`): a menu, select or popover opts in, a panel whose
  trigger is a text field the user keeps typing into does not, and a tooltip never takes focus. A
  modal barrier lets a bare Tab through only when the modal is pushed as a page, where traversal is
  confined to it.

- **A design system's focus visual is the consumer's call.** `frust_shadcn::button` is the reference
  keyboard-only consumer: its ring and ring-coloured border read `PaintCtx::is_focused_for_ring`,
  like upstream's `focus-visible:` — true under the root's `FocusRingPolicy` (`KeyboardOnly` by
  default: focus came from Tab and no pointer press has landed since; `Always`; never under
  `Never`). `frust_shadcn::input` keeps `has_focus`, because the browser shows `:focus-visible` on a
  text field focused by a click too.

- **A router ends a child's focus link only on a claim elsewhere.** A press that claims no focus
  leaves every link alone: the root blurs at the Up of a tap, and a drag or a cancel ends nothing,
  so a page can scroll under a focused field. A router ends another child's link only when the same
  dispatch records a focus claim through a different child. A hand-rolled router calls
  `authoring::retire_stale_focus_links` before it dispatches and detects the claim with
  `event_child_reporting_claim` or `route_event_reporting_claim`, and sends whatever
  `InputEvent::is_focus_routed()` accepts (`KeyUp` included) to its focused child rather than
  matching variants by hand. Any gate on "the content holds focus" (an Escape guard, a session
  check) reads `holds_live_focus`, never `is_focused`.
