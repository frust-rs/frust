# Doc Policy

**Set by:** agent
**Scale:** large (10 doc units, 3 stacks: Rust + Kotlin/Android + Swift/iOS)
**Structure:** three levels. `CLAUDE.md` → `docs/ARCHITECTURE.md` → index docs (every
`docs/<NAME>.md` that exists keeps its name and its level-2 headings) → topic files, one
directory per unit (map below). Per-unit `<UNIT>_DEVELOPMENT.md` / `<UNIT>_CODE_STANDARDS.md`
spokes are index docs and follow the same rules. Units are re-derived when a unit is added;
`GPU`/`ENGINE` document inside RENDER.

## Directory Map

| Index doc | Topic directory |
|-----------|-----------------|
| `CORE_*` | `docs/core/` |
| `RENDER_*` | `docs/render/` |
| `WIDGETS_*` | `docs/widgets/` |
| `SHELLS_*` | `docs/shells/` |
| `PLUGINS_*` | `docs/plugins/` |
| `NATIVE_WIDGETS_*` | `docs/native-widgets/` |
| `AI_*` | `docs/ai/` |
| `CLI_*` | `docs/cli/` |
| `TUI_*` | `docs/tui/` |
| `DEVTOOLS_*` | `docs/devtools/` |
| `DEVELOPMENT.md` | `docs/development/` |
| `CODE_STANDARDS.md` | `docs/standards/` |
| `TESTING.md` | `docs/testing/` |
| `PERFORMANCE_BASELINES.md` | `docs/performance/` |
| `LIMITATIONS.md` | `docs/limitations/` |
| `ARCHITECTURE.md` | `docs/architecture/` |
| `RELEASING.md` | `docs/releasing/` |

`docs/learning/` and `docs/assets/` are unchanged and outside this schema.

## Budgets (bytes)

| Doc | Target | Cap |
|-----|--------|-----|
| `docs/ARCHITECTURE.md` | – | 12 KB |
| any other index doc | – | 8 KB |
| topic file | 10 KB | 16 KB |
| limitations area file (entries are read one at a time by id) | – | 32 KB |
| `docs/REVIEW_FOCUS.md` — stays whole, consumed whole by review agents; next split candidate | – | 35,457 B (its size when recorded) |
| `CLAUDE.md` | 80 lines | 100 lines |

## Rules

- Prose wraps at 100 columns (the limitations register is exempt: its entries are kept byte for
  byte).
- A topic file opens with its purpose, owning crates and a "Read when" line; one subject per file.
- A topic file is linked from exactly one index.
- An index never loses a level-2 heading without a repo-wide search for citations of it
  (source comments cite `docs/<NAME>.md § Heading`).
- Dated gate results live in `gate-records.md` files, not in architecture text.
- A section that cuts across subjects (`Module Structure`, `Data Flow`, `Key Types`) is split by
  subject: each topic file repeats the heading and holds its own rows, and the index says so.
- Text is moved, not rewritten: a split keeps every sentence, and only re-wraps, regroups and
  fixes relative link paths.

## Enforcement

`scripts/ci/doc-budget.sh` checks the byte budgets above, that every relative link resolves, that
each topic file is linked from exactly one index, the wrap rule, and the limitations register's ids
and entry count. Its allowlist is empty; adding a name needs a change to this policy. The wrap check
skips the limitations register, table rows, fenced blocks, link-only lines, lines with a URL and a
line that is a single unbreakable token (for example a long code span). It reads tracked files
only, so stage new files before running it.

## Topic File Counts

Files per topic directory (`ls docs/<dir> | wc -l`):

| Directory | Files | Directory | Files |
|-----------|------:|-----------|------:|
| `ai` | 5 | `plugins` | 42 |
| `architecture` | 2 | `releasing` | 1 |
| `cli` | 17 | `render` | 21 |
| `core` | 18 | `shells` | 26 |
| `development` | 10 | `standards` | 14 |
| `devtools` | 4 | `testing` | 11 |
| `limitations` | 34 | `tui` | 7 |
| `native-widgets` | 7 | `widgets` | 20 |
| `performance` | 6 | | |

## Doc Units

`A`/`D`/`C` = which of `_ARCHITECTURE.md`/`_DEVELOPMENT.md`/`_CODE_STANDARDS.md` exists; a unit with nothing beyond the shared index gets no spoke.

| Unit | Packages | Spokes | Directory |
|------|----------|--------|-----------|
| `CORE` | crates/frust-core, frust-scene, frust-reactive, frust, frust-paths, frust-assets, frust-hotpatch (native-only hot-patch runtime: a jump-table detour ported from subsecond 0.7.10, wire-compatible with dx) | A D | `docs/core/` |
| `RENDER` | crates/frust-render, frust-text, frust-text-raster | A D | `docs/render/` |
| `WIDGETS` | crates/frust-widgets, frust-theme | A C | `docs/widgets/` |
| `SHELLS` | crates/frust-shell-{common,desktop,macos,windows,linux,android,ios,web} | A D | `docs/shells/` |
| `PLUGINS` | crates/frust-plugin, plugins/{shared-preferences,secure-storage,camera,clipboard,haptics,url-launcher,auth-session,oauth-native,share,file-dialogs,qr,charts,iap,video-player,clean-signals-frust,database,i18n,network-image,glyph,material,cupertino,shadcn,beui,connectivity,material-i18n,device-info,permissions,photo-library,background-task,notifications} | A D C | `docs/plugins/` |
| `NATIVE_WIDGETS` | plugins/native-widgets | A | `docs/native-widgets/` |
| `AI` | plugins/models, plugins/onnx | A | `docs/ai/` |
| `CLI` | crates/frust-cli, frust-drive, frust-mcp, frust-dap | A D | `docs/cli/` |
| `TUI` | crates/frust-tui | A D C | `docs/tui/` |
| `DEVTOOLS` | crates/frust-devtools, frust-devtools-protocol | A | `docs/devtools/` |
| `GPU`/`ENGINE` | crates/frust-gpu, crates/frust-engine, crates/frust-coretext | – | – (inside `docs/render/`) |

**Excluded** (consumers, not units — index line + own README only): examples/huddle, examples/shadertoy, examples/web-spike, examples/web-gallery, examples/glyph-catalog, examples/playground, examples/design-system-sample, examples/material3-demo, examples/beui-demo, examples/native-widgets-demo, examples/showcase (also keeps its own ARCHITECTURE.md), examples/onnx-vision, examples/hotpatch-spike, examples/shadcn-demo, examples/custom-titlebar, examples/gallery,
benchmarks/frust_bench, testing/hotpatch-canary, editors/vscode-frust. `crates/frust-testing` (the
golden and widget-snapshot harness) is not a unit either: it documents under `docs/testing/`.

NATIVE_WIDGETS' pins/conventions ride PLUGINS' spokes (shared Apple FFI pins, one plugin charter).
`AI`'s conventions ride `PLUGINS_CODE_STANDARDS.md` too (one plugin charter); its pins do not.
GPU/ENGINE get no spoke of their own — they document inside RENDER's (`RENDER_ARCHITECTURE.md`,
`RENDER_DEVELOPMENT.md`) since the engine plan folds them into that unit's render pipeline.
Conventions binding more than one unit (sanctioned-unsafe register, interaction/semantics
conventions, platform-view contract) stay in the shared indexes, not a spoke. `docs/TESTING.md`, `docs/LIMITATIONS.md`,
`docs/RELEASING.md` and `docs/PERFORMANCE_BASELINES.md` are auxiliary curated docs outside the
unit schema; they follow the directory map and budgets above.
