# Portfolio: architecture

How the modules fit together, and which file belongs to whom while the screens
are being filled in.

## Modules

| File | Holds | State |
|---|---|---|
| `src/lib.rs` | `ShowcaseApp`: the OS sheets' host around the navigator; the app entry | done, shared |
| `src/nav.rs` | `AppNav`, `Sheet`, `SheetScope`, `ADD_OPENS_AS`: every way to move | done, shared |
| `src/shell.rs` | The OS tab bar, the washes, the header, the tab change | done, shared |
| `src/theme.rs` | Palette, type tokens, radii, metrics, the theme | done, shared |
| `src/data.rs` | Sample data, price paths, figures in words | done, shared |
| `src/icons.rs` | Line icons and the tab icons' bytes | done, shared |
| `src/widgets/` | `RangeControl`, `LetterDisc`, `DisclosureRow`, `ValueRow`, `DetailText` | done, shared |
| `src/tabs/mod.rs` | `Tab`, `TabProps` | done, shared |
| `src/sheets/mod.rs` | Which body a sheet has, and its ground | done, shared |
| `src/launch.rs` | `LaunchScreen`, `ENTER_LABEL` | placeholder, card b |
| `src/tabs/{portfolio,insights,markets}.rs` | The tab bodies | placeholder, card c |
| `src/charts/value.rs` | `ValueChart`: props fixed, drawing a placeholder | placeholder, card c |
| `src/charts/` (new files) | The donut, the small lines, the dividend bars | missing, card c |
| `src/sheets/{asset,earnings,add}.rs` | The sheet bodies, and the earnings columns | placeholder, card d |
| `tests/common/`, `tests/shell.rs` | The test helpers and the shell's tests | done, shared |

Every screen is one `Component` with its UI inside `Component::build`; a piece
used twice is a component of its own, never a function that returns a view. State
lives in signals.

## Who may change what

| Card | Changes only |
|---|---|
| b8-02b | `src/launch.rs`, `tests/launch.rs` |
| b8-02c | `src/tabs/{portfolio,insights,markets}.rs`, `src/charts/`, `tests/tabs.rs` |
| b8-02d | `src/sheets/{asset,earnings,add}.rs`, `tests/sheets.rs` |

No card touches `lib.rs`, `nav.rs`, `shell.rs`, `theme.rs`, `data.rs`, `icons.rs`,
`src/widgets/`, `src/tabs/mod.rs`, `src/sheets/mod.rs`, `tests/common/`,
`tests/shell.rs`, `README.md` or this file. A card that needs a change there stops
and reports it. The conductor updates `README.md` and the State column after each
merge.

Order:

- **b** waits for the `shader_view` widget, which does not exist yet.
- **c and d can run at the same time**, because what both use is already here:
  `src/widgets/`, and the props of `ValueChart`. Card d calls `ValueChart` and
  never edits `src/charts/`; card c replaces its drawing and never its props.
- `ValueChart` is the only shared chart. The small lines are on the Markets tab
  only, the donut and the dividend bars on Insights only, and the earnings columns
  in the asset sheet only, so card d draws those in `sheets/earnings.rs`.

Two names in the placeholders must stay:

- `ENTER_LABEL` in `launch.rs` is the accessibility label of the one control that
  enters the app. Card b may change its text, not its meaning: every app test goes
  in through it.
- The header's add button is "Add transaction"; `tests/common/` knows the tabs by
  it.

## Moving around

```
ShowcaseApp: native_sheet_host( navigator )
    LaunchScreen --enter_app()--> Shell     (replaced, no way back)
    Shell --open(Sheet)--> OS sheet, or a page where the OS has none
```

- `AppNav` is cheap to clone. `LaunchScreen` has it as `nav`, a tab body as
  `props.nav`.
- `nav.open(Sheet::Asset(id))` opens an asset, `nav.open(Sheet::Add(None))` the Add
  screen with nothing chosen. The header's add button already does the latter.
- One sheet is up at a time. `open` does nothing while one is, whether that one is
  an OS sheet or a page.

## Inside a sheet

A sheet's body is a component with a `scope: SheetScope`.

- `scope.close()` closes the sheet.
- `scope.replace(sheet)` closes it and then opens another: the asset sheet's "Add
  transaction" button is `scope.replace(Sheet::Add(Some(id)))`.
- The body sits on the black ground that `SheetBody` paints, with cards in
  `theme::SHEET`. The earnings panel is the exception: `Earnings` paints
  `theme::SHEET` as its own ground.
- The body always offers a way to close: a page has no grabber to pull.
- `Earnings` is not a `Sheet`. `AssetSheet` shows it in its own place, with a way
  back.
- The star in the asset sheet's header is the sheet's own signal. It does not
  change the Watchlist on the Markets tab, and it is forgotten with the sheet.
- An OS sheet's body reaches the app through signals and `scope`, not through a
  parent's state.
- One finger reaches an OS sheet's body, and the sheet takes a vertical drag that
  no scroll view uses.

### Add: an OS sheet or a page

An OS control inside an OS sheet's Frust body is not shown: a hosted surface does
not publish the platform views in it (`crates/frust-core/src/hosted_surface.rs`),
and it fails without a message. Overlays registered in the body are dropped too.
OS controls work only on a page.

So Bought/Sold and the date can be drawn in an OS sheet, or be OS controls on a
page. The owner's ruling is pending, and `nav::ADD_OPENS_AS` is the one place that
holds it:

| Value | Add opens as | Bought/Sold and date |
|---|---|---|
| `OpensAs::OsSheet` (now) | an OS sheet | drawn |
| `OpensAs::Page` | a page that slides up over the tabs | `native_segmented`, `native_date_picker` |

`sheets/add.rs` is the body either way, with the same `asset` and `scope` props.
The conductor sets the constant before card d starts; card d builds the matching
controls and touches nothing else.

## A tab's body

- It starts under the header, 104 px down on the design's screen, and runs to the
  bottom edge. On iOS the tab bar floats over it: keep `safe_area(..).top(false)`
  inside the scroller, as the placeholders do.
- Keep `props.scroll` on its vertical scroller. The shell uses it to put the body
  back where it was when its tab is chosen again, and to scroll to the top on a
  second tap.
- The shell builds a body anew each time its tab is chosen. Only the scroll
  position comes back by itself: what else should survive, such as the chosen
  range or an open row, goes in the tab's `PortfolioState`, `InsightsState` or
  `MarketsState` as a signal, with a hand-written `Default`.
- `MarketsHeader` is the middle of the header on the Markets tab, and shares
  `MarketsState::query` with the body.

## Shared pieces

- `RangeControl { selected, ground }`: `theme::PANEL` over a tab's wash,
  `theme::SHEET` on a black page.
- `LetterDisc::row(asset)`, `::header(asset)`, `::count(n)`.
- `DisclosureRow { title, figure, tone, height, open, body }`: `body` is a
  component. `ValueRow` is the same row without a body, for the asset sheet's
  Earnings row; `DetailText` is the sentence under an Insights row.
- `ValueChart { path, height, scrub }`: `scrub` is `None` unless a finger is on the
  chart. Clear it when the range changes.
- `PricePath::reading(scrubbed)` gives a chart page all its words, for the whole
  range or for one sample. A `Tone` says whether a figure is a gain or a loss;
  `theme::tone_color` gives its colour.
