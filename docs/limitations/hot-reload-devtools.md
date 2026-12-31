# Limitations: Hot reload and devtools

Hot patching, the in-app devtools service, metrics, Windows hot-run constraints and the
rebuild-panic notice.

### `devtools-ios-physical-forward-deferred` — the devtools client can't reach a physical iOS device

**Observed**: `frust-drive`'s devtools client connects directly over localhost (desktop, and
iOS Simulator, which shares the host's loopback) and forwards through `adb` for a physical
Android device. There is no equivalent for a physical iOS device — no forwarding helper
exists, so a client cannot reach the in-app debug service on one.

**Applies to**: `frust drive`/`frust-tui` devtools sessions targeting a physical iOS device.
Desktop and both simulators/emulators are unaffected.

**Why accepted**: physical-iOS forwarding needs `usbmuxd` (or an equivalent), which was left
out of the first version by decision rather than discovered as a gap.

**Evidence**: `frust-drive` has no `usbmuxd` or `iproxy` path; its devtools client connects over
localhost or through `adb` only.

### `devtools-screenshot-not-supported-v1` — the devtools `screenshot` method is unimplemented

**Observed**: the protocol declares a `screenshot` method (`Capability::Screenshot`,
result `{ png_base64 }`), but `DevtoolsBackend::screenshot`'s default — which every shell's
backend implementation inherits — returns `BackendError::NotSupported`, which the wire
reports as `RpcError::NOT_SUPPORTED`. `frust-mcp`'s `screenshot` tool tries this capability first,
falls back to `adb screencap` for an Android session, and otherwise returns a clear in-band
refusal, so today only Android sessions can be screenshotted through it: desktop and iOS Simulator
sessions have no fallback.

**Applies to**: every shell in v1; no backend overrides the default. Through `frust-mcp`'s
`screenshot` tool, desktop and iOS Simulator sessions.

**Why accepted**: v1 scoped the wire shape for a future capability without shipping the
capture path; the method and capability flag exist precisely so a client can detect support
per-app rather than guessing, once a backend does implement it. The MCP tool picks the capability
up automatically once a backend implements it, with no MCP-side change needed.

**Evidence**: `crates/frust-devtools/src/backend.rs`'s `DevtoolsBackend::screenshot` default;
`crates/frust-devtools-protocol/src/method.rs`'s `screenshot` doc comment;
`crates/frust-mcp/src/tools/diagnosis.rs`'s `screenshot` decision chain.

### `hotpatch-windows-fixed-base-no-aslr` — Windows x64 hot runs load the app and every patch DLL at fixed bases without ASLR

**Observed**: a debug hot run on an x64 MSVC target links the fat exe with `/DYNAMICBASE:NO
/BASE:0x10000000` and patch n's DLL with `/DYNAMICBASE:NO` at its own base, 0x20000000 +
(n-1)*0x10000000, so the app under a hot run and every patch it loads sit at predictable addresses
with ASLR off. Two constraints force it: the stub turns each base data symbol a patch references
into a COFF absolute symbol, which holds 32 bits, so base data must sit below 4 GiB; and the runtime
reads a Windows image's slide as its load address minus the in-memory `ImageBase`, which the loader
rewrites when it relocates an image, so the slide always reads 0 and only an image loaded at its
link-time base can be checked. A patch DLL the loader relocates anyway (its base already taken)
fails the patch-anchor check: the patch is refused and the app restarts. lld-link refuses
`/DYNAMICBASE:NO` on ARM machines (ARM64, ARM64EC, ARM64X, ARMNT), so an ARM line keeps ASLR and
its patches are refused: ARM64 Windows never hot-patches. Bases at or above 4 GiB (patch 15 on) were not
exercised.

**Applies to**: Windows debug hot runs only: the fixed-base flags are added only by a hot run's fat
link and its thin patch links, so a plain `frust run`/`frust build`, and every release build, keep
ASLR.

**Why accepted**: the exposure is a debug developer build on the developer's own machine, for the
length of one hot run, and a collision fails closed (restart, never a patch applied at the wrong
slide). Reading a relocated image's slide from its base-relocation data instead of `ImageBase`, and
resolving base data without 32-bit absolute symbols, are the reopen path.

