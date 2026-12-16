# Focus and IME Lifecycle

The focus session, its epoch identity, structural-rebuild loss, programmatic focus handles and
focus-keeping presses.

Owning crates: `frust-core`

Read when: changing `focus_active`, `ime_state`, `FocusHandle`, `keep_focus`, or the focus-orphan
flag.

## Focus/IME Lifecycle

`RenderRoot` caches only two focus-adjacent values — `focus_active` (root-level mirror of "some
widget holds focus") and `ime_state` (the last-published IME surface) — and they are always either
both cleared or paired into one **active** session; there is no at-rest inactive surface. A widget
publishing an *inactive* IME surface therefore reads as a full session release, not a value update:
one primitive clears `focus_active` and `ime_state` together, exactly like an outside-tap blur or an
explicit `EventCtx::release_focus`. A press that moves focus to a pod publishing no `ImeState`
clears the surface at event time (`commit_pointer`); a press no widget took focus on blurs at its
`Up`, only if it was a tap (within slop of its `Down`, one contact, not cancelled), so a drag keeps
the keyboard up. `PaintCtx::focused_caret()` reads the stored caret.

A monotonic `focus_ime_generation` counter bumps exactly once per release (a paired clear counts as
one edge, not two) and once per focus/IME change otherwise. `RenderRoot::focus_ime_generation()`
(exposed to shells via `AppTree::focus_ime_generation`) is what the mobile frame gate caches and
diffs each tick to derive `FrameInputs::focus_or_ime_changed` (see SHELLS_ARCHITECTURE.md) — a
same-value republish, such as the paint pass re-publishing an unchanged surface every frame a field
stays focused, never moves it.

**A session has an identity, not just a flag.** `RenderRoot` carries a `focus_epoch` — focus's
analog of the hover epoch below — and a `ChildPod` stamps it beside the link it records
(`ChildPod::set_focused`), so a link names *which* session it belongs to. A dispatch stamps claims
with a candidate epoch ahead of the live one, committed only by an honoured claim, so every older
link strands by arithmetic: `ChildPod::holds_live_focus` is the falsifiable read every routing
decision takes, while the raw `is_focused` flag survives for a paint-time cull exemption or a
container's own sweep. Arithmetic rather than a sweep is what makes it work off-tree: a pod floated
through the Overlay Portal is reachable by no container's blur sweep. The paint seed is composed the
same way per link: `paint_child` ANDs the pod's own flag, its stamp against the live epoch, and the
ancestor chain.

A structural rebuild that tears down, type-swaps, or clears the `focused` flag of a pod holding the
recorded focus path — *on the live focus chain* — runs inside a state-free view diff with no
`RenderRoot` handle to release the session itself. Liveness is tracked through the rebuild pass by a
`BuildCtx` effective-focus AND-chain (`has_focus`/`with_focus_link`), seeded at the root from the
session mirror (`focus_active || ime_state.is_some()`) and ANDed with each pod's live link
(`holds_live_focus`, never the raw flag), so a link the session already stranded marks nothing. A
live loss instead raises a per-thread `mark_focus_orphaned` flag — mirroring
`mark_pending_result_flush` above, including the same idempotent, thread-affine, data-free shape —
and `RenderRoot::rebuild` drains it (`take_focus_orphaned`) after its deferred-callback loop and
releases the session, so the root's cached focus/IME state can never outlive the widget it
described.

**The holder has a generation too.** `focus_holder_epoch` (`RenderRoot::focus_holder_epoch`, on
`AppTree`; never `0`) advances when a widget off the live focus chain takes the session (a session
starting included), when a traversal step, a focus return or a `FocusHandle` request grants another
stop, and when the session ends. It stands still through an edit, a caret tap and a re-claim from
the live focus chain (`focus_epoch`, by contrast, moves on every honoured claim). That re-claim is
the holder's own (a handler that releases focus first makes no re-claim, and the generation moves),
or one by an ancestor of the holder or by the root widget: a dialog or sheet page claims focus on
presses on its own chrome, and the field inside it must keep its input surface and its composition.
Such a claim does change the node that holds focus for assistive technology, so it moves the
semantics generation and not this one
([accessibility-and-introspection.md](accessibility-and-introspection.md)). `focus_holder_epoch`
lets a shell tell a focus move between two editables that publish alike (same text, selection,
content and keyboard type) from a change of the same field's state. **iOS** reads it as the
`focusEpoch` key of the IME JSON (iOS only; the inactive sentinel carries `0`): a change while the
surface stays active discards the composition without pushing it and reseeds the native mirror from
Rust before any edit, with no keyboard resign or become cycle (the content or keyboard type changing
takes that cycle); an unchanged epoch takes the composition-safe reconcile. **Android** reads it
over JNI (`nativeFocusHolderEpoch`) in `pollImeAfterDispatch`: a change with the surface active
drops the composition, forgets the dedup snapshot and restarts the input connection (`restartInput`)
without showing the keyboard, and hides it when the new field suppresses it; the clipboard resolver
stays bound to `focus_epoch`.

**Programmatic focus.** A `FocusHandle` (`focus_handle.rs`, re-exported flat by the facade) records
an intent from app code: `request()` or `release()`, the last call winning, safe from a handler, a
build or before the control mounts. A focusable widget binds it every paint with
`PaintCtx::bind_focus_handle`, so the root learns the stop from the pod that painted it; an unbound
handle is inert and keeps its request. The root grants a request as one traversal pass, at the next
rebuild or event-pass end, and asks for the frame to get there: the grant clears the keyboard flag,
replaces another stop's live session as a structural release and beats an owed focus return.
`release()` ends the session only if its stop holds it, and `is_focused()` is true only for the
holder itself, not a focusable ancestor. **A request is honoured or dropped by where it was made.**
One made in an event handler is judged against the tree that handler's state produces: the pass end
keeps it while the stop is out of reach (outside a trapping modal, disabled), and it is dropped only
if the stop is still unreachable at the first rebuild after a paint, so closing a dialog and
focusing a field in one handler works. One made from a timer, an async callback or a
housekeeping-delivered handler is judged at the first rebuild. A request whose field the same
rebuild unbinds stays pending until a field binds the handle again.

**Focus-change notice.** When a bound handle's state differs from the one the root last saw, the
next rebuild's housekeeping broadcast delivers `EventCtx::focus_changed()` to that stop's widget,
with `has_focus()` read from the live session and `&mut State` in scope; the notice is deferred,
never raised from the grant itself. It reaches only widgets that bound a handle (a handle unbound
while its widget stays mounted gets none), needs every ancestor to forward the broadcast, and is
forwarded into floated overlay surfaces by their owner while `EventCtx::focus_notice_open()`.

**Focus-keeping presses.** `EventCtx::keep_focus()` on a pointer `Down` arms no blur and makes the
root ignore any `request_focus` on that press path, so the holder, its caret and its IME state stay
as they are; call it before forwarding the press, and `press_keeps_focus()` reads it. A field
pressed inside the `keep_focus(child)` view (WIDGETS_ARCHITECTURE.md) while another field holds
focus takes no focus, and the holder itself keeps handling its own presses.

## Key Types

| Type | Purpose |
|------|---------|
| `ImeState` / `ImeHints` / `EditingState` | IME surface state: focus, caret, editing text, `hints` (an `ImeHints`: independent bool flags `secret`, `autocorrect`, `suggestions`, `learning`, `smart_punctuation`, `autocapitalize`, `empty_backspace` and `password_autofill` (default on; only meaningful with `secret`), with presets `DEFAULT`, `SECRET` and `EXACT`; non-exhaustive, built from a preset with the `with_*` methods such as `ImeHints::DEFAULT.with_suggestions(false)`) the shell uses to configure the platform IME; each flag's effect per shell is the table in [appearance-and-text-input.md](../shells/appearance-and-text-input.md), `keyboard_type` (a `KeyboardType`: Text, Number, SignedNumber, Decimal, SignedDecimal, Phone, Email, Url; a non-exhaustive layout hint, never a filter, independent of `hints`, whose `secret` flag alone carries the secret classification; `KeyboardType::number_with_options(signed, decimal)` picks a numeric kind; an exhaustive `ImeState { .. }` literal must name the field), and `suppress_soft_keyboard` (default `false` — a publisher that says nothing behaves exactly as before). A shell that raises an on-screen keyboard must, when this is set, keep the IME surface wired (editing and clipboard routes) while raising none of it. **Residual exposure:** the core publishes the real text even for secret fields; leak-closure depends on shells honouring `hints.secret` and has not yet been device-verified. No shell reads `suppress_soft_keyboard` yet either. `Debug` impl redacts text to prevent accidental logging. |
