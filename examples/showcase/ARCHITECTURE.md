# Portfolio: architecture

How the app's code is organised, and why. The app is small: six screens, sample
data, no network. Its structure is the one we recommend for a Frust app of this
size: **a folder per feature, and a thin MVVM inside each**.

## Two layers

| Layer | Holds | Where |
|---|---|---|
| UI | A **view** and a **view model** for each screen, the shared widgets, the theme | `src/features/`, `src/ui/`, `src/theme.rs`, `src/shell.rs`, `src/routing.rs` |
| Data | The **models**, the **repository** that hands them out, and how a model is written | `src/data/` |

There is no third layer between them: no use cases, no second set of types for
the UI, no interface per feature. A view model calls the repository directly.

The dependencies run one way:

```
view  ->  view model  ->  repository  ->  models
```

Nothing points back. A model knows no repository, the repository knows no view
model, and a view model builds no widget. `data/format.rs` stands beside this
line: it turns a model into words, and views and view models both call it.

## A view

A view is one `Component` for a screen, with all of its UI inside
`Component::build`. No function returns a view; a part of a screen that needs a
name is a small private component in the same file. A view reads its view model
and calls its methods, and it never asks the repository for anything.

From `features/portfolio/view.rs`:

```rust
pub struct PortfolioView {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub vm: PortfolioViewModel,
}

impl Component for PortfolioView {
    type State = ();

    fn init(&self) {
        // A scrub ends with the body it began in.
        self.vm.end_scrub();
    }

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let path = vm.path();

        let holdings = vm.holdings().into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, holding| {
                let nav = self.props.nav.clone();
                let id = holding.asset.id;
                rows.child(component(AssetRow {
                    disc: LetterDisc::row(&holding.asset),
                    name: holding.asset.name,
                    line: None,
                    figure: holding.figure,
                    tone: holding.tone,
                    on_press: Some(Rc::new(move || nav.open(Sheet::Asset(id)))),
                }))
            },
        );
        // ...
    }
}
```

What stays in a view: layout, colours, type, and state that is only visual and
belongs to one widget, such as a scroll position, an animation or the size a
control takes on this OS.

## A view model

A view model is a plain struct of signals, with the methods that change them
and the values derived from them. It builds no widget. Because signals are
`Copy`, the struct is `Copy` too: a view hands it to its parts by value, and
every copy is the same state.

From `features/portfolio/view_model.rs`:

```rust
#[derive(Clone, Copy)]
pub struct PortfolioViewModel {
    repo: Repository,
    /// The time the chart covers. The range control writes it.
    pub range: RwSignal<Range>,
    /// What the holdings' figure column shows.
    figure: RwSignal<HoldingFigure>,
    /// The chart's scrubbed sample: `None` unless a finger is on the chart.
    /// The chart writes it.
    pub scrub: RwSignal<Option<usize>>,
}

impl PortfolioViewModel {
    /// The portfolio's value over the chosen range.
    pub fn path(&self) -> PricePath {
        self.repo.portfolio_path(self.range.get())
    }

    /// Moves the figure column to its next figure.
    pub fn show_next_figure(&self) {
        self.figure.update(|figure| *figure = figure.next());
    }

    // ...
}
```

- A method that reads a signal with `get` is tracked: the component that calls
  it in `build` is built again when the signal changes. That is the whole
  binding between a view and its view model.
- A signal is public where a control writes it directly: `RangeControl` takes
  the range's signal, `ValueChart` the scrub's, a `DisclosureRow` its `open`.
  Other state is private and changes through a method. `AddTransactionViewModel`
  is the exception: all five of its signals are public, because the page's tests
  write them as the OS controls would.
- A view model is tested without a view. Each `view_model.rs` ends with tests
  that make one from `&MockRepository`, call its methods and read the result.

Who keeps a view model decides how long its state lives:

| View model | Kept by | Lives |
|---|---|---|
| `PortfolioViewModel`, `InsightsViewModel`, `MarketsViewModel` | `Shell`, in its state | as long as the tabs: a tab's body is built anew each time its tab is chosen, its view model is not |
| `AssetDetailViewModel` | `AssetDetailView`, in its state | as long as the sheet; the detail and the earnings share it |
| `AddTransactionViewModel` | `AddTransactionView`, as its state | as long as the page; the form, the list of assets and the date wheels share it |

