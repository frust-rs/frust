# Hover, Cursor and Clipboard Channels

Hover claims and epochs, the cursor request channel and the clipboard write, paste and edit-command
channels.

Owning crates: `frust-core`

Read when: changing `claim_hover`, `set_cursor`, `write_clipboard`, `request_paste`, or
`EditCommand` delivery.

## Hover and Cursor

Hover has no Enter/Leave phase in the core (app code wanting enter and exit callbacks wraps a child
in `mouse_region`, WIDGETS_ARCHITECTURE.md); it is an opt-in claim a widget records from its own
uncaptured `Move` handler (`EventCtx::claim_hover`). `RenderRoot` caches `hover_active` (the hover
analog of `focus_active`) and `hover_epoch` (the identity of the last completed hover pass), and
every `ChildPod` carries a stamp (`hover_epoch()`, no setter) rather than a flag: a claim stamps the
live epoch up the pod chain, and a link counts as hovered only while its stamp matches the live
epoch, ANDed with the chain exactly like focus. `RenderRoot::event` advances the epoch once per
hover pass — an uncaptured `Move` (which may record a claim) or the `Down`/`Up`/`Cancel` that ends a
hover outright — which strands the previous claimant's stamp with no leave event. Two endings have
no hover pass: a structural rebuild dropping the live claimant releases it through the focus-orphan
mark/drain shape (`mark_hover_orphaned`/`take_hover_orphaned`), and a pointer leaving the window
reaches `RenderRoot::pointer_left`, which a shell calls on the platform's cursor-left signal: it
runs no widget code and moves no focus, ends the link (returning `true` so the shell redraws) and
resets the cursor.

What is recorded is a **path**, so `EventCtx::is_hovered`/`PaintCtx::is_hovered` answer "this widget
or a descendant of it holds the link" (CSS `:hover` semantics — an enclosing container reads hovered
while the pointer is over a claiming child; siblings and off-path widgets read `false`). The
paint-time read is authoritative, since a pointer that left a widget never delivers that widget
another event. A consumer's own latched hover flag, redraw-gated on its change, produces the frame
for hover *gain*; the root asks for the frame whenever the previous claimant lost the link (a hover
ending, or handed to another claimant), since the losing widget gets no event to ask with. See
`docs/CODE_STANDARDS.md`'s Interaction Semantics for the consumer contract. For retained pages only
a claimant change bumps the paint epoch (see Data Flow's paint-dirtiness bullet).

The cursor is hover's sibling channel and deliberately not derived from it: `EventCtx::set_cursor`
writes a per-pass, per-thread request that `RenderRoot::event` resolves into the cached `cursor`
field on any pointer `Move` (captured included, so a drag keeps its own shape), last writer wins,
and absence resolves to `CursorIcon::Default`. Every other pass leaves `cursor` standing;
`pointer_left` resets it to `Default` unless a captured drag holds the pointer. The request slot is
bracketed per pass by the shared `RequestPass` guard, so a dispatch that re-enters
`RenderRoot::event` resolves its own nested pass and hands the slot back to the enclosing one
intact. A shell reads the resolved cursor via `RenderRoot::cursor()` — see
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md) for the desktop and web apply paths.

The clipboard write and the paste request are the cursor's siblings in that same guard — one bracket
over every pass-scoped request channel, opened and closed per dispatch. `EventCtx::write_clipboard`
answers a `Copy`/`Cut` by putting the text in a last-writer-wins slot; `EventCtx::request_paste`
raises a data-free flag, since two widgets asking in one pass still owe exactly one host read. Both
resolve at the root and a shell drains them after every dispatch
(`RenderRoot::take_clipboard_write`/`take_paste_request`) — **destructive**, where `cursor()` is a
standing level, so a caller that drains and drops loses the edge. A paste is answered with a *new*
focus-routed `EditCommand::Paste(text)` dispatch rather than a return value, since the host read may
be asynchronous. That dispatch carries no identity of its own: focus routing hands it to whatever
field holds focus *at delivery*. An asynchronous read therefore binds its answer to the session that
asked, snapshotting `RenderRoot::focus_epoch` (a shell's `AppTree::focus_epoch`) at the request and
dropping an answer whose epoch no longer matches — never `focus_ime_generation`, which an edit or a
caret move inside one session also moves; a synchronous read needs no guard. See
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md) for which tier reads which way. A third channel
is a FIFO rather than a slot — `EventCtx::dispatch_edit_command`/`take_edit_commands`, pass-scoped,
order-preserving, and dropped rather than carried if nobody drains it (a stale `Cut` applied two
gestures later would destroy text). It exists because a floated toolbar and the field it acts on
have no container path between them (see Overlay Portal).

## Key Types

| Type | Purpose |
|------|---------|
| `EditCommand` | The four clipboard/selection verbs a shell or a floated toolbar hands the focused editable: `Copy`/`Cut` carry nothing (the widget owns the selection and answers into the clipboard slot), `Paste(text)` carries text already read by the shell, `SelectAll` is pure selection. `Debug` redacts the paste payload |
| `CursorIcon` | Non-exhaustive pointer-shape request vocabulary of fourteen shapes (`Default`/`Pointer`/`Text`/`Grab`/`Grabbing`/`ColResize`/`RowResize`/`NwseResize`/`NeswResize`/`NotAllowed`/`Crosshair`/`Move`/`ZoomIn`/`ZoomOut`) a widget asks for via `EventCtx::set_cursor`, resolved into `RenderRoot::cursor()` |
