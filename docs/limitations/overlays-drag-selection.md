# Limitations: Overlays, drag and drop, selection

Hover, overlay portal, modal dismiss, drag and file drop, selection and its toolbar.

### `catalog-input-timers-follow-time-scale` — some catalog input timers slow under a non-1.0 animation time scale

**Observed**: `frust-widgets` times input on `PaintCtx::input_time()`, the raw shell clock, so long-press, double-tap windows, caret blink, velocity stamps and auto-scroll ignore `set_animation_time_scale`. Some catalog widgets still time input on `frame_time()`, the scaled animation clock, so under a scale other than 1.0 their gesture and dwell timing stretches or shrinks with the animation.

**Applies to**: (a) input timers still on `frame_time()`: beui components/tooltip hover open delay, beui blocks/otp_input caret blink, glyph toast auto-dismiss hold, material snackbar auto-dismiss hold, and the material slider and range-slider haptic scheduler (borderline); (b) velocity and fling machinery that stores `last_frame_time`: material dismissible, carousel, sheet and overlay/modal; glyph sheet; shadcn message_scroller and overlay/modal; beui agents/message_scroller — only while the time scale is not 1.0 (a devtools `set_animation_time_scale` call or an app's own `set_animation_time_scale`).

**Why accepted**: the scale is a debugging and test lever, default 1.0, and the affected timers behave correctly at 1.0; moving each remaining widget's input timers is a per-widget change that is not a framework gap.

**Trigger for removal**: the listed catalogs read `input_time()` for their input timers and `frame_time()` only for animation drivers.

**Evidence**: `crates/frust-core/src/widget.rs` (`PaintCtx::frame_time` / `input_time` docs); the `frame_time()` reads in the listed catalog widgets' input paths.

### `hover-window-leave-standing` — hover and press chrome and the cursor shape can outlive the state that caused them, until the next pointer `Move`

**Observed**: nothing re-derives hover without a fresh uncaptured pointer `Move`. A `Down` that
ends a hover with the pointer then held still shows no tint for the press itself until the next
`Move`; a click's `Up` likewise ends the link, so a mouse resting where it clicked shows no hover
tint until it moves again; and a scroll or any other mutation under a stationary pointer leaves
stale hover/pressed chrome in place rather than re-testing the pointer against whatever moved. All
three resolve on the next `Move`, which makes them standing-until-next-move rather than stuck. The
cursor shape has the same window: `RenderRoot::cursor()` re-resolves only on a pointer `Move`
(captured included), so a widget torn down while its `EventCtx::set_cursor` request stands, or one
scrolled out from under a stationary pointer, leaves the last shape in place until the next `Move`.
The pointer leaving the window is not part of this: `RenderRoot::pointer_left` ends the link and
resets the cursor.

**Applies to**: any widget using `EventCtx::claim_hover`/`PaintCtx::is_hovered` or
`EventCtx::set_cursor`, on every shell. **Mobile adds one transient shape**: both mobile shells map a
touch drag to `PointerPhase::Move` and the hover pass does not consult the contact's
`PointerSource`, so a finger sliding over a non-capturing hover consumer tints it until the lift's
`Up` ends the link (only a **captured** pointer is refused structurally).

**Why accepted**: hover is derived only from a real pointer `Move`, with no synthetic re-derivation
pass, because a per-frame position re-test independent of input would give hover a polling loop
the rest of the pipeline does not have. The touch tint is bounded by the gesture. The cursor
residual is cosmetic (a stale shape, never a stuck-captured pointer); re-resolving it without a
`Move` would mean tracking every requester's liveness independently of input.

**Evidence**: `crates/frust-core/src/app/tests/hover.rs` (`a_captured_move_cannot_claim_hover`,
`a_down_up_or_cancel_ends_the_hover`, `a_non_pointer_pass_leaves_a_live_hover_standing`);
`crates/frust-core/src/event/pointer.rs` (`PointerSource`/`PointerId`);
`crates/frust-core/src/app/session.rs`'s `RenderRoot::cursor()` doc comment ("Residual: a widget
that is torn down … leaves the last shape in place until the next `Move`").

### `overlay-portal-v1-scope` — six named narrowings in the framework overlay portal

**Observed**: `frust::overlay_portal` and `frust::authoring::OverlaySlot` float a pod above the
whole app — owner-hosted, root-painted after the main tree, root-routed ahead of it — and the v1
seam declines six things, each named in its own source:

1. **No auto-focus on open.** A modal pod (`OverlayKeys::Modal`, or a consuming outside tap)
   masks main-tree shortcuts, confines Tab traversal to itself, and ends a main-tree focus session
   on the paint that registers it; focus returns to the opener on dismiss (`focus_scope`), but the
   pod's first focusable is not auto-focused (apps use `autofocus`). Traversal also
   never stops in a Transparent pod, a non-Current navigator page or an unselected `IndexedStack`
   child.
2. **Declined-key forwarding carries keys only, on request.** Key, IME and edit-command events
   stay focus-routed (`InputEvent::is_focus_routed`). A declined `Key` reaches a pod only when its
   owner asked for the focus session's declined keys (`EventCtx::forward_declined_keys_to`) or, for
   an Escape, when the pod is modal; IME and edit commands are never re-offered.
3. **The catalogs' own hosts are not on it by default.** All six `overlay::anchored`/`overlay::modal`
   hosts across `frust_shadcn`, `frust_material` and `frust_beui` place and paint their surfaces
   in-tree, except that `frust_beui`'s anchored host floats its content onto the portal when a
   caller opts in (`AnchoredOverlayView::floating`, which `select`/`multi_select`'s `.floating(true)`
   sets); `frust_shadcn::tooltip`/`hover_card`, `frust_beui::tooltip`, and
   `frust_material::tooltip`/`rich_tooltip` are the catalogs' only components riding the portal
   unconditionally. A floated beUI panel pays named costs: no row hover highlight inside it; while it
   is open, main-tree shortcuts are masked and Tab only closes the panel (its consuming outside-tap
   registration scopes keys to it); and the floated panel's accessibility nodes are published
   through the slot's `semantics`, at the painted rect, while shown (item 4).
4. **A pod is published only by an owner that asks.** It is not reached by
   `Widget::visit_children` unless its owner chooses to visit it, so `RenderRoot::inspect` — the
   devtools widget tree — sees the owner and not the floated surface. The root walks no pod for
   semantics: an owner that calls `OverlaySlot::semantics` from its `Widget::semantics` (every
   `overlay_portal` does) publishes the pod's nodes at the painted rect, only while the slot is
   shown, and a hand-written owner that does not call it publishes nothing for its pod. A show,
   hide or move reaches the tree one frame later. The catalogs' tooltip, rich tooltip and hover
   card owners and the beUI floating host all call it.
5. **Every overlay pointer event walks the whole tree.** A hit on a registered rect dispatches
   `InputEvent::Overlay` as a broadcast, and a broadcast is forwarded to every child
   unconditionally — no hit test, no capture fast path, no focus gate — so one press inside a
   floated surface costs a full tree walk. The key side shares the cost: every declined-key offer
   and every `InputEvent::Shortcut` candidate is a broadcast pass of its own.
6. **An owner torn down by a structural rebuild cannot animate out.** The registry is per paint
   pass, so a surface lives exactly as long as its owner keeps registering it, and an exit ramp is
   "keep registering while it runs" — which an owner the rebuild has unmounted cannot do. This is
   the portal-side statement of the same framework gap
   `shadcn-anchored-exit-needs-kept-mounted` records from the catalog side.

Three smaller consequences of the same per-pass registry and the page-reach gate: **no nesting**
(a registration made from inside a floated pod's own paint is dropped, so a menu opening a submenu
registers both surfaces from the one owner, and a nested tooltip or hover card is also
absent from the accessibility tree); **no hover inside a pod** (the root marks a hover
pass on a hit-tested event only, and an overlay event is a broadcast); and **a float is hidden
only by a route pushed above its own page chain** — a float whose owner is not under the navigator
that pushed the modal (a sibling navigator) is not hidden, and stays painted and tappable
(`a_float_beside_the_navigator_that_pushed_stays_known_limit`).

Consequences for the published nodes: a shown float's pod, Transparent ones included, is sent a
plain routed accessibility action, so a widget in it that answers the action is activated without
a tap; Focus is never routed, and a Transparent float's node gets no synthesized tap. A float's
content with no handler for a routed action (beUI select, tooltip and popover, shadcn tooltip and
hover card) is activated only by the synthesized tap, and a Transparent one by nothing. The
baseline `Button`, `checkbox`, `radio`, `icon_button`, a `rich_text` link and a `drag_target` that
accepts a click-drop answer an accessibility Click aimed at their own node themselves, so a float
over them cannot take the activation; a covered widget that does not answer a routed Click
(`draggable`, catalog widgets that advertise Click from their own nodes) has the
synthesized tap at its centre taken by the float. An in-tree control that comes later in the tree
than the float's owner stays in the accessibility tree under a non-modal float. Observed at a point both cover: macOS
(system hit test and VoiceOver) and Android (TalkBack, by an injected hover) report the covered
in-tree control and iOS (VoiceOver touch exploration) reports the float's control; in gaps of the
float that the control's frame covers, every platform reports the in-tree control.

**Applies to**: every caller of `frust::overlay_portal` or `frust::authoring::OverlaySlot` — today
the baseline `TextInput`'s selection toolbar, the `frust_widgets::drag::draggable()` ghost,
`frust_shadcn::tooltip`/`hover_card`,
`frust_beui::tooltip`, and `frust_material::tooltip`/`rich_tooltip`. Item (3) applies to the three
catalogs' own hosts, which is where most floated surfaces still live.

**Why accepted**: each is a seam the first callers do not need, and each is cheaper to add once a
second caller states its shape than to guess at now. (3) in particular is migration work with no
behaviour riding on it — the catalog hosts work, and moving them is a port rather than a fix.
(5) is a real cost rather than a correctness gap: the walk happens per overlay pointer event, not
per frame, and the broadcast is the only route that reaches an owner without knowing where it sits.

**Evidence**: `crates/frust-core/src/overlay.rs`'s "Not in v1" section (focus trap, inspection,
nesting), its declined-key paragraph and its per-pass registry contract;
`crates/frust-core/src/app/session.rs`'s `trap_modal_focus` (the structural release a return later undoes);
`crates/frust-core/src/app/dispatch.rs`'s `dispatch_declined_key` and `focus_stops`; `crates/frust-widgets/src/overlay.rs`'s
own "Not in v1" section (semantics, hover, IME); `crates/frust-core/src/event/input.rs`'s
`InputEvent::Overlay` routing contract (the broadcast); `plugins/shadcn/src/components/tooltip.rs`,
`plugins/beui/src/components/tooltip.rs`, and `plugins/material/src/tooltip.rs` module docs (all
titled "Riding the framework portal") against the six unported
`plugins/{shadcn,material,beui}/src/overlay/{anchored,modal}.rs` hosts (beUI's `anchored.rs` module
docs: "Floating in the root overlay layer", "Accessibility of a floated panel", "What floating still
costs");
`plugins/material/src/tooltip.rs`'s `TooltipWidget`/`RichTooltipWidget` `semantics` methods and
their pre-port use of `crate::overlay::anchored` (for item (4)'s regression above).

**Trigger for removal**: per item — auto-focus for a modal pod, forwarding for IME and
edit commands, the catalog hosts
ported onto `OverlaySlot`, an overlay-aware semantics and inspection path, and a keyed dispatch
that reaches an owner without a full walk.

### `drag-ghost-pod-no-semantics` — a drag ghost publishes no accessibility node and is invisible to `inspect()`

**Observed**: `frust_widgets::drag::draggable()` floats its ghost through the overlay portal
(`OverlayAnchor::Window`, band `Tooltip`, input `Transparent`), which is v1's floated-pod scope
exactly: its owner does not call `OverlaySlot::semantics`, so the ghost
publishes nothing by choice, and it is not reached by
`RenderRoot::inspect()`/`WidgetTree::inspect()` unless its owner visits it (see
`overlay-portal-v1-scope`'s item 4 above). The drag's actual semantics live on the in-tree
`Draggable`/`DragTarget` nodes instead — a `Role::Button` source labelled `"Draggable"` idle,
`"Dragging"` while a pointer session is live and `"Drop"` while its own keyboard session is, a
`Role::Group` target labelled `"accepts drop"`/`"drop target"` — so an assistive-technology user
never reaches the ghost itself, only the source and target it moves between. The richer per-verb
surface those nodes would ideally advertise (`accesskit::Action::CustomAction` for
`lift`/`drop`/`cancel` individually) is not offered: neither node publishes a custom action, so
none reaches them as a routed `InputEvent::Semantics`.
Both nodes' `Click` are genuine drop verbs, not mere activations: the target's own primary `Up`
handler drops a live, accepting *keyboard* session (a pointer session's `Up` belongs to the
source that captured it and passes through every ancestor target untouched), and the source
answers a primary `Down` while it drags its own keyboard session exactly the way Enter/Space
would — drop onto whatever is hovered, cancel when nothing is — whether that `Down` is a real
press or the synthesized half of
`perform_accessibility_action`'s `Down`+`Up` pair; no synthetic-origin marker is needed for either
reading, since a real press on the lifted item is just as honest a "put it down". Idle, the same
`Click` reaches the source as a plain tap instead, same as any other control. The keyboard chord
(Enter/Space to lift and drop, the arrows to cycle, Escape to cancel) remains the primary
assistive-technology path through the whole walk; `Click` on the source now reuses its drop/cancel
half rather than only ever cancelling.

**Applies to**: every `frust_widgets::drag::draggable()`/`drag_target()` consumer, including
`reorderable_list()` (built on both) — every platform, since the gap is in the shared overlay and
accessibility-action seams, not a per-shell one.

**Why accepted**: the ghost is a visual affordance only; the session's real state already has an
accessible home on the source/target nodes, so publishing a second, floated accessibility node for
the ghost would be a duplicate read rather than new information. A richer custom-action set is a
change to the source and target widgets, which would publish the actions and answer them.

**Evidence**: `crates/frust-widgets/src/drag/draggable.rs`'s "Semantics" and "Ghost and source
feedback" module-doc sections; `crates/frust-widgets/src/drag/target.rs`'s "Click-to-drop and
semantics" section; `crates/frust-core/src/overlay.rs`'s per-pass registry contract (no semantics,
no `inspect()` visibility for any registered pod).

**Trigger for removal**: the source and target publish and answer custom `lift`/`drop`/`cancel`
actions.

### `drag-keyboard-cycle-visible-targets-only` — keyboard cycling only reaches a target visible in the latest paint pass

**Observed**: `DragCoordinator::move_to_next_target`/`move_to_previous_target` — the
`ArrowRight`/`ArrowDown`/`ArrowLeft`/`ArrowUp` half of `draggable()`'s keyboard chord — cycle
through the registry a `drag_target()` populates with its own bounds each paint, so a target a
`ListView`/`ScrollView` has scrolled out of view that frame is simply absent from the cycle; no
step scrolls an off-screen target into view to make it reachable. A keyboard user can therefore
move a lifted item only between whichever targets of a list taller than its viewport are
currently on screen.

**Applies to**: every `frust_widgets::drag::draggable()`/`drag_target()` consumer whose targets
sit inside a scrollable container taller than its viewport — `reorderable_list()` included.

**Why accepted**: resolving a keyboard-cycled hover is already gated on visibility to avoid
dropping onto a target whose bounds are stale or hidden; widening that to scroll a hidden target
into view is a separate, larger feature (an auto-scroll driven by the keyboard cycle rather than
the pointer).

**Evidence**: `crates/frust-widgets/src/drag/draggable.rs`'s "Lift, cycle, drop" module-doc
section; `crates/frust-widgets/src/drag/coordinator.rs`'s target registry, rebuilt from visible
bounds each paint.

**Trigger for removal**: a scroll-into-view hook on keyboard cycling, so a step that would land on
a registered-but-off-screen target scrolls it into view first.

### `file-drop-desktop-only` — mobile and web shells publish no OS file-drop signal, and an unregistered region never opens a session

**Observed**: `InputEvent::FileDrop` is published only by `frust-shell-desktop`, which maps
winit's `HoveredFile`/`DroppedFile`/`HoveredFileCancelled` window events onto it (see
SHELLS_ARCHITECTURE.md); Android, iOS and web surface no equivalent OS signal, so
`frust_widgets::drag::drag_target::<Vec<PathBuf>>` never engages on those hosts. On desktop, a file
drag hovering a window region with no `DragTargetWidget` anywhere in its hit-test path never opens
(or updates) an `ExternalFiles` session, since nothing calls `handle_file_drop` for it; a session
already open over one target keeps that target's last resolved hover while the drag crosses such a
region. The drag still always ends: a `Drop` or `Cancel` that reaches no target is followed by the
root's `FileDropPhase::Ended` broadcast, which ends the session (a `Drop` there cancels — nothing
accepts it), so in-app drags are never left blocked behind a finished OS drag. Every `Hover`, `Drop`
and `Cancel` is resolved at the shell's last in-window cursor position, never a position winit's
file events carry (they have none) — and on a platform that sends no `CursorMoved` during an OS drag
that is wherever the cursor was last seen in the window before the drag, not the point the files
were released over.

