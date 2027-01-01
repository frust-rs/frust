# Appearance, Accessibility and Text Input Delivery

How theme and brightness, the accessibility tree and its actions, reduced motion, the OS text scale,
the IME hint flags and the clipboard slots reach the framework from each shell.

Owning crates: `frust-shell-common`, `frust-shell-desktop`, `frust-shell-android`,
`frust-shell-ios`, `frust-shell-web`

Read when: changing theme or brightness delivery, accessibility tree assembly, the reduce-motion
sensor, the OS text-scale push, `ImeHints` mapping, the clipboard worker or a paste route.

## Data Flow

### Cross-cutting host signals

- **Theme and brightness** reach widgets through `RenderRoot::set_theme` and app code through a
  re-provide under the root owner; on desktop a third path fires the per-OS brightness hook only
  when the resolved brightness moves (one dark theme swapped for another fires nothing). Android
  also reads the resolved brightness back over JNI after every appearance change and on any frame
  whose `nativeFrameSync` word reports a flip, so a Rust-forced theme reaches the system bars. An
  app override has two modes: `set_app_theme` pins the theme including its brightness, so the
  appearance handler ignores platform changes until `clear_app_theme`;
  `set_app_theme_following_platform` installs the theme at the platform's brightness and leaves the
  override flag false, so the handler keeps flipping brightness in place. iOS is the counterpart:
  each tick the view controller polls `frust_app_is_dark` and `frust_status_bar_icons_are_light` and
  acts only on a change. The first sets the text-input view's `keyboardAppearance` (a keyboard
  already on screen keeps its appearance until next raised); the second updates
  `preferredStatusBarStyle` (by default dark glyphs on a light app, light glyphs on a dark one).
  `overrideUserInterfaceStyle` is deliberately unset, as the trait it changes is what the shell
  reads as the platform brightness. An app that embeds the view controller in its own container must
  forward `childForStatusBarStyle` for the style to apply.
- **Status-bar icon style:** `frust::set_status_bar_style` sets the status bar's icon colour apart
  from the theme, and `frust::status_bar_style` reads the last choice. Of `StatusBarStyle`'s values,
  `FollowTheme` (the default) lets the theme's brightness decide, `LightIcons` is light icons for a
  dark background and `DarkIcons` dark icons for a light one. It is process-wide and the last call
  wins, so an app wanting a per-page style sets it when the page is shown, and restores
  `FollowTheme` when it is left. It changes the status bar's icons only: the Android navigation bar
  and the iOS keyboard keep following the theme. Android and iOS apply it; desktop and web ignore
  it. The shells read it through `nativeStatusBarIconsAreLight` (a change raises `nativeFrameSync`'s
  brightness bit) and `frust_status_bar_icons_are_light`.
- **Accessibility:** semantics `bounds` are logical, accesskit wants physical: all three shells push
  one assembly (`build_tree_update` / `tree_update_from_parts`) whose root carries
  `Affine::scale(sanitize_scale(scale))` (none at 1.0) — window scale factor on desktop, display
  scale on iOS, the frame's density on Android. Each queues a platform `ActionRequest` whole and
  drains the queue into `AppTree::perform_accessibility_action(target, action, data)` with no
  rebuild between requests. On macOS only, the desktop shell clears the string value of a node with
  Increment or Decrement and a numeric value: published as `AXValue`, that string leaves VoiceOver
  sending no decrement, so VoiceOver speaks such a control as a percent of its range. On Android the
  vendored accesskit delegate (four frust patches: `labelAsText`, `valueAsState`,
  `descriptionAsHint`, `CustomActionHost`) bridges custom actions and descriptions (semantics
  hints), neither of which accesskit_android publishes. One Focus probe per node yields both:
  `armCustomActions` arms the host view, the probe records which node it names, and
  `takeCustomActions` returns `[description or "", id, label, ..]` (natives, all on
  `FrustSurfaceView`: `nativeA11yArmCustomActions`, `nativeA11yTakeCustomActions` and the hosted
  twins `nativeHostedA11yArmCustomActions`, `nativeHostedA11yTakeCustomActions`). The shell keeps
  each published node's description by node id, replaced on every publish. No probe is sent when
  the tree has neither custom actions nor descriptions. Picking a listed action reaches
  `AppTree::perform_accessibility_action` with `ActionData::CustomAction`. The Rust side withholds
  the description of a node that is itself a live region (a node inside one keeps its hint). In the
  delegate, the first rule that applies to a description wins: an empty one changes nothing; a text
  field gets it as hint text; a node with no content description and no text, but with children, is
  left unchanged; any other node gets it appended to its name after ", ", or alone when it has no
  name.
  The pinned Android, macOS, Windows and AT-SPI adapters derive a radio's checked state only from
  `toggled`, so the Android and desktop tree builds
  (`frust_shell_common::publish_radio_selection_as_checked`) set `toggled` from `selected` on a
  `RadioButton` or `MenuItemRadio` node that has no `toggled`, and clear `selected`, so the radio
  reads as checked or not checked, as a native one does. iOS reads `selected` and is left alone.
