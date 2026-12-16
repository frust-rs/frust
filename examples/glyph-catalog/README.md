# glyph-catalog

A standalone Frust example app showcasing the **entire Glyph design system**,
and *only* the Glyph design system — every token scale, every `frust_glyph`
widget, the `Button` styles and baseline form controls under the Glyph
theme, and all of `frust::motion`'s transition patterns — faithful to the
three vendored reference builds (dark, light, motion).

It doubles as a living demo of `PatternSwitcher`, the navigator's Glyph page
transitions, the brightness swap, and reduced-motion collapse.

Plugin, native-widgets, platform-view-compositing, and responsive-layout
demos are **not** part of this catalog's charter — those live in
[`examples/playground`](../playground) instead.

## What it shows

A header (app title + a brightness toggle + a reduce-motion toggle) sits above
an 11-tab section strip, each tab hosting one catalog section in a
`pattern_switcher` (`GlyphSlide`) so switching tabs plays a themed slide
transition:

1. **Foundations** — live color/type/radius token specimens (every swatch
   re-resolves from the current theme, never a hardcoded hex).
2. **Buttons + Forms** — every `ButtonStyle`, `.small()`, a loading demo, the
   `frust_glyph::fab` floating action button (regular, mini, disabled), plus
   the baseline form controls (`text_input`, `checkbox`, `radio`, `slider`)
   rendered under the Glyph theme, alongside the Glyph catalog's own
   `frust_glyph::toggle`; then Glyph key caps (`glyph_kbd`), a search field
   (`glyph_search_field`) and a stepper (`glyph_stepper`).
3. **Feedback** — badges, count pills and status dots, dismissible tags,
   alerts (one with an action and a close mark), a status bar, toast triggers
   (string and typed), and the progress/skeleton/dots loaders.
4. **Navigation** — a standalone tabs demo, segmented control, breadcrumb, two
   `glyph_nav_bar` strips (character glyphs vs. vector icons), a vertical
   `glyph_rail`, a chip tab strip (`tab_chips`), and avatars (with status dots
   and corner badges). Chips open a headed `glyph_menu` on a long press or a secondary click, and
   the rail carries a secondary group.
5. **Content** — cards, a stat-card grid, a list, section headers over list
   rows (the first two also open a headed menu on a long press or a secondary click), a
   sortable data table (`glyph_table`), a two-pane settings scaffold
   (`glyph_two_pane`), an accordion, an empty state, a staggered terminal
   block, and a tooltip that also opens on a mouse hover.
6. **Overlays** — a confirmation dialog, a live-filtered command palette, a
   grouped keyboard-first palette, a `SlideUp` bottom sheet, and a side sheet
   and a drawer, each pushed through the shared navigator; plus an inline
   docked panel, the same panel pulled out by an edge-pan swipe from the leading edge, and two
   `glyph_popover` tiles anchored to their own painted rect.
7. **Motion** — all 11 reference motion demos (press feedback, toggle spring,
   tab indicator, accordion height, modal, bottom sheet, command palette,
   toast, staggered log reveal, a composable screen-transition picker, and a
   boot sequence), a **card switcher** stage (12), plus a live `theme.motion`
   duration/easing token table and a reduced-motion status note.
8. **Interactions** — eight moments tied to a simulated muxr event stream: a
   connection heartbeat, a session-attach card morph, a new-session boot
   sequence, a token-revoke character scramble, a long-press charge ring, a
   pull-to-refresh rain burst, a live-output waveform, and a copy-to-clipboard
   burst.
9. **AppBar** — an inline anatomy diagram plus six pushed full-screen
   variations of the catalog's own root `frust_glyph::app_bar`: scroll collapse,
   back-nav title crossfade, an overflow menu (items with key-cap shortcuts),
   selection mode, and a connection banner (a Retry now banner action, and an
   info notice with a Dismiss action).
10. **Agent chat** — a scripted agent turn played through every
    `frust_glyph::chat` component (the opt-in `chat` feature, enabled by this app): the
    message scroller with user, assistant and thought rows, a plan, four tool calls (text
    output, an edit diff, a new-file diff, a failure), three approval cards (one to answer,
    one that expires on its 30 s countdown, one answered elsewhere), a streamed markdown
    reply (a table, a task list, a code fence held open for a moment, a safe link, an unsafe
    link, raw HTML and an image shown as text), notices, a usage meter and the composer. Controls: **Play turn**
    sends the demo prompt, **Load 5,000 rows** installs a synthetic transcript to exercise
    the virtualized list, **Restart** resets the transcript. Links and copies only raise a
    toast. Unlike the other sections the page owns its scrolling (the shell gives it the
    bounded body rather than wrapping it in a `scroll_view`) and sits above the soft
    keyboard so the composer stays visible. Leaving the section restarts the transcript.