**Applies to**: every `frust_widgets::drag::drag_target()` typed over `Vec<PathBuf>`, on every
platform for the mobile/web gap, and on desktop for the unregistered-region gap.

**Why accepted**: mobile and web is a platform-signal gap, not a framework omission — neither OS
embedding surfaces a drag-and-drop event to this framework today. The unregistered-region gap is
the coordinator's own registry-not-hit-test design working as specified: resolution reads the
registry a target reports at paint, and a region with nothing registered has nothing to resolve
against.

**Evidence**: `crates/frust-core/src/event/input.rs`'s `FileDropEvent` "Source" and "Broadcast follow-up"
doc sections; `crates/frust-widgets/src/drag/target.rs`'s "OS file drops" module-doc section ("The
drag always ends", "Known limit"); `crates/frust-shell-desktop/src/app_handler.rs`'s
`FileDropAccumulator`, `FileHoverLatch` and the
`WindowEvent::HoveredFile`/`DroppedFile`/`HoveredFileCancelled` arms.

### `file-drop-overlay-surface-unreachable` — an OS file drop over a floated overlay surface never reaches a drop target hosted in it

**Observed**: an OS file drop whose pointer lands inside a floated overlay surface never reaches a
drop target hosted in that surface: file-drop events are routed by the main tree's hit test, not
through the overlay registry, so the surface's own targets see no `Hover`, `Drop` or `Cancel`.

