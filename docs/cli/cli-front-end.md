# CLI Front End, Layering and Print-Free Contracts

The `frust` binary as a thin `clap` front-end over `frust-drive`, the dependency charter of the
unit, and the print-free and process-runner contracts every handler follows.

Owning crates: `frust-cli`, `frust-drive`

Read when: changing a subcommand handler, the bare-`frust` default, the `tui` hand-off,
`frust-drive` dependencies, or the injected `ProcessRunner`.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-cli::commands` | One thin handler per subcommand; the sole construction site for the injected `RealProcessRunner` |
| `frust-drive::process` | The `ProcessRunner` trait plus `RealProcessRunner`/`FakeProcessRunner` — the sole seam for shelling out. `run_streaming_with_stderr` also hands every stderr line to a second sink as it arrives (`Output::stderr` still holds the whole text); its default never calls that sink, so a runner that spawns a real process overrides it |
| `frust-drive::interrupt` | The process-wide SIGINT/SIGTERM/SIGHUP + panic-hook owner; scrubs registered secret files before the process dies |

## Layer Dependencies

`frust-cli` depends on `clap` for argument parsing and on `frust-drive` for every operation it
performs; it holds no toolchain-invocation logic of its own. `frust-drive` has zero dependency on
`clap` or any framework crate — this is a charter boundary, not incidental, since `frust-tui` links
the same library without pulling in a CLI parser or the render/widget stack. The one sanctioned
exception is `frust-devtools-protocol` (the dependency-free wire-protocol leaf `devtools_client`
speaks) — never `frust-devtools` itself, which stays framework-side (see
[DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)). `frust-cli`'s `tui` subcommand (and its
bare-`frust` default) hands off to `frust-tui` with an **in-process library call**
(`frust_tui::run()`, not a subprocess), whose own dependency set is `frust-drive` +
`frust-devtools-protocol` + `frust-mcp` + `frust-dap` (see
[TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)). `frust-cli` itself carries **no direct dependency**
on `frust-mcp` or `frust-dap` — no `mcp` subcommand, no `dap` subcommand, no `frust dap` process —
but both enter its build graph **transitively** through `frust-tui`, the sole embedding boundary: an
MCP or DAP client reaches a session only through a running `frust-tui`, never headlessly through the
CLI (see [LIMITATIONS.md](../LIMITATIONS.md) for the no-headless/CI consequence).

Within `frust-drive`, `anyhow` sits at the CLI/pipeline-core boundary while library-contract errors
use `thiserror` enums; `serde`/`serde_json`/`toml`/`toml_edit` handle manifest and build-report
serialization plus format-preserving `Cargo.toml` edits; `minijinja` and `include_dir` embed and
render the `crates/frust-drive/templates/app/` tree at compile time. `notify` is not a `frust-drive` dependency —
`frust-cli`'s `run --watch` and `frust-tui`'s watch view each carry their own filesystem watcher. `ctrlc` is a
`frust-drive` dependency (`frust-cli` also links it directly for its own `--watch` group-kill
handler); `frust-drive::interrupt` is the process's single SIGINT/SIGTERM/SIGHUP owner (see Data
Flow below), and a second `ctrlc::set_handler` anywhere in the same process is a hard error by
design.

CLI carries several boundary facts as hard contracts rather than style: `frust-drive`'s
build/run/scaffold/plugin logic is print-free, threading an `on_line` sink or returning values, so
only `frust-cli`'s own command handlers print. `frust-mcp/src` is print-free too, guarded by its own
`print_free_cores` tripwire mirroring `frust-drive`'s (`frust-mcp` is linked into `frust-tui`'s
raw-mode terminal, so a stray `println!` would garble it — see
[REVIEW_FOCUS.md](../REVIEW_FOCUS.md)): it logs its one endpoint line via `log::info!` instead of
printing it, and everything else it emits is structured tool output or `log`. `frust-dap/src`
carries the same tripwire shape with a zero allowlist (see Layer Dependencies above). Every external
tool invocation goes through the injected `&dyn ProcessRunner`, with `commands::dispatch` as the
single `Real*` construction site; scaffold mutation is idempotent by contract (byte-identical or
`AlreadyPresent`, never a silent partial write); and streaming spawns always pipe stdout/stderr
rather than inheriting the terminal, so raw child output can't garble a caller's raw-mode terminal
(relevant to `frust-tui`).

## Data Flow

- Before any parsing, `main` checks `hotpatch::capture::wrapper_scope_from_env()`: when the capture
  scope (`FRUST_HOTPATCH_CAPTURE`) is set, this process is a hot-patch build's
  `RUSTC_WORKSPACE_WRAPPER` (or `RUSTC_WRAPPER` when non-members are listed) or linker and hands off
  to `capture::run_wrapper`, never reaching `Cli`.

- `Cli` (`clap`) parses `argv` into an optional `Command`; with none given, `main` resolves a
  TTY-gated default (stdin and stdout must both be terminals) to `Command::Tui`, otherwise it prints
  help and exits 2 (exit code 2 is preserved; help content is unchanged — only the stream moved,
  from stderr to stdout). The both-streams gate is deliberately conservative: `frust tui
  </dev/null` is refused, a pty-allocating harness (`ssh -t`, `docker run -it`, `expect`) passes it
  and opens the interactive TUI, and there is no environment escape valve. The two non-interactive
  refusals deliberately differ in **exit code**, not just wording — bare `frust` → help on stdout +
  exit 2; explicit `frust tui` → error on stderr + exit 1. `dispatch` then builds the one
  `RealProcessRunner` and injects it into every handler — no handler ever shells out directly.

- `tui` (explicit subcommand, or the bare-`frust` default above): `Command::Tui` hands off entirely
  to `frust-tui`'s own async runtime (see [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)), which may
  in turn start `frust_mcp::serve_embedded` and/or `frust_dap::serve_embedded` over its own sessions
  — the only path an MCP or DAP client reaches a Frust app through in this unit (see
  [LIMITATIONS.md](../LIMITATIONS.md)).

## Key Types

| Type | Purpose |
|------|---------|
| `ProcessRunner` / `RealProcessRunner` / `FakeProcessRunner` | The seam every external tool invocation goes through, real or faked |
| `Cli` / `Command` | The `clap`-derived argument surface for the `frust` binary; `Cli::command` is an `Option<Command>` so bare `frust` (no subcommand) resolves via the TTY-gated default rather than a clap parse error |
