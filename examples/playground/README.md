# playground

**Playground is the plugin-functionality, platform-views, responsiveness, and
general testing showcase. It is NOT a theme showcase (see
`examples/glyph-catalog`) and NOT a benchmark (see `benchmarks/`).**

Every section here exists to exercise a real OS-facing capability end to end —
on a real device, through the public app-facing surface only (`frust` plus
plugin crates, custom widgets via `frust::authoring`). Nothing in this app
demonstrates a design language; the Material 3 baseline it seeds is just a
neutral backdrop for the capabilities under test.

## What it shows

A Material `app_bar` (a plug brand mark, the title, and the
brightness / reduce-motion / animations toggles) sits above the
`pattern_switcher`-hosted section body, selecting between the sections in `SECTION_LABELS`
through one of two responsive navigation shapes (`use_context::<WindowMetrics>()`
against a 600px width breakpoint — `pages::responsive`'s own named-breakpoint
convention, applied to the shell itself):

- **Narrow** (< 600px, e.g. a phone): a bottom `navigation_bar` shows the
  first five sections directly, plus a trailing "More" destination that opens
  an overlay listing every section.
- **Wide** (≥ 600px, e.g. a desktop window): a side rail lists every
  section directly, in a column beside the page body — nothing is ever
  behind an overflow menu at this width.

The sections, in order:

1. **Platform** (Platform Views) — the real `frust::platform_view` embedding contract: a
   300×400 `dev.frust.DemoStreamFactory` Mode B slot with chrome overlapping
   its edges (an alpha-over-alpha fringing probe), a self-update proof strip,
   dispose/create + `updateParams` + multi-slot stress toggles, and enough
   filler to scroll the slot fully off-screen and back (paint-time visible-rect
   culling).
2. **Camera** — the `frust-camera` device-gate vehicle: permission flow, a live
   Mode B preview slot, lens switching, still capture, an image-stream readout,
   and a two-mode barcode scan strip (policy consumer shape / hand-timed
   `decode_frame` measurement rig) plus torch. A **Preview** toggle swaps the platform-view slot
   for the preview drawn as a scene texture (a synthetic pattern when there is no camera session or
   texture producer).
3. **Layout** (Responsive) — `frust::WindowMetrics` driving a **structural** layout
   switch between a single scrolling column and a two-pane master/detail split
   at a named breakpoint; also displays a live readout of window-control
   corner-insets (iPadOS 26+ windowed apps only; zero elsewhere) for gate
   verification, of the size class, fold and cutouts (the active fold as a
   translucent band, each cutout outlined), and a `frust::two_pane` demo: two
   tinted blocks, `pane: first` and `pane: second`, split at an active fold that
   crosses their box, side by side when the box is at least 840px wide, and
   `pane: first` alone otherwise. The page scrolls, so the box has no stable
   window position, which `two_pane` is meant to have: scroll it across a
   horizontal fold to see that split. Fine for a demo; an app should place
   `two_pane` outside any scroll view.
4. **Terminal** — a checked-in byte stream replayed through a **real** VT
   emulator (the pinned `vt100` crate) into a batched, painted 80×45 character
   grid: five on-page profiles (idle / typing / build-log / htop / firehose),
   30 Hz app-side repaint coalescing (one signal write per tick, never one per
   chunk), width-derived cell geometry, and a live runs-per-frame readout.
5. **Keys** — an IME keystroke probe: a hand-rolled `View`/`Widget` pair that
   claims focus, publishes a sentinel `ImeState`, and recovers per-keystroke
   bytes by diffing every platform snapshot against that sentinel — with the
   derived stream and an event log rendered on screen (and logged; grep
   `playground keys`).
6. **i18n** — `frust-i18n`'s whole vertical slice: system locale detection,
   live language switching across the three shipped locales (English/German/
   Japanese, `locales/en|de|ja`), a CLDR plural (`cart-items`), a Fluent
   select expression (`theme-choice`), compile-checked typed-key call sites,
   and the ICU4X-backed decimal/currency/date/time formatting matrix
   (`frust_i18n::fmt`) exercised directly alongside the FTL messages.
7. **Video** — the `frust-video-player` device-gate vehicle, on Android, iOS
   **and** the macOS desktop shell: a source picker (a streamed https MP4, an
   HLS stream, and a bundled local asset), a real `video_view` slot in a
   fixed 320×180 box, and transport/scrubber/state chrome below it —
   play/pause, ±10s, rate, volume, loop, fit, and close.
8. **URL** — the `frust-url-launcher` device-gate page:
   `UrlLauncher::open_external` opening a valid `https` URL versus a rejected
   `javascript:` one, plus the `frustplay` custom-scheme return leg a
   round-trip device gate drives back in through `frust::deep_links`.
9. **Auth** — the `frust-auth-session` device-gate page (Android Auth Tab /
   Custom Tabs, Apple `ASWebAuthenticationSession`): four buttons exercise a successful
   callback round trip, a user-cancelled session, a busy-session rejection,
   and a cookie-persistence check against committed static pages under
   `plugins/auth-session/gate`; two more cancel a live session from the app
   after five seconds and probe an https-callback request. There is also an Ephemeral toggle and,
   where `LoopbackSession` is supported, a desktop loopback block of seven buttons.
10. **DB** — the `frust-database` device-gate vehicle: opens
    `<filesDir>/databases/playground.db`, inserts, counts; proves
    `frust_paths::data_dir()` resolves on Android without any HOME/XDG env
    var. Gated 2026-09-26 on Pixel 5 / Android 14 (and Xiaomi 12 / Android 16,
    API 35 x86_64 emulator): `db ok rows=1` then `rows=2` at
    `/data/user/0/it.f0x.playground/files/databases/playground.db`, bare
    scaffold `MainActivity`, no env var set. A `frustplay://section/<label>`
    deep link (case-insensitive against `SECTION_LABELS`) routes straight to a
    section; an unrecognized `<label>` shows a toast instead of routing.
    Deliveries dedupe by `DeepLink::sequence`, not URL text, so two deliveries
    of an identical link each apply. A cold `am start -a
    android.intent.action.VIEW -d frustplay://section/db it.f0x.playground`
    lands on this section and auto-runs the smoke once — a debug-build-only
    behavior (a shipped release build never auto-runs a DB write from an
    external deep link) — logging `playground deep-link: section db -> 9`
    then `frust-database smoke: ok rows=N` — `scripts/testing/android-smoke.sh`
    passed all 5 assertions against the same Pixel 5. That same 2026-09-26 gate
    also exercised the Android edge-to-edge fix: on the Pixel 5 (gesture nav),
    the Mode A `material3-demo` sampled pure black in 165/168 status-bar and
    72/144 gesture-bar pixels with no `DRAWS_SYSTEM_BAR_BACKGROUNDS` flag before
    the fix; after, the window carries that flag, logcat shows `frust-insets
    view_padding l=0.0 t=49.5 r=0.0 b=24.0 … scale=2.75`, and both bands sample
    zero pure-black pixels. A legacy-theme APK still gets the flag/insets and
    logs the migration warning (see
    `docs/SHELLS_DEVELOPMENT.md`). Xiaomi 12 / Android 16 shows no regression
    (`t=39.3, b=0.0` — its gesture bar is hidden).
11. **Graph** — a `CanvasView`/`PanZoomView` widget demo, not a plugin gate: a
    toy node-and-edge graph (12 nodes, a spiral layout, 13 edges) painted by a
    `frust::canvas` closure (edges via `stroke_line`, nodes as
    `fill_rounded_rect` circles) hosted inside a `frust::pan_zoom` viewport.
    Drag pans, ctrl/⌘+wheel or trackpad-pinch (desktop) or a touch pinch
    zooms, both focal-point-correct; tapping a node selects it (highlighted on
    the next repaint via `CanvasView::repaint_key`) through `on_hit`/
    `on_pointer` rather than `on_tap`, since only the raw event carries the
    tap's position; a readout below shows the live scale/offset, and "Fit"
    drives the attached `PanZoomController` to frame the whole graph.
12. **Scroll** — a `ScrollController` bound to a keyed, variable-extent
    `ListView` (~300 rows, every 7th one taller than the rest): "Jump to 0" /
    "Jump to end" move instantly, "Animate to 50%" eases to half of the
    current max offset, and "Item #150 (Start)" / "Item #42 (Center)" /
    "Animated #280 (End)" scroll straight to a named row by key (the last one
    animated). A live offset/max-offset readout below the list updates on
    every drag, fling, or programmatic move via `ScrollController::on_change`.
    Dragging the list while an animated move is in flight interrupts it —
    user input always wins; under reduce-motion (or with animations off)
    every animated move collapses to an instant jump instead. The page also carries a 100,000-row
    "Exact extents" list with jump buttons to named rows and a visible-rows line, and a
    horizontal parameter strip of chips that scrolls the tapped chip to the centre.
13. **Drag** — four demos, three sharing one `DragCoordinator` (`frust::drag`):
    a three-column kanban board (`Todo` / `Doing` / `Done`) whose columns
    are scrollable drop targets with edge auto-scroll near the top/bottom
    and a visible highlight while hovered, cards dragged by pointer
    (desktop) or long-press (touch), `Escape` cancels; a ten-row
    keyboard-reorderable list (`Enter`/Space lifts a focused row, arrow
    keys cycle the drop gap, `Enter`/Space drops) with a live
    `from -> to` readout; and a desktop-only OS file-drop zone listing
    dropped files by name (never their contents). The fourth is a modifier-drag pad: a plain
    drag pans it, Alt/Option adjusts a value, and Shift divides the step by ten.
14. **Tabs** — the Android back-routing device-gate surface: three tabs, each
    with its own `frust::navigator` stack, kept mounted in an `IndexedStack`
    and wrapped in a home-tab `back_fallback`. Back pops the selected tab's
    stack first, then returns a non-home tab root to Home, and at the Home
    root exits the app. Tab B's root carries a text field for the focus/IME
    leg; a status line prints the selected tab and every tab's depth.
15. **Images** — the `frust-network-image` device-gate page: six `network_image`
    views over `picsum.photos` (placeholder, fade-in, error slot), a *Use local
    fixtures* toggle that serves the same tiles from an in-process loopback
    server, a stats row (memory bytes, disk bytes, in-flight loads) and a
    *Clear caches* button (`clear_all`). `NetworkImages::install()` runs in the
    app's `setup` block. A *Rasterise* group draws a multi-script string into an
    image with `frust::text_raster::rasterize` on a worker thread, at 48, 96 or
    160 px. Manual checks:
    [PLUGINS_DEVELOPMENT.md](../../docs/PLUGINS_DEVELOPMENT.md).
16. **Slivers** — one `custom_scroll_view` composing a pinned Material
   `sliver_app_bar`, a floating `sliver_persistent_header`, a variable-extent
   `sliver_list`, a 4-column `sliver_grid` and `sliver_fill_remaining`, with
   `ScrollController` jump buttons; the reference surface for the sliver protocol.
17. **Desktop** — `frust-file-dialogs` from real button presses (Open file / Open
    files / Save as… / Pick folder / Export file, each run in `spawn_blocking` and
    delivered through `use_task`; file names only, never contents or full paths).
    While a call runs the status line shows a loading line with progress and a
    **Cancel** button fires the call's own token (a fresh one per press); the
    buttons are disabled until it ends. Pick folder shows the folder's name and
    file count; Export file copies a generated text file to the place you choose.
    Open and export work on iOS and Android too (open copies the file into the
    app); Save as stays desktop-only and shows "desktop only" elsewhere. Also a window card with
    the live logical size and the persisted-state file location
    (`<data dir>/frust/window_state_<app>.txt`). A Window row adds Minimize,
    Maximize/Restore and Enter/Exit fullscreen buttons (they queue
    `WindowCommand`s for the shell) and a readout of the live `WindowState`
    flags, or "none" off desktop. The app's `DesktopConfig`
    (`lib.rs`) persists window geometry and enforces a 480 x 320 minimum size.
    The Scroll page also carries the opt-in baseline scrollbar (default and
    `Always` variants).
18. **Shortcuts** — the keyboard-shortcut registry, modal key scoping and Tab
    traversal. An app-global `Mod+K` (and `?`, a symbol key whose Shift state
    is ignored) opens a command palette (a modal `overlay_portal` with a filter
    input over the live shortcut hints, each labelled with `Chord::display`;
    the first `Escape` closes it, even with the filter focused); a local
    `Mod+B` toggles a side pane; a local `F2` marks tab one `One*`; local
    `1`/`2`/`3` select one of three tabs (`Mod` is ⌘ on macOS/iOS, Ctrl
    elsewhere).
    A row of focusable baseline controls (Button, Checkbox, Radio, Slider,
    TextInput) takes Tab / Shift+Tab with the focus ring, a press on one keeps
    keyboard focus on it, and a readout line names the last consumer of a key.
    `tests/shortcuts.rs` pins the precedence matrix (input focused or not,
    palette open or closed, against Mod+K, Mod+B, `1`, Escape, Tab and a typed
    letter), plus the F2 and `?` rows. A focused text input declines the chords
    it does not decode, so `Mod+K`, `Mod+B` and `F2` still reach the registry
    while one has focus, and it types `?` as text; an open palette masks them,
    filter focused or not. A bare Escape blurs a focused filter and is declined,
    so the modal's close hook takes the same press.
    The desktop app also installs a "Demo" menu (`demo_menu` in `lib.rs`):
    Palette `Mod+Shift+P`, Count `Mod+J`, Copy probe `Mod+C`, Help `?`, a
    disabled item (`Mod+D`) and a chord-less item. The page binds each with
    `on_menu`, the palette lists `frust::shortcut_hints()` (menu chords
    included), the readouts show a per-item handler count and the last
    `menu_events()` id and sequence, and two buttons cycle
    `frust::set_focus_ring_policy` and toggle `frust::set_tab_traversal`.
    The page also binds bare `I` and `Z` (local; each bumps a counter, and a
    focused text field types them instead) and carries a focusable,
    non-editable "Key probe" (focus on tap, no soft keyboard) whose readouts
    show the last press (key, modifiers, repeat), the last release, the number
    of keys held and the `EventCtx::modifiers()` value at the last pointer
    down. Each change logs one `playground-keys:` line (key name and
    modifiers only) for a rig to read from logcat or the Xcode console.
19. **Network** — the lifecycle and connectivity gate harness. It shows the live
    `AppLifecycleState`, `Connectivity::current()` (refreshed on every event),
    and a newest-first log (50 rows, ms since the page mounted) of every
    `AppLifecycleListener` callback (including `on_exit_requested`) and every
    `ConnectivityEvent`. A "Block exit" checkbox makes `on_exit_requested`
    return `Cancel` (the close button and macOS ⌘Q are cancelled and logged).
    Each row is also written once to the platform log with the prefix
    `frust-gate network:`, so `adb logcat`, the iOS unified log or the macOS
    console can be grepped. A Timers block arms timers and a scoped sleep; each firing adds a row
    with the elapsed time.
