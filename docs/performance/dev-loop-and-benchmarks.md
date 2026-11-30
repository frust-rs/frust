# Dev Loop and the Benchmark Suite

The measured dev-loop baseline and the paired Frust-vs-Flutter benchmark suite layout.

Owning crates: `benchmarks/`, `scripts/devloop-measure.sh`

Read when: changing the dev-loop recipe, or running or extending the S1-S8 / D1-D2 benchmark
harness.

## Dev loop

Measured baseline: default-config incremental `cargo build` medians 0.89s; edit-to-first-frame
medians ~263ms once built. An alternate linker and `cranelift` both measured worse, so **no fast-dev
template recipe ships** — re-run `scripts/devloop-measure.sh` if that changes. Measured 2026-09-25
(i5-12600, Linux): a watched relaunch's incremental build took 1.29s, matching the baseline above
(`frust run --watch`, TUI `R`/`W`; see [DEVELOPMENT.md](../DEVELOPMENT.md) § Dev Loop).

## Benchmarks

`benchmarks/` is a paired Frust-vs-Flutter measurement suite, out-of-tree from the crate workspace:
`frust_bench/` (standalone Cargo package, gate from its own directory like `examples/huddle`) and
`flutter_bench/` (Flutter SDK 3.44.2 stable) implement the same scenarios — eight timed UI scenarios
(S1–S8) plus two DB op-latency scenarios (D1/D2) — via `harness/`'s shared scripts. The exploratory,
single-sided terminal-grid and IME-capability probes live in `examples/playground` instead.

```bash
./benchmarks/harness/run.sh <scenario> --app frust|flutter --device <serial>
```

`benchmarks/PROTOCOL.md` is the published methodology; `benchmarks/RESULTS.md` is the filled record
of actual device runs (never placeholder/projected numbers). **macOS `mktemp` caveat.**
`harness/run.sh`'s `mktemp` only expands correctly under GNU mktemp — alias it to `gmktemp` (`brew
install coreutils`) until fixed.
