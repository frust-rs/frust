# Desktop, iOS, Physical Devices, Tooling and Packaging

The manual desktop, iOS and physical-device checks, and which test layer owns tooling, plugins and
FFI.

Owning crates: `frust-shell-desktop`, `frust-shell-ios`, `frust-testing` (iOS Simulator suite),
`frust-drive`, `frust-cli`, `frust-tui`, `plugins/*`

Read when: a change reaches a window, a Simulator or a physical device, or touches a CLI, template
or plugin backend.

## Desktop, iOS, and Physical Devices

### Desktop

The native offscreen suite does not exercise presentation. Relevant desktop changes still require
surface create/configure/acquire/present, resize, DPI, focus, IME, input, background wake, and
surface-loss coverage. A virtual display may automate window screenshots, but it is a separate T4
suite and must not replace T2/T3 headless rendering.

Held input has a manual desktop check on each OS: a modifier held through a drag shows on its
details; a hold binding ends on its key's release, through auto-repeat and across a window switch
(released on focus loss); every `CursorIcon` shape shows (the playground's Pointer page has the two
diagonal shapes, `NwseResize` and `NeswResize`, and a drag area that shows Grab on hover, the arrow
while a press is armed and Grabbing once the drag starts); and wheel chords map as
SHELLS_ARCHITECTURE.md's Desktop scale gestures and Modifiers bullets say. Synthetic input has
passed it on macOS desktop, Chrome and Safari; Windows and Linux have no recorded run.

Pointer leave and overlay focus have one too: hover tint clears, a tooltip closes and the cursor
resets to the arrow when the pointer leaves the window (desktop and the web canvas); a slider drag
survives leaving it and a release outside ends it; shadcn, Material, beUI and Glyph overlays close
on Escape with no click, Tab stays inside a pushed modal, a shortcut behind a dialog does not fire,
a tooltip never takes focus, and an idle open dialog costs no CPU. Synthetic CGEvent input has
passed it on macOS 27.2.1 and Chrome 158; focus returns to the opener only where the opener is a Tab
stop (see LIMITATIONS.md), the file-drop hover highlight needs a hand drag and is unchecked, and
Windows and Linux have no recorded run.

### iOS

Linux can only run host logic and Android target gates. macOS must run iOS compile/scaffold gates.
The Simulator's Metal feature set (`Apple2`) renders correctly under `frust-engine`, which needs
neither `COMPUTE_SHADERS` nor `INDIRECT_EXECUTION` — the pair the deleted vello-classic tier
required and this GPU lacks ([known-issues.md](../development/known-issues.md)'s iOS Simulator
entry). `frust-testing`'s `#[cfg(target_os = "ios")]` suite
(`crates/frust-testing/tests/ios_sim.rs`, gate `engine-p6-ios-simulator-renders`, re-verified on
wgpu 30.0.1 by `engine-p8-wgpu30-ios-simulator-renders`; recipe in
[compile-and-manual-gates.md](../development/compile-and-manual-gates.md)) drives `EngineRenderer`
directly against the booted Simulator's own adapter and compares seven unit-corpus cases against the
embedded `testing/goldens/cpu/` baseline (compiled in via `include_bytes!`, since the Simulator
process has no filesystem path back to this checkout) — this is a device-run comparison, not a new
committed golden class. Physical iOS devices remain required for VoiceOver, IME, lifecycle,
refresh-rate, and secure-storage/biometric gates.

### Physical Android

At minimum, release testing should cover one modern Qualcomm/Adreno device and one materially
different driver/OEM family when available. Physical devices own validation of OEM Vulkan drivers,
high-refresh behavior, real keyboards, TalkBack, biometrics/Keystore, thermal behavior, process
death, and background restrictions. Emulator success is necessary but not sufficient.

## Tooling, Plugins, and Packaging

Use the owning test layer:

- `frust-drive`: fake `ProcessRunner` unit tests plus narrowly scoped real-tool end-to-end tests.
- `frust-cli`: argument/dispatch tests, scaffold content tests, profile-sync tripwires, and ignored
  real Cargo/Gradle/Xcode build gates. Behaviour that only exists while the process is *dying* (the
  release-signing file's signal-time cleanup) is covered by spawning the compiled binary against a
  faked toolchain — a stub `rustup`/`cargo` on `PATH`, a `JAVA_HOME` holding a stub `java`, and a
  `gradlew` that sleeps — then signalling its process group: real signals, no SDK, and fast enough
  to stay in the default gate rather than behind `--ignored`.
- `frust-tui`: engine/update tests and terminal snapshots at normal, narrow, and minimum sizes;
  retain manual terminal restoration and live mouse/keyboard checks.
- Templates: render, parse, and compile generated projects; Android and iOS host projects must
  remain syntactically valid.
- Plugins: run the shared conformance contract against every fake/file backend, then
  platform-specific device gates for Keychain, Keystore, preferences, biometrics, cancellation,
  lockout, and process restart.
- FFI: keep no-unwind guards, null/invalid-handle behavior, UTF-16 conversion, and fixed JNI/C
  symbol names covered by host-testable helpers and target compile gates.

Never put secrets, signing keys, biometric data, device identifiers, or raw user content into golden
artifacts or CI logs.
