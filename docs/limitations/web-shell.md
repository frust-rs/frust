# Limitations: Web shell

The web shell and desktop pinch input.

### `web-paced-30hz-straddle` — a nominal 30 Hz paced loop actually paces at 20-30 Hz on a 60 Hz display

**Observed** (evidence: `crates/frust-shell-web/src/pacing.rs`; measured in
headed Chrome 151 on the project's Linux GPU rig): a paced request naming a
30 Hz cadence resolves an interval that lands a hair above two 60 Hz refresh
periods, so the achieved cadence alternates between 33.9 ms and 50 ms
frame-to-frame rather than holding a steady ~33.3 ms — a rounding artefact of
composing two browser wake mechanisms (`ControlFlow::WaitUntil` plus
`requestAnimationFrame`), not a lost- or torn-frame defect. See
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md) for the pacing contract this
composes with.

**Accepted because**: every paced frame still lands on a real display
refresh; the straddle is the browser servicing each wake's `request_redraw` on the next
`requestAnimationFrame` tick, and a 30 Hz deadline falls a hair past two 60 Hz ticks. `raf_quantized`
only predicts the pessimistic side of it; nothing in the shell consults it.

**Trigger for removal**: the shell choosing a paced interval that is a whole number of display
refreshes (it cannot know the display's refresh period today), if a future measurement shows the
straddle is visible to users.

### `web-a11y-devtools` — the web shell has no accessibility tree and no devtools loopback

**Observed** (evidence: `crates/frust-shell-web/src/app_handler.rs`'s
`push_semantics`/`pump_devtools`): AccessKit ships no web adapter, so the
semantics pass publishes nothing — a canvas app needs its whole tree
mirrored into real DOM/ARIA elements to be readable by a screen reader at
all, and no browser AccessKit backend exists to do that (a canvas-wide gap
across the industry — every canvas-rendered web framework hits the same
wall, not a frust-specific omission); and the in-app devtools service is a
loopback TCP listener a `wasm32` build has no sockets for, so
`frust-shell-web` forwards no `devtools` cargo feature at all
(`crates/frust/Cargo.toml`'s `devtools` feature list omits it).

**Accepted because**: each gap is a documented no-op with a stated call
site for the eventual real implementation, not a silent absence — see
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md).

**Trigger for removal**: a DOM/ARIA semantics mirror, and a WebSocket-based
devtools transport, each its own future change.

### `web-ime-residual-gaps` — the web IME bridge ships, but gaps remain

**Observed** (evidence: `crates/frust-shell-web/src/ime.rs`'s module doc, "Cases deliberately not
handled" and "A cut may not delete text it never wrote out";
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s Web IME bridge): the hidden-`<input>` overlay
bridge turns real browser composition (CJK marked text, dead keys, mobile autocorrect) into
`ImeEvent::Compose`/`Commit` and carries the DOM `copy`/`cut`/`paste` route. Four gaps remain:

1. **A soft keyboard's Backspace is lost.** It arrives unnamed like the letters, but the overlay
   element is emptied on every frame no composition owns, so the deletion finds nothing to delete
   and the browser raises no `input` for it. A hardware Backspace, and every deletion inside a
   composition, still work.
2. **The mobile visual-viewport jump is not followed.** The overlay is placed in layout-viewport
   coordinates, so when the browser shifts the visual viewport for its soft keyboard, the overlay
   drifts from the focused field until the next reposition.
3. **A `Password` field may get no composition.** A `type="password"` element may receive no input
   method at all (many browsers and keyboards switch secure entry to a plain layout), so a secret
   field takes text through the key path and the `input` signal only. A hint that moves under a
   focused field also replaces the element from the frame loop, outside a gesture, so a mobile soft
   keyboard may close until the next tap.
4. **One cut can destroy text it wrote nowhere.** An engine that raises no `cut` for the overlay's
   collapsed selection (one with no `beforecut` to claim the verb with) *and* withholds
   `navigator.clipboard` (a page that is not a secure context) leaves no route after the widget has
   already deleted.

**Accepted because**: the `inputmode` chosen per keyboard type (2026-12-01) was not run in a live
browser either. Real CJK/IME composition has not been driven through a live browser, so the
composition, commit and cancel contract rests on the bridge's own tests rather than a live run;
none of these gaps blocks ordinary text entry. (1) blocks only deletion from a soft keyboard. (4) needs three
conditions at once, and a page served over plain `http` has already lost the async clipboard for
every other purpose.

**Trigger for removal**: a sentinel character kept in the element for a deletion to consume (1),
`visualViewport` offsets threaded through the shell's coordinate conversion (2), and a delete
deferred until its write is confirmed (4).

### `web-generic-family-partial-fallback` — `Monospace`, `Serif` and `Emoji` still resolve no glyph on `wasm32`; `SystemUi`/`SansSerif` are covered by a bundled fallback face

**Observed** (evidence: `crates/frust-shell-web/src/fonts.rs`;
`crates/frust-text/src/context.rs`'s `register_generic_fallback`, re-exported
from `lib.rs`): a browser exposes no font files and no
installed-family list, so the web oracle backend (`oracle/web.rs`) never answers a
question and a generic `FontFamily` slot resolves no glyph on the web tier by
default; only app-registered faces and generic fallbacks answer.
`frust-text` now exposes `register_generic_fallback`, applied by every
`TextContext` through `sync_app_fonts`; `frust-shell-web`'s
`install_default_fonts` calls it once at start-up with a bundled Inter
Variable face (SIL Open Font License 1.1, `crates/frust-shell-web/fonts/`),
mapped to `GenericSlot::SystemUi` and `GenericSlot::SansSerif` only.
`Monospace`, `Serif` and `Emoji` remain unmapped on `wasm32` by design: a
proportional face substituted for `Monospace` would silently regress
`TextInput`/code-display layout, and the crate ships neither a serif nor an
emoji face. An app's own named-family registration still wins over the
fallback, since a named lookup always resolves before a generic one.

**Applies to**: any `frust-shell-web` app relying on the `Monospace`,
`Serif`, or `Emoji` generic family without registering its own face for
it — that text still resolves no glyphs. Every `frust-shell-web` wasm
binary also carries the bundled face's 879,708 bytes (~860 KB) via
`include_bytes!` with no opt-out today, whether or not an app ever uses the
fallback.

**Accepted because**: `SystemUi`/`SansSerif` — the default and by far the
most common generic request — are now fixed at the framework level rather
than left to a per-app workaround; extending the same mechanism to
`Monospace`/`Serif`/`Emoji` needs a bundled face for each (a further
per-binary size cost) or a page-side font-loading seam, neither of which
exists yet.

**Trigger for removal**: a bundled monospace/serif/emoji policy, or a
page-side font-loading seam that lets an app supply those faces without
paying for them in every binary.

### `web-no-plugins-native-widgets-platform-views-v1` — no OS-capability plugin, native-widgets control, or platform view works on the browser tier in v1

**Observed**: a partial index of the browser tier's plugin gaps; a plugin it does not name is not
thereby supported, so read that plugin's README. The shared-preferences, secure-storage,
camera, haptics, iap, database and i18n plugins have no web backend (no `wasm32` implementation in their sources) and
no entry of their own, and
neither the native-widgets control plugin (its platform arms are Android, iOS and macOS only; nothing is built for `wasm32`) nor platform-view
embedding (`crates/frust-shell-web/src/` has no `platform_view` module, unlike every concrete shell
in [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)) works there; a plugin answers a typed
"unsupported" error where it reports one. The plugins with their own web entry are clipboard
(`web-clipboard-unavailable-v1`), file-dialogs (`file-dialogs-web-unsupported`), video-player
(`video-web-windows-linux-unavailable-v1`), device-info (`device-info-web-unsupported`),
photo-library (`photo-library-macos-desktop-folder-only`) and the native-widgets toast
(`native-toast-phones-only`). (2026-09-08)

**Accepted because**: v1's browser tier scope is rendering, input, theme and
resize (see [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s Web tier); a
web backend for a specific plugin is each its own future scope, not a
same-shape port of the mobile/desktop implementation.

**Trigger for removal**: tracked per plugin as each grows a real web
backend, rather than closed as one blanket entry.

### `web-clipboard-unavailable-v1` — `frust-clipboard` has no web backend; every call reports `UnsupportedPlatform`

**Observed** (evidence: `plugins/clipboard/src/lib.rs`'s `set_text`/
`get_text`/`set_text_sensitive`, each `#[cfg]`-arm-selected per target with a
`wasm32`-covering total-cover fallback returning
`Err(ClipboardError::NotAvailable(Unavailability::UnsupportedPlatform))`):
unlike Android/iOS/macOS/Linux/Windows, which each resolve to a real backend
(`ClipboardManager`/`UIPasteboard`/`arboard`), the crate compiles cleanly for
`wasm32-unknown-unknown` but every operation is a typed refusal. The
browser's own clipboard surface (the async Clipboard API,
`navigator.clipboard.readText`/`writeText`) is a **secure-context** API
gated behind a user gesture and, for reads, a permission prompt — a
materially different contract from every other platform's synchronous
plugin call, which this crate has not yet been reshaped to accommodate.

**The framework's own text fields are not affected.** Copy, cut and paste
inside a `frust::TextInputView` on the browser tier do not go through
this plugin at all: they ride the web shell's DOM route on the same
hidden `<input>` overlay [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md)'s
Web IME bridge describes — a `paste` event carries its own text, and
`copy`/`cut` write through `clipboardData.setData` inside the gesture,
with `navigator.clipboard` only as the fallback. What this entry
describes is the *plugin* API an app calls directly. (2026-09-12)

**Accepted because**: a typed `NotAvailable` refusal is the same shape the
crate already uses for any unsupported platform (see `set_text`'s "Total-cover
fallback" comment) — a caller already has to handle it, and no app-visible
crash or silent no-op results.

**Trigger for removal**: a `wasm32` backend built on the async Clipboard API,
which will also need `ClipboardError`'s synchronous return type reshaped to
carry the API's own asynchrony and permission-prompt outcomes. Note what it
would *not* close: the shell's DOM route already serves the framework's own
fields, so this is about an app calling `frust_clipboard` directly, and any
such backend inherits the gates `web-toolbar-paste-permission-gated`
records.

### `web-toolbar-paste-permission-gated` — a toolbar paste on the web is permission-gated and may silently drop

**Observed** (evidence: `crates/frust-shell-web/src/app_handler.rs`'s
`read_clipboard_text` and `navigator_clipboard`): a paste the *tree* asks
for — the selection toolbar's Paste item, or any `EventCtx::request_paste`
— cannot ride the DOM `paste` event, which only a keystroke raises. The
shell answers it with `navigator.clipboard.readText()` instead, and that
call is permission-gated where the keyboard's own paste is not: the browser
may prompt (Safari shows its Paste callout) or refuse a read it cannot tie
to a gesture. A refusal is one dropped paste, logged and never retried. On a page that is not a secure context (`http://` other than
`localhost`) `navigator.clipboard` is undefined outright, so a toolbar
paste and an app-driven copy no-op for the whole run — a keyboard paste is
unaffected there, since the `paste` event carries its own text.
(2026-09-12)

**Accepted because**: the async Clipboard API is the only route to a read no
DOM event will deliver, and its permission model is the browser's rather
than ours. The failure is a dropped paste with a console warning, never a
partial or wrong insertion, and the keyboard route the same field offers is
not gated at all.

**Trigger for removal**: nothing in frust closes it — the gate belongs to
the browser.

### `web-pen-is-the-mouse` — a pen on the web is the mouse, with no pressure

**Observed**: the pinned winit sends only `pointerType` `"touch"` as a touch event, so a pen takes the mouse path: a widget reads `PointerTool::Mouse`, and its pressure is not read. A `pointercancel` is forwarded for touch only, so a cancelled pen press sends no `Cancel`.

**Applies to**: the web shell.

**Why accepted**: the shell takes its pointer input from winit.

**Trigger for removal**: winit or the shell reads `pointerType` and pressure.

**Evidence**: winit 0.30.13's `web_sys/pointer.rs`; `crates/frust-shell-web/src/app_handler.rs`. From source, not run with a pen.
