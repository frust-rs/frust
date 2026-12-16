# Text: Oracle, Shaping and Styling

The `frust-text` context, font oracle, shaping driver, locale and styling vocabulary, and the
style-plus-string to `GlyphRun` flow.

Owning crates: `frust-text`

Read when: changing `TextContext`, the font oracle, `shape/`, the default locale, `TextStyle`, rich
spans or `TextOverflow`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-text::context` | `TextContext` owns the font oracle, the `ShapeContext` and a shape cache; `register_fonts` hot-swaps app fonts and invalidates it |
| `frust-text::oracle` | The font oracle: per-cluster OS font fallback. `Oracle::resolve` walks the named families in chain order (an app family shadows only the system family of the same name; every other name is a per-family backend request through the fallback cache, and a covering answer from a different family is held back as a substitute until no later family answers), then a substitute if one was held, then the chain's generic slots (backend answer, its default family, app generic fallbacks); every candidate must cover the cluster in its `cmap` and pass the `RenderCapabilities` filter. Answers are frust-owned `FaceRef`s carrying PostScript name, hidden flag, variation coords and synthesis hints. A resolve for an untagged Han cluster pins one Han-preference snapshot (`HanSnapshot`) so the cache key and every backend question agree. At most eight system families are asked per resolve (`MAX_FAMILY_PROBES`); later app families stay reachable. Cache: in-memory LRU plus a version-stamped persistent copy under `frust-paths`, loaded once per process and shared by every cache on the same path; every live copy of a path, shared or private, writes through one per-path writer with an in-memory generation clock, so the on-disk generation never goes backwards and an older snapshot is skipped, and a clean flush of a deferred-path context joins a live shared copy; the fontconfig build id folds in the process locale (`FC_LANG`/`LC_ALL`/`LC_CTYPE`/`LANG`), failed writes are counted (`write_failures`) and warned once per file, `TextContext::font_cache_stats()` returns a `FontCacheStats { write_failures, written_generation, dirty, attached, persistent }` snapshot, and both load paths sweep stale temp siblings under the registry lock (this process's after 10 minutes, another process's after 24 hours, with no liveness check). `TextContext::builder` places the cache file (or disables it); a context nobody configured also reads `FRUST_TEXT_FONT_CACHE` in a debug build only: `off`, or an absolute directory (anything else is ignored). The cache is a warm start only, so a flush that never runs (a desktop window merely behind another, a Wayland compositor that reports neither occlusion nor minimize, a crash) costs a later re-resolve, never a wrong answer: a load expires answers whose font directories or face files changed (the flush edges are in `docs/shells/shell-common.md`). Five cfg-gated backends: `oracle/apple.rs` (CoreText + `CFLocale` preferred languages), `oracle/android.rs` (NDK font matcher + system properties), `oracle/fontconfig.rs` (`dlopen`'d libfontconfig), `oracle/dwrite.rs` (DirectWrite + `GetUserPreferredUILanguages`), `oracle/web.rs` (no system fonts: app faces only). Nothing in `oracle/` names a shaping-engine type |
| `frust-text::shape` | The shaping driver over `parley_engine`: spans in, a frust-owned width-independent `Shaped` (clusters, atoms, bidi levels) out; the only module naming `parley_engine`/`harfrust` types. The default-on, opt-out `complex-scripts` feature supplies dictionary break opportunities for unspaced Thai/Lao/Khmer/Myanmar and CJ word motion (off, such a run overflows). Its `FontSelector` adapter answers the engine's per-cluster font question from the oracle, so every font decision is the oracle's |
| `frust-text::locale` | The app default locale: a process-wide slot (`set_default_locale` / `default_locale` / `default_locale_generation`) read on the shaping thread. It is the shaping language (`locl`) and line-break language of untagged text, beneath an explicit style locale and the script hints; ja/zh spans (effective locale = style, else default) break with `LineBreak::Normal` (ja/zh tailoring: small kana may start a line, kinsoku still holds), every other span `Strict`; the generation keys the shape cache and, through `LocaleStamp`, widget layout caches |
| `frust-text::style` | `TextStyle` and related types form the styling vocabulary (the M3 type-scale surface, including variation settings, width, OpenType `features` (tag/value pairs; a later setting of a tag wins) and `TextDecoration`, plus the paragraph-level `overflow_wrap`; features and `overflow_wrap` are part of the shape-cache key) |

## Data Flow

- Text: style + string → `TextContext` (cached shaping) → `TextLayout` → `GlyphRun`s via
  `to_scene_runs`, consumed by `SceneBuilder` as scene `Command`s. OpenType features split shaping
  items and reach the shaper in both passes. Underline and line-through are not scene commands:
  `TextLayout::decoration_rects` returns one rectangle per same-style, same-face line segment from
  the face's run metrics, and the widget paints them as plain fills. `TextContext::layout_bounded`
  additionally measures against a max line count and applies `TextOverflow` natively in `layout/`
  (the ellipsis is a grapheme-granular cut of the last visible line, not a re-measured string).
  `layout_rich(&[TextSpan], max_width)` and `layout_rich_bounded(.., max_lines, overflow)` lay out
  borrowed `TextSpan { text, style }` pieces as one paragraph: the pieces are concatenated in order
  and breaking, shaping and bidi see the joined text, so a word split across spans wraps as one
  word. Paragraph knobs (`align`, `overflow_wrap`) come from the first span; everything else is per
  span. No spans give the empty layout of `TextStyle::default()`; one span, or all-empty text,
  delegates to `layout`. The shape cache key carries each span's byte length and style while
  single-style keys are unchanged, so a one-span rich call shares the plain entry and a span list is
  one cache entry. A truncated line always paints its ellipsis and stays within `max_width` unless
  the ellipsis alone is wider (then it is drawn bare), in the style of the span the cut settles in
  after at most two passes (guess the uncut last line's span, re-cut once if the cut lands
  elsewhere); when adjacent spans differ in size, family, weight, width or letter spacing, the
  ellipsis can follow another span's glyph.

- `TextContext::register_fonts` hot-swaps app-supplied fonts and clears the shape cache. It
  re-shapes nothing retained elsewhere, so the caller must force a layout and paint pass.

## Key Types

| Type | Purpose |
|------|---------|
| `TextContext` / `TextStyle` / `TextLayout` / `TextOverflow` | Renderer-agnostic shaping surface: font/cache state, styling knobs, a finished measurable shaped block, and `layout_bounded`'s native max-lines/ellipsis mode |
