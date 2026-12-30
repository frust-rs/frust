# Portfolio: architecture

How the modules fit together, and which file belongs to whom while the screens
are being filled in.

## Modules

| File | Holds | State |
|---|---|---|
| `src/lib.rs` | `ShowcaseApp`: the OS sheets' host around the navigator; the app entry | done, shared |
| `src/nav.rs` | `AppNav`, `Sheet`, `SheetScope`, `ADD_OPENS_AS`: every way to move | done, shared |
| `src/shell.rs` | The OS tab bar, the fades under the header and behind the bar, the washes, the header, the tab change | done, shared |
| `src/theme.rs` | Palette, type tokens, radii, metrics, the theme | done, shared |
| `src/data.rs` | Sample data, price paths, figures in words | done, shared |
| `src/icons.rs` | Line icons and the tab icons' bytes | done, shared |
| `src/widgets/` | `RoundButton`, `PillButton`, `RangeControl`, `LetterDisc`, `DisclosureRow`, `ValueRow`, `DetailText`, `AssetRow`, `FigureSwitch` | done, shared |
| `src/tabs/mod.rs` | `Tab`, `TabProps` | done, shared |
| `src/sheets/mod.rs` | Which body a sheet has, and its ground | done, shared |
| `src/launch.rs` | `LaunchScreen`, `ENTER_LABEL`: the shader background, the headline, the two ways in, the email form | done, card b |
| `src/launch_shader.wgsl` | The launch background's shader, read through `shader_view`; value 0 is how far it has opened | done, card b |
| `src/tabs/{portfolio,insights,markets}.rs` | The tab bodies | done, card c |
| `src/charts/value.rs` | `ValueChart`: the value line and its scrub | done, card c |
| `src/charts/donut.rs` | `Donut`: the allocation ring | done, card c |
| `src/charts/small_line.rs` | `SmallLine`: a row's or an index card's line; it keeps the capacity it was mounted with | done, card c |
| `src/charts/dividends.rs` | `DividendBars`: a bar for each month | done, card c |
| `src/sheets/asset.rs` | `AssetSheet`: one asset, or its earnings in the same place | done, card d |
| `src/sheets/earnings.rs` | `Earnings`: the quarters' columns and figures | done, card d |
| `src/sheets/add.rs` | `AddSheet`: the form, its draft, and `DateControl`, which says where the date is chosen | done, card d |
| `src/sheets/add/chooser.rs` | `Chooser`: the list of assets, in the form's place | done, card d |
| `src/sheets/add/wheels.rs` | `Wheels`: the date picker, in the form's place on Android | done, card d |
| `src/sheets/add/keypad.rs` | `Keypad`, and the rules it edits an `Amount` by | done, card d |
| `src/sheets/add/tests.rs` | The Add page's tests, with each OS's way to choose the date | done, card d |
| `tests/common/`, `tests/shell.rs` | The test helpers and the shell's tests | done, shared |

Every screen is one `Component` with its UI inside `Component::build`; a piece
used twice is a component of its own, never a function that returns a view. State
lives in signals.

## Who may change what

| Card | Changes only |
|---|---|
| b8-02b | `src/launch.rs`, `src/launch_shader.wgsl`, `tests/launch.rs` |
| b8-02c | `src/tabs/{portfolio,insights,markets}.rs`, `src/charts/`, `tests/tabs.rs` |
| b8-02d | `src/sheets/{asset,earnings,add}.rs`, `src/sheets/add/`, `tests/sheets.rs` |

No card touches `lib.rs`, `nav.rs`, `shell.rs`, `theme.rs`, `data.rs`, `icons.rs`,
`src/widgets/`, `src/tabs/mod.rs`, `src/sheets/mod.rs`, `tests/common/`,
`tests/shell.rs`, `README.md` or this file. A card that needs a change there stops
and reports it. The conductor updates `README.md` and the State column after each
merge.

Card b8-02e, the conductor's pass over the shared files after the tab bodies:
`AssetRow` and `FigureSwitch` moved to `src/widgets/`, the shell fades the body
in under the header, and `README.md` and this file were brought up to date.

Order:

- **b** is built on a base that includes the `shader_view` widget. Its files are
  `src/launch.rs`, `src/launch_shader.wgsl` and `tests/launch.rs`.
- **c and d can run at the same time**, because what both use is already here:
  `src/widgets/`, the tokens, the data, and the props of `ValueChart`. Card d calls
  `ValueChart` and never edits `src/charts/`; card c replaced its drawing and kept
  its props.
- `ValueChart` is the only shared chart. The small lines are on the Markets tab
  only, the donut and the dividend bars on Insights only, and the earnings columns
  in the asset sheet only, so card d draws those in `sheets/earnings.rs`.

Three names the tests rely on must stay:

- `ENTER_LABEL` in `launch.rs` is the label of the one control on the launch
  screen's first view that enters the app, "Continue with phone". Every app test
  goes in through it. The email form's "Continue" calls `enter_app` too, under its
  own label.
- The header's add button is "Add transaction"; `tests/common/` knows the tabs by
  it.
- The Add sheet has a button "Close"; `tests/shell.rs` leaves the sheet by it.

The launch background animates for ever, so `launch()` in `tests/common/` runs a
fixed 200 frames, past the entrance, and a test on that screen pumps frames too:
`pump_and_settle` panics there. After `enter()` it works, because entering tears
the launch screen down.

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
- `scope.hold_back(action)` is for a body that shows a screen in its own place.
  While it holds, Back on a page runs `action` and the page stays, and the page
  refuses the edge swipe. `scope.release_back()` gives Back to the page again.
  `AssetSheet` holds it while the earnings show, `AddSheet` while the assets or the
  date's wheels show; the action returns to what was there before.
