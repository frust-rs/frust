# Text Input: Selection, Clipboard and the Field Contract

The `TextInput` selection gestures, clipboard verbs, selection toolbar, read-only mode and callback
contract.

Owning crates: `frust-widgets`

Read when: changing `TextInput`, the selection toolbar, edit-command handling, composition or
Enter/submit behaviour.

## Text Selection and the Clipboard

Four gestures reach a `TextInput`'s selection and only two raise the toolbar: a **stationary
long-press** selects the word under the press and opens the bar (the only one a touch-only device
has); a **double-tap** selects the word and deliberately opens nothing, since a bar over a word the
user is about to type over is in the way; a **tap inside an existing selection** keeps it and
toggles the bar on the release, so a drag starting inside a selection is still an ordinary caret
drag; a **secondary press** claims focus, moves no caret and toggles the bar (only a mouse or
trackpad sends it: on desktop, and on Android and iOS; a finger never does). Everything else puts
the bar away: any text change, a blur or focus release, a scroll, Escape, any primary `Down`, and
any applied verb. `Cancel` is the one exception, touching neither selection nor bar, per the
never-mutate-on-cancel convention.

The verbs arrive two ways and converge on one handler. A shell dispatches an
`InputEvent::EditCommand` (a platform edit menu, a hardware clipboard key, a chord it decoded
itself); or the widget decodes a chord from a plain `Key` — `ctrl` **or** `meta` plus
`c`/`x`/`v`/`a`, case-insensitively, uniform across desktop platforms, plus the legacy spellings
(`Copy`/`Cut`/`Paste` named keys, `Ctrl+Insert`, `Shift+Insert`, `Shift+Delete`). `alt` is never a
chord modifier, and any other chorded character is consumed rather than typed. Refusals are the
field's own call and still count as *handled*: an obscured field copies and cuts nothing (neither
the buffer nor its bullet mirror), a collapsed selection makes copy and cut no-ops, a paste
sanitised down to nothing inserts nothing, and a disabled field never holds focus, so never sees a
verb (a read-only one does, see *Read-only Text Fields*). Nothing here touches a host clipboard —
see CORE_ARCHITECTURE.md for the write/request slots the shell drains.

The bar itself is somebody else's widget: the field hosts an `OverlaySlot` and fills it from the
process-wide selection-toolbar builder, so `frust-widgets` never names the view that floats and no
builder installed means no bar at all. The pod is mounted and dropped in `rebuild` (the only pass
carrying a `BuildCtx`) and only when the enabled verb set changes, then placed in `paint` against
the selection's bounding box, or the caret rect when collapsed. Under the `Native` policy the field
floats nothing and only publishes its request. `selection_toolbar()` is the baseline view that
builder yields by default: a pill of text buttons for the enabled verbs (fire-on-up-inside),
cut/copy/select-all riding `EventCtx::dispatch_edit_command` and paste `EventCtx::request_paste`,
since only a shell may read the host clipboard. Its labels are English-only on purpose: an app or
design system replaces the whole view through `set_selection_toolbar_builder` (or the cooperative
set-if-unset install), where localisation belongs.

While the bar is shown its buttons (one per enabled verb) are published as siblings right after the
field's node, at the bar's painted rect. The same verbs are also published on the field's **own**
node as accesskit custom actions, which work while the bar is closed and from a rotor; both lists
come from the same predicates. The field answers the custom actions: the root routes a custom action
and its id to the field as `InputEvent::Semantics` (`SemanticsAction::custom_action_id`), which
lands as the same `EditCommand` (Paste through `request_paste`), re-checking that the verb is still
enabled. Only Android surfaces them to a screen reader
(`a11y-custom-actions-not-exposed-ios-desktop`). The selection range is not published either —
accesskit models one as positions into `Role::TextRun` nodes, and this field contributes a single
leaf carrying its text as a plain value.

## Field Chrome