- **Reduced motion** has its own sensor: Android watches the animator duration scale
  (`ContentObserver` plus an `onResume` re-read), iOS the UIKit notification plus an activation
  re-read, desktop nothing. Delivery bypasses the theme-override path (which would latch an override
  and pin brightness): each shell edits the motion field directly and marks appearance dirty so the
  gate cannot skip the tick.
- **OS text scale** follows that shape. Android pushes the effective scale at body size (16sp
  through `displayMetrics` / 16dp, so Android 14+ nonlinear curves count) after `nativeInit`, in
  `onResume` and `onConfigurationChanged` (`fontScale` in `android:configChanges` keeps the
  activity, as the list's other tokens do for a fold, a resize, a density change or a keyboard being
  attached: [android-shell.md](android-shell.md)). iOS pushes the `UIFontMetrics` body ratio
  (`scaledValue(for: 17)/17`) at the surface seed, on `appDidBecomeActive` and
  `UIContentSizeCategory.didChangeNotification`. Desktop and web report none (1.0). Both mobile
  shells compose `Theme::with_text_scale` over `Theme::authored_type_scale`, dedupe on their stored,
  clamped `os_text_scale`, and re-apply it on every whole-theme install beside the reduce-motion
  floor.
- **IME hints:** each focused widget publishes `ImeState::hints`, an `ImeHints` of independent
  bool flags (presets `DEFAULT`, `SECRET`, `EXACT`; [focus-and-ime.md](../core/focus-and-ime.md);
  non-exhaustive, built from a preset with the `with_*` methods),
  and each shell destructures the editing state into its platform's payload. Both mobile shells
  send the flags as booleans and derive every platform setting from them: Android into
  `EditorInfo` input-type and IME flags (restarting the connection when a flag changes on a
  steady-focused field), iOS into the `UITextInputTraits` matrix over its shared responder (every
  managed trait assigned on every call), desktop into winit's `ImePurpose`, a cosmetic hint on
  Wayland only and never a secure-text-entry boundary, web into the hidden input's attributes.
  Effect of each flag (`secret` and `empty_backspace` when on, the rest when off, and
  `password_autofill` only when off on a secret field):

  | Flag | Android | iOS | Desktop | Web |
  |------|---------|-----|---------|-----|
  | `secret` | password type | secure entry | `Password` | `type=password` |
  | `autocorrect` | none | autocorrect, spell check | none | none |
  | `suggestions` | no-suggestions flag | full suppression | none | `inputmode=text` |
  | `learning` | no-learning flag | none | none | none |
  | `smart_punctuation` | none | smart quotes, dashes | none | none |
  | `autocapitalize` | none | sentence capitals | none | none |
  | `empty_backspace` | no-extract-UI flag | Backspace on empty | none | none |
  | `password_autofill` (secret, when off) | none | `.oneTimeCode` for `.password` | none | adds `data-1p-ignore`, `data-lpignore` |

  `secret` turns every assistance flag off on every platform: each shell reads
  `ImeHints::effective` at its one read site, so the wire never carries `secret` beside an
  assistance flag, and both mobile layers enforce it again; their parsers read a missing `secret`
  as on and any other missing flag as off. `secret` also implies the no-suggestions and
  no-learning flags on Android. On iOS a secret field's text content type is `.password`
  when `password_autofill` is on and `.oneTimeCode` when it is off (a nil type would still show the
  Passwords suggestion button); a field that is not secret gets none. Web sets
  `autocomplete=new-password` on every secret overlay (a plain `off` is ignored on password inputs)
  and adds `data-1p-ignore` and `data-lpignore` when the flag is off; Android and desktop ignore
  it. It is a hint the platform may ignore. On iOS a secret field, or one with `suggestions` off,
  gets the whole suppression set (autocorrect, spell check, smart punctuation and capitalisation
  off) whatever its other flags say; `empty_backspace` keeps `hasText` true so UIKit reports
  Backspace on an empty field. On web `autocorrect`, `autocapitalize` and
  `spellcheck` are always off, and `inputmode=text` is set only when no keyboard type chooses
  one. Desktop reads `Password` from `secret`, `Terminal` (winit's name) when `autocorrect`,
  `suggestions` and `smart_punctuation` are all off, and `Normal` otherwise. Both mobile shells
  reconcile the platform's IME mirror on a per-frame poll behind a divergence guard. The iOS
  text-input view reports no text to accessibility (the field's node, masked for a password, is
  the source). The Swift half is device-checked for password-field traits and a programmatic focus
  move; a Return-key focus move is not (owed in
  [manual-tests-mobile-ui.md](manual-tests-mobile-ui.md)), and a hosted sibling
  control beside a field is `ime-ios-sibling-control-focus-retake` in
  [LIMITATIONS.md](../LIMITATIONS.md).
- **iOS hosted field:** a focused field inside a hosted surface still drives `FrustView`, which
  stays the one first responder; the IME JSON carries a `hostedSurface` id and the Swift side
  converts the caret rect and the edit-menu anchor out of that surface's view into `FrustView`'s
  space ([native-view-hosting.md](native-view-hosting.md) § Hosted surfaces).
- **Android editor report:** `FrustSurfaceView.onCheckIsTextEditor()` returns whether a frust field
  is active (`imeActive`, set by the IME poll before the connection restarts), not `true`. The view
  keeps Android focus at all times for hardware keys, and an idle view reporting as an editor makes
  the system auto-show the soft keyboard on every window-focus gain (cold launch, return from Home)
  in an `adjustResize` window. A field still focused when the app returns gets the keyboard back
  from the system, as a native field does.
- **Android stylus and the keyboard (Android 14+):** a field a stylus activates takes its text by
  handwriting, so the soft keyboard stays down for it, but only when writing is really possible: the
  keyboard app offers handwriting, the field is editable and not secret, and `nativeImeEditorRect`
  returns a rectangle. A stylus tap on a field that already had focus shows the keyboard, as does
  focus moved by a finger, a key or an accessibility action. `nativeImeEditorRect` answers the
  focused editor's bounds in physical px, in the space of the view that edits it (a hosted surface's
  own view for a field inside one); it collects the semantics tree, so the host asks once per
  contact, never per frame. How a stroke becomes handwriting is in
  [input-and-pointer.md](input-and-pointer.md).
