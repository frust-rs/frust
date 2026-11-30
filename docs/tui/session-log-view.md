# Session Log View, Clipboard and DevTools Bridges

Follow-tail, line selection, copy affordances, clipboard backends, log classification, build-phase
labels and the DevTools and metrics bridges.

Owning crates: `frust-tui`

Read when: changing the log pane, scrolling, line selection, copying, `engine::logstyle`, phase
labels, or the DevTools data flow.

## Data Flow

- Follow-tail is per-session, never a persisted default: every session starts following its log
  tail; scrolling up disengages follow for that session only; scrolling to bottom or `f` re-engages
  it. No global setting is written to disk. Entering line-selection mode (below) also pauses
  follow-tail, restoring it on exit only when it was on at entry and the cursor is still at the
  tail.

- Log line-selection mode: `v` (`Message::SelectEnter`) enters a per-session mode, anchored at the
  newest visible line, that pauses follow-tail and swaps the runner's whole key namespace to a
  dedicated table — refused silently (no toast) while the session's DevTools pane is in front, since
  that pane owns the whole key namespace itself; the palette's 'Select lines…' row, the mode's other
  entry point, is refused the same way rather than staying reachable over DevTools. Once entered:
  `↑`/`k`/`Shift+↑` and `↓`/`j`/`Shift+↓` move the range cursor one line (`Message::SelectMove`),
  `PageUp`/`PageDown` move it a page (`Message::SelectPage`), `Home`/`End` jump to the ends
  (`Message::SelectHome`/`SelectEnd`), `y` copies and exits the mode (`Message::CopySelection`), and
  `Esc`/`v` exit without copying (`Message::SelectExit`). The mode also ends on its own once every
  selected line has been evicted from the ring — a selection with nothing left to highlight never
  lingers — restoring follow-tail under the same at-the-tail rule as any other exit. Every other key
  is swallowed — a modal- or session-mutating key pressed mid-selection must not fire behind the
  highlight — except the global `Ctrl+Q`/`Alt+m` chords and an already-open menu/modal/search, which
  keep their usual precedence; the mouse wheel still scrolls the view. The engine has no viewport
  height of its own, so the cursor is kept on screen against a fixed row window rather than a real
  scroll extent. Every drawn log row also registers a per-row `RegionId::LogRow(abs)` region firing
  `Message::LogRowClicked(abs)`: the first click after entering the mode anchors the range, a later
  click moves its end — what a click means is decided in `update()`, not by the region itself. `y`
  copies and counts exactly the **visible sequence** between anchor and cursor — level filter,
  search filter, and folded panic blocks applied the same way scrolling sees them, never the raw
  absolute range — as an Info toast ('Copied: 1 line' / 'Copied: N lines'); the status bar's SELECT
  indicator shows that same visible count while the mode is active (degrading by segment below
  roughly 120 columns). Terminal mouse modes are unaffected; `Alt+m` still suspends mouse capture as
  usual.

- Copy affordances: besides selection-mode `y`, a row-carrying `ContextTarget::LogView { row }`
  backs a right-click 'Copy line' entry (`Message::CopyLine(abs)`) that copies one line from the
  redacted store with an Info toast (a preview truncated to 60 characters) or a Warn toast if the
  line has since been evicted from the ring.

- Clipboard backend: `crate::clipboard` picks one of System (OS clipboard via `arboard`), OSC 52
  (DCS-chunked under GNU screen), or Disabled, from the `FRUST_TUI_CLIPBOARD` environment variable
  (`system`/`osc52`/`off`; unset or unrecognised is Auto-detected from SSH/display/TTY signals) —
  read once at startup and held for the run. A `Disabled` backend shows a one-time startup Warn
  toast naming the reason; any write failure shows a 'Copy failed: <reason>' toast via the pure
  `Message::Notify { level, text }`, which the runner turns into a rendered toast without `update()`
  itself performing any I/O. A System write that outlasts a 2s timeout is cancelled rather than
  landing late — the abandoned OS-clipboard attempt checks a shared "still wanted" flag immediately
  before applying and drops its payload once cleared — and falls back to a plain OSC 52 write on the
  calling thread instead. Every OSC 52 write, screen-chunked or not, stays synchronous on that same
  thread (ordered against frame redraws) and caps the raw payload at 100 KB, reporting the
  difference as an Info toast ('Copied (shortened to N KB)') rather than failing or silently
  dropping the rest.

- Build-phase labels: while a session is `Building`/`Installing`, the supervisor's drain path runs
  `supervise::progress` over the streamed lines and emits a `SessionEventKind::Phase`; the engine
  stores the latest label as `current_phase` on the session view and clears it on any state
  transition out of that transient window (the sole clearing point, order-independent). The `ui`
  layer renders it as an animated spinner tab glyph plus a shimmered status label.

- Log styling: `engine::logstyle` classifies each pushed line once (level, source, and Rust
  panic/backtrace fold-block role) into per-line metadata alongside the line store. Rendering
  applies chrome from that metadata (level badges, timestamps, source tags), folds panic backtraces
  into a collapsible group keyed by absolute line index (so folds survive ring eviction), and a
  level filter narrows the visible line sequence — follow-tail tracks the tail of that visible
  sequence, and every scroll step (arrows, PageUp/PageDown, wheel, scrollbar drag) moves through
  that same sequence, with a collapsed panic block counting as one step. Lines already carrying
  their own ANSI color pass through unstyled.

- Perf: session log lines are scanned for `frust-perf` trace output into a per-session sparkline
  panel.

- DevTools: a discovery line captured at `SessionView::push_line` drives `engine::devtools`'s
  five-phase connection through a connect `Effect`; the ring copy of that line is stored with its
  handshake token redacted (`SessionView::push_line_at`), so neither the log view, MCP's `app_logs`
  tool, nor a DAP client's `output` events can read it back out — all three read the same redacted
  store (see [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)). `supervise::DevtoolsBridge`
  performs the token handshake, coalesces frame stats, and serves on-demand widget-tree/props pulls,
  reporting back as `ConnEvent`s the engine mirrors into ring/tab state for `ui::views::devtools` to
  render. `supervise::MetricsBridge` runs in parallel (Android sessions only in v1), feeding the
  System/ Network tabs' rings the same coalesced-batch way. Both bridges are retained for the
  session's full life regardless of whether DevTools is open (see
  [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)).

## Key Types

| Type | Purpose |
|------|---------|
| `PhaseLabel` | A parsed, displayable build/install/launch phase (`supervise::progress`); `None` when the streamed output doesn't match a recognized shape |
| `LogLevel` / `LineMeta` / `LevelFilter` | Per-line log classification (`engine::logstyle`) — level/source/fold-role metadata computed once at push, and the filter narrowing the visible line sequence |
| `DevtoolsState` | Per-session DevTools view-model (`engine::devtools`): five-phase connection (`ConnState`), active tab, and each tab's own sub-state — `PerformanceTab` (frame focus/scrub), `InspectorTab` (tree/selection), `MetricsState`/`SamplingState`/`MetricsIdentity` (System/Network's sampler status and rings) |
