# Current Coverage: Framework, Source-Scan Gates and Known Gaps

The non-pixel test inventory, the source-scan conformance gates, tooling and plugin tests, and the
known gaps.

Owning crates: workspace-wide; `frust`, `frust-widgets`, `frust-shell-*`, `frust-cli`,
`frust-drive`, `plugins/*`

Read when: looking for the test that already covers an area, a failing conformance gate, or the CI
scope of a change.

## Current Coverage

The repository already contains substantial non-pixel coverage:

- Unit tests across every framework layer, with the largest suites in `frust-widgets`,
  `frust-drive`, `frust-tui`, and `frust-core`.
- `examples/huddle/tests/`: GPU-free screen, workflow, input, navigation, async, and architecture
  integration tests driven through `RenderRoot`.
- `crates/frust/tests/` and `crates/frust/src/testing/`: facade-level interaction and text-input
  integration, plus the `frust::testing` `Tester` driver's own tests.
- `crates/frust-widgets/src/item_strip.rs` (unit tests), `crates/frust-widgets/tests/item_strip.rs`
  and `crates/frust-widgets/src/physics/snap_points.rs` (unit tests): the item strip's layout, snap
  alignment, `pad_ends`, item commands and re-anchoring at rest, and the `SnapPoints` target rule
  (nearest at rest; never behind the travel direction on a fling).
- `crates/frust/tests/item_strip.rs` (`test-support`): the item strip through `Tester` — a tapped
  chip centres, a fling settles with a chip centred, only `pad_ends` lets the first chip centre, and
  a vertical drag over the strip scrolls the page. Run `cargo test -p frust-ui --features
  test-support --test item_strip`.
- `crates/frust/tests/baseline_row.rs` (`test-support`): five headless `Tester` tests of a row
  aligned on its first-line text baselines: label, number and unit share one baseline, a custom
  widget joins the line, a child without a baseline top-aligns, a padded text stays aligned, and a
  rebuild that changes the number's size re-aligns.
  `crates/frust-widgets/tests/baseline_forwarding.rs` pins which wrappers
  forward. Run `cargo test -p frust-ui --features test-support --test baseline_row`.
- `crates/frust/tests/comment_density_budget.rs`: source-scan gate over `crates/frust-core`;
  comments stay at most 25 % of any region of 80+ lines, `///`/`//` runs at most 12 lines, `//!`
  runs at most 24, and per-file caps only tighten. Run `cargo test -p frust-ui --test
  comment_density_budget`.
- `crates/frust/tests/thread_local_budget.rs`: source-scan gate over `crates/*/src` and
  `plugins/*/src`; every `thread_local!` static must be listed with a class in
  `crates/frust/tests/thread_local_budget/<crate>.txt` (`other.txt` for unlisted crates), and each
  list's `budget android <N>` caps its crate's Android-linked statics (Android keeps one pthread key
  per static, see `android-thread-local-key-limit`). When it fails, fold the new state into the
  crate's per-thread struct or use `frust::thread_slot!`; add a list line only for a static that is
  test-only, platform-only or a plugin, and raise a budget only with the device key count. Run
  `cargo test -p frust-ui --test thread_local_budget`.
- `crates/frust/tests/menu_dispatch_conformance.rs`: two source scans, so the Linux runner checks
  the macOS and Windows shells it cannot compile (only `frust-shell-desktop`'s `app_handler.rs`
  calls `push_menu_event`; both native shells implement `take_menu_activation` and
  `native_accelerator`), plus, under `test-support`, the facade-level menu path: a chord with no
  native menu, an accelerator replayed into a focused `text_input`, a pointer activation, modal
  masking and menu chords in `shortcut_hints()`. Run `cargo test -p frust-ui --features
  test-support --test menu_dispatch_conformance`.
- `crates/frust-shell-android/tests/hardware_keys.rs` and
  `crates/frust-shell-ios/tests/hardware_keys_contract.rs`: source scans of the mobile hardware-key
  path no cargo gate compiles (Kotlin, Swift, the C header, the hand-written JNI export): both
  export signatures, the `KeyAction`/`KeyVerdict` codes against `frust_shell_common::hardware_key`,
  the Android offer order and gating (every press offered before the IME, the declined and left
  Enter and Escape rules, system keys never offered, the text fallback), the iOS answer for a left
  press, that only the iOS view controller overrides presses
  and each override reaches `super`, and every site that releases held keys. The mapping and routing
  are unit tests in `frust-shell-common`. Run `cargo test -p frust-shell-android --test
  hardware_keys` and `cargo test -p frust-shell-ios --test hardware_keys_contract`.
