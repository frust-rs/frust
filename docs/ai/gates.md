# AI Gates and Manual Tests

The host, compile and ignored network gates and the device checklist for the AI plugins.

Owning crates: `plugins/models`, `plugins/onnx`, `examples/onnx-vision`

Read when: running or changing a gate for `frust-models`, `frust-onnx` or the vision example.

## Gates and Manual Tests

- **Host.** `cargo test -p frust-models` runs against an in-process loopback Hub and touches no
  network; `cargo test -p frust-onnx` needs only the build-time fetch. Both ride the standard verify
  gate. `examples/onnx-vision` gates from its own directory and is in CI's standalone matrix
  ([DEVELOPMENT.md](../DEVELOPMENT.md)'s Test section).
- **Mobile compile gates.** Both crates are in the C-building Android and iOS checks of
  [DEVELOPMENT.md](../DEVELOPMENT.md)'s Test section: `ring` compiles C, so Android goes through
  `cargo ndk` and iOS needs a macOS host. They type-check the Rust only; no iOS link has run.
- **Ignored network tests** (each downloads, so none runs in the gate):

```bash
cargo test -p frust-models -- --ignored                  # one live Hub download
cargo test -p frust-onnx --test vision -- --ignored      # the three catalog models, each task
cargo test -p frust-onnx --test catalog -- --ignored     # every catalog pin still resolves
(cd examples/onnx-vision && cargo test --test live -- --ignored --nocapture)
```

- **Device checklist** (release build of `examples/onnx-vision`, default `SessionOptions`; the full
  checklist and the recorded results are in its README's Device status):
  1. a fresh install lists the three catalog rows, none installed;
  2. a download shows live progress, cancels, resumes from the kept bytes and ends verified;
  3. a lost connection mid-download gives a clean error, then a resume;
  4. the three tasks on the sample, overlays right, tabs switch during a run;
  5. the three tasks on a picked photo of at least 12 MP;
  6. the median of five warm runs per task and provider, and peak memory;
  7. the app sent to the background during a run;
  8. a relaunch keeps the models; Delete returns the row to not installed.

  Only the Android leg has run: it passed on one arm64 phone with the downloads served from a host
  mirror rather than the internet. The iPhone, macOS, Linux and Windows desktop legs have not run.
  `frust-onnx`, `frust-models` and the example have never been built on Windows (MSVC), where the
  DirectML row is unrun. A face check on a real photograph is owed
  (`onnx-face-detection-unverified`). A `frust plugin add onnx` app with no hand edit has been
  built and started on Android.
- **By-hand checks, none run** (release build, on an arm64 Android phone):
  - [ ] `Accelerator::Nnapi` loads at all, and the reported provider is recorded.
  - [ ] Subject mask, faces and depth, each with CPU and with NNAPI: median of ten warm runs (the
    example's "Run 10"), first-run time, whether the output matches the CPU output by eye, and the
    reported provider.
  - [ ] One download above 2 GB with the phone's disk nearly full.
  - [ ] The same download with the server answering 429 once.