**Applies to**: a `frust_widgets::drag::drag_target()` typed over `Vec<PathBuf>` and hosted inside
a floated overlay surface, on the desktop shells (the only shells that publish `FileDrop`).

**Why accepted**: a file drop is a hit-tested main-tree event by design, and no shipped floated
surface hosts a file-drop target: the portal's current callers float tooltips, a hover card, the
selection toolbar and a drag ghost.

**Evidence**: `crates/frust-core/src/app/dispatch.rs`'s file-drop handling and `route_overlay`
(which passes `FileDrop` straight through); `crates/frust-core/src/event/input.rs`'s `FileDropEvent`.

**Trigger for removal**: overlay-aware file-drop hit testing.

### `modal-escape-inconsistent-across-design-systems` — one Escape does not mean the same thing in every modal host

**Observed**: with a text field focused inside a modal, the first Escape behaves by design system.
`frust-beui`, `frust-shadcn` and `frust_material::dialog` close on the Escape that blurs the field
(beUI and shadcn offer `escape_leaves_field_first(true)` and the `on_dismiss_request` veto to hold
a draft; the Material dialog has neither). The Material sheet and the glyph sheets leave a focused
field first (an Escape that ends the field's session keeps the sheet up; one a Tab-focused control
declines while keeping the session dismisses it). The
Cupertino `alert_dialog` pops on any Escape before its content sees it.

