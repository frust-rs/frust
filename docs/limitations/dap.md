# Limitations: Debug adapter

The frust-dap debug adapter and its IDE config generation.

### `dap-no-stepping-v1` — `frust-dap` has no breakpoints, stack, or variable inspection

**Observed**: `frust-dap`'s DAP surface is launch orchestration only —
`initialize`/`launch`/`configurationDone`/`threads`/`disconnect`/`terminate` plus the
`frustRestart`/`frustWidgetTree` custom requests. There is no `setBreakpoints`, `continue`,
`next`/`stepIn`/`stepOut`, `stackTrace`, `scopes`, or `variables` — `threads` answers a single
static thread only so a client's UI has something to show, not because stepping is supported on it.

**Applies to**: every `frust-dap` session, on every platform.

**Why accepted**: stepping is deliberately delegated to native lldb tooling (Xcode's
debugger for iOS, Android Studio/`lldb.sh` for Android, a desktop `lldb`/`gdb` attach) rather than
reimplemented on top of the launch-orchestration engine, which has no breakpoint/stack/variable
model to build one on. `frust-dap` orchestrates build/deploy/launch/logs; a real debugger attaches
to the running process for anything past that.

**Evidence**: `crates/frust-dap/src/adapter/mod.rs`'s `threads`/dispatch surface (no
breakpoint/stack/variable request handling).

### `dap-launch-only-no-attach-v1` — `frust-dap` cannot attach to an already-running app

**Observed**: `frust-dap`'s only entry into a session is its own `launch` request, which calls
`SessionBackend::run_app` on the **host's** shared backend and always starts a brand-new session —
even though that backend is the same one already supervising every app the host's own UI has
launched, `launch` never adopts one of those existing sessions. There is no `attach` request, and no
way to hand a connection an already-running `SessionId` (one the user started by hand, or another
DAP/MCP client started) to debug it in place.

**Applies to**: every `frust-dap` connection; a client must always `launch` a fresh app through it,
never attach to one already running in the host.

**Why accepted**: v1 scope — one app per connection is the whole orchestration-v1 contract, and `attach` needs a session-picker UX this adapter does not have (the
backend exposes `sessions()`, but nothing in the DAP protocol surface here resolves a client's
choice into one).

**Evidence**: `crates/frust-dap/src/adapter/mod.rs`'s request dispatch (no `attach` handling) and
`OrchestrationAdapter::launch` (always calls `backend.run_app`, never reuses an existing
`SessionId`).

### `dap-tcp-unauthenticated-v1` — the embedded DAP server has no authentication beyond the loopback bind

**Observed**: `frust_dap::serve_embedded`'s loopback listener binds `127.0.0.1` only and has no
login, token, or capability check at the DAP protocol layer — any local process that can reach the
port can drive the host workbench's own session world (launch, `frustRestart`, stop) through it,
exactly the same reach a running `frust-tui` gives its embedded MCP server. It **cannot**, however,
choose the build directory: a client's `launch.projectRoot` is always ignored — every session
launches from the workbench's currently open project (read live from the host's backend at launch
time; a client-supplied `projectRoot` is never honored), and an ignored request is echoed back,
sanitized, as a Debug Console note rather than silently dropped. So
the reach is driving sessions against the host's own open project, not running `cargo` — and
therefore arbitrary `build.rs`/proc-macro/`.cargo` runner code — from an attacker-chosen directory.

