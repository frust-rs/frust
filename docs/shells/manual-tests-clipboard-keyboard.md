# Clipboard and Hardware Keyboard Manual Tests

The per-platform legs for the two mobile clipboard routes and the Android and iOS hardware-keyboard
path.

Owning crates: `frust-shell-android`, `frust-shell-ios`, `frust-shell-common`

Read when: changing a clipboard route, the selection-toolbar policy, `hardware_key` routing or an
offer stage.

## Clipboard manual test (Android + iOS)

A device gate for the two mobile clipboard routes, against an installed app (`frust run -d
<device>`) with a `TextInput` on screen. **Not run yet on either platform** — no clipboard behaviour
has been observed on a physical Android device or on an iPhone, so nothing below is known to pass;
record the outcome here once a run happens.

The two platforms are gated separately because they take opposite selection-toolbar policies: the
Android shell leaves the framework's own toolbar in place and drains the tree's clipboard slots
itself, while the iOS shell declares the native policy and presents UIKit's own edit menu at the
anchor the focused field publishes (a paste is exempt from the iOS 14+ banner and the iOS 16+
permission alert only while it is system-initiated).

- **Android — one toolbar, not two:** long-press a word; the framework's toolbar appears over the
  selection and no second, native `ActionMode` bar competes with it or steals the gesture.
- **Android — round trip:** Copy from that bar, paste into another app, then copy in that app and
  Paste back into the field. One insertion each way, content identical.
- **Android — the IME's own verbs:** drive Copy/Paste from Gboard's clipboard chip / its own paste
  action rather than the framework bar; both must reach the focused field.
- **Android — hardware chords:** with a physical keyboard attached, `Ctrl`+`C`/`X`/`V`/`A` act on
  the focused field; with no field focused they reach the app as key events and, unhandled, fall
  through to the platform (they become edit commands only while an editable holds focus).
- **Android — empty clipboard:** with nothing on the clipboard, Paste inserts nothing and clears no
  selection.
- **Android — a URI-backed clip:** copy a *photo or file* in another app (not text), focus a field
  and paste. It resolves off the UI thread, so watch for two things: the app must not freeze while
  the source app answers, and the text must land in the field you asked from. Then repeat and switch
  to a different field while it is still resolving — the paste must be discarded, not delivered to
  the field you moved to.
- **iOS — the system menu:** long-press or double-tap a word; UIKit's own edit menu appears at the
  selection and the framework floats no toolbar of its own. The menu offers Copy/Cut/Paste/Select
  All and nothing else, and offers only the verbs the field allows.
- **iOS — the exemption, which is the whole point of this route:** paste from that menu and from a
  hardware `Cmd`+`V`. Expect **no** "pasted from" banner and **no** per-app paste-permission alert;
  either one appearing means the pasteboard was read outside the system-initiated path.
- **iOS — Paste is offered only when there is something to paste:** with no string on the
  pasteboard, the item is absent from the menu.
- **iOS — hardware chords, with NO menu on screen:** tap a field to focus it, do not long-press, and
  press `Cmd`+`V` on a hardware keyboard. It must paste. Then `Cmd`+`A`, `Cmd`+`C`, `Cmd`+`X`. Run
  this leg *before* any leg that opens the menu: the verbs are published as a level by a focused
  field, and a bug that gated them on a menu being open passes every menu-first test and fails only
  this one. `Cmd`+`V` is also one of just two paste routes iOS exempts from its per-app permission
  alert, so this leg doubles as the check that no alert appears.
- **iOS — hardware chords with the menu up:** the same four chords match the menu's own verbs.
- **iOS — the menu goes away:** collapsing the selection, blurring the field, or any gesture that
  withdraws the field's request (a scroll, a text change) puts it away; it never stands over a field
  that no longer has a selection.
- **iOS 15 (separate device):** the menu comes up through the older `UIMenuController` route rather
  than `UIEditMenuInteraction` — run the legs above again on a 15 device if one is available.
- **Both — obscured fields:** a field built `obscured(true)` offers no Copy/Cut anywhere (bar, menu,
  or assistive-technology action) and puts nothing on the host clipboard.

## Hardware keyboard manual test (Android and iOS)

A device gate for the mobile key path ([SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md) §
Cross-cutting host signals, Hardware keyboard) on `examples/playground`'s Shortcuts page: bare
`I`/`Z` counters, `Mod+K`/`Mod+B`/`F2`, and the Key probe, whose readouts and `playground-keys:` log
lines (logcat, the Xcode console) show the last press and release, the keys held and the modifiers
at the last pointer down. Rows live in its README. On Android, `adb shell setprop log.tag.frust-keys
DEBUG` turns on one `frust-keys` logcat line per key (stage, route, verdict; never the character),
and `adb shell input keyevent` presses stand in for a keyboard for the routing legs. Legs, per
device:

