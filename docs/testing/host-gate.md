# The Required Host Gate

The minimum verify chain, the standalone-workspace gates, and the feature-gated and platform-gated
commands.

Owning crates: workspace-wide; `frust-render`, `frust-shell-common`, `frust-engine`,
`frust-shell-ios`, `benchmarks/frust_bench`

Read when: finishing a change, or when a gate behind `perf-trace`, `--no-default-features` or a
Windows host is in scope.

## Required Host Gate

The standard host gate is defined in `docs/DEVELOPMENT.md` and remains the minimum before a change
is complete:

```bash
cargo build --workspace --locked \
  && cargo test --workspace \
  && cargo clippy --workspace --all-targets -- -D warnings \
  && cargo fmt --check
```

Also run the Huddle and clean-signals-frust gates from their standalone workspace roots —
unconditional, since `clean-signals` comes from crates.io rather than a `../clean-signals-rs`
sibling checkout (see `docs/DEVELOPMENT.md`'s Version-Pin Policy):

```bash
(cd examples/huddle && cargo test) \
  && (cd examples/huddle && cargo clippy --all-targets -- -D warnings) \
  && (cd plugins/clean-signals-frust && cargo test) \
  && (cd plugins/clean-signals-frust && cargo clippy --all-targets -- -D warnings)
```

Do not silently treat the root workspace as coverage for these — each is a standalone workspace
excluded from it.

Also run `scripts/ci/erasure-check.sh` (the any-erasure tripwire: no redundant `any()`, literal
vec-list containers, homogeneous `vec![any(..), ..]` list arguments (T5), fully erased list
arguments of a sequence API that should be tuples (T6), or single-erasure helpers still returning
`AnyView` (T7); fix with `scripts/codemod/frust_any_codemod.py --write --t5 --t6 --t7`, or mark a
site that must stay erased `// erasure: keep <why>` (with a reason; placements in
[WIDGETS_CODE_STANDARDS.md](../WIDGETS_CODE_STANDARDS.md) § Erase at the API Boundary); the same
command also runs rule U: any unmarked `any()` under `examples/` and `benchmarks/` fails
(`examples/hotpatch-spike` excluded), while framework and plugin internals are not audited by U; the
same command runs as a CI hygiene step). A change to the `hotpatch` feature, `frust-hotpatch` or the
patch builder also runs `scripts/ci/hotpatch-feature-gate.sh` and `scripts/ci/hotpatch-canary.sh` —
commands and what each proves in `docs/DEVELOPMENT.md` § Test.

`frust-gpu` and `frust-engine` are plain dependencies of `frust-render` (not a cargo feature) —
their host-only tests already ride the chain above; their real-GPU arms are separate, `--ignored`
commands (adapter pin required on a multi-adapter host):

```bash
cargo clippy -p frust-render --features perf-trace --all-targets -- -D warnings
```

`frust-shell-common`'s scenario-marker route — the per-thread marker queue, its carriage across the
scene-handoff channel, `FrameStats::record`'s emission, the `frust-perf marker-overflow` line, and
the tests proving split-executor interleaving — lives behind that crate's own non-default
`perf-trace` feature; no root-workspace member enables it, so `cargo test --workspace`/`cargo
clippy --workspace` above neither compile nor run it:

```bash
cargo test -p frust-shell-common --features perf-trace
cargo clippy -p frust-shell-common --features perf-trace --all-targets -- -D warnings
```

`frust-engine`'s `frust-perf` line-format tests (field order, percentile, format_us rounding in
`src/renderer.rs`; residency/atlas-tier lines in `tests/images.rs`) — compile and assert only behind
`perf-trace`:

```bash
cargo test -p frust-engine --features perf-trace
cargo clippy -p frust-engine --features perf-trace --all-targets -- -D warnings
```

`frust-shell-ios`'s `pace_trace` unit tests (`src/app/executor.rs`) run only for iOS (the `app`
module is `cfg(target_os = "ios")`), testing the `frust-perf ios-pace` line. A bare `cargo test -p
frust-shell-ios --features perf-trace` builds and runs for the HOST target, where `app` compiles out
— it executes none of these tests. These tests are compile-checked only, never executed by any gate
in this repo: even the documented way to run an iOS-gated test host-side ([compile-and-manual-gates.md](../development/compile-and-manual-gates.md)'s
`CARGO_TARGET_..._RUNNER` note), `CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn
booted" cargo test --target aarch64-apple-ios-sim -p frust-shell-ios --features perf-trace --lib`,
fails to LINK, not merely to run — `ffi_glue.rs`'s own `#[cfg(test)]` `macro_expansion` module
expands `crate::ios_app!` a second time, and the `#[unsafe(no_mangle)] extern "C" fn frust_destroy`
it generates collides with the crate's real one (`error: symbol frust_destroy is already defined`) —
a pre-existing collision unrelated to `perf-trace`/`pace_trace`, and present on every target this
crate compiles for, not just the Simulator. Verify instead with the type-check-only recipe
`ffi_glue.rs`'s own doc comment names:

```bash
cargo check --target aarch64-apple-ios-sim -p frust-shell-ios --features perf-trace --tests
```

The iOS clippy line below is the same shape — a compile check, not an assertion gate — and currently
reports known pre-existing errors (`not_unsafe_ptr_arg_deref` on the C-ABI exports and one
`let_unit_value`); a change must add no new ones:

```bash
cargo clippy -p frust-shell-ios --all-targets --features perf-trace --target aarch64-apple-ios -- -D warnings
```

`benchmarks/frust_bench` (a standalone workspace, gate from its own directory) has the same shape
for its `db` feature, default-on: turning it off is the app-size-matrix build, and the resulting
8-entry `SCENARIOS` registry (`S1`-`S8` only, no `D1`/`D2`) is asserted only under this gate:

```bash
(cd benchmarks/frust_bench && cargo test -p frustbench --no-default-features)
(cd benchmarks/frust_bench && cargo clippy -p frustbench --no-default-features --all-targets -- -D warnings)
```

Some hot-patch tests run only on a Windows host, so a macOS or Linux `cargo test --workspace` never
executes them: `frust-drive`'s PDB-fixture tests of `hotpatch::pe` and `hotpatch::pdb_layout`, the
`cfg(all(test, windows))` `windows` suites of `hotpatch::session` and `hotpatch::fat_link` (real
`rust-lld` links), and `frust-devtools`' tests built with its `hotpatch` feature, whose
`cfg(windows)` token-source and hot-patch-gate tests run nowhere else; the filter also takes in
`hotpatch::thin_link`. CI's `hotpatch-windows` job (`.github/workflows/ci.yml`, a Windows runner)
runs them on every pull request that reaches `ci.yml`, with no path filter, and is a required
check in `ci-ok`'s `needs` (the owner's standing decision). Run the same two commands on a Windows
host before changing a `hotpatch` module or the devtools token/gate:

```bash
cargo test -p frust-drive --lib -- hotpatch::pe hotpatch::pdb_layout hotpatch::fat_link hotpatch::thin_link hotpatch::session::windows
cargo test -p frust-devtools --features hotpatch
```

The filter is deliberate: a full `cargo test -p frust-drive --lib` on a Windows host has known
pre-existing `hotpatch::` failures outside those modules.

Target compile gates and slow ignored scaffold/build tests remain listed in `docs/DEVELOPMENT.md`.
