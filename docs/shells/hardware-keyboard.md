# Mobile Hardware Keyboard Routing

How Android and iOS key callbacks cross into `hardware_key`, which presses the platform keeps, and
what has been verified.

Owning crates: `frust-shell-common`, `frust-shell-android`, `frust-shell-ios`

Read when: changing `pressed_keys`, `hardware_key`, `route_press`, the `KeyAction`/`KeyVerdict` ABI
or an offer stage on either mobile view.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-common::pressed_keys` | `PressedKeys<P>`, the winit-free pairing of each held physical key with the logical key reported at its press (64 at most, the oldest dropped past that), so a release names the key that went down; it also hands back the keys pressed under Meta for a host that sends them no release. Desktop and web use it directly, the mobile shells through `hardware_key` (see Cross-cutting host signals) |
| `frust-shell-common::hardware_key` | The hardware-keyboard router both mobile shells call from their FFI glue, which holds no mapping of its own: Android key codes and USB HID usages to `NamedKey` (`named_from_android_keycode`/`named_from_hid_usage`), meta state and `UIKeyModifierFlags` to `Modifiers`, `resolve_key` (a named key wins; a Ctrl or Meta chord reads the unmodified character, so `Ctrl+C` is `c`; control characters, `UIKeyInput*` strings and text over 16 bytes give no key), `route_press` (the table under Cross-cutting host signals) and `HardwareKeys::dispatch`, which pushes the chord (`AppTree::set_modifiers`), pairs each release with its delivered press, releases everything on a cancel (`AppTree::cancel_held_keys`) and answers a `KeyVerdict`; `HardwareKeys::soft_backspace` delivers the soft keyboard's empty backward delete (Cross-cutting host signals). `KeyAction` (0 down, 1 up, 2 modifiers only, 3 cancel) and `KeyVerdict` (0 not delivered, 1 delivered, 2 handled) are a numeric ABI shared with the Kotlin view and `frust_ffi.h` |

## Data Flow

### Cross-cutting host signals

- **Hardware keyboard (Android, iOS):** each platform key callback crosses once (`nativeOnKey`, a
  hand-written JNI export taking only the handle; `frust_key`, emitted by `ios_app!`) into
  `hardware_key`, and its verdict decides whether the platform still acts on the key. Typed text
  never reaches a focused editable as a key event; it stays on IME state sync. With no editable
  focused every mapped press is a key event; with one focused, `route_press` leaves these to the
  platform:

  | Press, editable focused | Android | iOS |
  |---|---|---|
  | A character without Ctrl or Meta (Alt alone types text) | platform | platform |
  | Enter, Backspace, Delete, under any modifiers | platform | platform |
  | The clipboard and select-all letters C/X/V/A | platform under Ctrl | platform under bare Command |
  | Arrows, Home/End, PageUp/PageDown | key event | platform |
  | Tab, Escape, function keys, Insert, every other chord | key event | key event |

  So a modified Enter, Backspace or Delete never reaches the app from a focused field, with one
  exception below (soft Backspace). A bare Escape
  with a field focused answers handled even when declined, so the platform never also acts on it
  (Android would read Back); a handled press's release is kept from the platform too. **Android**
  (`FrustSurfaceView`): with no field focused a key is offered before the IME (`onKeyPreIme`), so an
  IME that eats hardware letters cannot swallow a bare-letter shortcut; with one focused the IME
  goes first and `onKeyDown`/`onKeyUp` offer it, after the Enter (editor action) and Ctrl edit-chord
  branches. Each event is offered once. A post-IME key the framework did not deliver to a focused
  field is typed or deleted through the input connection (the text fallback), so it cannot
  double-insert. Never offered: system and gamepad keys, a cancelled event other than the up of an
  offered down (so that key is still released), and a never-intercept set of system, media,
  telephony and assistant keys (back, home, volume, power among them). A dead key carries no
  character. The view takes key focus, when nothing in its window holds it, at surface creation,
  window focus and touch. **iOS** (`FrustViewController`): `FrustView` is first responder only while
  a field is focused, so the controller, above it in the responder chain, overrides
  `pressesBegan`/`Ended`/`Cancelled` and offers every press. It claims first responder whenever
  nothing holds keys (view appear, IME focus edges, app active, a touch-down on frust content) and
  never takes it from `FrustView` or a hosted text input, whose presses go to `super` unoffered;
  every press not handled goes on to `super`. UIKit sends no repeated `pressesBegan`, so a held key
  never repeats; `pressesCancelled` releases every held key. **Release edges:** Android cancels held
  keys at `onPause`/`onStop` and on view or window focus loss; iOS at resign-active, background and
  key-window loss (its own window only). The mapping tables and UIKit flag bits are unverified on
  hardware (Verification State).
- **Soft Backspace:** the exception to "Backspace stays with the platform". A backward delete with
  no selection, no composing (Android) or marked (iOS) text and the caret at 0 has nothing for the
  platform to delete, so the shell reports it (`nativeOnSoftBackspace` on Android,
  `frust_soft_backspace` on iOS) and `HardwareKeys::soft_backspace` delivers one bare Backspace
  press and release to the focused widget. It is never recorded as a held key and carries no
  modifiers. It exists for a widget whose content is not the platform buffer, such as a terminal,
  which would otherwise never see the key. After the key the host reads Rust's editing state back
  instead of re-applying its own mirror. On iOS `hasText` stays true while the focused field's
  content type is Terminal, so UIKit keeps calling `deleteBackward`. **Intentional platform
  difference:** on iOS a hardware Backspace at caret 0 is also reported, because UIKit routes it
  through `deleteBackward`; on Android only the soft keyboard's delete is reported and the hardware
  path is unchanged. An empty non-Terminal field on iOS may not report if UIKit skips
  `deleteBackward` while `hasText` is false. On Android a delete the keyboard app itself
  sends through the input connection counts as soft, whatever produced it, and a held key
  arrives as a burst of separate presses, none marked as a repeat.

## Verification State

| OS | Proven |
|---|---|
| **Mobile hardware keyboard** | Compile, link and source-scan only: both shells' contract tests, the Android `cargo ndk` check and Kotlin compile, the iOS device and simulator checks, and an Xcode build of the playground for a device and a simulator. Android was run once with a physical Bluetooth keyboard (Xiaomi 12, 2026-11-30: key codes, both offer stages and the release edges behaved). No key has been pressed on an iPhone or iPad, so the HID table, the UIKit flag bits and the iOS responder claim are unverified on hardware (SHELLS_DEVELOPMENT.md § Hardware keyboard manual test) |