The launch screen has no view model. Its state is a compiled shader, an
animation's progress and an email form that nothing else reads, so it stays in
`LaunchView`.

## The repository

`data/repository.rs` holds one trait, `PortfolioRepository`: the only way the
app gets its figures.

```rust
pub trait PortfolioRepository: Sync {
    /// Every asset the app knows, largest holding first.
    fn assets(&self) -> Vec<Asset>;

    /// The asset's price over `range`.
    fn price_path(&self, id: AssetId, range: Range) -> PricePath;

    /// The assets whose name or ticker contains `query`, whatever its case. A
    /// blank query finds nothing.
    fn search(&self, query: &str) -> Vec<AssetId>;

    // ... sixteen methods in all
}

pub type Repository = &'static dyn PortfolioRepository;
```

`data/mock.rs` has its only implementation, `MockRepository`, which answers
from the sample tables. The root component provides it once, as context
(`app.rs`):

```rust
fn init(&self) -> AppState {
    // The one line that says where the app's figures come from.
    // `data::repository()` reads it back where a view model is made.
    provide_context::<Repository>(&MockRepository);
    AppState { nav: AppNav::new() }
}
```

A view model is given the repository when it is made. The component that keeps
it reads the context in its `init` with `data::repository()` and passes it on:

```rust
vm: AssetDetailViewModel::new(repository(), self.asset),
```

That call is the only thing a view does with the repository.

- The methods are synchronous and return values, not results: the data is in
  memory. There is no loading state and no error type, because nothing here can
  be slow or fail.
- Formatting is not the repository's work. It returns models; `data/format.rs`
  writes them.
- `data::repository()` gives the sample data to a tree that was given no
  repository. That lets a test mount one screen without the app around it.

## Where a backend would plug in

1. Write a second implementation of `PortfolioRepository`.
2. Provide it in `app.rs` in place of `&MockRepository`.

No view and no view model changes for that. Three things would change with it,
and each is local:

- The models hold `&'static str`, because every string of the sample is a
  literal. Text from a server needs `String`.
- A slow or failing source needs `async` methods that return a `Result`, and
  each view model then needs a signal for "loading" and "failed". Add them
  then, to the view models that need them.
- `data::repository()` falls back to the sample data. An app with a backend
  would make that an `expect`, and provide a fake repository in its tests.

## When to add a domain layer

Not for an app like this one. Add a layer of use cases between the view models
and the repositories when:

- the same logic is needed by several features, and would otherwise be copied
  from one view model to the next;
- one action reads or writes several repositories and has rules of its own
  (an order that checks a balance, places a trade and records it);
- the types a server sends are not the types the screens should work with.

Until then a use case would only forward a call, and a second set of types
would only be copied field by field.

## File map

```
src/
  lib.rs                 the modules, and frust::app!, which installs the theme
  main.rs                the desktop preview's entry
  app.rs                 ShowcaseApp: provides the repository, hosts the navigator
  routing.rs             AppNav, Sheet, SheetScope, OpensAs: every way to move
  routing/sheet_body.rs  which view a Sheet shows, and the sheet's ground
  shell.rs               the tab shell: the OS tab bar, the washes, the header
  shell/tab.rs           Tab, TabProps
  theme.rs               palette, type scale, radii, metrics, the theme
  data/
    models.rs            Asset, AssetId, Range, PricePath, Slice, Quarter, Tone, ...
    repository.rs        PortfolioRepository, Repository
    mock.rs              the sample tables, the seeded price paths, MockRepository
    format.rs            money, percent, dates, the words of a chart reading
  features/
    launch/              view.rs, launch_shader.wgsl
    portfolio/           view.rs, view_model.rs
    insights/            view.rs, view_model.rs, donut.rs, dividends.rs
    markets/             view.rs, view_model.rs
    asset_detail/        view.rs, view_model.rs, earnings.rs
    add_transaction/     view.rs, view_model.rs, keypad.rs, chooser.rs, wheels.rs, tests.rs
  ui/
    widgets/             RoundButton, PillButton, RangeControl, LetterDisc,
                         DisclosureRow, ValueRow, DetailText, AssetRow, FigureSwitch
    charts/              ValueChart (value.rs), SmallLine (small_line.rs)
    icons.rs             line icons and the tab icons' bytes
tests/                   the whole app without a window, one file per part
```