- **No field focused:** `I` and `Z` bump their counters; `Mod+K` opens the palette and Escape closes
  it; Tab/Shift+Tab move focus; on the probe, arrows, PageUp/PageDown and F-keys each read back with
  their release. A held key repeats on Android only.
- **Field focused:** typing, Backspace, Enter (submit) and the clipboard chords act as the
  platform's own text input, with no double insert and no counter moving on `I`; Tab leaves the
  field; Escape blurs it and never navigates back; `Mod+K` still opens the palette. Android: arrows
  and Shift+arrows move and extend the caret; `adb shell input text` lands in the field once.
- **Modifiers and release edges:** hold Shift or Ctrl/Command and tap the probe, which reads the
  chord; hold a key and leave the app (home, notification shade, an iPad window losing key status),
  then return: nothing reads held.
- **Platform keys:** volume, media and back (Android) keep their system behaviour; a hosted native
  text field (iOS) keeps its keys; with the keyboard detached, on-screen typing is unchanged.

## Key capture, stock field, shortcut overlay and Android helper manual test (Android and iOS)

A device gate for key-first delivery, the focus-move reset and the published shortcuts
([hardware-keyboard.md](hardware-keyboard.md)). Needs a hardware keyboard, the playground Keys
page's Key capture widgets (`capture-handles`, `capture-declines` and the two stock text fields
below them; log lines `frust-gate key-capture <n> <entry>`, see the playground README) and a page
registering a few `shortcuts(..)` chords, some under `.group(..)`. **Results:** Android (a phone on
Android 14 with a virtual hardware keyboard, 2026-12-09): focus move by tap passed and the shortcut
helper listed its groups; on an iPhone focus move by tap passed too. Android (a phone on Android
14, Gboard, a virtual hardware keyboard and injected keys, 2026-12-14): `capture-handles`,
`capture-declines` and the stock field passed, and during a Japanese-layout composition the
keyboard took Enter, Shift+Enter and Escape itself (details in each leg). Command and Meta chords
were not tested. Not covered on Android: a keyboard that passes Enter or Escape through while
composing (routes `left-enter`, `left-escape`), since the English layout did not compose in the
stock field and the Japanese layout consumed both keys. Not run yet: the iOS Key capture and
stock-field legs, the iOS overlay, iOS keys on a physical keyboard, Android keys on a physical
keyboard (Command and Meta chords included), focus move by Tab, a focus move during a composition
on both, and a runtime-added binding.

- **`capture-handles`:** every key, bare and under Shift, Ctrl, Alt and Command, logs one `kd` (and
  one `ku` on release) and nothing else happens: no text, no editor action, no clipboard (Android's
  Ctrl+C does not copy), and nothing reaches the platform. Android passed (Command/Meta not tested);
  iOS not run yet.
- **`capture-declines`:** each key logs one `kd`, then the platform acts as for any editable: typed
  characters and Backspace/Delete reach it as `ime` entries once; on Android Ctrl+C/X/V/A run the
  edit command; Enter, bare or under Shift, Ctrl, Alt or Command, logs once and nothing follows (no
  editor action, no second Enter, on iOS no inserted Return). Android passed (typed characters and
  Backspace once as `ime` entries, Ctrl+A and Ctrl+C ran the edit command, Enter logged once bare
  and under Shift, Ctrl and Alt); iOS not run yet.
