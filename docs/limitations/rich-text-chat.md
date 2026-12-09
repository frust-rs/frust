# Limitations: Rich text and chat components

Rich text links and selection, and the Glyph chat components.

### `rich-text-link-no-focus-stop` — a `rich_text` link has no keyboard focus stop of its own

**Observed**: a link span fires `on_link` on a primary tap only. The paragraph publishes one `Role::Link` child per link
in its semantics, but a link has no Tab stop and no activation key, so a keyboard user cannot reach or follow one; the
paragraph itself is not a stop unless it is `selectable`, and then the stop is the block, not a link.

**Applies to**: apps that put inline links in a `rich_text` and need them keyboard-operable on desktop or web.

**Workaround**: offer the same destination as a focusable control (a button or link widget) beside the text.

**Why accepted**: a link's focus ring, order inside a paragraph and activation key are a design of their own; the first
cut makes the tap and the semantics node real and leaves keyboard traversal for a follow-up.

**Trigger for removal**: per-link focus stops with a ring and an activation key.

**Evidence**: (2026-11-22) `crates/frust-widgets/src/rich_text.rs` (module docs: "with no focus stop of its own"); headless tests in `crates/frust-widgets/tests/rich_text_spans.rs`. Code and headless tests.

### `rich-text-link-past-reported-width-untappable` — a link painted outside the widget's width by an aligned line cannot be tapped

**Observed**: link fragments come from the paragraph's layout geometry, but a press reaches the widget only inside its
reported box. When an aligned line (centre or end alignment within a wider wrap width) paints a link past the width the
widget reports, the part of the link outside that box receives no press, so a tap there does not fire `on_link`.

**Applies to**: `rich_text` with `.align(..)` other than start whose reported width is narrower than the width its lines
are aligned in.

**Workaround**: keep link text on start-aligned lines, or give the block the full width it aligns in.

**Why accepted**: the box a press is tested against is the widget's own, shared with every other gesture of the block; widening
it for links alone is a layout change, not a hit-test one.

**Trigger for removal**: a reported size that covers aligned lines, or a link hit test that is not clipped to it.

**Evidence**: (2026-11-22) established from the code path (`inside` in `crates/frust-widgets/src/rich_text.rs` against the laid-out size) and a Phase review finding; not observed on a device.

### `rich-text-handle-knob-outside-last-line` — on a block's last line a selection handle's knob lies outside the hit area

**Observed**: a selection handle is a stem along the caret plus a knob hanging below the line, with a hit area wider than
what it paints. Presses are hit-tested against the block's box, and the knob below the last line lies outside it, so only
the part of the hit area inside the box can be grabbed: on the last line the knob itself is not the target, the stem is.

**Applies to**: a `selectable` `rich_text` block on touch, with a selection end on its last line; the handle still works,
with a smaller target.

**Workaround**: none in the framework; the stem and the part of the knob's hit area inside the box still grab the handle.

**Why accepted**: handles are painted and tested by the block and the box is the hit-test region the framework gives it; a
target outside the box needs a floated handle surface.

**Trigger for removal**: handles hosted in a surface that is not bounded by the block's box.

**Evidence**: (2026-11-22) `crates/frust-widgets/src/text_selection.rs` ("Handles": "a knob hangs below its line, so on the block's last line it lies outside the block's box"). Code and headless tests.

### `rich-text-selection-not-published-to-at` — a `rich_text` block's selected range is not exposed to assistive technology

**Observed**: the block publishes its text on one label node, and Copy and Select all as custom actions
(answered in-tree; see `a11y-custom-actions-not-exposed-ios-desktop`). The selected range itself is not published: an accesskit text selection names
positions in `Role::TextRun` nodes, which the paragraph does not have, so a screen reader neither announces the selection
nor can follow its handles.

**Applies to**: `RichTextView::selectable` on every platform with an accessibility adapter.

**Workaround**: none in the framework; the text stays readable as the paragraph label.

