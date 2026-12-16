# Known Issues

Host, emulator and Simulator limitations that are not Frust bugs, with workarounds.

Owning crates: `frust-gpu`, `frust-engine`, `frust-native-widgets`, `frust-shell-android`

Read when: a crash or misrender on an Apple-Silicon emulator, the iOS Simulator, or macOS image
decode, or a freshly built binary that Windows refuses to run.

## Known Issues

### Android emulator GPU on Apple Silicon

An Apple-Silicon Android emulator's default (hardware) GPU path segfaults on `vkQueueSubmit` in the
emulator's gfxstream/MoltenVK Vulkan driver — an emulator/driver limitation, not a Frust bug. Use a
physical device, or boot with `-gpu swiftshader` (software Vulkan; slower but correct).

### iOS Simulator uniform-buffer alignment clamp

The Simulator's GPU (Apple2 Metal feature family) renders correctly under `frust-engine`, which
requires neither `COMPUTE_SHADERS` nor `INDIRECT_EXECUTION` (`ENGINE_REQUIRED_DOWNLEVEL_FLAGS` is
deliberately empty). One residue remains: the Simulator's Metal validation misreports its own
uniform-buffer offset alignment, so a device request there is forced back up to 256 bytes
(`frust-gpu::context`'s `effective_limits`), kept until upstream
[gfx-rs/wgpu#10189](https://github.com/gfx-rs/wgpu/pull/10189) ships (iPhone 13 mini and SE, like
every physical device, are unaffected).

### Android release build may not pick up `--define`

A `--release` Android build threads `--define`s into the `cargo ndk` compile via Gradle's
`environment(...)`, but has been observed to drop them (e.g. `FRUST_TRACE=1` missing from the
artifact). Workaround: export the same key/value pairs in the build shell first.

### macOS `DYLD_LIBRARY_PATH` shadows ImageIO's codecs, crashing any image decode

A `DYLD_LIBRARY_PATH` naming a directory that also holds Homebrew's
`libpng`/`libjpeg`/`libtiff`/`libgif` dylibs (e.g. `/opt/homebrew/lib`) makes dyld replace ImageIO's
own private PNG/JPEG/TIFF/GIF/JPEG-2000/Radiance codec dylibs by leaf-name match — case-insensitive
on APFS — leaving ImageIO's `__cg_*`-prefixed imports unbound; a bare `cargo run` then SIGBUSes at
`0xbad4007` on the first image decode (`-[NSImage
initWithData:]`/`CGImageSourceCopyPropertiesAtIndex`), no `NSApplication` required to trigger it,
and `DYLD_FALLBACK_LIBRARY_PATH` does not help (only consulted when the real path is missing).
`frust-native-widgets`' macOS `Image` control checks for the shadow first and degrades to an empty
view plus one warning instead of crashing (`plugins/native-widgets/src/controls/image.rs`'s
`shadowed_codec`); nothing else in this repo guards against it. A launcher whose dyld prunes
`DYLD_*` (`nohup`, `env`, any SIP-protected binary) never reproduces it, which is why the symptom
can look intermittent from an interactive shell that exports the variable globally. Fix: do not
export `DYLD_LIBRARY_PATH` in a shell profile; scope it per-invocation, or strip it with `env -u
DYLD_LIBRARY_PATH <cmd>`.

### Windows Smart App Control blocks a freshly built unsigned binary

With Windows 11's Smart App Control in Enforce mode, a freshly built unsigned binary (a `cargo test`
binary or a `frust`-scaffolded dev build alike) can be blocked from executing, surfacing as
`os error 4551` rather than a test failure or a launch error. Both the workspace's test binaries and
a scaffolded app's debug builds are unsigned by default. Ask for Smart App Control to be off before
building; nothing in the toolchain works around Enforce mode once it blocks a binary.
`scripts/testing/tui-windows-gate.sh` reports a blocked binary as BLOCKED rather than FAIL for this
reason. Observed on Windows 11 Pro 26200, 2026-09-24.

### Bitmap-strike color emoji: BGRA/Mask strikes and non-atlas routes

`frust-engine` draws sbix/CBDT PNG emoji through the glyph atlas; BGRA/Mask strikes and bitmap
glyphs on a non-atlas route go missing and are counted. See [LIMITATIONS.md](../LIMITATIONS.md)'s
`engine-bitmap-glyphs-gap`.
