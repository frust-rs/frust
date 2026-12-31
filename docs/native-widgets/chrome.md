# Native App Chrome

The `native_scaffold` chrome: the platform-free spec and diff, the iOS and Android hosts and the
fallback bars.

Owning crates: `plugins/native-widgets` (`chrome/`, `api/scaffold.rs`)

Read when: changing `native_scaffold`, the chrome spec, its search field, toolbar or a platform
chrome host.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `chrome/` (behind `frust-api`) | App chrome's platform-free half: `mod.rs` (the `ChromeSpec` data contract, `ChromeEvent`, the diff-gated publish slot with generations, the search field's `FieldState`, the epoch), `host.rs` (the `ChromeHost` seam, `ChromeDiff`/`ChromeField`, the inert `NullChromeHost`), `fallback.rs` (frust-drawn top/search/toolbar/tab bars from the same spec) |
| `api/scaffold.rs` | `native_scaffold`/`NativeScaffoldView` and `EdgeFade`: builds the spec from builder methods, publishes it, lays out the body and fallback bars |
| `android/chrome.rs` | `AndroidChromeHost`: drives the Kotlin `FrustNativeChrome` over JNI and exports its four callbacks |
| `apple/chrome.rs` | `IosChromeHost`: the iOS tab-bar/navigation-controller chrome, zero Swift |
| `testing.rs` (feature `test-support`) | Host-test access to the chrome slot |

## Data Flow

- **Chrome**: `native_scaffold` publishes a `ChromeSpec` to the process-wide slot; the first publish
  installs under a fresh generation, later ones diff field by field (`ChromeDiff`; an identical spec
  makes no host call) and a second scaffold is refused (`Busy`). Taps return as events 9-12 stamped
  with that generation, are decoded against the live spec into a `ChromeEvent` and routed to the
  scaffold's handlers; stale generations and disabled items are dropped. Actions, the toolbar's
  items and its primary share one index space (`ChromeField::Actions`); a change of badges alone is
  `ChromeField::ActionBadges`, applied to the shown items in place and never reported beside
  `Actions`. Optional keys are written only when set, absent reading as the default
  (`action<i>Badge`/`Prominent`, `toolbar<i>Badge`/`Prominent`, `toolbarStyle`,
  `toolbarPrimaryLabel`, `leading = "icon"`, and `hasSearch`/`searchPlaceholder`/`searchText`/
  `searchActive` only with a search item). A refused or late failure
  (`ChromeHost::take_failure`/`abandon`) pins frust-drawn fallback bars, and `bump_epoch` (atomic +
  `request_frame`) makes an off-build outcome change reach the scaffold's next rebuild.
  - *Search* (`SearchSpec`, `ChromeField::Search`/`SearchText`/`SearchActive`) is controlled but
    echo-free: the field changes its own text as the user types, so the slot keeps what the field
    holds (`FieldState`), drops a search report (14-17) repeating it, and sends `SearchText`/
    `SearchActive` only for an app value the field does not already hold — writing the typed text
    back never moves the caret or breaks an IME composition. The native field taking input focus
    ends frust's focus session (`frust_core::mark_focus_orphaned`), so a focused frust field blurs.
  - *iOS* re-roots the window into a `UITabBarController` of `UINavigationController`s; every UIKit
    mutation runs on a later main-queue turn. The one `FrustViewController` is contained in the
    selected page and moved between pages in one turn, its `FrustView` at origin zero in a
    plugin-owned host view (Mode B wrappers are its siblings). Selection is native and optimistic:
    UIKit selects on the tap, the app has a ~250 ms settle window to confirm, else the bar converges
    to the spec's tab; app-driven changes run under `performWithoutAnimation`. Bars float over the
    body (`BARS_FLOAT_OVER_BODY`), under a frust-drawn `EdgeFade`; a shown toolbar hides the tab
    bar. A `.large_title` follows `.scroll` through an empty per-page `UIScrollView` named as the
    page's top content scroll view; the body keeps its expanded top padding while the title
    collapses. The toolbar is the navigation controller's own, so
    `ToolbarStyle` and `primary_label` are ignored. Search is one `UISearchController` per page's
    navigation item (`SearchPlacement` picks the placement on iOS 16+); only the shown page's
    controller is active and carries the slot's state.
  - *Android* does not re-root: the top bar and a `BottomNavigationView` are siblings of the frust
    root in `android.R.id.content`, the root's padding shrinking the surface between them
    (re-parenting the `FrustSurfaceView` is forbidden — it fires `surfaceDestroyed` mid-frame). The
    top bar is replaceable: a `MaterialToolbar` in an `AppBarLayout`, or for `.large_title` Material
    3's medium collapsing bar (`CoordinatorLayout` > `AppBarLayout` > `CollapsingToolbarLayout` >
    pinned `MaterialToolbar`), which never scrolls by drag — `.scroll`'s lifted signal collapses it
    and back at the top it expands; a flag change swaps the top bar alone in one main-thread turn,
    and an apply runs icons, then `setScroll`, then the spec (`APPLY_ORDER`). Toolbar entries are a
    FAB column above the bottom bar (`ToolbarStyle::Buttons`) or one Material
    `FloatingToolbarLayout` beside the primary, centred and hidden while the IME shows
    (`ToolbarStyle::Floating`); `primary_label` makes an icon primary an extended FAB. Badges are
    `BadgeDrawable`s, a prominent action takes `colorPrimary`. The search item is the first top-bar
    action, an AppCompat `SearchView` as a collapsible action view; a rebuilt menu or swapped bar
    re-opens it only when the live field was expanded, from its snapshot. Insets are forwarded to
    the root, the bottom navigation hides while the IME shows, `.scroll` drives
    `AppBarLayout.setLifted`, and the scaffold resizes its body for the keyboard by default.
  - *Elsewhere* the scaffold lays out the fallback bars beside its body and feeds their taps through
    the same `deliver` path; the fallback search row ends on its close button or Escape.

