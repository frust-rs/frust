# Limitations: Text input and keyboard

IME, keyboard avoidance, text fields, focus after a dialog or sheet press, selection toolbar,
shortcuts, text scale, undo and stylus handwriting.

### `ime-ios-sibling-control-focus-retake` — on iOS, a touch elsewhere on the frust surface makes the IME reconciler try to take first responder back from a hosted sibling control

**Observed**: nothing on the Swift side can observe why first responder was resigned, so `FrustViewController.swift`'s per-frame `becomeFirstResponder()` retry is bounded (`imeFocusRetryLimit`) and a touch on the frust surface re-arms it (`imeFocusSatisfied`) while the surface is not first responder. When a Mode B sibling native control holds first responder, a touch elsewhere on the frust surface therefore re-arms the retry and the reconciler tries to take focus back: Rust cannot learn that the sibling took it and still reports its own field as active. A touch inside the hosted slot never reaches `onTouch` (`FrustView.hitTest` returns `nil` there), so it does not re-arm it. This is read from the code; no device run has had a hosted native control beside a frust field.

**Applies to**: iOS only; a frust text field active beside a hosted sibling native control (Mode B).

**Why accepted**: the verified device runs cover the path apps use (recorded in `examples/playground/README.md`, *Forms* rows); the case needs a fixture with a hosted native control beside a field, and the Swift side has no signal for the reason first responder was resigned.

