# Frust - CLI Development

Template/scaffold development and version pins owned by the CLI unit (`frust-cli`, `frust-drive`,
`frust-mcp`, `frust-dap`). Shared prerequisites, build/run commands, the standard verify gate, and
the version-pin *policy* live in [DEVELOPMENT.md](DEVELOPMENT.md); the unit's design lives in
[CLI_ARCHITECTURE.md](CLI_ARCHITECTURE.md).

Detail lives in topic files under `docs/cli/`; each opens with its purpose, owning crates and a
"Read when" line.

## Template development

- [template-and-version.md](cli/template-and-version.md) — the embedded app template, `--template-dir`, `--arch clean-signals`, the `build/` layout, embedding modules and the scaffold end-to-end tests. Read when editing a template.

## App version and build number

- [template-and-version.md](cli/template-and-version.md) (section of the same name) — resolution order, grammar, per-target defaults and warnings. Read when changing version handling.

## Identifiers and flavors

- [identifiers-and-flavors.md](cli/identifiers-and-flavors.md) — application id and display name resolution, `[flavors]`, the flavor table, the post-build check and migration lines. Read when changing identity.

## Plugin commands

- [plugin-commands-and-adoption.md](cli/plugin-commands-and-adoption.md) — `frust plugin add|list|sync` and the pending-edit stop. Read when documenting plugin commands.

## Adding android/ and ios/ to an existing crate

- [plugin-commands-and-adoption.md](cli/plugin-commands-and-adoption.md) (section of the same name) — the manual procedure. Its dated run record is in [gate-records.md](cli/gate-records.md).

## Version Pins

- [version-pins.md](cli/version-pins.md) — every pin this unit owns, with reason and tripwire. Read when touching a dependency or external-tool version.

## `frust-mcp`

- [mcp-and-dap-development.md](cli/mcp-and-dap-development.md) — entry points and test sandbox notes. Read when running the MCP crate's tests.

## `frust-dap`

- [mcp-and-dap-development.md](cli/mcp-and-dap-development.md) (section of the same name) — entry points, verification, and the VS Code extension. Read when working on DAP or the extension.

## See Also

- [DEVELOPMENT.md](DEVELOPMENT.md) — prerequisites, build/run/test gates, version-pin policy
- [CLI_ARCHITECTURE.md](CLI_ARCHITECTURE.md) — the unit's design
- [TUI_DEVELOPMENT.md](TUI_DEVELOPMENT.md) — the workbench front-end's pins