20. **Glass** — `glass_surface` tiles over continuously moving high-contrast
    stripes, the on-device page for judging backdrop-blur frame cost. A `-`/`+`
    stepper picks 1 to 8 surfaces (each records one backdrop blur), a segmented
    control picks the per-frame backdrop cap (4 / 6 / 8, applied through
    `frust::set_max_backdrops_per_frame`, with the applied value shown), and
    another picks the glass tier. The tiles carry an explicit material override
    (the seeded Material theme is opaque, which would record no blur). A frame
    with more surfaces than the cap is refused whole, so a blank or last frame
    there is expected. Gate recipe: open Glass, step the surfaces 1 to 8 at cap 4
    and at cap 8, and compare frame cost with the blur visible and the refusal
    past the cap.

21. **GPU pass** — an animated `frust::gpu::ExternalPass` (a rotating checker
    quad over a cycling background, rendered into the pass's own target and
    composited as a scene texture) drawn through the public facade with the
    `gpu` feature. The page shows the published device generation, whether the
    `SHADER_F16` feature the app requests (`gpu_features` in `frust::app!`) was
    granted, and the pass's last drain id, frame index and record count (press
    **Refresh readout** to re-read them). The pass asks for the next frame
    itself, only while the page is mounted: leaving the section stops
    continuous frames. The ignored `tests/gpu_pass_headless.rs` renders the same
    pass offscreen on a GPU host (`cargo test --test gpu_pass_headless --
    --ignored`).
22. **Memory** — the `frust-device-info` device-gate vehicle. It shows the five
    figures of `DeviceMemory::query()`: total RAM (GiB and bytes), the low-RAM
    flag, system available, process headroom and the system low flag. A figure the
    platform does not report reads "not reported on this platform". A **Query**
    button re-reads them, and so does every `on_memory_pressure` event; the
    newest-first log (20 rows) keeps each read. Each read writes one line to the
    platform log with the prefix `frust-gate device-memory:` (`total=`,
    `low_ram=`, `system_available=`, `headroom=`, `system_low=`; `none` for an
    unreported figure), and a pressure event first writes
    `frust-gate device-memory: pressure=<level>`. Android 14 and later deliver no
    foreground trim level, so poll this section instead. Deep link:
    `frustplay://section/memory`.
23. **Photos** — the `frust-permissions` gate vehicle. A Permissions panel lists
    Photos (read/write), Photos (add-only), Camera, Microphone and Media location,
    each with its last-read status and a **Request** button. **Refresh** re-reads
    every status and **Open settings** opens the app's system settings page. The
    request runs off the UI thread; an error (feature disabled, missing usage
    description, unsupported platform) shows its message in the row. Status is
    read only on a button press or after a request finishes, never while the page
    builds. Below it a **Picker** panel drives `frust-photo-library`: filter
    (Images / Videos / Both) and limit (1 / 5 / Unlimited) selectors, **Pick**
    (the blocking pick runs off the UI thread), a list of picked items (file name,
    kind, mime, byte size, copy or original), a preview of the first image
    (PNG and JPEG decode in the app; other formats fall back to the plugin's native decode, ImageIO
    on iOS and macOS and `ImageDecoder` on Android, so a HEIC previews there; other desktops show
    the decode error),
    **Share picked** (`Share::files_anchored` with a fixed anchor rectangle) and
    **Clear cache**. While a pick runs the Picker panel shows loading progress
    ("Loading N of M (P%)") with a **Cancel** button; Pick and Clear cache are
    disabled until it ends. A **Browse** panel below it lists the library through
    the plugin's `library` feature: an access line (the Photos read/write status,
    read on **Refresh**), a **Manage selection** banner while access is Limited, an
    album selector, and a keyed lazy list of rows of four thumbnails (each
    requested off the UI thread at 3x the cell size) loaded in pages of 60 by an
    explicit **Load more** button, with the loaded and total counts shown. A
    **Cursor paging** toggle pages with `PhotoLibrary::assets_after` instead: no
    total, Load more follows the returned cursor and is disabled on the last page,
    and switching the toggle or the album reloads the first page. When a
    picked item carries a library asset id (iOS) the Picker preview uses the same
    native thumbnail path, so a HEIC pick previews. A **Changes** panel below
    Browse drives the change feed: **Save token** stores the library's current
    change token in shared preferences (key `playground.change_token`, as hex) and
    the next launch reads it back (the panel shows only its byte length);
    **Check** shows `Delta: +inserted ~updated -deleted` or `Full rescan` since the
    stored token and stores the token it answers with, then fetches the inserted
    and updated assets with `PhotoLibrary::assets_by_id` (details on, off the UI
    thread) and lists each id as file name and MIME type or `not visible`, with the
    call's milliseconds and the count requested; **Time full listing** times a
    full details listing of the library for comparison; **Watch** counts the
    library's change wake-ups until **Stop**, and the watch survives a switch to
    another section. An **Originals** panel acts on the asset tapped in the Browse grid or the
    last pick (export the original, save a copy back, decode, read metadata and the RAW resource).
    A **Folders** panel below
    Originals keeps a user-chosen folder: **Pick folder** stores the grant token in
    shared preferences (key `playground.folder_token`) and the next launch restores
    it, or says "Folder access was lost. Pick folder again." when the system no
    longer honours it. **Scan** lists the folder's images and videos newest first
    (name, kind, size) in pages of 50 with **Load more** and a **Recursive** toggle,
    and decodes the first eight images (a content URI is copied into the app cache
    first). **Sniff stored path** reads the stored path's first 16 bytes with
    `FolderEntry::read_prefix` and shows them as hex; **Open stored path (16-byte
    limit)** reads it with a 16-byte `read_to_vec` limit and shows the `TooLarge`
    limit and size. **Release** gives the folder up and forgets the token. Pick folder shows
    the picker's progress; a scan shows its phase; **Cancel** stops the running step
    (a cancelled scan discards its page). Deep link:
    `frustplay://section/photos`.
24. **A11y** — a fixture page for the assistive-technology gates, top to bottom:
    a level-1 heading; a labelled image; a merged cell (label, value and hint over
    a drawn box, one node); a tappable tile (`semantics(..).button()`) that bumps
    a visible counter; a plain labelled group around two buttons (the group and
    both buttons are separately reachable); a `hidden(true)` text; and a
    `Taps: N` status line. Below them, an **Adjustable controls** section for
    screen-reader stepping: a baseline Brightness slider with no value text
    (the platform speaks the percent); a baseline Exposure slider over -2 to +2
    EV with a value text and a 0.05 EV step; a painted Hue strip made a slider
    with `semantics(..).slider()`, stepping 5 degrees between 0 and 360; one
    tone-curve canvas declaring three slider nodes (Shadows, Midtones,
    Highlights) at its handles, each stepping by 1; and Material discrete
    (ten divisions), range and disabled sliders. Each control has a visible
    value line, and a `Last adjust: <control> <value>` line names the last one
    that moved. Last, an **Activation** section: an "Arrow up" key
    (`semantics(..).button().on_click(..)` over a tap target) whose finger tap
    only shows a hint while accessibility activation sends the key, with a
    `Key sends: N · Hints shown: M · Last: activation|tap` readout; and a
    "Plain tile" that advertises no Click, with a `Plain tile taps: N` readout,
    to record what each platform falls back to; a "Letter E" key whose Click sends
    E and which offers two custom actions, "Send É" and "Send È", with a
    `Last key: E|É|È` readout; and a selectable text sentence (Copy and Select all
    offered as actions). Each item has a caption naming
    what assistive technology should announce. Deep link:
    `frustplay://section/a11y`. A final **Floated surfaces** section: a
    "Float anchor" box with a float 120 pt below it holding "Float one" and
    "Float two", an in-tree "Under the float" button the float covers, a
    "Show float" check box (`visible_when`), a status line
    `Float one: N · Float two: M · Under the float: K`, and a text field
    prefilled with "select me", with the caption "Select text to raise the toolbar" below it.
    Below it, a **Covered controls** fixture: a "Cover" button in a float drawn
    over a check box "Covered check", a radio "Covered radio" and an icon button
    "Covered icon", with "Other radio" outside the float to move the selection back,
    a "Show cover" check box (`visible_when`), and a status line
    `Cover: N · Check: on|off · Radio: covered|other · Icon: M`. An accessibility
    Click on a covered control changes its own readout and leaves `Cover` at 0; a
    finger on the same place raises `Cover`.