**Evidence**: `crates/frust-drive/src/hotpatch/fat_link.rs` (`DYNAMIC_BASE_OFF`, `FAT_IMAGE_BASE`,
`PATCH_IMAGE_BASE_FIRST`, `PATCH_IMAGE_STRIDE`, `ASLR_ONLY_MACHINES`, `fixed_base_args_at`);
`crates/frust-drive/src/hotpatch/stub.rs` module doc; `crates/frust-hotpatch/src/anchor.rs`'s
Windows `image_containing` and `crates/frust-hotpatch/src/patch.rs`'s patch-slide check;
`examples/hotpatch-spike/RESULTS.md` `## Stage 3: Windows gate (H3-03)` (Known limits seen, row G's
base addresses: no relocation in 41 patch loads) and `### Stage 3 re-run (H3-03b)` (30 patched
runs).

### `hotpatch-windows-patch-file-acl` — on Windows the patch DLL lands with an inherited ACL, is loaded by path, and is never removed

**Observed**: the app-side hardening of a written patch is unix-only. On unix `write_patch_file`
creates the patch directory `0700` and each patch file `0600` (reset exactly after the umask), and
the `patch_file` hand-off checks owner, mode, size and SHA-256. On Windows each patch DLL is
written fresh (`create_new`, after removing any existing entry) to
`%LOCALAPPDATA%\frust-hotpatch\patch-<pid>-<id>.dll` with the ACL that per-user directory
inherits, closed, then `LoadLibrary`'d by path, with no deny-write share held across the
close-to-load window, so a process able to write that directory could swap the file before it
loads. The `patch_file` hand-off is not offered, so every patch travels as base64 `patch_chunk`s
even over loopback (~600 ms per 1.28 MB patch, load included). The app's removal after the load
fails for a loaded DLL (`Access is denied. (os error 5)`), so the copies accumulate: 45 files,
57,368,064 bytes after the Stage 3 gate, and nothing deletes them when the process exits.

**Applies to**: Windows debug hot runs only.

**Why accepted**: a default `%LOCALAPPDATA%` grants only the user, SYSTEM and Administrators, and a
process already running as the same user could attach a debugger to the app anyway, so the window
reaches nothing new unless `LOCALAPPDATA` is redirected somewhere with a looser ACL. Hardening the
written file and its close-to-load window, removing the accumulating copies and moving off the
chunk-only transport are follow-up work.

**Evidence**: `crates/frust-shell-common/src/devtools.rs` (`write_patch_file`'s `cfg(unix)` arms,
`HotState::attempt`, the unix-only `patch_file`); `crates/frust-paths/src/lib.rs`'s `cache_dir`
(`%LOCALAPPDATA%` on Windows); `examples/hotpatch-spike/RESULTS.md` `## Stage 3: Windows gate
(H3-03)`, Known limits seen (patch copies, transport).

### `hotpatch-windows-pdb-layout-align-blind` — the Windows layout gate admits an alignment-only type edit

**Observed**: on Windows the hot run's layout gate (`hotpatch::pdb_layout`) reads type layouts from
the PDB's CodeView type records, which state no alignment, so every entry records alignment 0 and
its hash covers only the record kind, size and field list. An edit that changes only a type's
alignment, such as adding `#[repr(align(16))]` to a struct whose size is already a multiple of 16
and whose field offsets do not move, leaves the entry unchanged and the patch is admitted, although
the patched code may then assume an alignment the running process's existing values do not have.
The DWARF gate on every other target hashes `DW_AT_alignment` where the DWARF states one, so it
sees the same edit.

**Applies to**: Windows (MSVC) hot runs only.

**Why accepted**: an alignment-only edit to a live type is rare in a hot-reload loop, every other
layout change (size, offsets, field types, variants) is still refused, and CodeView carries no
alignment for the gate to read. An alignment source beside the PDB is the reopen path.