11. **Workbench** — the workbench components composed into one tablet-style shell:
    a rail, a search field (with a key-cap hint) that opens a grouped command
    palette, a sidebar of section headers over rows with status dots and count
    pills, a stage of tab chips over a sortable table and a font-size stepper, a
    docked inspector, and a status bar. **Run build** raises a sticky toast with
    two actions; Mod+K, Mod+I and Mod+B open the palette, toggle the inspector
    and run a build. On a wide window the inspector pushes the content aside;
    on a phone it falls back to an overlay behind a scrim. Like Agent chat, the
    page fills the bounded body itself.

Two toast hosts overlay every section: the string FIFO (Feedback's and Motion's
toast triggers queue into it) and, at the bottom right, the typed
`toast_host_with` host that Feedback's typed toasts and the Workbench's build
toast go through.

## Running

```bash
# Desktop preview (the manual visual gate):
cargo run

# On a device (Android / iOS):
frust run -d <device-id>
```

This is a standalone package (its own `[workspace]` root and `Cargo.lock`,
excluded from the Frust root workspace — the same shape as
`examples/huddle`), so build/test/gate it from **this directory**, never
with `-p` from the repo root:

```bash
cargo build --locked && cargo test \
  && cargo clippy --all-targets -- -D warnings && cargo fmt --check
```

### Screenshots / visual gate

No automated pixel-diff or headless-screencap tooling exists in this repo
(the same convention [run-and-web](../../docs/development/run-and-web.md) documents for every
other example);
capturing one screenshot per section is therefore a **manual gate** for a
person at a desk, not something a sandboxed, display-less CI
run could produce:

1. `cargo run` from this directory (desktop preview).
2. Click each of the 11 tabs; toggle brightness (◐/◑) and reduce-motion
   (▶/⏸) at each tab, confirming every specimen/demo repaints live (no stale
   hardcoded color, no residual animation once reduced-motion is on).
3. A screenshot tool of the reviewer's choice (`cmd+shift+4` on macOS, or an
   OS screenshot utility) captures each of the 11 states for a visual diff
   against the vendored reference builds.