25. **Forms** — fixtures for the safe-area / keyboard / back gate: a status line (the
    field whose caret reported last, the full-width navigator's depth, Return presses); two
    normal fields A and B; an obscured field C (password-classified); a **Push full-width
    route** button over a navigator with no horizontal padding (pushed pages show their depth
    and their own Push, so depth 3 is reachable); numbered filler rows; and field D as the last
    row of the page, above the bottom navigation bar once scrolled to the end. Fields A to D
    carry no focus handle, so Return on A does not move focus to B (it counts a press) and the
    top status line shows the last caret report. The shell adds no inset around the page; the
    navigator is at the left edge in portrait at phone width (with the wide-width side rail it
    starts at the rail's right edge). Four more sections sit between field C and the
    filler rows (Numeric entry above the navigator; Search bar, Long-press drag and Value entry
    below it), and a
    **Focus field** button sits under the page status line:
    - **Numeric entry.** Eight fields after C, each captioned with its hint: N1 Decimal,
      end-aligned; N2 Signed decimal, centred; N3 Number; N4 Phone; N5 Email; N6 URL; N7 PIN
      (obscured, Number); N8 Switching, whose keyboard toggles between Text and Decimal from a
      **Toggle N8 keyboard** button inside `keep_focus`, so the field stays focused. The page
      status line gains `Last value: <field>=<text>` beside the Return presses count. Steps: tap
      each field and read the keyboard layout it raises (digits and a decimal point for N1, a
      minus key as well for N2, digits for N3 and N7, a dial pad for N4, an `@` key for N5, a
      `/` and `.com` key for N6); type in N1 and N2 (the text hugs the right edge in N1 and sits
      centred in N2, the caret following); tap N8, type, tap the toggle (the layout changes, the
      keyboard stays up, the caret stays).
    - **Search bar.** A search icon button ("Open search") expands into a 150 px single-line
      field with a long placeholder, so the placeholder overflows. The field autofocuses; an X
      button ("Clear search") inside `keep_focus` empties it; losing focus collapses the bar
      back to the icon. **Focus field** expands the bar and requests focus through a
      `FocusHandle`. A status block shows focused yes/no, composing yes/no, the last
      `on_change` value, the Return count and the last submitted value. Steps: tap the icon
      (the field takes focus and the keyboard opens on a phone); type "abc" (change shows
      `abc`); tap X (the field empties, keeps focus, and the keyboard stays up); press Return
      (submits 1, last submit is the text at that moment); tap another field or the page
      background (the bar collapses, focused reads no); tap **Focus field** (the bar expands
      and is focused without a tap in the field). With an IME (Chinese or Japanese, or a
      phone keyboard's suggestion composition) composing reads yes while the preedit text is
      underlined and no after the commit.
    - **Long-press drag.** A 260 px tall scroll view over a grid of 60 numbered cells (six
      columns, ten rows, about three viewports tall), with two status lines (selected count
      and dragging yes/no; last offset from the press point and last window position). Steps: drag
      a finger or the mouse quickly inside the grid (it scrolls, nothing is selected); press one
      cell and hold about half a second (it turns selected, count 1, dragging yes); without
      lifting, drag across
      other cells (every crossed cell is selected, the offset follows the pointer, and the
      grid does not scroll even when the pointer is dragged vertically); release (dragging
      no, selection stays). A new long press starts a fresh selection. The grid does not
      auto-scroll, so a drag past its edge also selects rows that are scrolled out of view.
      On desktop use the mouse button; the expected result is the same.
    - **Value entry.** A "Value entry" section after the grid: an **Edit value** button, a
      `Stored value: +0.50` readout, and a second field below. Edit value reveals a centred
      field with a signed decimal keyboard that takes focus at once and is empty, with the
      stored value as its placeholder, still drawn while the field is focused. Return with a
      number stores it (two decimals, signed), clears the field and hides it. The second field
      has an orange placeholder set with `placeholder_color` and
      `placeholder_while_focused(false)`, so its placeholder disappears when the field takes
      focus. Steps: tap **Edit value** (the keyboard opens, the field is empty and shows `+0.50`
      in the placeholder colour, the caret runs through its middle); type `1.5` (the placeholder
      goes); press Return (the readout shows `+1.50`, the field is hidden); tap **Edit value** again
      (the placeholder is `+1.50`); tap the orange field (the placeholder disappears at once).
    Deep link: `frustplay://section/forms`.
26. **Gate** — a `frust::StartGate` over a task that waits about two seconds. A **Fail next
    run** checkbox (read when a run starts) makes the task fail instead of succeed; **Run
    again** remounts the gate so the task runs again. Expect a splash line, then a ready line
    with the run number and elapsed milliseconds; with the toggle on, the default error view
    (message and **Retry**), where Retry shows the splash and runs the task again. Deep link:
    `frustplay://section/gate`.
27. **Charts** — every `frust-charts` widget updating live from one background thread
    that writes shared data handles every tick; the writes repaint without a rebuild, and a
    `builds: N` / `samples: N` pair of labels is fresh only when something rebuilds the page. A
    "Families" block shows a grouped bar, a radar, a donut, a gauge, a scatter and a candlestick
    chart. Controls: **pause feed**, **inject gap** (two seconds of gaps), **dim** (stale-state
    opacity 0.4), **open in page** (a navigator page with one live chart over the same handle),
    and a chart under a gesture detector that counts taps.
28. **Sheet** — a resting bottom sheet driven by `frust::motion::DetentController`: a custom
    widget (`pages/sheet.rs`) on three detents (Low a quarter, Mid 60 %, Full all of its
    extent) that never dismisses, has no scrim and moves only by its grab handle (a 48 px
    full-width strip; one adjustable accessibility node, "Sheet handle", whose Increment and
    Decrement animate to the next or previous detent). **Open resting sheet** pushes it on a
    full-screen route, because the section body's vertical scroll view would take the drag.
    The route has background content, marks on the right edge at each detent's height, and a
    control strip: **Back**, **Rubber band** (a pull past Full or under Low shows at half the
    finger's travel), **Floor at Low** (off: a drag follows down to closed and the release
    springs back to Low), **Projected release** (off: a fling takes the adjacent detent),
    **Swap detent set while dragging** (every two seconds of an open drag the set alternates
    with one that has no Full; the full set comes back on release) and **Low** / **Mid** /
    **Full**. Rubber band, floor and projected release start on, the swap off. The release
    velocity reads the raw input clock; the settle spring is
    critically damped and only runs while a settle is in flight. `tests/resting_sheet.rs`
    covers it headless; it has not been run on a device. Deep link:
    `frustplay://section/sheet` (at phone width it is under **More**). Manual checks, on one
    iPhone and one Android phone:
    1. Baseline (rubber band, floor and projected release off): drag the handle up past Full —
       it stops dead; drag down — it follows to closed and springs back to Low.
    2. Rubber band on: from Full drag up 100 pt — the sheet follows at about half the finger
       with no gap under it; release — it returns to Full without overshoot or stutter.
       Record whether the half-resistance (`OVERSCROLL_RESISTANCE`, 0.5, flat) feels like the
       platform's own sheets; the constants are community approximations and have no device
       judgement yet.
    3. Floor and rubber band on: from Low drag down 100 pt — the sheet yields about half and
       never disappears; release — it returns to Low.
    4. Floor fling: from Mid fling down as hard as possible, five times — it lands on Low and
       never dips below it or flashes shorter.
    5. Projected release on: from Low a slow flick lands on Mid, a fast flick on Full, and a
       fast downward flick from Full on Low. Record whether "fast" feels right (too eager means
       the projection is too long; needing a violent flick means it is too short).
    6. Projected release off: the same fast flick from Low lands on Mid only.
    7. Fling Low to Full and catch the handle mid-flight — no snap, the sheet is under the
       finger. Repeat while it springs back from a pull past Full.
    8. **Low** / **Mid** / **Full** animate smoothly from rest and when pressed mid-animation.
    9. Reduce motion (the OS setting or the app-bar toggle): releases and buttons land at once,
       with no one-frame flash of the old height; a drag still tracks the finger.
    10. Leave the app untouched for 30 s, then drag slowly and release — the first frame after
        the release shows no jump.
    11. Swap on: hold the sheet above Mid for 5 s, moving slightly — it never jumps when the set
        changes, and the release lands on a detent of the set live at that moment.
    12. Rotate mid-drag (where the device rotates) — the sheet stays under the finger.
29. **Floats** — the fixture for an `overlay_portal` float while its page is covered by another
    route. F1 (default), F2 (`keep_when_covered(true)`) and F3 (`visible_when`, driven by a
    "Show F3" check box) each float above a plain band: F1 and F2 are rows of three chips, F3 a
    content block; **Open sheet** pushes a transparent
    route and **Push opaque page** an opaque one. F1 is neither painted nor hit-tested while
    covered, F2 stays drawn and tappable over the sheet, and F3's content is built once
    (`F3 content builds` stays 1). A status block shows the taps per row and whether the page is
    reachable.
30. **Fade** — the page-fade gate: a lower route with a glass bar, and an upper route holding
    a row of five widgets at opacity 0.7, three glass controls and a large opaque block, pushed with
    a custom 600 ms transition. **Push fading page** fades the route in over the first 40 %;
    **Pop** keeps it whole for the first half and fades it out over the last 300
    ms. Both buttons are 72 logical px tall.
31. **Pointer** — the by-hand pointer gate: a 240 by 160 rectangle with a resize-cursor handle in
    each corner (`NwseResize` top-left and bottom-right, `NeswResize` the others), a drag area
    inside it that shows `Grab` on hover and `Grabbing` during a pan, and a square under
    `pinch_detector(..).rotation(true)` whose two-finger or trackpad rotation and scale
    accumulate into readouts (**Reset** zeroes them).
32. **NativeLib** — the `[[native-library]]` fixture: **Load** asks `frust::paths::native_library`
    for the bundled `probe` library, loads it, calls two functions in it, and shows the path and
    results or the loader's error.
33. **Assets** — the `[assets]` fixture: reads the declared `assets/probe/` files through
    `frust::assets` (stamp, key list, a text file, an image, and the real-file paths).
34. **Notifications** — the `frust-notifications` check page: show, schedule, cancel, badge, actions
    and the headless handler, with every result and event in a newest-first log.
35. **Shader** — `frust::shader_view` drawing a WGSL fragment shader in a 320×240 box: a **Warmth**
    slider sets value 0 (blue to orange) and an **Animate** switch runs or holds the animation,
    which also stops while the app bar's reduce-motion toggle is on or its animations toggle is
    off. Deep link: `frustplay://section/shader`.

The Terminal fixtures live in [`fixtures/terminal/`](fixtures/terminal/README.md)
(bytes + the deterministic generator that produced them, embedded with
`include_bytes!`); `examples/rows_profile.rs` is a host-only analysis tool that
replays them offline and reports the changed-rows-per-generation distribution
(`cargo run --example rows_profile`).

### Mode B

The generated Android/iOS glue turns `translucentSurface` **ON**
process-wide — playground is the framework's Mode B testbed. The shell
therefore paints an explicit surface-colored `AppBackground` as the root
stack's bottom-most layer; the Platform Views slot is the one deliberate hole
punched through it. See `src/pages/platform_views.rs`'s module docs.

## Running

```bash
# Desktop preview (no native host exists there — platform-view slots render a
# debug fill in debug builds and nothing in release):
cargo run

# On a device (Android / iOS) — where every section above is actually
# meaningful:
frust run -d <device-id>
```

This is a standalone package (its own `[workspace]` root and `Cargo.lock`,
excluded from the Frust root workspace — the same shape as
`examples/glyph-catalog`), so build/test/gate it from **this directory**, never
with `-p` from the repo root:

```bash
cargo build --locked && cargo test \
  && cargo clippy --all-targets -- -D warnings && cargo fmt --check
```

### Key capture (Keys page)

Under the Keys probe, a **Key capture** block holds two custom widgets that request focus
on a pointer down, publish an active IME state and keep the editing state the platform sends:
`capture-handles` returns Handled for every key and key-up, `capture-declines` returns
Ignored. Two stock text fields sit below them for comparison. Each widget shows a numbered
rolling log (last 12 entries) on the page and mirrors every entry through `log::info!` as
`frust-gate key-capture <n> <entry>`, where an entry is one of:

- `<name>:focus`
- `<name>:kd:<key token>:<modifier token>[:rep]` or `<name>:ku:...` (key down / key up; the
  tokens are the Keys probe's `named:enter` / `char:a` and `s`/`c`/`a`/`m` slots, `-` when
  absent; `:rep` marks an auto-repeat)
- `<name>:ime:<text>:<base>,<extent>` (the editing state the platform applied)

## Coverage

`tests/smoke.rs` is the automated half: it drives the real `RenderRoot`
rebuild→layout→paint seam headless (no GPU, no window) over every section at
two viewport sizes and both brightnesses, and mounts the whole shell through
its root `Component`. It proves structural soundness and theme-resolution
liveness — it cannot prove any of the on-device behaviour these pages exist
for (a real native view compositing, a real camera session delivering frames,
real platform controls responding to touch). That remains a human-run device
gate. `tests/resting_sheet.rs` mounts the Sheet section's pushed route and drives
its handle with pointer events: resistance at both ends, projected and adjacent
flings, the settle clock, reduced motion, the detent buttons and the mid-drag
detent swap. The feel of those motions is still a device check.

## Gate checklist (human-run, hardware-owed)

The headless suite above proves the Graph page builds/lays out/paints and
that the node-hit/selection math is correct; it cannot drive a real pointer,
trackpad, or touchscreen. Rows marked OWED have no recorded run here.
[photo-library-and-images-gates](../../docs/plugins/photo-library-and-images-gates.md) names an
iPhone SE 2nd gen (iOS 26.7.1) and a Pixel 5 (Android 14) as gate devices for the Originals and
save leg, with no date or per-step result, so those rows stay OWED.

| Gate | Platform | Status |
|------|----------|--------|
| Desktop ctrl/⌘+wheel zoom + drag pan | Linux (local) | OWED |
| Desktop ctrl/⌘+wheel zoom + drag pan | macOS 27.0.1 (MacBook, Apple M4), 2026-10-18 | PASS (conductor-driven synthetic input at main 0c941464: Fit frames the graph at 0.46x; ⌘+wheel zooms in to 0.62x and out to 0.34x about the pointer; a drag from empty canvas pans the offset by the drag; a plain wheel over the canvas does nothing — the page's scroll view takes every wheel, see the macOS scrollbar row) |
| Touch pinch zoom + drag pan | Pixel 5 (redfin), Android 14, 2026-10-02 | PASS (all legs below) |
| Touch pinch zoom + drag pan, plus tap/scroll/focus regression | iPhone SE (iPhone12,8), iOS 26.7, 2026-10-02 | PASS (all legs below; human-run) |
| Same legs, single contact only | iOS Simulator (iPhone 17), iOS 26.2, 2026-10-02 | PASS except pinch: NOT RUN |
| Scroll: every button (Jump to 0 / Jump to end / Animate to 50% / #150 Start / #42 Center / Animated #280 End) | Linux (local) | OWED |
| Scroll: every button (Jump to 0 / Jump to end / Animate to 50% / #150 Start / #42 Center / Animated #280 End) | macOS 27.0.1, 2026-10-18 | PASS (offset 0 with Row 0 at the top; the max; half of the current max after the ease; Row 150 at the viewport top; the tall Row 42 centred; Row 280 ending at the viewport bottom — the max grows 16692 → 20436 as rows get measured) |
| Scroll: Exact extents jump buttons (Row 12,345 / 50,000 / 99,999) land on the named row of the 100,000-row list | Pixel 5 (Android 14), 2026-11-11 | PASS (rows 12345 and 50000 sit exactly at the list's top edge; row 99999 sits at the bottom edge, where the jump clamps; the four buttons wrap to two lines) |
| Scroll: Exact extents "visible rows" label follows jumps and a fling | Pixel 5 (Android 14), 2026-11-11 | PASS (0–6 at rest, 12345–12351 and 50000–50006 after jumps, 99993–99999 at the end; tracks the rows on screen during and after a fling) |
| Scroll: Exact extents fling frame cost beside the keyed estimated list, profile build with `FRUST_TRACE` | Pixel 5 (Android 14), 2026-11-11 | PASS (both lists: frame total p50 4 ms, p95 8–9 ms, p99 ≤ 10 ms, rebuild and layout p95 ≤ 1 ms, no skipped frames) |
| Scroll: Exact extents jumps, label and fling | iPhone 13 mini (iOS 27.2), 2026-11-11 | PASS (rows 12345 and 50000 land exactly at the list's top edge and row 99999 at its bottom edge; the label reads 12345…, 50000… and 99993…; after a touch drag it reads 8–14 with those rows on screen. A drag, not a fling: the driver has no fast swipe inside a nested list) |
| Scroll: a touch drag mid-`animate_to`/animated `scroll_to_item` interrupts the move | Android device | OWED |
| Scroll: Parameter strip, with snap on and again with pad ends off: (1) a slow release between two chips settles the nearer chip centred; (2) a light flick travels at least one chip in its direction and settles centred; (3) a hard fling travels far, shows no zoom or end-bounce artefact and settles centred; (4) a fling into each end shows no overshoot artefact and the end chip rests at the edge (centred with pad ends); (5) a tap on a chip during a fling centres that chip; (6) with the system reduce-motion setting on, tap-to-centre jumps and a release still settles with its spring; (7) a vertical drag that starts on the strip scrolls the page | OnePlus 9 (LE2115), Android 15, 2026-11-30 | PASS for where it settles, NOT RUN for feel (debug build; swipes and taps injected over adb, positions read from the accessibility tree and screenshots, nobody touched or watched the screen): 1 to 4, 6 and 7 hold in both modes; a slow drag loses about 50 px to the drag slop before the strip moves; 5 settles centred but the chip under the tap could not be confirmed at adb timing. The zoom, bounce and spring-feel judgements need a person |
| Scroll: Parameter strip, the same seven steps | iPhone | OWED |
| Desktop: open / open-multi / save-as dialog round trip (portal-served) | Linux (conductor, linux-native rig: host-built playground on the rig's Xorg :20, dialogs from the host xdg-desktop-portal-gtk under DISPLAY=:20) | PASSED 2026-10-18 (GTK chooser with the Images filter; one file, two files, and a save with the suggested name all came back as names only) |
| Desktop: relaunch restores window geometry; min size is enforced | Linux (conductor, linux-native rig) | PASSED 2026-10-18 (resize + move saved after the debounce, a 300×200 request clamped to 480×320, close wrote the final state, relaunch restored 480×320 at the saved position) |
| Scroll: scrollbar fade-out, thumb drag, track click, `Always` variant | Linux (conductor, linux-native rig) | PASSED 2026-10-18 (bar visible during an animated move and gone after the delay; thumb drag and track paging on the `Always` box; hover widens 6 → 10 px; wheel scrolling was not exercised — the rig's synthetic wheel events never reach the window) |
| Desktop + Scroll scrollbar: dialogs, window-state restore, min size, scrollbar | macOS 27.0.1 (MacBook, Apple M4), 2026-10-18 | PASSED except two window-state sub-legs (main 0c941464; `cargo check` and `cargo clippy --all-targets -- -D warnings` for frust-file-dialogs clean on macOS; dialogs human-observed by Ed: Open file / Open files / Save as… report the picked names, the panel is a sheet on the app window titled from the request and greys non-image files under the Images filter, Cancel reports nothing picked; window state: a resize + move wrote width/height/x/y to `<data dir>/frust/window_state_playground.txt`, close wrote the final state, the relaunch restored the size but placed the window at y=39 instead of the saved y=60 and re-saved that — later launches restore y=39 exactly (action item); maximized round-trip and the 480×320 minimum NOT RUN; scrollbar, synthetic input: the list bar is visible during an animated move and gone after the delay, hover widens the thumb, a track click pages by one viewport, the default box's bar shows on a content drag and fades. Findings: a wheel over the nested ListView or either box scrolls the page and never the inner surface (action item); a thumb drag moved the box by the pointer distance and moved the page too (action item)) |
| Desktop Window row: minimize / maximize-restore / fullscreen act and the readout follows | macOS | OWED |
| Desktop Window row: minimize / maximize-restore / fullscreen act and the readout follows | Windows | OWED |
| Desktop Window row: minimize / maximize-restore / fullscreen act and the readout follows | Linux | OWED |
| Desktop + Scroll scrollbar: dialogs, window-state restore + off-screen clamp, min size, scrollbar | Windows (e-g2) | PASSED 2026-10-18 except the scrollbar rows (dell_mini_pc, Windows 11, Intel UHD 730, driven over an RDP session with Win32 clicks and SendKeys): Open file / Open files / Save as… report the picked names, the Open dialog carries the Images filter, Escape reports nothing picked, and a click on the rail while the Open dialog was up switched the page (app-modal, no owner window). Resize and move restored exactly after a relaunch; a user drag of the corner stops at the 480×320 minimum; a saved position edited to 5000,5000 relaunched on-screen; a maximized close relaunched maximized. Finding: after a maximize the saved normal geometry is the maximized rect, not the last un-maximized one (action item). Scrollbar rows passed on a second run at desktop size: the list's bar is drawn after an animated move and gone after the delay; on the `Always` box hovering widens the lane, a thumb drag scrolls and a track click pages; on the default box a content drag shows the bar and it fades once the rows settle (synthetic wheel input does not reach the window here either) |
| Shortcuts: Mod+K palette (Escape closes), Mod+B pane, 1/2/3 tabs, Tab / Shift+Tab ring over the control row | Linux (conductor, linux-native rig via xdotool) | PASSED 2026-10-18 (linux-native rig via xdotool: Ctrl+K opens the modal palette listing the live hints with Chord::display labels and Escape closes it; Ctrl+B toggles the pane; 1/2/3 select tabs; Tab/Shift+Tab move focus across the row — observed through where typed keys land and Enter activating the next stop; with the field focused Ctrl+K and Ctrl+B still fire after the text input learned to decline undecoded chords. Not visible at that run: the baseline controls painted no keyboard-focus ring, so the Tab ring could only be seen on the text field's border (the baseline Button, Checkbox, Radio and Slider have since gained one, `crates/frust-widgets/src/focus_ring.rs`; not re-run on this rig). Re-run 2026-10-18 after the follow-up: a real F2 press renames tab one and the palette lists the `F2` and `?` hints; `?` (Shift+/) opens the palette; with the filter focused one Escape closes it; a mouse click on Check then Tab and Enter selects Radio, so the press kept keyboard focus) |
| Shortcuts: the same chords with ⌘ in place of Ctrl, ⌘K / ⌘B hint labels, plus F2, `?`, single Escape with the filter focused, and press focus | macOS 27.0.1, 2026-10-18 | PASSED (⌘K opens the palette listing ⌘K, ?, ⌘B, 1/2/3 and F2 with the ⌘ labels and Escape closes it; ⌘B toggles the pane; 1/2/3 select tabs; F2 renames tab one to One*; Shift+/ opens the palette; with the filter clicked and typed into one Escape closes it; a click on Check then Tab and Enter selects Radio, Shift+Tab ×2 and Enter presses the button; with the text field focused ⌘K opens the palette, one Escape closes it and ⌘B toggles the pane. Observed: the palette paints across the full window width rather than its 360 px) |
| Shortcuts: the same chords with Ctrl, Tab ring, plus F2, `?`, single Escape with the filter focused, and press focus | Windows (e-g2) | PASSED 2026-10-18 (dell_mini_pc: Ctrl+K palette lists the Ctrl+K, ?, Ctrl+B, 1/2/3 and F2 hints and Escape closes it; F2 renames tab one; 2 selects tab two; Shift+/ opens the palette; a mouse click on Check then Tab and Enter selects Radio; with the text field focused Ctrl+K opens the palette and one Escape closes it) |
| Shortcuts: hold `\` to compare (the swatch reads "comparing" while the key is down and "released" after; auto-repeat changes nothing; losing window focus while held releases it) | macOS 27.2.1, 2026-11-28 | PASSED (synthetic input posted at the HID event tap; no hardware key was pressed: "comparing" while `\` is down, unchanged through 18 auto-repeats, "released" on key up; held across Cmd-Tab it is released while away and reads released on return; Shift+`\` does not start the hold; it never stuck on comparing) |
| Shortcuts: the Demo menu (menu-bar clicks and chords: Count and Palette fire once, Copy probe loses to a focused text field on its chord and fires from the menu bar, Help `?` is answered by the page's own `?` first, Disabled never fires, No chord is menu-bar only; the palette lists the menu chords; the readouts record the handler counts and the last menu id and sequence; the focus-ring and Tab-traversal buttons change Tab behaviour) | macOS, Windows, Linux | NOT RUN (fixture only) |
| Shortcuts: bare `I` / `Z` counters, and the Key probe (tap it; press, release, keys held and pointer-down modifiers read back; `playground-keys:` lines in logcat) | Android device with a hardware keyboard | PASS 2026-11-30 with a physical Bluetooth keyboard (Xiaomi 12, Android 17, Gboard, Apple Wireless Keyboard, debug build; the "Type here" field is off screen in portrait, so the field leg ran in landscape): bare `i` / `z` and `1` / `2` / `3` fire with nothing focused (Shift+I does not, a different chord); Ctrl+K, Ctrl+B, `?`, Escape, Tab and Shift+Tab answer; the probe reads arrows, PageUp / PageDown, F2 and F8 with a release each, a held key with repeats and one release, and Shift or Ctrl at a tap; in a field, typing, Backspace, arrows, Shift+arrow selection, End and Ctrl+A / C / X / V edit it, the counters stay and no soft keyboard shows; Gboard takes the editing keys itself; a key held across home or the notification shade reads keys held 0 on return; volume and back keep their system behaviour, and the soft keyboard returns with the keyboard off. A modifier pressed alone does not reach the app. Not run on hardware: media keys, Return submitting once, a second IME, mouse modifiers. Also run 2026-11-30 with key events injected over adb (OnePlus 9, Android 15, AOSP keyboard, debug build): bare `I` / `Z` and `1` / `2` / `3` fire with nothing focused, also before any touch; with a field focused letters are typed and the counters stay; Ctrl+K, Ctrl+B, F2, `?` and Escape answer; Return submits once; Ctrl+A / C / X / V, Home, End, arrows and Shift+arrows edit the field; the probe reads press with repeat, one release and keys held 0. Typed keys reach a field through the post-IME fallback (the AOSP keyboard does not take them). Not run: a second IME, a held modifier across backgrounding, mouse modifiers |
| Shortcuts: bare `I` / `Z` counters, and the Key probe (press, release, keys held, pointer-down modifiers with a key held; `playground-keys:` lines in the Xcode console) | iPad with a hardware keyboard | NOT RUN |
| Shortcuts: bare `I` / `Z` counters, and the Key probe (press, release, keys held, pointer-down modifiers; `playground-keys:` lines in the Xcode console) | iPhone with a Bluetooth keyboard | NOT RUN |
| Drag: desktop pointer drag (kanban card between columns, edge auto-scroll, highlight) | Linux desktop (X11, NVIDIA T400), 2026-10-06 | PASS (card lands in Doing/Done incl. a drag with a vertical leg; ghost, source dim, column highlight; edge auto-scroll not exercisable — the demo columns never overflow) |
| Drag: Escape cancels a live pointer drag | Linux desktop (X11, NVIDIA T400), 2026-10-06 | PASS (ghost + highlight clear with the button still held) |
| Drag: keyboard reorder (lift/cycle/drop) on the reorderable list | Linux desktop (X11, NVIDIA T400), 2026-10-06 | PASS (Enter / ArrowDown ×4 / Enter → "Last move: 0 → 2") |
| Drag: OS file drop onto the file-drop zone | Linux desktop (X11, NVIDIA T400), 2026-10-06 | PASS (XDND v5 source; hover highlight, two names listed, hover+leave clears) |
| Drag: desktop pointer drag / Esc cancel / keyboard reorder / OS file drop | macOS 27.0.1 (MacBook, Apple M4), 2026-10-18 | PASS except a two-file drop (conductor-driven synthetic input at main 0c941464, window captures as evidence: a vertical-first drag lands the card in Doing with the ghost under the pointer, the source dimmed and the column highlighted, and drags back; Escape while held clears ghost and highlight and the later release changes nothing; click Item 1, Enter, ArrowDown ×4, Enter → "Last move: 0 -> 2"; a pointer drag of a row onto the 8 px gap reorders ("0 -> 1") and a release on a row cancels; Finder drag: the zone highlights while hovering, one file drops and its name is listed, Escape in Finder clears the highlight and the release drops nothing, dragging away clears it; a plain click on a card and a wheel over the board behave normally afterwards. NOT RUN: a two-file drop — synthetic Finder drags stopped initiating after the Escape-cancelled drag; needs a hand) |
| Drag: desktop pointer drag / Esc cancel / keyboard reorder / OS file drop | Windows | OWED (binary builds and launches on the Windows 11 rig; the leg needs an interactive desktop session) |
| Drag: long-press drag (kanban card between columns) | Pixel 5 (redfin), Android 14, 2026-10-06 | PASS (long-press lift, ghost, column highlight; drop lands both directions incl. a ~300 px vertical leg; reorder onto a gap → "Last move: 0 -> 2"; short tap / quick swipe unaffected) |
| Memory: `DeviceMemory::query()` readout and the `frust-gate device-memory:` log line (open + Query) | macOS 27.0.1 (MacBook, Apple M4), 2026-11-07 | PASS (feat/device-info b0bcad0d6: Total 24.00 GiB = `sysctl hw.memsize` 25769803776 bytes, Low-RAM no, system available / process headroom / system low 'not reported on this platform' by design; two identical log lines, one on open and one on Query) |
| Memory: the same readout plus `process_headroom_bytes` > 0 | iPhone 13 mini (iPhone14,4), iOS 27.2, 2026-11-07 | PASS (feat/device-info ada443d3b, XCUITest-driven More → Memory → Query: Total 3.59 GiB (3853369344 bytes), Low-RAM no, Process headroom 1.87 GiB (2007939184) on open and 1.88 GiB (2023553136) after Query, system available / system low 'not reported on this platform'; two on-screen log rows) |
| Memory: the same readout plus `system_available_bytes`, `system_low`, and the `am send-trim-memory RUNNING_CRITICAL` re-query line | Pixel 5 (redfin), Android 14 (API 34), 2026-11-07 | PASS (feat/device-info ada443d3b, opened via `frustplay://section/memory`: Total 7.29 GiB (7823970304 bytes), Low-RAM no, System available 3.96 GiB (4256919552), System low no, headroom 'not reported'; `am send-trim-memory it.f0x.playground RUNNING_CRITICAL` logged `pressure=Critical` followed by a re-query line; the Query tap logged a fourth line — all under `frust-gate device-memory:` in logcat) |
| i18n: Device time zone row (`device_time_zone()` name and the local date from its offset) | macOS 27.0.1 (MacBook, Apple M4), 2026-11-11 | PASS (feature/library-enablers-p1 1865f63de: a host probe of the same two calls returned `Asia/Bangkok` and `25200`, matching `/etc/localtime` and `date +%z`) |
| i18n: Device time zone row, read and change on resume | Pixel 5 (redfin), Android 14 (API 34), 2026-11-11 | PASS (feature/library-enablers-p1 1865f63de: the row read `Asia/Bangkok`, `Nov 11, 2026`, equal to `getprop persist.sys.timezone`; with the app in the background `cmd alarm set-timezone America/New_York` updated the property within 48 ms, and on resume the row read `America/New_York`, `Nov 10, 2026`; zone and automatic detection restored afterwards) |
| i18n: Device time zone row, read and change on resume | iPhone 13 mini (iOS 27.2), 2026-11-11 | PASS for the read (`Asia/Bangkok`, the phone's zone). The change on resume was not run: it needs the phone's system time zone changed |
| Layout: Wrap demo (twenty chips flow into runs) | Pixel 5 (redfin), Android 14 (API 34), 2026-11-11 | PASS at font scale 1.0 (four runs of 6, 5, 5 and 4 chips at 393 px wide, no overlap or clipping). At `font_scale` 2.0 the page rendered identically, so wrapping under larger text is NOT RUN |
| Photos: Originals panel Decode (2048) and Decode (full, cap 16384) on a HEIC, a JPEG and a corrupt file | macOS 27.0.1 (MacBook, Apple M4), 2026-11-11 | PASS through a host probe of `decode_file` (feature/library-enablers-p2 460cbd47d; macOS has no photo library, so the panel has no target): a 6016x6016 Display P3 HEIC decoded to 2048x2048 in 234 ms at 100 MB peak RSS and at full size (144.8 MB of RGBA8) in 190 ms at 611 MB peak; a 3000 px JPEG to 2048x2048 in 76 ms; a JPEG cut to 300 bytes returned `Platform("the file has no decodable image")`; a missing path returned `NotFound` |
| Photos: Originals panel Decode (2048) and Decode (full, cap 16384) on a HEIC, a JPEG and a corrupt file | Pixel 5 (redfin), Android 14 (API 34), 2026-11-11 | PASS (feature/library-enablers-p2 460cbd47d, debug build: the 6016x6016 Display P3 HEIC read `output 2048x2048 (cap 2048, downscaled)`, `Colour space: Display P3`, with a 322 MB PSS peak; at full size `output 6016x6016 (cap 16384, not downscaled)` with a 761 MB RSS peak against a 365 MB baseline, app alive; the 3000 px JPEG read `output 2048x2048`; the corrupt JPEG read `Platform("the image could not be decoded")`. The test image carries no EXIF, and this phone has a HEIF decoder, so EXIF and the no-decoder result are NOT RUN) |
| Photos: Originals panel Decode on a HEIC, an iCloud-only original, P3 tagging, Cancel during a download | iPhone 13 mini (iOS 27.2), 2026-11-11 | PASS for a local HEIC (Decode (2048) and Decode (full) both report source 3024x4032, a Display colour space and an EXIF summary). An iCloud-only original and Cancel during a download were not run: no cloud-only asset was identified |
| Photos: Originals panel Decode on a HEIC | Xiaomi 12 | OWED |
| Floats: F1 hides under a sheet and under a pushed page, F2 stays, F3 hides without a rebuild | macOS 27.2.1 (Apple M4), 2026-12-02 | PASS (feature/overlay-floats-p1 e3f2fd09c, debug build, synthesized clicks: under the sheet three clicks took `F2 row` from 1 to 4 and a click where an F1 chip was did not count; on the button close and the opaque pop no frame shows F1 or F3 over the outgoing route, they return one frame after the page is at rest; F2 is not drawn on the opaque page at rest; `Show F3` flips keep `F3 content builds: 1`; at f932ca627 the floats follow their bands at 760x800 and 520x800. During a transition one or two frames show a blank window with only F2. Escape and a drag from the left edge do not close the sheet, so a second close path is NOT RUN) |
| Floats: F1 hides under a sheet and under a pushed page, F2 stays, F3 hides without a rebuild | Pixel 4a (sunfish), Android 16, 2026-12-02 | PASS (feature/overlay-floats-p1 e3f2fd09c, debug build: with the sheet open F1 and F3 are not drawn, F2 is and three taps on its chips took `F2 row` from 1 to 4, a tap where an F1 chip was did not count; closing the sheet by its button and by Back, and popping the opaque page, F1 and F3 are first drawn two frames after the page is at rest and never over the outgoing route; F2 is not drawn on the opaque page at rest; `Show F3` off and on keeps `F3 content builds: 1`; rotation at f932ca627: floats follow their bands. The page under the sheet is not drawn for 6 to 12 frames of the sheet's open and close animation. The software keyboard step is NOT RUN: the page has no field) |
| Floats: F1 hides under a sheet and under a pushed page, F2 stays, F3 hides without a rebuild | iPhone 13 mini (iOS 27.2), 2026-12-02 | PASS (feature/overlay-floats-p1 e3f2fd09c, debug build, synthesized touches: under the sheet three taps took `F2 row` from 0 to 3 and a tap where an F1 chip was did not count; on the button close and the opaque pop no frame shows F1 or F3 over the outgoing route, they return one frame after the page is at rest; an edge swipe held 1.5 s and cancelled never draws F1, a completed one brings it back; four `Show F3` flips keep `F3 content builds: 1`; landscape at f932ca627: floats stay on their bands. While a transition runs the page under the route is not drawn. The software keyboard step is NOT RUN: the page has no field) |
| Accessibility: floated buttons are announced and activated at their drawn place; a kept float stays reachable under a sheet; the selection toolbar buttons are reachable | macOS 27.2.1 (Apple M4, VoiceOver), 2026-12-03 | PASS with one recorded limit (feature/overlay-floats-p2, debug builds, accessibility API calls and VoiceOver keys. At 67779d70d on the Accessibility page: the tree order is `Float anchor`, `Float one`, `Float two`, `Under the float`, the float buttons' frames equal where they are drawn; AXPress on `Float one`, `Float two` and the covered `Under the float` each raises only its own counter; VO-Space activates the button under the VoiceOver cursor; `Show float` off removes both float nodes; Cut, Copy and Paste are in the tree at the drawn bar and AXPress on Copy copies; VO-Right reads anchor, `Float one`, `Float two`, `Under the float`, `Show float`. At 680e0c9e5: with the section scrolled far away no float node remains and none is drawn; on the Floats page with the sheet open the window's tree is the three F2 chips at their drawn frames, then the sheet's text and `Close sheet`, and nothing else; AXPress and VO-Space on an F2 chip raise `F2 row`; VO-Right goes from the chips to the sheet; closing the sheet restores the tree; on the opaque page the chips are in the tree while the push runs and gone at rest. Recorded limit: moving the VoiceOver cursor to the pointer where a float button and `Under the float` overlap lands on `Under the float`; a point only the float button covers lands on the float button. NOT RUN: the field's custom actions. Cmd+A did not select the field's text on this walk with a Thai keyboard layout active; the text was selected by a drag instead) |
| Accessibility: floated buttons are announced and activated at their drawn place; a kept float stays reachable under a sheet; the selection toolbar buttons are reachable | iPhone 13 mini (iOS 27.2, VoiceOver), 2026-12-03 | PASS with one recorded limit (feature/overlay-floats-p2, debug builds, synthesized touches. At 67779d70d on the Accessibility page: touching `Float one` focuses it and a double tap raises only its counter; a touch over `Float two` where it covers `Under the float` focuses `Float two`; swipe order is anchor, `Float one`, `Float two`, `Under the float`, `Show float`; `Show float` off removes both float nodes and `Under the float` focuses and activates. Recorded limit: a touch in the gap between the float's buttons, inside `Under the float`, focuses `Under the float`, and a double tap there raises only its counter. At 680e0c9e5: with the section scrolled far away no float node remains and none is drawn; on the Floats page with the sheet open the tree is the three F2 chips at their drawn frames, then the sheet's text and `Close sheet`, and nothing else; a touch over an F2 chip focuses it and a double tap raises `F2 row`; swiping goes from the chips to the sheet; closing the sheet restores the tree; at rest on the opaque page no chip is in the tree. NOT RUN: speech; the selection toolbar by VoiceOver) |
| Accessibility: floated buttons are announced and activated at their drawn place; a kept float stays reachable under a sheet; the selection toolbar buttons are reachable | OnePlus 9 (LE2115), Android 15, TalkBack 17.1, 2026-12-03 | PASS with one recorded limit (feature/overlay-floats-p2, debug builds, driven by an accessibility client over adb with TalkBack running, not by a finger. At e80d32c41 on the Accessibility page: `Float one` and `Float two` are Buttons at their drawn place, each Click raises only its own counter, and a Click on the covered `Under the float` raises its own counter, 6 of 6; TalkBack speaks "Float one. Button"; `Show float` off removes both nodes; with the section scrolled far away no float node remains and none is drawn; the selection toolbar's Cut / Copy / Paste / Select all are Buttons at the drawn bar and Copy copies; no frame is presented while the page rests with the float shown. At 680e0c9e5 on the Floats page: with the sheet open the tree holds the three F2 chips at their drawn place, then the sheet's nodes, and nothing else of the covered page; a Click on an F2 chip, TalkBack focus then Click, and a plain tap each raise `F2 row`; closing the sheet restores the tree with no duplicate; on the opaque page no chip node is present; no frame is presented at rest. Recorded limit: where a float button and `Under the float` overlap, an injected hover focuses `Under the float`; a point only the float button covers focuses the float button. NOT RUN: exploring with a real finger, TalkBack swipe navigation, the double-tap gesture; speech was read from TalkBack's log with the audio muted) |
| Accessibility: a Click routed to a baseline check box, radio or icon button activates it; the floated-surface Clicks still hold | OnePlus 9 (LE2115), Android 15, 2026-12-03 | PASS, one sub-step NOT RUN (task/of-fl-06 94c411cca, debug build, driven by an accessibility client over adb, TalkBack off, no finger. Accessibility page: a Click on `Float one`, `Float two` and the covered `Under the float` each raises only its own counter, 6 of 6, ending `Float one: 2 · Float two: 2 · Under the float: 2`; a Click on the `Show float` check box reads unchecked and removes both float nodes, `Under the float` then still counts, a second Click brings them back. Floats page: with the sheet open the tree holds the three F2 chips, the sheet's text and `Close sheet`; a Click on each chip takes `F2 row` from 1 to 4; `Show F3` toggles by a Click. Shortcuts page: a Click on `Check` reads checked and `Last key consumer: Checkbox`, a Click on `Radio` reads `Last key consumer: Radio` and the screenshot shows it selected. Forms page: a Click on the `Open search` icon button, scrolled off screen at the time (node top at y 3451 on the 2400 px screen), opens the field; after typing `abc` a Click on `Clear search` empties it. Observed: the selected radio reads `checked=false` in the Android node. The same Clicks on `Show float` and the float buttons also passed on the build installed before the change, where the synthesized tap reaches an uncovered control. NOT RUN: a check box, radio or icon button covered by a float, which is the case the change is for: no page has one, the demo would need such a control under a float. NOT RUN: rich text links, the drag target, the selection toolbar items, TalkBack speech and gestures, a real finger) |
| Accessibility: a Click routed to a baseline check box, radio or icon button activates it; the floated-surface Clicks still hold | iPhone 13 mini (iOS 27.2, VoiceOver), 2026-12-03 | PASS (feature/overlay-floats-followups 94c411cca, debug build, VoiceOver on, focus by a synthesized touch or swipe, then a synthesized double tap. Accessibility page: `Float one` and `Float two` are in the tree at their drawn frames and each double tap raises only its own counter; a swipe right from `Float two` lands on the covered `Under the float` and a double tap raises only that counter, 0 to 1; a double tap on the `Show float` check box takes its value from 1 to 0 and both float nodes leave the tree, a second one brings them back. Floats page: with the sheet open the tree holds the three F2 chips, the sheet's text and `Close sheet`; a double tap on `F2 chip B` gives `Taps: F1 row 0, F2 row 1`; `Close sheet` restores the page tree. Shortcuts page: `Check` goes from 0 to 1, `Radio` becomes Selected and reads `Last key consumer: Radio`. Forms page: a double tap on `Open search` opens the field with the keyboard and `Clear search`. NOT RUN: a check box, radio or icon button covered by a float (no page has one), rich text links, the drag target, the opaque page push and the scrolled-away section from the earlier walk, speech, a real finger) |
| Accessibility: a Click routed to a baseline check box, radio or icon button activates it; the floated-surface Clicks still hold | macOS (VoiceOver), 2026-12-03 | PASS with one unexplained miss (feature/overlay-floats-followups 3567ed4c5, accessibility API calls and VoiceOver keys. AXPress activates the float buttons, the covered `Under the float`, the `Show float` and `Show F3` check boxes, a kept chip under the sheet, `Check`, `Radio` and the `Open search` icon button, which was off screen at the time. VO-Space activates `Check`, `Radio`, `Close sheet` and a kept chip. The miss: the first VO-Space on `F2 chip A` under the sheet did not raise the counter, and the repeat in a fresh launch did; the VoiceOver cursor position on the failed try was not captured. In the same run the beUI demo's Blocks · Showcase text nodes carry their text, and the shadcn demo's label, bubble, message header and footer, sidebar group labels and menu badge report their text as the value, but the shadcn listing is the same on a build from before the change, so macOS does not show that defect. NOT RUN: rich text links, the drag target, speech) |
| Accessibility: a control in a float answers a routed action; covered controls; selection toolbar by Click; radio checked state | OnePlus 9 (LE2115), Android 15, 2026-12-03 | PASS, one sub-step NOT RUN (task/fr-10, debug builds, driven by an accessibility client over adb, no finger; TalkBack off except for the speech reading, with its audio muted. Observed at 12154412e and not repeated, except the Covered controls Clicks and the Shortcuts page radio, which were run again at 53dd72cf0 after the radio fix. Covered controls: the `Cover` node is at [45,1413][663,1694] and contains the centres of `Covered check` (231,1441), `Covered radio` (222,1519) and `Covered icon` (112,1637); a Click on each took the status from `Cover: 0 · Check: off · Radio: other · Icon: 0` to `Cover: 0 · Check: on · Radio: covered · Icon: 1`, and the same three Clicks at 53dd72cf0 gave the same readouts with `Cover: 0`; an `input tap` at each centre raised `Cover` to 1, 2, 3 and left the three readouts as they were; a Click on `Show cover` removed the `Cover` node, and a tap at the same points then read `Check: off`, `Radio: covered` (after a tap on `Other radio` had set `other`) and `Icon: 2`, with `Cover: 3` unchanged. Floated surfaces: a Click on `Float one`, `Float two` and the covered `Under the float` each raised only its own counter, ending `1 · 1 · 1`; a Click on `Show float` removed both float nodes and a second brought them back. Floats page: with the sheet open the tree holds the three F2 chips, the sheet's text and `Close sheet`, and a Click on each chip took `F2 row` from 0 to 3. In landscape, with the page scrolled so that the F1 band is above the list and the F1 chips are drawn over the app bar under the F2 float (chip nodes at y 236 to 311 and, scrolled further, 148 to 223; the list starts at y 259), a Click on `F1 chip A` and `F1 chip C` took `F1 row` to 2 and a Click on `F2 chip B` took `F2 row` to 1; with the sheet open there, `F2 chip A` took it to 2. NOT RUN: a chip that is off the screen, because a float stays drawn inside the window when its band scrolls away. Selection toolbar, on the Accessibility page field and on Forms `Field A`: a long press on a word shows `Cut`, `Copy`, `Paste`, `Select all` in the tree at the drawn bar. A Click on `Copy` with `qz5510` selected, then a paste key in `Field B`, gave `qz5510`. A Click on `Select all`, then a cut key, emptied `Field A`, and a paste key appended `alpha qz5510 omega` to `Field B`; on the other field a paste key after `Select all` replaced the whole text, and the screenshot shows all of it highlighted. A Click on `Cut` with `ab77` selected removed it and a paste key put it back. Observed: the toolbar nodes leave the tree after `Copy` and after `Select all`; the field node reads `sel=-1..-1` throughout. Shortcuts page, at 53dd72cf0: `Radio` reads `checkable=true checked=false selected=false` before a Click and `checkable=true checked=true selected=false` after. TalkBack 17.1 log, accessibility focus on the radio: `not checked. Radio. Radio button. In list` then `Double-tap to select` before the Click, `checked` on the Click, `checked. Radio. Radio button` after. At 12154412e the node read `checked=true selected=true` after the Click and the log read `selected. checked. Radio. Radio button`; on the build before that (94c411cca) it read `checkable=false checked=false selected=true` after. Observed: while the Accessibility page is scrolled so that a float's anchor is below the screen, the float is drawn at the bottom edge over the tab bar, and a drag that starts on it does not scroll the page; rotating the phone resets the Floats page counters. NOT RUN: speech heard by a person, a real finger, TalkBack swipe and double-tap gestures, rich text links, the drag target) |
| Accessibility: a control in a float answers a routed action; covered controls; selection toolbar by Click; radio checked state | iPhone 13 mini (iOS 27.2, VoiceOver), 2026-12-04 | PASS, the toolbar step NOT RUN (feature/a11y-float-routing `7abc70ddc`, debug build, synthesized touches through XCUITest). Covered controls: with VoiceOver on, a touch at a covered point puts the cursor on `Cover` and a double tap raises `Cover`; a swipe right from `Cover` reaches `Covered check`, `Covered radio`, `Covered icon` and `Other radio`, and a double tap on each changed its own readout and left `Cover` unchanged. So a covered control is reached by swipe, not by touch. With VoiceOver off, taps at the same points raise `Cover`. Floats: `Float one`, `Float two` and `Under the float` each count; a kept chip above the sheet counts. Radio: `Selected` after a double tap, no value, the same node as at `94c411cca`. Toolbar: a long press on the page's field raises the system edit menu, not the framework toolbar, so its routed Click was not exercised. Seen and not addressed: with the keyboard up, the `Cover` float is drawn over the tab bar while its anchor is scrolled under it. Not run: speech, a real finger. |
| Accessibility: a control in a float answers a routed action; covered controls; selection toolbar by Click; radio checked state | macOS 27.2.1 (Apple M4, VoiceOver), 2026-12-04 | PASS (feature/a11y-float-routing `7abc70ddc`, debug build, accessibility API calls, synthesized clicks and VoiceOver keys). Covered controls: AXPress and VO-Space on `Covered check`, `Covered radio` and `Covered icon` change each and leave `Cover` at 0; plain clicks at the same points raise `Cover` to 3 and change nothing else. The VoiceOver cursor at a covered control's place reports the covered control. Floats: AXPress counts on `Float one`, `Float two` and `Under the float`; a kept chip under the sheet counts by AXPress and VO-Space. Toolbar, on the page's field, raised by a drag selection and a click inside it: AXPress on `Copy` put the selection on the pasteboard, AXPress on `Select all` selected the whole text, VO-Space on `Cut` emptied the field. Radio: `AXRadioButton`, `AXSelected` 0 then 1, the same as on `main`. Not run: reaching the covered controls with the VoiceOver next-item key (injected arrow keys did not move the cursor); speech (captions read from the caption panel). |
| Photos: Browse type badges, Originals Metadata, Decode EXIF, wrapped Decode row, shared-thumbnail counters | Pixel 5 (redfin), Android 14 (API 34), 2026-11-11 | PASS (feature/library-enablers-p3 094c3517c, debug build: every cell of a 15-asset grid carried a JPEG, HEIC, PNG or MP4 badge; Metadata on a camera JPEG read `Google Pixel 5`, `2026:11:09 11:34:35`, `ISO 953`, `0.0300s`, `f/1.7`, `4.4mm` and no GPS without the media-location permission; Decode (2048) on the same photo read `Source 3024x4032, output 1536x2048`, `sRGB` and the same EXIF; the three Decode buttons wrap with Cancel decode visible; after four album switches the counters read `42 from cache (lower bound), 15 loaded, 0 cancelled, 0 failed`. That build's decode readout also showed `GPS 0.0000, 0.0000` for the redacted photo, fixed afterwards and NOT re-run on the device) |
| Photos: thumbnail cancel on a fling over a 1000+ item library; Metadata with the media-location permission; Cancel metadata | Android device | OWED (the Pixel 5 library has 15 assets, all cached after one load, so no request was in flight to cancel) |
| Photos: page cost with and without details, Metadata for a local and an iCloud-only photo, thumbnail cancel on a fling | iPhone 13 mini (iOS 27.2), 2026-11-11 | PASS for Metadata on a local photo (an EXIF summary with the network off). Not run: page cost, an iCloud-only photo, and thumbnail cancel on a fling, which needs Full Access to a long grid (the system's Full Access prompt has to be answered on the phone) |
| Photos: Picker panel Pick (filter/limit selectors, item list, first-image preview) | iPhone | OWED |
| Photos: Picker panel Pick (filter/limit selectors, item list, first-image preview) | Android device | OWED |
| Photos: Picker panel Pick (native file dialog) | macOS | OWED |
| Photos: Picker panel Share picked (files) | iPhone | OWED |
| Photos: Picker panel Share picked (files) | Android device | OWED |
| Photos: Picker panel Share picked (files) | macOS | OWED |
| Photos: Picker panel Clear cache | iPhone | OWED |
| Photos: Picker panel Clear cache | Android device | OWED |
| Photos: Picker panel Cancel while an iCloud item downloads | iPhone | OWED |
| Photos: Picker panel Cancel during a large video copy | Android device | OWED |
| Photos: Originals panel Export (Original, HEIC `ftypheic` / DNG `II*` header bytes) | iPhone | OWED |
| Photos: Originals panel Export (Original, HEIC `ftypheic` / DNG `II*` header bytes) | Android device | OWED |
| Photos: Originals panel Export with network on: iCloud-only original download with progress | iPhone | OWED |
| Photos: Originals panel Export with network off on a cloud-only asset (NetworkRequired) | iPhone | OWED |
| Photos: Originals panel Cancel mid-download leaves no partial file | iPhone | OWED |
| Photos: Originals panel Cancel mid-download leaves no partial file | Android device | OWED |
| Photos: Originals panel Export version Current on an edited asset | iPhone | OWED |
| Photos: Originals panel Export version Current on an edited asset | Android device | OWED |
| Photos: Originals panel Save copy back into album `Frust Playground` | iPhone | OWED |
| Photos: Originals panel Save copy back into album `Frust Playground` | Android device | OWED |
| Photos: Originals panel Save (no album) | iPhone | OWED |
| Photos: Originals panel Save (no album) | Android device | OWED |
| Photos: Browse panel Refresh (access line, albums, first page of thumbnails) | iPhone | OWED |
| Photos: Browse panel Refresh (access line, albums, first page of thumbnails) | Android device | OWED |
| Photos: Browse panel Load more (next page, counts update) | iPhone | OWED |
| Photos: Browse panel Load more (next page, counts update) | Android device | OWED |
| Photos: Browse panel album selector | iPhone | OWED |
| Photos: Browse panel album selector | Android device | OWED |
| Photos: Browse panel Manage selection (limited access) | iPhone | OWED |
| Photos: Browse panel Manage selection (limited access) | Android device | OWED |
| Photos: Picker preview of a HEIC pick through the native thumbnail | iPhone | OWED |
| Photos: Changes panel Save token, relaunch shows the stored token, then Check reports a delta after an insert, an edit and a delete | iPhone 13 mini (iOS 27.2), 2026-11-11 | PASS for the token and an insert (a 608-byte token; `+0 ~0 -0` with no change; the token is still stored after a relaunch; `+1` after Save copy back). An edit and a delete were not run: nothing in a personal library was edited or removed |
| Photos: Changes panel Save token, relaunch shows the stored token, then Check reports a delta after an insert, an edit and a delete | Pixel 5 (Android 14), 2026-11-11 | PASS (empty delta `+0 ~0 -0` with no change; `+1` after an insert; `~1` after an in-place file edit; `-1` after a delete; after a force-stop and relaunch the token is still stored and Check reports `+1` for a photo added while the app was stopped. A file replaced through the filesystem reports as inserted, not updated: MediaStore gives it a new added-generation) |
| Photos: Changes panel Watch, the wake counter moves when the library changes; Stop holds it | iPhone 13 mini (iOS 27.2), 2026-11-11 | PASS (0 → 2 on the saved copy; Stop reads `Not watching (2 wake-up(s) counted)`). No change was made after Stop, so the hold itself was not observed. Changing the app's Photos access in Settings terminates the app, so a stop never runs after a revoke |
| Photos: Changes panel Watch, the wake counter moves when the library changes; Stop holds it | Pixel 5 (Android 14), 2026-11-11 | PASS for Watch (the counter went 0 → 2 → 7 → 8 → 9 across an insert, a second insert plus a replace, a delete and an edit); Stop was not exercised |
| Photos: Browse panel Cursor paging loads every page, and stays stable when an item is added mid-way | iPhone 13 mini (iOS 27.2), 2026-11-11 | PASS for paging (6,155 assets in pages of 60, equal to the Recents count, Load more disabled at the end). No item was added mid-way |
| Photos: Browse panel Cursor paging loads every page, and stays stable when an item is added mid-way | Pixel 5 (Android 14), 2026-11-11 | PASS (155 assets: pages of 60, 60 and 35; a photo added after the first page did not appear and nothing repeated; a further Load more stayed at 155) |
| Photos: Changes panel Check with a forged token answers Full rescan and stores a fresh token | Pixel 5 (Android 14), 2026-11-11 | PASS (a 4-byte forged token gave `Full rescan` and a 75-byte token was stored) |
| Photos: Changes panel Check with a forged token answers Full rescan and stores a fresh token | iPhone | OWED (a forged value written into the app's preferences file was not picked up: the system's preferences cache kept the stored token) |
| Photos: an edited photo's thumbnail refreshes after Check reports it | Pixel 5 (Android 14), 2026-11-11 | PASS (a photo overwritten in place reported `~1`, and its Browse cell showed the new picture once the cell was rebuilt) |
| Photos: Android change token size on a real library | Pixel 5 (Android 14), 2026-11-11 | 73 bytes at 13 assets, 217 bytes at 156 assets; no large library measured |
| Desktop page: Open file / Open files copy the picked file into the app and list its name | iPhone | PASSED 2026-11-09 for open copying the file into the app cache (iPhone SE 2nd gen, iOS 26.7.1, profile build; recorded in [gate-records](../../docs/plugins/gate-records.md)); Open files and the name list are not stated there: OWED |
| Desktop page: Open file / Open files copy the picked file into the app and list its name | Android device | PASSED 2026-11-09 for open copying the file into the app cache (Pixel 5, Android 14, debug build; recorded in [gate-records](../../docs/plugins/gate-records.md)); Open files and the name list are not stated there: OWED |
| Desktop page: Export file writes the generated text file through Files / the system save dialog | iPhone | PASSED 2026-11-09 (iPhone SE 2nd gen, iOS 26.7.1, profile build; recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Desktop page: Export file writes the generated text file through Files / the system save dialog | Android device | PASSED 2026-11-09 (Pixel 5, Android 14, debug build; recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Desktop page: Export file and Pick folder | macOS | PASSED 2026-11-09 (recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Desktop page: Export file and Pick folder | Windows | PASSED 2026-11-09 (recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Desktop page: Export file and Pick folder | Linux | OWED |
| Desktop page: Pick folder shows the folder name and file count | iPhone | OWED |
| Desktop page: Pick folder shows the folder name and file count | Android device | OWED |
| Desktop page: Cancel while a dialog or an export runs reads `Cancelled` | iPhone | OWED |
| Desktop page: Cancel while a dialog or an export runs reads `Cancelled` | Android device | OWED (gate-records names a Cancel during a load on the Pixel 5, 2026-11-09, without the page or the step) |
| Desktop page: Cancel while a dialog or an export runs reads `Cancelled` | Desktop (macOS, Windows, Linux) | OWED |
| Photos: Folders panel Pick folder, then relaunch restores the folder without asking | iPhone | PASSED 2026-11-09 (iPhone SE 2nd gen, iOS 26.7.1, profile build; recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Photos: Folders panel Pick folder, then relaunch (and reboot) restores the folder without asking | Android device | PASSED 2026-11-09 (Pixel 5, Android 14, debug build, force-stop and reboot; recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Photos: Folders panel Pick folder, then relaunch restores the folder | macOS | PASSED 2026-11-09 (recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Photos: Folders panel Pick folder, then relaunch restores the folder | Windows | PASSED 2026-11-09 (recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Photos: Folders panel Pick folder, then relaunch restores the folder | Linux | OWED |
| Photos: Folders panel after the folder is deleted or its grant revoked: "Pick folder again" message | iPhone | OWED |
| Photos: Folders panel after the folder is deleted or its grant revoked: "Pick folder again" message | Android device | PASSED 2026-11-09 with the grant revoked (Pixel 5, Android 14, debug build; recorded in [gate-records](../../docs/plugins/gate-records.md)); a deleted folder is not stated there: OWED |
| Photos: Folders panel Scan (recursive toggle, Load more paging, first eight images decoded) | iPhone | PASSED 2026-11-09 for Scan (iPhone SE 2nd gen, iOS 26.7.1, profile build; recorded in [gate-records](../../docs/plugins/gate-records.md)); the recursive toggle, Load more paging and the eight decoded previews are not stated there: OWED |
| Photos: Folders panel Scan (recursive toggle, Load more paging, first eight images decoded) | Android device | PASSED 2026-11-09 for Scan (Pixel 5, Android 14, debug build; recorded in [gate-records](../../docs/plugins/gate-records.md)); the recursive toggle, Load more paging and the eight decoded previews are not stated there: OWED |
| Photos: Folders panel Scan | macOS | PASSED 2026-11-09 (recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Photos: Folders panel Scan | Windows | PASSED 2026-11-09 (recorded in [gate-records](../../docs/plugins/gate-records.md)) |
| Photos: Folders panel Scan | Linux | OWED |
| Photos: Folders panel Release (token forgotten, Scan disabled) | iPhone | PASSED 2026-11-09 (iPhone SE 2nd gen, iOS 26.7.1, profile build; recorded in [gate-records](../../docs/plugins/gate-records.md)) for Release; the token being forgotten and Scan disabled are not stated there |
| Photos: Folders panel Release (token forgotten, Scan disabled) | Android device | OWED |
| Photos: Folders panel Cancel during Pick folder and during a large Scan | iPhone | OWED |
| Photos: Folders panel Cancel during Pick folder and during a large Scan | Android device | OWED (gate-records names a Cancel during a load on the Pixel 5, 2026-11-09, without the page or the step) |
| Photos: Folders panel Cancel during Pick folder and during a large Scan | Desktop (macOS, Windows, Linux) | OWED |
| Accessibility: `uiautomator dump`, then tab navigation, 5 relaunches; dump, then rotation, 5 relaunches; control with no dump | OnePlus 9 (LE2115), Android 15 (API 35), 2026-11-11 | PASS (feature/accesskit-bump 6cca0f4d, profile build: 5 of 5 and 5 of 5 alive, every dump returned the page's nodes, crash buffer empty. Baseline on the same phone, main 546d1ec1 profile build: 0 of 5 and 0 of 5, each a SIGABRT with `called Result::unwrap() on an Err value: JavaException`; its no-dump control stayed alive) |
| Accessibility: the same dump-then-navigate and dump-then-rotate legs | Pixel 4a (sunfish), Android 16 (API 36), 2026-11-11 | PASS (feature/accesskit-bump 6cca0f4d, profile build: 5 of 5 and 5 of 5 alive, every dump returned the page's nodes, crash buffer empty. No baseline run on this phone) |
| Accessibility: dump, open the camera permission prompt, dismiss it, navigate | OnePlus 9 (LE2115), Android 15 (API 35), 2026-11-11 | PASS (feature/accesskit-bump 6cca0f4d: one process throughout, crash buffer empty) |
| Accessibility: TalkBack on, swipe gestures, tab activation by double-tap, soft keyboard raised, TalkBack off, navigate, rotate; two on/off cycles | OnePlus 9 (LE2115), Android 15 (API 35), 2026-11-11 | PASS for no abort only (feature/accesskit-bump 6cca0f4d, driven over adb: one process throughout, crash buffer empty, tabs changed under touch exploration). Spoken labels, focus order and typing into a text field under TalkBack are NOT RUN |
| Accessibility: TalkBack by hand (swipe through a page, hear the labels, type into a field) | Android device | OWED |
| Accessibility: VoiceOver on, flick through 10+ elements, double-tap More > URL, back and forward, type two characters into a field, VoiceOver off, change tab | iPhone SE (iPhone12,8), iOS 26.7.1, 2026-11-11 | PASS (feature/accesskit-bump 6cca0f4d, debug build, human-run: no crash, labels read; an automated pass on the same build kept one process throughout and its accessibility dumps carried the page's labels. Not compared against main) |
| Accessibility: `uiautomator dump` attributes after the accesskit bump (static labels stay in `text`) | OnePlus 9 (LE2115), Android 15 (API 35), 2026-11-11 | PASS (fix/android-label-text, profile build: the dump of the Keys page is identical, node for node, to the build before the bump: 23 nodes, same bounds and classes, static labels in `text` with an empty `content-desc`, buttons and tabs in `content-desc`. Without the delegate patch the bumped adapter put every static label in `content-desc`. Dump then navigate and dump then rotate: 5 of 5 and 5 of 5 alive, crash buffer empty. TalkBack by hand NOT RUN) |
| Photos: Folders panel Open stored path / Open missing path (`FolderGrant::entry`), cold relaunch, a vanished folder, Release | OnePlus 9 (LE2115), Android 15 (API 35), 2026-11-11 | PASS (profile build of feature/folder-grant-entry a7cde823 merged with the accesskit bump, driven over adb: with a top-level and a nested PNG the first stored path read `found b-top.png 1288 bytes`, and with only the nested one `found nested.png 3698 bytes`, both equal to the pushed files' sizes; Open missing path read `not found`; after a force-stop and relaunch the panel read `Restored folder. Scan to list it.` and Open stored path found the nested file again with no re-pick, and the same after a device reboot; with the folder renamed away it read `AccessLost`, and `found` again once it was back; after Release it read `No stored path. Scan a folder first.`. One provider only (primary shared storage); duplicate display names NOT RUN) |
| Photos: Folders panel Open stored path / Open missing path, cold relaunch, Release | iPhone SE (iPhone12,8), iOS 26.7.1, 2026-11-11 | PASS (feature/folder-grant-entry f66e02dc, debug build, XCUITest-driven: a file in a nested folder whose name ends in a space read `found <name> 53554 bytes`, the listing's own size; `not found` for the missing path; after a cold relaunch the grant was restored and the file found with no re-pick; after Release `No stored path. Scan a folder first.`. The size was not checked against an independent source, and `AccessLost` is not reachable from the panel) |
| Photos: Folders panel Open stored path / Open missing path, quit and relaunch, Release | macOS (MacBook, Apple M4), 2026-11-11 | PASS (feature/folder-grant-entry f66e02dc, debug build, human-run with one nested image: every step passed, the stored path was found after the relaunch with no re-pick, and after Release the panel read `No stored path`. The status strings and the byte count were not recorded) |
| A11y: heading, labelled image, merged cell, tappable tile (counter), unmerged group, hidden text announce as their captions say | TalkBack (Android device) | PARTIAL: the accessibility tree dump (`uiautomator`) on a Pixel 4a (Android 16) and a OnePlus 9 (Android 15), `7dc3a780` and `bc46fc9b`, 2026-11-12, has one node per fixture (heading, `ImageView` "Sample gradient", one merged node "Battery" / "80 percent", `Button` "Increment tile", the group and both buttons) and no node for the hidden text; a screen tap on the tile raises the counter. NOT RUN: TalkBack speech, the hint, and activating the tile through the accessibility action |
| A11y: heading, labelled image, merged cell, tappable tile (counter), unmerged group, hidden text announce as their captions say | VoiceOver (iPhone) | PARTIAL (iPhone 13 mini, iOS 27.2, `f36a8cbd`, 2026-11-12, XCUITest accessibility snapshot): one element per fixture: the heading text, an `Image` "Sample gradient", one element "Battery" with value "80 percent" and no child for the drawn box, a `Button` "Increment tile" whose accessibility tap raises the counter by one, the group "Two actions" with the buttons "One" and "Two" as its children, and no element for the hidden text. NOT RUN: VoiceOver speech, the header trait and the hint (the snapshot shows neither) |
| A11y adjustable: each fixture steps and speaks its caption | TalkBack (Android device) | OWED for stepping and speech (not run: adb-injected touches do not reach TalkBack on Android 15, so it needs a person). Tree dump only, 2026-11-29, OnePlus 9 (LE2115), Android 15, debug build, TalkBack off: Brightness, Exposure, Hue, Shadows, Midtones, Highlights, the Material discrete slider, both range thumbs and the disabled slider are each an `android.widget.SeekBar`; the disabled one reports not enabled; fixtures scrolled off-screen report empty bounds |
| A11y adjustable: each fixture steps and speaks its caption | VoiceOver (iPhone and iPad) | OWED |
| A11y adjustable: each fixture steps and speaks its caption (on macOS VoiceOver speaks the percent of the range instead of the value text, for Exposure, Hue, the tone curve and the Material discrete slider) | VoiceOver (macOS 27.2.1, Apple M4), 2026-11-29 | PASS for stepping (debug build; VoiceOver on, driven by synthetic keys, speech read from its caption panel, nobody listened): every fixture moves one step per command in both directions, repeats all count, the disabled slider does not move. Speech is the percent of the range for the four text-valued fixtures. Not covered: the Battery and Volume groups speak without their value text |
| A11y activation: accessibility activation of "Arrow up" sends the key (Key sends rises, Hints shown does not); a finger tap only shows the hint; "Plain tile" records the platform fallback | TalkBack (Android device) | PASS for the action path (OnePlus 9 LE2115, Android 15, TalkBack 17.1, debug build, 2026-11-30). TalkBack was running and each node was activated with the Click action an accessibility service dispatches, sent from a shell-side `UiAutomation` driver: three Clicks on "Arrow up" gave `Key sends: 3 · Hints shown: 0 · Last: activation`; one finger tap then gave `Hints shown: 1 · Last: tap` with sends unchanged; a Click on "Plain tile" (which advertises none) gave `Plain tile taps: 1`. TalkBack said "Arrow up. Button" and "Plain tile". OWED: the same with TalkBack gestures by hand (injected touches do not reach TalkBack on Android 15) |
| A11y activation: accessibility activation of "Arrow up" sends the key (Key sends rises, Hints shown does not); a finger tap only shows the hint; "Plain tile" records the platform fallback | VoiceOver (iPhone) | PASS for activation (iPhone 13 mini, iOS 27.2, 2026-11-30, scripted through the UI test driver, nobody listening): activating "Arrow up" raised `Key sends` only. OWED: speech, Voice Control, Switch Control |
| A11y activation: accessibility activation of "Arrow up" sends the key (Key sends rises, Hints shown does not); a finger tap only shows the hint; "Plain tile" records the platform fallback | VoiceOver (macOS) | PASS (macOS 27.2.1, 2026-11-30, scripted, nobody listening): VO-Space and the Press action on "Arrow up" raised `Key sends` only; a mouse click raised `Hints shown` only; "Plain tile" has an empty action list and VO-Space still taps it. OWED: speech |
| A11y custom actions: "Letter E" lists "Send É" and "Send È"; invoking each sets `Last key` to that letter; the plain activation sets `E` | TalkBack (Android device) | PASS for the action path (OnePlus 9 LE2115, Android 15, TalkBack 17.1, debug build of `e77a9779a`, 2026-11-30). The node's action list carries "Send É" and "Send È" beside Click; with TalkBack running, each was invoked from a shell-side `UiAutomation` driver: "Send È" gave `Last key: È`, "Send É" gave `É`, Click gave `E`, and an action id the node never published was refused. TalkBack said "Letter E. Button", then "Double-tap to activate. Actions available, use Tap with 3 fingers to view". OWED: picking an action from TalkBack's own Actions menu by hand (injected touches do not reach TalkBack on Android 15) |
| A11y custom actions: "Letter E" lists "Send É" and "Send È"; invoking each sets `Last key` to that letter; the plain activation sets `E` | VoiceOver (iPhone) | Custom actions are not exposed on iOS (see LIMITATIONS). The plain activation gave `Last key: E` (iPhone 13 mini, iOS 27.2, 2026-11-30, scripted, nobody listening). OWED: a listen to the Actions rotor |
| A11y custom actions: "Letter E" lists "Send É" and "Send È"; invoking each sets `Last key` to that letter; the plain activation sets `E` | VoiceOver (macOS) | Custom actions are not exposed on macOS (see LIMITATIONS): the node's action list is Press alone, and Press gave `Last key: E` (macOS 27.2.1, 2026-11-30, scripted). OWED: VO-Space on this key |
| A11y selectable text: Copy and Select all are offered as actions and work | TalkBack (Android device) | PASS for the action path (OnePlus 9 LE2115, Android 15, TalkBack 17.1, debug build of `e77a9779a`, 2026-11-30, actions invoked from a shell-side `UiAutomation` driver with TalkBack running). The text offers "Select all"; once everything is selected it offers "Copy" instead; Copy made TalkBack say "Text copied", and Paste into Forms field A produced the same sentence. On the Forms fields Paste, Select all, Copy and Cut each worked the same way, and Paste on an unfocused field focuses it and raises the keyboard. Seen once: TalkBack's focus left the text for an app-bar button after Select all. OWED: the same from TalkBack's Actions menu by hand |
| A11y selectable text: Copy and Select all are offered as actions and work | VoiceOver (iPhone) | OWED |
| Forms: field D at the bottom of the page; content shifts clear of the open keyboard | Android device | PASS (Pixel 4a, Android 16, `ae10e573`, 2026-11-12): scrolled to the end and tapped, D and its caption sit above the keyboard with the caret showing, the content moves up, a drag with the keyboard up scrolls the page and keeps the keyboard, and dismissing returns the layout. Before the keyboard edge and the caret reveal this row failed (`bc46fc9b`) |
| Forms: field D at the bottom of the page; content shifts clear of the open keyboard | iPhone | PASS (iPhone 13 mini, iOS 27.2, `26a3dfb7`, 2026-11-12, XCUITest): scrolled to the end and tapped, D ends 89 pt above the keyboard with the tab bar directly above the keyboard; the content moves up; text typed in D appears. On that build keys typed after a scroll drag did not reach the field; on the re-run at `1799e148` an upward drag keeps the keyboard and the next character appends, and a downward drag dismisses the keyboard. Before the keyboard edge and the caret reveal this row failed (`f36a8cbd`) |
| Forms: password field C (obscured, password-classified; keyboard type and autofill behaviour) | Android device | PASS for accessibility (Pixel 4a, Android 16, `ae10e573`, 2026-11-12): with three characters typed on the on-screen keyboard the node reports three bullets, `password="true"` and the name "Field C"; the typed text is nowhere in the dump. Keyboard type and autofill not inspected |
| Forms: password field C (obscured, password-classified; keyboard type and autofill behaviour) | iPhone | PASS for accessibility (iPhone 13 mini, iOS 27.2, `26a3dfb7`, 2026-11-12, XCUITest): with `pw1` typed the full-screen text-input view reports no value, the typed text is nowhere in the snapshot and the field shows three bullets; Dictate is disabled and the keyboard is left out of screenshots. On `7b299d189` (2026-11-28) focus moved from A (holding `hel`) to C with the keyboard up: the system keyboard replaces the third-party one, its prediction bar holds only the Passwords key, and three keys tapped leave C holding three bullets with the typed letters nowhere in the snapshot |
| Forms: focus moves from field A to field B by tap, and by the keyboard's Return or Next key (Return only counts a press) | Android device | PARTIAL (Pixel 4a, Android 16, `bc46fc9b`, 2026-11-12): by tap only; Return not run |
| Forms: focus moves from field A to field B by tap, and by the keyboard's Return or Next key (Return only counts a press) | iPhone | PASS (iPhone 13 mini, iOS 27.2, `7b299d189`, 2026-11-28, XCUITest): by tap, B holds only the one character typed in B and A keeps its text; the keyboard's Done key on A raises `Return presses` to 1, inserts nothing, and focus and the keyboard stay on A |
| Forms: Push full-width route to depth 3, then the back edge swipe from the screen's left edge pops one level per swipe | Android device | PASS (Pixel 4a, Android 16, `bc46fc9b`, 2026-11-12): back key and back gesture each pop one level from depth 3; the root leaves to the launcher |
| Forms: Push full-width route to depth 3, then the back edge swipe from the screen's left edge pops one level per swipe | iPhone | PASS (iPhone 13 mini, iOS 27.2, `f36a8cbd`, 2026-11-12, XCUITest, synthetic drags): two edge drags from x = 3 and x = 1 take depth 3 to 1; not run by hand |
| Forms: soft-keyboard typing with the per-frame sync gate on (the default) | Android device | PASS (Pixel 5, Android 14, `7b299d189`, profile build, 2026-11-28, on-screen keyboard keys tapped one by one): `hello world teh ` typed in A, four backspaces, a move to B and `second`, back to A and one key, then a tap inside `hello` and one key; every key landed where the caret was and the status line followed each focus move |
| Forms: paste from a URI-backed clip (no direct text) through the selection toolbar | Android device | PASS (Pixel 5, Android 14, `7b299d189`, profile build, 2026-11-28; the clip came from a helper app's content provider serving a text payload): the paste landed when the provider answered at once and after 1.5 s, and was dropped after 3 s with the logcat warning `clipboard read answered too late; dropping the paste` and nothing shown in the app. NOT RUN: a photo, a file and a contact copied from other apps |
| Forms: programmatic focus (the Focus field button), and keyboard dismissal by a downward drag | iPhone | PASS (iPhone 13 mini, iOS 27.2, `7b299d189`, 2026-11-28, XCUITest): the button raises the keyboard on the search field, scrolls it into view and a typed character reaches it; after a drag dismissal the keyboard is still down 4 s later, a tap on A brings it back, also after a tap on plain text first; a tap inside the focused A and then a drag dismissal leaves it down 5 s later. NOT RUN: a focus move by the Return key with no touch, and a hosted native control beside the field |
| Forms: Edit value reveals a centred, empty, focused field with the stored value as its placeholder and the caret at the centre, through it; the orange-placeholder field hides its placeholder on focus | Android device | PASS (Pixel 4a, Android 16, AOSP keyboard, debug build of `9e6144800`, 2026-12-02, driven over adb): Edit value opens a focused field with the signed decimal pad and `+0.50` in the placeholder colour, centred, with the caret blinking; one digit removes the placeholder at once and deleting it brings it back; `1.5` and Return store `+1.50`, hide the field, and the next open shows `+1.50`. Field A keeps its placeholder while focused and empty and loses it with the first composing letter, before any commit. The orange field shows its placeholder unfocused and none once focused. The expanded search field shows its placeholder while focused and empty. The caret sits on the field's centre line, through the middle of the placeholder, and covers the decimal point while lit (`+0|50`). Seen as well: a focused field that was already visible scrolls down to just above the bottom bar on focus and on its first edit, also on N2 outside this section; not compared with an earlier build |
| Forms: Edit value reveals a centred, empty, focused field with the stored value as its placeholder and the caret at the centre, through it; the orange-placeholder field hides its placeholder on focus | iPhone | PASS (iPhone 13 mini, iOS 27.2, third-party keyboard, debug build of `317730e42`, 2026-12-02): Edit value opens a focused field, empty, with `+0.50` in the placeholder colour, centred, and the caret blinking; the keyboard comes up on its numbers-and-punctuation layer. One digit removes the placeholder and deleting it brings it back; `1.5` and the keyboard's Done key store `+1.50`, hide the field, and the next open shows `+1.50`. The orange field shows its placeholder unfocused and none once focused. The expanded search field shows its placeholder while focused and empty. The caret is on the field's centre line, through the placeholder, and covers the decimal point while lit, where a native centred field also puts its caret. Seen as well: the first typed character scrolls the already visible field down to just above the tab bar. Not run: a composing keyboard |
| Forms: Numeric entry fields N1 to N8 raise their keyboard layouts; N1 is end-aligned and N2 centred; N8 switches layout while focused | Android device | PASS (Pixel 4a, Android 16, AOSP LatinIME, debug builds of `9d10a9a4b` and `5587960d4`, 2026-12-01, scripted over adb). Input types: A `0x1`, C `0x80081`, N1 `0x2002`, N2 `0x3002`, N3 `0x2`, N4 `0x3`, N5 `0x21`, N6 `0x11`, N7 `0x12`. Typing, the action key, swapping keypads between fields, the N8 toggle (focus and text kept), secure entry (bullets, no plaintext in the tree), Back, and end and centre alignment with overflow scrolling all behave. The first walk lost 3 to 7 of 30 number-pad digits (this keyboard sends them as key events); after the fix four runs of 30 kept 30, and 30 injected key events were not doubled. LatinIME shows one number pad for N1 to N3. NOT RUN: Gboard, a composing-script keyboard, the web leg. Seen and filed: no underline under a composing word. |
| Forms: Numeric entry fields N1 to N8 raise their keyboard layouts; N1 is end-aligned and N2 centred; N8 switches layout while focused | iPhone | PASS (iPhone 13 mini (iPhone14,4), iOS 27.2, Xcode 27.2, debug build of `9d10a9a4b`, 2026-12-02, XCUITest-driven with no person at the phone). Keyboards: N1 decimal pad (separator `.`, no letters, no Return), N2 numbers and punctuation with `-` and an action key, N3 number pad, N4 phone pad with `+*#`, N5 `@` and `.` on the main layer, N6 `.`, `/` and `.com`, N7 number pad with Dictate disabled and bullets. The Done bar shows on N1, N3, N4 and N7 and not on A, N2, N5 or N6; Done on N1 raises Return presses by one, inserts nothing and keeps the keyboard and focus, as Return on A does. Typed values are exact (N1 `12.5`, N2 `-0.75`, N5 `a@b.co`, no auto-capital, no autocorrect bubble). Moving A, N1, A, C, N7 changes the keyboard each time with no text lost or carried over; the N8 toggle keeps text, caret and focus in both directions; C and N7 show no prediction bar and only bullets; a dismissed keyboard stays down and a tap on N1 brings the decimal pad back; N1 is end-aligned and N2 centred, overflow scrolls with the caret visible, a tap places the caret under it and the edit menu opens just below the field. NOT OBSERVED: the keyboard change itself and any flicker (screenshots only). NOT RUN: a Japanese keyboard (none installed), the web leg. Seen: the page's status line repeats N7's value in plain text (the fixture, not the field); after C or N7 has had focus, later text fields come up on the system keyboard, A and N5 with a Passwords bar, and this was not compared with an earlier build. |
| Sheet: the resting sheet resists at both ends, never closes under the floor, flings by projection, animates to a detent, lands at once under Reduce Motion, and keeps its height when the detent set changes mid-drag | Android device | PASS for the scripted behaviours (Pixel 4a, Android 16, debug build of `155d73261`, 2026-12-01, injected pointers, screen recordings at about 16 ms per frame). Resistance at the top and at the floor measured 0.50 of the finger's travel; five hard downward flings never went below Low; a grab mid-settle held with no snap and then tracked 1:1; Reduce Motion landed in one frame; a detent swap during a held drag never moved the sheet; Low / Mid / Full buttons, the idle-clock check, rotation during a drag, and the handle's value with Increment and Decrement behaved. Projected release: fast flicks reach Full and Low, but a short flick reaches Mid only between roughly 430 and 600 dp/s, and 300 dp at 500 dp/s lands on Full, so the projection default is for the owner to judge. The drag starts with a one-frame jump of the touch slop. Feel NOT JUDGED. The phone rebooted once mid-run for an unknown reason; steps 2 to 5 were repeated afterwards with the same results. |
| Sheet: resistance, fling distance and settle judged by hand (manual checks 2 and 5 decide the tuning) | iPhone and Android device | OWED |
| Android panic hook: a Rust panic reaches logcat before the abort | Android device | PASS (Pixel 5, Android 14, 2026-11-28, a release build of `7b299d189` with a scratch `panic!` in the A11y tile's tap handler, not committed): one line at error priority under the `frust` tag, `frust: panic at src/pages/accessibility.rs:113:13 on thread '<unnamed>':` followed by the message, then `Fatal signal 6 (SIGABRT)` |
| Video: an https `.webm` and an https `.mkv` source | iPhone and macOS | Both fail to open (iPhone 13 mini, iOS 27.2, and a Mac, macOS 27.2.1; `7b299d189`, 2026-11-28, a scratch build with the two URL sources pointed at the files): `State: Error`, `unsupported video source: apple video backend: Cannot Open, domain AVFoundationErrorDomain, code -11828` (`video-mkv-webm-apple-unsupported`) |
| Photos: Changes panel Check fetches inserted and updated ids by id (file name, MIME type or `not visible`, milliseconds, count) | Android device | PASS (Pixel 4a, Android 16, `7dc3a780`, 2026-11-12): two pushed PNGs give `Delta: +2 ~0 -0`, 2 ids fetched in 9 ms, each row with its file name and `image/png` |
| Photos: Changes panel Check fetches inserted and updated ids by id | iPhone | PASS (iPhone 13 mini, iOS 27.2, `f36a8cbd`, 2026-11-12, XCUITest, library of 6,156): a new photo gives `Delta: +1 ~0 -0` and one id fetched in 67 ms as `IMG_7875.HEIC | image/heic`; an edit gives `+0 ~1 -0`, fetched in 27 ms; a delete gives `-1` |
| Photos: Changes panel Time full listing (asset count, milliseconds) beside the by-id time | Android device | PASS (Pixel 4a, Android 16, `7dc3a780`, 2026-11-12): 7 assets with details in 19 ms |
| Photos: Changes panel Time full listing (asset count, milliseconds) beside the by-id time | iPhone | PASS (iPhone 13 mini, iOS 27.2, `f36a8cbd`, 2026-11-12, XCUITest): 6,157 assets with details in 40,580 ms |
| Photos: Folders panel Sniff stored path shows the first 16 bytes as hex | Android device | PASS (Pixel 4a, Android 16, `7dc3a780`, 2026-11-12): the 16 bytes are the PNG signature and the start of `IHDR` |
| Photos: Folders panel Sniff stored path shows the first 16 bytes as hex | iPhone | NOT RUN (not requested on this pass) |
| Photos: Folders panel Open stored path (16-byte limit) shows the TooLarge limit and size | Android device | PASS (Pixel 4a, Android 16, `7dc3a780`, 2026-11-12): `too large: limit 16 bytes, size 67365 bytes` |
| Photos: Folders panel Open stored path (16-byte limit) shows the TooLarge limit and size | iPhone | NOT RUN (not requested on this pass) |
| Sign-in: custom-scheme session completes | OnePlus 9 (Android 15, Chrome 159), 2026-11-27 | PASS (through Auth Tab: the host logs "launching in Auth Tab" and result code -1; the status line shows the callback URL with its query; the redirect is not also delivered as a deep link) |
| Sign-in: the user dismisses the browser | OnePlus 9 (Android 15, Chrome 159), 2026-11-27 | PASS (Back on the tab: `Ok(Cancelled)` once) |
| Sign-in: cancel from the app while the browser is up ("Cancel in 5 s") | OnePlus 9 (Android 15, Chrome 159), 2026-11-27 | PASS (`Ok(Cancelled)`, cancel called at 5.0 s; the tab stays open until dismissed; a following Callback session completes) |
| Sign-in: leave the app mid-session and return | OnePlus 9 (Android 15, Chrome 159), 2026-11-27 | PASS (Home, then reopen: the tab is still on top and nothing resolves; closing it gives `Ok(Cancelled)` once) |
| Sign-in: https-callback request ("Https callback", a domain the app is not associated with) | OnePlus 9 (Android 15, Chrome 159), 2026-11-27 | PASS as a probe only (the request is accepted and an Auth Tab opens; closing it gives `Ok(Cancelled)`). NOT RUN: a redirect to the https callback, completing or failing verification; it needs a test domain |
| Deep link: custom-scheme link with query and fragment, app not running | OnePlus 9 (Android 15, Chrome 159), 2026-11-27 | PASS (`adb shell am start -a android.intent.action.VIEW -d`; the "latest deep link" readout shows the whole URL, fragment included) |
| Deep link: the same link, app in the background | OnePlus 9 (Android 15, Chrome 159), 2026-11-27 | PASS (readout shows the whole URL) |
| App Links: an https link opens the app and `pm get-app-links` reports the domain verified | Android device | NOT RUN (needs a test domain serving `assetlinks.json`) |
| Scaffold: `frust create --deeplink-https-host example.com` builds a debug APK | Linux host, 2026-11-27 | PASS (the merged manifest carries the `autoVerify` filter for `https` and the host) |
| Auth: custom-scheme sign-in completes (Callback) | iPhone 13 mini (iPhone14,4), iOS 27.2, 2026-11-27 | PASS (`c5937618c`, gate pages served from frust.dev: the consent alert, then the session sheet, then `Ok(Callback("frustplay://auth/callback?code=x&state=gate"))`; iOS 27.2 is above 17.4, so the Callback initializer path is the one taken) |
| Auth: the user dismissing the sheet reports Cancelled once (Cancel test) | iPhone 13 mini, iOS 27.2, 2026-11-27 | PASS (closing the sheet with its own close button gives `Ok(Cancelled)`) |
| Auth: cancel from the app while the sheet is up (Cancel in 5 s), then a new session at once | iPhone 13 mini, iOS 27.2, 2026-11-27 | PASS (the sheet is dismissed about 5 s in, the status reads `Ok(Cancelled), cancel called at 5.0 s`, and a Callback started right after completes with no platform error; Busy still answers `Err(Busy)` while a session is up) |
| Auth: leaving the app mid-session and returning | iPhone 13 mini, iOS 27.2, 2026-11-27 | PASS (Home with the sheet up, then back: the sheet is still presented and the status is unchanged, so the session is still pending as documented; closing the sheet then gives `Ok(Cancelled)`) |
| Auth: https-callback sign-in completes and keeps its query | iPhone 13 mini, iOS 27.2 | NOT RUN (no test domain) |
| Auth: https-callback request for a domain the app is not associated with (Https callback) | iPhone 13 mini, iOS 27.2, 2026-11-27 | OBSERVED (no consent alert and no sheet appear; the status reads `Https callback -> Ok(Cancelled)` within 2 s of the press, with no platform error and nothing in the app log. The system's refusal is reported as a cancel) |
| Auth: custom-scheme link with query and fragment while the app is not running | iPhone 13 mini, iOS 27.2, 2026-11-27 | PASS (opened with `devicectl ... --payload-url`, not from Notes: 'latest deep link' reads `frustplay://auth/callback?cold=1&y=two#frag` whole) |
| Auth: the same link while the app is in the background | iPhone 13 mini, iOS 27.2, 2026-11-27 | PASS (opened with `devicectl ... --payload-url`: 'latest deep link' reads `frustplay://auth/callback?x=1&y=two#frag` whole) |
| Auth: universal link opened from another app, app not running and in the background | iPhone 13 mini, iOS 27.2 | NOT RUN (no test domain) |
| Auth: `frust build ios` of a fresh `frust create --deeplink-https-host example.com` project | macOS 27.2.1 (Apple M4), Xcode 27, 2026-11-26 | PASS to the signing step (run at `19e6ecc42`, not repeated: `Runner.entitlements` has the `applinks:` and `webcredentials:` entries and all three configurations set `CODE_SIGN_ENTITLEMENTS`; `--no-codesign` builds; the signed build stops at provisioning because the example bundle id has no profile with the Associated Domains capability) |
| Auth: `cargo test -p frust-auth-session`, then Callback / Cancel test / Cancel in 5 s / Callback right after in the host playground | macOS 27.2.1 (Apple M4), 2026-11-27 | PASS (`c5937618c`: 82 tests pass; the consent alert, then a session window of the default browser; `Ok(Callback("frustplay://auth/callback?code=x&state=gate"))`; closing the window gives `Ok(Cancelled)`; Cancel in 5 s closes the window and reads `Ok(Cancelled), cancel called at 5.0 s`; the Callback right after completes. The alert names the app `(null)` because the bare cargo binary has no bundle name. Https callback behaves as on the iPhone: `Ok(Cancelled)` at once, no alert, no window) |

### Drag gate notes

- **Android injection**: `adb shell input motionevent DOWN x y`, hold ≥ 0.9 s, `MOVE` steps, `UP`; `input draganddrop` needs ≥ 15 s so the 500 ms long-press arms before the slop is crossed; the Done column is off-screen at 1080 px (known layout limit).
- **Linux**: the playground runs on the host and presents on the container desktop, so dropped files must exist on the HOST filesystem; a drop aimed at a reorder row rather than its 8 px gap cancels by design.
- **winit 0.30 on X11**: silently discards a whole drop whose uri-list contains a path that does not canonicalize on the app's filesystem while still answering XdndStatus/XdndFinished accepted — the app sees no event at all.
- **macOS synthetic input**: a release posted by a second CGEvent process right after a window capture or an app switch was ignored once, while the same drags driven from one process landed; Finder drags stopped initiating after an Escape-cancelled drag. Rig quirks, not app behaviour.

iOS legs (Phase A touch-ABI gate, build at `8a263d79`). The Simulator legs were
driven by `idb` with screenshots. Pinch could not run there: Xcode 27 ships no
Simulator app for Option-drag, and `idb` injects one contact only.

| Leg | iPhone SE | Simulator |
|-----|-----------|-----------|
| Platform: tap "Bump params" | PASS | PASS (count 0 to 1) |
| Platform: one-finger page scroll | PASS | PASS |
| Keys: tap the zone, keyboard focus | PASS (typing registered) | PASS (`active=1`; `idb` text did not register) |
| Graph: tap a node selects and highlights it | PASS | PASS (`selected: N0`) |
| Graph: one-finger drag on empty space pans | PASS | PASS (offset moved by the drag) |
| Graph: vertical drag starting on a node | PASS (no anomaly reported) | No pan, by design: the canvas handles the press, so the child owns the gesture (same at `5c078079`, after the veto fix) |
| Graph: two-finger pinch zooms about the fingers; lifting one keeps panning | PASS | NOT RUN |
| Graph: Fit reframes the whole graph | PASS | PASS |

Android legs, Pixel 5 (redfin), Android 14. The first legs below ran at build
`8a263d79`; the node-first pinch leg, exercising the live
multi-contact veto fix, ran at build `2e084ef5`.

| Leg | Pixel 5 |
|-----|---------|
| Gradle/Kotlin build + install | PASS |
| Deep link to Graph | PASS |
| Fit reframes the graph | PASS |
| Graph: tap a node selects and highlights it | PASS |
| Graph: one-finger drag on empty space pans, page does not scroll | PASS |
| Graph: vertical drag starting on a node: selects, no pan by design, page does not scroll | PASS |
| Graph: two-finger pinch zooms about the fingers and a two-finger drag pans | PASS (human-run) |
| Graph: pinch with the first finger on a node, after the veto fix (build `2e084ef5`) | PASS (human-run, no page scroll) |

On a phone-width viewport the Graph page opens at 1.0x over an empty corner of
the 1400x1000 content, so press Fit first.

Multi-contact veto re-check (pinch survives the page scroll), iPhone SE, iOS 26.7,
2026-10-02, build `f47a9828`, human-run. The Graph page overflows the SE screen,
so the page body scrolls vertically. `pinch_detector` has no consumer in
playground, so only `pan_zoom`'s half of the fix runs on a device here.

| Leg | Result |
|-----|--------|
| A: pinch starting with one finger on a node, both fingers travelling vertically, zooms throughout and the page does not scroll | PASS |
| B: the same pinch starting on empty canvas | PASS |
| C: one finger on a node, vertical drag, scrolls the page | PASS |
| D: right after a pinch ends, leg C scrolls the page again | PASS |
| E: button tap, page scroll, Keys focus at this build | PASS |