**Trigger for removal**: a device run of a hosted native control beside a field that shows no focus fight, or a resign reason the reconciler can read.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustViewController.swift` (`imeFocusSatisfied`, `imeFocusRetryCount`, `syncImeFocus` docs); `FrustView.swift` (`hitTest`, `interactiveSlotHitTest`); the legs owed are in [manual-tests-mobile-ui.md](../shells/manual-tests-mobile-ui.md) (*iOS IME reconcile legs owed*).

### `keyboard-avoidance-opt-in-vertical-scrollview-only` — keeping a focused field above the soft keyboard is opt-in and covers a vertical `ScrollView` only

**Observed**: a text field at the bottom of a scrolling page can stay under
the soft keyboard. The mechanism is in: a `safe_area(..).keyboard(true)`
holds the subtree's bottom edge at the top of the keyboard, and a vertical
`ScrollView` containing the focused field scrolls its caret into view
(`reveal_focused_caret`, on by default). On Android it is verified on a
device (2026-11-12, Android 16 on a Pixel 4a: the bottom field of a
scrolling page stays above the keyboard) and on iOS (2026-11-12, iOS 27.2
on an iPhone 13 mini: the bottom field ends 89 pt above the keyboard).

**Applies to**: Android and iOS. Not covered: a `ListView`, a
`CustomScrollView`, horizontal scrolling, and an app that does not opt in
with `keyboard(true)` (without it the keyboard overlaps the page and the
reveal has no shrunken viewport to react to).

**Why not closed**: it is opt-in and covers one container. A field in an uncovered container needs the app to scroll it
explicitly (a `ScrollController`).

Drag-to-dismiss of the keyboard (`dismiss_keyboard_on_drag`) is likewise
opt-in on a vertical `ScrollView` and not offered by `ListView` /
`CustomScrollView`.

**Evidence**: the 2026-11-12 device runs above, recorded in
`docs/SHELLS_DEVELOPMENT.md`; the `Caret reveal` module
docs in `scroll.rs` and the `Keyboard edge` docs in `safe_area.rs`.

### `focus-ime-edge-paced-deferral` — a focus/IME edge on a paced-only tick waits for the loop's next frame

**Observed**: `FrameInputs::focus_or_ime_changed` is deliberately **not** an
`is_paced_only_frame` disqualifier (every other wake input is). So when a
focus/IME edge — focus gained or lost, an IME surface published or released —
lands on a tick whose *only* other dirtiness is a paced
`TickClass::CosmeticLoop` frame request, the edge is absorbed into the pacing
decision instead of forcing the frame immediately: the repaint it would have
caused rides along with the loop's next paced frame. The deferral is bounded by
one `MotionScheme::cosmetic_loop_rate` interval — 33 ms at the 30 Hz framework
default, and at most **100 ms** at `CosmeticLoopRate::FLOOR_HZ` (10 Hz), the
lowest rate a theme can express (the constructor clamps up to the floor, so no
slower value is representable). Per-request paced intervals — slower cadences
named by `PaintCtx::request_frame_paced_at(Duration)` (e.g. a 500 ms caret
blink) — never widen this bound: `FrameGate::decide_paced` deliberately tightens
any tick carrying `focus_or_ime_changed` back to the theme's own cap, ignoring
longer per-request intervals, so a focus/IME transition never waits for a slow
loop's cadence.

**Applies to**: Android and iOS — the two shells that feed `FrameInputs` into
`FrameGate::decide_paced`. Desktop is unaffected: it runs no skip gate and its
own paced wake (`crates/frust-shell-desktop/src/paced_wake.rs`'s `next_paced_wake`) never consults a focus/IME
input. Within those two shells it needs a paced decorative loop to be running
with nothing else dirty at the instant of the edge; any concurrent
input/signal/change-flag/transition dirtiness disqualifies pacing and the frame
runs immediately.

**Why accepted**: the alternative is what this replaced. `focus_or_ime_changed`
was a *level* input (`is_focus_active || ime_state().is_some()`) and a pacing
disqualifier, which meant any screen merely *holding* focus rendered every
vsync for the whole session — measured at 62-120 fps on a static screen whose
only live input was focus (Xiaomi 12) — and made caret pacing structurally
unreachable, since a blinking caret in a focused field is precisely the
cosmetic loop the gate exists to throttle. What is deferred is only a
*cosmetic* repaint: the platform's own IME reconcile polls the published Rust
state on its own cadence (Kotlin `doFrame` / Swift `renderFrame`), independent
of whether Rust produced a frame, and every IME event the platform delivers
also trips `events_since_last_frame`, which **is** a disqualifier — so the
keyboard's view of the session is never the thing being delayed.

**Evidence**: the contracts and device measurement recorded on
`FrameInputs::focus_or_ime_changed` / `FrameInputs::is_paced_only_frame`
(`crates/frust-shell-common/src/frame_gate.rs`, Xiaomi 12); the 100 ms bound
from `CosmeticLoopRate::FLOOR_HZ` (`crates/frust-theme/src/motion.rs`).

### `selection-toolbar-no-handles-magnifier-v1` — the framework selection route has no magnifier, and a text field has no drag handles

**Observed**: under `SelectionToolbarPolicy::Framework` a `TextInput`'s selection affordance is the
floated toolbar and nothing else. There are no draggable handles at the selection's ends, so the
only pointer route that adjusts a selection is a drag still belonging to the press that made it
(by word after a long-press, by cluster otherwise) — once the finger is up, a selection can be
re-made but not adjusted, since the next primary `Down` puts the bar away and starts over. A
hardware keyboard's Shift+arrows still extend one (on Android they reach the field as key events; no device has run that). A selectable `rich_text` block does draw a
handle at each end of its selection on touch (an Android-shaped stem and knob, dragged by grapheme),
so a block's selection can be adjusted after the finger lifts. Neither widget has a magnifier loupe
over the caret or the grab point, so on a touch device the finger covers exactly what it is
positioning. The loupe exists nowhere in the widget tier: this is absence, not degradation.

**Applies to**: every platform on the framework route — Android, desktop and web. iOS is
unaffected for `TextInput`: it selects `SelectionToolbarPolicy::Native` and gets UIKit's own handles
and loupe. A selectable `rich_text` block draws its own handles under either policy and has no
native counterpart, so it has no loupe on iOS either.

**Why accepted**: a loupe is a rendered, hit-tested, platform-flavoured surface in its own right,
and the bar is what makes the clipboard verbs reachable at all — the distance between "no way to
copy" and "copy works, adjusting a selection does not" is the one worth closing first. A design
system that wants handles for a field or a loupe is not blocked: the builder seam replaces the
whole floated view.

**Evidence**: `crates/frust-widgets/src/selection_toolbar.rs` (the entire baseline view — a pill of
verb buttons and nothing else); `crates/frust-widgets/src/textinput.rs`'s "Selection gestures and
the toolbar" section, which enumerates the four gestures that reach a selection, none of them a
handle drag; `crates/frust-widgets/src/text_selection.rs` ("Handles") and the "Selection" section
of `crates/frust-widgets/src/rich_text.rs` for the block's handles.

**Trigger for removal**: a loupe in the widget tier, which needs a magnifier able to sample the
painted scene, and handles on `TextInput`, which need a second floated-surface owner per field.

### `selection-toolbar-labels-english-v1` — the baseline toolbar's four labels are English, always

**Observed**: the framework-drawn toolbar reads its labels from one fixed table — "Cut", "Copy",
"Paste", "Select all" — and never localises them. A Japanese or Arabic app on the framework route
gets English verbs, in English order: the pill lays its items out left to right with no RTL
mirroring. The same four strings are what the field publishes as the labels of its accesskit
custom actions, so a screen reader reads them out in English too.

**Applies to**: every platform on the framework route (Android, desktop, web) whose app or design
system has not installed a toolbar builder of its own. iOS is unaffected — UIKit localises its own
edit menu.

**Why accepted**: localisation is deferred to the builder seam by design rather than missing — a
design system or an app installs a translated view through
`frust_core::set_selection_toolbar_builder`, and replacing this baseline that way is the documented
path. Baking a string table into `frust-widgets` would put a translation surface in the one crate
with no locale to resolve it against: `frust-i18n` is a plugin, and the widget tier does not depend
on it.

**Evidence**: `crates/frust-widgets/src/selection_toolbar.rs`'s "Labels" section and its `LABELS`
table ("This baseline never localises its own four labels");
`crates/frust-widgets/src/textinput.rs`'s custom-action labels beside `A11Y_CUT_ID`.

**Trigger for removal**: a locale seam the widget tier can read, or a localised builder shipped by
each design system — which closes it for that catalog's apps only, not for the baseline.

### `textinput-no-text-decoration` — a text field draws no underline or line-through

**Observed**: `TextStyle.decoration` (underline, line-through) is painted only by `TextView`. A
`TextInputView` accepts a decorated style for its content and its placeholder, but its paint path
never asks the layout for decoration rectangles, so no line is drawn under or through the text.

**Applies to**: every `frust::TextInputView` and every design-system field wrapping one, on every
platform.

**Workaround**: draw the line with a separate `TextView` over a read-only presentation, or leave the
field undecorated.

**Why accepted**: a decoration line crosses the caret, the selection highlight and the composing
underline, and which layer wins at each crossing is an open design question rather than a missing
call.

**Evidence**: `crates/frust-widgets/src/text.rs` (`TextWidget` paints `TextLayout::decoration_rects`)
against `crates/frust-widgets/src/textinput.rs`, which has no decoration paint.

**Trigger for removal**: the field paints `TextLayout::decoration_rects` for its content and
placeholder, with the caret and selection interplay settled.

### `a11y-custom-actions-not-exposed-ios-desktop` — custom actions are published and answered in-tree, but only Android surfaces them

**Observed**: a node's custom actions (`semantics(..).custom_action`, and the clipboard verbs on
`TextInput` and a selectable `rich_text` block) are published on the accessibility node and answered
at the widget when a routed `Action::CustomAction` arrives. Only Android surfaces them, through the
vendored delegate's host bridge. The pinned iOS, macOS, Windows and Linux adapters expose none: on
macOS the "Letter E" node's action list is Press alone, and on iOS the actions are not offered to
VoiceOver, so a user there reaches the plain activation only.

**Applies to**: the wrapper's `custom_action`, `TextInput` and `RichTextView::selectable`, on iOS,
macOS, Windows and Linux.

**Why accepted**: the pinned adapters are the latest releases and expose no custom actions, so there
is no seam to publish through short of forking one.

**Evidence**: the playground README's gate rows "A11y custom actions" (VoiceOver on iPhone and on
macOS: not exposed, plain activation works) and "A11y selectable text"; the Android rows record the
same actions listed and invoked. No Windows or Linux gate observed the list; those two rest on the
pinned adapters' public surface.

**Trigger for removal**: an upstream adapter release exposing custom actions, adopted through a pin
bump.

### `shortcuts-v1-scope` — `Mod` is fixed at compile time

**Observed**: `Mod` resolves at compile time — Command on macOS/iOS, Ctrl everywhere else, `wasm32`
included — so a web build running in a browser on a Mac binds and labels Ctrl (`Ctrl+K`, not `⌘K`).

**Applies to**: web builds running on macOS that bind chords through `shortcuts(..)` or
`PaintCtx::register_shortcut`.

**Why accepted**: a runtime platform probe on web is a separate seam no caller has needed yet.

**Trigger for removal**: a runtime `Mod` resolution on web.

**Evidence**: `crates/frust-core/src/shortcuts.rs` (`Chord::parse`, `Chord::display`).

### `text-scale-partial-coverage` — the OS text scale reaches only theme-driven, default-sized text

**Observed**: explicit pixel sizes and catalog constants outside `TypeScale` do not scale: the shadcn label and most shadcn text, Material `list_item` overline and supporting lines, and app bar titles. Material time-picker input labels overlap their digits at 2.0. Desktop and web have no OS source (the scale stays 1.0). iOS native-widgets controls keep Dynamic Type off. Editing one role on a theme read from context makes that whole scaled scale the new authored scale. The 1.5x display-role cap is unit-tested only. A theme push alone does not rebuild the component that calls `provide_localized_strings`; build-time readers below it update on the next rebuild (shells rebuild from the root on Run frames).

**Applies to**: apps on Android and iOS that set a large system font size; apps that edit a theme read from context.

**Workaround**: size text from the theme's `TypeScale` roles instead of pixel constants; edit the type scale on the app's own authored theme (`Theme::authored_type_scale`), not on one read from context.

**Why accepted**: scaling explicit sizes would break layouts that chose them on purpose, and each catalog's constants are its own design decision; the roles that matter most (body, label, title, display, headline) scale and clamp.

**Trigger for removal**: a catalog moving its remaining constants onto `TypeScale` roles, or a desktop OS text-scale source.

**Evidence**: (2026-11-07) `frust-theme` text-scale tests (`crates/frust-theme/src/typography.rs`); device checks on a Xiaomi 12 and an iPhone 13 mini.

### `text-input-placeholder-clipped-not-ellipsized` — a single-line placeholder wider than the field is cut, not ellipsized

**Observed**: a single-line `text_input` clips its placeholder to the inner box; a placeholder longer than the box is cut at the edge with no ellipsis, and is never scrolled.

**Applies to**: single-line fields with a long placeholder in a narrow box.

**Workaround**: shorten the placeholder or widen the field.

**Why accepted**: the placeholder is clipped to the inner box and never scrolled; no overflow policy is applied to it.

**Trigger for removal**: the placeholder gains an ellipsis or scroll policy.

**Evidence**: `crates/frust-widgets/src/textinput.rs` (module docs, Clipping and scrolling).

### `focus-handle-request-pending-after-unbind` — a focus request whose field the same rebuild unbinds stays pending

**Observed**: a `FocusHandle` request whose field is unbound by the rebuild that follows (the field left the tree or stopped binding the handle) is not dropped: it stays pending until a field binds the handle again, then focuses it. A handle that stops being bound while its widget stays mounted gets no `on_focus_change` notice either.

**Applies to**: apps that keep a `FocusHandle` across fields that come and go, or hand one handle to a field conditionally.

**Workaround**: call `release()` on a handle that is no longer wanted, and bind a handle on every paint of the field it addresses.

**Why accepted**: a request made before the field mounts is a supported use, so a request with no bound field is kept rather than dropped.

**Trigger for removal**: a request carries a lifetime, or a handle is tied to its root.

**Evidence**: `crates/frust-core/src/focus_handle.rs` (module and type docs).

### `textinput-single-line-align-direction-blind` — a single-line field's Start and End alignment ignore the paragraph direction

**Observed**: `text_input().text_align(..)` (or an alignment in `.text_style(..)`) on a single-line
field offsets the content origin by the free space: Center takes half, End and Right take all,
Start, Left and Justify none. Start and End do not follow the paragraph direction, so in a
right-to-left field `Start` still sits at the left edge and `End` at the right. A multi-line field
aligns through the layout and does follow it.

**Applies to**: every `frust::TextInputView` in single-line mode and every design-system field
wrapping one, on every platform.

**Why accepted**: the offset is computed from the box and the text width alone. Reading the
direction needs the field to resolve it before layout, which the single-line path does not do.

**Trigger for removal**: the single-line path resolves the paragraph direction and mirrors Start and
End.

**Evidence**: `TextInputView::text_align` documentation in `crates/frust-widgets/src/textinput.rs`.

### `textinput-keyboard-type-platform-gaps` — a keyboard type is a hint, and the platforms do not all honour every kind

**Observed**: `text_input().keyboard_type(..)` never filters what is typed or pasted. Desktop
ignores it. Signed numeric has no dedicated pad on iOS (numbers and punctuation) or the web
(`inputmode="text"`, since the numeric and decimal pads have no minus key), so those two kinds show
a fuller keyboard. A stock Android keyboard may show one number pad for several numeric types: on
2026-12-01 a Pixel 4a (Android 16) with AOSP LatinIME showed the same pad for Number, Decimal and
Signed decimal. The decimal separator on a pad follows the device locale. Gboard, a
composing-script keyboard and the web leg were not run.

**Applies to**: `ImeState::keyboard_type` on every platform; the signed kinds on iOS and web; the
shared numeric pad on Android keyboards that do so.

**Why accepted**: the platforms expose no wider control over the pad, and the hint is documented as
advisory, so apps validate in `on_change`.

**Trigger for removal**: a platform adds a signed numeric pad, or a keyboard-specific mapping is
added for the stock keyboards that merge pads.

**Evidence**: the Android run recorded in
[gate records](../shells/gate-records-text-and-modal.md); `crates/frust-shell-web/src/ime.rs`
(`keyboard_inputmode`).

### `shortcut-overlay-group-prefix-and-android-gaps` — the iPadOS overlay shows a group as a title prefix, and Android's helper skips some keys

**Observed**: UIKit lists a responder's key commands flat, so a hint's group reaches the iPadOS
hold-Command overlay as a `Group: Label` title prefix, not as an overlay section. Android's
`KeyboardShortcutInfo` takes a key code or one `char`, so `F13` to `F24` and a character key that is
not exactly one UTF-16 code unit (a surrogate pair, a multi-character cluster) have no entry in the
Android shortcut helper. `Insert` and `F13` to `F24` have no UIKit input and are skipped on iOS.

**Applies to**: registered shortcuts on iPadOS and Android.

**Why accepted**: both are limits of the platform's list API; the shortcuts themselves still fire.

**Evidence**: `crates/frust-shell-common/src/shortcut_publish.rs` module docs;
`FrustViewController.swift` (key-command grouping comment).

### `focus-holder-epoch-ancestor-claim-blind` — a focusable parent that is itself an editor taking focus from a child field does not restart input

**Observed**: `focus_holder_epoch` moves when a different widget takes the session through a
pointer claim, Tab traversal, a focus handle or a focus return. An enclosing widget that is itself
an editor and claims focus from a child field does not advance it, so the shells do not restart
the IME input or reseed the iOS mirror on that move.

**Applies to**: a focusable ancestor that publishes its own IME state, on iOS and Android.

**Why accepted**: counting an ancestor's claim as a holder change was built and reverted; no app
nests editors that way today.

**Evidence**: `crates/frust-core/src/app/session.rs` (`focus_holder_epoch`) and the
`focus_holder_epoch_*` tests in `crates/frust-core/src/app/tests/focus_ime.rs`.

### `dialog-chrome-press-strands-field-keys` — after a press on a dialog's or sheet's own chrome, the field inside keeps its keyboard but typed keys no longer reach it

**Observed**: a Glyph `dialog` and a Material bottom `sheet` re-claim focus on every pointer `Down` anywhere in them (`ctx.request_focus()`), so the root never reads a chrome press as a blur. When that claim comes from the live focus chain (a press on an action, the handle or the scrim of a pushed page), the root keeps the field's published `ImeState` and does not advance `focus_holder_epoch` (`commit_pointer`, `resolve_focus_session` in `crates/frust-core/src/app/dispatch.rs`), so the soft keyboard and the IME surface stay up. The claim restamps the focus session for the dialog or sheet only: the field's pod link is stranded, still flagged but no longer live (`holds_live_focus()` is false). Key and IME events are focus-routed and reach only a pod that holds live focus, so a typed character goes to the dialog or sheet page, which ignores it (the Glyph dialog and the Material sheet route everything but Escape to a content slot that no longer holds the link), and not to the field. It lasts until the field is tapped again. A Glyph dialog's press on dead panel space (padding, title, gaps) is different: it ends the session and the keyboard retracts. Read from the code and its headless tests; no device observation.

**Applies to**: a text field in the content of a `frust_glyph::dialog` or a `frust_material` bottom sheet, after a press on the host's chrome; the code shows it wherever the shell publishes the field's `ImeState` and routes key and IME events through the focus path (the soft keyboard stays up on Android, iOS and web, and a hardware keyboard's keys are misrouted the same way on every platform). Other hosts that re-claim focus on every `Down` (`frust_glyph::sheet` and `side_sheet`, the Cupertino `alert_dialog` and `action_sheet`) were not traced.

**Workaround**: tap the field again before typing; a dead-space press in a Glyph dialog ends the session and the keyboard instead.

**Why accepted**: the re-claim keeps a chrome press from blurring the session (see `focus-holder-epoch-ancestor-claim-blind`: counting an ancestor's claim as a holder change was built and reverted, and a dialog's own chrome relies on the present rule), and the field's input surface was kept deliberately so an action tap does not retract the keyboard.

**Trigger for removal**: a chrome press hands the key route back to the field it took the session from, or retracts the keyboard.

**Evidence**: (2026-12-16) `plugins/glyph/src/dialog.rs` (`event`; tests `a_chrome_press_on_a_dialog_page_keeps_the_field_surface_and_holder`, `dropping_a_field_the_dialog_took_the_session_from_releases_nothing`, which asserts the stranded link); `plugins/material/src/sheet.rs` (`event`, tests `a_second_down_on_chrome_keeps_the_root_focus_session`, `a_handle_press_on_a_sheet_page_keeps_the_field_surface_and_holder`); `crates/frust-core/src/app/dispatch.rs` (`commit_pointer`, `resolve_focus_session`); `crates/frust-core/src/widget.rs` (`ChildPod::holds_live_focus`).

### `ime-ios-password-autofill-one-time-code` — on iOS, `password_autofill(false)` marks a secret field as a one-time code, the only mapping found to remove the Passwords button

**Observed**: iOS shows its QuickType Passwords button on every secure text field, whatever
the content type, and a plain `nil` content type does not remove it. With `password_autofill`
off, `FrustViewController.swift`'s `applyImeHints` therefore sets `.oneTimeCode` on a secret
field. On an iPhone 13 mini (iOS 27.3, 2026-12-15) the button was then gone from the masked
field and from the next plain field focused after it; the keyboard stayed the letter layout,
typing stayed masked, and no strong-password offer appeared. Apple documents no supported
way to suppress the button, and nothing documents this mapping as one.

**Applies to**: `text_input(..).obscured(true)` and the beUI `input(..).password(true)` with
`password_autofill(false)`, on iOS. Not tested: iOS offering a code from an incoming message
on such a field, and whether a focus change into it blinks the keyboard.

**Why accepted**: the field must stay secure; the alternatives (no content type, or a
non-secure field) either keep the button or give up secure entry.

**Workaround**: leave `password_autofill` on for a real account password, so the password
manager offers and saves it normally.

**Evidence**: `crates/frust-shell-ios/platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustViewController.swift`
`applyImeHints`, pinned by `crates/frust-shell-ios/tests/swift_contract.rs`; row 3 of the
Frust parts iPhone re-check in `examples/native-widgets-demo/README.md`.

### `textinput-no-undo-no-context-menu` — a text field has no undo or redo, and the baseline widget set has no context menu

**Observed**: `TextInput` keeps no edit history, so Ctrl+Z and Ctrl+Shift+Z do nothing and an edit
made by handwriting or autocorrect cannot be undone. `frust-widgets` has no context-menu widget: a
secondary click on a field opens the selection toolbar, and other content gets a menu only from a
catalog that has one (`context_menu` in `frust-shadcn` and `frust-beui`).

**Applies to**: every platform; most visible with a hardware keyboard and mouse.

**Workaround**: keep the previous values in app state and bind the chord with `shortcuts(..)`.

**Why accepted**: not built.

**Evidence**: `crates/frust-widgets/src/textinput.rs`; `docs/standards/interaction-events.md`;
`plugins/shadcn/src/components/context_menu.rs`, `plugins/beui/src/components/context_menu.rs`.

### `stylus-handwriting-android-scope` — stylus handwriting is Android 14+ only, has no gestures, and was tested with a simulated pen

**Observed**: on Android 14+ a stylus stroke that starts on an editable field writes into it. Not
supported: handwriting gestures (scratch out, select, insert, join), because the host cannot map a
point to a text offset; a hover icon; and cursor or bounds data for the keyboard app. The writing
area is the field's layout rectangle grown by 10 dp sideways and 40 dp up and down, as `EditText`'s
is. It is not clipped to a scroll viewport or to content drawn over the field, so a stroke that
starts on a bar covering the focused field can write into it. A stylus that lands after a palm or
finger is treated as touch. Password, read-only and disabled fields take no handwriting. If the
keyboard app starts no session after saying it can, the stroke is lost.

**Applies to**: Android 14+; on older Android and every other platform a stylus is touch input.

**Unmeasured**: a real pen. With a simulated pen, handwriting reached fields with and without focus;
afterwards finger keys typed nothing, in other apps too, until the keyboard app's data was cleared,
so a real-pen check is owed.

**Why accepted**: writing plain text covers the common use; gestures need a point-to-offset query
across the JNI boundary.

**Evidence**: `FrustSurfaceView.kt` (`trackHandwriting`, `withholdStroke`, `strokeStartsInEditor`);
`docs/shells/gate-records.md`, *Android: foldable emulator run 2026-12-26*.

### `textinput-scroll-drag-takes-focus` — a scroll drag that starts on an unfocused text field focuses it and opens the soft keyboard

**Observed**: in a scrolling page with no field focused, put a finger on a text field and drag to
scroll. The page scrolls, but the field keeps focus and the keyboard opens (a downward drag in a
scroll view with `dismiss_keyboard_on_drag` blurs it again); on iOS the field was also seen to end
below the shrunken page body until a key was typed. The cause is that a field takes focus on press,
and the `Cancel` the scroll view sends when it claims the drag releases the field's pointer capture
but keeps that focus.

**Applies to**: text fields inside a scroll view, on touch; observed on Android and iOS.

**Ruling owed** (by the maintainers): on `Cancel`, end the session if this touch press opened it
(text field only; the keyboard may start to appear and then hide), or have touch focus on release
while the mouse stays on press (a core change, with design for long-press, caret placement and
stylus), or leave it.

**Trigger for removal**: a scroll drag from an unfocused field leaves it unfocused and the keyboard
down, or the behaviour is ruled to stay.

**Evidence**: `crates/frust-widgets/src/textinput.rs` (the `PointerPhase::Down` and
`PointerPhase::Cancel` arms); `crates/frust-widgets/src/scroll.rs` (the drag takeover);
`docs/shells/gate-records.md`, *iOS: re-run 2026-11-12 after the keyboard edge, the caret reveal and
the accessibility fix* and *Android: foldable emulator run 2026-12-26*.