**Applies to**: apps that mix design systems or switch between them and expect one Escape rule;
`frust_material::dialog`, `frust_material::sheet`, `frust_glyph::sheet`,
`frust_cupertino::alert_dialog`.

**Why accepted**: the veto and the opt-in were scoped to beUI and shadcn by the maintainer
(2026-10-26); the other catalogs keep their reference behaviour.

**Trigger for removal**: one Escape rule across the design systems.

**Evidence**: the Escape arms in `plugins/material/src/sheet.rs` and `plugins/glyph/src/sheet.rs`
(the `holds_live_focus()` guards); `plugins/cupertino/src/alert_dialog.rs:594-601`
(unconditional pop); `plugins/beui/src/overlay/modal.rs` and `plugins/shadcn/src/overlay/modal.rs`
module docs ("One Escape closes the modal", the veto and `escape_leaves_field_first`).

### `modal-dismiss-veto-scope` — what the dismiss veto and the focus return do not cover

**Observed**: `on_dismiss_request` on the `frust-beui` and `frust-shadcn` modal hosts, and the
default focus return, stop short in five places:

1. **Programmatic closes.** The veto does not hold a dialog open across `Router::go`, which
   leaves every page but the target, route-less overlays included, whatever the veto answers.
2. **Explicit closes.** shadcn's close X, handle and drag, and beUI's bottom-sheet drag, never ask
   the veto.
