# frust-material-i18n

Localized Material widget strings that follow the active
[`frust-i18n`](https://github.com/frust-rs/frust/tree/main/plugins/i18n) locale.

`frust-material` ships every label and accessibility string as a
`MaterialStrings` theme extension (English by default) and, as a design-system
plugin, cannot depend on `frust-i18n`. This bridge crate depends on both.

```rust
fn build(&self, state: &mut State) -> impl View<State> {
    // Tracked read of the locale: each `set_locale` rebuilds this component
    // and provides the matching table to everything below it.
    frust_material_i18n::provide_localized_strings(&state.i18n);
    /* the app tree */
}
```

That one call is the whole recipe. Material widgets resolve their strings from
the provided theme when their views are created, so the rebuild a `set_locale`
triggers relabels every widget below it: dialogs, pickers, the navigation rail,
badges, the FAB menu, snackbars and chips alike. No shell theme push is needed.

- `provide_localized_strings(&I18n)` re-provides the ambient `Theme` with the
  active language's table (the Material baseline when no theme is provided).
- `localized_theme(theme, &I18n)` does the same for an app that manages the
  shell theme itself (`set_app_theme`) and wants that theme to carry the same
  table.
- `material_strings_for(&Locale)` returns the table directly. An unsupported
  language gives `MaterialStrings::ENGLISH`.

Chinese is keyed by script: `zh`, `zh-CN`, `zh-SG` and `zh-Hans` get the
Simplified table. `zh-Hant`, `zh-TW`, `zh-HK` and `zh-MO` have no table yet and
fall back to English (with one logged warning) rather than receiving Simplified
strings.

Month and weekday names are read from CLDR (through ICU4X), not hand-written.

## Native review status

| Language | Status |
|----------|--------|
| en | reviewed |
| th | machine-drafted, pending native review |
| vi | machine-drafted, pending native review |
| ja | machine-drafted, pending native review |
| es | machine-drafted, pending native review |
| de | machine-drafted, pending native review |
| fr | machine-drafted, pending native review |
| zh-Hans | machine-drafted, pending native review |

Weekday initials are hand-written per language; CLDR has no narrow weekday
length in ICU4X's field sets.

## License

MIT OR Apache-2.0.
