# Design-System Plugins: Overlay Hosts, Dismissal and Focus

The overlay seams of the Material, shadcn and beUI catalogs: anchored and modal hosts, exit
animation and focus.

Owning crates: `frust-material`, `frust-shadcn`, `frust-beui`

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
  do (the shadcn, beUI and Material `modal` hosts; Material sheet and FAB menu; Glyph dialog, sheets
  and menu; Cupertino alert and action sheet; beUI bloom menu). An `anchored` host does per caller
  (`focus_on_appear`, default off): menus, selects and popovers opt in, the Material dropdown and
  beUI context menu take it in their panel, and a searchable dropdown, a combobox and every tooltip
  never do (a combobox or command search field takes typing after one press). A sheet dismisses on
  an Escape a Tab-focused control declines, not on one that only blurs a field. A bare Tab passes
  the three modal hosts' barrier only on a modal pushed as a page. Focus returns on close only to an
  opener that is a Tab stop (`material-no-focus-traversal`, `beui-focus-and-keys` in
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

- **Every staged-exit host removes its own page by token.** The Glyph sheet, side sheet and dialog
  and the shadcn, Material and beUI modal hosts mark their page with a `PageToken` at push and
  remove it with `NavigatorController::pop_page` when the exit settles, never a bare `pop()`, so a
  page pushed above an exiting overlay stays and the overlay's page leaves from under it. A
  programmatic close or dismiss (a Glyph sheet handle's `close`, say) requests a repaint itself,
  since the exit only advances while painted. An exiting Glyph overlay stays modal but routes no
  input to its content. `show_glyph_dialog` removes the dialog's page itself and then runs a
  caller's `on_close`, which therefore must not pop. **Known behaviour:** an opaque page pushed
  during an exit hides the overlay, whose exit only advances while it is painted, so its page is
  removed once that page leaves.