- In an OS sheet both calls do nothing. On Android the OS sheet's own Back closes
  the sheet, from the earnings too, and the app cannot change that.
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
- **The asset chooser of the Add screen is a list in the form's own place**, as
  `Earnings` takes the place of the asset sheet's body. It is not a system select
  and not a menu: an OS sheet's body drops both. `AddSheet` keeps a signal of which
  `Screen` shows: the form, the assets or the date. A tap on the Asset row shows
  the list. A tap on an asset of it (`AssetId::ALL`) writes the chosen asset and
  returns to the form; the list's back button only returns. The form is torn down
  while another screen shows, so the amount, Bought or Sold, the date and the asset
  are signals of `AddSheet` (its `Draft`), not of the form.
- One finger reaches an OS sheet's body, and the sheet takes a vertical drag that
  no scroll view uses.

### Add: an OS sheet or a page

An OS control inside an OS sheet's Frust body is not shown: a hosted surface does
not publish the platform views in it (`crates/frust-core/src/hosted_surface.rs`),
and it fails without a message. Overlays registered in the body are dropped too.
OS controls work only on a page.

So Bought/Sold and the date can be drawn in an OS sheet, or be OS controls on a
page. The app shows Add as a page; `nav::ADD_OPENS_AS` is the one place that
holds the choice:

| Value | Add opens as | Bought/Sold and date |
|---|---|---|
| `OpensAs::OsSheet` | an OS sheet | drawn |
| `OpensAs::Page` (now) | a page that slides up over the tabs | `native_segmented`, `native_date_picker` |

**The tab bar and a page.** The navigator keeps the shell mounted under a page, and
the OS bar is not part of what the page covers. So the shell gives the bar no tabs
while a page is up (`AppNav::page_is_up`), and all tabs again when the page starts
to close. This also covers a sheet the OS refused. Reading the plugin, an empty
list hides the bar on iOS, makes the Android view `GONE`, and removes the drawn
row; only the drawn one is tested. **How it looks on a phone is unverified**: check
that the bar goes and comes back without a jump of the page under it.

`sheets/add.rs` is the body either way, with the same `asset` and `scope` props. It
has only the controls of `OpensAs::Page`: with the other value they would not show.

**The date.** `DateControl::HERE` is the one place that says where it is chosen:

| OS | Date |
|---|---|
| iOS, macOS | `native_date_picker` in its row of the form |
| Android | the row says the date and opens `Wheels`, with `native_date_picker`, in the form's place: in the row it would push the keypad off the screen |
| others | the row says the date; there is no OS picker |

**Short screens.** A key is 66 px high, as in the design, where the window less its
insets is at least 710 px high: the keypad starts 364 px down, and the button takes
82 px at the foot. On anything shorter a key is 50 px, and the form fits from 646 px
up. Under that it scrolls, and only there it fades out over the button. `Form` reads
the height from the `WindowMetrics` context; `Keypad` picks its keys by the room it
is given.

## A tab's body

- It starts under the header, 104 px down on the design's screen, and runs to the
  bottom edge. On iOS the tab bar floats over it: keep `safe_area(..).top(false)`
  inside the scroller, as the three bodies do. The shell fades the rows out behind
  the bar; a body draws no fade. On Android the bar stands under the body and the
  bottom inset is 0, so there is none there.
- The shell also fades the first 12 px of the body in under the header, on every
  platform: it draws the wash's own colour there again, solid to clear, over the
  rows and under no finger. The height is `TOP_FADE` in `shell.rs`; the theme has
  no token for it.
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

- `RoundButton { icon, label, ink, icon_size, on_press }`: 44 px. The header's add
  button, back and the star in the asset sheet, close in Add and Earnings.
- `PillButton { label, height, fill, ink, on_press }`: as wide as its place. White
  or black at `theme::LAUNCH_BUTTON` on the launch screen, white at
  `theme::SHEET_BUTTON` at the foot of a sheet.
- `RangeControl { selected, ground }`: `theme::PANEL` over a tab's wash,
  `theme::SHEET` on a black page.
- `LetterDisc::row(asset)`, `::header(asset)`, `::count(n)`.
- `DisclosureRow { title, figure, tone, height, open, body }`: `body` is a
  component. `ValueRow` is the same row without a body, for the asset sheet's
  Earnings row; `DetailText` is the sentence under an Insights row.
- `AssetRow { disc, name, line, figure, tone, on_press }`: a row of
  `theme::HOLDING_ROW` for one asset, on the Portfolio and Markets tabs. `line` is
  `None` without a small line, `on_press` is `None` for a row that is no button.
- `FigureSwitch { shown, on_press }`: names the figure column of a list, and a tap
  asks for the next.
- `ValueChart { path, height, scrub }`: `scrub` is `None` unless a finger is on the
  chart. Only the chart writes it.
- `PricePath::reading(scrubbed)` gives a chart page all its words, for the whole
  range or for one sample. A `Tone` says whether a figure is a gain or a loss;
  `theme::tone_color` gives its colour.
- `data::TODAY`, `days_before_today(days)` and `date_label(year, month, day)`, which
  gives "Dec 29, 2026". Months count from 1, as in the plugin's `CivilDate`.
- Tokens one screen each asks for: `LAUNCH_GROUND` and `PLACEHOLDER_ON_LIGHT` (b);
  `EMPTY` for the search with no match (c); `LONG_NOTE`, `EARNINGS_RADIUS` and
  `QUARTER_RADIUS` for the earnings (d). `CAPTION` is for c and d.
