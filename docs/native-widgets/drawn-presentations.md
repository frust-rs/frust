# Drawn Alerts and Sheets

The alert and plain sheet Frust draws where the platform arm has no native one: where they apply,
how they behave and what they leave out.

Owning crates: `plugins/native-widgets` (`present/drawn.rs`, `present/view_sheet.rs`)

Read when: changing the drawn alert or sheet, or relying on `show_native_alert` or
`show_native_sheet` on macOS, Linux, Windows or web.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `present/drawn.rs` | The drawn alert and plain-sheet arms (`Host`, `SheetArm`), behind `frust-api`: one process-wide slot for the pending sheet and alert, and the dialog widgets `native_sheet_host` mounts. Its module doc states the contract |

## Where It Applies

| Request | Linux, Windows, web | macOS | Android, iOS/iPadOS |
|---------|---------------------|-------|---------------------|
| `show_native_alert` | drawn | native `NSAlert` | native |
| `show_native_sheet` | drawn | drawn | native |
| `show_native_sheet_view` | `Unsupported` | `Unsupported` | native sheet, Frust body |

Toasts are not drawn: see [presentations.md](presentations.md).

A drawn dialog needs two things:

- the plugin's `frust-api` feature (on by default);
- a `native_sheet_host(child)` placed in the app, once, above its navigator.

Without either, the call resolves `PresentError::Unsupported` and logs a warning, once per kind per
process. With no host placed, the warning names the host.

Drawing is on by default. `native_sheet_host(child).drawn_presentations(false)` turns it off: the
alert and the plain sheet then resolve `Unsupported` and warn the same way. A changed value applies
to the next request; a dialog already up stays. View sheets are unaffected, and on Android and iOS
the setting does nothing.

The dialogs are drawn with Frust widgets from the app's theme (the neutral theme when there is
none). They are not an imitation of a platform alert or sheet. The outcome types, `InvalidSpec`,
`Busy`, the `_into` forms and `dismiss` are those of the native arms.

## Data Flow

A request goes into one process-wide slot and writes a signal the placed host's rebuild reads, which
wakes the frame loop. The host mounts each dialog in a pod of its own and registers it from its
paint as a modal overlay entry, above the app's child. So Tab stays on the dialog's controls, the
page's shortcuts are masked, a declined Escape comes to the dialog, and focus returns to its
previous holder when it closes. A press held on the page is cancelled as a dialog opens, and the
accessibility tree holds the topmost dialog alone.

The entry covers the window from its first paint, so no press, move or scroll anywhere in the window
reaches the page, including outside the host's own bounds. A tap on a surface another widget floated
above the dialog stays that widget's and does not answer the dialog. A dialog that follows another,
also in the same turn, takes over its entry, so focus returns to where it was before the first.

## The Drawn Alert

A centred panel over a scrim, at most 400 logical pixels wide: title and message (which scroll
together when long) and the actions, in a trailing row or stacked at full width when a row does not
hold them.

- **Escape and a press on the barrier** resolve the `Cancel`-role action's id, as the macOS arm's
  Escape does, and do nothing without one.
- **Enter and Space** activate the focused button. Enter also takes the first `Default`-role action
  while no button is focused, on the key's release. A held or repeated Enter takes nothing.
- **Initial focus** is the first `Default`-role action, else the `Cancel`-role one, else the first
  that is not `Destructive`, else the first.
- **No effect:** `AlertStyle::ActionSheet` (the same centred dialog is drawn), `anchor` and
  `cancelable`.
- **Endings:** `dismiss` resolves `Dismissed`. The host leaving the tree resolves `HostLost`; with a
  drawn sheet under the alert, the sheet ends first and the alert resolves `Cancelled`.
- **Dropping the `Presentation`** leaves the alert up, as on the native arms, until the user answers
  it (the outcome is discarded). A later alert or sheet request takes it down, and it goes when the
  sheet under it ends.

## The Drawn Plain Sheet

A panel on the bottom edge of the window (above the keyboard's inset) over a scrim: full width up
to 640 logical pixels and centred beyond it, as tall as its content up to 85 percent of the
window's height, then scrolling. It holds the title, the message, the image (scaled down to fit when
wider than the panel, and omitted with a warning if it does not decode) and one button per action
row.

- **Rows:** a row `SheetSpec::on_row_tap` names runs its listener and the sheet stays. Any other
  row resolves `Action(id)`.
- **Escape and a press on the barrier** resolve `Dismissed(User)` when `dismissible`, and do
  nothing otherwise. `SheetHandle::dismiss` resolves `Dismissed(Programmatic)`, and the host
  leaving the tree `HostLost`.
- **Dropping the `Presentation`** frees the sheet slot; the sheet stays up until the user closes it
  or a later sheet replaces it, as on the native arms. The exception is a sheet nothing could then
  close (not dismissible, and no row that resolves it), which is removed.
- **Accessibility:** a dismissible sheet with no rows offers a "Dismiss" custom action.
- **Focus** starts on a row by the alert's rule, among the rows that resolve the sheet; with none,
  on the first event row that is not `Destructive` (else the first); with no rows, on the panel.
  Enter and Space take the focused button only.
- **Honoured `SheetSpec` fields:** the content, `dismissible`, `on_row_tap`, `corner_radius` (the
  top corners) and `background`.
- **No effect:** `detents`, `selected`, `grabber`, `scrolling_expands`, `largest_undimmed`, `tint`,
  `dark` and `on_detent` (never called). `SheetHandle::select_detent` does nothing and logs once.
- **An alert over it** is drawn above it, and the sheet is inert until the alert resolves. A sheet
  that ends under its alert cancels the alert first, on macOS too, where the alert is the native
  `NSAlert`.

## Limits

- A sheet whose body is a Frust view is not drawn: it resolves `Unsupported`, and one requested
  while a drawn sheet is pending gets `Busy`.
- On macOS the drawn sheet appears under any native control on screen, because native controls are
  drawn above Frust content in the default composition mode
  ([`native-controls-frust-modal-under-native-views`](../limitations/native-widgets-controls.md)).
- Tab does not scroll an off-screen button into view, and no drag swipes the sheet away.
- A drawn dialog shows only where the host is painted. A `native_sheet_host` placed inside a floated
  overlay cannot show one: it stays pending and invisible.
- A key held since before a dialog that opens on its own can, in one narrow timing (nothing focused,
  exactly one repeat, then release), still answer the default action.
- The page's last cursor shape can stay while a dialog is up.
- Dialog buttons have no hover styling.
- A press already held on a widget outside the host when the dialog opens is not cancelled.
- On web no accessibility tree is published, so a screen reader cannot see the dialog. Nobody has
  used a screen reader on the drawn dialogs on any platform.

## Checks

Host tests, plus a dark-theme run of the plain sheet in a macOS window. Nothing was run on Linux,
Windows or in a browser; the ticked and unticked items are in
[manual-tests-desktop.md](../shells/manual-tests-desktop.md).
