# frust-glyph

The Glyph design-system catalog for [Frust](https://frust.dev): a terminal-native,
dark-first, monospace-led design language. The crate holds the Glyph tokens
(color schemes, type, shape, elevation, motion and glass scales), the assembled
theme, two motion patterns, and the widget catalog (badges, alerts, loaders,
toast, navigation chrome, page dots (`page_dots`), cards, terminal block, command palette, a floating
action button (`fab`), a card-switcher skin with its action bar and chips (`card_switcher`,
`switcher_bar`, `switcher_chip`), its own `toggle` switch, and `glyph_list_row`, a list row
with leading and trailing view slots, a selected mark and a divider, activated by pointer
only; `fill`, `corner_radius` and `selected_style` shape it). The workbench set for editor- and
console-style shells adds a navigation rail
(`glyph_rail`), chip tabs (`tab_chips`), a status bar (`glyph_status_bar`), `section_header`,
`glyph_search_field`, a sortable data table (`glyph_table`), a numeric stepper (`glyph_stepper`),
a two-pane settings layout (`glyph_two_pane`), key caps (`glyph_kbd`) and menu shortcuts, count
pills and status dots, an avatar status and corner badge, action alerts (`alert_with`), typed
toasts (`toast_host_with`), a docked panel (`glyph_docked`), a side sheet that can be a leading
drawer, an anchored popover (`glyph_popover`), a keyboard-first command palette and tooltips that open on hover. The bundled monospace
fonts are behind the default-on `bundled-fonts` feature.

Shape and size options: `glyph_card` takes `radius`; `segmented_control` takes `container_radius`,
`segment_radius`, `height` and `stretch`; `glyph_stepper` takes `button_radius` and `value_size`;
`glyph_table` takes `border` and `corner_radius`; `glyph_status_bar` takes `fill`; `glyph_two_pane`
takes `list_footer`, `row_fill`, `row_corner_radius` and `row_selected_style`. A filter field with a
custom height and radius is `glyph_search_field(..).height(..).corner_radius(..)`.

`app_bar` takes `fill(Color)` for a bar that blends with a page on another surface role; the
selection wash and the elevated shadow composite over it, and the banner strip below the bar is not
filled. `tab_chips` takes `style(TabChipStyle::Detached)` for separate rounded chips with a 1 px
`outline` border and 8 px gaps, where the selected chip has a border in the selection tone's colour
(`on_surface` under `Neutral`, `primary` under `Accent`), a translucent `on_surface` fill and no top
line, and the focus ring is 2 px. The default is unchanged.

It is built on the `frust` facade's public `authoring` surface only. Applications
depend on `frust-glyph` directly, next to `frust`; the facade does not re-export it.

## Theming the terminal ink

Replace `GlyphInk` through `ThemeBuilder::extension` to recolour the terminal block and tooltip;
start from `GlyphInk::default_ink()` and set fields, since the struct is non-exhaustive. The
terminal ink is dark under a light scheme by design.

## Chat components (`chat` feature)

The opt-in `chat` feature adds `frust_glyph::chat`, a family for agent-conversation UIs. It is
off by default: a default build compiles none of it and gains no dependency. Enable it with
`frust-glyph = { version = "0.6", features = ["chat"] }`. The feature turns on three optional
dependencies: `pulldown-cmark` (markdown parsing), `imara-diff` (line diffs) and `web-time`
(the monotonic clock the countdown and animations read).

Components, each reached as `frust_glyph::chat::<name>`:

- `message_scroller`: the virtualized transcript, stuck to its live end, with a jump-to-latest control.
- `message_row`: a user, assistant or thought message.
- `markdown`: assistant markdown, one widget per block.
- `code_block`: monospace code that scrolls sideways, with a copy control.
- `diff_view` (and `compute_diff`): a file edit as a line diff.
- `tool_call`: a tool call card with its output and diff.
- `plan_block`: the agent's plan entries.
- `approval_card`: a permission request and its answer, with an optional countdown.
- `notice_row`: a status line.
- `usage_meter`: a context-window meter.
- `composer`: the prompt input with send and stop.

**Controlled and non-reactive.** Each component takes data and callbacks, holds no signals and never
applies a toggle or an answer itself: the app owns the transcript and every open or answered state.

**Untrusted content.** Markdown emits no HTML and fetches no image. A link's URL is
attacker-controlled and may differ from its label, so show or confirm it before opening; `on_link`
receives only a validated `http`, `https` or `mailto` URL. Approval titles, details and options are
supplied by the agent: do not treat them as the app's own words. Give every request a
`.request_id(..)`: the card tells successive requests apart by it (without one, two identical
requests shown in the same card share the answered state), and `on_select` receives an
`ApprovalSelection` with the request id and the option id, naming the request the press began on.
Make an `ApprovalDeadline` once, when the request arrives, and store it, or the countdown restarts
on every rebuild.

**Performance.** Markdown re-parses its whole source on each change and keeps unchanged blocks, so
coalesce stream chunks to one update per frame. Key `message_scroller` rows by a stable message id.
A markdown source over `MARKDOWN_MAX_SOURCE_BYTES` (256 KiB) is shown as plain text.

The module documentation of `src/chat/mod.rs` holds the contract. `tests/chat_api.rs` composes a
transcript (message, tool-call, plan, approval and notice rows above a composer), and the catalog's
**Agent chat** page ([`examples/glyph-catalog`](https://github.com/frust-rs/frust/tree/main/examples/glyph-catalog)) plays a scripted turn
through every component. Known limits are in the `glyph-chat-*` entries of
[`docs/LIMITATIONS.md`](https://github.com/frust-rs/frust/blob/main/docs/LIMITATIONS.md). The family has headless tests and recorded Android walks of the
catalog page on two phones; no iPhone, macOS or screen-reader run is recorded.

Documentation and project home: <https://frust.dev>. Source: <https://github.com/frust-rs/frust>.

## License

The crate's SPDX expression is `(MIT OR Apache-2.0) AND OFL-1.1`: the Frust
sources are dual-licensed under [LICENSE-MIT](LICENSE-MIT) or
[LICENSE-APACHE](LICENSE-APACHE), and the bundled fonts are under the SIL Open
Font License 1.1.

Third-party material shipped in this package:

- Space Mono, OFL-1.1, Copyright 2016 The Space Mono Project Authors
  (<https://github.com/googlefonts/spacemono>): [fonts/space-mono/OFL.txt](fonts/space-mono/OFL.txt).
- IBM Plex Mono, OFL-1.1, Copyright (c) 2017 IBM Corp. with Reserved Font Name
  "Plex" (<https://github.com/IBM/plex>): [fonts/ibm-plex-mono/OFL.txt](fonts/ibm-plex-mono/OFL.txt).
