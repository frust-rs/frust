# Mobile Hardware Keyboard Routing

How Android and iOS key callbacks cross into `hardware_key`, which presses the platform keeps, and
what has been verified.

Owning crates: `frust-shell-common`, `frust-shell-android`, `frust-shell-ios`

Read when: changing `pressed_keys`, `hardware_key`, `shortcut_publish`, the `KeyAction`/`KeyVerdict`
ABI, an offer stage on either mobile view or the published shortcut set.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-common::pressed_keys` | `PressedKeys<P>`, the winit-free pairing of each held physical key with the logical key reported at its press (64 at most, the oldest dropped past that), so a release names the key that went down; it also hands back the keys pressed under Meta for a host that sends them no release. Desktop and web use it directly, the mobile shells through `hardware_key` (see Cross-cutting host signals) |
| `frust-shell-common::hardware_key` | The hardware-keyboard layer both mobile shells call from their FFI glue, which holds no mapping of its own: Android key codes and USB HID usages to `NamedKey` (`named_from_android_keycode`/`named_from_hid_usage`), meta state and `UIKeyModifierFlags` to `Modifiers`, `resolve_key` (a named key wins; a Ctrl, Meta or Alt chord reads the unmodified base character, so `Ctrl+C` is `c` and `Alt+B` is `b`; control characters, `UIKeyInput*` strings and text over 16 bytes give no key; it takes no focus) and `HardwareKeys::dispatch`, which delivers every press that resolves to a key to the tree, whatever is focused, and which pushes the chord (`AppTree::set_modifiers`), pairs each release with its delivered press, releases everything on a cancel (`AppTree::cancel_held_keys`) and answers a `KeyVerdict`; `HardwareKeys::soft_backspace` delivers the soft keyboard's empty backward delete (Cross-cutting host signals). `KeyAction` (0 down, 1 up, 2 modifiers only, 3 cancel) and `KeyVerdict` (0 not delivered, 1 delivered, 2 handled, 3 left to the platform) are a numeric ABI shared with the Kotlin view and `frust_ffi.h`; `frust_key` and `frust_soft_backspace` answer 3 as 1 (`c_verdict` in the iOS glue), so Swift sees only 0 to 2 |
| `frust-shell-common::shortcut_publish` | `ShortcutPublisher`: the registered-shortcut set the shells hand their native layer. `publish(hints)` keeps the last set, bumps a generation (`generation()`) only when the set changed and holds the serialised snapshot (`snapshot()`); `encode_snapshot`, `modifier_bits` and `MOD_CTRL`/`MOD_ALT`/`MOD_SHIFT`/`MOD_META` (1, 2, 4, 8) are its pure parts. It resolves nothing: a `Chord` already holds concrete modifiers (see Shortcut publication) |

## Data Flow

### Cross-cutting host signals

- **Hardware keyboard (Android, iOS), key first:** each platform key callback crosses once
  (`nativeOnKey`, a hand-written JNI export taking only the handle; `frust_key`, emitted by
  `ios_app!`) into `hardware_key`. Every press that resolves to a key is offered to the widget tree
  before the platform text system, whether or not a field is focused, and the focused widget decides
  what it takes. A **handled** press is consumed: the platform never sees it, nor its release. A
  **declined** press (verdict `Delivered`) falls back to the platform, which types or edits and
  syncs the result back as IME state. Typed text therefore reaches a focused editable as IME state
  only when the widget declined the key. Which keys the stock `text_input` declines per host, and
  the rule for compositions and Enter, are in
  [text-input.md](../widgets/text-input.md)'s Hardware keys on Android and iOS; a widget that wants
  hardware keys handles them. The host tells the tree which text system stands behind it
  (`PlatformTextInput`, read from `EventCtx::platform_text_input()`) so a widget can choose what to
  decline. A character under Ctrl, Meta or Alt is a chord carrying its base character on both
  platforms, so a widget that declines `Alt+B` leaves the platform to type the layout's composed
  character. A press a widget leaves to the platform (`EventCtx::leave_key_to_platform`, read back
  as `AppTree::key_left_to_platform`) reaches no ancestor, binding, menu item or traversal, answers
  `LeftToPlatform`, and its log lines (press and release) carry no key code; the release's line
  follows what the press recorded. The four verdicts: `NotDelivered` (nothing reached the tree),
  `Delivered` (a widget saw the press and declined it), `Handled` (a widget took it) and
  `LeftToPlatform` (the focused field left it to the platform text system). A bare Escape with a
  field focused answers handled even when declined, so the platform never also acts on it (Android
  would read Back), unless the field left it to the platform: during a composition the keyboard app
  gets that Escape. **Android** (`FrustSurfaceView`): `onKeyPreIme`
  offers every press before the IME and consumes a handled one, so an IME that eats hardware letters
  cannot swallow a bare-letter shortcut; a declined or left press goes to the IME. If the IME
  passes it through, `onKeyDown` does not offer it again (it reuses the pre-IME verdict; a key an
  IME posts through its input connection is offered there instead) and, while a field is focused,
  applies these rules. A declined Enter or numpad Enter, bare or modified, is consumed: the tree got
  it once and no editor action follows. A left Enter or numpad Enter, bare or modified, ends the
  keyboard app's composition and is then offered to the tree again with its modifiers, so the
  field submits or inserts a newline once, as outside a composition. A left bare Escape is
  consumed, so it never becomes Back. Any other press takes at most one fallback: Ctrl+C/X/V/A
  runs the matching edit
  command, anything else is typed or deleted through the input connection. With no field focused a
  declined or left press falls through to default handling. Never offered: system and gamepad
  keys, a cancelled event other than
  the up of an offered down (so that key is still released), and a never-intercept set of system,
  media, telephony and assistant keys (back, home, volume, power among them). A dead key carries no
  character. The view takes key focus, when nothing in its window holds it, at surface creation,
  window focus and touch. **iOS** (`FrustViewController`): `FrustView` is first responder only while
  a field is focused, so the controller, above it in the responder chain, overrides
  `pressesBegan`/`Ended`/`Cancelled` and offers every press. It claims first responder whenever
  nothing holds keys (view appear, IME focus edges, app active, a touch-down on frust content) and
  never takes it from `FrustView` or a hosted text input, whose presses go to `super` unoffered;
  every press not handled goes on to `super`, which is UIKit's text input. UIKit sends no repeated
  `pressesBegan`, so a held key never repeats; `pressesCancelled` releases every held key. **Release
  edges:** Android cancels held keys at `onPause`/`onStop` and on view or window focus loss; iOS at
  resign-active, background and key-window loss (its own window only). The mapping tables and UIKit
  flag bits are unverified on hardware (Verification State).
- **Soft Backspace:** the soft keyboard's delete, not a hardware key. A backward delete with
  no selection, no composing (Android) or marked (iOS) text and the caret at 0 has nothing for the
  platform to delete, so the shell reports it (`nativeOnSoftBackspace` on Android,
  `frust_soft_backspace` on iOS) and `HardwareKeys::soft_backspace` delivers one bare Backspace
  press and release to the focused widget. It is never recorded as a held key and carries no
  modifiers. It exists for a widget whose content is not the platform buffer, such as a terminal,
  which would otherwise never see the key. After the key the host reads Rust's editing state back
  instead of re-applying its own mirror. On iOS `hasText` stays true while the focused field's
  `empty_backspace` hint is set, so UIKit keeps calling `deleteBackward`. **Intentional platform
  difference:** on iOS a hardware Backspace at caret 0 is also reported, because UIKit routes it
  through `deleteBackward`; on Android only the soft keyboard's delete is reported and the hardware
  path is unchanged. An empty field on iOS (one without `empty_backspace`) may not report if
  UIKit skips `deleteBackward` while `hasText` is false. On Android a delete the keyboard app itself
  sends through the input connection counts as soft, whatever produced it, and a held key
  arrives as a burst of separate presses, none marked as a repeat.

- **Text echo (iOS):** UIKit may also hand a hardware Enter or Backspace the tree declined to its
  text input, as an inserted Return (`frust_ime_action`) or a `deleteBackward` with
  nothing to delete (`frust_soft_backspace`). `HardwareKeys` records each declined or left Enter or
  Backspace press as an echo, and `take_text_echo` drops the matching text-input report, so one
  press is never delivered twice, on any focused field (a Shift, Alt, Ctrl or Command+Enter the
  field declines reaches it once as that chord, and a Return UIKit then inserts for it is dropped).
  The echo is bounded by
  `TEXT_ECHO_WINDOW` (250 ms from the key-down, or the key-up when later); it also ends at a cancel,
  a focus change (`AppTree::focus_epoch`), the next press of that key, and a Command lift for a key
  pressed under Command. A press sent by a key-command action is not recorded
  (`HardwareKeys::dispatch_command_press`; `frust_key` phase 4, `KEY_COMMAND_PRESS_PHASE`): it never
  reaches the text input, so nothing can echo it.

### Shortcut publication

After each paint the shells read `AppTree::shortcut_hints` and feed `ShortcutPublisher::publish`;
the native layer polls the generation and re-reads the snapshot only when it moved. JNI:
`nativeShortcutGeneration` / `nativeShortcutSnapshot` (on `FrustSurfaceView`); C:
`frust_shortcut_generation` / `frust_shortcut_snapshot` (the string freed with `frust_string_free`).
The snapshot is UTF-8, one `\n`-terminated line per hint in declaration order, five TAB-separated
fields `kind key mods label group`:

- `kind` is `c` (`key` is the character the key types, lowercased) or `n` (`key` is a named-key
  token: `Enter`, `Backspace`, `Delete`, arrows, `Home`, `End`, `PageUp`, `PageDown`, `Escape`,
  `Tab`, `Insert`, `F1`..`F24`).
- `mods` is a decimal bitmask: Ctrl 1, Alt 2, Shift 4, Meta 8 (Command on Apple).
- `label` and `group` are free text; `group` is empty when the hint has none.
- Each field escapes `\` as `\\`, TAB, LF and CR as `\t`, `\n`, `\r`; U+0000 is dropped from every
  field, so the string always crosses as a C string. The empty set is the empty string. Hints with
  no native token (an empty key, `Copy`, `Cut`, `Paste`) are skipped; hold bindings publish like
  press bindings.

Every hint is published; a platform lists what it can show.

- **iPadOS** (`FrustViewController`): `keyCommands` returns one `UIKeyCommand` per entry, rebuilt
  from `pollShortcuts` on the frame tick when the generation moved, so the hold-Command overlay
  lists them. A group is a `Group: Label` prefix on the title (responder key commands list flat). A
  command with no title, a chord iPadOS keeps (Command+Tab, Command+Space, Command+H, and the like),
  a second command for one chord, `Insert` and `F13`..`F24` are not registered. While a frust text
  field is focused only chords with Command or Control that are not a bare Command edit chord
  (C, X, V, A, Z) or Redo (Command+Shift+Z) stand; while a hosted native input holds the keys none
  do. **Single delivery:** `pressesBegan` still offers every press, and the command's action
  (`performShortcutCommand`) sends the chord through `frust_key` (phase 4) only when `pressesBegan`
  has not; `pressesBegan` skips a press the action already delivered. The guard matches by physical
  key (a named key by HID usage, a character against the press's `characters` and
  `charactersIgnoringModifiers`) and modifiers, so either delivery order reaches the tree once and a
  held press of another key never suppresses the chord.
- **Android** (`FrustActivity.onProvideKeyboardShortcuts`, the Meta+/ helper): reads
  `FrustSurfaceView.registeredShortcuts()`, parsed once per generation and cached, and builds one
  `KeyboardShortcutGroup` per group name in first-seen order, ungrouped entries under the app
  label. Nothing is pushed. No entry for `F13`..`F24` or a character key that is not one
  non-surrogate UTF-16 unit.

## Verification State

| OS | Proven |
|---|---|
| **Mobile hardware keyboard** | Compile, link and source-scan only: both shells' contract tests, the Android `cargo ndk` check and Kotlin compile, the iOS device and simulator checks, and an Xcode build of the playground for a device and a simulator. Android was run once with a physical Bluetooth keyboard (Xiaomi 12, 2026-11-30: key codes, both offer stages and the release edges behaved). No key has been pressed on an iPhone or iPad, so the HID table, the UIKit flag bits and the iOS responder claim are unverified on hardware (SHELLS_DEVELOPMENT.md § Hardware keyboard manual test) |
