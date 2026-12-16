# Run and Web Output

Running the example apps and a generated project on desktop, devices and the browser, with the
manual visual gates.

Owning crates: `frust-cli`, `frust-drive`, `frust-tui`, `frust-shell-web`

Read when: running an app to check rendering or interaction, using `frust run`, the TUI workbench,
or the web build.

## Run

```bash
(cd examples/huddle && cargo run)
```

That is the manual visual gate for rendering/interaction/theme/navigation/text-input changes (no
automated pixel-diff test yet, so a person must look at the window) — including the check that a
background-thread wake (e.g. a timer-driven completion) renders content with zero mouse movement,
not only on an input-triggered redraw. **Design-system install gate.** Huddle's appearance settings
expose a four-way `System`/`Material3`/`Cupertino`/`Glyph` toggle; a Glyph dark+light check
(desktop, Android, iOS) plus a reduced-motion pass round out that manual gate — no automated check
exists for either. A shell with no design system installed falls back to `Theme::neutral()`.

**shadcn gallery.** `cargo run -p shadcn-demo` (a root-workspace member, so no standalone gate)
opens the `frust-shadcn` catalog's desktop gallery, the same manual-visual-gate shape as
huddle's. **material3 and beUI galleries.** `cd examples/material3-demo && cargo run` (standalone
workspace — no `-p`) opens `frust-material`'s, and `cd examples/beui-demo && cargo run` opens
`frust-beui`'s; `frust run -d <device-id>` from either directory builds/installs/launches it on
Android or iOS.

`examples/huddle` additionally builds and runs on Android and iOS, from its own directory (its own
`frust.toml`, package `it.f0x.huddle`):

```bash
cd examples/huddle
/path/to/frust build apk --debug   # debug APK via Gradle + cargo-ndk
frust run -d <device-id>           # build/install/launch/stream (Android or iOS sim/device)
```

The template `frust create` scaffolds is its own demo (a single-file Material counter: one
`Component` whose `build` is the Scaffold/app bar/FAB tree, in
`crates/frust-drive/templates/app/src/lib.rs.tmpl`) with no example counterpart to run directly in
this repo; check scaffold changes via *Template development*
([CLI_DEVELOPMENT.md](../CLI_DEVELOPMENT.md)) or the scaffold end-to-end test in *Test*.

In a generated project, `frust run [-d <device>] [--release|--profile] [--flavor <name>]` builds and
launches on a connected Android device/emulator (preflight → variant-aware `gradlew
assemble[<Flavor>]<Mode>` via cargo-ndk → `adb install`/`launch` → streamed `logcat`; release needs
the signing keystore, see Prerequisites), a booted iOS Simulator (`xcodebuild build` → `simctl
install`/`launch --console-pty`), or a physical iPhone (iOS 17+: a signed build → `xcrun devicectl
device install app`/`process launch --console --terminate-existing` — failures hint at
unlocking/pairing/Developer Mode). `run` defaults to debug (`build` defaults to release); with no
device selected it falls back to a streamed `cargo run` (desktop preview, or `--watch` below); first
Android/iOS builds take a few minutes.

**`--features <spec>` passthrough** (`run`, `build apk|appbundle|ios|ipa`; repeatable/comma-
splittable; appended after the mode's own feature selection; refused on
`build macos|windows|linux|web`; the four release lanes additionally refuse a devtools-enabling
token) is detailed in
[CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md). **High refresh-rate hints.** A generated app's iOS
`CADisplayLink` requests a 30–120Hz `preferredFrameRateRange`; Android calls
`Surface.setFrameRate()` (API 30+) — both unverifiable on the iOS Simulator or most Android
emulators (60Hz-only).

**TUI workbench.** Bare `frust` in an interactive terminal, or the explicit `frust tui`, opens the
ratatui workbench (scaffold/build/doctor/clean as supervised sessions, a fuzzy command palette, a
bootstrap wizard, Add Plugin — `?` opens the keybinding help overlay). Opening it runs device
discovery, the doctor preflight and the bootstrap report in the invoking directory, and records the
active project (cwd-detected, or a re-stamp of the persisted most-recently-opened one) in
`~/.config/frust/tui.toml`. Both stdin and stdout must be TTYs: a non-interactive bare `frust`
prints help and exits 2; a non-interactive `frust tui` errors cleanly. A per-session perf sparkline
parses `frust-perf` lines once `FRUST_TRACE` is set. `cargo test -p frust-tui` covers engine/render
logic; live-terminal gestures and a fresh-machine bootstrap walk are a **manual gate**, not CI.

## Web

```bash
frust build web [--release]      # wasm32 build -> wasm-bindgen -> optional wasm-opt -> host page
frust run -d web [--no-open]     # the same build, served at http://127.0.0.1:<port> (loopback), then blocks on Ctrl-C
frust create --platforms web     # opt-in web scaffold (crates/frust-drive/templates/app/web.tmpl; absent from the default platform set)
```

`frust doctor` checks the host's wasm32 target, `wasm-bindgen` CLI and `wasm-opt` as non-fatal
validators; its "Web" heading lists only project-dependent preflight rows — neither affects the exit
code. `[web]` `frust.toml` keys and the dev server's containment/security posture:
[CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md). **MANUAL WEB GATE** (browser matrix; no automated
pixel gate exists — a person must look): serve `examples/web-gallery` or a `--platforms web`
scaffold per its README, then run [SHELLS_DEVELOPMENT.md](../SHELLS_DEVELOPMENT.md)'s Browser manual
gate checklist (Chrome/Safari/Firefox × WebGPU/WebGL2, plus the IME legs).