**Exposure asymmetry with the embedded MCP server**: the reach is the same once connected, but the
*likelihood of a listener existing at all* is not, and this entry would be misleading without
saying so. The MCP server has **no auto-start path** — it binds only when a human toggles it (`M`,
the panel's `s`, or the palette). The DAP server does auto-start: `[dap].auto_start_in_ide` and
`auto_configure_ide` both default **on** (a deliberate product decision), and the
IDE detection they gate on reads inherited environment variables (`TERM_PROGRAM`,
`VSCODE_IPC_HOOK_CLI`, `ZED_TERM`, `TERMINAL_EMULATOR`, `NVIM`, `INSIDE_EMACS`, `HELIX_RUNTIME`) —
which every subshell, `tmux` pane, and nested shell started from an IDE terminal inherits, so a
workbench launched well away from the editor still counts as "inside an IDE". The **first** such
auto-start on an install is therefore gated: instead of binding, it opens the DAP settings dialog
with a one-time notice naming the port, and a listener starts on that run only if the user asks it
to (`[dap].intro_seen` records that the notice was spent, whether or not they acted). Every launch
after that binds silently, as the defaults ask — the acknowledgment is one-time, not per-launch —
and auto-start can be turned off in the same dialog (or `[dap].auto_start_in_ide = false` in
`~/.config/frust/tui.toml`). With `auto_configure_ide` on, the detected IDE's DAP launch config is
also written automatically — on every app launch (one write per distinct project root) and, on a
fresh bind, for the active session's project — but only in `WriteMode::IfAbsent`: a file that
already carries the frust entry is left untouched, never rewritten (a toast names the file when the
retained entry's port has gone stale — see `dap-ide-config-normalizes-launchjson` below). Only the
dialog's own explicit Generate (`WriteMode::Refresh`) updates an existing entry, e.g. to pick up a
changed port.

**Applies to**: every `frust-dap` connection, on every platform — there is no other transport (the
server is embedded-only).

**Why accepted**: the same v1 stance as `frust-mcp`'s (see `mcp-server-unauthenticated-v1` in [tui-mcp.md](tui-mcp.md)),
matched to the same threat model — a loopback developer tool not reachable off-host. Server-side
auth is a named follow-up, not a v1 requirement, for either embedded server. The `project_root`
confinement above is not part of that follow-up — it ships now, so an unauthenticated client cannot
escalate a session into arbitrary local code execution from a directory of its choosing. The
first-run notice is **disclosure, not authentication**: it makes the auto-start visible once, it
does not stop a local process from connecting. The remedy that would actually close the asymmetry
is a per-server token — minted on each start and written into the generated IDE config, so a client
must present what the editor was handed — which stays a named follow-up alongside MCP's.

**Evidence**: `crates/frust-dap/src/server/embedded.rs`'s `serve_embedded` doc comment (loopback
bind, the project root is read live from the host's backend and is never overridden by a client);
`crates/frust-dap/src/adapter/mod.rs`'s `OrchestrationAdapter::launch` (`client_root_note`,
sanitized echo of an ignored `projectRoot`); `crates/frust-tui/src/engine/update.rs`'s
`Message::DapAutoStart` arm and `crates/frust-tui/src/engine/dap_settings.rs`'s
`DapSettings::intro_port` (the one-time gate and its lifecycle).

### `dap-exited-success-flag-only` — a DAP `exited` event carries 0/1, never a real process exit code

**Observed**: `frust-dap`'s `exited` event body always carries `0` or `1` — `frust_mcp::engine`'s
`SessionState::Exited` is a success flag, not a real exit code (`StreamHandle` exposes none on any
platform), so there is no underlying value to report faithfully.

**Applies to**: every `frust-dap` session's `exited` event, on every platform.

**Why accepted**: the underlying engine has never captured a real exit code (desktop/Android/iOS
Simulator sessions alike) — `frust-dap` reports the same fidelity the engine has always had, rather
than inventing a code that would not mean anything. A client relying on `exited`'s code for
anything beyond success/failure will be misled.

**Evidence**: `crates/frust-dap/src/adapter/pump.rs`'s `EXIT_OK`/`EXIT_FAILED` doc comments;
`frust_mcp::engine::SessionState::Exited` (no exit-code field).

### `dap-helix-config-skipped` — Helix never gets a generated DAP config

**Observed**: `frust_dap::ide_config::generate_ide_config` for `ParentIde::Helix` always returns
`ConfigAction::Skipped` with a fixed reason, without writing anything, regardless of `port` or
`project_root`. Helix's own `[language.debugger]` config only knows how to **spawn** a debug-adapter
binary via `port-arg` — it has no pure attach/TCP-connection form that could point at a DAP server
already running (`frust-dap`'s only shape, since there is no standalone `frust dap` process to
spawn).

**Applies to**: any workbench where the detected or overridden IDE is Helix; the DAP settings
dialog's `g` (Generate) action always reports the skip, and the automatic on-launch/on-bind flow's
own `IdeConfigRequest::reports` treats it the same as any other no-op (silent, since it never wrote
anything a user would need to hear about).

**Why accepted**: the tool this module was ported from worked around the identical gap
by spawning a *second*, separate adapter-binary process — a workaround `frust-dap` cannot reuse,
since it has no per-session spawnable binary of its own. Generating a config that could never
actually connect was rejected in favor of honestly reporting nothing was written.

**Evidence**: `crates/frust-dap/src/ide_config/helix.rs`'s module doc and `SKIP_REASON`;
`crates/frust-dap/src/ide_config/mod.rs`'s `generate_ide_config` Helix arm.

### `dap-ide-config-normalizes-launchjson` — the first VS Code `launch.json` merge destroys comments and hand formatting

**Observed**: `VSCodeGenerator::merge_config` (`crates/frust-dap/src/ide_config/vscode.rs`) parses an
existing `.vscode/launch.json` as JSONC (`ide_config::merge::clean_jsonc` strips every `//`/`/* */`
comment and trailing comma) and reprints the whole document via `to_pretty_json`
(`serde_json::to_string_pretty` over the parsed value tree). Every non-frust entry's *data* survives
the merge — the doc comment's "preserve all non-frust entries" promise holds semantically — but a
hand-authored file's comments and formatting do not: they are gone after the very first real merge,
replaced by frust's own 2-space-indent reprint. `run_generator`'s skip-on-unchanged check
(`crates/frust-dap/src/ide_config/mod.rs`) only compares the merged, reprinted output against what's
already on disk — it protects a file already in frust's canonical (comment-free, reprinted) form from
a redundant rewrite, it does not prevent the destructive first rewrite of a file that still carries a
user's comments/formatting.

**Applies to**: any project whose `.vscode/launch.json` predates frust-dap and carries hand-written
comments or formatting, detecting VS Code/VS Code Insiders/Cursor as the parent IDE, in either of
two cases now that the automatic path writes under `WriteMode::IfAbsent` (see
`dap-tcp-unauthenticated-v1` above): the dialog's explicit `g` (`WriteMode::Refresh`) always merges
and can reprint the file regardless of whether a frust entry is already present; or the automatic
on-launch/on-bind path's *first* write into a file that has no frust entry yet, since `IfAbsent`
still calls `merge_config` (not a byte-preserving append) to add one. Once that first entry exists,
every later automatic write leaves the file untouched (`has_frust_entry` short-circuits it) — only
`g` can reprint it again after that. A kept entry that names a different port than the one the
server bound now surfaces as a toast (`ConfigAction::StalePort`, at most once per project root and
IDE per run) pointing at `g` — taking that suggestion runs the same destructive reprint described
above; a kept entry whose port cannot be read is left the same way but stays silent, with no toast.
Emacs' `.frust/dap-emacs.el` is outside this entry: it is frust-owned rather than user-editable and
is regenerated in full every run instead of merged, so there is no hand-written content to lose.

**Why accepted**: a byte-preserving surgical splice (find the frust entry's byte span inside the
original text and edit only that span, leaving everything else untouched) is the real fix, but was
judged disproportionate — hand-rolling JSONC span-splicing is real parser-writing risk
for a config-generation feature, and no byte-preserving JSON/JSONC crate is pinned in this workspace
(pins are LAW, `docs/DEVELOPMENT.md`'s Version-Pin Policy). `toml_edit` is the precedent for exactly
this shape on the TOML side (`docs/TUI_DEVELOPMENT.md`'s pin row), but it has no JSONC-editing
equivalent pinned here. The chosen remedy is honest disclosure — this entry and the doc comments on
`merge_config`/`run_generator`/`post_write` — rather than a bigger parser change. The write hardening
(temp-file-and-rename landing, and refusing a config path that resolves via symlink outside the
project) changes how a write lands, not what content is merged, so it does not touch this loss.

**Evidence**: `crates/frust-dap/src/ide_config/vscode.rs`'s `VSCodeGenerator::merge_config` (clean →
parse → reprint) and its module doc; `crates/frust-dap/src/ide_config/merge.rs`'s `clean_jsonc`
(comment/trailing-comma stripping) and `to_pretty_json` (`serde_json::to_string_pretty` reprint);
`crates/frust-dap/src/ide_config/mod.rs`'s `run_generator` (byte-equality skip check against the
reprinted output only, and the `ConfigAction::StalePort` branch) and
`IdeConfigGenerator::frust_entry_port`; `crates/frust-tui/src/engine/dap_settings.rs`'s
`DapSettings::admit_auto_toast`
(the once-per-root-and-IDE-per-run toast limit) and `DapIdeReport::summary`'s stale-port message;
`crates/frust-dap/src/ide_config/emacs.rs`'s `EmacsGenerator::has_frust_entry` (always `false`).

### `dap-supervisor-drop-not-marked` — a supervisor-level line drop is invisible to a DAP client's feed

**Observed**: `frust-tui`'s `Supervisor` reports its own bounded-channel overflow (a build/run
process producing lines faster than the workbench's internal channel can carry) as
`SessionEventKind::Dropped(n)`, a cumulative, drop-newest counter. `engine::update` stores it only
on `SessionView::dropped` (reported through the MCP session summary) — it is never appended to the session's own log
store as a line. `supervise::session_feeds::SessionSubscribers::deliver_lines` (what feeds a DAP
client's `SessionEventFeed`) replays only lines actually present in that log store, so a client
attached over `frust-dap` has no way to learn the supervisor itself silently dropped `n` lines
upstream — only the *feed's own* overflow (a separate, already-marked case) is reported in band.

**Applies to**: any `frust-dap` session whose host is `frust-tui` and whose supervisor-level output
channel overflows; unreachable in ordinary interactive use (the same rarity as the feed's own
overflow), and distinct from — upstream of — that overflow.

**Why accepted**: the overflow needs bursts of output deeper than the shared 256-slot channel (each
slot a coalesced batch of lines), so it is unreachable in ordinary interactive use, and the count is
still kept on `SessionView::dropped` and reported in the session summary the MCP backend serves
(`dropped_log_lines`). Closing it needs either synthesizing a log
line for the drop count (extra plumbing `SessionView` does not otherwise need) or extending
`SessionEvent` with a marker variant `SessionSubscribers` replays alongside real lines.

**Evidence**: `crates/frust-tui/src/supervise/supervisor.rs`'s `SessionEventKind::Dropped`;
`crates/frust-tui/src/engine/update.rs`'s `SessionEventKind::Dropped(n)` arm (updates
`session.dropped` only); `crates/frust-tui/src/supervise/session_feeds.rs`'s `deliver_lines` (reads
only `view.log`).
