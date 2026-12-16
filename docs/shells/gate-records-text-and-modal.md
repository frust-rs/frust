# Gate Records: Text Field Focus and Modal Dismiss

Dated results for the text-field focus, composition and long-press drag gate and the desktop modal
dismiss and focus-return gate.

Owning crates: `frust-shell-android`, `frust-shell-ios`, `frust-shell-macos`, `frust-shell-windows`

Read when: judging what the Forms page or the beUI and shadcn modal gates have already shown, or
recording a new run.

## Text field focus, composition and long-press drag manual test (Android + iOS + macOS)

Run 2026-11-19/20 on `examples/playground`'s Forms page (steps in its README) built from
`02cbcd005`: Android on a Pixel 5 (Android 14), `adb`-driven; iOS on an iPhone 13 mini (iOS 27.2,
Xcode 27.0), XCUITest-driven, Gboard and the Apple Japanese keyboard; macOS 27.0.1 in a desktop
window, synthetic mouse and keys. Results read from the page's status block, dumps and screenshots.

| Step | Result |
|---|---|
| 1 Autofocus | Android PASS; iOS PASS; macOS PASS: one tap focuses the field, the phone keyboard is up at once |
| 2 Programmatic focus | Android PASS; iOS PASS; macOS PASS: Focus field expands the collapsed bar and focuses it (an open, unfocused bar cannot exist: blur collapses it) |
| 3 Keep focus | Android PASS; iOS PASS; macOS PASS: X empties the field, focus, caret and keyboard stay; the status block's last change keeps the cleared text |
| 4 Focus callback | Android PASS; iOS PASS; macOS PASS: a tap outside collapses the bar, focused: no |
| 5 Composition | Android PASS (Gboard Japanese, `adb` key events and taps on its action key): preedit reads composing yes, Enter or the action key commits with no submit, the next one submits once. iOS PASS, re-run 2026-11-22 at `7d24e7a50` (same iPhone; Apple English, Gboard English and Apple Japanese Romaji keyboards, keys tapped): Done after `ab` submits once with no line break and the field stays focused; `nihon` reads composing yes, the confirm key commits with no submit and the next Return submits once; Return in field A counts one press with no line break; Return in the i18n page's multi-line input starts a new line. NOT RUN with a hardware keyboard. The 2026-11-19/20 run failed here: Return put a line break into the single-line field and nothing was submitted. Neither phone draws an underline under the preedit. macOS NOT RUN: no Japanese input source on the Mac |
| 6 Single-line overflow | Android PASS; iOS PASS; macOS PASS: the long text is clipped and scrolled to the caret, nothing draws over the X, a tap or click puts the caret at that character boundary. The long placeholder is never on screen: a placeholder draws only while empty and unfocused, and the bar is open only while focused. macOS: the first keystroke scrolled the page about 230 pt to the field although it was in view |
| 7 Long-press drag | Android PASS; iOS PASS; macOS PASS: a quick drag scrolls the grid and selects nothing; press, hold, drag across and down extends the selection without scrolling the grid; release keeps it; a new press starts fresh. Android: the status line wrapped mid-drag and moved the grid a few points. macOS: a quick drag also moved the page about 17 pt |
| 8 Photo size | Android and iOS: the Picker line shows the copied file's size on both (2,872,807 and 8,452,291 bytes). NOT RUN for the library asset's size (expected on Android, none on iOS): no playground page shows it |
| 9 iPhone console | iOS PASS: `frust run -d <iPhone>` printed the app's log lines while it ran |
| 10 Apple compile checks | PASS: `cargo clippy -p <pkg> --target aarch64-apple-ios-sim -- -D warnings` for frust-core, frust-widgets, frust-ui and frust-photo-library, and `cargo check -p <pkg> --target aarch64-apple-ios` for frust-beui, frust-shadcn and frust-material all exit 0 (Cargo prints unused-dependency warnings only) |
| 11 Android accessibility | Pixel 5, Android 14, playground A11y page, TalkBack touched by hand. Before: `uiautomator` shows each label in `content-desc` and each value in `text` (button "All, 8" / "Selected", role-less "Volume" / "40 percent"), and TalkBack drops the value: "Filters, Button. Double tap to activate", "All 8, button. Double tap to activate", "Volume". Fixed by the vendored delegate moving a non-editable node's value into its state description (API 30+). After: "80% battery", "filters, button. double tap to activate", "Selected, All, 8, double tap to activate", "40%, Volume"; the value now comes first, "button" was not heard on the "All, 8" node and the merged cell's hint was not heard |