- A feature's `mod.rs` re-exports what the rest of the app and the tests use of
  it: its view, its view model and the types the view model's methods return.
- A widget or chart that one screen uses lives in that screen's folder. One
  that two screens use lives in `ui/`.
- `theme.rs` is one file: the constants and the theme built from them.
  Splitting it would only add paths.
- The split of `data/`: `models.rs` says what a thing is (its fields, and the
  arithmetic on them), `format.rs` how it is written, `mock.rs` which things
  the sample has. A method that looks into the sample tables, such as
  `AssetId::asset()` or `Asset::path()`, is defined in `mock.rs`; the tests
  use these to say what a screen should show.

### Two exceptions

`features/insights/donut.rs` and `dividends.rs` read the sample tables
(`mock::ALLOCATION`, `mock::DIVIDENDS`) themselves and not through
`InsightsViewModel`. `Donut` takes only the selection's signal and
`DividendBars` takes nothing, and their unit tests mount them that way. With a
backend they would take the slices and the months as props.

## Moving around

```
ShowcaseApp: native_sheet_host( navigator )
    LaunchView --enter_app()--> Shell     (replaced, no way back)
    Shell --open(Sheet)--> OS sheet, or a page where the OS has none
```

- `AppNav` is cheap to clone. `LaunchView` has it as `nav`, a tab's view as
  `props.nav`.
- `nav.open(Sheet::Asset(id))` opens an asset, `nav.open(Sheet::Add(None))` the Add
  screen with nothing chosen. The header's add button does the latter.
- One sheet is up at a time. `open` does nothing while one is, whether that one is
  an OS sheet or a page.

## Inside a sheet

A sheet's view is a component with a `scope: SheetScope`.

- `scope.close()` closes the sheet.
- `scope.replace(sheet)` closes it and then opens another: the asset sheet's "Add
  transaction" button is `scope.replace(Sheet::Add(Some(id)))`.
- `scope.hold_back(action)` is for a view that shows a screen in its own place.
  While it holds, Back on a page runs `action` and the page stays, and the page
  refuses the edge swipe. `scope.release_back()` gives Back to the page again.
  `AssetDetailView` holds it while the earnings show, `AddTransactionView` while
  the assets or the date's wheels show; the action returns to what was there
  before.
- In an OS sheet both calls do nothing. On Android the OS sheet's own Back closes
  the sheet, from the earnings too, and the app cannot change that.
- The view sits on the black ground that `SheetBody` paints, with cards in
  `theme::SHEET`. The earnings panel is the exception: `EarningsView` paints
  `theme::SHEET` as its own ground.
- The view always offers a way to close: a page has no grabber to pull.
- The earnings are not a `Sheet`. `AssetDetailView` shows `EarningsView` in its
  own place, with a way back.
- The star in the asset sheet's header is a signal of `AssetDetailViewModel`. It
  does not change the Watchlist on the Markets tab, and it is forgotten with the
  sheet.
- An OS sheet's view reaches the app through its view model and `scope`, not
  through a parent's state.
- **The asset chooser of the Add screen is a list in the form's own place**, as
  the earnings take the place of the asset's detail. It is not a system select
  and not a menu: an OS sheet's body drops both. `AddTransactionViewModel::screen`
  says which `Screen` shows: the form, the assets or the date. A tap on the Asset
  row shows the list. A tap on an asset writes the chosen asset and returns to
  the form; the list's back button only returns. The form is torn down while
  another screen shows, which is why the amount, Bought or Sold, the date and the
  asset are in the view model and not in the form.
- One finger reaches an OS sheet's body, and the sheet takes a vertical drag that
  no scroll view uses.

