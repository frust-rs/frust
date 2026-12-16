# i18n Gates

The manual device checklist for the internationalization plugin.

Owning crates: `frust-i18n`, `frust-material-i18n`

Read when: verifying localisation, formatting or the Material strings on a device.

## i18n manual test (desktop + Android + iOS)

A device gate for `frust-i18n` (`plugins/i18n`), against an app depending on the plugin per
`plugins/i18n/README.md` §2 — the full checklist (compile-time-validation failures, negotiation +
fallback, persistence recipe) is that README's §9, not repeated here:

- **Add Plugin dialog:** clean scaffold builds with zero hand edits, both platforms.
- **playground i18n page:** the language switcher re-renders every section across en/de/ja; the
  plural stepper resolves the correct CLDR category per locale (`ja` has no `[one]` arm); the
  currency/date table renders locale-correct output; the system-locale readout matches the device's
  actual setting.
- **Zoned times and ranges:** a booking instant renders in `Asia/Makassar` and in UTC through
  `DATETIME(timeZone: ...)`; time and date ranges read correctly (shared day period once, `～` in
  ja).
- **Relative day, units, lists:** today / tomorrow / yesterday in th and ja; 90 minutes as `1.5 hr`;
  lists and language endonyms in their own script.
- **th-TH calendar and compact numbers:** the Buddhist-era year by default (CLDR 49 default for
  `th`, `th-TH` and `en-TH`, kept deliberately) and the Gregorian year with `DateTimeOptions {
  calendar: Some(Calendar::Gregorian), .. }`; compact numbers localised (`1.2K` / `1.2万`). Observed
  in the playground i18n page's *Formatting (new)* section.
- **Material strings switch:** the playground's *Material strings* sample and the material3-demo
  theme page's English/ไทย toggle — dialog Cancel/OK, snackbar Dismiss a11y, time-picker AM/PM and
  calendar month names follow the locale.
- **No visible tofu.** Interpolated text must render with **no visible tofu boxes** — the default
  FSI/PDI bidi isolation marks (`U+2068`/`U+2069`) are invisible by design; a visible box is a
  finding, not an accepted degrade. The escape hatch is `LocaleSet::with_isolating(false)` plus a
  new [LIMITATIONS.md](../LIMITATIONS.md) entry, never silently dropping isolation.

Keep this checklist in sync with `plugins/i18n/README.md` §9.