- `crates/frust-tui/tests/snapshots.rs`: terminal rendering snapshots using ratatui's `TestBackend`
  and `insta`.

- `frust-cli` and `frust-drive`: command construction, project mutation, device selection,
  preflight, process supervision, and ignored scaffold/build end-to-end tests.
- Plugin conformance tests using file/fake backends, with platform secret-store and biometric
  behavior kept as explicit hardware gates.
- `plugins/native-widgets`: the shared runtime/component/`api::mount`/demo-lifecycle dispatch, diff,
  and lifecycle contract is host-tested through a per-platform stand-in context/view pair, but that
  stand-in — and the runtime, component, mount and demo tests built against it —
  is `#[cfg]`-compiled only on a host with **no** platform arm at all (`not(any(target_os =
  "android", target_os = "ios", target_os = "macos"))`); each platform arm swaps in its own real
  context/view types instead. So `cargo test --workspace` on a macOS runner exercises none of that
  layer — Linux/Windows/web hosts are the only ones that do — while every platform's
  `Cargo.toml`-target compile gate (`docs/DEVELOPMENT.md` § Test) still type-checks the real arm.
  See [NATIVE_WIDGETS_ARCHITECTURE.md](../NATIVE_WIDGETS_ARCHITECTURE.md).
- `plugins/permissions`: host tests for the feature gating, the frozen Android/iOS code contract
  (`codes.rs`, pinned against the Kotlin host by `tests/kotlin_contract.rs`) and the Apple arm
  (`cargo test -p frust-permissions --all-features`); the prompts themselves are manual device gates
  ([PLUGINS_DEVELOPMENT.md](../PLUGINS_DEVELOPMENT.md)'s Permissions manual test).
- `plugins/file-dialogs`: host tests for filters, the cancel token, the chunked export, the folder
  walk and the iOS bookmark codec, plus `tests/kotlin_contract.rs`, which pins the Rust code
  contract against `FrustFileDialogsHost.kt`; the dialogs, grants and restart legs are manual device
  gates ([PLUGINS_DEVELOPMENT.md](../PLUGINS_DEVELOPMENT.md)'s File-dialogs manual test).
- `benchmarks/`: deterministic scenario logic, harness parser tests, and the S1-S8 cross-framework
  device protocol.

Known gaps are tracked by the comprehensive-testing feature plan:

- No emulator-provisioning script in this repository, no screenshot-baseline comparison, and no full
  lifecycle matrix. `scripts/testing/android-smoke.sh` (see § Android Emulator GPU Lab) covers
  automated launch, device-state normalization (wake/dismiss-keyguard), and a best-effort black-band
  visual probe against an attached device or emulator, but does not provision one.
  `scripts/testing/ios-duo-poses.sh` walks the iPhone Duo simulator poses and captures one
  screenshot per pose for a person to read, with no assertions (see
  [manual-tests-mobile-ui.md](../shells/manual-tests-mobile-ui.md)).
- No GPU-runner or device CI. `.github/workflows/ci.yml` runs the CPU gates on pull requests, and on
  pushes to `main` only when a `Cargo.lock`, `rust-toolchain.toml` or `ci.yml` itself changes (fmt,
  clippy, workspace tests, the standalone workspaces, commit hygiene, the `hotpatch-feature-gate`
  and macOS/Linux `hotpatch-canary` jobs (the Linux one covers the ELF cross-unit DWARF reader), and
  the Windows `hotpatch-windows` job under § Required Host Gate; aggregate `ci-ok` is the required
  check). A change that touches only Markdown files or `docs/` skips that workflow:
  `.github/workflows/docs.yml` runs the commit-hygiene and documentation-budget guards alone and
  reports the same `ci-ok`, so tests that read a Markdown file (template packaging, plugin package
  conformance, doc-heading checks) run on the next code change; run `cargo test --workspace` locally
  before editing a file one of them reads. `.github/workflows/android-smoke.yml` is manual dispatch
  only and is not part of the required check; every run so far has failed before the emulator starts
  (the pinned emulator action collides with the runner image's SDK directory).
- Accessibility and several platform plugin paths remain manual physical-device gates.