### Add: an OS sheet or a page

An OS control inside an OS sheet's Frust body is not shown: a hosted surface does
not publish the platform views in it (`crates/frust-core/src/hosted_surface.rs`),
and it fails without a message. Overlays registered in the body are dropped too.
OS controls work only on a page.

So Bought/Sold and the date can be drawn in an OS sheet, or be OS controls on a
page. The app shows Add as a page; `routing::ADD_OPENS_AS` is the one place that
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

`features/add_transaction/view.rs` is the body either way, with the same `asset`
and `scope` props. It has only the controls of `OpensAs::Page`: with the other
value they would not show.

**The date.** `DateControl::HERE`, in the view, is the one place that says where it
is chosen:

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

## A tab's view

- It starts under the header, 104 px down on the design's screen, and runs to the
  bottom edge. On iOS the tab bar floats over it: keep `safe_area(..).top(false)`
  inside the scroller, as the three views do. The shell fades the rows out behind
  the bar; a view draws no fade. On Android the bar stands under the view and the
  bottom inset is 0, so there is none there.
- The shell also fades the first 12 px of the view in under the header, on every
  platform: it draws the wash's own colour there again, solid to clear, over the
  rows and under no finger. The height is `TOP_FADE` in `shell.rs`; the theme has
  no token for it.
- Keep `props.scroll` on its vertical scroller. The shell uses it to put the view
  back where it was when its tab is chosen again, and to scroll to the top on a
  second tap.
- The shell builds a view anew each time its tab is chosen. The scroll position
  comes back by itself; what else should survive, such as the chosen range or an
  open row, is a signal of the tab's view model.
- `MarketsHeader` is the middle of the header on the Markets tab, and shares
  `MarketsViewModel` with the body: the field writes the search text, the body
  reads the rows it finds.

## Shared pieces

- `RoundButton { icon, label, ink, icon_size, on_press }`: 44 px. The header's add
  button, back and the star in the asset sheet, close in Add and the earnings.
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
  `theme::HOLDING_ROW` for one asset, on the Portfolio and Markets tabs and in the
  Add screen's list. `line` is `None` without a small line, `on_press` is `None`
  for a row that is no button.
- `FigureSwitch { shown, on_press }`: names the figure column of a list, and a tap
  asks for the next.
- `ValueChart { path, height, scrub }`: `scrub` is `None` unless a finger is on the
  chart. Only the chart writes it.
- `PricePath::reading(scrubbed)` gives a chart page all its words, for the whole
  range or for one sample. A `Tone` says whether a figure is a gain or a loss;
  `theme::tone_color` gives its colour.
- `format::TODAY`, `days_before_today(days)` and `date_label(year, month, day)`,
  which gives "Dec 29, 2026". Months count from 1, as in the plugin's `CivilDate`.

## Tests

- A view model's tests are in its `view_model.rs`; a widget's or a chart's are in
  its file; the sample data's are in `data/mock.rs` and `data/format.rs`.
- `features/add_transaction/tests.rs` tests the Add page with each OS's way to
  choose the date. It is a child module of the view, so it sees the view's
  private parts.
- `tests/` runs the whole app from `ShowcaseApp`, one file per part, with the
  helpers in `tests/common/`.

Three names the tests rely on must stay:

- `ENTER_LABEL` in `features/launch` is the label of the one control on the launch
  screen's first view that enters the app, "Continue with phone". Every app test
  goes in through it. The email form's "Continue" calls `enter_app` too, under its
  own label.
- The header's add button is "Add transaction"; `tests/common/` knows the tabs by
  it.
- The Add page has a button "Close"; `tests/shell.rs` leaves the page by it.

The launch background animates for ever, so `launch()` in `tests/common/` runs a
fixed 200 frames, past the entrance, and a test on that screen pumps frames too:
`pump_and_settle` panics there. After `enter()` it works, because entering tears
the launch screen down.

A `Tester` shapes text in the fonts that were registered before it was made. A
test that measures text passes `theme::theme()` in its options, or calls
`theme::font_family()` first: both register the bundled font.
