# Authoring Toolkit and Baseline Widgets

The shared authoring toolkit, the baseline container and leaf widgets, and the crate-wide design
constraints around them.

Owning crates: `frust-widgets`

Read when: adding or changing a baseline widget, a container, an icon, or the way a widget stores
its child.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-widgets::authoring` | Public container/callback toolkit every widget in the crate builds from, instead of touching `frust-core` primitives directly — reachable by app code as `frust::authoring` (the facade's re-export, CORE unit); also carries the `VisitPods` trait / `visit_children!` macro, the crate's introspection seam (see *Data Flow*) |
| `frust-widgets` (baseline) | Baseline layout containers and interactive leaf widgets (text, forms, gestures — every details struct carries `modifiers`, the chord held at the event behind that callback, sampled per event so a mid-drag change shows on the next update — incl. vertical/horizontal/pan drag callbacks (18 px axis slop, 36 px pan (`PAN_SLOP`), first to cross wins; release velocity on the raw input clock; a same-axis scroll view takes the drag first; `drag_start_behavior` picks the start point; `cancel` runs on the next state-bearing pass), `on_double_tap` (300 ms window, `DOUBLE_TAP_MS`; `on_tap` waits for it; thresholds are public in `frust::input`) and `on_tap_down`/`on_tap_up`/`on_tap_cancel` press state (exactly one up or cancel per down; a second contact cancels when a pinch/pan-zoom sits below), `on_long_press_move_update`/`on_long_press_end`/`on_long_press_cancel` for a fired long press (a scroll veto, see *Long-press Follow-ups*), scrolling, `wrap()` (children flow along a main axis and break into runs, Flutter's `Wrap`), a virtualized `ListView`, a four-slot `Scaffold`, `IndexedStack`, `container`/`colored_box` (each corner radius clamps to half the shorter side: infinity is a capsule, NaN or negative is square, and `TextureView` clamps alike), `divider`, `icon_button`, `ConstrainedBox` (min/max size bounds enforced inside the incoming constraints via `BoxConstraints::enforce`; one child layout)), plus the `shortcuts` chord-binding wrapper (press bindings, the `on_hold`/`global_hold`/`bind_hold` family reporting `true` when the chord goes down and `false` once on its release or a held-key cancel, and `on_menu`, the handler of a desktop menu item by id) and the baseline Tab stops (`Button`, `Checkbox`, `Radio`, `Slider` and `TextInput` publish their focused semantics node; the first four also draw the shared keyboard-focus ring of `focus_ring.rs`, a primary-colour stroke outside the shape that shows under `FocusRingPolicy`) — see WIDGETS_CODE_STANDARDS.md's Keyboard Focus and Shortcuts |
| `frust-widgets::baseline` | `with_baseline(offset, child)` (`BaselineView`, exported from the facade root): reports the given first-line baseline offset for its child and does not shift it, so a widget that draws its own text can join a baseline-aligned row |
| `frust-widgets::clip` | `clip(child)` (`.radius(..)`) clips the child's overflow to the view's own bounds; a rounded clip takes the largest resolved corner for all four; layout, events and semantics pass through, except that a press outside the bounds never reaches the child (a held capture keeps its events) |
| `frust-widgets::keep_focus` | `keep_focus(child)` (`KeepFocusView`): a press inside it keeps the live focus session, so a focused field keeps its caret and keyboard while the child still handles the press (`EventCtx::keep_focus`; see CORE_ARCHITECTURE.md's Focus/IME Lifecycle). It is not `overlay_portal(..).preserve_focus(..)`, which decides whether a floated surface's own presses move focus |
| `frust-widgets::platform_view` | Native-sibling compositing slot and input-shield wrapper for translucent surfaces |
| `frust-widgets::mouse_region` | `mouse_region(child)` (`.on_enter`/`.on_exit`/`.on_hover`/`.cursor`) — the app-level face of CORE's hover claim: enter and exit strictly alternate (a re-entry before an owed exit fires neither), an exit runs at the next housekeeping pass once the link left (moved off, window left, a click), a region removed while entered runs `on_exit` once as a final callback after the diff, a held press keeps it hovered and a captured pointer never enters; a cursor a control inside asks for wins |
| `frust-widgets::window_drag_region` | `window_drag_region(child)` (`.resize(edge)`, `.double_click_toggles_maximize(bool)`) — offers a primary press to the child first and pushes `BeginMove`/`BeginResize` only for one the child ignores; never captures the pointer |

## Data Flow

- Introspection flow: a container implements `Widget::visit_children` (CORE unit) via the toolkit's
  `VisitPods` trait and `visit_children!` macro (one line naming its `ChildPod` fields; a
  hand-rolled list implements `VisitPods`) so `RenderRoot::inspect()` can enumerate its children;
  the baseline set and all five plugins use it (WIDGETS_CODE_STANDARDS.md).

- Platform-view flow: `platform_view()`/`shield()` publish native-compositing slots and input-shield
  rects each frame for the shell.

## Key Types

| Type | Purpose |
|------|---------|
| authoring module (`build_child`/`rebuild_child`/`teardown_child` generic over the child view, `rebuild_children`, `route_event`, `VisitPods`/`visit_children!`) | The sanctioned seam for authoring any widget against `frust-core`, including child-introspection |
| `ButtonStyle`, `ScrollInfo`, `ScrollbarStyle`/`ScrollbarShow`, `IconData`/`IconSource`/`StrokedIconSource`/`IconElement`, `ImageSource`/`ImageFit` | Small per-widget config/state types shared across the baseline widget set (`ScrollbarShow`: `Never`, `WhileScrolling` — the default — `Hover`, `Always`); an icon is a filled `IconSource` or a stroked, multi-element `StrokedIconSource` (round caps/joins, scaled with the icon, inked in the resolved icon colour; an `IconElement` may carry opacity, one dash pattern and its own stroke width, runtime-built through `IconData::from_styled_elements`; `IconData::resolve` returns one fillable outline, each stroke expanded at 0.02 design units, which fill-only slots ink filled, baking the dash and dropping opacity, and ignore `stroke_width` overrides for) |

## Control Overrides

- `button(..).corner_radius(r)` replaces the themed (or fallback) radius under every `ButtonStyle`,
  focus ring included; it is capped at a pill, and a negative value is square.
- `checkbox(..).box_size(s)` and `radio(..).indicator_size(s)` set the box side or ring diameter
  (default 20 px); the marks and focus ring scale with it, and a non-finite or non-positive value
  keeps the default.
- Under a theme a button label is shaped in the `label_large` type-scale slot (`label_medium` under
  `.small()`), and checkbox and radio labels in `body_medium`; unthemed labels are unchanged.
  `label_style` on all three overrides that slot. See
  [theme-token-resolution.md](theme-token-resolution.md) for the details.

## Erasure at the API Boundary

Authoring code rarely names `AnyView`: `AnyView::new`/`any()` is idempotent (an argument already an
`AnyView<State>` is returned unchanged), so erasure happens once, inside the API that stores the
child; `build_child`/`rebuild_child`/`teardown_child` are generic over `V: View<State>`, and only
`rebuild_children`'s `view_of` (mixed/keyed lists) and `OverlaySlot` stay `&AnyView` seams.
- **Fluent builders:** `column()`/`row()` (`FlexView`:
  `child`/`flex`/`keyed`/`children`/`push`/`when`/`when_some`, `gap`, and `MainAxisAlignment`
  `Start`/`Center`/`End`/`SpaceBetween`/`SpaceAround`/`SpaceEvenly`, which distribute leftover space
  only on a bounded main axis with no flexible child) and `stack()` (`StackView`), flat re-exported
  through `frust_widgets` and `frust`. `CrossAxisAlignment::Baseline` lines up the first-line text
  baselines of a `row`'s children (see *First-Line Text Baseline*); on `column` and `item_strip` it
  behaves as `Start`, and the flex itself reports a baseline (a row: its smallest child baseline in
  its own coordinates; a column: its first reporting child's). The `Column`/`Row`/`Stack` sugar
  remains, taking `Vec<V>` with `V: View<State>` (so `Column(iter.collect())` still infers).
- **Parameter contract** (widgets, facade, plugins): a single slot is `impl View<State>` (scaffold
  `app_bar`/`bottom_bar`/`fab`, plugin icon/leading/trailing/title/action); an optional slot is
  `Option<V>` (`app_bar_opt`, `bottom_bar_opt`, `overlay`); a plugin list is `impl IntoIterator<Item
  = impl View<State>>`; a builder closure is `impl Fn(..) -> V` (navigator/`overlay_host`,
  `NavigatorController` push/replace, `Route::new`/`shell_route`/ `Router::error_builder`,
  `ListView` item builders, `DraggableView::ghost`; `reorderable_list` takes `impl IntoIterator<Item
  = (K, V)>`).
- **Caller consequences:** a bare `None` on an optional slot becomes `None::<AnyView<S>>`; an
  explicit turbofish gains a `_` for the view type; `.collect()` into an iterator parameter needs
  `::<Vec<_>>()`.

## Reactive-Free Design

`frust-widgets` is signal-free (no `reactive_graph` symbols); reactive bridging lives in the CORE
facade (`router_glue.rs`, `back_glue.rs`), and nav state sits in plain
`Rc<Cell<_>>`/`Arc<Mutex<_>>`.

## Icon Generation

`crates/frust-widgets/src/icons/mod.rs` is **generated** by `scripts/gen_icons.py` from a hardcoded
`STARTER_SET`; hand-edits are lost on the next run — expand the script's list instead.
