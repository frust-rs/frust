# Event Routing, Broadcasts and Transformed Pods

The three routing classes of `RenderRoot::event`, the input vocabulary and pods placed under an
affine.

Owning crates: `frust-core`

Read when: changing `RenderRoot::event`, `InputEvent`, broadcast handling, `ChildPod::set_transform`
or hit-testing.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-core::event` / `animation` / `semantics` | Input/gesture routing, animation curve vocabulary, window insets (incl. window-control corners), and pull-based accesskit semantics (`RenderRoot::focus_info` -> `FocusInfo`, `SemanticsCtx::has_focus`: baseline Button, Checkbox, Radio, Slider, TextInput and a selectable `RichText` publish their focused node through `SemanticsCtx::set_focused`, as do the design-system controls that take keyboard focus; `SemanticsAction`, a platform action routed to the widget that published its target — see Data Flow's Accessibility actions). `event/` splits into `pointer`, `key`, `ime`, `input`, `flags`, `pass`, `contact` and `ctx` |

## Data Flow

- `RenderRoot::event` routes input through the retained tree, tracking capture/focus without a
  separate registry. Events fall into three routing classes: hit-tested (pointer/scroll),
  focus-routed (`Key`/`KeyUp`/`Ime`/`EditCommand`, `is_focus_routed()`, delivered down the recorded
  focus path to whatever widget holds focus *at delivery* — a clipboard verb belongs here because it
  is *about the selection*, which lives wherever focus is), and **broadcast** — `Housekeeping`,
  `Overlay`, `Shortcut`, `ShortcutReleased`, `Semantics` and a file drop's `FileDropPhase::Ended`
  follow-up, events every container forwards ahead of its capture/focus/hit-test logic and never
  consumes. A broadcast reaches every child except `Shortcut`, which a container narrows to the
  children that take input (a navigator's Current page, an `IndexedStack`'s selected child) so a
  hidden declarer never answers. An unhandled `Key` goes on to the declined-key chain (see Keyboard
  Shortcuts and Traversal). Per pointer event, `ChildPod` records the smallest hit-testing pod
  (`Widget::hit_test_self`; layout wrappers opt out) for `EventCtx::track_pointer_hits`, a
  pass-scoped side channel.

- **Transformed pods.** `ChildPod::set_transform(Option<kurbo::Affine>)` places a child under an
  arbitrary affine, opt-in and unset by default. While set, `ChildPod::contains`/`event_child` map a
  point or a positioned event (`InputEvent::transformed`) through the inverse before hit-testing or
  delivery, paint brackets the child in `PaintScene::push_transform`/`pop_transform`, and
  `ChildPod::semantics_child` reports the subtree at the transformed rect's axis-aligned bounding
  box (an approximation — see `transformed-subtree-semantics-aabb` in
  [LIMITATIONS.md](../LIMITATIONS.md)). `frust_core::hit::point_in_transformed_rect` is the public
  helper a canvas hit closure or a pan/zoom container tests against directly (see
  WIDGETS_ARCHITECTURE.md). A transform with no inverse (singular, non-finite) hits and paints
  nothing; a pod with no transform takes the exact pre-existing path.

- **Scroll consumed.** `EventOutcome::scroll_consumed` (logical px, offset space, positive toward
  the content's end) sums what the pass's scroll surfaces reported through
  `EventCtx::report_scroll_consumed`: the change in each one's stored position, past-edge
  displacement included, for a drag `Move` or a wheel step. It folds child to parent with the other
  request flags (a hosted pod and a floated pod's ambient route included) and starts at zero each
  pass; motion the paint pump advances is reported by no pass. A component boundary carries it too.

- **Accessibility tap fallback.** The tap a platform `Focus` or an unhandled `Click` falls back to
  on a node inside a hosted surface travels as that surface's own pointer events, never as
  main-surface input.

## Key Types

| Type | Purpose |
|------|---------|
| `EventCtx` / `EventOutcome` / `InputEvent` | Event-pass context, result, and input vocabulary — including the broadcast variants (`Housekeeping`, `Overlay`, `Shortcut`, `ShortcutReleased`, `Semantics` carrying a `SemanticsAction` its publisher reads with `semantics_slot`; a file drop's `Ended` phase also broadcasts) and the focus-routed `KeyUp` and `EditCommand` (see Data Flow), the pass-scoped `modifiers()` (see Held Modifiers and Key Release), `input_time()` (the raw input clock, `FrameTime::ZERO` outside a root dispatch), declined-key forwarding (`forward_declined_keys_to`/`consume_overlay_key`), opt-in hover claiming (`claim_hover`/`is_hovered`), the multi-contact pair (`pointer_id`/`capture_contacts`), and the per-pass request channels (`set_cursor`, `write_clipboard`, `request_paste`, `dispatch_edit_command`); `pointer_press_seq()`, a per-thread count of bare pointer `Down`s of any button or contact, taken at the root dispatch before the contact gate and overlay route (a swallowed `Down` still counts); `Up`, `Move` and `Cancel` never change it, so an uncaptured gesture records it on `Down` and acts on `Up` only while it is unchanged |
| `frust_core::hit::point_in_transformed_rect` / `checked_inverse` | Hit-testing helpers for content drawn under an arbitrary `Affine` — what `ChildPod::set_transform` uses internally, exposed for a canvas hit closure or pan/zoom container |
