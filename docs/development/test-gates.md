# Test: The Verify Gate and Feature Gates

The standard verify gate, the standalone-workspace gates, and the non-default-feature and CI gates
that ride beside it.

Owning crates: workspace root, standalone workspaces under `examples/`,
`plugins/clean-signals-frust`

Read when: running or changing the verify gate, adding a standalone workspace, or a feature-gated
arm.

## Test

```bash
# Standard verify gate (run before considering any change done):
cargo build --workspace --locked \
  && cargo test --workspace \
  && cargo clippy --workspace --all-targets -- -D warnings \
  && cargo fmt --check
```

`frust-drive`/`frust-tui` ride this gate automatically (root workspace members); so do the five
design-system plugin crates (`plugins/{glyph,material,cupertino,shadcn,beui}`); `cargo fmt --check`
uses rustfmt's defaults apart from the root `rustfmt.toml`, which pins `edition` and `style_edition`
to 2024 (the standalone workspaces inherit it). The root command builds default features only, so
the `bundled-fonts`-off arm (frust-glyph/frust-material/frust-shadcn) and `complex-scripts`-off arm
(frust-text; a per-crate `-p` run outside frust-text/frust-ui builds it without) are covered by:

```bash
cargo test -p frust-text --no-default-features && cargo test -p frust-glyph -p frust-material -p frust-shadcn --no-default-features
cargo clippy -p frust-glyph -p frust-material -p frust-shadcn --no-default-features --all-targets -- -D warnings
```

`ScrollView`/`ListView`'s default scroll feel is platform-adaptive
(`frust_widgets::physics::default_physics`): Android → Clamping+Stretch, every other host →
Bouncing+Translate ([WIDGETS_ARCHITECTURE.md](../WIDGETS_ARCHITECTURE.md)). A host `cargo test
--workspace` run therefore only exercises the non-Android (Bouncing) arm; the choice is a
`cfg!(target_os = "android")` expression, so both arms compile on every host, but the Android arm
runs only in an Android build.

Additionally run:

```bash
(cd examples/huddle && cargo test && cargo clippy --all-targets -- -D warnings) \
  && (cd examples/playground && cargo test \
        && cargo clippy --all-targets -- -D warnings && cargo fmt --check) \
  && (cd examples/native-widgets-demo && cargo test \
        && cargo clippy --all-targets -- -D warnings && cargo fmt --check) \
  && (cd examples/showcase && cargo test \
        && cargo clippy --all-targets -- -D warnings && cargo fmt --check) \
  && (cd examples/design-system-sample && cargo test \
        && cargo clippy --all-targets -- -D warnings && cargo fmt --check) \
  && (cd examples/material3-demo && cargo test \
        && cargo clippy --all-targets -- -D warnings && cargo fmt --check) \
  && (cd examples/beui-demo && cargo test \
        && cargo clippy --all-targets -- -D warnings && cargo fmt --check) \
  && (cd plugins/clean-signals-frust && cargo test && cargo clippy --all-targets -- -D warnings)
```

All eight gate from their own directory rather than `-p` from the repo root, being standalone
workspaces excluded from the root one (*Version-Pin Policy*) — the same shape `examples/shadertoy`,
`examples/glyph-catalog`, `examples/onnx-vision`, `examples/web-gallery` and `examples/web-spike`
gate under, per their own READMEs (the latter two against the wasm32 target). `huddle` and
`clean-signals-frust` take `clean-signals` from crates.io, so no local sibling checkout is needed.
`design-system-sample` additionally needs `cargo tree -e features -i frust-ui -p sample-app` (from
its own directory) to print **no** `frust-ui feature "..."` line except `complex-scripts`, which its
workspace entry enables — the out-of-tree-realism check that this workspace resolves `frust` exactly
as a real third-party design-system crate would, with nothing re-enabled by feature unification (its
dev-dependency `test-support` feature is absent from that normal graph). Separate from `frust build
apk`/`run`'s pipeline gate (*Run*).

