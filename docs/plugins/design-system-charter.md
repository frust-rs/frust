# Design-System Plugins: Charter

What the five design-system plugins share: their dependency rules, installation, fonts and text
families.

Owning crates: `frust-glyph`, `frust-material`, `frust-cupertino`, `frust-shadcn`, `frust-beui`

Read when: writing or changing a catalog crate, its `install()`, its bundled fonts or its theme
extensions.

## Overview

`plugins/glyph`, `plugins/material`, `plugins/cupertino`, `plugins/shadcn`, and `plugins/beui`
(`frust-glyph`/`frust-material`/`frust-cupertino`/`frust-shadcn`/`frust-beui`) are the
tier's **design-system plugins**: five widget catalogs (Glyph, Material 3, Cupertino, shadcn/ui,
beUI), each an ordinary sibling crate an app depends on beside `frust` rather than a cargo feature
on it. `frust-shadcn` and `frust-beui` are the tier's **external-origin** catalogs — ports of
third-party web registries (shadcn/ui v4, beUI v2) rather than in-tree extractions of what used to
be feature-gated `frust-widgets` modules — and so the tier's proof case that the external
design-system contract holds for a catalog authored outside this repo. All five reach no OS
capability at all and share nothing with the OS-capability plugins above beyond sitting in the same
tier; see *Design-System Plugins* below.

## Layer Dependencies

The five design-system plugins are a further, distinct shape the charter above accommodates rather
than covers: no `frust-plugin`, no FFI crate, and — unlike every OS-capability plugin — a direct
`frust` facade dependency, since a widget catalog's whole job is building against `frust::authoring`
(see *Design-System Plugins* below).

## Design-System Plugins

`frust-glyph`/`frust-material`/`frust-cupertino` are the three built-in widget catalogs, extracted
from `frust-widgets` into sibling plugin crates; `frust-shadcn` and `frust-beui` are the fourth and
fifth, external-origin ports of third-party web registries (shadcn/ui v4, beUI v2) rather than
in-tree extractions (see [WIDGETS_ARCHITECTURE.md](../WIDGETS_ARCHITECTURE.md)'s External
Design-System Contract for the toolkit they all build against). Their shared charter:

- **Production deps: `frust` (`default-features = false`) plus `kurbo`/`peniko` only, never another
  `frust-*` crate.** This is what makes each one a real proof of the external design-system contract
  rather than a special-cased in-tree exception — an app depends on any of the five exactly the way
  it would depend on a third-party catalog.
- **`frust-widgets` (`test-support` feature) and `frust-core` (test-only) are dev-dependencies,
  never production ones.** The sanctioned test-fixture/`RenderRoot` route: a catalog's own tests
  need a real `RenderRoot` to paint against and `frust-widgets`' GPU-free container fixtures, both
  of which the facade deliberately does not re-export to production code.
- **`install()` is the one-line entry point, called from `app!`'s `setup = { .. }` block — before
  shell construction, the one point a shell reads the default-theme slot.** Each `install()` calls
  `frust::set_default_theme(baseline())` (`frust_shadcn::install()` and `frust_beui::install()` name
  their seed `theme()` instead, but the shape is the same); every crate but Cupertino additionally
  calls `frust::register_app_fonts` for its bundled fonts — Glyph's OFL monospace faces (Space Mono,
  IBM Plex Mono, `plugins/glyph/fonts/`), Material's bundled Roboto Flex (OFL-1.1) and Roboto Mono
  (OFL-1.1, `plugins/material/fonts/`), shadcn's bundled Inter Variable and JetBrains Mono Variable
  (OFL-1.1, no Reserved Font Name, `plugins/shadcn/fonts/`), beUI's bundled Geist Variable and Geist
  Mono Variable (OFL-1.1, no Reserved Font Name, `plugins/beui/fonts/`). Glyph, Material and shadcn
  register theirs behind a `bundled-fonts` feature (default on; `default-features = false` opts an
  app out onto the platform's system faces and leaves the bytes out of the binary), beUI
  unconditionally, Cupertino not at all. A call after shell construction takes effect only on a
  later theme reseed, which may never happen.
- **Material's Roboto Flex and shadcn's Inter ship as `wght`-only instances** of their upstream
  variable fonts, regenerated with `scripts/fonts/instance_variable_font.py` (fontTools
  `varLib.instancer`): `frust-text` drives only weight and style on a shaped run, so every other
  axis always rendered at its own default position and pinning it there is visually identical —
  provenance in `plugins/material/FONTS-LICENSE`, `plugins/shadcn/fonts/README.md` and each crate's
  `tokens/fonts.rs`. The other bundled faces are upstream bytes unmodified. Glyph keeps its two
  italic faces for the opposite reason: Frust never applies fontique's synthetic oblique, so an
  italic request with no italic face would render upright with no sign italics were asked for.
- **Every catalog's text takes its font family from the live theme** through the catalog's own text
  helper: a type-scale role for proportional text, and the `MonospaceFamily` theme extension
  (`Theme::monospace_family()`) for monospace. Shadcn, beUI and Glyph attach `MonospaceFamily`;
  Material and Cupertino use the generic monospace fallback. Catalog text fields follow the theme
  too, through `TextInput`'s themed-family opt-in
  ([WIDGETS_CODE_STANDARDS.md](../WIDGETS_CODE_STANDARDS.md)).
- **`frust_glyph::baseline()`, `frust_material::baseline()`, `frust_shadcn::theme()`, and
  `frust_beui::theme()` all attach the `NativeTypefaces` theme extension** — the bundled faces reach
  `frust-native-widgets`' native controls through this attach, not through any
  `DesignLanguage`-keyed special case (see
  [NATIVE_WIDGETS_ARCHITECTURE.md](../NATIVE_WIDGETS_ARCHITECTURE.md)'s theme ladder). Cupertino's
  `baseline()` attaches no font extension.
