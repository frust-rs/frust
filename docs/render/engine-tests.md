# frust-engine Tests, Gates and Lean Check

The `frust-engine` test arms, golden arm, diagnostic bench, `perf-trace` islands and the lean-weight
gate.

Owning crates: `frust-engine`, `frust-testing`

Read when: running `frust-engine` tests or goldens, iterating on `proptest_strips`, adding
`perf-trace` code or running the lean check.

## GPU Substrate (`frust-gpu`, `frust-engine`)

`frust-engine` is the render engine built on that substrate (scene compile, paint/gradient encoding,
GPU strip layouts, the ported WGSL pipelines, `EngineRenderer`). Same adapter-pin split as
`frust-gpu`, mandatory on a multi-adapter host:

```bash
# Host-only arm, no GPU/environment needed:
cargo test -p frust-engine
# includes tests/proptest_strips.rs — see the memory caveat below on a constrained host

# Host-only arm with perf-trace instrumentation tests:
cargo test -p frust-engine --features perf-trace

# Real-adapter arm, pinned runner (adapter pin mandatory on a multi-adapter host):
WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=<gpu> cargo test -p frust-engine -- --ignored

# Goldens: engine output compared against the reference renderer, same adapter pin plus an
# expect-adapter fail-fast:
WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=<gpu> FRUST_GOLDEN_EXPECT_ADAPTER=<gpu> \
  cargo test -p frust-testing --test engine_goldens --test alpha_polarity -- --ignored

# Diagnostic only — never a gate:
cargo bench -p frust-engine -- --quick   # compile/glyph_outlines_1000 isolates ViewportSplit's per-construction cost
```

The scheduler's host-only tests (`crates/frust-engine/tests/schedule.rs`) enumerate every tree of
up to ten layers inside the chain depth, alone and behind one or two finished siblings
(`every_small_tree_is_served_inside_the_bound` and its two sibling-ahead variants), and pin the
five-, twelve- and forty-wide fans beside a finished sibling, and a fading page holding a
five-wide fan over a backdrop, to the eager walk. `crates/frust-testing/tests/page_fade_schedule.rs`
records real navigator page fades frame by frame and asserts every frame is scheduled within
`MAX_LIVE_PAGES`. The unit corpus case `unit-layer-fan-under-page` (a frame only the eager walk
serves) has CPU and T400 goldens.

`compile/cull.rs` bounds flattening work for every finite input, so the host-only arm's
`tests/proptest_strips.rs` allocation property is bounded; seeds 100/107/263/386 replay as pinned
regressions (`the_allocation_property_holds_for_the_pinned_seeds`). Iterate with a scoped run —
`cargo test -p frust-engine --test <file>` or `cargo test -p frust-engine --lib <path>` — which is
also how the `docs/learning` labs invoke it.

Engine-owned instrumentation — the `frust-perf img`/`frust-perf atlas`/`frust-perf enc` counter
lines and the `EncodeTrace` type — compiles only under the `perf-trace` feature (an island, absent
entirely otherwise) and is deliberately NOT gated by the shell's runtime `FRUST_TRACE` dial — the
engine cannot observe shell-side instrumentation state and cannot condition its own on it.
`PhaseClock` (`compile/mod.rs`) is not one of these islands: the type compiles unconditionally on
every build — only its clock field and reads are `perf-trace`-only, so without the feature it is
zero-sized and every lap answers `Duration::ZERO` with no clock ever read — inert, not absent.

`bash scripts/testing/engine-lean-check.sh` is the engine's lean-weight gate (same SKIP≠FAIL exit
shape as `scripts/release-lean-check.sh`; manual gate, no CI): a single default arm builds
`examples/material3-demo`'s ordinary release build and asserts `frust-engine`/`frust_engine` markers
ARE present (the inverted expectation from the pre-swap gate, which asserted their absence) while
the classic-only crate names `vello_shaders`/`vello_encoding` are ABSENT — deliberately not a bare
`vello` check, since `vello_common`/`glifo` are the engine's own vendored core and legitimately
remain in the binary. There is no second, feature-on arm any more: the engine stopped being a cargo
feature, so there is nothing left for an ON/OFF distinction to distinguish.
