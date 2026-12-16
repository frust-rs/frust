# Design-System Plugins: Overlay Hosts, Dismissal and Focus

The overlay seams of the Material, shadcn and beUI catalogs: anchored and modal hosts, exit
animation and focus.

Owning crates: `frust-material`, `frust-shadcn`, `frust-beui`, `frust-glyph`

Read when: changing an anchored or modal overlay host, a dismiss veto, exit staging or appear-focus
in a catalog.

## Design-System Plugins

- **`frust-shadcn` and `frust-material` each carry a cross-component `overlay` seam** — the only
  place either catalog reaches through a full-area top-layer widget, standing in for the DOM portal
  shadcn/ui relies on. `frust-material`'s is a sibling port of `frust-shadcn`'s (never depended on:
  the charter above forbids one design-system plugin depending on another); only the snap-point math
  is shared, through the framework `frust::motion::Detents`, each keeping its own hosts, ramps and
  dismiss staging. Both give an `anchored` host (trigger-relative placement in window space,
  light-dismiss, no scrim — popover and the menu/dropdown/select/combobox family) and a `modal` host
  (scrim + centered/edge-pinned panel — dialog, alert-dialog, sheet, side/drawer sheet, full-screen
  search, picker). Every other component paints inside its own box, except `frust-shadcn`'s
  `tooltip`/`hover_card` and `frust-material`'s `tooltip`/`rich_tooltip`, which register their panel
  with the **framework** overlay portal (`frust::authoring::OverlaySlot`), painted above the whole
  main tree and hit-tested ahead of it: a plain tooltip as `OverlayInput::Transparent`, so every
  press falls through, a hover card or rich tooltip as `Interactive`, so its content is pressable.
  The shadcn pair latch their open state in a widget and time their delays off the paint clock, a
  hover having no event to open on. The Material and shadcn modal hosts both sit on a
  `BackPolicy::DismissAnimated` + `PushOptions::dismiss_signal` tier, so an Android back press
  stages the *same* reverse-ramp exit every other dismiss gesture takes; on `frust-shadcn` that
  includes every `show_*` page (`show_dialog`, `show_sheet`, `show_drawer`, `show_alert_dialog`,
  `show_command_dialog`), and a non-dismissable host ignores the back press.

