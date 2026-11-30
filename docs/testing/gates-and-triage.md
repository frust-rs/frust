# Gate Selection, Robustness and Failure Triage

Which extra gates a change area needs, the scheduled robustness work, and how to classify a
rendering failure.

Owning crates: workspace-wide; `benchmarks/`

Read when: deciding what to run beyond the host gate, or classifying a failing golden or emulator
run.

## Performance, Coverage, and Robustness

Performance claims use `benchmarks/PROTOCOL.md`; a golden run is not a benchmark. Do not infer
performance from screenshot completion time. `benchmarks/harness/ab_matrix.sh --raw-label <name>`
drives the render gate (one `default` arm; raw series land under
`<raw-root>/<device>/<label>/<arm>/<scenario>/`, `--force` overwrites a committed cell) across a
caller-chosen `--scenarios` subset of S1-S8 — see `docs/RENDER_DEVELOPMENT.md`; the recorded tier
A/B numbers live in git history (`git show f64be636:benchmarks/RESULTS.md`), since
`benchmarks/RESULTS.md` holds only the Frust-vs-Flutter matrix (driven by
`benchmarks/harness/matrix.sh`).

Scheduled robustness work should include:

- `cargo llvm-cov` reporting for root and standalone workspaces. Establish a baseline first; prefer
  changed-code and critical-module targets over a blind repository-wide percentage.
- Fuzz targets for parsers/framing, deep links/paths, Android/iOS identifiers, scene command
  sequences, text/IME state conversion, and persisted config.
- Miri for pure Rust crates and test subsets that do not require FFI/GPU/system APIs.
- Sanitizer jobs for supported Linux host subsets, especially parsers, scene construction, and
  FFI-support helpers.
- Repeated/stress runs for async cancellation, surface lifecycle, navigation, and emulator
  rotation/background loops.
- Benchmark S1-S8 regression runs only under the protocol's controlled device, thermal, warmup, and
  statistical rules.

A flaky test is quarantined only with an owner, issue, retained artifacts, and expiry. Retries may
gather evidence; they must not turn a first-attempt failure into an unreported pass.

## Gate Selection

| Change area | Required additions beyond the host gate |
|---|---|
| Pure core/theme/scene math | Focused unit/property tests; CPU goldens if pixels change |
| Text shaping/editor | Multiscript/IME tests, bundled-font CPU goldens, GPU text goldens |
| Widget/layout/theme visuals | Semantic interaction tests plus CPU and T400 golden catalog |
| Engine/wgpu/render lifecycle | CPU-oracle tests, T400 headless suite, surface lifecycle smoke |
| Desktop shell | Desktop presentation/resize/DPI/IME/manual visual gate |
| Android shell/template/drive | Android target compile, emulator host-GPU matrix, relevant physical-device gate |
| iOS shell/template/drive | macOS target/scaffold gate and relevant physical-iOS gate |
| Navigation/input/accessibility | Headless semantic tests plus emulator/device workflow tests |
| Plugin platform backend | Conformance tests, target compile, real platform service/device gate |
| CLI/scaffold/build | Relevant ignored end-to-end build test |
| TUI | Engine tests, affected snapshots, live-terminal manual gate when terminal behavior changes |
| Performance-sensitive path | Functional gates plus affected S1-S8 protocol scenarios |

## Failure Triage

Classify a rendering failure before changing a baseline:

1. **Environment:** wrong adapter, missing device node, KVM unavailable, font or locale drift,
   emulator/system-image/driver update.
2. **Infrastructure:** boot timeout, ADB disconnect, capture corruption, stale app data, readiness
   signal failure.
3. **Backend:** device loss, shader/pipeline failure, gfxstream/driver crash, CPU/GPU divergence.
4. **Framework:** scene, layout, text, theme, input state, or lifecycle defect.
5. **Intentional change:** reviewed product/design update requiring explicit baseline promotion.

Always retain metadata, logs, expected/actual/diff images, and the exact command line for
non-environment failures. A baseline update is the last step, not the first debugging action.