The automated gate this repo *does* ship — `tests/smoke.rs`'s
`every_page_mounts_at_every_size_and_brightness` — headlessly proves every
real section builds/lays out/paints without panicking at 2 viewport sizes ×
both brightnesses (see that test's doc comment); it is a structural-soundness
proof, not a substitute for the visual gate above.

## Theming

This app's `setup` block seeds `frust_glyph::baseline()` as the app-wide
default theme (dark-first) — a shell's own built-in fallback is
`Theme::neutral()` now, so an explicit install is required. The header
toggles rebuild the theme via a `ThemeBuilder` over the Glyph baseline
(`.brightness(...)` + `.map_motion(...)` for the reduced-motion flag) and force
it app-wide with `set_app_theme`. Toggling reduced-motion collapses every
transition pattern used across the catalog (the section `pattern_switcher`,
the Motion page's own demo switchers, and every navigator push) to a short
linear crossfade — a framework-level guarantee, not something this app
implements itself.

## Coverage

Cross-referenced against the reference-build inventory
(the vendored dark/light/motion builds) — ✓ = live in the app, N/A = documented gap
with reason (see each page's own module docs for the full rationale).

### §01 Foundations (`pages/foundations.rs`)

| Item | Status |
|---|---|
| Background ramp (bg-void → bg-hover, 6) | ✓ |
| Accent (amber) | ✓ |
| Semantic (cyan/success/warning/error + faint, 8) | ✓ |
| Text: fg, fg-muted | ✓ |
| Text: fg-dim, fg-faintest | N/A — no `ColorScheme` role (`frust_glyph::tokens::color`'s own documented leftover); painting one would require a hardcoded hex, which the token-not-hardcode convention forbids |
| Borders (border, border-bright) | ✓ |
| `StatusPalette` extension row | ✓ |
| `GlyphInk` extension row (brightness-invariant) | ✓ |
| Type scale (6 roles) | ✓ |
| Radius scale (4/6/10/16/full) | ✓ |

### §02 Buttons (`pages/buttons_forms.rs`)

| Item | Status |
|---|---|
| Primary / Secondary / Ghost / Danger / Icon | ✓ |
| `.small()` | ✓ |
| Loading demo | ✓ (checkbox-driven, not a timed auto-reset — no async-sleep primitive available without an out-of-scope dependency) |
| Disabled state | N/A as a dedicated builder — `ButtonView` has no `.enabled(false)` seam; a statically-`.loading(true)` button stands in, captioned honestly |
| Press feedback (0.96 scale) | ✓ (captioned; built into `Button` itself) |
| Floating action button | ✓ — `frust_glyph::fab`: regular (46 px), `.mini(true)` (40 px) and `.disabled(true)`, each labelled; no-op presses |

### §03 Form Controls (`pages/buttons_forms.rs`)

| Item | Status |
|---|---|
| Text input (prompt-style) | ✓ |
| Textarea (`.multiline`) | ✓ |
| Checkbox | ✓ |
| Radio pair | ✓ |
| Toggle switch (spring) | ✓ — `frust_glyph::toggle`, the Glyph catalog's own authored toggle-spring switch (`plugins/glyph/src/toggle.rs`), not a `frust`/`frust-widgets` baseline item |
| Select dropdown | N/A — no `frust` widget exists for it |
| Slider with live readout | ✓ |
| Key caps (`glyph_kbd`, chord, platform `Chord`, small, muted) | ✓ |
| Search field (clearable, key-cap trailing hint, Enter) | ✓ — `glyph_search_field` |
| Numeric stepper | ✓ — `glyph_stepper`, whole-number steps 0–10, plus a disabled one |

### §04 Status + Feedback (`pages/feedback.rs`)

| Item | Status |
|---|---|
| Badges: Success / Warning / Error (dotted) | ✓ |
| Badges: Neutral, Accent | ✓ |
| Tags (dismissible) | ✓ |
| Alerts (Info/Success/Warning/Error) | ✓ |
| Toast triggers + 2.4s auto-dismiss caption | ✓ |
| Toast per-variant coloring | ✓ via the typed host (`toast_host_with`): a timed info toast and a sticky warning toast with two actions; the string host's queue still has no variant, so its toasts stay `Plain` |
| Count pills, status dots (halo, ring, pulse) | ✓ |
| Alert with an action and a close mark (`alert_with`) | ✓ |
| Status bar (filled mode segment, priorities) | ✓ — `glyph_status_bar` |
| Progress bar | ✓ (fixed 65%, the documented fallback option) |
| Skeleton, dots loader | ✓ |

### §05 Navigation (+ Avatar) (`pages/navigation.rs`)

| Item | Status |
|---|---|
| Tabs (sliding indicator) | ✓ |
| Segmented control | ✓ |
| Breadcrumb | ✓ |
| Page dots (decorative + tappable) | ✓ — `page_dots`, the tappable row bound to a page-local signal |
| Bottom nav | ✓ — mapped to `glyph_nav_bar` (no dedicated bottom-nav widget; captioned char-vs-icon item faces, the iOS tofu-risk story) |
| Avatar (3 sizes/accents) | ✓ |
| Avatar status dot, custom dot colour, corner badge | ✓ |
| Navigation rail (badges, disabled item, slots) | ✓ — `glyph_rail` |
| Chip tab strip (index, status, close, + action) | ✓ — `tab_chips` |

### §06 Content + Data (`pages/content.rs`)

| Item | Status |
|---|---|
| Standard card (title/desc/footer) | ✓ |
| Stat card grid (4-up, up/down deltas) | ✓ |
| List item (glyph/title/sub/meta/chevron) | ✓ |
| Data table | ✓ — `glyph_table`: sortable columns, a status-dot column, row selection |
| Section header (count, trailing action, divider) | ✓ — `section_header` |
| Two-pane settings scaffold | ✓ — `glyph_two_pane` |
| Terminal/code block (staggered) | ✓ |
| Accordion (3 items, 1 open) | ✓ |
| Empty state | ✓ |
| Tooltip (+ brightness-invariant ink caption) | ✓ — opens on a mouse hover as well as a long press |

### §07 Overlays (`pages/overlays.rs`)

| Item | Status |
|---|---|
| Confirmation modal | ✓ |
| Command palette (live filter) | ✓ |
| Grouped palette (icons, detail, matches, key caps, disabled row, controlled highlight, preview, footer, empty state) | ✓ |
| Bottom sheet (`SlideUp` push) | ✓ |
| Side sheet and leading drawer | ✓ — `glyph_side_sheet` (360 px cap, footer; drawer with drag-to-close) |
| Docked panel (Push / Overlay, either edge) | ✓ — `glyph_docked` |
| Empty state | N/A here — owned by the Content section, not duplicated |

Menu shortcuts (`MenuItem::shortcut`/`shortcut_parts`) are on the AppBar section's
overflow menu. The menu's `max_width` is not demoed: `show_glyph_menu_with` can set it
through its `configure` closure.

### Motion build — 11 demos (`pages/motion.rs`)

| # | Demo | Status |
|---|---|---|
| 01 | Press feedback | ✓ |
| 02 | Toggle spring | ✓ |
| 03 | Sliding tab indicator | ✓ |
| 04 | Accordion height | ✓ |
| 05 | Modal | ✓ |
| 06 | Bottom sheet | ✓ |
| 07 | Command palette | ✓ |
| 08 | Toast | ✓ |
| 09 | Staggered log reveal | ✓ |
| 10 | Screen transition (+ composable pattern picker: FadeThrough / SharedAxis::X / FadeScale / GlyphSlide) | ✓ |
| 11 | Boot sequence | ✓, at `term_block`'s standard ~90ms/line stagger — N/A for the reference's slower ~260ms/line cadence: no custom `GlyphStagger { per_item_delay }` is exposed on `term_block` (only `.staggered(bool)`); labeled as such in-page |
| 12 | Card switcher (`frust_glyph::card_switcher`: live page, 3 peer faces, fab trigger, action bar, page dots, back) | ✓ |
| — | Duration/easing token table (5 durations, 3 easings) | ✓ |
| — | Reduced-motion note | ✓ |

### Card switcher demo

The last Motion block is a description plus an **Open full-screen switcher demo**
button. It sets `CatalogState::switcher_fullscreen`, and the shell then renders
the app-switcher stage as the whole window content (no tab strip, no page
`scroll_view`), so the live page is real-size under the 1.0 -> 0.62 transform
and the peers peek at the real screen edges. The old 300 px miniature is
removed (it could not answer the frame-rate question or reach the tablet rule).
The live page is a fake "devbox" app (app bar, 3-row list, stack fab); the peers
are a cached face (dimmed with `animated_opacity(0.6, ..)`), a never-connected
face and a failed face. State lives on `CatalogState` (`switcher_open`,
`switcher_expanding`, `switcher_live`, `switcher_fullscreen`, the measured
`window_width`, plus the once-built `SwitcherBack`). Tapping a peer runs the
pattern's handshake: step 2 (`.expanding(Some(i))`) in the tap handler, step 4
(that face live, `.expanding(None)`, `open = false`) 450 ms later on the
UI-thread local task queue, standing in for muxr's "dial completed". Windows
wider than 840 px use `card_scale(0.58)`; the width comes from a zero-size
layout probe in the full-screen page. The live page's app bar carries an
**Exit demo** action that returns to the tabbed shell.

Device-gate command (the gate runs the FULL-SCREEN mode): from this directory,
`frust run -d <device-id>` (or `cargo run` on desktop), then Motion ->
"Open full-screen switcher demo". Checklist:

- [ ] open: the fab cross-fades to the action bar, the page shrinks to a card, dots appear
- [ ] swipe: the strip pages and snaps, dots follow, edges overscroll and spring back
- [ ] tap-select: a peer centres, then grows to full screen and becomes the live page
- [ ] tap-centre-close: tapping the centred card, the scrim or the close chip closes
- [ ] back: Android back closes the open stage (and only while it is open)
- [ ] reduce-motion: with the header toggle on, scale jumps and only the fades run
- [ ] rotate / resize while open: the stage stays open and re-lays out (a tablet-size window switches to the 0.58 card scale)
- [ ] Exit demo: the app-bar action returns to the tabbed shell

Gate run 2026-11-02 (switcher follow-ups branch): Pixel 5 (Android 14, 90 Hz) over adb, iPhone 13 mini
(iOS 27.2) via the XCUITest driver, and a 1280 px macOS window (0.58 card) — every item above passed;
Android stops dead at the strip ends (platform clamping physics, no stretch drawn) and both phones draw
the dots over the bar in landscape; ramps on the Pixel 5 held p95 under 16.7 ms (CPU 13.0–15.9 ms, GPU
9.9–13.6 ms, no skipped frames).

### §10 Agent chat (`pages/agent_chat.rs`)

No reference-build precedent: this section demonstrates `frust_glyph::chat` and is the reference
composition for app authors.

| Item | Status |
|---|---|
| Message scroller, user / assistant / thought rows | ✓ |
| Streamed markdown (table, task list, open code fence, safe and unsafe links, HTML and an image as text) | ✓ |
| Code block and diff view | ✓ (the diffs sit in tool calls; the code block is in the markdown reply) |
| Tool call, plan block | ✓ |
| Approval card (30 s countdown, answered and expired states) | ✓ |
| Notice row, usage meter | ✓ |
| Composer (send and stop) | ✓ |
| Large transcript (5,000 rows) | ✓ — **Load 5,000 rows** |

Its headless tests are `tests/agent_chat.rs`.

Gate run 2026-11-23, Android only: Pixel 5 (Android 14) over adb, debug build, driven with synthetic
taps and judged from screenshots and screen recordings. Passed: the transcript holds the live edge
through a streamed turn; a scroll up releases it and the jump control or a scroll back returns to
the end; every markdown block kind renders, with the unsafe link, raw HTML and image as text; the
code block scrolls sideways, copies to the system clipboard and passes a vertical drag to the
transcript; long-press selects a word with handles and a Copy / Select all bar, and Copy reaches the
clipboard; tool calls and the plan advance; the approval card counts down to Expired and a double
tap answers once; the keyboard raises the composer with the end still in view and a typed prompt
sends; the 5,000-row transcript opens at its last row and returns to it; light theme and rotation.
Failed: a safe link's label was near-invisible in the dark theme; links now use the body text
colour with an underline.

Gate run 2026-11-23, second phone, with that fix: OnePlus 9 (Android 15, 120 Hz) over adb, debug
build, same method. Passed: the link label reads in both themes; the live edge holds through a
streamed turn; a scroll up releases it and the jump control shows the count of new rows and returns
to the end; a double tap on the approval card answers once and the next request runs to Expired;
long-press selection and Copy; a selection inside the code block clears the one in the paragraph;
the code block scrolls sideways; a prompt typed on the soft keyboard sends, and Stop interrupts the
turn; the 5,000-row transcript; rotation. Text sent as hardware key events over adb did not reach
the composer on this phone, where it did on the Pixel 5.

Not run on either phone: a screen reader, frame times, a table wider than the viewport, diff
collapse, the composer's line cap and IME composition. No iPhone or macOS run is recorded.

### §11 Workbench (`pages/workbench.rs`)

No reference-build precedent: the workbench components composed. Its headless
tests are in `tests/smoke.rs` (`workbench_*`): the page is driven through the
whole shell at 1024 px (a rail item selects, a tab chip closes, the inspector
pushes in and out, a toast action reports, a header press sorts, the stepper
steps, typing opens the palette and keeps typing into its query, ArrowDown moves
its highlight, Enter runs the row, Mod+W closes a tab) and at 390 px (the
inspector overlays behind a scrim; a scrim tap closes it). Not run on a device.

A palette opened from code (typing in the search field, or Mod+K) takes the
keyboard when it appears, so the keys typed after the opening one land in its
query. Any text that still reaches the search field while the palette is open
is appended to the query rather than dropped. Mod+W closes the selected tab, as
the palette's Close tab row shows.

### Components the reference inventory listed as "no direct Frust widget"

An earlier research pass (written before this catalog's pages were filled in)
flagged 11 components as having no direct `frust`
widget. In practice the `frust-glyph` catalog plugin already ships a
purpose-built widget for all but one:

| Component | Actual status |
|---|---|
| Tag (dismissible) | ✓ `frust_glyph::tag` — covered, §04 |
| Stat card | ✓ `frust_glyph::stat_card` — covered, §06 |
| Terminal/code block | ✓ `frust_glyph::term_block` — covered, §06 |
| Breadcrumb | ✓ `frust_glyph::breadcrumb` — covered, §05 |
| Avatar | ✓ `frust_glyph::avatar` — covered, §05 |
| Tooltip | ✓ `frust_glyph::tooltip` — covered, §06 |
| Empty state | ✓ `frust_glyph::empty_state` — covered, §06 |
| Command palette | ✓ `frust_glyph::command_palette` — covered, §07/Motion |
| Bottom navigation | ✓ (mapped to `frust_glyph::glyph_nav_bar`, no dedicated bottom-nav widget — see §05 above) |
| Boot sequence animation | ✓, approximated (see Motion #11 above) |
| Staggered log reveal | ✓ `frust_glyph::term_block(...).staggered(true)` — covered, Motion #09 |

### Coverage audit result

Walking every item in the reference inventory against the shipped pages found
**no missed item requiring a new polish fix** — every checklist entry is
either a live ✓ or a documented N/A-with-reason above (each already
cross-checked against the actual widget source, and
re-confirmed here against the merged tree). No cross-page code changes were
needed; the full own-dir gate (`cargo build --locked && cargo
test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`)
passes clean against all eleven pages (see `tests/smoke.rs` for the
automated per-page/per-size/per-brightness sweep).