**Why accepted**: publishing a range needs text-run children with per-run positions, which the one-node paragraph does not
build; `TextInput` has the same absence.

**Trigger for removal**: text-run semantics for the paragraph and a published selection.

**Evidence**: (2026-11-22) `crates/frust-widgets/src/rich_text.rs` ("Selection" section: "The selected range itself is not published"). Code and headless tests.

### `rich-text-selectable-tap-keeps-field-focus` — a tap on a selectable block does not end a text field's focus

**Observed**: a press on a selectable `rich_text` block keeps another widget's focus session (`EventCtx::keep_focus`), so
a tap or a scroll on the block leaves a focused text field's caret and soft keyboard up. Only a gesture that selects moves
focus to the block. Tapping selectable text is therefore not a way to dismiss the keyboard.

**Applies to**: a screen with a text field and a `selectable` block (a chat with a composer and message text).

**Workaround**: dismiss through a non-selectable area, the field's own submit or an explicit blur.

**Why accepted**: this is deliberate: scrolling or tapping a message must not take the keyboard away from a composer; the
cost is that the same tap cannot also dismiss it.

**Trigger for removal**: a ruling that a tap with no selection outcome should end the focus session.

**Evidence**: (2026-11-22) `crates/frust-widgets/src/rich_text.rs` ("Selection" section, focus paragraph); `crates/frust-widgets/tests/rich_text_selection.rs`. Headless tests only.

### `rich-text-selection-single-block-no-autoscroll` — selection stops at one block and a drag does not autoscroll

**Observed**: a selection lives inside one `rich_text` block, never across two (a drag past a block's edge clamps to its
ends), and a selecting drag near the edge of a scroll view does not scroll it. Selecting a span of several messages, or
text longer than the viewport, is not possible in one gesture.

**Applies to**: `RichTextView::selectable` blocks inside a scroll surface, for example a transcript.

**Workaround**: select within one block at a time; put long text in one block that is scrolled by wheel or touch before
selecting its far end.

**Why accepted**: a cross-block selection needs a selection scope above the blocks and a virtualized list that keeps a
selection's rows alive; autoscroll needs the same scope to know the surface to move. Both are design work beyond one block.

**Trigger for removal**: a selection scope spanning blocks, and a drag-to-autoscroll hook on the scroll surface.

**Evidence**: (2026-11-22) `crates/frust-widgets/src/rich_text.rs` ("one block at a time, never across two"; a disposed block drops its selection). Code and headless tests.

### `glyph-chat-markdown-subset` — chat markdown is CommonMark plus tables, strikethrough and task lists, and shows HTML, images and non-http links as text

**Observed**: `frust_glyph::chat::markdown` parses CommonMark with GFM tables, strikethrough and task lists. Footnotes, math and heading attributes are not rendered (a footnote reference or math shows as literal text). Raw HTML, block or inline, shows as literal text. An image shows as its alt text and URL as text, and nothing is fetched. A link is tappable only for `http`, `https` and `mailto`, and `on_link` receives exactly the validated URL string; any other scheme, a control character in the URL, or a label that is an http(s) URL naming a different host shows as text followed by the real URL. Lists and quotes nested past a fixed depth flatten to text, spans past a fixed inline depth lose their styling, and table cells past 32 columns join the last column.

**Applies to**: apps rendering agent output with `markdown` or `message_row`, with the `chat` feature on.

**Workaround**: none for the unsupported syntax; an app that wants an image, an HTML fragment or another scheme handles the source itself before or beside the component.

**Why accepted**: the text is untrusted and often half-streamed, so the parser emits a small block model with no HTML, no image fetch and no scheme beyond the three safe ones; the subset covers what an assistant reply uses.

**Trigger for removal**: a supported footnote, math or image seam, or an app-supplied link policy, where the app needs it.

**Evidence**: (2026-11-22) `plugins/glyph/src/chat/markdown_parse.rs` and `plugins/glyph/src/chat/markdown.rs` module docs. Code and headless tests.

