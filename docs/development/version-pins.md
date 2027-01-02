# Version-Pin Policy

Where each pin row lives, and the rules that bind every pin: toolchain, lockfiles, wgpu backends,
duplicates.

Owning crates: workspace root, `frust-gpu`, standalone workspaces

Read when: touching a `[workspace.dependencies]` pin, a lockfile, or the toolchain file.

## Version-Pin Policy

Pinned versions in `[workspace.dependencies]` (and the Gradle/SPM equivalents) are deliberate, not
floating. **Pins are LAW**: never bump one independently, and re-run that pin's tripwire after
touching it. The pin rows themselves — pin, rationale, tripwire — live with the unit that owns them:

| Pins | Owner |
|------|-------|
| `wgpu`, `image`, `vello_common`/`glifo`, `vello_cpu` (the test oracle and `frust-text-raster`'s runtime rasteriser: a bump re-runs that crate's goldens and re-measures its size limits), `parley_engine`/`fontique`/`parlance`, the oracle backends' `yeslogic-fontconfig-sys`/`windows-link` | [RENDER_DEVELOPMENT.md](../RENDER_DEVELOPMENT.md) |
| `reactive_graph`/`any_spawner`/`tokio`, `clean-signals`, `accesskit` + adapters, `frust-hotpatch`'s crate-local `libloading`/`memmap2`/`memfd`/`subsecond-types` | [CORE_DEVELOPMENT.md](../CORE_DEVELOPMENT.md) |
| `ndk-context`, `objc2*` (Foundation/Security/LocalAuthentication/UIKit/QuartzCore/CoreText/CoreFoundation/BackgroundTasks; `frust-coretext` also takes the CoreFoundation, CoreGraphics and CoreText ones), `androidx.camera`, `openiap-google`/`OpenIAP`, `keyring-core`, `arboard` (one pin, three consumers — `frust-clipboard`, `frust-shell-desktop`'s clipboard route, `frust-tui` — so its row carries a tripwire per consumer), `rfd`, `fluent-rs`, `icu` (2.2/2.3), `icu_experimental`, `jiff`, `icu_list`, `sys-locale`, `reqwest`/`rustls`/`webpki-roots`; the AI unit's `ort` (exact, frust-owned, its own `rust-version` 1.92) and `ureq` | [PLUGINS_DEVELOPMENT.md](../PLUGINS_DEVELOPMENT.md); `ort`/`ureq`: [AI_ARCHITECTURE.md](../AI_ARCHITECTURE.md) |
| `muda`, `windows-sys` (desktop shells' native menu-bar/Win32 bindings; `objc2-app-kit` rides the objc2 pin family above); web shell tier: `wasm-bindgen` (0.2.128 minimum in the published crates; =0.2.128 exact in apps and `crates/frust-testing` — must equal the host `wasm-bindgen-cli`), `wasm-bindgen-futures`, `js-sys`/`web-sys`, `web-time` (every crate in the web graph, not only the shell), `console_log`, `console_error_panic_hook`, `wasm-bindgen-test` (=0.3.78 exact — crate-local, bumps in lockstep with `wasm-bindgen`); the Android embedding's `androidx.window` (`window` and `window-java` 1.5.1, together) | [SHELLS_DEVELOPMENT.md](../SHELLS_DEVELOPMENT.md) |
| `notify`, `rmcp`, `axum`, `base64`, `tokio-util`, `icns`, the hot-patch builder's `object`/`ar`/`gimli`/`rustc-demangle`/`pdb` (+ `cargo-packager`/`winresource`, external-tool/template-side, not `[workspace.dependencies]`) | [CLI_DEVELOPMENT.md](../CLI_DEVELOPMENT.md) |
| `ratatui`/`crossterm`/`ansi-to-tui`, `toml_edit` | [TUI_DEVELOPMENT.md](../TUI_DEVELOPMENT.md) |
| The Rust toolchain itself (`rust-toolchain.toml`: stable 1.100.0 with `rustfmt` + `clippy`) | this section, rule below |

The rules below bind every pin, wherever its row lives:

- **The toolchain is a pin too.** `rust-toolchain.toml` names the exact stable release the gates run
  on (rustup installs it on first use). Bump it in its own change, only after workspace clippy `-D
  warnings` and `scripts/ci/hotpatch-canary.sh` (*Test*) pass on the candidate: an auto-update once
  failed every gate on new lints, and the hot-patch builder relies on toolchain output shapes no
  contract fixes.
- `examples/huddle` and `plugins/clean-signals-frust` are each a **standalone package** (own
  `[workspace]` root/`Cargo.lock`, excluded from the root `[workspace]`), depending on the
  `clean-signals` core crate from crates.io (see [CORE_DEVELOPMENT.md](../CORE_DEVELOPMENT.md)), not
  a path dep. Every consumer, including `crates/frust-drive/templates/app`'s clean-signals scaffold
  variant, must declare the identical version requirement or Cargo builds two crate identities;
  change all three sites together. Neither manifest can use `{ workspace = true }`; gate each from
  its own directory (*Test*'s standalone chain above).
- **Never run a blind `cargo update`.** After any pinned-dependency manifest change, run `cargo
  generate-lockfile`, then confirm `cargo build --workspace --locked` succeeds **before
  committing**. Removal-only changes (nothing added, no range widened) may use `cargo build`
  instead, which prunes orphaned entries (`cargo generate-lockfile` is for adding/widening); review
  the diff. **Carve-out for a duplicate-collapsing bump** (e.g. `parley_engine` aligning
  `skrifa`/`read-fonts` onto `glifo`'s copies): `cargo generate-lockfile` re-resolves unrelated
  crates, so run `cargo update -p <crate> --precise <version>` inside each of the seventeen
  workspaces, then a plain `cargo metadata` for missing path-dep edges; audit every lock diff's
  `name`/`version` lines. **Carve-out for a security patch update** (a fixed release for an
  advisory, or the successor of a yanked version, inside an unchanged manifest requirement). Same
  command, one crate at a time, in every one of the seventeen workspaces whose lockfile carries the
  crate; take the smallest fixed release unless the owner decides otherwise. Audit each lock diff,
  re-run that pin's tripwire, remove the matching `deny.toml` `ignore` entry in the same change,
  then run `scripts/ci/advisories.sh` (every tracked lockfile). An exact-pin or major move follows
  the pin row's tripwire with an owner decision instead. `plugins/llm` is outside the seventeen (no
  job in `.github/workflows/ci.yml` builds it), but `scripts/ci/advisories.sh` checks its lockfile,
  so a security patch to a crate it carries is applied there too.
- **wgpu's GPU backends route per target; the `30.0.1` pin stays workspace-owned.** The
  `[workspace.dependencies]` row carries only `std`/`parking_lot`/`wgsl`; `crates/frust-gpu`'s
  `[target.'cfg(...)'.dependencies]` tables add `metal` (apple), `vulkan` (other unix: Android,
  Linux) and `dx12`+`vulkan` (windows). Every wgpu user (`frust-engine`, `frust-render`,
  `frust-testing`, `frust`'s `gpu` feature) depends on `frust-gpu` unconditionally, so it is the
  single choke point — never add a backend back to the row (it re-unions across every target).
  Moving features between row and tables is not a bump, but target-only crates can still enter
  `Cargo.lock`: review the diff and verify with `cargo tree -e features --target <triple> -p
  frust-gpu`.
- Run `cargo tree -d` after any manifest change to catch duplicate versions. Every workspace uses
  resolver 3 (a fresh resolve prefers versions whose MSRV fits `rust-version`).
- Android deps (`jni`, `ndk`, `ndk-sys`, `android_logger`) are target-gated
  (`--target *-linux-android`) but appear in `Cargo.lock` on all platforms (expected, not drift).
  `libc` (unpinned `0.2`) is the same shape. The `jni` row (`"0.22"`) cannot drop to 0.21:
  `android-activity` resolves 0.22.4 and `frust-plugin`'s bridge uses
  `JavaVM::attach_current_thread_for_scope`. A second copy, `jni 0.21.1`, rides `accesskit_android`.