- **`frust-shadcn` and `frust-beui` modal hosts share one dismiss/focus state machine by design**
  (the Material host shares only the focus return). `ModalView::on_dismiss_request` is the veto
  (vocabulary in WIDGETS_ARCHITECTURE.md): asked for Escape, a backdrop press (shadcn: when
  `scrim_dismiss` is on) and Back, never for an explicit close (shadcn's close X, handle, drag;
  beUI's bottom-sheet drag). A back press arrives at paint, where no state exists, so with a veto it
  is recorded and decided on the next `Housekeeping` broadcast. `escape_leaves_field_first(true)`
  makes the Escape that blurs a focused field only blur it; while armed the host declares a Local
  Escape shortcut labelled "Close" (visible in shortcut hints) so the next Escape still reaches it.
  `return_focus` is on by default (command palette and command dialog included; `false` opts out):
  the host registers a focus-return scope each open paint through the closing one, and the invoker
  regains focus (and the soft keyboard on a phone).

- **Every catalog overlay host takes the focus session as it appears** (CORE's `AppearFocus`; host
  rule in [WIDGETS_CODE_STANDARDS.md](../WIDGETS_CODE_STANDARDS.md)), so Escape and the barrier work
  with no press first, while a field inside that autofocuses keeps the session. Modal hosts always
  do (the shadcn, beUI and Material `modal` hosts; Material sheet and FAB menu; Glyph dialog,
  sheets, menu and popover; Cupertino alert and action sheet; beUI bloom menu). An `anchored` host
  does per caller (`focus_on_appear`, default off): menus, selects and popovers opt in, the Material
  dropdown and beUI context menu take it in their panel, and a searchable dropdown, a combobox and
  every tooltip never do (a combobox or command search field takes typing after one press). A sheet
  dismisses on an Escape a Tab-focused control declines, not on one that only blurs a field. A bare
  Tab passes the three modal hosts' barrier only on a modal pushed as a page. Focus returns on close
  to the opener when it is a Tab stop (shadcn's `button`, `checkbox`, `switch`, `slider` and
  `radio_group`; beUI's in [beui.md](beui.md)), or else to the last stop that held focus before it,
  if any (`material-no-focus-traversal`, `beui-focus-and-keys` in
  [LIMITATIONS.md](../LIMITATIONS.md)).

- **Both plugins' overlay hosts animate their exit, not just their entrance.** Each `modal` host
  stages every dismiss (scrim tap, Escape, close button, drag, back) as a reverse ramp and fires the
  app's dismissal only once it settles. `frust-shadcn`'s drawer adds drag-to-close on all four
  pinned edges with a velocity-flick threshold and Base UI-style snap points.
  Each `anchored` host takes the same shape through a builder-level `.open(bool)`: an app wanting
  an exit ramp keeps the host mounted and toggles `open` rather than unmounting it, since the
  framework cannot keep a conditionally-mounted view alive past the rebuild that drops it (the
  *kept-mounted pattern*, in each plugin's `overlay/anchored.rs`; see
  `shadcn-anchored-exit-needs-kept-mounted` in [LIMITATIONS.md](../LIMITATIONS.md)).

- **Every staged-exit host removes its own page by token.** The Glyph sheet, side sheet, dialog and
  popover and the shadcn, Material and beUI modal hosts mark their page with a `PageToken` at push
  and remove it with `NavigatorController::pop_page` when the exit settles, never a bare `pop()`, so
  a page pushed above an exiting overlay stays and the overlay's page leaves from under it. A
  programmatic close or dismiss (a Glyph sheet handle's `close`, say) requests a repaint itself,
  since the exit only advances while painted. An exiting Glyph overlay stays modal but routes no
  input to its content. `show_glyph_dialog` removes the dialog's page itself and then runs a
  caller's `on_close`, which therefore must not pop. **Known behaviour:** an opaque page pushed
  during an exit hides the overlay, whose exit only advances while it is painted, so its page is
  removed once that page leaves.

- **Glyph side sheet side and drag.** `GlyphSideSheetView::side(GlyphSheetSide)` pins the panel to
  the trailing edge (default) or the leading edge, which makes it a drawer. `drag_to_close` lets a
  horizontal drag on the panel toward its edge close it: off by default for a trailing sheet, on
  for a leading one unless set, and off whatever it says under `dismissable(false)`. A claimed drag
  owns only the pointer stream; a key, Escape or a scroll mid-drag takes the sheet's normal route.
  `max_width` replaces the 284 px cap (the panel still takes at most 83% of the width).

- **The Glyph docked panel (`glyph_docked`) is non-modal and part of the layout.** It shares a row
  with its content: in `Push` mode the content narrows, in `Overlay` mode the panel lies over the
  content's edge. A Push row too narrow to leave `min_content_width` beside the panel falls back to
  Overlay, so it stays usable on a phone. Both children stay mounted open or closed, and a closed
  panel takes no input and leaves focus traversal and semantics. Its scrim (explicit, or the
  narrow fallback's) is a barrier only when `on_request_close` is set: then a scrim tap and Escape
  call it and the content gets no pointer or focus-routed input, even a control that still holds
  focus (see `glyph-docked-scrim-keeps-focus` in [LIMITATIONS.md](../LIMITATIONS.md)). Without
  `on_request_close` there is no scrim, the content stays interactive and Escape does nothing.
  `progress(Option<f64>)` makes the extent controlled: `Some(p)` lays the panel at
  `p * min(width, row width)` with no animation, clamped to `0..=1` (a non-finite value counts as
  `None`), and the scrim alpha, its barrier and the Push narrowing follow `p`; `open` is ignored
  for the extent. While it is `Some`, a scrim tap and Escape do not call `on_request_close`, since
  the gesture owns open and close. Clearing it to `None` animates from the extent last shown to the
  `open` target, with no jump. Wire it to `frust_widgets::edge_pan(..).enabled(!open)`, so the
  detector does not arm while the panel is open: an edge pan opens the panel and its progress
  starts near 0, so driving an open panel from it would snap it almost shut. As a safeguard,
  `on_update` sets the app's progress to
  `Some(update.progress)` only when `open` is `false`; `on_end` sets `open` from
  `end.progress >= 0.5` or the release velocity (the app's threshold) and clears the progress,
  `on_cancel` clears it. The settle spring starts at rest from the extent the finger left.
  `glyph_side_sheet` has no progress input: the finger-following leading drawer is `glyph_docked`
  in `Overlay` mode.

- **The Glyph popover (`glyph_popover`, `show_glyph_popover`)** is a free-content anchored panel,
  the generic sibling of the menu, pushed as a transparent navigator page with no scrim.
  *Anchor:* a `kurbo::Rect` in window coordinates that the app captures itself (a widget's painted
  bounds, or a small rect around a pointer); a zero-size rect places against a point. *Placement:*
  through `frust::authoring::place_with_side`, which also reports the side a flip landed on:
  `side` (default bottom), `align` (default start) and `offset` (8 px) with the collision flip and
  the clamp both on inside an 8 px window margin; the panel is at most `max_width` (320 px) wide.
  *No scrolling:* content taller than the window is clipped at the panel, so long content takes
  the app's own scroller. *Dismissal:* Escape, a press and release outside, a back press and the
  handle's `close` all stage the same exit and call `on_close` once; `dismissable(false)` disables
  the three user gestures (a back press is ignored) but not the handle. A press that starts inside
  never dismisses. It takes the focus session as it appears and returns focus on close. *Close
  during enter:* the exit ramps down from the enter progress reached, never from full size, and a
  close before the first frame paints removes the popover with no animation, still calling
  `on_close` once. The Glyph menu and dialog follow the same rule.

- **Glyph menu title row.** `menu_header(title)` (`MenuEntry::Header`) is a non-interactive
  caption row: no hover or pressed state, a press does nothing and the menu stays open. It holds
  its own index in the entries list, so the indices `on_dismiss` and `show_glyph_menu` report count
  headers and separators.

- **Glyph command palette keys.** `on_key` runs ahead of everything, Escape included: `Handled`
  consumes the key, anything else lets the palette act, and it is skipped during a live IME
  preedit. With two or more groups (leading ungrouped rows count as one) the hook also sees Tab
  and Shift+Tab first, and the palette then consumes them to jump to the first enabled row of the
  next or previous group, wrapping; with fewer than two groups Tab is left to focus traversal.
  `on_select_with` replaces `on_select`, which is then never called, and reports the held
  `Modifiers`; Enter activates the highlighted row under any modifier combination. The field's
  own hook handles the navigation keys: unmodified ArrowUp and ArrowDown move the highlight
  across enabled rows, wrapping; Home and End and PageUp and PageDown move it too and scroll it
  into view. The panel is at most 72% of the available height by default
  (`DEFAULT_MAX_HEIGHT_FRACTION`; `max_height` replaces it); rows past that scroll.

- **Glyph tooltip hover.** Besides the long press, a mouse or trackpad pointer resting on the
  target opens the bubble after 600 ms (`HOVER_DELAY`; `hover_delay` changes it). `.hover(false)`
  turns it off. A touch never arms it. The bubble closes when the pointer leaves, on any press, on
  a scroll and on Escape.

- **Glyph secondary taps on `tab_chips` and `glyph_list_row`.** Only the `Up` of the same press
  fires `on_secondary_tap`: a newer pointer `Down` anywhere cancels a held secondary press. A
  secondary click chorded during a held primary press cancels that press and fires nothing. A
  slot child (a row's trailing or leading view, a chip's pod) that handles the press suppresses
  the callback. It receives `SecondaryTapDetails`, whose `local_position` is in the widget's own
  coordinates (the strip or the row), not window space.

- **Glyph toasts differ in input model.** The string host is event-transparent: every pointer event
  passes through. The typed host (`toast_host_with`) takes input only inside its cards: action
  and close buttons press, hover, take Tab focus and answer Enter and Space, and Escape inside a
  dismissible card dismisses it; the rest of the host stays transparent. A timed hold pauses while
  its card is hovered or focused. A sticky toast (no duration) stays until the app removes the
  entry or the user dismisses it, and requests no frames at rest. Each entry reports one
  `ToastDismiss` through its `on_dismiss`, and the app removes it then.
