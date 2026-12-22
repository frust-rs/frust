# Browser Manual Gate

The person-driven browser checklist for `frust-shell-web` against the web gallery: pointer, theme,
resize, IME, clipboard and soft-keyboard legs.

Owning crates: `frust-shell-web`

Read when: changing `frust-shell-web` input, IME overlay, clipboard or renderer bring-up, or
preparing a browser gate run.

## Browser manual gate (web)

A gate for `crates/frust-shell-web`, run against `examples/web-gallery` per its own README's
Build/Serve sections (`cargo build --release --target wasm32-unknown-unknown`, then
`wasm-bindgen --target web ...` and `wasm-opt -O` with the named feature list, served by anything
that sends `.wasm` as `application/wasm`) — the README has the full recipe, including the feature
flags (never `--all-features`, which on binaryen 131+ emits an import kind browsers refuse) and the
ship-the-optimized-artifact copy step; do not restate it here. No automated pixel gate exists for
this surface — a person must look.

**Where this gate actually stands:** it has been run on Safari only, and only partway through the
list. The Chrome legs are unconfirmed, and Firefox is not installed on the development machine, so
its legs cannot be run there at all. Treat every unticked box below as unobserved rather than as
passing-by-analogy with a browser that was checked. Check:

- [ ] Chrome, default (WebGPU): pointer, wheel, touch-drag scroll, and keyboard text entry (typing
  into the index page's filter field) all reach the app; theme flips live with the app already
  running and no reload; resize and DPR 2 track live and stay pixel-correct; the index page's
  ticking counter advances with zero pointer/keyboard events (proves a signal write alone drives the
  repaint, not a poll loop).
- [ ] Chrome, forced to WebGL2 (`?arm=webgl` — Chrome's `--disable-features=WebGPU` flag
  does **not** reach this fallback on this stack, since `requestAdapter` fails outright instead of
  falling through to GL, so the query param is the only way; per the README's own record of that
  finding): shapes, layout, backgrounds, theme colours, text, gradients, blur and layers all stay
  pixel-correct — the atlas texture states `D2Array` as its `texture_binding_view_dimension` (wgpu's
  GLES backend picks the GL texture target from it) so glyphs render instead of painting as solid
  opaque boxes; a regression here means that stated dimension was lost.
- [ ] Safari 26 and Firefox on Windows/macOS (WebGPU): same checks as the Chrome/WebGPU row above.
  Firefox on Linux (its own WebGL2 fallback): same checks as the Chrome/WebGL2 row.
- [ ] IME baseline: focus the gallery search box, type ASCII, compose Japanese `nihongo` → にほんご →
  日本語 (Enter commits once, Escape cancels); blurring the field removes `#frust-ime-overlay` from the
  DOM.
- [ ] Safari predictive commit: compose CJK text and let Safari's predictive text commit it instead
  of Enter — expect exactly one commit and no lost or duplicated text (exercises the compose latch's
  empty-`compositionend` grace window, `PendingEmptyEnd`).
- [ ] Password field: focus a field publishing `ImeHints::SECRET` (an obscured `TextInput`)
  — expect the overlay element to be `type="password"` and the on-screen keyboard to offer no
  suggestions; note whether CJK composition is available on it at all (it may not be — see
  [LIMITATIONS.md](../LIMITATIONS.md) `web-ime-residual-gaps`). Then land focus on it by a signal
  rather than a tap (a button that focuses the field) — expect the element to be replaced by a
  `type="password"` one on the next frame, still focused.
- [ ] Clipboard, keyboard route: select text in the gallery's filter field, `Ctrl`/`Cmd`+`C`, and
  paste into another app — the text arrives exactly once. Then copy in that app and `Ctrl`/`Cmd`+`V`
  back into the field: exactly one insertion, and the `v` itself never typed (a paste gesture is
  withheld from the canvas re-dispatch; a copy/cut gesture keeps its key path and hands its text to
  the DOM callback instead). `Ctrl`/`Cmd`+`X` must never delete text it did not write out — after a
  cut, the removed text is on the host clipboard.
- [ ] Clipboard, no-DOM-event route: copy through the field's own selection toolbar, a gesture no
  `copy` event follows — the write goes out through `navigator.clipboard.writeText`, which is
  undefined outside a secure context, so serve over `localhost`/`https` for this leg and expect a
  plain-`http://` origin to refuse the copy rather than lose it silently.
- [ ] Clipboard, obscured field: with a field publishing `ImeHints::SECRET` focused, copy
  and cut must leave the host clipboard untouched — the field refuses the verb, and the DOM callback
  refuses to derive a write of its own from a secret field, so neither the real text nor whatever
  the overlay element happens to hold can reach the clipboard.
- [ ] Android Chrome soft keyboard: with no hardware keyboard attached, type on the soft keyboard —
  expect each letter exactly once, never doubled (the `Unidentified`-keystroke carry through the
  `input` path); then press its Backspace — expect no deletion, which is the recorded gap; a
  deletion that does land is evidence to note against that gap.
