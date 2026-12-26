# Back Handling, Edge Swipe and Dismiss Vocabulary

Back-press arbitration, the interactive edge swipe, `IndexedStack` reach and the shared dismiss
vocabulary.

Owning crates: `frust-widgets`

Read when: changing back arbitration, `BackPolicy`, `overlay_host()`, edge-swipe arming,
`IndexedStack`, or a modal dismiss veto.

## Data Flow

  - **Gesture policy (interactive edge-swipe):** `NavigatorWidget::swipe_armable` gates arming on
    `BackPolicy`: a `DismissAnimated` or `Veto` top page refuses to arm outright, and the
    navigator-wide default resolves by rank: page override (`PushOptions::pop_swipe`) > navigator
    explicit (`NavigatorView::pop_swipe`) > platform slot (`platform_pop_swipe`, set by the facade
    from `cfg!(target_os = "ios")`) > preset default (on for `PageTransition::IosPush`). Under
    `reduce_motion` an armed swipe collapses to `ReducedCrossfade` on its first
    paint. **R-B3-inner:** a left-edge `Down` does not capture, so a nested navigator underneath can
    arm too; the outer only defers at the `Move` steal, after reading back the inner's claim.
  - **Edge-swipe drag and release:** slop and direction are measured from the `Down`, but progress
    is measured from the `Move` where the navigator takes the gesture, so the page starts from
    rest. A release flick of at least one navigator width per second decides by its direction
    (rightward pops, leftward cancels); a slower release pops only past half way. A system `Cancel`
    always cancels.
  - **While an edge swipe is undecided** (from the steal until its settle finalizes), depth,
    `can_pop` and back interest keep the pre-swipe values, so a back press is claimed; a `Pop`
    back completes the swipe and pops nothing beneath it. `PageReach` follows the published depth
    and may differ from `input_routed_pages()` in that window. A new primary press settles a
    swipe whose release never came, as a cancel. Detail in [navigation.md](navigation.md).
  - **`PushOptions::can_pop(cell)`** is the counterpart of Flutter's `PopScope(canPop:)`: a live
    `Rc<Cell<bool>>` gate on a `BackPolicy::Pop` page (ignored for `DismissAnimated`/`Veto`). The
    navigator reads it at every decision, so flipping it from an event handler takes effect on the
    next press or swipe with no rebuild (the controller's `back_interest` reads the top page's cell
    live too). While it reads `false`, a back press or dismissible-barrier tap does not pop and
    bumps the page's `dismiss_signal` cell once, which is how the page observes the refused press;
    `swipe_armable` refuses to arm and an already armed swipe is refused at its steal; and the
    navigator claims back even at depth 1, so the press never reaches the platform.
    `ReplaceOptions::can_pop`/`dismiss_signal` give a replacing page the same gate. The gate covers
    its own navigator: an enclosing navigator's edge swipe can still pop the page hosting it, as
    for an inner `Veto` or `DismissAnimated` page.
  - **overlay_host() constructor:** a `NavigatorView` with pop_swipe disabled and a no-op
    transition. Back interest is ranked by **the wiring entry point**, never by when or how often a
    controller wires: an overlay host outranks a plain navigator, and navigator peers
    go **innermost-first** (most-recently-wired wins), like Android's `OnBackPressedDispatcher`. A
    host with no overlays reports no interest; registrants are released by mount liveness
    (`NavigatorController::is_mounted()`).
  - **Fallback rank:** a `BackFallback` (an app rule, e.g. back at a tab root returns home) ranks
    after every navigator and claims only when none does; it is live while a
    `frust::back_fallback(&handle, child)` wrapper is mounted (plus a first-wire grace), even in a
    hidden branch, so gate its interest.
  - **Back reach follows input routing (R23):** ranking decides who wins *among* claimants; a reach
    check decides who may claim. A navigator whose hosting page is not in its host's
    `input_routed_pages()` reports `back_interest() == false`, so a press never pops an off-screen
    nested stack; a page under a *transparent* overlay is `PageVisibility::Visible` yet claims no
    back. `IndexedStack` and `TwoPane` install reach too (for a hidden child or pane); a top-level
    navigator is always reachable.
  - **`PageReach`:** the same reach, exposed to widget code (`frust::PageReach`).
    `PageReach::capture()` during `build`/`rebuild` returns the reach of the page being built, or
    `None` at the top level (always reachable); a signal-driven rebuild inside a page captures
    `Some` too. `is_reachable()` can be read at any time, paint and event included, and is live
    through nesting: it reads the page's own cell and every hosting page above it, so an outer
    navigator covering a host page is seen at once. It tracks input routing, so a page under a
    transparent route reads unreachable although still painted. With `cull_covered_builds` on, a
    covered page that was reconciled once is skipped, so nothing on it rebuilds while covered.
    Reach flips the moment a pop starts, while a float gated on it waits for the transition to
    finish. The one exception to "a covered page receives no pointer input" is a gesture that began
    on a floated surface owned by that page: its follow-ups go to that surface alone.
  - **Controller binding is structural:** a `NavigatorView`'s published cells (depth, back interest,
    transition, mount count) bind to the `NavigatorController` it was last built against; a swap is
    detected by identity and re-bound in the same rebuild pass, so ops and published state never
    target different controllers and the old one reports unmounted.
  - **NavigatorWidget semantics (R23):** `Widget::semantics` forwards via
    `ChildPod::semantics_child` to the main-tree nodes of exactly the pages input routing can
    reach (pages under modals omitted), CODE_STANDARDS.md's input-parity invariant; a covered page
    it still paints adds only the floats it keeps shown, through `SemanticsCtx::floats_only`,
    before the routed page's nodes. Back arbitration's reach check reads `input_routed_pages()`,
    the set input routing uses.

  - **Staged-exit hosts pop by token:** an overlay host that animates its exit removes its page
    later than it decided to, and a page may have been pushed above it meanwhile. It marks its
    page with `PushOptions::token(PageToken)` and removes it with `pop_page` /
    `pop_page_with_result`, never a bare `pop()`: a covered page leaves with no transition, the
    page above stays, and a close result is dropped when the page was already removed. A token
    marks one page, so a host creates a fresh one per push; see [navigation.md](navigation.md)
    for the full contract.

- IndexedStack flow: `IndexedStack(index, children)` builds every child (each keeps its state, e.g.
  a tab's navigator stack) but paints, routes input to and exposes semantics for the selected one
  only; broadcasts reach all. Hidden tabs keep their cached layout through the per-pod skip rule;
  deselecting cancels the child's capture and focus and hides its IME.

## Key Types

| Type | Purpose |
|------|---------|
| `BackPolicy` | Per-page back-press disposition (`Pop`/`DismissAnimated`/`Veto`) gating both a back press and edge-swipe arming |
| `DismissCause` (`Escape`/`Backdrop`/`Back`) / `DismissDecision` (`Dismiss`/`Keep`) | Shared dismiss vocabulary (`dismiss.rs`, re-exported in `frust::authoring`) for a modal host's optional veto `on_dismiss_request(\|state, cause\| -> decision)`: it runs with `&mut State` before `on_dismiss`; `Keep` fires no `on_dismiss`, stages no exit and still consumes the input; no veto means unchanged behaviour. `frust-beui` and `frust-shadcn` implement it, plus the `escape_leaves_field_first` opt-in and default-on `return_focus` (PLUGINS_ARCHITECTURE.md); a veto does not hold a dialog across `Router::go` |