### `glyph-chat-no-syntax-highlighting` — chat code blocks are not syntax highlighted

**Observed**: `code_block` and the code inside `markdown` and `tool_call` draw one monospace tone. The block has a `CodeSpan`/`CodeTone` seam for coloured ranges, but `markdown` and `tool_call` supply no spans and the crate ships no highlighter.

**Applies to**: `frust_glyph::chat::code_block` as the caller's own view, and every code fence in `markdown`.

**Workaround**: build the `code_block` view directly and pass `.spans(..)` computed by the app; a fence inside `markdown` cannot be given spans.

**Why accepted**: a highlighter is a dependency and a grammar set the family does not carry; the seam keeps the choice with the app.

**Trigger for removal**: a highlighter hook on `markdown`, or a bundled highlighter behind its own feature.

**Evidence**: (2026-11-22) `plugins/glyph/src/chat/code_block.rs` (`CodeSpan`, `CodeTone`, `spans`). Code and headless tests.

### `glyph-chat-selection-per-block` — chat text selection is per block, not in table cells, not across a code block's 16-line chunk

**Observed**: `markdown` makes each paragraph, heading, list item and quote paragraph its own selectable `rich_text`, so a selection stays inside one block and cannot run from one paragraph into the next. Table cells are not selectable. A code block's body is split into chunks of 16 lines, one selectable block each, so a selection cannot cross a chunk boundary. The copy control copies the whole code block or message, not the selection. The collapsed thought summary is not selectable.

**Applies to**: `markdown`, `message_row` and `code_block`, with `.selectable(true)` (the default for `markdown` and `message_row`).

**Workaround**: use the copy control for a whole block or message; there is none for a table cell.

**Why accepted**: it is the single-block scope of selectable `rich_text` (see `rich-text-selection-single-block-no-autoscroll`), and the chunking is what keeps an appended code line from re-shaping the earlier ones.

**Trigger for removal**: a selection scope that spans blocks, and a larger or selectable-as-one code chunk.

**Evidence**: (2026-11-22) `plugins/glyph/src/chat/markdown.rs`, `plugins/glyph/src/chat/code_block.rs` and `plugins/glyph/src/chat/message.rs` module docs. Code and headless tests.

### `glyph-chat-markdown-source-limit` — chat markdown past 256 KiB is plain text, and every change re-parses the whole source

**Observed**: a source over `MARKDOWN_MAX_SOURCE_BYTES` (256 KiB) is not parsed: it renders as plain wrapped paragraphs of about 4 KiB each. Below the limit, every change to the source re-parses all of it; blocks whose model is unchanged keep their widgets, so only the parse itself repeats. A stream that appends per chunk re-parses once per update.

**Applies to**: `markdown` and an assistant `message_row` while a reply streams.

**Workaround**: coalesce stream chunks to one update per frame; split a very large output into several messages.

**Why accepted**: 256 KiB is far beyond an assistant reply and keeps one re-parse well inside a frame; an incremental parser is not worth its state for replies of that size.

**Trigger for removal**: an incremental parse, or a measured frame miss below the limit.

**Evidence**: (2026-11-22) `plugins/glyph/src/chat/markdown.rs` (`MARKDOWN_MAX_SOURCE_BYTES`, module doc "Parsing"). Code and headless tests.

### `glyph-chat-approval-options-active-while-detail-unread` — an approval card's options stay active while a long detail is not fully read

**Observed**: a detail taller than six lines scrolls inside the card with a fixed "More lines below, scroll to read" note, but the options respond whether or not the rest was scrolled into view, so a request can be answered without reading its detail.

**Applies to**: `frust_glyph::chat::approval_card` with a long `.detail(..)`.

**Workaround**: keep the detail short, or put the decisive text in the title; an app that must force reading disables the options with `.busy(true)` until it has its own signal.

**Why accepted**: an owner decision: the card cannot know what the user read, and forcing a scroll would block a user who already knows the request.

