# Maintenance Recipes

Regenerating the Material assets and the shared locale test lock.

Owning crates: `frust-material`, `frust-widgets`, `frust-text`

Read when: regenerating Material icons or fonts, or writing a plugin test that touches the default
locale.

## Material asset regeneration

`frust-material`'s generated/bundled assets are checked in, not built by `build.rs`; regenerate by
hand when the source list changes:

- **Icons:** `python3 plugins/material/scripts/gen_icons.py` regenerates
  `plugins/material/src/icons.rs` from Google's `material-design-icons` SVGs (network fetch, cached
  under the gitignored `target/material-icons-cache/`); deterministic given the script's fixed icon
  list — a re-run with no source changes reproduces byte-identical output.
- **Fonts + NOTICE:** bundled Roboto Flex/Mono bytes live under `plugins/material/fonts/`;
  `plugins/material/NOTICE` and `FONTS-LICENSE` are hand-maintained, not generated — update both
  alongside any font or vendored-module change (see
  [PLUGINS_CODE_STANDARDS.md](../PLUGINS_CODE_STANDARDS.md)'s attribution-header convention).

## Locale test lock

A plugin test that sets or depends on the default locale holds the shared
`frust_widgets::test_support::LocaleSlotGuard` (`set(Some("ja"))`, or `hold()` to read), behind
`frust-widgets`' `test-support` feature; a crate without `frust-widgets` uses
`frust_text::test_support::LocaleSlotGuard` via `frust-text`'s. One lock serves every crate in a
test binary, so no plugin keeps a private locale lock. Every test that reads or writes the
default-locale slot must hold the guard: an unguarded writer still races the guarded tests.
