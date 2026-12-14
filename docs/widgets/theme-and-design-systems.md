# Theme Delivery and the Design-System Contract

How a `Theme` reaches a widget, how tokens resolve, and the public seam an external design system
builds against.

Owning crates: `frust-theme`, `frust-widgets`; the design-system plugins live in PLUGINS

Read when: touching `frust-theme`, token resolution precedence, `NativeTypefaces`, or writing a
catalog outside the workspace.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-theme` | `Theme` aggregate and its token tables (color, type, shape, elevation, motion, glass); carries no design-language token module of its own — only the neutral/language-free floor (`Theme::neutral()` and friends) |

## Data Flow

- Theme delivery (detail; the cross-unit summary lives in [ARCHITECTURE.md](../ARCHITECTURE.md)): a
  shell owns the active `Theme`; widgets recover it type-erased from paint/layout context so
  `frust-core` stays theme-agnostic, while app code reads a cloned `Theme` via reactive context.
- Widget resolution precedence: explicit builder value > theme token > unthemed-fallback constant,
  generally re-resolved every paint; `Text`/`TextInput` instead bake the resolved color and a themed
  family (`.themed_family`/`.themed_mono_family`) at layout: `Text` yields to an explicit
  `.family()`/`.style()`, `TextInput` does not.
- App theme override: `set_app_theme` pins a theme with its brightness against platform appearance
  changes; `set_app_theme_following_platform` installs the theme's light and dark schemes at the
  platform's brightness (the passed brightness is ignored) and keeps tracking it. `clear_app_theme`
  returns to the default theme at the platform's brightness; a runtime `set_default_theme` changes
  nothing live until the next `clear_app_theme`.

- Design-system layering: the five design-system plugins (PLUGINS unit) assemble their own `Theme`
  via `ThemeBuilder`'s editors over `frust-theme`'s neutral floor; `frust-cupertino` owns its
  "Liquid Glass" `GlassScale` recipe, degrading to the neutral `GlassScale::opaque_material()` where
  unsupported.

## Key Types

| Type | Purpose |
|------|---------|
| `Theme` / `DesignLanguage` / `ThemeBuilder` | `frust-theme`'s aggregate design-token bundle, tagged by baseline (Material3/Cupertino/Glyph), plus a fluent editor |
| `ColorScheme`, `TypeScale`, `ShapeScale`, `Elevation`, `MotionScheme`, `GlassScale`, `StatusPalette` | Individual token-group types composed into `Theme`; `frust-theme` ships only each one's `neutral()` floor — a design system assembles its own values via `ThemeBuilder`'s per-group editors |
| `NativeTypefaces` / `FontFace` | A `ThemeExtensions` payload carrying a design system's own native-control font bytes (button/body face pair); no baseline `frust-theme` value attaches it — `frust-glyph::baseline()`, `frust-material::baseline()`, `frust-shadcn::theme()`, and `frust-beui::theme()` all do — see NATIVE_WIDGETS_ARCHITECTURE.md's theme ladder |

## External Design-System Contract

The three built-in design systems (`plugins/{glyph,material,cupertino}`, PLUGINS unit) prove this
contract: each is an ordinary sibling crate on the public authoring/theme seam, with no
special-cased access. Each flat re-exports its catalog at the crate root (`frust_glyph::app_bar`,
`frust_material::AppBar`, `frust_cupertino::CupertinoButton`), exposes its token constructors as
free functions (`baseline()`, `color_scheme_light()`/`_dark()`, `type_scale()`, `shape_scale()`,
`elevation()`, `motion_scheme()`), and its `install()` seeds the theme with
`frust::set_default_theme(baseline())` from an `app!` `setup` block. Glyph's and Material's
`baseline()` also attach the `NativeTypefaces` extension — Cupertino's does not (see Key Types and
NATIVE_WIDGETS_ARCHITECTURE.md's theme ladder).

`DesignLanguage` is `#[non_exhaustive]` with a `Custom(&'static str)` variant (compared by string
content) so a third-party design system can tag its identity without a breaking enum change; every
built-in `==` branch treats an unrecognized tag as the neutral/System path. The public seam an
external design system builds against is three-fold: the `frust_widgets::authoring` toolkit
(container/callback plumbing, `visit_children!`, re-exported as `frust::authoring`), `Theme`'s token
bus (`ThemeBuilder`'s per-group editors, `Theme::neutral()` as a language-free baseline), and
`ThemeExtensions` for typed payloads a baseline doesn't carry (e.g. `NativeTypefaces`, see Key
Types) — plus `IconData::resolve`/`same`, `pub` so an out-of-tree catalog paints its own icon glyphs
as a built-in does. `examples/design-system-sample` is the reference proof for a genuinely external
crate (a themed catalog plus installer on `frust`'s public API alone; see ARCHITECTURE.md's Examples
table); its one finding, that `Widget::semantics` cannot be exercised from out of tree, is
registered in LIMITATIONS.md. `plugins/shadcn` (55 components) and `plugins/beui` (81 motion-first
upstream ports plus eight phone-content parts authored here) are production-scale external-origin
ports on the same seam (PLUGINS_ARCHITECTURE.md's Design-System Plugins). beUI takes its sizes from
a `BeuiMetrics` theme extension selected by a `Density`: `Touch` gives a 44 pt (Apple) / 48 dp
(elsewhere) minimum target on the parts that read the metrics, the rest keep the comfortable sizes,
and beUI text follows the OS text scale. An app may attach its own metrics instead of a preset:
`theme_with_metrics` builds the theme and `install_with_metrics` seeds it (see
[plugins/beui.md](../plugins/beui.md)).

Three more seams are part of the same public authoring surface: opt-in hover claiming
(`EventCtx::claim_hover`/`PaintCtx::is_hovered`) for state-layer-style interaction chrome, cursor
requests (`EventCtx::set_cursor`/`CursorIcon`, also flat-re-exported as `frust::CursorIcon`) for a
design system's own hover/drag affordances, and the overlay portal (`place`/`OverlaySlot`/
`overlay_portal`, via `frust::authoring`; see *Overlay flow*) for a popover, menu, tooltip or
context menu.
