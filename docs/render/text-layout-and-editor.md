# Text: Layout Geometry and the Editor

The finished `TextLayout`, its geometry queries and `GlyphRun` conversion, and the `TextEditor`
engine behind the IME bridges.

Owning crates: `frust-text`

Read when: changing `TextLayout`, `position_at_point`/`caret_rect` geometry, `TextEditor`,
`EditingState` or UTF-16 index handling.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-text::layout` | `TextLayout` is a finished, measurable block converting to `frust_scene` `GlyphRun`s. Read-only fit accessors: `line_count`, `max_width`, `did_exceed_max_lines`, `is_ellipsized`, `overflows_width`, and the read-only geometry API (*Data Flow*: Text layout geometry). Frust's own line layout over `Shaped`, no reshaping: a greedy breaker over atoms (optionally capped at a line count; a line overflows only where a run has no break opportunity (unspaced Thai/Lao/Khmer/Myanmar counts as one without `complex-scripts`), unless the paragraph's `OverflowWrap::Anywhere` breaks an over-wide word at the first character that does not fit), native max-lines/ellipsis (grapheme-granular cut, last visible line refilled from the rest of its paragraph), per-line L2 reorder over the engine's bidi levels, then metrics (line height, baseline), alignment and spacing. `first_baseline` is the first line's alphabetic baseline from the layout's top (`TextEditor::first_baseline` answers it for the editor's own layout). A cached layout pairs with a `LocaleStamp` (`for_style` read before shaping, `is_current` on reuse). Clusters that resolve to `.notdef` are counted per context (`TextContext::notdef_glyph_count`; the deprecated free `frust_text::notdef_glyph_count` is the process total) and warned once per (face, script), naming no user text |
| `frust-text::editor` | `TextEditor`, frust's own editing engine (`editor/{mod,cursor,selection,compose}.rs`) over the `Shaped` graphemes and the same layout pipeline: caret and word/line movement, selection, composition; no `PlainEditor`. The sole owner of UTF-16↔byte IME index conversion. A `Commit` leaves the caret at the end of the committed text |

## Data Flow

- Text layout geometry: a finished `TextLayout` answers read-only geometry queries in Y-down layout
  coordinates (origin at the layout's top-left, byte indices into its source text, for a rich layout
  the concatenated span text): `range_rects(range)`, `line_bounds(line)`,
  `position_at_point(point)`, `word_range_at(position)` and `caret_rect(position, width)`, where a
  `TextPosition` is a byte index plus a `TextAffinity` (`Downstream`/`Upstream`) choosing the side
  of a soft wrap or bidi run boundary. They share the editor's layout, cursor and selection code (an
  `EditLayout` built once on the first geometry call and kept with the layout), so a read-only
  paragraph and a `TextEditor` over the same text agree to the pixel: grapheme caret stops, visual
  left/right across bidi runs, UAX #29 word boundaries (dictionary-segmented under
  `complex-scripts`) and selection rectangles. Two vertical extents: range and caret rectangles use
  the editor's **caret box** (rounded ascent and descent plus the leading's halves, equal to what
  `TextEditor` draws), while `line_bounds` is the line-layout **line box**, tiling the layout from
  `0` to its height with no gap; the two differ by under a pixel, so draw selections with the caret
  box and fill whole lines with the line box. A layout cut by `max_lines` or an ellipsis has
  geometry only for the text it kept: a range past the cut covers nothing, and under an ellipsis the
  cut line's geometry accounts for the ellipsis glyph (no rectangle reaches over it, and on a
  right-to-left line it sits leftmost with the kept text beside it).

- Focus-routed Key/Ime events drive `TextEditor`, producing an `EditingState` (UTF-16 indexed)
  round-tripped through each platform's IME bridge.

## Key Types

| Type | Purpose |
|------|---------|
| `TextEditor` / `EditingState` / `EditOp` | Frust's own editing engine and its state-sync payload at the platform IME seam |