**Non-default features are not compiled by the chain above.** `frust-gpu` and `frust-engine` are
plain (non-feature-gated) dependencies of `frust-render`, so their host-only tests already ride
`cargo test --workspace`; their adapter-pinned real-GPU arms are separate `--ignored` commands — see
[RENDER_DEVELOPMENT.md](../RENDER_DEVELOPMENT.md)'s GPU Substrate / Golden Oracle Tests sections.
`frust-native-widgets`' `demo-components` is a composite `NativeComponent` demo of real
JNI/UIKit/AppKit view construction, shipped inside the plugin rather than in
`examples/native-widgets-demo` (whose Composite page merely switches it on) because an app crate
cannot implement that trait without raw `jni`/`objc2-ui-kit`/`objc2-app-kit` deps the plugin does
not re-export; three builds compile it — `examples/native-widgets-demo`'s standalone gate above
(which enables it unconditionally, so it builds and lints on every host), the Android/iOS compile
gates below, and the macOS compile gate's darwin check below. Separately, `frust-native-widgets`'
own shared runtime/component/mount/demo-lifecycle host tests compile only on a host with **no**
platform arm (`#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]`) —
so a macOS `cargo test --workspace` run silently skips them (the runtime, component, `api::mount`
and demo tests), and Linux/Windows/web are what actually exercise that
dispatch/diff/lifecycle contract; see [TESTING.md](../TESTING.md). CI also builds the `gpu` arms:
`cargo test -p frust-shell-common --features gpu` and `-p frust-ui --features gpu`, plus clippy
(`--all-targets -- -D warnings`) for `frust-ui` and `frust-shell-desktop` with `--features gpu` and
`frust-beui` with `--features gpu-effects`. The facade's `text-raster` feature has the same two
gates, both in CI: `cargo test -p frust-ui --features text-raster --locked` and
`cargo clippy -p frust-ui --features text-raster --all-targets --locked -- -D warnings`.
`frust-native-widgets`' `test-support` feature has its own two, both in CI:
`cargo clippy -p frust-native-widgets --features test-support --all-targets --locked -- -D warnings`
and `cargo test -p frust-native-widgets --features test-support --locked`. The
advisory macOS text job (`text-oracle-macos`) also runs `cargo test -p frust-text --locked` and
`cargo test -p frust-text-raster --locked every_machine`: the image sizes that arm64 computes must
be the ones checked in. It also runs
`cargo test -p frust-coretext --locked -- --nocapture`,
`cargo test -p frust-text-raster --locked --test apple_system_han -- --nocapture`,
`cargo test -p frust-text-raster --locked --lib hvgl -- --nocapture`,
`cargo test -p frust-engine --test hvgl_provider --locked -- --nocapture` and
`cargo test -p frust-engine --lib --locked hvgl -- --nocapture`. Like the rest of that job, it runs
only when a change touches one of the paths in the job's scope step (`crates/frust-text-raster` is
one of them), and it is skipped otherwise.
`frust-database`'s `engine-turso` needs its own gate
(`cargo test -p frust-database --features engine-turso`, libclang required), and `devtools` (the
in-app debug service, [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md)) the same shape:
`cargo test -p frust-shell-common --features devtools` at minimum; `BuildMode::cargo_features()`
enables it alongside `perf-trace` for generated apps' Debug/Profile builds, never Release.
`hotpatch` (opt-in, never default) has two gates, both in CI: `bash
scripts/ci/hotpatch-feature-gate.sh` (`cargo test` + `cargo clippy --all-targets -- -D warnings` for
`-p frust-hotpatch`, then the same pair with `--features hotpatch` by manifest path for
`frust-core`, `frust-shell-desktop` and the facade, e.g. `cargo clippy --manifest-path
crates/frust/Cargo.toml --features hotpatch --all-targets --locked -- -D warnings`) and, on
macOS/Linux, `bash scripts/ci/hotpatch-canary.sh` (the desktop patch builder end to end on the
standalone `testing/hotpatch-canary` fixture: fat build, a value edit and a non-member `shared`
crate's value edit (each thin-built, L3-gated and applied in process), and a layout-changing edit to
each that must be refused; the fixture also gates from its own directory like the chain above).
Windows-only hot-patch tests: [TESTING.md](../TESTING.md).

**Render golden/oracle tests** (`frust-testing`) ride this gate's CPU arm automatically (root
workspace member); the GPU golden/calibration runs and the material3-demo standalone page-golden
gate are pinned-adapter and standalone-workspace commands respectively — see
[RENDER_DEVELOPMENT.md](../RENDER_DEVELOPMENT.md) § Golden / Oracle Tests.
