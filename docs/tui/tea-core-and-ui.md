# TEA Core, Render Layer and Runner

The pure TEA engine, the render-only `ui` layer, the terminal-owning runner, and the dependency and
layering rules that bind them.

Owning crates: `frust-tui`

Read when: changing `AppState`, `update()`, a view, mouse regions, the key routing in `runner`, or
the crates the workbench depends on.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `engine` | Pure TEA core: `AppState` model, `Message` enum, `update()` pure transition returning `Outcome`/`Effect`; terminal-free and unit-testable without a TTY. `engine::logstyle` classifies each log line once at push into per-line metadata (level, source, panic-fold role) consumed only by rendering. `SessionView` (`visible_indices`/`bottom_pos`) owns the visible-sequence/scroll-anchor math, computed once and consumed as-is by both scroll input and rendering. `engine::devtools` holds each session's DevTools view-model (`DevtoolsState`: five-phase connection, active tab, per-tab sub-state) as plain data + pure transitions mirroring what the bridges below report. `engine::dap_settings` holds the DAP settings dialog's model — focus walk, port validation, IDE selector, auto-start/auto-configure decision — as plain data loaded once at startup (not created/dropped with the dialog, unlike the run-config modal), so the preferences it holds back both the startup auto-start check and every app-launch's and `DapListening` report's auto-configure check whether or not the dialog is ever opened. `engine::build_launcher` holds the build-target picker's model (`ArtifactKind`): Android/iOS artifacts plus, on desktop, exactly the host's own bundle target (`DesktopBundleTarget::host()` — never a foreign-OS choice) |
| `ui` | Render-only layer: paints `AppState` into `ratatui` frames and registers this frame's clickable/hoverable regions; never mutates engine state. `ui::views::sessions` renders the log pane from the engine's `SessionView` visible-sequence rather than re-deriving line membership. `ui::anim` holds pure animation primitives (braille spinner, shimmer sweep, hot-patch flash fade/blend) themed via `Theme`. `ui::views::devtools` renders the DevTools chrome: the four-tab strip and its five connection-state screens (workbook §B12). `ui::views::mcp` renders the MCP panel: server status, the connected-client list, and a start/stop action (workbook §B13). `ui::views::dap_settings` renders the DAP settings dialog: server status/toggle, port field, auto-start/auto-configure checkboxes, IDE selector, and the last generate-config result |
| `runner` | Terminal lifecycle owner: `run()` first refuses a non-interactive terminal (stdin and stdout must both be TTYs) with a clean error, then owns raw-mode/panic-hook setup and the async event loop translating raw input into `Message`s and enacting `Effect`s; also owns the hot sessions (`HotSessions`, one worker thread per hot session — see the Watch paragraph below) |
| `lib.rs` | Public entry point (`run()`), reached only through `frust-cli` — no standalone binary |

## Layer Dependencies

`frust-drive` supplies process running/streaming, device discovery, the doctor report, the
Android/iOS build/run pipelines, and the plugin registry (see
[CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)). `frust-mcp` and `frust-dap` are TUI's second and
third tooling-crate dependencies: `frust-mcp`'s `SessionBackend` trait and `serve_embedded` entry
point are what the embedded MCP server (below) is built from, and `frust-dap`'s `serve_embedded` is
the DAP server's direct counterpart, driven over that same `SessionBackend` implementation — two
tooling-to-tooling crossings, not framework ones, sanctioned by
[ARCHITECTURE.md](../ARCHITECTURE.md)'s Cross-Unit Layer Dependencies. `ratatui` renders the
terminal UI, `crossterm` reads raw input and mouse events (terminal mouse modes are unchanged by
anything below), and `ansi-to-tui` renders ANSI-coded log output. `arboard` (workspace pin `=3.6.1`,
owned by the PLUGINS unit — see [PLUGINS_DEVELOPMENT.md](../PLUGINS_DEVELOPMENT.md)) is
`crate::clipboard`'s system-clipboard backend, held as a per-write instance rather than a long-lived
handle; `notify` (workspace-pinned) backs `supervise::watch`'s filesystem watcher, the same pin
`frust-cli`'s own `--watch` loop uses. `tokio` and `futures-util` drive the async event loop,
channels, and stream combinators (`tokio`'s `net` feature is enabled for both embedded servers' own
loopback listeners); `tokio-util` supplies the `CancellationToken` each server shuts down on;
`toml_edit` gives format-preserving persistence for the recent-projects store and the `[dap]`
preferences table; `anyhow`/`thiserror` cover error handling.

Internally, TUI enforces a strict TEA layering as a hard contract rather than convention: `engine`
is pure and terminal-free; `ui` only renders and registers mouse regions and never mutates state;
`runner` is the sole place raw events become `Message`s and `Effect`s get enacted. `update()` pushes
all impure work — I/O, spawning, clipboard access — out to the runner as `Effect`s rather than
performing it inline. The one deliberate exception: a `Message::Mcp` (an embedded MCP server's
question, carrying its own reply channel) is intercepted by `runner` **before** it reaches
`update()` and served directly against the live `Supervisor` — `update()`'s own `Mcp` arm is a
documented no-op, since answering needs supervisor/launch-record state the pure core cannot reach.
The TUI's `Theme` is its own brand palette, entirely independent of the framework's `frust-theme`
(see [WIDGETS_ARCHITECTURE.md](../WIDGETS_ARCHITECTURE.md)) — TUI paints itself, not a Frust app.
`Theme` also carries the host key-glyph choice (macOS `⌘`/`⌥` versus spelled-out `^X`/`Alt+x`
chords) as a plain field rather than an engine-side global, so `ui` reads it from the theme in hand
and `engine` stays free of host-specific state; the snapshot test harness forces the macOS spelling
so fixtures stay host-independent.

## Data Flow

- Terminal input (`crossterm`) becomes a `Message`; `engine::update` runs a pure state transition
  returning `Outcome`/`Effect`; the runner enacts `Effect`s (launch/kill session, clipboard, ad-hoc
  build/clean) and `ui::render` repaints, re-registering mouse regions for the next input event.

## Key Types

| Type | Purpose |
|------|---------|
| `AppState` / `Message` / `Outcome` / `Effect` | The TEA model, message vocabulary, and `update()`'s return type separating pure state mutation from side effects |
| `Engine` | Owns `AppState` plus the channel every async producer sends `Message`s into; the sole mutation entry point |
| `ActiveModal` | Exhaustively-matched enum selecting which modal/overlay is on top, shared by render dispatch and key routing so an unhandled new variant fails to compile. `QuitConfirm` shares CleanConfirm's priority tier, rendering over either top-level screen |
| `MouseCtx` / `RegionId` | Per-frame clickable/hoverable region registry translated into `Message`s on the next input event; `RegionId::LogRow(abs)` is one such region per drawn log row, and the row-carrying `ContextTarget::LogView { row }` lets the context menu know which row (if any) was right-clicked |
| `Theme` / `Palette` | The TUI's own brand palette (independent of `frust-theme`), and the fuzzy command palette whose registry (`engine::palette::commands`) also drives the help overlay. A runner test tripwires registry drift: it translates every single-printable-char hint through the real key-routing path under a state satisfying that entry's gate and asserts the resulting message matches the registry's own (documented exceptions: multi-key hints, the session-gated `d` DevTools hint (unclaimed with no active session), and `y`, each asserted separately). The help overlay renders key-less (mouse/palette-only) entries with a '—' hint and a legend row explaining it |
