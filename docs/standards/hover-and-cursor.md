# Interaction Semantics: Hover and Cursor

How a widget claims hover, latches and self-corrects it, and how a container orders its own claim;
how a cursor is requested.

Owning crates: `frust-widgets`, `frust-core`, design-system plugins

Read when: adding hover chrome, a hover-dependent container, or a cursor shape.

## Interaction Semantics

- **A hover consumer claims from the uncaptured `Move` arm, latches its own flag, and self-corrects
  that flag at paint time.** All three, because each covers a case the others cannot:
  - **Claim** with `EventCtx::claim_hover` on every qualifying move (hit-test the position against
    the widget's own bounds first), not just on entry — the claim is per-pass, so a widget that
    stops claiming stops being hovered on the next pass, with no leave event to react to.
  - **Latch** the same hit test into an internal hover flag and gate `request_redraw` on
    its *changed*-return. This is the only frame source for hover *gain*: `claim_hover` requests no
    redraw, and the root asks for one only when a previous claimant loses the link (a hover ending,
    or handed to another claimant), the frame the losing widget cannot request. A widget without the
    flag shows no hover chrome on entry; app code wanting callbacks uses `mouse_region`.
  - **Self-correct** from `PaintCtx::is_hovered` in `paint` — it is authoritative, and fixes the
    flag whenever no event could (the pointer left, or a container cleared/lapsed the link).
    `frust_material::list_item` is the reference consumer for all three.

  `PaintCtx::is_hovered`/`EventCtx::is_hovered` report **path** membership, not claimant identity:
  "this widget or a descendant of it holds the link", so a container reads `true` while the pointer
  is over a claiming child (CSS `:hover` semantics, which is what a web-derived design system
  expects) and a widget that never claims can still read `true`; siblings and off-path widgets read
  `false`. A `Down`, `Up`, or `Cancel` ends the link outright — consumers re-claim on the next
  `Move` rather than expecting hover chrome to survive a click (`docs/CORE_ARCHITECTURE.md`'s Hover
  and Cursor section).

  **A container with hover chrome of its own claims *after* routing the `Move` to its children,
  never before.** One claim per pass is recorded and the first one recorded wins, so an ancestor
  claiming first makes every descendant ineligible for that pass — the child under the pointer never
  reads hovered, while the latch rule above still has it repaint on every move. Claiming after
  routing makes the container's claim a fallback: a descendant's claim wins and the container still
  reads hovered through the path, and a container over no claiming child still gets its own chrome.

- **Ask for a cursor on every qualifying `Move`, never on `Down`.** `EventCtx::set_cursor` is
  stateless like `request_redraw`: re-ask each move (a captured drag from its captured `Move` arm,
  keeping its cursor outside its bounds) rather than latching a shape. A press-specific cursor keys
  off the widget's pressed state read in the `Move` arm — only `Move` resolves or resets the cursor,
  so a shape set on `Down` would stand for the whole click with no chance to restate it.