3. **The kept-Escape state.** When a veto answers `Keep` to an Escape that blurred a field, the
   modal stays open with no focus session: later Escapes do not reach the host until the user
   presses inside the panel, and keys can reach main-tree shortcuts meanwhile.
4. **Back is decided one frame later.** With a veto installed a back press is recorded at paint
   and decided on the next `Housekeeping` broadcast (`mark_pending_result_flush` plus a frame
   request); a host without a veto handles it at once.
5. **A widget focus scope reads "held inside" from the last paint.** A `PaintCtx::register_focus_scope`
   host reads it from its own focus path at its last registered paint, so a custom host that a
   control inside can close must register once more in the paint that closes it, or release focus
   itself, or the return can be lost. The beUI and shadcn hosts do. An Interactive
   `OverlayKeys::Modal` entry is not affected.

**Applies to**: `frust_beui::overlay::modal` and `frust_shadcn::overlay::modal` and the components
built on them; item 5 to any app widget that registers its own focus scope.

**Why accepted**: (1) a router-driven close is a navigation decision the host does not own; (2) an
explicit control is the user's own close; (3) and (4) follow from the framework routing keys by
focus session and from a back press arriving at paint, where no app state exists; (5) is the
price of reading focus from the paint pass rather than from a live event.

**Trigger for removal**: per item: a veto seam on `Router::go`; a host-owned Escape route that
survives a blur; a state-bearing back callback; a scope that reads focus at the close itself.

