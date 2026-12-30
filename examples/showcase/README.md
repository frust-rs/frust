# Portfolio (`examples/showcase`)

A portfolio tracker that shows one split: the operating system draws the
navigation and the sheets, and Frust draws everything between them, in the same
screens. The app has a launch screen, three tabs (Portfolio, Insights, Markets)
and two sheets (a holding, and Add transaction).

The launch screen, the shell, the three tabs, their charts and the two sheets are in
place.

The code is organised by feature, with a thin MVVM in each: a screen is a view
and a view model in `src/features/<screen>/`, and the figures come from one
repository in `src/data/`. `ARCHITECTURE.md` explains the structure, gives the
file map, and says when an app needs more than this.

- **Launch:** a shader fills the screen and opens out of black while the headline
  and the two buttons arrive; "Continue with email" swaps the buttons for an email
  field. With reduced motion the picture is still and already open.

- **Portfolio:** the value and its change, a chart that reads any point under a
  finger, a choice of range, and the holdings, whose figure column switches
  between today's change, the value and the total gain.
- **Insights:** a ring of the allocation whose parts can be chosen, and four rows
  that unfold: dividends by month, total profit, the comparison with the index and
  the biggest drop.
- **Markets:** a search field in the header, the market's status, three index
  cards, and the Watchlist, Stocks and Crypto lists, whose figure column shows
  today's change or the price.
- **A holding:** its price with the same chart and choice of range, what is owned
  and the total gain, and rows for the earnings, the rating and the market cap. The
  earnings take the sheet's place: expected and actual figures for five quarters.
- **Add transaction:** bought or sold, an amount typed on a drawn keypad, the asset
  and the date. The app is a sample: the button only closes the screen.

The design is this project's own. Every company, coin and ticker is invented,
the index names are generic, and all figures are sample data in
`src/data/mock.rs`: the app uses no network.

## Who draws what

| Part | Kind | Built with |
|---|---|---|
| Bottom navigation (three tabs) | OS | `native_scaffold(..).tabs(..)` from `frust-native-widgets` |
| Holding container | OS | `show_native_sheet_view` with a Frust body |
| Add transaction container | drawn | a page of the `navigator` |
| Bought / Sold, date | OS | `native_segmented` and `native_date_picker` from `frust-native-widgets` |
| Launch background | drawn | `shader_view` with a WGSL shader; the app sets how far it has opened with `.set_float(0, ..)` |
| Tab content change | drawn | `pattern_switcher`, shared axis X, keyed on the selected tab |
| Charts (value line with scrub, small lines, donut, bars, earnings columns) | drawn | `frust-charts` where it fits, `frust::canvas` otherwise |
| Everything else (headers, lists, range control, disclosures, keypad, email field) | drawn | base widgets with the app's own theme |

The app installs no design system: `src/theme.rs` is its whole look, on the base
widgets. The type is Inter, bundled in `assets/fonts` with its licence
(`OFL.txt`), with tabular figures everywhere.

**A limit:** an OS control placed in an OS sheet's Frust body is not shown. That is
why Add transaction, which has two, is a page and not an OS sheet.

**Desktop preview:** the desktop has no OS bottom navigation and no OS sheet with
a Frust body. `frust-native-widgets` draws the tab bar there, and a sheet opens
as a page that slides up. macOS has its own segmented control and date picker;
Linux and Windows have neither. Judge the OS parts on a phone.

## Run

A standalone workspace, outside the root graph: run everything from this
directory. `frust` is the CLI from `crates/frust-cli`.

- **Desktop:** `cargo run`
- **Android device:** `frust run -d <device>`, with a device from `frust devices`,
  or `frust build apk --debug` for an installable file
  (add `--target-platform android-arm64` if only that Rust target is installed)
- **iOS device or simulator:** `frust run -d <device>`; boot a simulator first.
  A device needs your own signing team in `ios/`

A CLI built from a checkout may write an absolute path into
`android/gradle.properties`. Restore that file before you commit.

## Test

```
cargo test --no-fail-fast
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The files in `tests/` run the whole app without a window at 390x844, one file per
part; the data, the view models, the navigation and the shared widgets have their
own tests beside them. `scripts/gen_tab_icons.py` redraws the tab icons.