Three builder setters on `text_input` restyle the box without a theme. `.background(color)` replaces
the fill (never dimmed by `enabled(false)`, though content and border still dim; a translucent or
transparent colour is honoured, the border then painting as a ring around it);
`.border_color(color)` replaces the *unfocused* border only, the focused border staying the accent
and a disabled field dimming the override; `.chromeless()` paints no fill or border while text,
selection, caret and placeholder paint as before, and the box model (padding, border width) is
unchanged, so toggling it never moves the text. Chromeless also removes the accent focus ring, so
the app must draw its own focus cue; the other two setters are ignored while it is set.

`.caret_color(color)` and `.selection_color(color)` replace one field's caret and selection
highlight, which otherwise come from the theme's primary colour. Use them where that colour would
not show, such as on a light field in a dark theme. The selection colour is used as given, so choose
its alpha: the highlight paints behind the text. A disabled field dims both. The focused border
still takes the theme's accent.

`.text_size(px)` sets only the size of the typed text and the placeholder. Ink and family resolve as
they would without the call (the theme's `on_surface` unless a `text_style` sets a colour; the
declared or themed family), the size follows the theme's text scale, and it wins over a `text_style`
size in either call order. A non-finite or non-positive value is ignored.

## Read-only Text Fields

`TextInput::read_only(true)` makes a field uneditable without dimming it (the IME hint flags are
separate, see Keyboard Hints below): dimming stays
keyed to `enabled` alone, so a live-styled static mock does not pop to full alpha when it goes live.
Focus and mutation answer separate questions: a read-only field is still **focusable and copyable**
(visible text is text a user can select). It takes focus on a press, drag-selects, long-presses to a
toolbar offering copy and select-all, and answers those verbs in full, while it refuses typed
characters, IME composition and commits, and the editing/caret-motion keys; cut and paste are
answered with no effect and no `on_change`, and a paste chord never asks the shell to read the host
clipboard (nor raises iOS's system paste prompt). Escape still ends the session, and its caret is
drawn but does not blink, since a blink advertises an insertion point it does not have. A focused
read-only field publishes `ImeState { active: true, suppress_soft_keyboard: true, .. }` (see
CORE_ARCHITECTURE.md's Key Types). `enabled(false)` remains the stronger claim: it refuses focus
outright regardless of `read_only`.

## Keyboard Type and Alignment

`keyboard_type(KeyboardType)` publishes a soft-keyboard layout hint on the field's `ImeState`
(default `Text`; [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md) Key Types). It is a hint only:
nothing typed or pasted is filtered, so validate in `on_change`. It is independent of `obscured`,
which alone makes the field secret, and Android and iOS keep a numeric secret on a secure
numeric entry. `text_align(TextAlign)` wins over an alignment given in `.text_style(..)`. A
multi-line field aligns each line through the layout. A single-line field offsets its content
origin by the free space in the content box (Center half, End and Right all; Start, Left and
Justify none), and the offset is zero whenever the text is wider than the box, so alignment and
caret scrolling never both apply; the placeholder follows it. Single-line Start and End do not
follow the paragraph direction (`textinput-single-line-align-direction-blind`). A single-line field
given a centred text style, inert before, now centres. The shadcn, Material and beUI fields forward
both builders, and the shadcn textarea forwards `text_align`.

## Keyboard Hints

A field publishes an `ImeHints` on its `ImeState` (default `ImeHints::DEFAULT`, every assistance
on). The setters `autocorrect`, `suggestions`, `keyboard_learning`, `smart_punctuation` and
`autocapitalize` each take a bool and set one flag; `ime_hints(ImeHints)` sets all of them at once.
`obscured(true)` makes the field secret (`ImeHints::SECRET`) and wins over every one of them.
`ime_hints` never makes a field secret: an unobscured field publishes `secret` false whatever the
value passed (a value with `secret` set still turns every assistance flag off), so use
`obscured(true)` for a secret field. What each flag does on each shell is the
table in [appearance-and-text-input.md](../shells/appearance-and-text-input.md). A field for exact
entry:

```rust
text_input(&state.code, |state, text| state.code = text)
    .placeholder("Code")
    .ime_hints(ImeHints::EXACT)
```

`ImeHints` is non-exhaustive and is built from a preset with the `with_*` methods, for example
`ImeHints::EXACT.with_smart_punctuation(true)`.

`password_autofill(false)` marks an obscured field as a masked value that is not an account
password (an API key, a token): masking, secure entry and every other secret behaviour stay, and
only the platform's password-manager treatment is dropped. It is the one flag a secret field keeps
from the setters, and it means nothing on a field that is not obscured. It is a hint the platform
may ignore. iOS drops the password text content type; web keeps `autocomplete=new-password` and
adds the `data-1p-ignore` and `data-lpignore` opt-outs that common password-manager extensions
honour (an extension that ignores them can still offer to fill); Android and desktop have nothing
to change. The beUI input forwards the same setter.

## Hardware Keys on Android and iOS

Both mobile shells offer every hardware key to the tree before the platform text system (see
[hardware-keyboard.md](../shells/hardware-keyboard.md)); `EventCtx::platform_text_input()` names the
host (`None` on desktop, web and in tests, where the field types, deletes and edits itself). On
Android and iOS a focused `text_input` **leaves** these presses to the platform
(`EventCtx::leave_key_to_platform`), so no ancestor handler, shortcut, menu item or focus traversal
sees them, the press and its release stay unhandled, and the platform types or edits:

- A character with neither Ctrl nor Meta, Shift and Alt included (the platform types the layout's
  character).
- Backspace and Delete under any modifiers.
- The edit chords: Ctrl+C/X/V/A on Android, Command+C/X/V/A with no other modifier on iOS.
- iOS only: the arrows, Home, End, PageUp and PageDown under any modifiers (UIKit moves the caret).
  On Android the field moves the caret itself.
- Every key, whatever it is, while a composition is live.

Outside a composition the field handles hardware Enter itself at the first offer (submit, or a
newline in a multi-line field per `submit_on_enter`), so a platform fallback never submits it
again. While a composition is live the field leaves every key to the platform, Enter included. On
Android an Enter the keyboard app does not consume then ends the composition, keeping its text,
and submits (or inserts a newline in a multi-line field). Outside a composition Tab, Escape, Insert
and the function keys are never the platform's here. An `on_key` hook that returns `Handled` wins
over all of the above.

## Text Field Contract

- **Composition and submit.** While an editor-owned preedit is live, Enter confirms the IME
  candidate: no `on_submit`, no newline. A composing range the platform keyboard owns (Android, iOS)
  leaves Enter to the platform like every other key (Hardware Keys on Android and iOS gives what
  follows). `on_composing_change(state, bool)` reports each transition once: `true` before the
  `on_change` of the first preedit update, `false` after the `on_change` of the text that ended it
  (a desktop empty preedit followed by the commit counts as one ending). A cancelled composition
  reports `false` with the next event the field handles; a callback replaced
  mid-composition reports nothing, and teardown reports `false` (composing, then focus) for each
  that had reported `true`. `TextEditor::is_composing` is the underlying read.
- **Single line.** Both modes clip selection, text, placeholder and caret to the inner box and
  report it through `InspectDetail::Clip`, so a single-line field always records a clip. A
  single-line field scrolls horizontally by a retained offset that keeps the caret in view,
  committed after each edit, event and layout; the placeholder is clipped, not ellipsized.
- **Placeholder.** Painted whenever the field is empty, focused or not; the first preedit character
  removes it. `placeholder_while_focused(false)` hides it while focused, and
  `placeholder_color(Color)` overrides the themed colour (dimmed when disabled).
- **Key hook.** `on_key(|state, key| -> KeyEventResult)` sees each press and auto-repeat before the
  field's own key handling, never a release, IME event or edit command, and not during a live
  preedit; a redraw follows every call. `Ignored` leaves the key to the field, `Handled` consumes
  it, `SkipRemainingHandlers` declines it to CORE's declined-key chain (both leave text, caret and
  focus).
- **Focus setters.** `focus_handle(FocusHandle)`, `autofocus(bool)` (once, on first paint) and
  `on_focus_change` ride CORE's programmatic-focus path; the beUI, shadcn and Material fields
  forward these setters, `on_composing_change` and `on_key`, and Material's `SearchView` has them
  too, its full-screen header field autofocusing unless `autofocus(false)`.
