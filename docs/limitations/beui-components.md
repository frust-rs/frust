# Limitations: beUI components

Named gaps in the beUI component, agents and blocks catalogs: focus, consent, density, sidebar, modal back.

### `beui-overlay-seam` — the anchored host needs bounded constraints

**Observed**: `overlay::anchored`, beUI's non-modal trigger-relative host (see
PLUGINS_ARCHITECTURE.md's Design-System Plugins for the seam itself, and
`shadcn-anchored-exit-needs-kept-mounted` for its kept-mounted exit ramp, which beUI's anchored host
shares), in its default inline mode fills whatever area it is given and expects bounded constraints, so it cannot sit inside a
`frust::scroll_view` (whose child gets an unbounded max on the scroll axis) — the `beui-demo` gallery
hits this directly: `citations`' hover preview is documented to mount through `overlay::anchored`,
but the gallery's page slot is itself a scroll view, so the demo instead reads the hover through
`on_hover_change` and paints the same preview panel inline, in a page-owned slot the caption names
as the workaround. The same inline host is why a `select` or `multi_select` inside a modal (such as
`center_morph_modal`) needs `.floating(true)`: without it the open panel enlarges the modal to its
whole maximum height and paints under the modal's clip. Floating lifts the contract at the costs
`overlay-portal-v1-scope` item 3 names.

**Applies to**: every component still mounted through `overlay::anchored` — popover, context menu,
the dropdown panels of select/combobox/multi_select, citations' preview, and
`blocks::morphing_search`'s panel. `tooltip` no longer mounts
through this host at all: it rides the framework overlay portal instead (see
`overlay-portal-v1-scope`), so it carries no gap from this entry.

**Why accepted**: the same bounded-constraints/no-scroll-view mounting contract `frust_shadcn`'s and
`frust_material`'s `overlay::anchored` hosts already carry (`overlay/mod.rs`'s "scroll-view trap" in
all three catalogs) — the remedy is at the mount site, not the host, and the gallery demonstrates the
correct workaround rather than avoiding the case.