**Evidence**: `crates/frust-drive/src/hotpatch/pdb_layout.rs` module doc (alignment 0) and
`crates/frust-drive/src/hotpatch/layout.rs` (`DW_AT_alignment` in the DWARF hash);
`examples/hotpatch-spike/RESULTS.md` `## Stage 3: Windows gate
(H3-03)`, Known limits seen (not exercised by the gate's rows).

### `metrics-macos-desktop-unimplemented` — `frust-drive::metrics`'s desktop collector is Linux-only

**Observed**: the desktop metrics collector reads `/proc`/`/sys` directly and only compiles a real
implementation for Linux; on every other desktop OS, macOS and Windows included, every fetch returns
`MetricsError::Unsupported` at runtime rather than failing to build.

**Applies to**: every non-Linux desktop session. Linux desktop (the dev/CI platform) and Android
are both fully supported.

**Why accepted**: a deliberate no-new-dependency decision — `sysinfo` was the obvious option and
was dropped to keep `frust-drive` free of the added dependency; a native source for macOS
(e.g. `host_statistics`/IOKit) or Windows is deferred.

**Evidence**: `crates/frust-drive/src/metrics/desktop.rs`'s module doc ("Linux-only... the macOS
gap is tracked as a `docs/LIMITATIONS.md` entry"); its `cfg(not(target_os = "linux"))` arm returns
`MetricsError::Unsupported`.

### `devtools-android-per-app-network-toggle` — the in-app service silently fails to bind when an app's network access is off

**Observed**: on Android (notably MIUI/HyperOS and other vendor skins with a per-app network
toggle), if an app's "network access" is disabled in App info, its uid is firewalled at the kernel
(eBPF owner-match) level. Every socket operation — **including a `127.0.0.1` loopback bind** —
returns `ECONNREFUSED (os error 111)`, so the devtools `Service::start` fails and no discovery
line is ever logged. The manifest's `INTERNET` permission still reads as *granted*: the vendor
toggle is a separate runtime layer that overrides it, and there is **no SELinux denial** to point
at. The symptom in the workbench is DevTools sitting on "waiting for a discovery line…" forever.

**Applies to**: any Android device whose per-app network access has been turned off for the app
under inspection; independent of build flavor and of the granted `INTERNET` permission.

**Why accepted**: it is a device/OS policy, not something the framework can or should override —
an app that the user has firewalled must stay firewalled. The service already logs the failure
(`frust-devtools: service did not start: <reason>`), and the TUI now surfaces that reason on the
DevTools screen (see below) instead of an eternal wait. The fix is operational: enable the app's
network access, then relaunch.

**Evidence**: reproduced on a Xiaomi 12 (2026-08-10) — `Service::start` returned `ECONNREFUSED`
and a bare `toybox nc` loopback listener as the app's uid failed identically while a shell-uid
listener succeeded, with no `avc: denied` for any socket/bind class; enabling network access made
the discovery line appear immediately. Surfacing path: `frust-devtools-protocol`'s
`FAILURE_PREFIX`/`parse_failure_line`, `frust-shell-common::devtools::start`'s failure log, and
`frust-tui`'s `DevtoolsState::start_error` (rendered on the Discovering screen).

### `no-hot-reload-restart-is-a-rebuild` — hot patching covers in-place code edits only; every restart is a full rebuild + relaunch

**Observed**: a debug `frust run --watch` (the desktop preview, `-d <Android device>` or `-d <booted
iOS simulator>`) and the TUI's 'Watch: hot patch on save' on the same targets hot-patch a save into
the running process: the changed workspace-member crates are replayed, thin-linked into a patch
image and applied over devtools, and the CLI prints `patched in <n> ms` (the TUI a `✓ patched`
toast) with the PID and every component's `State` kept. The `frust/hotpatch` feature is switched on
for the hot run's own fat build only, never by default. On the desktop, `--no-hot`, a
profile/release build or a `--features` passthrough keeps the plain relaunch loop; `--watch -d`
refuses a non-Debug build or extra features (`run_watch_on_device`), so `--no-hot` is the only flag
that picks the device relaunch loop; a hot run whose setup fails, or that reports it cannot patch,
falls back to that loop too, watching only `src/` and `Cargo.toml`. A compile error leaves the
running app untouched. Anything a patch cannot carry prints `restart required: <reason>`, never
`patched`, and the app is relaunched from a fresh fat build with State reset. The reasons
(`RestartReason`) fall into five classes:
- *Layout or identity*: a replayable type's layout differs from the accepted set (`LayoutChanged`,
  from the host's L3 gate over DWARF (Mach-O/ELF) or PDB type records (Windows), or a mismatch the
  app reports), or a component's `State` changed type (`StateTypeChanged`).
