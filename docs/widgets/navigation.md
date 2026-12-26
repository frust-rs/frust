# Navigation: Navigator, Router and Routes

The page-stack navigator, declarative router, page transitions, route state and nested navigators.

Owning crates: `frust-widgets`

Read when: changing `Navigator`, `Router`, `hero()`, `shell_route`, page transitions, or route
observation.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::nav` | Imperative page-stack navigator, declarative router, and shared-element hero transitions — internally split across `navigator.rs` (stack core) and five private `nav/*.rs` files (ambient-context idioms, options/callbacks, controller, view constructors, edge-swipe driver); single public path via `navigator.rs`'s re-exports. A `TransitionSpec`'s `pop_timing` (programmatic and staged pops; ignored under reduce motion; the edge-swipe settle keeps its spring) times a pop; `hero(..).corner_radius(..)` rounds a hero (declared per endpoint, capped, interpolated, clipped in screen space). A flying hero's endpoint is handed `HeroDirective::Morph { dest, radius }` (build it with `HeroDirective::morph`; `radius` is unscaled, 0 means no clip) and its twin `Suppress`. A page's transition resolves `Router::push_with` options, then `Route::transition`, then the navigator default (all collapse under reduce motion). `PushOptions::barrier`/`barrier_dismissible` give a page a route-owned scrim painted under it: never moved by the page's transition, alpha following the route's eased progress (instant under `TransitionSpec::NONE`); an unhandled press and release that lands on no content (layout wrappers are transparent) dismisses through the page's `BackPolicy`, and taps are ignored while a transition is in flight |

## Data Flow

- Navigation flow: `Navigator`/`Router` manage a page stack and declarative routes; `hero()` morphs
  a tagged child between pages.
  - **Alpha-zero paint redirect:** the split-crossfade presets (`M3SharedAxisX`, `M3FadeThrough`,
    `Glyph`) are hard splits: before it only the leaving page ramps 1→0, after it only the entering
    page ramps 0→1, so at most one page is visible at any instant and both resolve to alpha 0 at the
    split. Never assume a dual-visible window: `IosPush` (parallax + scrim) and `ReducedCrossfade`
    keep both visible. A page at alpha 0 still runs its paint pass (hero-rect capture, paint-time
    state) redirected into `frust_core::DiscardScene`, so no scene command is emitted.
  - **Hero hand-over and reduce motion:** a hero paints in place on any frame where the page that
    would paint its morph is fully transparent, so a pop's destination is never empty. A radius is
    captured with the rect, one paint late; a rounded hero clips at rest outside a navigator too.
    Under `ReducedCrossfade` (resolved from reduce motion or chosen) heroes do not fly; each
    crossfades with its page.
  - **`IosPush` depth:** under an opaque top page, a push, pop or held swipe paints a black scrim
    over the page below and a start-edge shadow on the top page, both following progress; neither
    under reduced motion.
  - **Held edge swipe:** from the steal until its settle finalizes, the dragged page is out of the
    page list but may still be restored, so published reads count it. `depth()`, `can_pop` and
    back interest keep their pre-swipe values (a back press while the finger holds is claimed,
    not sent to the platform), and the route stack waits too. `pop()`, `request_back()` and
    `pop_page` target the dragged page: a `Pop` completes the swipe and pops nothing beneath it.
    `PageReach` follows the published depth, so the revealed page is unreachable, while
    `input_routed_pages()` already names it; the two differ until the commit. A new primary
    press while the drive is live means the release never came: it settles the swipe as a
    cancel and is swallowed (`nav/edge_swipe.rs`, `nav/navigator.rs`).
  - **Retained pages:** each page carries a `RetainedBoundary` (`PageEntry.boundary`; the switcher's
    `child_boundary`/ `exiting_boundary`). A page **at rest paints plain**; only a programmatic
    transition's progress-0 seed frame records the leaving page and the transition frames draw it
    (`DrawRetained`); a slide's entering page paints plain. A body using a paint side channel (IME,
    platform view, shield, overlay, selection toolbar, hero) paints every frame, and hero pages
    never draw a page. Fractional slides sit up to half a pixel off; a boundary cannot see a clip
    above it, so it may record a body the engine then refuses to retain.
  - **Navigator observation seams:** `NavigatorController::transition()` publishes a `Copy`
    `TransitionState` (active, progress, direction, depth pair, generation) on an `Rc<Cell<_>>` for
    chrome outside the subtree: frame-exact read in the paint of a widget painted *after* the
    navigator, one frame stale in `Component::build`. `PushOptions::on_visibility` and
    `PageVisibility` (Current/Visible/Covered) observe page visibility; the opt-in
    `cull_covered_builds` (default false) skips covered pages' rebuilds, but `on_cleanup`
    does **not** fire under a covering push.
  - **Pop-result delivery:** `push_for_result`'s `on_result` needs `&mut State`, so a pop queues it
    behind CORE's pending-result-flush flag, drained by the rebuild's `Housekeeping` broadcast: an
    eager pop delivers in that rebuild, an edge-swipe pop on its settle frame. `pop_with_result` is
    single-shot per page; a repeat before the first applies is dropped. A torn-down navigator
    delivers its queued results with payloads, then an empty result per remaining page, top to
    bottom; a queued push that never became a page gets nothing. This includes a router `go` that
    leaves a shell, such as a redirect, so an `on_result` handler must treat an empty result as a
    dismissal.
  - **Result across `replace_with`:** `Router::replace_with(location, options)` replaces like
    `replace` but gives the new page the `PushOptions`. The outgoing page's pending result callback
    moves to the page that takes its place in that navigator (the leaf; the shell page when a shell
    has to be placed; the error page) and fires once, when that page is popped, never at the
    replace. A leaf with its own `on_result` uses that one; plain `replace` drops the callback.
  - **Page tokens:** `PushOptions::token(PageToken)` marks the pushed page, and
    `NavigatorController::pop_page(&token)` / `pop_page_with_result(&token, result)` later remove
    exactly that page, whatever was pushed above it since; `has_page(&token)` reports whether it is
    still on the stack. One token marks one page: a token that already marked a page is refused on
    reuse, so the push lands without a token (a debug-build warning only) and `pop_page` then does
    nothing; create a fresh `PageToken::new()` per push. Removal is queued like every op and
    applied at the next rebuild. A top page pops exactly as `pop()` does. A covered page leaves
    with no transition, its result callback fires once with the given result, and the pages above
    keep their state and focus. No page carrying the token, or the root page, is a no-op, and a
    result given for a page already removed is dropped. `has_page` does not see a push still queued.
    A host that removes its page later than it decided to (a staged exit) must pop by token,
    never with a bare `pop()`, which would remove whatever is on top by then.
  - **RouteNavigator:** a cloneable `Arc` handle over a `Mutex<Vec<NavRequest>>` queue, the shell's
    waker and the last location, holding no page or reactive type (`Send + Sync`, any thread); its
    requests wake the shell and apply in the next rebuild.
  - **Route params:** Query parameters merge **under** path captures (a capture wins);
    `path_for_name` round-trips unused params as query.
  - **Route-state observable (R-B1):** `NavigatorController::route_stack()`/`route_generation()`
    publish a `RouteStack` (route identities bottom→top, depth, generation) and a diffed `NavChange`
    (Initial/Push/Pop/Replace/Reset) from every committed mutation in `publish_state()`. An
    in-flight edge-swipe pop reports the pre-swipe stack until its settle-frame publish;
    frame-accurate drag chrome wants `NavigatorController::transition()`.
  - **shell_route (nested navigators):** `shell_route(inner, builder, children)` is a pathless route
    binding a subtree to a second app-owned `NavigatorController`: the shell page stays retained on
    the enclosing stack while its children resolve onto `inner` (go_router's `ShellRoute`). A chain
    crossing the boundary splits there, one structural op per controller. `go` makes the stack
    exactly the matched chain, keeping pages by key, so a shell survives any `go` crossing it and
    only the top page animates; `push`/`replace` issue zero enclosing ops once it is placed. To keep
    a page below a shell, nest it: `Route::new("/", ..).child(shell_route(..))`. A deep link
    resolved before the shell page exists pre-queues its inner segment, drained on `inner`'s first
    `build`. Chrome inside the shell reads the **inner** navigator's `route_stack()`.

## Key Types

| Type | Purpose |
|------|---------|
| `Navigator` / `Router` / `hero()` | Page-stack and declarative routing plus shared-element transitions; a custom transition is authored through the facade's `Layer` + `resolve_layers` |
| `NavigatorController::transition()` / `TransitionState` / `PageVisibility`; `route_stack()` / `RouteStack` / `NavChange` | Navigation state observation seams; the route-state observable is the page stack as route identities with a diffed change label (see Data Flow) |
| `PageToken` / `PushOptions::token` / `pop_page` / `pop_page_with_result` / `has_page` | Remove one specific page by identity (see Data Flow) |
| `RouteNavigator` / `NavRequest` | Off-thread-safe navigation handle (Arc-backed plain data, no reactive types) |
| `shell_route()` | Pathless route binding a subtree to a second, app-owned `NavigatorController` — nested-navigator ("shell") composition |