**Evidence**: `plugins/beui/src/overlay/mod.rs` ("The scroll-view trap");
`plugins/beui/src/components/select.rs` module docs ("Floating", "Inside a modal");
`plugins/beui/src/agents/citations.rs` module docs (the `overlay::anchored` mounting sequence);
`examples/beui-demo/src/pages/agents/panels.rs`'s `citation_panel` (the inline workaround and its
caption); `plugins/beui/src/components/tooltip.rs` module docs ("Riding the framework portal" — the
section documenting `tooltip`'s move off this host onto the framework overlay portal instead).

### `beui-focus-and-keys` — five named focus/keyboard gaps across the catalog

**Observed**: five related gaps, the first four named in their components' own source:

1. **No type-ahead or keyboard list navigation.** `select`, `combobox`, and `multi_select` ship none
   of Radix's jump-to-typed-match or arrow-key row traversal — a wrapped editable owns the focus
   path instead, the same v1 boundary `shadcn-select-no-typeahead-fixed-height` already documents
   for `frust_shadcn`.
2. **A container cannot release a descendant's focus session.** `feedback_widget` does not blur its
   message field when the panel closes while the field holds focus — the framework gates the orphan
   mark on a live focus chain a rebuild cannot see (`docs/CODE_STANDARDS.md`), so the session stands
   until the next press elsewhere blurs it. The close is a paint-only morph (the widget stays mounted
   and keeps its focus), so keystrokes and IME composition keep routing into the now-invisible field
   for as long as the session stands. Clearing the field on close discards what it holds but does
   not end the capture; only unmounting the block, or an app-owned barrier that takes the next
   press, ends the session — so an app hosting a sensitive value there unmounts it on close.
3. **`hold_action_button`'s `on_complete` fires on the next event pass, not the instant the fill
   lands.** The fill is advanced during paint, which carries no `EventCtx` to call an app callback
   through; the completion is latched at paint and drained on the next pointer event the widget
   sees (release, for a real hold gesture) — the same paint-vs-event boundary
   `no-plugin-reachable-deferred-state-callback` documents, with no `Housekeeping` flush seam on the
   public facade to close it. Keyboard activation (`Enter`/`Space`) is not ported either, for
   `hold_action_button` and `slide_action_button` alike.
4. **No built-in auto-dismiss.** `animated_toast_stack` ports no timer and carries no `duration`.
   Upstream's timer lives in a React hook; here a widget cannot drive the dismissal, because a
   countdown expiring in `paint` has no route to `&mut State` and `frust::time::Timer`'s callback
   carries none either. The app owns the schedule (its own `Timer` or signal drops the entry, and
   the exit plays from there).
5. **Controls that hit-test their own presses are no Tab stops.** The root Tab/Shift+Tab traversal
   stops on `button`, `checkbox`, `radio`, `switch`, `range_slider`, the `select` trigger and `tabs`
   while enabled, and on a pressable `card`, `chip` or `grouped_list` row, a `disclosure` and a
   `choice_group`. No other control answers `Widget::is_focusable`, so Tab skips it and it does not
   activate from the keyboard: for example `theme_toggle`, `adaptive_stepper`, `wheel_picker`,
   `file_tree`, `table`'s sortable headers, `bouncy_accordion`, `dock`, both
   `expanding_arrow_button` controls, and the presses the `agents` and `blocks` parts hit-test
   themselves. An overlay host returns focus on close to an opener that is a Tab stop; after an
   overlay opened from one of these controls closes, focus goes to the last Tab stop that held it
   before, if any.

**Applies to**: `frust_beui::components::select`/`combobox`/`multi_select`,
`frust_beui::blocks::feedback_widget`, `frust_beui::components::expanding_arrow_button` (both
`hold_action_button` and `slide_action_button`), `frust_beui::components::animated_toast_stack`;
(5) every interactive `frust_beui` control not named as a Tab stop in item 5.

**Why accepted**: (1) mirrors an already-accepted shadcn boundary; (2) and (3) are framework-level
gaps with no plugin-tier fix available, already accepted for their originating catalogs/entries;
(4) is a correct reading of what a widget can own versus what only the app's own clock can drive;
(5) is per-control opt-in work (`is_focusable`, Space/Enter activation, `SemanticsCtx::set_focused`,
a ring read through `PaintCtx::is_focused_for_ring`) done so far only for the controls item 5 names.

**Evidence**: `plugins/beui/src/components/select.rs`, `combobox.rs`, `multi_select.rs` module docs
("No type-ahead"/"No type-ahead, and no keyboard list navigation");
`plugins/beui/src/blocks/feedback_widget.rs` module docs ("Closing does not blur the message
field", "It reserves its open box and paints inside it" — the morph is pure paint, no rebuild);
`plugins/beui/src/components/expanding_arrow_button.rs` module docs ("fires on the next
event pass", "Keyboard activation is not ported"); `plugins/beui/src/components/animated_toast_stack.rs`
module docs ("No timer"); for item 5, no `is_focusable` implementation under
`plugins/beui/src` outside tests except in `components/{button,card,checkbox,chip,choice_group,disclosure,grouped_list,radio,range_slider,select,switch,tabs}.rs`,
the Tab-order test `tab_walks_every_control_in_order_and_shift_tab_walks_back` in
`components/button.rs`, and `a_host_opened_by_pressing_a_button_returns_focus_to_that_button` in
`overlay/modal.rs`.

### `beui-no-file-drop` — `file_upload`'s dropzone does not accept an OS file drop on its own

**Observed**: `blocks::file_upload` wires no `drag_target`. Its dropzone is driven through
the `on_browse` callback `file_upload(items, on_browse)` takes and the free function
`file_upload::add_files`, and `FileUploadView::dragging` is a prop, never an observed
drag state, so a file dropped on it does nothing unless the app wires the drop itself.

**Applies to**: `frust_beui::blocks::file_upload` on every platform; Android, iOS and web have no OS
file-drop signal at all (`file-drop-desktop-only`).

**Why accepted**: on desktop an app wraps the block in `frust::drag::drag_target` with a `Vec<PathBuf>` payload,
hands the dropped paths to `add_files`, and drives `dragging` from the drag session. The block needs
no shell access of its own.

**Evidence**: `plugins/beui/src/blocks/file_upload.rs` (`file_upload`'s `on_browse`, `add_files`,
`FileUploadView::dragging`); no `drag_target` use under `plugins/beui/src`.

### `beui-consent-correlation-is-opt-in` — a decision/action callback only correlates to its request when the caller sets an `id`

**Observed**: `agents::tool_approval` and `agents::approval_card` each expose two decision
callbacks: `ToolApprovalView::on_decision`/`ApprovalCardView::on_action` (the default, no request
identity) and `ToolApprovalView::on_decision_with_id`/`ApprovalCardView::on_action_with_id` (which
also report `Option<String>` — `Some(id)` when the builder's own `id(..)` was set on that card,
`None` when it was not). Neither module derives a fallback identity from its content — `tool`/
`title` are not unique — so an app that leaves `id` unset and wires only the id-less callback
cannot distinguish which of several overlapping requests a decision answers.

**Applies to**: `frust_beui::agents::tool_approval::ToolApprovalView` and
`frust_beui::agents::approval_card::ApprovalCardView`.

**Why accepted**: correlation is opt-in by design — a caller with only ever one open request at a
time has no need for it, and forcing an `id` on every card would be surface no single-request
caller wants. The hazard is the id-less path being the default: a caller that grows to multiple
concurrent requests without also switching callbacks silently routes consent to the wrong one.

**Evidence**: `plugins/beui/src/agents/tool_approval.rs` module docs ("Correlating a decision with
the request it answers") and `ToolApprovalView::id`/`on_decision_with_id`;
`plugins/beui/src/agents/approval_card.rs` module docs ("Correlating an action with the review it
answers") and `ApprovalCardView::id`/`on_action_with_id`.

**Trigger for removal**: a required-id builder variant, or a lint/debug-assert that catches an
id-less callback wired alongside more than one concurrently open card.

### `beui-agents-degradations` — named gaps across the `agents` catalog beyond the not-ported items above

**Observed**: recurring, named gaps across `frust_beui::agents`, each a platform or scope boundary
rather than an oversight:

- **No syntax highlighting.** `code_block` and `tool_approval`'s optional code value ship no shiki
  equivalent — every line is one monochrome `CodeTokenClass::Plain` run, with a token-class seam
  left for a future highlighter rather than colors baked per-theme the way shiki's are.
- **`file_diff` takes a pre-parsed `FileDiffModel`.** The caller supplies hunks/lines already split;
  no diff algorithm runs in this crate.
- **No scroll viewports in agent lists.** `code_block`, `file_diff`, `tool_result`, and
  `agent_activity` clip rather than scroll their bounded-height bodies — none reads a scrollable
  viewport, only a "bounded and following" one.
- **No favicons.** `citations` renders numbered chips instead of `useFavicon`'s fetched/fallback
  images; `CitationStack`'s overlapping-favicon cluster is dropped with it.
- **`streaming_response`'s reveal ramp is this port's own** — upstream does not animate streamed
  text arriving at all.
- **Clipboard is the app's.** `tool_result` and `code_block`'s copy actions have no clipboard to
  copy to (that is the app's own clipboard plugin's job), so both report a copy request rather than
  performing one.
- **Avatars are text, not a slot.** `message`'s avatar takes initials text, not upstream's
  arbitrary `ReactNode`.
- **`image_generation` drops blur** on its media-reveal states, the catalog-wide blur absence (see
  `beui-backdrop-blur-degraded`).
- **`ai_sidebar` has no drag-and-drop and no inline rename** — moves run through the four
  `Alt+Shift+Arrow` commands (`AiSidebarView::on_move`, `ai_sidebar_move`), and a host renames
  through `ai_sidebar_rename` from its own dialog.
- **Agent lists auto-collapse silently** — `todo_list`'s and `agent_activity`'s automatic
  `collapseOnComplete` flips an internal flag rather than reporting through a callback, the
  rebuild-driven variant `no-plugin-reachable-deferred-state-callback` now also documents.
- **`chat_app`'s user bubble is `Soft`, not upstream's default variant** — a deliberate visual
  choice for the assembled example, named in its own module doc.

**Applies to**: `frust_beui::agents::code_block`/`tool_approval`/`file_diff`/`tool_result`/
`agent_activity`/`citations`/`streaming_response`/`message`/`image_generation`/`ai_sidebar`/
`todo_list`/`chat_app`.

**Why accepted**: each is either an inherited platform gap already accepted elsewhere (clipboard,
deferred-callback), a named scope line (shiki, pre-parsed diff model, favicons, drag-and-drop,
inline rename), or
a deliberate design choice recorded in its own module doc (the reveal ramp, the bubble variant).

**Evidence**: `plugins/beui/src/agents/code_block.rs`, `tool_approval.rs`, `file_diff.rs`,
`tool_result.rs`, `agent_activity.rs`, `citations.rs`, `streaming_response.rs`, `message.rs`,
`image_generation.rs`, `ai_sidebar.rs`, `todo_list.rs`, `chat_app.rs` — each module's own
"Degradations against the web original" (or "against upstream") section.

### `beui-blocks-degradations` — named gaps across the `blocks` catalog

**Observed**: recurring, named gaps across `frust_beui::blocks`, each a platform or scope boundary:

- **`notification_stack` animates its own height.** frust hit-tests a widget's layout box only, so
  the box grows downward as the stack spreads and the expanded stack displaces what is below it
  rather than covering what is above it.
- **`swipeable_list`'s thresholds are distance-only.** Upstream's release rules pair a distance arm
  with a velocity arm. Only the distance arm is ported (the velocity arm's constants are recorded,
  unused), although drag recognizers do publish a release velocity (`DragEndDetails::velocity`), so
  a fast, short flick that upstream would open springs back here.
- **No outside-press dismissal for `expandable_tabs`/`notification_stack`.**
- **No pointer-type distinction** anywhere in the catalog — the contact's source rides beside the event
  (`EventCtx::pointer_id`), but no beUI component reads it, so a mouse and a touch press are handled identically.
- **`morphing_tabs`' active-tab order commits on release, not after the neighbours settle.**
- **Text narrowing (`ReactNode` → `String`) in stack/list rows** — `notification_stack` and similar
  row-based blocks take plain text where upstream takes arbitrary content, the same narrowing
  `shadcn-otp-table-button-api-gaps` names for `table`'s header/footer.
- **`marquee` is not interactive** — only hover pauses it; a press does not.
- **`theme_toggle`'s reveal is scoped to the toggle itself**, not the full viewport upstream's View
  Transition API sweeps.

**Applies to**: `frust_beui::blocks::notification_stack`/`swipeable_list`/`expandable_tabs`/
`morphing_tabs`; `frust_beui::components::marquee`/`theme_toggle`; no-pointer-type-distinction
applies catalog-wide.

**Why accepted**: each is a named platform gap (no out-of-flow layout) or a scope line recorded in
its own module doc, not a regression found later.

**Evidence**: `plugins/beui/src/blocks/notification_stack.rs`, `swipeable_list.rs`,
`expandable_tabs.rs`, `morphing_tabs.rs`, `plugins/beui/src/components/marquee.rs`, `theme_toggle.rs`
— each module's own "Premise correction"/"Degradations" sections; no `PointerSource` use under
`plugins/beui/src`.

### `beui-density-partial-coverage` — `Density::Touch` resizes only the parts that read `BeuiMetrics`

**Observed**: `frust_beui::theme_with_density(Density::Touch)` and `install_with_density` attach a
`BeuiMetrics` touch set (a 44 px minimum target on Apple targets, 48 px elsewhere, and larger type
steps), and an app can attach its own set with `theme_with_metrics` and `install_with_metrics`.
Only the parts that resolve the metrics follow them: the components `alert`, `animated_badge`,
`animated_toast_stack`, `avatar`, `button`, `card`, `checkbox`, `chip`, `choice_group`, `combobox`,
`disclosure`, `grouped_list`, `input` (and `textarea`), `key_value`, `multi_select`, `radio`,
`range_slider`, `select`, `switch`, `tabs` and `theme_toggle`, and the agents `message`,
`message_bubble` and `prompt_input`. Every other beUI part (the remaining components, the agents
and the blocks) lays out from `frust_beui::style`'s constants and keeps the comfortable sizes
under a touch theme. Two narrower gaps sit beside that list. The button follows the density but
still paints its stateful variant's state icon (spinner, check, cross) at the fixed `ICON_SIZE`.
`checkbox`, `radio` and `switch` meet the touch minimum by growing their hit box only: the painted
box, ring or track keeps its comfortable size, so under a touch theme the control sits visibly
inset from its laid-out edge rather than filling it.

**Applies to**: `frust_beui` under a touch (or any custom-metrics) theme: every part not listed
above and the button's state icon; the painted size of `checkbox`, `radio` and `switch`.

**Why accepted**: moving a part onto the metrics is per-part opt-in work (`style.rs`'s "Density"
section: a part still reading a constant paints the comfortable size), and the listed parts are the
ones a phone content screen is built from. Growing only the hit box keeps the painted control the
size its design draws while still clearing the touch minimum.

**Evidence**: `plugins/beui/src/tokens/metrics.rs` module docs and every `BeuiMetrics::resolve`
call site outside a test module under `plugins/beui/src`;
`plugins/beui/src/components/button.rs`'s `paint_state_icon` (`ICON_SIZE`);
`plugins/beui/src/components/{checkbox,radio,switch}.rs` (the laid-out rect against the painted
box); `examples/beui-demo/README.md` ("Phones", "Device gates").

**Trigger for removal**: each part leaves the list as it moves onto `BeuiMetrics`.

### `beui-sidebar-no-mobile-drawer` — `animated_sidebar` ports the desktop panel only; a phone navigation layout is the app's

**Observed**: upstream's animated sidebar carries a portalled mobile drawer behind a
`(max-width: 767px)` media query; `frust_beui::components::animated_sidebar` ports the desktop panel
and its menu only, so a narrow window keeps the rail. An app that wants a phone layout builds it
from `components::drawer` (or another `overlay::modal` part) and its own layout-width decision.
`examples/beui-demo`'s phone shell — a top bar and the page list in a beUI `drawer` below 720
logical px of layout width — is that app-side code, not a catalog part.

**Applies to**: `frust_beui::components::animated_sidebar` used as an app's navigation on a phone.

**Why accepted**: the drawer is `overlay::modal` plus a `WindowMetrics`-driven choice that belongs
to the app — an app picks a sidebar or a drawer rather than handing one widget both.

**Evidence**: `plugins/beui/src/components/animated_sidebar.rs` module docs ("The mobile drawer");
`examples/beui-demo/src/nav.rs` (`COMPACT_BREAKPOINT`, the phone shell); `examples/beui-demo/README.md`
("Phones").

**Trigger for removal**: a catalog drawer mode for `animated_sidebar`; none planned.

### `beui-stack-modal-no-back-press` — a beUI modal, drawer or sheet mounted in a `Stack` does not receive the system back press

**Observed**: beUI's `overlay::modal` host answers a system back press only when `show_modal`
pushed it as a navigator page (the page carries `BackPolicy::DismissAnimated`, or `BackPolicy::Veto`
for a non-dismissable modal). Mounted in the app's own `Stack` instead — the kept-mounted shape —
a modal, `drawer` or `bottom_sheet` has no page for the navigator to consult, so the back press
passes it by and acts on whatever is underneath. The app wires the press itself with a
`frust::BackFallback` (`frust::back_fallback`) that claims it while the overlay is open and runs
the app's own close; `examples/beui-demo` does this for its phone page list and its Overlays page.

**Applies to**: every `frust_beui` part hosted by `overlay::modal` (`morphing_modal`,
`center_morph_modal`, `blocks::command_palette`, `drawer`, `animated_sidebar`'s edge mount,
`bottom_sheet`) when mounted in a `Stack` rather than through `show_modal`.

**Why accepted**: the back press is a navigator signal, and a `Stack`-mounted host is not a
navigator page; `BackFallback` is the framework's app-level seam for exactly this, and the app is
the only party that knows which overlay a press should close.

**Evidence**: `plugins/beui/src/overlay/modal.rs` module docs ("Dismissal, and the navigator seam":
"A back press, when pushed by `show_modal`"); `crates/frust/src/back_glue.rs` (`BackFallback`,
`back_fallback`); `examples/beui-demo/src/lib.rs` and `src/pages/motion/overlays.rs` (the two
`BackFallback`s).

**Trigger for removal**: a modal host that registers its own back interest while open.

### `beui-select-list-clips` — a long `select`, `multi_select` or `combobox` list is clipped

**Observed**: the option panel is capped in height (300 px for `select`, 256 px for `combobox` and
`multi_select`) and the rows past the cap are clipped. The list does not scroll.

**Applies to**: `frust_beui::components::select`/`multi_select`/`combobox` on every platform.

**Why accepted**: a scrollable panel would have to mount a `frust::scroll_view` under an overlay
host, which `beui-overlay-seam` rules out, and these lists keep no scroll offset of their own as
`blocks::command_palette` does. Keep a `select`'s options few; the query field of `combobox` and
`multi_select` narrows the list.

**Evidence**: `plugins/beui/src/components/select.rs` module docs ("No scroll"), `combobox.rs` and
`multi_select.rs` module docs (the height cap).

### `beui-pull-overscroll-no-refresh` — some overscroll-fed pulls never refresh

**Observed**: `pull_to_refresh(..).overscroll(..)` calls `on_refresh` only when an `Up` ends a press
that reached the container and during which the overscroll went further past the top. A container
inside a scroll surface has its press cancelled when the surface takes the drag: the indicator
moves, and nothing refreshes. Overscroll reported with no press down never refreshes either, and
wheel and trackpad scrolling press nothing.

**Applies to**: `frust_beui::components::pull_to_refresh` where the pull comes from `overscroll`.

**Why accepted**: the reported overscroll carries no release, so the container learns of it only
from its own pointer events. Put the scroll surface inside the container, as a child `ScrollView`
is.

**Evidence**: `plugins/beui/src/components/pull_to_refresh.rs` module docs ("What refreshes") and
the `Up`/`Cancel` arm of `PullToRefreshWidget::event`.