- **Stock field:** plain and Shift letters, Alt+letter (the layout's character), Backspace, Delete
  and the platform edit chords act once, with no duplicate; on iOS the arrows, Home and End move
  the caret once, on Android the field moves it; Enter submits once, and Shift+Enter in a
  multi-line field follows `submit_on_enter` inverted. During a composition every key stays with
  the keyboard. Other chords (Ctrl+B) reach shortcut bindings, not the text. Android passed: each
  of those keys acted once, Ctrl+A, Ctrl+C and Ctrl+V selected, copied and pasted, Ctrl+B typed
  nothing, Tab moved focus, Enter submitted once, and in a multi-line field Enter inserted a
  newline and Shift+Enter submitted. iOS not run yet.
- **Enter during a composition, hardware keyboard (Android: only the consumed case ran; iOS not
  run yet):** start a composition in a stock
  field (a composing span on Android, marked text on iOS) and press Enter, then Shift+Enter in a
  multi-line field. Where the keyboard app does not take the Enter, the composition ends with its
  text kept and the field submits once, or inserts one newline; no text is lost and no second
  Enter follows. Shift+Enter gives the same result as Shift+Enter outside a composition. On
  Android the `frust-keys` line reads `verdict=left` with route `left-enter`. Android with a
  Japanese layout: the keyboard took Enter and Shift+Enter and committed the composition, with no
  submit and no newline; the pass-through route is untested.
- **Escape during a composition, hardware keyboard (Android: only the consumed case ran; iOS not
  run yet):** compose as above and press a bare Escape. The keyboard app gets it first; on Android
  the app never navigates back and the field keeps focus (route `left-escape` when the keyboard
  app passes it on). Android with a Japanese layout: the keyboard took Escape and cancelled the
  composition, the app did not navigate back and the field kept focus; the pass-through route is
  untested.
- **Focus move during composition:** compose text (marked text on iOS, a composing span on
  Android), then focus a second field by tap or Tab. The composition ends without being pushed into
  the second field, the second field's text is intact, and the next edit lands in it only.
  Repeat between two fields holding identical text, selection and content type. A caret tap in
  the focused field leaves the keyboard and composition alone.
- **iOS hold-Command overlay:** the registered shortcuts are listed, titled `Group: Label` for a
  grouped one; none for a chord iPadOS keeps for itself. Pressing a listed chord runs its handler
  once (not twice), in either focus state; with a text field focused only Command or Control
  chords remain listed and the bare Command edit chords are absent; with a hosted native input
  focused none are. Hold a registered chord down and record whether the handler repeats. Keypad
  Enter fires an Enter binding. Changing the registered set while the overlay is closed updates it
  on the next open.
- **Android shortcut helper:** Meta+/ lists the shortcuts, one section per group and the rest
  under the app label; F13 and above and multi-code-unit keys are absent; a binding added at
  runtime appears the next time the helper opens.

## Keyboard hint flags manual test (Android and iOS)

A device gate for the `ImeHints` flags ([appearance-and-text-input.md](appearance-and-text-input.md)
holds the per-flag table). Needs a text field per flag, built with `text_input(..)` and the setter
named below. **Not run yet on either platform.** On Android, `adb shell dumpsys input_method` names
the focused field's `inputType` and `imeOptions`; on iOS the flags are judged by behaviour. Legs,
per device:

- **`obscured(true)` (secret):** Android shows the password input type and the no-suggestions and
  no-personalised-learning flags; iOS echoes bullets, offers no suggestion bar and drops typed
  text from the accessibility tree. An assistance setter on the same field changes nothing.
- **`.suggestions(false)`:** Android sets the no-suggestions flag in `inputType`; iOS shows no
  suggestion bar and also stops autocorrect, smart punctuation and capitalisation, whatever the
  other setters say on that field.
- **`.keyboard_learning(false)`:** Android sets the no-personalised-learning flag in `imeOptions`;
  iOS behaves as with the default.
- **`.autocorrect(false)`, `.smart_punctuation(false)`, `.autocapitalize(false)`:** Android shows
  no change in `dumpsys`; iOS stops correcting a misspelling, stops turning `--` or straight
  quotes into typographic ones, and leaves the first letter of a sentence lower case.
- **`.ime_hints(ImeHints::EXACT)`:** Android adds the no-extract-UI flag to `imeOptions`;
  on iOS a Backspace on an empty field still reaches the app.
- **Changing a flag under a focused field:** the keyboard restarts (Android) or blinks once
  (iOS) with the new behaviour, and the field keeps its text and caret.

## Keyboard type and field alignment manual test (Android and iOS)

A device gate for `text_input().keyboard_type(..)` and `.text_align(..)` on `examples/playground`'s
Forms page, Numeric entry fields N1 to N8 (steps in its README; the status line reads "Return
presses"). Dated results: [gate-records-text-and-modal.md](gate-records-text-and-modal.md). Legs,
per device:

- **Layouts:** each field raises its layout (decimal, signed decimal, number, phone, email, URL);
  the obscured number field N7 types bullets and leaves no plaintext in the accessibility tree.
  Stock Android keyboards show one number pad for several numeric types, and iOS has no signed pad,
  so the two signed kinds show numbers and punctuation. Android: `adb shell dumpsys input_method`
  or a UI dump names the `inputType` per field.
- **Typing and the action key:** digits land once each (type 30 and count them; an injected
  `adb shell input keyevent` digit lands once); the action key counts one Return press. iOS: the
  pads without a Return key (number, decimal, phone) show a Done bar whose button runs the same
  path and counts a press.
- **Switching:** moving between fields swaps the layout; the N8 toggle changes the layout with
  focus, caret and text kept.
- **Alignment:** N1 hugs the trailing edge and N2 centres, the caret following; text longer than
  the field scrolls to the caret as in a start-aligned field. Back dismisses the keyboard.
