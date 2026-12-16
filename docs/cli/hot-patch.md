# Hot Patch: Capture, Replay, Gates and Link

The host-side hot-patch builder and session, and the `run --watch` loop that drives it.

Owning crates: `frust-drive`, `frust-cli`

Read when: changing `frust-drive::hotpatch`, `HotSession`, the watch scope, the layout or seam
gates, or a hot-patch target.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `frust-drive::hotpatch` (capture) | The hot-patch builder, a port of dioxus-cli's that depends on no framework crate and fails closed (`HotpatchError::BuilderUnsupported`) on any argument or record shape it does not understand; its artifacts live under `<target>/frust-hotpatch/`. `capture`: the `frust` binary doubles as cargo's `RUSTC_WORKSPACE_WRAPPER` and as rustc's linker, persisting each workspace member's rustc invocation (environment filtered to an allowlist, records owner-only) under a capture scope (hashed from canonical feature names, so its fingerprint is key-independent, while the hot-patch build's cargo arguments are mapped). A desktop hot run whose graph has local non-member path packages with a lib also writes their list (`non-members.json`, hashed into the scope name) and sets `RUSTC_WRAPPER` beside the workspace wrapper: it records only the listed packages' libs and passes every other crate (registry crates, build scripts) through unrecorded, and a listed package with no record yet has its cargo fingerprint busted so its compile reaches the wrapper; `link_intercept` records the link line and either emits an empty object (no-link) or forwards to the real linker (proxy, Android's NDK clang); `fat_link` links the base image itself, every built rlib's objects force-loaded so no function a later patch may reference is dropped, and the anchor symbol exported |
| `frust-drive::hotpatch` (replay) | `graph` reads `cargo metadata` into the `PathClass` a changed path falls in (replayable source, local non-member, build input) and the (package, target) `ReplayUnit`s to rebuild in order; a captured non-member's lib is a replay unit and the dependents cascade follows every local package's edges up to the tip, while `LocalNonMember` stays the class of an uncaptured non-member, a proc macro, a package without a lib and a crate name clashing with a member (each answers `RestartRequired`); `replay` reruns their captured rustc invocations — a non-image lib replays rlib-only (`replay_args_rlib_only`), while the image unit replays as `cdylib` + `rlib` (`replay_args_image`, never the staticlib) since on Android it is the tip lib's `cdylib`, whose intercepted link supplies the thin link's arguments (the iOS simulator's tip capture keeps every crate type: Xcode links the staticlib). The desktop graph is read for the host triple (`cargo metadata --filter-platform`), so a dependency gated to another platform is never an edge; a local non-member with neither a capture record nor an rlib on the image's link line is outside the tip's closure rather than a dependent that fails closed. |
| `frust-drive::hotpatch` (gates) | The host decides admissibility before anything is sent: `layout` is the layout gate, DWARF type fingerprints of replayed objects (Mach-O/ELF; type references resolve across compile units, and a non-member rlib holding no code or data is left out of the base table) checked against the hot run's accepted-layout set; `pdb_layout` is the same gate read from PDB type records on Windows, run right after the thin link (see [LIMITATIONS.md](../LIMITATIONS.md) `hotpatch-windows-pdb-layout-align-blind`); `seams` is the seam-identity gate, refusing a component whose `State` type changed. Each object's DWARF is read once, in parallel; a tip object whose SHA-256 matches bytes already accepted is skipped (new bytes are always gated) and seam candidates are cached per object digest. |
| `frust-drive::hotpatch` (link) | `symbols` parses the base image's symbol table once per hot run for a supported `Target` (`Os` `MacOs`/`Linux`/`Windows`/`Android`/`IosSim`; a physical iOS device, GNU Windows, 32-bit and other architectures are refused at triple parse); `stub` builds the object binding every symbol a patch leaves undefined to the running process's own copy; `thin_link` links one owner-only patch library per accepted change; `jump_table` maps base to patch addresses by name for the wire's `JumpTableWire`. `pe` reads PE images' symbols from their own PDB; Windows links through `rust-lld -flavor link` at fixed image bases with ASLR off (`FAT_IMAGE_BASE`, then `patch_image_base` per patch) because the runtime reads a relocated Windows image's slide as 0: a patch DLL the loader moved off its base is refused and the run restarts, and Windows on ARM, where lld-link keeps ASLR mandatory, never patches — see [LIMITATIONS.md](../LIMITATIONS.md) `hotpatch-windows-fixed-base-no-aslr` and `hotpatch-windows-patch-file-acl`. A GNU-flavor patch exports only the anchor (a `patch-<n>.exports` version script): the runtime reads no other dynamic symbol of a patch. |
| `frust-drive::hotpatch` (devices) | `android` (arm64-v8a): the fat build through cargo-ndk outside Gradle with the `cdylib` link proxied, staged into `jniLibs` before `assembleDebug`, every patch uploaded stripped over `adb forward` (the app memfd-loads it); `ios_sim`: Xcode's own link of `Runner` is the fat image, adopted rather than relinked (force-load response file, anchor export, `ENABLE_DEBUG_DYLIB=NO`), with any running instance `simctl terminate`d before launch. Each device's session directory carries its serial or udid |
| `frust-drive::hotpatch::session` | `HotSession`, one running app per hot run: `start_desktop` (Debug only, full debuginfo required) fat-builds, links, seeds the accepted-layout and accepted-seam sets, spawns the image directly and attaches over devtools; `on_change` classifies, replays, gates, checks the app's pending records and the patch budget, stubs, thin-links, and uploads (or hands off by file on a loopback desktop app) and applies — answering an `Outcome` (`Patched`, `NoChange`, `CompileFailed`, `RestartRequired(RestartReason)`). Sets merge only on `applied: true` with no layout mismatch; once a hot run answers a restart it sends nothing more. Wire shape: [DEVTOOLS_ARCHITECTURE.md](../DEVTOOLS_ARCHITECTURE.md). Every patch that reaches the compile appends one `hot patch timings:` line (compile, gate, symbols, link, upload, apply, total, patch bytes, table entries) to `patch-timings.log` in the run's directory, also available as `HotSession::last_timings`. |

## Data Flow

- `run --watch`: the desktop preview, or with `-d` an Android device or an iOS simulator (a physical
  iOS device, `-d web` and any other device are refused, as are `--profile`/`--release` and
  `--features` with a device). A Debug run is **hot** by default (`--no-hot` opts out): a
  `HotSession` starts, the watcher covers the shared `frust_drive::hotpatch::watch` scope
  (`WatchSet`, `watch_set_in`, `WATCH_DEBOUNCE` and the one `is_relevant` path rule, also used by
  the TUI; it covers every source tree, out-of-`src/` target root and build input the graph can
  classify, the project root's toolchain and `.cargo` files included), and each debounced burst goes
  to `on_change` — a replayable change (on the desktop, a captured path dependency's too) prints
  `patched in N ms (k components rebuilt)`, one that cannot be patched (a build input, an uncaptured
  path dependency, a path-dependency edit on Android or the iOS simulator, a gate refusal) prints
  `restart required: <reason>` and relaunches, a compile error leaves the app untouched. A start
  that cannot be hot prints its reason once and falls back to the kill-and-relaunch loop, which is
  also what `--no-hot` and a non-Debug or `--features` desktop run use. See
  [LIMITATIONS.md](../LIMITATIONS.md) `no-hot-reload-restart-is-a-rebuild`.

## Key Types

| Type | Purpose |
|------|---------|
| `HotSession` / `Outcome` / `RestartReason` | `frust-drive::hotpatch::session`'s per-run hot-patch session, its per-change answer, and the typed reason a change needs a fresh launch — `frust-cli`'s `--watch` prints an `Outcome`'s text, `frust-tui`'s Watch toasts it (see [TUI_ARCHITECTURE.md](../TUI_ARCHITECTURE.md)) |