## Refusal

A scaffold that finds the chrome held publishes nothing and draws no bars. It shows a strip under
the top padding, as tall as its wording and at most half the height offered, and lays its body out
beneath it, usable, without the top padding the strip stands below. The strip reads
"native_scaffold refused: the chrome is in use" and names the holding generation, its age and the
two causes: a second `native_scaffold` is mounted, or an earlier tree was not torn down (for example
after a panic during a rebuild). The age is fixed when the wording is built (at refusal, or when
another generation takes the chrome) and does not count up; the web shows none. The warn line, once
per holding generation, names the same. The strip goes on the first rebuild that finds the chrome
free. The repeated-action-id banner of an accepted scaffold is a strip too: under the top padding
when a native arm holds the bars, and above the fallback bars otherwise.

## Test Support

The non-default `test-support` feature (it also turns on the facade's `test-support`; enable it from
`[dev-dependencies]` only) adds `frust_native_widgets::testing`. `install_test_chrome()` returns a
`TestChrome` guard: the process-wide slot, emptied, over a stand-in host that accepts every install
and calls no platform; `is_test_chrome_installed()` says whether one is up. Every test in a binary
that mounts a scaffold must hold the guard, declared before its trees; it is not reentrant.

- `TestChrome::published_generation()`: the holding generation, if any.
- `TestChrome::snapshot()`: a `ChromeSnapshot { generation, title, tab_titles, selected_tab,
  action_labels }`, the labels being top-bar actions, toolbar items, then the primary.
- `TestChrome::last_publish()`: the latest outcome under this guard, as
  `ScaffoldPublish::Installed { generation }` or `ScaffoldPublish::Refused { reason }`.

## Avatar Actions

`ActionItem::avatar(ActionAvatar)` makes a top-bar action a circle instead of an icon:
`ActionAvatar::Initials` (at most two grapheme clusters, drawn as given in the bar's content colour
on a low-alpha tint circle) or `ActionAvatar::Image` (encoded bytes, centre-cropped, compared by
content). The circle takes the leading avatar's diameter on each platform and the action keeps its
id and accessibility label. An avatar shows on top-bar actions everywhere and on toolbar
entries in the frust-drawn chrome and on iOS; an Android toolbar entry with an avatar shows its
title. Device evidence: OnePlus 9, Android 15, 2026-12-14, row 7 of the Frust parts table in
`examples/native-widgets-demo/README.md` (untinted in dark and light, the tap reports, labelled
"Account"; TalkBack speech not run).

## Key Types

| Type | Purpose |
|------|---------|
| `native_scaffold` / `NativeScaffoldView` | The one-per-app chrome builder: `.tabs`/`.title`/`.subtitle`/`.leading`/`.actions`/`.large_title`/`.search`/`.toolbar`/`.scroll`, `on_*` handlers or `.events_into`, `.edge_fade`/`.no_edge_fade`, `.resize_to_avoid_keyboard` (default on) |
| `ChromeEvent` | `TabSelected`/`TabReselected`/`ActionTapped`/`MenuItemChosen`/`BackPressed`/`Search(SearchEvent)`: requests decoded against the live spec, never indices |
| `ActionItem` / `MenuItem` / `Leading` / `ScrollState` | A top-bar or toolbar action (stable `ActionId`, optional icon, pull-down menu, `badge`, `prominent` and `avatar`); a menu entry (`MenuItemId`, destructive/enabled); the leading item (`None`/`Back`/`Image`/`Symbol`/`Icon`); the body's scroll offset/max/viewport |
| `ToolbarSpec` / `ToolbarStyle` | Bottom toolbar `{ items, primary }` plus `style` (`Buttons`/`Floating`) and `primary_label`: iOS navigation-controller toolbar items (both ignored), Android FABs or a floating toolbar, a fallback trailing row or pill |
| `SearchSpec` / `SearchPlacement` / `SearchEvent` | The scaffold's search item (placeholder, the app's text and expanded state, an iOS placement hint) and what the field reports: `Changed`/`Submitted`/`Began`/`Ended` |
| `EdgeFade` | Frust-drawn fade under the floating iOS bars (default 0.92/0.6, `EdgeFade::strong()`, colour/alpha/tail setters) |
