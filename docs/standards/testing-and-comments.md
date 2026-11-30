# Testing Patterns and Comment Conventions

Fixture, hook-seam and recording-fake test patterns, and what a source or manifest comment may and
may not say.

Owning crates: workspace-wide

Read when: writing a test that needs a fake, an ignored test, a template test, or adding a source or
manifest comment.

## Testing Patterns


- **Fixture-driven tests for parsers/validators**: canned `ProcessRunner`/`EnvLookup` responses
  keyed by the exact invocation.
- **Injectable hook seams for process-global side effects**: a function installing a real handler
  (`ctrlc::set_handler`, a filesystem watcher) takes a `Hooks` struct defaulted to the real
  installers, with a `#[cfg(test)]` `::fake()` no-op pair a test injects instead.
- **`#[ignore = "<reason>"]` for GPU-dependent or slow end-to-end tests.** The reason string must
  say how to run it (`cargo test -p ... --ignored`) and why it's excluded by default (needs a real
  GPU; compiles a full generated dependency graph; etc.).
- **Process-global text state in `frust-widgets` tests**: ones asserting shape counts, generations
  or rebuild counts, or registering fonts, hold `test_support::LocaleSlotGuard::hold()`; slot
  writers `set(..)`.
- **Recording fakes for paint assertions**: a minimal `PaintScene` impl pushing `(origin,
  size)`/`(origin, text)` tuples into `Vec`s lets widget `layout`/`paint` behavior be asserted
  without any GPU dependency.
- **Template rendering uses `minijinja::UndefinedBehavior::Strict`**: an unresolved `{{ placeholder
  }}` is a hard render-time error, catching template/context drift in tests instead of a generated
  project.

## Comment Conventions


- **A comment documents the code as it is — its contract, its rationale — never the development
  process that produced it.** Banned: plan/phase references (`Phase 9.B step 1`, `(phase 5.5)`),
  plan-task references (`task-12`), findings-ledger numbers (`FINDINGS #43`), review/fix-round
  references (`re-review round 1`, `cfix-2`), plan requirement numbers (`req 4`), and internal PR
  numbers; a ledger number dangles for readers without that repo.
- **Sanctioned citations** stay fine: `docs/LIMITATIONS.md` stable ids (e.g. ``
  `engine-metal-postmultiplied-truth-bug` ``), named semantic rules (`R23`, `R44-back`), doc-section
  pointers, and commit SHAs/version pins of *external* repos. Keep a ledger entry's meaning, drop
  its number (`// re-created finding #44` → `// re-created the root-modal double-claim bug`). Domain
  vocabulary (render phases, numbered steps) is not residue.
- **Header budget scales with the module.** A simple module gets a 1–3 line header; a complex one
  gives contract + rationale plus one pointer to the owning spoke doc. Inline comments state what
  the code can't show (a `# Safety` contract, a magic-number source).
- **Rust source comment budget.** Per region (production head before the first top-level
  `#[cfg(test)]` module; test tail) at most 25 % comment lines (regions under 80 lines exempt);
  `///`/`//` runs at most 12 lines (across blank lines), `//!` at most 24. The gate
  `crates/frust/tests/comment_density_budget.rs` covers `frust-core` with tighten-only per-file caps
  (measured + 3 points, never above 25); other crates follow it, human-reviewed.
- **TOML manifests follow these too** (`Cargo.toml`, `*.tmpl`, `frust.toml`, `.cargo/config.toml`):
  only what the TOML cannot show (LAW pin + lockstep site, must-not-re-add feature, cfg reason), at
  most 3 lines, linking the owning doc.
- **Mechanically checked.** `comment_residue_conformance.rs` scans source and manifest `#` comments
  for banned plan/phase, plan-task, findings-ledger, review-round, plan-document, `req N` and
  `review finding <id>` refs (citations exempt only their match span); bare PR numbers and plan tags
  (`T04`/`D6a` vs. `M3`/`R8`) stay human-reviewed. `manifest_comment_budget.rs` fails a manifest
  comment block over 3 lines, or over 12 prose `#` lines (commented-out TOML excluded) with a
  prose/setting ratio over 0.9 (Cargo, `.cargo/config.toml`) or 3.3 (`frust.toml`); no allowlist.
