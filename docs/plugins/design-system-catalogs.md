# Design-System Catalogs: Glyph, Material, Cupertino and shadcn

The four other catalog crates and the deferred-erasure builder pattern.

Owning crates: `frust-glyph`, `frust-material`, `frust-cupertino`, `frust-shadcn`

Read when: changing a Glyph, Material, Cupertino or shadcn widget catalog, its tokens or its
extension seams.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/glyph` | The Glyph design-system plugin (`frust-glyph`): terminal-native, dark-first, monospace-led widget catalog — including its own switch-class control (`toggle`), since baseline `frust-widgets` deliberately ships no `Switch` — plus its bundled OFL monospace fonts; the app bar (compact/selection/large) honours `WindowInsets::corner_insets` (the iPadOS 26+ window control), heights unchanged; `corner_shift(false)` opts a pane-hosted bar out; it also consumes the top and left/right window insets with no opt-out, painting its fill edge to edge and centring a centred title in the safe span; `fab` (46 px, `.mini` 40 px, `Role::Button` named by `.tooltip`, instant fill-tint press feedback; an enabled fab is one Tab stop and Enter or Space press it); `page_dots` (`page n of m` status, optional per-dot `on_tap`); the `card_switcher` skin over the baseline pattern with `switcher_bar`/`switcher_chip` and `SwitcherBack` (Android back via `frust::back_fallback`, whose closures are stateless, so the skin takes an app-created handle that follows the mounted widget); the `floating()`/`card_stage()` elevation levels are standalone `const fn`s in `tokens/scales.rs`, since `frust_theme::Elevation` is a fixed struct; the opt-in `chat` cargo feature (off by default, so a default build gains no dependency) adds `frust_glyph::chat`, a family of controlled, non-reactive agent-conversation components (message scroller and rows, markdown, code and diff blocks, tool-call, plan, approval, notice, usage meter, composer) behind three optional dependencies (`pulldown-cmark`, `imara-diff`, `web-time`), whose content is agent-supplied and untrusted (no HTML, no image fetch, links reported only for validated schemes); contract in the `plugins/glyph/src/chat/mod.rs` module doc and [plugins/glyph/README.md](../../plugins/glyph/README.md) |
| `plugins/material` | The Material 3 (+Expressive) design-system plugin (`frust-material`): a 43-role token system (34 baseline `ColorScheme` roles + a 9-role `MaterialTokens` extension) with runtime HCT seed-color generation (`from_seed`), a feature-point `RoundedPolygon`/`Morph` shape engine backing a 35-shape catalog (`shapes::` is the crate's only morph engine — the legacy `shape_morph` module was retired), a unified interaction core with a pluggable haptics hook (`MaterialHaptics::fire` calls it when set, else forwards to the framework haptic sink — `SliderTick` as `Selection`, `None` as nothing; the other catalogs fire through `frust::authoring`; the app wires `frust-haptics` as the sink), 88 generated Material Icons vector constants, bundled Roboto Flex/Mono fonts, the M3E core-control catalog at reference parity — buttons (5 variants × 5 sizes, gradient decoration, overflow strategies), icon buttons, toggle button + button groups + segmented buttons, FAB, selection controls (checkbox/radio/switch), chips, sliders (incl. range), and a text field wrapping the baseline editable — plus its own `overlay` hosting seam (anchored + modal hosts, a sibling port of `frust-shadcn`'s; see *Design-System Plugins* below) and the containment/overlay/feedback tier built on it: menus (incl. submenu) and dropdowns, tooltips and a snackbar host, dialogs/bottom sheets/side sheets, a selection host, a search bar/view, cards and list families (incl. expandable/dismissible), dividers and badges, a carousel, progress/loading/refresh indicators, and date/time pickers — and the navigation/structure tier: a 4-constructor app bar family (top/search/bottom/sliver, the last collapsible; the top and sliver bars honour `WindowInsets::corner_insets` — the iPadOS 26+ window control — heights unchanged; `corner_shift(false)` opts a pane-hosted bar out; `app_bar`/`search_app_bar` self-inset by default (`.safe_area(true)`) — the **top** window inset grows the band with fill and shadow painted under the status bar, and the **left/right** insets pad the slots while the fill stays edge to edge, never double-inset under a consuming `safe_area`, `.safe_area(false)` opts out of all three, and the corner shift adds on top; `selection_app_bar`'s contextual branch consumes the same inset with its own `.safe_area(bool)` kept in step with the idle bar; `sliver_app_bar`/`bottom_app_bar` do not self-inset the top; top bars take `.container(AppBarContainer)` (theme role resolved at paint) and `.elevation(u8)` (shadow plus tonal surface role)), primary/secondary tabs, a two-spring liquid-indicator navigation bar/rail/drawer family (the bar self-insets the **bottom**, left and right window insets by default, so an app does not wrap it in `safe_area`: the fill runs edge to edge under the side insets and the destinations sit inside them, while a bar still wrapped in `safe_area` gets a fill that stops short of the edge; `.safe_area(false)` opts out for a bar embedded mid-screen, as material3-demo's catalog preview does; the fill is painted in `surface_container` through the consumed edge; default size `NavBarSize::Medium`, 80dp), floating/docked toolbars (scroll-hide + FAB 80→56 morph), a shape-morphing FAB menu, and a two-pod split button (popup + bottom-sheet menu routes). Every widget reads its labels and a11y strings from the `MaterialStrings` theme extension (precedence: explicit setter, then theme extension, then English; `DatePickerStringsOwned`/`TimePickerStringsCow` carry the picker tables), and `SnackbarController` queues with `enqueue`/`clear_queue`/`queue_len` beside the one-slot `show()`. `sliver_app_bar` has two modes. Uncontrolled (no `collapse`/`scroll_offset` prop) it is a sliver inside a `custom_scroll_view`: its geometry (pinned by default, `.floating(bool)` opt-in) is delegated to a `sliver_persistent_header` core it holds, not a second implementation. A set prop wins: the bar stays a box (laid out as a box child in a viewport). Controlled bars and the toolbar hide have no widget-owned scroll handle: the app feeds `ScrollView::on_scroll` into the widget's own controlled collapse/hide prop |
| `plugins/cupertino` | The Cupertino (iOS-styled) design-system plugin (`frust-cupertino`), including its own "Liquid Glass" `GlassScale` recipe |
| `plugins/shadcn` | The shadcn/ui design-system plugin (`frust-shadcn`), the tier's first external-origin catalog: a port of shadcn/ui v4 (its components include an app-shell `sidebar`, a `message`/`message_scroller` chat pair, and a `questionnaire` step-sequence form), its own token system (vendored `neutral` base plus six sibling palettes folded onto the baseline `ColorScheme`, a `ShadcnTokens` extension for the roles it has no baseline analogue for), an `overlay` hosting seam for its anchored and modal panel families — every modal component animates its exit, and every anchored panel takes a prop-driven `.open(bool)` for the same (see *Design-System Plugins* below) — and its own bundled Inter + JetBrains Mono variable fonts |

## Design-System Plugins

- **`frust-shadcn`'s `scroll_area` establishes the *deferred-erasure builder* pattern**, for any
  wrapper needing an owned-value builder method (`.physics(...)`-style) to reach its child after
  construction: the child sits un-erased in a `Cell<Option<...>>` until a memoized
  `OnceCell<AnyView<_>>` erases it on first `build`/`rebuild`, since `View`'s own methods take only
  `&self` and cannot move it. A future wrapper component in this position should reach for this
  shape rather than re-inventing it.

- **Glyph list, accordion, tag, dialog and stat-card slots.** `glyph_list_row(title)` is the
  list row that holds views: `leading` and `trailing` view slots, `sub`, `meta`, `chevron`,
  `selected(bool)` (the accent check mark) and `divider(bool)`, with `on_press` the only activation
  (a pointer release inside the row; no keyboard or focus activation, like the other Glyph rows).
  The data-only `glyph_list` takes `GlyphListItem::selected(bool)` for the same mark. The accordion
  takes `leading(view)` and `count(text)` inside the toggle area, and `trailing(view)` outside it,
  so a press on the trailing view never toggles the group. The tag takes `leading(view)` (a
  decoration that receives no events) and `secondary(text)`. The dialog takes
  `title_trailing(view)` (the title then ellipsizes on one line) and `semantics_label(text)`. The
  `stat_card` takes `delta`, `value_size`, `padding`, `label_color`, `value_color`, `background`
  and `sub_color`, besides those under *Glyph component options* below. `glyph_list_row` also takes
  `fill(GlyphRowFill)` (`Surface`, the default, or `None`), `corner_radius` and
  `selected_style(GlyphRowSelected)` (`Check`, the default, `Filled` or `Tinted`), and `glyph_card`
  takes `radius`.
- **Glyph workbench components** (an editor- or console-style shell; the catalog example's Workbench
  section, its eleventh, demos each). Navigation and chrome: `glyph_rail` over `rail_item` tiles
  (badges, a scrolling item area between fixed leading and trailing slots); `tab_chips` over
  `tab_chip` (index, leading and status views, close, pinned actions); `glyph_status_bar` over
  `status_segment` and `status_view` (priority-ordered dropping when narrow); `section_header`
  (count and trailing action); `glyph_search_field`. Data and input: `glyph_table` (sortable header
  over a virtualized body, controlled sort and selection); `glyph_stepper` (controlled,
  press-and-hold repeat at `STEPPER_REPEAT_DELAY` then `STEPPER_REPEAT_INTERVAL`); `glyph_two_pane`
  over `pane_section` (list and detail, one pane under its breakpoint). Marks: `count_pill`,
  `count_pill_n`, `status_dot`; `glyph_kbd`, `glyph_kbd_chord` and `glyph_kbd_for(&Chord)` key caps,
  which also trail a `MenuItem` through `shortcut` / `shortcut_parts`; `AvatarView::status`,
  `status_color` and `corner_badge`. Banners: `alert_with` (an action slot) and
  `AppBarView::banner_action`, with `BannerVariant::Info`. Overlays are in
  [design-system-overlays.md](design-system-overlays.md). `tab_chips` takes `on_long_press(state,
  index)` (a held primary press on a chip's body; the release then selects, closes and pans nothing)
  and `on_secondary_tap(state, index, details)` (a right click on a chip, close mark included; it
  selects nothing); `glyph_list_row` takes `on_long_press` and `on_secondary_tap(state, details)`.
  `details` is a `SecondaryTapDetails` whose `local_position` is widget-local (the strip or the
  row), not window space. Both fire on the `Housekeeping` pass or the release, add no accessibility
  action (the app offers the same menu another way), and a secondary press fires only for its own
  `Up` (the same-press rule in [gestures.md](../widgets/gestures.md)). No other Glyph component acts
  on a secondary press. `segmented_control` takes `counts(Vec<Option<u32>>)`, a count pill after
  each label (entry `i` for segment `i`; a missing entry or `None` shows none). `glyph_rail` takes a
  second group of tiles: `secondary(items)` pinned at the bottom under a hairline divider (scrolling
  after the main tiles on a rail too short to pin it), with its own
  `secondary_selected(Option<usize>)`, `on_secondary_select` and `secondary_label`; indices are
  positions in that list. `trailing` remains for non-selectable content (a settings button, an
  avatar).
  Shape and size options: `segmented_control` takes `container_radius`, `segment_radius`, `height`
  and `stretch`; `glyph_stepper` takes `button_radius` and `value_size`; `glyph_table` takes
  `border` and `corner_radius`; `glyph_status_bar` takes `fill`; `glyph_two_pane` takes
  `list_footer` (pinned under the list) and passes `row_fill`, `row_corner_radius` and
  `row_selected_style` to its list rows. A filter field with a custom height and radius is
  `glyph_search_field(..).height(..).corner_radius(..)`.

- **Glyph selection tone.** `SelectionTone::Accent` (the default) marks selection with the primary
  roles; `Neutral` uses the foreground roles, leaving the accent for a screen's one primary action.
  `tab_chips`, `tabs`, `radio` and `segmented_control` take `selection_tone(..)`, each documenting
  which of its parts change; a new selectable Glyph component takes the same option.
- **Glyph disabled state.** `radio` and `segmented_control` take `disabled(bool)`, and a menu entry
  takes `enabled(false)`: painted at 0.38 alpha, inert, and disabled in semantics.
- **Glyph component options**, contracts in rustdoc:
  - Menu entries: `checked` (a check mark) and `trailing_text`.
  - Popover: `scrim`.
  - Command palette: `row_height`, `top_offset`, `section_dividers`, `prompt` / `prompt_icon`,
    tones through `PaletteItem::mark_tone` / `group_tone`; a long label or detail is cut with an
    ellipsis before the hint and key caps.
  - App bar: `on_title_press` makes the title a button. `fill(Color)` replaces the base fill, for a
    bar that blends with a page on another surface role; the selection wash and the elevated shadow
    composite over it. The banner strip sits below the bar and is not filled.
  - Tab chips: `style(TabChipStyle::Detached)` draws separate chips, each with a 1 px `outline`
    border and the theme's small corner radius, 8 px apart (a press in a gap selects nothing). The
    selected one has a border in the selection tone's colour (`on_surface` under `Neutral`,
    `primary` under `Accent`), a translucent `on_surface` fill and no top line; the focus ring is
    2 px. The default is `TabChipStyle::Attached`.
  - Stat card: `sub`, a `trailing` view slot, `chevron` and `on_press`.
  - Section header: `caption_size`, `color` and `min_height`.
  - Status segment: `on_press_at` also receives the segment's window rectangle, to anchor on.
  - Card: `padding` and `slot_gap`. Progress: `fill_color` and `track_color`.
  - Dialog: `max_width`. List row: `matches` emphasizes byte ranges of the title.
- **Compose these in the app**; Glyph deliberately offers no component option for them:
  - a one-line banner with lead, detail and action;
  - a strip of several stats;
  - a row with a bold name beside a dim detail;
  - a multi-column action grid (put it inside a popover with a scrim);
  - scrolling a given child into view in a sheet (use a keyed `ListView` or an `ItemStrip` with
    `ScrollController::scroll_to_item`).

- **Which Glyph toast API.** For a simple message use the string queue (`toast_host` with
  `show`): one toast at a time, a fixed 2.4 s hold, no input, an append-only list. For a duration,
  a sticky toast, actions or a close affordance use `toast_host_with` over `toast_spec`: the app
  owns the list and removes each entry on its `on_dismiss` (`ToastDismiss`). Give a toast that can
  repeat an `.id(..)`; without one, equal toasts are indistinguishable and a text change restarts
  the toast.

## Key Types

| Type | Purpose |
|------|---------|
| `ButtonDecoration` / `OverflowObserver` | `frust_material`'s button-family extension seams: pluggable gradient decoration and label-overflow-strategy observation |
