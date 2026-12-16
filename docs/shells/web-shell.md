# Web Shell

The browser host: inline frame executor, paced wake, touch tracking, the hidden-input IME bridge and
the host signals with no browser counterpart.

Owning crates: `frust-shell-web`

Read when: changing `frust-shell-web` (frame executor, pacing, input, IME overlay, logging) or the
browser gate vehicle.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-shell-web::app_handler` | Winit-generic host-signal translation ported from `frust-shell-desktop` (input mapping, the reactive-owner event wrap, theme delivery, window-metrics publish) plus, gated to `wasm32`, the `browser_loop` submodule owning the canvas-bound event loop and frame turn (`spawn_app`/`run_app`) |
| `frust-shell-web::pacing` | Pure paced-wake decision logic composing the browser's two wake mechanisms (`requestAnimationFrame` redraws, `ControlFlow::WaitUntil` deadlines) |
| `frust-shell-web::render` | The single-thread inline frame executor (`WebFrameExecutor`) over the wgpu surface: swapchain reconciliation, encode/acquire/submit, and the cold-page adapter-retry bring-up |
| `frust-shell-web::input` | `TouchTracker` — maps every winit touch `id` to a per-sequence slot and emits `InputEvent::PointerContact` for each contact, the mobile shells' multi-contact model; the one input mapping with no `frust-shell-desktop` twin |
| `frust-shell-web::ime` | The hidden-`<input>` overlay bridging real browser composition into `ImeEvent::Compose`/`Commit`, and the canvas re-dispatch that keeps plain typing on winit's existing key path — see Cross-cutting host signals below |
| `frust-shell-web::fonts` | `install_default_fonts` registers the bundled Inter variable face as the `SystemUi`/`SansSerif` generic fallback, because the system-font backend has no generic-family map on `wasm32`; `Monospace`, `Serif` and `Emoji` stay unmapped |
| `frust-shell-web::logging` | Routes the `log` facade to the browser console (`console_log`/`console_error_panic_hook`), idempotent against the facade's own install, plus a `?log=` query-param level knob |

## Data Flow

### Web frame path

The single-thread inline executor (`WebFrameExecutor`, `crates/frust-shell-web/src/render.rs`) —
mirroring the desktop core's `FrameExecutor::Inline` encode→acquire→submit tail — is this
tier's **first-class** path, not a fallback: `wasm32-unknown-unknown` has no OS threads and wgpu's
handle types are not `Send`/`Sync` there. Redraws ride `requestAnimationFrame`; a paced wake rides
winit's `ControlFlow::WaitUntil`, serviced by the browser's Prioritized Task Scheduling API (falling
back to `setTimeout`) rather than a heavily-clamped bare-`setTimeout` chain, every deadline computed
on `web_time::Instant` (`crates/frust-shell-web/src/pacing.rs`), the type winit itself uses there.
The swapchain is reconciled against the canvas's real size every frame, because winit reports
`inner_size` as 0x0 until its `ResizeObserver` has fired. Surface bring-up is `async` out to the
caller (no `pollster::block_on`, which would block the page's one JS thread) and retries a cold
page's `requestAdapter()`, which can spuriously answer `null` (a GPU-process warm-up race). There is
no pipeline-cache I/O: a page has no filesystem, so the renderer starts on an empty cache.

The tier's gate vehicle is the standalone [examples/web-gallery](../../examples/web-gallery)
workspace (`frust::web_app!`: input, theme-follow, resize/DPR, repaint); its README holds the
evidence.

### Cross-cutting host signals

- **Web IME bridge:** winit's web backend never emits `WindowEvent::Ime` (upstream issue 4424 is
  open), so `frust-shell-web::ime` bypasses it with one hidden `<input id="frust-ime-overlay">`
  under `document.body`, opened when the focused widget publishes an active `ImeState` and removed
  when it stops. Its attributes come from the field's `ImeHints` (a secret field gets
  `type="password"`; `autocorrect`, `autocapitalize` and `spellcheck` are always off); a hint that
  moves rebuilds the element, since a browser reads `type` only when it first classifies one.
  The `inputmode` is `none` when the soft keyboard is suppressed, else numeric, decimal, tel, email
  or url by `KeyboardType`; the two signed kinds use `text`, since the numeric and decimal pads
  have no minus key. A plain text field gets `inputmode="text"` only when its hints refuse
  suggestions. A secret field also gets `autocomplete="new-password"`, and the keyboard type changes
  neither `type` nor `autocomplete`.
  Composition is an explicit three-state session, because an *empty*
  `compositionend` is not reliably a cancel: the preedit is held one signal longer and resolved as a
  commit when an `input` follows, as a clear otherwise. winit's key listeners stay on the canvas, so
  the overlay re-dispatches each plain keystroke there — except an `Unidentified` `keydown` (a
  mobile soft keyboard), whose edit is taken from the `input` behind it. A soft keyboard's Backspace
  is the known gap. The same element is the page's clipboard surface. Device-unverified — see
  [LIMITATIONS.md](../LIMITATIONS.md) `web-ime-residual-gaps`.
- **Web host signals with no browser counterpart:** accessibility (AccessKit ships no web adapter)
  and the in-app devtools UI-thread hop (a `wasm32` build has no sockets, so `frust-shell-web`
  forwards no `devtools` feature) are each a documented no-op (`push_semantics`/`pump_devtools` in
  `crates/frust-shell-web/src/app_handler.rs`). See [LIMITATIONS.md](../LIMITATIONS.md)
  `web-a11y-devtools`.
