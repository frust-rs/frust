# App Lifecycle, Window Metrics and Context Delivery

The app-lifecycle state machine, memory pressure, `WindowMetrics` and its size classes, window
commands and how contexts reach build and event passes.

Owning crates: `frust-reactive`, `frust-core`

Read when: changing `app_lifecycle`, `WindowMetrics`, `WindowState`, window commands, or context
visibility.

## App Lifecycle

`frust-reactive::app_lifecycle` is the process-wide app-lifecycle source, a Flutter-parity state
machine beside deep links and back. `AppLifecycleState` is ordered `Detached`, `Resumed`,
`Inactive`, `Hidden`, `Paused`. Each shell derives a target and calls `push_app_lifecycle`
(shell-facing, UI-thread-only); like Flutter's binding it generates the intermediate steps between
the current state and the target, so a listener sees every hop. `app_lifecycle().state()` is a
tracked `RwSignal` read; an atomic process mirror also answers before the runtime is initialised.

`AppLifecycleListener` registers per-transition callbacks (`on_show`, `on_resume`, `on_hide`,
`on_inactive`, `on_pause`, `on_restart`, `on_detach`, then `on_state_change`) that run synchronously
on the UI thread. `request_app_exit` asks every `on_exit_requested` listener without
short-circuiting; any `AppExitResponse::Cancel` cancels the exit. Which shells push which states,
and which exits are asked, is in [SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md).
`BackgroundTask` is the lifecycle-adjacent guard (backends from the background-task plugin: iOS
assertion, Android short foreground service; no-op otherwise). `frust::LongTask` is its
counterpart for one long, user-started job: the platform shows its progress and can ask it to stop,
and `LongTaskGrant` says how much protection it got (same plugin's backends).

`MemoryPressure` (`Moderate`: trim cheaply rebuilt caches; `Critical`: release everything off
screen; `#[non_exhaustive]`) is a separate event, independent of the state machine. Shells call
`push_memory_pressure` (UI-thread-only); `AppLifecycleListener::on_memory_pressure` listeners run in
registration order, each under `catch_unwind`. It changes no state and fires no lifecycle hook;
`last_memory_pressure()` is a diagnostic mirror of the event, not state.

## Window Metrics and Context Delivery

`WindowMetrics` (logical size, device-pixel scale, derived orientation, and window insets) is
delivered via `provide_context` as a **plain value, not a signal** — exactly like `Theme` and
`WindowInsets` already are. Only `deep_link`, `back` and `app_lifecycle` are true `RwSignal`s in the
host-signal layer; theme, insets, and now metrics are re-provided plain values each time they
change. A widget or component reads them inside `Component::build` via
`use_context::<WindowMetrics>()` without any signal subscription. `WindowMetrics.insets` carries the
window-control corners too; a corner change republishes both `WindowInsets` and `WindowMetrics`
through the same guarded path. It also carries `display_features` (at most four `DisplayFeature`s,
each a fold or cutout rectangle in window logical px, with an `active` flag) and `vertical_bar_edge`
(`VerticalBarEdge`: the physical side of the platform's vertical bars, a hint only). Both are
window-global and never consumed by `SafeArea`. Display features come from iOS 27.1+ and Android,
the bar edge from iOS 27.1+ only; elsewhere they are empty and `None`. `two_pane` is the one widget
that lays out around a fold; other content is the app's to place.

**Posture.** `display_features.posture()` is `Some(FoldPosture::Tabletop)` while a horizontal fold
is active, `Some(FoldPosture::Book)` for a vertical one, and `None` with no active fold (a fold is
active only while the device is half open). `active_fold()` is the fold to lay out around, `fold()`
the first one whether active or not, and `cutouts()` iterates the cutouts.
`DisplayFeature::is_horizontal()` gives a fold's direction, zero-thick folds included.

**Size classes.** `WindowMetrics::size_class()` returns a `WindowSizeClass` with a `WidthSizeClass`
and a `HeightSizeClass`: Android's breakpoints applied to logical px on every platform. They
describe the window, not the device, so a fold or a split-screen resize changes them. Each lower
bound is inclusive and has a constant (`WIDTH_CLASS_MEDIUM_MIN` and so on), and the classes are
ordered, so `>=` works.

| Class | Width from | Height from |
|-------|-----------:|------------:|
| `Compact` | 0 | 0 |
| `Medium` | 600 | 480 |
| `Expanded` | 840 | 900 |
| `Large` | 1200 | – |
| `ExtraLarge` | 1600 | – |

**Adapting a page to the window.** Read the metrics in `build` and branch on the width class; a
resize or fold drives the rebuild. For a list with a detail, let `two_pane` choose the arrangement
and say only which pane shows when one fits:

```rust
let width = use_context::<WindowMetrics>().map(|m| m.size_class().width);
let columns = if width >= Some(WidthSizeClass::Medium) { 3 } else { 2 };

two_pane(list, detail)
    .first_fraction(0.35)
    .single(if item_open { PaneChoice::Second } else { PaneChoice::First })
```

Keep state that must survive a class change (scroll position, route, typed text) above the branch: a
subtree the app replaces at a breakpoint loses its own. `two_pane` keeps both panes mounted; its
rules are in [layout-and-overlays.md](../widgets/layout-and-overlays.md).

**Window commands and `WindowState`.** An app-drawn title bar asks for window actions through a
process-global queue (`push_window_command` of a `WindowCommand`; bounded at 32, FIFO, overflow
drops the oldest non-`RequestClose` entry), callable from any UI-side context. Only the desktop
shell drains it, so mobile and web never do; it serves the single desktop window. `WindowState`
(`maximized` — false while fullscreen — `fullscreen`, `focused`, `minimized`; `#[non_exhaustive]`)
is a desktop-only plain context, re-provided on change like `WindowMetrics`. Drain points:
[SHELLS_ARCHITECTURE.md](../SHELLS_ARCHITECTURE.md).

**Contexts are visible inside both build and event passes.** A root-level `provide_context` (the
shell's root `Owner`) makes its context available to every `Component::build` **and** every
`Widget::event` handler, since the shell runs both passes under the same owner. This includes
`Theme`, `WindowMetrics`, and a root component's own `init`-installed contexts. A handler runs under
its nearest enclosing component's owner (`ComponentWidget::event` enters it around the child
dispatch), so it sees that component's context and its ancestors'. Owner-scoped work armed there
(`Timer`, `on_cleanup`, `spawn_local_scoped`) stops when the component is disposed, not on rebuild;
a disposed component dispatches without entering its owner. A child `frust::Owner` held in state
cancels a group of that work earlier; work meant to outlive the component is armed under a
longer-lived owner.

**Orientation is derived, not platform-sourced:** a shell furnishes only `(width, height, scale)`,
and `Orientation::from_size()` answers portrait when `height >= width` (exact squares included),
never tracking a device orientation-lock — a test-pinned rule.

**Context is not reactive.** `provide_context` is a plain insert that notifies nothing and
`use_context` subscribes to nothing, so a new value is seen only on the **next** rebuild, which the
resize or inset change that produced it already drives; never assume a context write triggers one
(only `deep_link`, `back` and `app_lifecycle` are signals). The app default locale is not a context
either: it is a `frust-text` process value read on the shaping thread (see
[RENDER_ARCHITECTURE.md](../RENDER_ARCHITECTURE.md)).

A shell still re-provides only on actual change (`WindowMetricsPublisher`'s check), sparing a lock
write plus an allocation every mobile frame; a rebuild, when it runs, rebuilds the whole app,
affordable only because builds are cheap by construction.

## Key Types

| Type | Purpose |
|------|---------|
| `WindowMetrics` / `Orientation` | Window shape delivered as a plain `provide_context` value (not a signal) — see "Window Metrics and Context Delivery" |
| `WindowSizeClass` (`WidthSizeClass`, `HeightSizeClass`) | The window's breakpoint classes, from `WindowMetrics::size_class()` |
| `DisplayFeatures` / `DisplayFeature` / `FoldPosture` | Folds and cutouts in `WindowInsets`, and the posture an active fold gives |
