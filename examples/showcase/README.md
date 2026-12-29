# Portfolio (`examples/showcase`)

A portfolio tracker that shows one split: the operating system draws the
navigation and the sheets, and Frust draws everything between them, in the same
screens. The app has a launch screen, three tabs (Portfolio, Insights, Markets)
and two sheets (a holding, and Add transaction).

This is the app's skeleton. The shell, the theme, the sample data, the icons and
the sheet contract are in place; the launch screen, the tab bodies, the charts
and the sheet bodies are placeholders. `ARCHITECTURE.md` says which file each of
them goes in.

The design is this project's own. Every company, coin and ticker is invented,
the index names are generic, and all figures are sample data in `src/data.rs`:
the app uses no network.

## Who draws what

| Part | Kind | Built with |
|---|---|---|
| Bottom navigation (three tabs) | OS | `native_scaffold(..).tabs(..)` from `frust-native-widgets` |
| Holding and Add transaction containers | OS | `show_native_sheet_view` with a Frust body |
| Bought / Sold, date | see below | |
| Launch background | drawn | a shader |
| Tab content change | drawn | `pattern_switcher`, shared axis X, keyed on the selected tab |
| Charts (value line with scrub, small lines, donut, bars, earnings columns) | drawn | `frust-charts` where it fits, `frust::canvas` otherwise |
| Everything else (headers, lists, range control, disclosures, keypad, email field) | drawn | base widgets with the app's own theme |

The app installs no design system: `src/theme.rs` is its whole look, on the base
widgets. The type is Inter, bundled in `assets/fonts` with its licence
(`OFL.txt`), with tabular figures everywhere.

**A limit:** an OS control placed in an OS sheet's Frust body is not shown. The app
therefore draws those controls, or shows that screen as a page.

**Desktop preview:** the desktop has no OS bottom navigation and no OS sheet with
a Frust body. `frust-native-widgets` draws the tab bar there, and a sheet opens
as a page that slides up. Judge the OS parts on a phone.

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
part; the data, the navigation and the shared widgets have their own tests beside
them. `scripts/gen_tab_icons.py` redraws the tab icons.