- *Build-input or path-dependency edit*: a manifest, build script, cargo config or toolchain file
  (`BuildInputChanged`), or a file of a path dependency outside the workspace (a local framework
  checkout included) that cannot replay (`PathDependencyChanged`). On the desktop a captured path
  dependency replays with its dependents under the L3 gate; the restart remains for Android and
  the iOS simulator (which do not capture non-members), proc macros, path packages without a lib
  target, uncaptured ones and a crate name clashing with a member. Evidence:
  `examples/hotpatch-spike/RESULTS.md` `## H5-01: path-dependency replay` (a pass-through
  `RUSTC_WRAPPER` rebuilds 0 of 27 canary units) and the canary's non-member crate.
- *Budget*: patch images are never unloaded, so one process loads at most 64 patches or 96 MiB of
  patch images by default, set by `frust.toml`'s `[hotpatch]` `patches`/`bytes` (`Budget`).
- *Protocol or outcome failure*: no `HotPatch` capability, a non-loopback endpoint, a failed
  devtools call, a refused patch, a reply lost after `apply_patch` (`PatchOutcomeUnknown`: the
  patch may be live), stale code still calling a replaced seam, an unmappable missed seam key, or
  a patch no component ran.
- *Builder refusal*: anything the builder does not recognise fails closed (`BuilderUnsupported`).

The first patch of a hot run is slower than steady state: a few hundred ms more on the desktop
(run 1 at 1551 ms against a 1362 ms steady median in the milestone-1 re-run), and ~5.3-5.5 s
against ~1.45 s on Windows. `R` / 'Restart session', MCP's `restart_app` and DAP's
`frustRestart` are full rebuild + relaunch with State reset (Flutter's hot restart, never
in-process); a device restart reruns build → install → launch (see
`tui-device-stop-app-termination-residual`). `restart_app`
and `frustRestart` bypass the TUI's `restart_session_at`, so their replacement session starts
unwatched. In the TUI, every hot-capable launch runs hot; `r` hot-patches now (the manual apply),
and a run with 'Auto-apply on save' off is a supported hot run with no watcher. Turning Watch on
for a session launched without a hot run makes the next save a plain relaunch into a hot session.
`r` compares file modification times with the last patch, so a tool that preserves mtimes or a clock
step can hide an edit; saving the file again makes it visible.

The memory-safety argument is the host's: L1 erases each component's view inside the hot function
(`build_erased`), so the seam's boundary types are layout-fixed, and L3 refuses any patch whose
types differ from the accepted layouts. The app's L2 witness (`SeamWitness`, written by the image
that created a component's state) is a backstop with two limits. It covers only a component hosted
in its own erased `Box<dyn Widget>`; one held inline by a generic container (`Either`, or an app
`View` whose `Element` embeds a child element) is covered by L3 alone. And on a witness mismatch the
creator's `Box<C::State>` is leaked (`mem::forget`, never dropped or freed by another image) and the
run restarts: one `C::State` per mismatched widget, once. A state-layout mismatch also drops that
component's `use_effect` effects, and it keeps none for the rest of its life.

**Applies to**: hot patching on debug builds for macOS and Linux desktop, Windows x64 MSVC (the
layout gate reads PDB type records, and the devtools token comes from the OS CSPRNG,
`BCryptGenRandom`, so `Capability::HotPatch` answers the same gate as on every other host), Android
arm64-v8a and the iOS simulator. A physical iOS device (a loaded patch would need code signing) and
the web shell (`frust-hotpatch` is a `compile_error!` on wasm32) are not watched at all; Windows
ARM64 and other Android ABIs never patch. The Windows residuals are
`hotpatch-windows-fixed-base-no-aslr`, `hotpatch-windows-patch-file-acl` and
`hotpatch-windows-pdb-layout-align-blind`. The restart semantics apply to every restart entry point
across `frust-tui`, `frust-cli`, `frust-mcp` and `frust-dap`.

**Why accepted**: a patch is applied only where the host can show the running types are unchanged;
anything else restarts rather than risk memory unsafety. The median save→frame of a patch is
13.5-38.5% of the restart median on macOS desktop, Android arm64, Windows x64 and the iOS
simulator; Linux desktop is covered for correctness by the CI canary
(`scripts/ci/hotpatch-canary.sh`) with no measured ratio. The inline-host gap is closed
by L3 on every hot target, and closing it in-app would need a witness check on every `event`,
`layout` and `paint`. In-process hot restart (State reset without a relaunch) is still out of reach:
`frust::run` takes the root `Component` by value, once; it runs under the shell's root `Owner`,
which lives for the whole process and is never disposed; and `ReactiveRuntime` sits in a
process-lifetime `OnceLock` that is never torn down.

