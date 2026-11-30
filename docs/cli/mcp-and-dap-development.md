# frust-mcp and frust-dap Development

How the MCP and DAP crates are reached and tested, and the VS Code extension that attaches to the
DAP server.

Owning crates: `frust-mcp`, `frust-dap`, `editors/vscode-frust`

Read when: running or testing the MCP or DAP crates, or working on the VS Code extension.

## `frust-mcp`

`frust-mcp` has no `frust-cli` subcommand and no standalone binary — `frust_mcp::run` (the
Ctrl-C-driven, fixed-config entry point) and `serve_embedded` (the runtime-toggled one `frust-tui`
uses) are both library entry points only. Reaching an MCP server means starting `frust-tui` and
toggling its embedded server on (see [LIMITATIONS.md](../LIMITATIONS.md) for what that means for
headless/CI use).

`frust-mcp`'s integration tests (`http_smoke`, `engine_lifecycle`, `tool_families`,
`mcp_embed_lifecycle`) each bind an ephemeral loopback port (`--port 0` / a hand-rolled NDJSON
fixture server), relevant in a network-restricted sandbox that blocks even loopback binds.

## `frust-dap`

`frust-dap` has no `frust-cli` subcommand and no standalone binary — like `frust-mcp`,
`frust_dap::serve_embedded` is a library entry point only, and its sole host is `frust-tui`'s DAP
settings dialog (see [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)'s Embedded DAP Surface). There is
no headless/CI way to reach a DAP server independent of the TUI.

Verify with the standard `-p frust-dap` forms: `cargo test -p frust-dap`, `cargo clippy -p
frust-dap --all-targets -- -D warnings`, `cargo fmt --check`. Its dev-dependency on `frust-drive`'s
`test-util` feature (the scripted `FakeProcessRunner`) is a feature toggle on a dependency the crate
already has — no new package enters `Cargo.lock`. Its embedded-server tests bind ephemeral loopback
ports, the same sandbox caveat as `frust-mcp`'s above.

`editors/vscode-frust` is a plain-JavaScript, unpublished VS Code extension (no TypeScript, no
bundler, no npm dependency) registering debug type `frust`. It never spawns a process: its
`DebugAdapterDescriptorFactory` returns a `vscode.DebugAdapterServer`, connecting to whatever port a
launch config's `debugServer` names, falling back to the `frust.dapPort` workspace setting and then
the `frust-dap` default (4849) — attach-by-port against the TUI's own embedded server, always.
`frust-dap`'s launch-config generation (the DAP settings dialog's `g`, which refreshes the entry; or
the automatic flow, which fires on an app launch and, on a fresh server bind, for the active
session's project — and never rewrites a frust entry already present) writes a matching
`.vscode/launch.json` entry through `frust_dap::ide_config::vscode`, so a project the TUI has
configured needs no manual `launch.json` edit — only the extension itself installed (`npx
@vscode/vsce package` → a local `.vsix`, run by hand, not by any workspace gate — Node.js is not
required to build or test the Rust workspace).
