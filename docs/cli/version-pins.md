# CLI Unit Version Pins

The dependency and external-tool pins the CLI unit owns, with each pin's reason and tripwire.

Owning crates: `frust-cli`, `frust-drive`, `frust-mcp`, `frust-dap`

Read when: touching `notify`, `rmcp`, `axum`, `object`, `gimli`, `icns`, `cargo-packager` or any
other pin listed here.

## Version Pins

The pins this unit owns, under [DEVELOPMENT.md](../DEVELOPMENT.md)'s Version-Pin Policy (pins are
LAW; re-run the row's tripwire after touching it, and never run a blind `cargo update`):

| Pin | Why | Tripwire |
|---|---|---|
| `notify 8` minor (`frust-cli` and `frust-tui`) | `frust run --watch`'s and the workbench's filesystem watcher (`ctrlc` floats, shared by `frust-drive`/`frust-cli`, unpinned; `frust-drive`'s copy now enables the `termination` feature so `frust-drive::interrupt` also catches SIGTERM/SIGHUP — needed to scrub the plaintext release-signing file on a CI runner's kill, not just Ctrl-C. Visible consequence: interrupting a `--release` `frust run` before logcat streaming begins now exits 130 for SIGTERM/SIGHUP, where an unhandled signal previously exited 143/129; the logcat phase's own Ctrl-C-means-stop override still exits 0 for all three signals) | `cargo test -p frust-cli` |
| `rmcp 3.10` minor (`frust-mcp`-only; 3.x serves the sessionless 2026-07-28 protocol beside legacy sessions, and the 2.x line ended at 2.2.0 with no further fixes) | `frust-mcp`'s MCP Streamable-HTTP server. `default-features = false` trims rmcp's client/reqwest/auth/elicitation surface this tool-only, loopback-bound server never uses (no `client`, `auth` or client-transport feature may be enabled); `server` + `transport-streamable-http-server` are the transport it runs, `macros` pulls in the `#[tool_router]`/`#[tool]`/`#[tool_handler]` attribute macros the tools are built from | `cargo test -p frust-mcp` (`tests/protocol_versions.rs` pins the protocol and Origin behaviour); `cargo test -p frust-tui` (embedded server) |
| `axum 0.8` (`frust-mcp`-only) | The HTTP layer rmcp's `StreamableHttpService` nests into | `cargo test -p frust-mcp` |
| `base64 0.22` (`frust-mcp`; also `frust-shell-common`, optional under its `hotpatch` feature) | Encodes/decodes screenshot payloads in MCP tool results; in the app, decodes each devtools patch chunk | `cargo test -p frust-mcp` && `cargo check -p frust-shell-common --features hotpatch` |
| `tokio-util 0.7` (`frust-mcp`/`frust-dap`; also `frust-tui`, see [TUI_DEVELOPMENT.md](../TUI_DEVELOPMENT.md)) | The `CancellationToken` graceful-shutdown seam, wired to Ctrl-C in `frust-mcp`'s standalone `run` and to the workbench's start/stop toggle for both embedded servers in `frust-tui` | `cargo test -p frust-mcp` && `cargo test -p frust-dap` && `cargo test -p frust-tui` |
| `icns 0.4` (`frust-drive`-only, `default-features = false` + `pngio`) | `icons::generate_icns`'s macOS `.icns` authoring — the same crate `cargo-bundle` itself uses; `pngio` is the only feature the PNG-only pipeline needs (drops the default JPEG-2000 codec) | `cargo test -p frust-drive` |
| `object 0.37.3` (`frust-drive`-only, `default-features = false` + `read`/`write`/`elf`/`macho`/`coff`) | The hot-patch builder's object IO: the base image's symbol table (`hotpatch::symbols`), the undefined-symbol stub object (`hotpatch::stub`), link interception and the fat/thin links. The 0.37 line pairs with `gimli` 0.32 as dx 0.7.10's `addr2line` does | `cargo test -p frust-drive --lib hotpatch::` && `bash scripts/ci/hotpatch-canary.sh` |
| `ar 0.9.0` (`frust-drive`-only) | Reads rlib members and writes the fat link's archive (`hotpatch::fat_link`, `hotpatch::android`) | as `object` |
| `gimli 0.32.3` (`frust-drive`-only, `default-features = false` + `read`/`std`) | The DWARF reader behind the L3 layout gate (`hotpatch::layout`) | `cargo test -p frust-drive --lib hotpatch::layout` && `bash scripts/ci/hotpatch-canary.sh` |
| `rustc-demangle 0.1.28` (`frust-drive`-only) | v0 demangling for the seam identity gate (`hotpatch::seams`): a changed component `State` type is a new seam symbol | `cargo test -p frust-drive --lib hotpatch::seams` |
| `pdb 0.8.0` (`frust-drive`-only, `cfg(windows)`; dx 0.7.10's version) | A Windows image's symbol table comes from its PDB (`hotpatch::pe`), and the Windows layout gate reads PDB type records (`hotpatch::pdb_layout`) | CI's `hotpatch-windows` job — commands in [TESTING.md](../TESTING.md) |

`.ico` authoring adds no new crate: `icons::generate_ico` rides the `ico` feature of the `image` pin
RENDER already owns exactly (see [RENDER_DEVELOPMENT.md](../RENDER_DEVELOPMENT.md)) —
`image::codecs::ico`.

`frust-drive` also shares `frust-tui`'s `toml_edit` pin — see
[TUI_DEVELOPMENT.md](../TUI_DEVELOPMENT.md).

### External-tool / template-side pins (not Cargo dependencies)

| Pin | Why | Tripwire |
|---|---|---|
| `cargo-packager 0.11.8` exact (external tool, shelled out to by `desktop_build::installer`) | Builds `.dmg`/NSIS/WiX/`.deb`/`.AppImage` installers over an assembled bundle; `frust doctor`'s `CargoPackagerValidator` gates on an exact version match (non-fatal — only `frust build --installer` needs it) and reports the install hint `cargo install cargo-packager --version 0.11.8 --locked` on a mismatch or absence | `cargo install cargo-packager --version 0.11.8 --locked` smoke + `cargo test -p frust-drive` |
| `winresource 0.1` (generated app's own build-dependency, `crates/frust-drive/templates/app/Cargo.toml.tmpl` — not a workspace pin) | Embeds `windows/icon.ico` plus file/product version into the compiled `.exe`; the actively-maintained fork of `winres`, unmaintained since 2021 | scaffold e2e (`create_e2e`) |