**Trigger for removal**: a read-to-end gate on the options, or an app-visible "detail reached" callback.

**Evidence**: (2026-11-22) `plugins/glyph/src/chat/approval.rs` module doc ("Long detail"). Code and headless tests.

### `glyph-chat-approval-countdown-paced-frames` — an approval countdown redraws on paced frames while pending

**Observed**: a pending card with an `ApprovalDeadline` requests paced frames to redraw its countdown (the semantics timer moves in ten-second steps), and stops requesting frames once the card is answered or expired. The card offers no arming delay after it appears. An `ApprovalDeadline` made again on each rebuild restarts the countdown.

**Applies to**: `approval_card` with `.expires(..)`, while pending and on screen.

**Workaround**: make the `ApprovalDeadline` once, when the request arrives, and store it in app state; omit `.expires(..)` for a card with no timeout.

**Why accepted**: the countdown is visible motion, so it needs frames; paced frames keep the cost low.

**Trigger for removal**: a countdown driven without frames while the text is unchanged, or an arming delay on the options.

**Evidence**: (2026-11-22) `plugins/glyph/src/chat/approval.rs` (`ApprovalDeadline`, module doc "Countdown"). Code and headless tests.

### `glyph-chat-strings-fixed-english` — the chat components' own strings are fixed English constants

**Observed**: the text the components add themselves is English and not localisable: the approval overflow note, countdown label and outcome labels ("Answered elsewhere" and its siblings), option tags, the thought label, copy confirmations and the semantics labels. Only caller-supplied text (titles, labels, `.expired_hint(..)`, `.semantics_label(..)`, `.placeholder(..)`) follows the app's language.

**Applies to**: apps shipping a non-English UI with the `chat` feature.

**Workaround**: pass localised text through the builders that take it; the fixed constants have no override.

**Why accepted**: the family ships no string table and the plugin tier has no shared localisation seam for catalog strings.

**Trigger for removal**: a string-override struct or a catalog-wide localisation route.

**Evidence**: (2026-11-22) string constants in `plugins/glyph/src/chat/approval.rs`, `message.rs`, `code_block.rs` and `scroller.rs`. Code only.

### `glyph-chat-semantics-gaps` — some chat content publishes less to assistive technology than it shows

**Observed**: a markdown heading is a heading node over its paragraph label, so a platform that flattens containers may drop the level. A thematic rule and the streaming dots publish no node. Table cell alignment is not published. Text selection publishes no range (see `rich-text-selection-not-published-to-at`).

**Applies to**: `markdown` and the streaming indicator, under a screen reader.

**Workaround**: none; the text and table structure are published, the omissions are visual cues.

**Why accepted**: the gaps are cues with no text of their own, and the heading level is published through the node's level.

**Trigger for removal**: a device pass with TalkBack, VoiceOver or Narrator that shows one of them matters, or a framework seam that publishes it.

**Evidence**: (2026-11-22) `plugins/glyph/src/chat/markdown.rs` (heading node, rule and dots) and `plugins/glyph/src/chat/table.rs`. Code and headless tests; no screen-reader pass.

### `glyph-chat-hidden-character-filter-incomplete` — the chat hidden-character filters miss some invisible characters

**Observed**: two filters replace hidden characters in agent-supplied text with `?`: control characters (other than newline and tab), bidi embeddings, overrides and isolates, `U+200B`, `U+200E`, `U+200F` and `U+FEFF`. The body filter covers approval-card text only (title, detail, option labels) and passes `U+200C`, `U+200D` and a CR followed by LF; the URL filter covers markdown link labels and shown URLs and also replaces `U+200C`, `U+200D` and every CR. Markdown and message body prose goes through neither filter. Other invisible characters pass through both filters: `U+2060` to `U+2064`, `U+00AD`, `U+061C`, `U+180E`, the variation selectors and the tag characters, so two link labels can still differ by an invisible character. A URL written inside an approval detail goes through the body filter, not the URL one.

