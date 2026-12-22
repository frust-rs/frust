# Theme Token Resolution Conventions

Precedence, fallbacks and text-family resolution rules a themed widget follows.

Owning crates: `frust-widgets`, `frust-theme`

Read when: making a widget read theme tokens, shaping themed text, or adding a hardcoded metric or
colour.

## Theming Conventions

- **Paint-time resolution is always safe; layout-time-baked resolution is only safe under the
  `set_theme` → `ChangeFlags` contract.** Most themed widgets resolve tokens from `PaintCtx` every
  paint pass and self-refresh on a live theme swap for free. `Text`/`TextInput` instead bake
  resolved glyph color into the shaped layout at LAYOUT time, and `Text` also bakes its font family
  there when opted in with `.themed_family(..)`, and its type metrics with `.themed_type(..)`; a
  widget adding layout-time-baked resolution
  depends on relayout actually happening, so treat a theme change as forcing `ChangeFlags::LAYOUT`,
  not just `PAINT`.

- **Resolve theme tokens with an unthemed-fallback constant per resolved value.** A themed widget
  looks up `Theme::from_paint_ctx(ctx)`/`from_layout_ctx(ctx)`, falling back to a local constant
  (e.g. `Button`'s `FILL`/`RADIUS`) when no theme is threaded. Precedence is **explicit builder
  value > theme > fallback**, decided per value: `Text`'s `color_explicit`/`family_explicit` flags
  are independent (`.color(..)` sets one, `.family(..)` the other, `.style(..)` both), so an
  explicit color never blocks a themed family.

- **A component that takes its text family from the theme resolves it at layout.** Text built with
  `text(..)` opts in via `.themed_family(ThemeTextType::..)` naming its role — only the family
  resolves; size, weight, line height and tracking stay the view's own. A widget shaping its own
  text runs reads `Theme::from_layout_ctx(ctx)` in `layout` and keys its shaped-run cache on the
  resolved style, so a theme swap reshapes it (`frust-material`'s `dialog` and `badge` show one of
  each; shadcn's `crate::text::themed_family(style, theme, role)` and beUI's
  `crate::text::{themed_style, role_family}`, consumed through
  `Label`/`LabelRun`/`WrappedRun::layout_themed`, are the same opt-in for a catalog's self-shaped
  runs, each resolving the role's slot with `ThemeTextType::style_in(&theme.type_scale)` — the same
  lookup `.themed_family(..)` makes — instead of keeping its own copy of the role-to-slot table).
  Monospace text names no type-scale role: `.themed_mono_family()` takes `Theme::monospace_family()`
  (the `MonospaceFamily` theme extension, else the generic monospace fallback) with the same
  precedence. `TextInput` opts in the same way (`.themed_family(role)` / `.themed_mono_family()`)
  for its content and placeholder, and the theme's family wins over a `text_style` family. A
  build-time `.family(..)` or a hardcoded font stack is a legitimate choice too, but neither a live
  theme swap nor `frust_testing::frame::pin_type_scale` can redirect it.

- **Core control labels take a whole type role.** `TextView::themed_type(ThemeTextType::..)` takes
  size, weight, letter spacing, line height and family from the slot at layout; color still resolves
  through `.themed_role(..)`. `.size`, `.weight`, `.letter_spacing`, `.line_height`, `.family`,
  `.themed_family` and `.themed_mono_family` each win for their own field, and `.style` wins for
  all. Slot values already carry `Theme::text_scale`; explicit values are never scaled. `Button`
  uses `label_large` (`label_medium` under `.small()`), `Checkbox` and `Radio` use `body_medium`;
  with no theme the label is `TextStyle::default()`. `label_style(style)` on the three replaces the
  slot with `style` as written, so neither the theme family nor the text scale applies. Its color
  is the exception: `TextStyle::default()`'s opaque black keeps the themed ink, any other color
  wins (on a button, for the loading spinner too).

- **Token-not-hardcode: a widget authors against a `Theme` field first; a bare local constant is the
  documented fallback, not the default.** A hardcoded metric/color is a defect once a matching
  `ColorScheme`/`ShapeScale`/`Elevation`/`GlassScale`/`MotionScheme` field exists. Only a genuine
  token-scale gap earns a hand-tuned constant, and it stays named, doc-commented, and states *why*
  no token applies.

- **A contested or unsourced design fact is resolved against a primary source and cited with a
  retrieval date, not left as a guess** — record `<source>, retrieved <date>` in the module doc,
  alongside the **Community-approximate** marker ([CODE_STANDARDS.md](../CODE_STANDARDS.md)'s
  Language Idioms) for values that stay genuinely unsourced.

- **Event-pass code never reads a theme — `EventCtx` carries none.** Only `LayoutCtx`/`PaintCtx`
  thread a theme; a metric an event handler also needs stays a plain constant read from both passes
  (`TextInput`'s `PAD_X`/`PAD_Y`/`CARET_W` precedent).

- **Glyph's token set adds five resolution precedents.** A per-status color with no `ColorScheme`
  field (Success/Warning/Info) has three cases: a `Theme::extension::<StatusPalette>()` first; a
  theme without one derives Success, Warning and Info from the scheme's primary roles (the alert's
  Info from tertiary); dark literals only with no theme. A role that already has a field (Error)
  resolves it directly.
  `GlyphInk` stays brightness-invariant and dark by design, never swapped like a scheme role; it
  carries the term block's outline and header dots and the tooltip's border and shadow, so an app
  replaces them by installing its own `GlyphInk`. `terminal_border` is the hairline token for
  app-drawn borders on the terminal background. Accent role split:
  `primary`/`on_primary` is accent text/icon ink,
  `primary_container`/`on_primary_container` is the bright fill — conflating the two is the
  catalog's most common accent bug. `--fg-dim` has no `ColorScheme` role at all, so it resolves to
  `on_surface_variant` in **every** position — fill or text alike, not just as a fill — reading
  brighter than the source's literal hex (`toggle`'s off-knob test pins the shipped delta: themed
  dark paints `#a39c88` where the source authors `#6b6556`). A border authored as alpha-over-fg is
  a **per-widget call, not a backdrop rule**: `toggle`'s track border strokes a true alpha stroke
  over `on_surface` (its backdrop is caller-arbitrary), while the catalog's container-class widgets
  — accordion, appbar, card, badge, empty_state, navbar, dialog, list, menu — stroke the
  pre-flattened `outline` role directly.

- The same **explicit builder value > theme > fallback constant** precedence binds a
  `ThemeExtensions` payload identically to a plain token: a consumer (a design-system plugin or a
  fully external catalog) checks its own explicit override first, then `Theme::extension::<T>()`,
  and only then a hardcoded fallback — see
  [NATIVE_WIDGETS_ARCHITECTURE.md](../NATIVE_WIDGETS_ARCHITECTURE.md)'s typeface ladder for the
  shipped instance.
