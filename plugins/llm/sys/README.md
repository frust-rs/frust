# frust-llm-sys

Raw Rust bindings to [llama.cpp](https://github.com/ggml-org/llama.cpp) and `mtmd`, its vision
library, with the `mtmd-helper.h` functions. `build.rs` compiles both from a pinned git submodule into static archives. The bindings are
unsafe C functions; a safe API belongs in a crate above this one.

The crate lives in the standalone workspace at `plugins/llm`, which the root workspace excludes, so
building Frust never compiles llama.cpp. Run its commands from `plugins/llm`.

## Pin

| | |
|---|---|
| llama.cpp tag | `b13887` |
| llama.cpp commit | `1eaa3059aaa0c7d61c950bf6a35657cec2582816` |
| bindgen | `0.73.2` |

`LLAMA_CPP_TAG` and `LLAMA_CPP_COMMIT` in `src/lib.rs` carry the same values. Upstream marks the
`mtmd` API as experimental, so expect breaking changes in it on a bump.

## Setup

Initialise the submodule once per checkout, from the repository root:

```
git submodule update --init --checkout --depth 1 plugins/llm/sys/llama.cpp
```

`.gitmodules` marks the submodule `update = none`, so a recursive clone and cargo, when an app
depends on a frust crate by git, skip it. That is why the command carries `--checkout`: without it
git skips the submodule too.

The build needs CMake and a C++17 compiler, plus Xcode for iOS or the Android NDK for Android. It
uses no network and never runs git.

```
cargo test -p frust-llm-sys
cargo ndk -t arm64-v8a build -p frust-llm-sys --release
cargo check -p frust-llm-sys --target aarch64-apple-ios --target aarch64-apple-ios-sim
```

## Targets

Any other target fails with an error that names it.

| Target | CMake settings beyond the common set |
|---|---|
| macOS | `GGML_METAL`, `GGML_METAL_EMBED_LIBRARY`, `GGML_ACCELERATE`; deployment target 11.0 |
| iOS device and simulator | as macOS; system name `iOS`; sysroot `iphoneos` or `iphonesimulator`; deployment target 15.1 |
| Android `arm64-v8a` | the NDK toolchain file; `ANDROID_STL=c++_static`; `-march=armv8-a`; `GGML_LLAMAFILE=OFF`; API level 29 or higher |
| Linux | none |

Common to all: static libraries, `CMAKE_BUILD_TYPE=Release` in every cargo profile, and
`LLAMA_BUILD_MTMD=ON`. Upstream's common, tests, tools, examples, server and app targets are off, as
are OpenMP, BLAS, curl, OpenSSL and LLGuidance. `LLAMA_SUBPROCESS=OFF` also leaves out `mtmd`'s video
helper, which runs an external `ffmpeg`.

`GGML_NATIVE` is on only when the target is the host. Such a build uses every instruction the
building machine has, so the binary may crash on an older CPU: do not distribute it.

## Link lines

Static archives, in this order: `mtmd`, `llama`, `vendor-hash`, `vendor-wuffs`, `ggml`, `ggml-cpu`,
`ggml-metal` (Apple only), `ggml-base`. `vendor-hash` and `vendor-wuffs` are private dependencies of
`mtmd`, which also decodes images with Wuffs.

| Target | System libraries |
|---|---|
| macOS, iOS | the Foundation, Metal, MetalKit and Accelerate frameworks, `c++`, and clang's runtime |
| Android | `c++_static` and `c++abi` from the NDK, linked statically |
| Linux | `stdc++` |

Clang's runtime is `libclang_rt.osx.a`, `libclang_rt.ios.a` or `libclang_rt.iossim.a`, found with
`xcrun clang --print-resource-dir`. ggml-metal's `@available` checks need it for
`__isPlatformVersionAtLeast`: rustc links without it, and a build with fat LTO, as the frust
scaffold's release profile has, drops the copy in Rust's `std`. It is not bundled into a
`staticlib`.

An Xcode project that links such a `staticlib` needs the lines in
[the crate's README](../README.md#linking), because the link lines above do not reach Xcode. A plain
`cargo build` for iOS also needs `IPHONEOS_DEPLOYMENT_TARGET=15.1` (the scaffold's Xcode phase
exports it): without it rustc links for iOS 10 and `___chkstk_darwin` is missing.

The iOS device build sets no CPU flags, so its CPU code targets the compiler's baseline for iOS
(`apple-a7`), without dot product or 16-bit float arithmetic.

On Android the C++ runtime is static, so an app packages no `libc++_shared.so`: the finished library
needs only system libraries. `build.rs` copies the two archives out of the NDK first, because their
directory also holds a static `libc.a`.

The library of a release app built with NDK 28.2 has LOAD segments aligned to 16,384 bytes, as 16 KB
pages require, with no flag from this crate. To check it:

```
llvm-readelf -lW libapp.so | grep LOAD
```

## Environment

| Variable | Effect |
|---|---|
| `CARGO_NDK_ANDROID_NDK`, `ANDROID_NDK_HOME`, `ANDROID_NDK`, `NDK_ROOT` | the NDK location; the first one set wins |
| `CARGO_NDK_ANDROID_PLATFORM`, `ANDROID_PLATFORM` | the Android API level; cargo-ndk sets it from `--platform`. Values below 29 are raised to 29 |
| `GGML_CPU_ARM_ARCH` | the Android `-march` value, for example `armv8.2-a+dotprod`. Devices without those features crash. That example evaluates prompts 1.5 to 1.9 times as fast on two phones and generates at about the same speed |
| `IPHONEOS_DEPLOYMENT_TARGET`, `MACOSX_DEPLOYMENT_TARGET` | replace the default deployment targets |
| `CMAKE`, `CMAKE_GENERATOR` | read by the `cmake` crate |

## Moving the pin

```
plugins/llm/scripts/bump.sh <bTAG>
```

The script checks the tag out in the submodule, rewrites the constants in `src/lib.rs`, regenerates
`src/bindings.rs` and `src/HEADER_SHA256`, and prints the gate commands. Then update the table above
and commit everything together. It needs libclang, and installs the pinned bindgen on first use.

`scripts/gen-bindings.sh` regenerates the bindings without moving the pin. Never edit
`src/bindings.rs` by hand: a test compares the recorded hash with the submodule's headers.

## Licences

This crate's own code is MIT OR Apache-2.0. llama.cpp is MIT: see `llama.cpp/LICENSE`. Its vendored
libraries carry their own notices in `llama.cpp/vendor` and `llama.cpp/licenses`.
