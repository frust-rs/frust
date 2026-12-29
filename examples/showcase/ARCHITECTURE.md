# Portfolio: architecture

How the modules fit together, and which file belongs to whom while the screens
are being filled in.

## Modules

| File | Holds | State |
|---|---|---|
| `src/lib.rs` | `ShowcaseApp`: the OS sheets' host around the navigator; the app entry | done, shared |
| `src/nav.rs` | `AppNav`, `Sheet`, `SheetScope`: every way to move | done, shared |
| `src/shell.rs` | The OS tab bar, the washes, the header, the tab change | done, shared |
| `src/theme.rs` | Palette, type tokens, radii, metrics, the theme | done, shared |
| `src/data.rs` | Sample data, price paths, figures in words | done, shared |
| `src/icons.rs` | Line icons and the tab icons' bytes | done, shared |
| `src/tabs/mod.rs`, `src/sheets/mod.rs` | `Tab`, `TabProps`; which body a sheet has | done, shared |
| `src/launch.rs` | `LaunchScreen` | placeholder, card b8-02b |
| `src/tabs/{portfolio,insights,markets}.rs`, `src/charts/` | The tab bodies and the drawn charts | placeholder, card b8-02c |
| `src/sheets/{asset,earnings,add}.rs` | The sheet bodies | placeholder, card b8-02d |

The three cards touch only their own rows, so they can be built at the same time.
A shared file changes only when a card cannot be done without it. Each card may
add files under its own folder, and tests as new files in `tests/`; it also
updates the texts `tests/smoke.rs` looks for in the placeholders it replaces.

Every screen is one `Component` with its UI inside `Component::build`; a piece
used twice is a component of its own, never a function that returns a view. State
lives in signals.

## Moving around

```
ShowcaseApp: native_sheet_host( navigator )
    LaunchScreen --enter_app()--> Shell     (replaced, no way back)
    Shell --open(Sheet)--> OS sheet, or a page where the OS has none
```

- `AppNav` is cheap to clone. `LaunchScreen` has it as `nav`, a tab body as
  `props.nav`.
- `nav.enter_app()` replaces the launch screen with the tabs.
- `nav.open(Sheet::Asset(id))` opens a holding, `nav.open(Sheet::Add(None))` the
  Add sheet with nothing chosen. The header's add button already does the latter.
- `open` is ignored while a sheet is up: the OS shows one at a time.

## Inside a sheet

A sheet's body is a component with a `scope: SheetScope`.

- `scope.close()` closes the sheet.
- `scope.replace(sheet)` closes it and then opens another: a holding's "Add
  transaction" button is `scope.replace(Sheet::Add(Some(id)))`.
- The body draws no ground of its own and always offers a way to close: where the
  OS has no such sheet, `SheetPage` shows the same body as a page without a
  grabber.
- `Earnings` is not a `Sheet`. `AssetSheet` shows it in its own place, with a way
  back.
- The body runs in another part of the tree: it reaches the app through signals
  and `scope`, not through a parent's state.
- **No platform views.** A Frust view on a hosted surface does not publish the
  platform views inside it (`crates/frust-core/src/hosted_surface.rs`), so a
  `native_segmented` or a `native_date_picker` there stays empty. Overlays
  registered inside the body are dropped too. Such a control must be drawn.
- One finger reaches the body, and the sheet takes a vertical drag that no scroll
  view uses.

## A tab's body

- It starts under the header, 104 px down on the design's screen, and runs to the
  bottom edge. On iOS the tab bar floats over it: put `safe_area(..).top(false)`
  inside the scroller.
- Attach `props.scroll` to its vertical scroller. A second tap on the tab scrolls
  it to the top.
- The shell builds a body anew each time its tab is chosen. What should survive,
  such as the chosen range, goes in the tab's `PortfolioState`, `InsightsState`
  or `MarketsState` as a signal; the shell owns those.
- `MarketsHeader` is the middle of the header on the Markets tab, and shares
  `MarketsState::query` with the body.

## Data

`data.rs` is plain data and pure functions. `PricePath::reading(scrubbed)` gives a
chart page all its words, for the whole range or for one sample. A `Tone` says
whether a figure is a gain or a loss; `theme::tone_color` gives its colour.