**Evidence**: `crates/frust-widgets/src/dismiss.rs` module doc (the veto contract);
`crates/frust-widgets/src/nav/router.rs` (`Router::go`); `plugins/{beui,shadcn}/src/overlay/modal.rs`
module docs (dismissal, focus return) and `escape_leaves_field_first`; `crates/frust-core/src/focus_scope.rs`
module doc and `PaintCtx::register_focus_scope` in `crates/frust-core/src/widget.rs`.

### `no-plugin-reachable-deferred-state-callback` — two plugin families report a non-event state change late or not at all

**Observed**: `frust::authoring` re-exports `mark_pending_result_flush`, so a plugin-tier widget can
raise the flag from paint and receive a `Housekeeping` broadcast carrying `&mut State` on the next
rebuild. Two plugin families built before that re-export do not use it. `frust-shadcn`'s hover
tooltip and hover card decide open and close in a widget-local, non-reactive `Rc<Cell<_>>` latch
driven from the paint clock, and their `on_open_change` is delivered on the first event pass after
the transition, so an app mirroring the state sees a hover open late (after the next input) rather
than when it shows. `frust-beui`'s `todo_list` and `agent_activity` flip their own open flag on the
automatic `collapseOnComplete` collapse, which happens on a rebuild, and report nothing through
`on_open_change`; a host that must know passes the flag itself (`TodoListView::open`/
`AgentActivityView::open`).

**Applies to**: `frust_shadcn::tooltip`/`hover_card` (`on_open_change` without a controlled
`open`), and `frust_beui::todo_list`/`agent_activity` (the automatic collapse).

**Why accepted**: each component's documented workaround (a controlled `open`, or a host-owned flag)
covers its callers; moving them onto the re-exported flush is follow-up work.

**Trigger for removal**: these components report the change through the pending-result flush.