- **IME keyboard type:** the `KeyboardType` layout hint crosses beside the hint flags (a
  `keyboardType` JSON key on both mobile shells, after the hint flags) and never filters input.

  | Kind | Android `inputType` | iOS `UIKeyboardType` | Web `inputmode` |
  |------|---------------------|----------------------|-----------------|
  | Number | `0x2` | number pad | `numeric` |
  | Decimal | `0x2002` | decimal pad | `decimal` |
  | SignedNumber | `0x1002` | numbers and punctuation | `text` |
  | SignedDecimal | `0x3002` | numbers and punctuation | `text` |
  | Phone | `0x3` | phone pad | `tel` |
  | Email, Url | `0x21`, `0x11` | email, URL | `email`, `url` |

  Android applies it in `FrustSurfaceView.kt` after the hint flags: an obscured numeric field is
  a number password (`0x12`), and a secret email or URL field keeps the password text type; a
  change under a focused field restarts input. iOS applies it after the hint traits,
  cycles the responder on a change, and shows a system Done bar (an input accessory toolbar) on the
  pads with no Return key (number, decimal, phone) that runs the same path as Return. Desktop
  ignores the hint. Android: a printable key an IME sends as a key event (the AOSP number pad sends
  digits so) is committed in `FrustInputConnection.sendKeyEvent` on the connection's mirror
  (`commitImeKey`), its release consumed, and is not offered to the key hook or shortcuts (the
  `frust-keys` line `stage=ime route=ime-key-commit verdict=not-offered`); keys that bypass the IME
  still take `onKeyDown` and the text fallback. Gate:
  [gate records](gate-records-text-and-modal.md).

- **Clipboard:** the framework side is two one-shot slots plus one inbound verb —
  `AppTree::take_clipboard_write`/`take_paste_request`, drained after a dispatch, and
  `InputEvent::EditCommand`, dispatched back. [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md) owns
  those slots and the rule an asynchronous read inherits (bind the answer to the session recorded
  when the paste request is drained). Desktop and Android read asynchronously; iOS
  synchronously. **Desktop** serialises both operations on one lazily spawned worker thread owning
  the process's single `arboard::Clipboard`, because on X11/Wayland a read can block for as long as
  the selection's owner takes to answer; a finished read returns through the event-loop proxy as a
  fresh dispatch, and an outstanding read absorbs a later request. **Web** cannot go through winit
  (a browser grants clipboard access only to the focused editable), so the hidden IME overlay (see
  Web IME bridge) carries the `copy`/`cut`/`paste` listeners; an app- or toolbar-driven access uses
  `navigator.clipboard`, undefined outside a secure context (warns once). **Android** owns the
  clipboard on the JVM side: the Kotlin view drains the slots on frames `nativeFrameSync` flags and
  pushes verbs back through two host routes gated on a focused editable, the IME's context-menu
  action and hardware `Ctrl+C`/`X`/`V`/`A` (the one key route that becomes an edit command; see
  Hardware keyboard; quirks in [LIMITATIONS.md](../LIMITATIONS.md)). **iOS** locks the `Native`
  toolbar policy at start-up (a later `set_selection_toolbar_policy` is refused) because
  `UIPasteboard.general.string`'s paste-notice exemption applies only to a system-initiated read
  from UIKit's own edit menu, for which the framework's view is the single responder (hardware bare
  `Cmd+C`/`X`/`V`/`A` too, which the key router leaves on that route); its read runs inside
  `paste(_:)`. Both mobile clipboard paths are device-unverified.