## Modal dismiss and focus return manual test (desktop)

**Windows: run 2026-11-15** on Windows 11 Pro 10.0.26200 at `0e5013f6`, input scripted, read from
screenshots. **macOS: run 2026-11-15** on macOS 27.0.1 at `bf47e993`, same method plus VoiceOver
read from its caption panel; `cargo clippy -p frust-shell-ios --target
aarch64-apple-ios-sim --all-targets --locked -- -D warnings` and `cargo check -p frust-beui -p
frust-shadcn --target aarch64-apple-ios` pass. **Linux: not run** (no desktop session on the Linux
host). **Phones: not run**: neither demo has an Android or iOS host, so the Back cause, the shadcn
back press playing the exit ramp and the soft keyboard on focus return wait for a demo that runs on
phones.

- **shadcn, Windows: steps pass.** Veto keeps the dialog on Escape and on the backdrop; an empty
  draft closes it and focus returns to "Open dialog", with the ring after a keyboard open and
  without it after a pointer open (Enter re-opens the dialog); step 5 and step 6 behave as written.
  Step 2: Ctrl+B toggles the sidebar behind the kept dialog. A dialog opened from the keyboard has
  no focus inside until Tab. The section itself does not refresh: its switches, readout and Composer
  text never update on screen, so the cause and decision could not be read.
- **beUI, Windows: veto and opt-in pass, focus return fails.** Escape and the backdrop are kept
  (readout "Escape, kept"), an empty draft or a veto-off backdrop press closes ("Escape, dismissed",
  "Backdrop, dismissed"), step 5 passes, and the close X closes without asking the veto. Step 2: Tab
  moves focus to the Composer behind the kept dialog. After a dialog opened by pressing the beUI
  button, nothing holds focus on close, with step 6's toggle on or off: the button takes focus on
  press but is not a traversal stop, so no return target is recorded. Tab does not reach the button,
  so the keyboard open in the demo's caption cannot be done.
- **shadcn, macOS: steps pass, VoiceOver hears no focus.** The six steps behave as on Windows (Cmd+B
  toggles the sidebar behind the kept dialog; after a kept backdrop press Tab leaves the dialog with
  no ring to be seen; the section refreshes only when the page is revisited). With VoiceOver on
  nothing is announced as focused: not the Composer, not "Open dialog" reached with Tab, not the
  focus returned on close; no node reports `AXFocused` and the VoiceOver cursor stays put. Closing
  with VO-Space on Discard does return focus to "Open dialog" (ring; Return re-opens). On the
  Controls page Tab from an unfocused page reaches no checkbox, radio or slider; a clicked checkbox
  takes the ring and Space, and Tab does not move on from it.
- **beUI, macOS: veto and opt-in pass, focus return fails**, as on Windows: the readout shows
  "Escape, kept", "Backdrop, kept", "Escape, dismissed" and "Backdrop, dismissed", step 5 passes,
  and nothing holds focus after any close. After a kept Escape a backdrop press is kept without
  changing the readout. Tab reaches only text fields, so neither "Open dialog" nor the Controls
  page's checkbox, radio and slider take keyboard focus. VoiceOver announces a clicked text field
  ("hi, edit text") but not one reached with Tab. VO-Space opens the dialog and closes it from
  Discard; focus then returns nowhere and the VoiceOver cursor is left on the closed button's empty
  rectangle. Each focused field scrolls the page about 66 px, so the page does scroll here.
- **beUI, macOS re-walk after the fix: focus return passes.** The beUI button is no traversal stop,
  so focus returns to the last stop that held it, the Composer: after Discard, and after Escape
  following a click inside the panel, a typed letter lands in the Composer, reached by pointer or by
  Tab; with step 6's toggle off nothing holds focus. Windows was not re-walked.