**Applies to**: `approval_card`, links in `markdown` and `message_row`, and (unfiltered) their body prose.

**Workaround**: strip other invisible characters from untrusted text before building the view.

**Why accepted**: the filters cover the characters that reorder or hide the text a user reads; a full Unicode default-ignorable table is not carried.

**Trigger for removal**: both filters cover the remaining default-ignorable code points (the body filter still passing emoji joiners and CRLF).

**Evidence**: (2026-11-22, revised 2026-11-27) `plugins/glyph/src/chat/style.rs` (`is_hidden_char`, `display_text` for body text, `display_url_text` and `is_hidden_url_char` for link labels and shown URLs). Code and headless tests.

### `glyph-palette-fixed-query-ink` — the Glyph command palette draws its typed query in a fixed light ink under every theme

**Observed**: the query field's text style is built with the constant `LABEL_INK` (a warm off-white) rather than the theme's `on_surface`, so under a light scheme the typed text is pale on a light panel. The row labels follow the theme.

**Applies to**: `command_palette` under a light Glyph theme.

**Why accepted**: the palette was authored dark-first; the field's colour is set through an all-or-nothing text style.

**Trigger for removal**: the query style takes the themed ink.

**Evidence**: (2026-12-09) `plugins/glyph/src/command_palette.rs` (`LABEL_INK` in the input's `text_style`; `resolve_label` for rows).

### `glyph-table-scope` — the Glyph data table has no horizontal scrolling, column resizing, multi-select or built-in editing

**Observed**: `glyph_table` fits its columns to the width (flex and minimum columns shrink proportionally), so a wide table truncates cells rather than scrolling sideways. Columns cannot be resized or reordered, selection is a single row, and cells are display only: a cell view may hold its own control, but the table has no edit mode.

**Applies to**: apps with many or wide columns, or that need multi-row selection.

**Workaround**: fewer or fixed-width columns; keep a set of selected rows in app state and mark them in the cell views.

**Why accepted**: v1 covers sortable, selectable, virtualized lists such as a process table.

**Evidence**: (2026-12-09) `plugins/glyph/src/table.rs` module docs ("Not built: horizontal scrolling, resizing or reordering"); `GlyphTableView::selected` takes one index.

### `glyph-stepper-setvalue-and-fine-steps` — a stepper accessibility `SetValue` to a value already on the grid can report an unrounded change, and steps finer than 1e-12 are untidy

**Observed**: `SetValue` snaps the requested value to the step grid, and a tidy-up that would round the result back onto the requested value is skipped. A fractional value already on the grid (0.3 on a 0.1 step) therefore returns the unrounded grid float (0.30000000000000004), which differs from the current value, so `on_change` fires for a no-op. A step finer than `1e-12` still moves the value but its results are not rounded.

**Applies to**: `glyph_stepper` with fractional steps driven by assistive technology, and apps using sub-picounit steps.

**Workaround**: compare with a tolerance in `on_change`; use steps of `1e-12` or coarser.

**Why accepted**: the tidy-up exists so a fine step still moves; the edge costs one redundant callback.

**Evidence**: (2026-12-09) `plugins/glyph/src/stepper.rs` (`snap_to_grid`, `grid_point`, `request_snap`; `step` docs).

### `glyph-search-field-text-size-fixed` — the Glyph search field's text size cannot be set independently of its style

**Observed**: the typed text and placeholder use the theme's monospace family at `text_input`'s default size. `text_input` offers no size setter that keeps the themed ink (`text_style` is all-or-nothing), so the field has no size builder.

**Applies to**: `glyph_search_field` in dense layouts that want smaller text.

**Workaround**: none; `height` and `corner_radius` change the box only.

**Why accepted**: setting a size would fix the text colour, losing the theme.

**Trigger for removal**: a size-only setter on the framework text input.

**Evidence**: (2026-12-09) `plugins/glyph/src/search_field.rs` module docs ("Text").