**Reopen path**: hot restart needs `frust::run`'s by-value root replaced with a factory closure, a
disposable root `Owner`, a resettable `ReactiveRuntime` and a devtools `restart` method. A physical
iOS device needs signed patch delivery; the web shell needs a wasm32 patch loader.

**Evidence**: `examples/hotpatch-spike/RESULTS.md`: `## Milestone 1 re-run (R3-04)` (desktop macOS:
save→frame ~1.4 s, 26.8% of the restart median; `### Latency breakdown (why 1.4 s, not 493 ms, and
not 2.2 s)`; TUI Watch leg), `## Stage 2 re-run (H2-07)` (Pixel 5, Android arm64: ~2.9 s, 21.4%),
`### Stage 3 re-run (H3-03b)` under `## Stage 3: Windows gate (H3-03)` (Windows x64 MSVC: A 1468
ms, 13.5% of 10861 ms; the PDB gate refused D2 and D4), `## Stage 4: iOS simulator gate (H4-03)` (A
1694 ms, 38.5% of 4395 ms). `crates/frust-drive/src/hotpatch/session.rs` (`RestartReason`,
`Budget`); `crates/frust-drive/src/hotpatch/layout.rs` and `pdb_layout.rs` (L3);
`crates/frust-core/src/hotpatch.rs` (`build_erased`, `SeamWitness`) and
`crates/frust-core/src/component.rs` (`ComponentWidget`'s witness checks and `Drop` leak);
`crates/frust-widgets/src/either.rs` (inline arms); `crates/frust-cli/src/commands/run.rs`
(`WATCH_DEVICE_REJECTION`); `crates/frust-tui/src/engine/session_view.rs` (`supports_watch`);
`crates/frust-hotpatch/src/lib.rs` (wasm32 `compile_error!`); `crates/frust/src/lib.rs`
(`pub fn run<C: Component>`); `crates/frust-reactive/src/runtime.rs` (`static RUNTIME`);
`scripts/ci/hotpatch-canary.sh` (Linux and macOS canary).

### `rebuild-panic-notice-scope` — the rebuild-panic notice covers only mobile debug builds and only build or rebuild panics

**Observed**: a panic in the app's build closure or in a view's build or rebuild poisons the root,
and the next rebuild replaces the tree with a notice (the first build included). Outside that:

- The notice appears only on Android and iOS in unwinding (debug) builds. The desktop shell has no
unwind boundary around rebuild, so the process exits at the panic; a web panic traps; release
profiles abort.
- An app that calls `android_app!` or `ios_app!` directly, not through `app!`, gets a blank notice
unless it installs one, and the testing driver installs none.
- A panic in an event handler, layout, paint, semantics, a focus callback or a final the root runs
over the app state does not poison the root. A second panic while one is unwinding aborts the
process.
- Poisoning is permanent: a hot patch does not clear it, and only a restart recovers.
- The old tree's teardown runs against an element the failed rebuild may have half changed, so
some subtrees may be dropped without their own teardown.
- The default notice's closing line says the previous tree was torn down even after a first-build
panic, where there was none.

A root `native_scaffold` does release the native chrome when the poisoned root is torn down.

**Applies to**: every app. The notice on a device has been seen on one iPhone only; Android, a
notice longer than the screen, a native scaffold at the root and a root build that panics after
start were not checked.

**Why accepted**: the root's diff is the one place made an unwind boundary. A half-diffed tree and
whatever the panic left half-done in the state are not built from again, and release builds abort
by profile.

**Evidence**: `crates/frust-core/src/app/rebuild.rs` (`build_and_diff`, `replace_with_notice`,
`drop_old_tree`); `crates/frust/src/rebuild_notice.rs` (`CLOSING`, `notice`);
`crates/frust/src/lib.rs` (`__install_rebuild_failure_notice`, `app!`); root `Cargo.toml`
(`[profile.release]` `panic = "abort"`); `plugins/native-widgets/src/api/scaffold.rs`
(`tearing_down_a_poisoned_root_releases_the_chrome`);
[manual-tests-mobile-ui.md](../shells/manual-tests-mobile-ui.md).