- **2026-12-16 note:** when these runs were made the beUI `button`, `checkbox`, `radio`, `switch`,
  `range_slider`, `select` trigger and `tabs`, and the shadcn `checkbox`, `switch`, `slider` and
  `radio_group`, were not Tab stops. They are now, so the Tab, focus-return and VoiceOver results
  above for those controls do not describe the current build. A new walk is owed; none has run.

## Keyboard type and field alignment manual test (Android + iOS)

Run 2026-12-01 on `examples/playground`'s Forms page, Numeric entry fields N1 to N8 (README steps;
procedure: [manual-tests-clipboard-keyboard.md](manual-tests-clipboard-keyboard.md)).

- **Android: PASS.** Pixel 4a, Android 16, AOSP LatinIME (the test phones have no Gboard), debug
  builds of `9d10a9a4b` and `5587960d4`, scripted over `adb`. Input types: A `0x1`, C `0x80081`,
  N1 `0x2002`, N2 `0x3002`, N3 `0x2`, N4 `0x3`, N5 `0x21`, N6 `0x11`, N7 `0x12`. Typing, the action
  key, swapping keypads between fields, the type-switching N8 (focus and text kept), secure entry
  (bullets, no plaintext in the tree), Back, and end and centre alignment with overflow scrolling
  all behave. The first walk lost 3 to 7 of 30 number-pad digits: this keyboard sends them as key
  events and the commit raced a reseed of the connection's mirror. After the fix four runs of 30
  kept 30, and 30 injected key events were not doubled. LatinIME shows one number pad for N1 to N3.
  NOT RUN: Gboard, a composing-script keyboard, the web leg. Seen and filed: no underline is drawn
  under a composing word.
- **iPhone: OWED.** Only the Xcode device-target build ran (2026-12-01); the UIKeyboardType
  mapping, the responder cycle and the Done bar have not been walked on a phone.

## Idle soft keyboard manual test (Android)

Run 2026-12-03 on `examples/playground`, debug build of `70c20e32f`, scripted over `adb`, AOSP
LatinIME; keyboard state read from `dumpsys input_method` (`mInputShown`) 3 to 5 s after each step,
text and focus from screenshots. Baseline is the build installed before (it predates the fix).

- **Pixel 4a, Android 16: PASS.** Baseline: keyboard shown at cold launch (twice) and on return from
  Home, no field focused. With the fix: 1 cold launch, twice: hidden. 2 Home, relaunch: hidden.
  3 Forms page, tap Field A: shown, `abc` typed with `input text` lands in the field. 4 tap outside:
  hidden. 5 Home, relaunch: hidden. 6 force-stop, launch: hidden. 7 focus A (shown), Back (hidden,
  the field keeps its focus border), tap A: shown. 8 A focused and keyboard up, Home, relaunch:
  shown (accepted). 9 nothing focused, key `A`: the Keys page shows nothing (it reads keyboard
  edits only; its zone, once tapped, raises the keyboard and reads `a`); on the Shortcuts page a
  bare `I` counts 1 and the keyboard stays hidden. 10 NOT RUN: the playground has no read-only text
  field. Also run: the Shortcuts key probe (focusable, not editable) focused: hidden, reads `a`;
  Home, relaunch: hidden.
- **OnePlus 9, Android 15: PASS.** Baseline: shown at cold launch (twice) and on return from Home.
  With the fix: 1 hidden, twice. 2 hidden. 3 shown, `abc` lands in Field A. 4 hidden. 5 hidden.
  6 hidden. 7 shown, Back hidden with the focus border kept, tap shown. 8 shown (accepted). 9 the
  Keys page shows nothing and its tapped zone reads `a`; Shortcuts counts a bare `I`, keyboard
  hidden. 10 NOT RUN, same reason. Key probe leg: hidden, reads `a`; Home, relaunch: hidden.

NOT RUN on either phone: Gboard or another keyboard, a hardware keyboard, TalkBack, a second
window or split screen, a release build.
