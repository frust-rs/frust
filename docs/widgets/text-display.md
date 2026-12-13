# Text Display, Alignment and Rich Text

Text scale, `Text`/`TextView` alignment and decoration, and `rich_text` spans, links and selection.

Owning crates: `frust-widgets`, `frust-theme`, `frust-text`

Read when: changing `Text`, `TextView`, `rich_text`, span links, selectable blocks, or the OS text
scale.

## Data Flow

- Text scale: a `TextScale` theme extension carries the OS factor a mobile shell applies through
  `Theme::with_text_scale` (`TypeScale::scaled`; clamps `TEXT_SCALE_MIN` 0.8, body/label/title
  max 2.0, display/headline max 1.5). Default-sized `Text`/`TextInput` scale at layout through
  `frust_theme::scale_style` (body-role clamp); explicit sizes never scale, and catalogs pass
  explicit sizes from the already-scaled `TypeScale`. A theme read from context may go back to
  `set_app_theme` without compounding (`Theme::authored_type_scale`).

## Text Widget Alignment

`align` positions lines inside the widget's own box, which is as wide as its widest line unless the
parent forces a width. A single short line in a loose parent therefore hugs its content and `align`
shows no effect until the parent gives the box a width (a tight constraint, a stretch cross axis,
`expanded`) or places the box with its own alignment. The lines of a wrapped paragraph align among
themselves across its widest line. `Text` and `rich_text` align across the box they report
(`TextLayout::aligned_to`), so no glyph paints outside it. `Justify` stretches lines across the
box, which for a wrapped paragraph in a loose parent is its widest line rather than the offered
width.

`TextInput` honours `TextStyle::align` within the wrap width on a multi-line field; a single-line
field aligns by the free-space offset described in [text-input.md](text-input.md). `TextView` honors
`align`, `.max_lines` and `.overflow(TextOverflow)`, `.overflow_wrap(OverflowWrap)`, `.locale(..)`
(tags the paragraph without marking color/family explicit), `.font_feature(s)`/`.tabular_figures()`
and `.underline()`/`.line_through()`/`.decoration(..)` (painted as rectangle fills).
`rich_text(spans)` (`RichTextView`; `align`, `.overflow_wrap`, `.max_lines`, `.overflow`) lays out
`span(text)` pieces (`SpanView`: size, color, weight, family, italic, letter_spacing, locale, font
features, decorations, `themed_family`/`themed_mono_family`/`themed_role`) as one paragraph (empty
spans dropped, equal-style neighbours merged, spans past 65,535 folded into the last group); each
span resolves like `TextView` (themed colour unless explicit, themed family roles, the OS text scale
only without `.size()`), paints underline rects, glyph runs, then line-through rects, and the whole
thing is one `Role::Label` node (plus a `Role::Link` child per link, see *Rich Text*). Any cached
`TextLayout` (`Text`, `TextInput`, and the plugin widgets' private ones) stores a `LocaleStamp`
(`frust::authoring::text`) read before shaping and is reused only while `is_current`, so a locale
switch re-faces untagged text; plugin caches exempt a style with an explicit locale, but `Text` and
`TextInput` stamp `for_style(None)` and reshape even a tagged style on a default-locale change.
`TextInput` defers editor rebuilds (locale, font, theme) while a preedit is live, firing them on the
first layout after it ends.

## First-Line Text Baseline

`Text`, `rich_text` and `TextInput` report the distance from their top edge to the first line's
alphabetic baseline (`Widget::baseline`, see CORE's layout notes); a `TextInput` excludes its
vertical scroll, so a scrolled multi-line field still reports the first line's unscrolled offset.
One `rich_text` with several spans is one paragraph, so its spans already share one line baseline.
`row(..).cross_axis(CrossAxisAlignment::Baseline)` places each reporting child at the tallest ascent
minus its own baseline and children without a baseline at the top; the cross size is the larger of
the tallest child and the largest ascent plus the largest descent. Only first-line alphabetic
baselines exist: no ideographic, hanging or last-line baseline. Design-system labels and fields
report none (see the `flex-baseline-v1-scope` limitation).

## Rich Text: Spans, Links and Selection

`SpanView::background`/`themed_background` fill a padded rounded rect per line fragment (paint-only,
layout unchanged; an explicit colour wins over the themed surface role). `SpanView::link(id)` marks
a span (adjacent spans with one id are one link) and `RichTextView::on_link` receives the id on a
primary tap that starts and ends on that link within touch slop; a press elsewhere is not consumed,
a scroll takeover cancels it, and a link shows the pointer cursor. A link adds no styling and no
focus stop of its own; semantics are the paragraph label node with one `Role::Link` child per link.
Fragments come from the layout geometry API (`range_rects` over each marked group's byte range on
the `line_bounds` boxes; RENDER_ARCHITECTURE.md's *Data Flow*'s text layout geometry bullet), so no
second layout is made.

`RichTextView::selectable(true)` selects and copies text inside **one** block, never across
two. **Touch:** a stationary long-press selects the word, shows a handle at each end and raises the
toolbar; a handle drag moves its end by grapheme; a tap inside toggles the bar, outside clears; any
other drag scrolls the parent. **Mouse:** press-drag selects by grapheme (the press vetoes a parent
scroll's takeover), double-click a word, triple-click the block, secondary press toggles the bar.
The double-click window is measured on the paint clock, so a block that completed a click requests
continuation frames until it lapses. **Keyboard:** the copy and select-all chords, Escape clears (a
bare Escape is declined so a modal still closes); cut and paste are answered with nothing. Copy goes
through `EventCtx::write_clipboard`, the route `TextInput` answers on, and an `EditCommand` takes
the same path. The toolbar is the existing selection-toolbar seam: the block floats the builder's
view through its own `OverlaySlot` under `Framework` policy and publishes its
`SelectionToolbarRequest` under either policy, offering Copy and Select all only. **Focus:** a press
keeps another widget's focus session (`EventCtx::keep_focus`), so a tap or scroll leaves a text
field's keyboard up; only a gesture that selects takes focus (through a bound `FocusHandle`), and
focus loss clears the selection. The selection survives scroll and relayout; a disposed block (a
virtualized row leaving the window) drops it and its overlay. Assistive technology gets Copy and
Select all as custom actions on the paragraph node under `TextInput`'s ids (answered, like the
field's); the selected range is not published, as the paragraph has no
`Role::TextRun` nodes. `selectable(false)`, the default, builds no gesture state, focus stop,
overlay slot or extra semantics.

The private `text_selection` module is what `TextInput` and a selectable block share: the selection
colour, the toolbar slot configuration, `ctrl`-or-`meta` clipboard chord decoding, the drag-handle
paint and hit test (a knob hangs below its line, with a hit area wider than it paints), the
paint-clock long-press timer, and the one accessibility custom-action id space (stable ids 1-4: cut,
copy, paste, select all).