**Evidence**: `crates/frust/src/lib.rs`'s `authoring` module (`mark_pending_result_flush`
re-export); `plugins/shadcn/src/components/tooltip.rs` module docs (`on_open_change` "best-effort
and one pass late"); `plugins/beui/src/agents/todo_list.rs` module docs ("The automatic collapse
reports nothing"); `plugins/beui/src/agents/agent_activity.rs` (`collapse_on_complete`).

### `glyph-docked-scrim-keeps-focus` — behind a docked panel's live scrim a focused control keeps its focus while its input is withheld

**Observed**: when a `glyph_docked` scrim rises (an `on_request_close` is set, explicit or the narrow fallback), a focus request cannot move focus off a content control that already holds it, so that control keeps its focus, and any soft keyboard it raised, while keys, text and edit commands are withheld from it. Typing does nothing until the scrim is gone, when input reaches it again.

**Applies to**: apps that open a docked panel with `on_request_close` over a focused text field.

**Workaround**: blur the field before opening the panel.

**Why accepted**: the framework's focus-host request yields to a session already inside the widget; withholding input is the safe half of that rule.

**Evidence**: (2026-12-09) `plugins/glyph/src/docked_panel.rs` module docs and `key_event`.

### `glyph-toast-twin-absorbed` — an id-less toast pushed in the update that removes an identical one is not shown separately

**Observed**: `toast_host_with` keys an entry without `.id(..)` by its text, so removing one entry and pushing its twin in one update reads as no change: the old toast keeps its card and timer, and the new one is never shown or reported on its own.

**Applies to**: apps replacing a toast with an equal one in a single update.

**Workaround**: give each repeatable toast an `.id(..)`.

**Why accepted**: equal toasts are otherwise indistinguishable to the host, and a text-keyed identity is what keeps a rebuild from restarting a timer.

**Evidence**: (2026-12-09) `plugins/glyph/src/toast.rs` module docs ("Typed host").

### `glyph-palette-no-highlight-announcement` — the Glyph command palette does not announce highlight moves to a screen reader

**Observed**: focus stays in the query field and the framework has no active-descendant facility, so moving the highlight with the arrow keys publishes a changed selected state on the rows but no announcement.

**Applies to**: screen-reader users of `command_palette`.

**Why accepted**: needs a framework seam that names a focused descendant for a field.

**Trigger for removal**: an active-descendant (or live-region) facility the palette can use.

**Evidence**: (2026-12-09) `plugins/glyph/src/command_palette.rs` module docs ("Semantics").

### `glyph-palette-opens-unfocused-until-pointer` — a Glyph command palette opened from code takes the keyboard only after an event reaches it

**Observed**: the palette claims focus for its field at its first event pass (a synthetic tap into the field), not when it appears, and it does not use the focus-on-appear seam the dialog and sheets use. Opened from a shortcut or while typing in another field, focus stays where it was until a pointer event reaches the palette.

**Applies to**: apps opening `show_command_palette` from a key shortcut.

**Workaround**: none in the palette; the other modal hosts take focus as they appear.

**Why accepted**: the palette predates that seam; moving it is follow-up work.

**Evidence**: (2026-12-09) `plugins/glyph/src/command_palette.rs` (`autofocused`, `autofocus_input`; no `AppearFocus`). Not run on a device.

### `glyph-menu-max-width-unreachable` — `max_width` on the Glyph menu cannot be set through `show_glyph_menu`

**Observed**: `GlyphMenuView::max_width` raises the 280 px panel cap, but `show_glyph_menu` builds the view from an entries closure and exposes no hook for it, so a menu shown that way keeps the default cap and long labels ellipsize.

**Applies to**: wide command menus shown with `show_glyph_menu`.

**Workaround**: push `glyph_menu(..).max_width(..)` as a page yourself.

**Why accepted**: the show helper's signature is the stable surface; an options argument is follow-up work.

**Evidence**: (2026-12-09) `plugins/glyph/src/menu.rs` (`show_glyph_menu`, `GlyphMenuView::max_width`).

### `glyph-tooltip-no-regrace` — Glyph tooltips have no re-open grace between targets, and Escape closes one only while a descendant has focus

**Observed**: moving the pointer from one tooltip target to the next waits the full hover delay again, and Escape reaches the tooltip wrapper only while a descendant holds focus, since key events are focus-routed.

**Applies to**: mouse and keyboard users of `tooltip` on desktop.

**Why accepted**: a grace period needs a crate-level last-closed timestamp, which is global state the workspace's thread-local budget forbids in this crate.

**Evidence**: (2026-12-09) `plugins/glyph/src/tooltip.rs` module docs ("Hover mechanics").
