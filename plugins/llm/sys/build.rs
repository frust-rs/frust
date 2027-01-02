//! Builds llama.cpp and its `mtmd` vision library from the `llama.cpp` submodule as static
//! archives and prints the link lines. Uses no network and never runs git.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The iOS deployment target of the frust iOS scaffold
/// (`crates/frust-drive/templates/app/ios.tmpl`), used when `IPHONEOS_DEPLOYMENT_TARGET` is unset.
const IOS_DEPLOYMENT_TARGET: &str = "15.1";
/// The macOS minimum of the frust macOS scaffold, used when `MACOSX_DEPLOYMENT_TARGET` is unset.
const MACOS_DEPLOYMENT_TARGET: &str = "11.0";
/// The frust Android floor. Lower platforms are raised to it: cargo-ndk defaults to 21, where
/// llama.cpp does not compile (`posix_madvise` arrived with API 23).
const ANDROID_PLATFORM: u32 = 29;
/// The instruction-set baseline every arm64-v8a device runs.
const ANDROID_ARM_ARCH: &str = "armv8-a";

/// NDK locations, in lookup order.
const NDK_VARS: [&str; 4] = [
    "CARGO_NDK_ANDROID_NDK",
    "ANDROID_NDK_HOME",
    "ANDROID_NDK",
    "NDK_ROOT",
];

/// API level variables, in lookup order. cargo-ndk 4 puts the ABI name in the first and the level in
/// the second, so a value that is not a level is skipped.
const PLATFORM_VARS: [&str; 2] = ["CARGO_NDK_ANDROID_PLATFORM", "ANDROID_PLATFORM"];

/// One section per function and object, so an ELF linker can drop what an app does not use.
const SECTION_FLAGS: &str = "-ffunction-sections -fdata-sections";

/// The parts of the submodule the build reads; a change in any of them reruns the build.
const SOURCES: [&str; 8] = [
    "CMakeLists.txt",
    "LICENSE",
    "cmake",
    "ggml",
    "include",
    "src",
    "tools/mtmd",
    "vendor",
];

/// Static archives in link order: each one only needs symbols from those after it.
/// `vendor-hash` and `vendor-wuffs` are `mtmd`'s private dependencies.
const ARCHIVES: [&str; 7] = [
    "mtmd",
    "llama",
    "vendor-hash",
    "vendor-wuffs",
    "ggml",
    "ggml-cpu",
    "ggml-base",
];

fn main() {
    let source = PathBuf::from(var("CARGO_MANIFEST_DIR")).join("llama.cpp");
    println!("cargo:rerun-if-changed=build.rs");
    for entry in SOURCES {
        println!("cargo:rerun-if-changed=llama.cpp/{entry}");
    }
    assert!(
        source.join("CMakeLists.txt").is_file(),
        "the llama.cpp submodule is missing; from the repository root run: \
         git submodule update --init --checkout --depth 1 plugins/llm/sys/llama.cpp"
    );

    let target = var("TARGET");
    let os = var("CARGO_CFG_TARGET_OS");

    let mut config = cmake::Config::new("llama.cpp");
    config
        // Release in every cargo profile: an unoptimised ggml is tens of times slower, which makes
        // a debug build of an app unusable.
        .profile("Release")
        .define("CMAKE_BUILD_TYPE", "Release")
        // CMake owns the target flags. The `cc` crate's defaults would repeat them with another
        // deployment target on Apple platforms.
        .no_default_flags(true)
        .define("CMAKE_POSITION_INDEPENDENT_CODE", "ON")
        // Upstream only asks git for version strings. Empty paths stop it from being found, so
        // the result does not depend on the surrounding repository.
        .define("CMAKE_DISABLE_FIND_PACKAGE_Git", "ON")
        .define("GIT_EXECUTABLE", "")
        .define("GIT_EXE", "")
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("LLAMA_BUILD_COMMON", "OFF")
        .define("LLAMA_BUILD_TESTS", "OFF")
        .define("LLAMA_BUILD_TOOLS", "OFF")
        .define("LLAMA_BUILD_EXAMPLES", "OFF")
        .define("LLAMA_BUILD_SERVER", "OFF")
        .define("LLAMA_BUILD_APP", "OFF")
        .define("LLAMA_BUILD_MTMD", "ON")
        .define("LLAMA_CURL", "OFF")
        .define("LLAMA_OPENSSL", "OFF")
        .define("LLAMA_LLGUIDANCE", "OFF")
        // Only `mtmd`'s video helper uses it, to run an external ffmpeg.
        .define("LLAMA_SUBPROCESS", "OFF")
        .define("GGML_OPENMP", "OFF")
        .define("GGML_BLAS", "OFF")
        .define("GGML_NATIVE", on_off(target == var("HOST")))
        // Builds `mtmd` and what it links; the default target would also install.
        .build_target("mtmd");

    match os.as_str() {
        "macos" => {
            apple(&mut config);
            config.define(
                "CMAKE_OSX_DEPLOYMENT_TARGET",
                knob("MACOSX_DEPLOYMENT_TARGET")
                    .unwrap_or_else(|| MACOS_DEPLOYMENT_TARGET.to_owned()),
            );
        }
        "ios" => {
            apple(&mut config);
            ios(&mut config, &target);
        }
        "android" => android(&mut config),
        "linux" => {
            config.cflag(SECTION_FLAGS).cxxflag(SECTION_FLAGS);
        }
        _ => panic!("frust-llm-sys supports macOS, iOS, Android and Linux, not `{target}`"),
    }

    let build = config.build().join("build");

    let mut archives = ARCHIVES.to_vec();
    if is_apple(&os) {
        archives.insert(archives.len() - 1, "ggml-metal");
    }
    for name in archives {
        let file = format!("lib{name}.a");
        let directory = find_directory(&build, &file).unwrap_or_else(|| {
            panic!(
                "the llama.cpp build produced no {file} under {}",
                build.display()
            )
        });
        println!("cargo:rustc-link-search=native={}", directory.display());
        println!("cargo:rustc-link-lib=static={name}");
    }

    match os.as_str() {
        "android" => link_android_cxx(),
        "linux" => println!("cargo:rustc-link-lib=stdc++"),
        _ => {
            for framework in ["Foundation", "Metal", "MetalKit", "Accelerate"] {
                println!("cargo:rustc-link-lib=framework={framework}");
            }
            println!("cargo:rustc-link-lib=c++");
            link_clang_runtime(&os, &target);
        }
    }
}

fn is_apple(os: &str) -> bool {
    matches!(os, "macos" | "ios")
}

/// The flags every Apple target shares.
fn apple(config: &mut cmake::Config) {
    config
        .define("GGML_METAL", "ON")
        .define("GGML_METAL_EMBED_LIBRARY", "ON")
        .define("GGML_ACCELERATE", "ON");
}

/// iOS device and simulator.
fn ios(config: &mut cmake::Config, target: &str) {
    let arch = match var("CARGO_CFG_TARGET_ARCH").as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("frust-llm-sys does not support iOS on `{other}`"),
    };
    let simulator = is_simulator(target);
    config
        .define("CMAKE_SYSTEM_NAME", "iOS")
        .define("CMAKE_SYSTEM_PROCESSOR", arch)
        .define("CMAKE_OSX_ARCHITECTURES", arch)
        .define(
            "CMAKE_OSX_SYSROOT",
            if simulator {
                "iphonesimulator"
            } else {
                "iphoneos"
            },
        )
        .define(
            "CMAKE_OSX_DEPLOYMENT_TARGET",
            knob("IPHONEOS_DEPLOYMENT_TARGET").unwrap_or_else(|| IOS_DEPLOYMENT_TARGET.to_owned()),
        );
}

/// Android through the NDK's own CMake toolchain file.
fn android(config: &mut cmake::Config) {
    let arch = var("CARGO_CFG_TARGET_ARCH");
    assert!(
        arch == "aarch64",
        "frust-llm-sys supports only the arm64-v8a ABI on Android, not `{arch}`"
    );
    let platform = PLATFORM_VARS
        .map(knob)
        .into_iter()
        .flatten()
        .find_map(|value| value.trim_start_matches("android-").parse().ok())
        .unwrap_or(ANDROID_PLATFORM)
        .max(ANDROID_PLATFORM);
    // Set in full, which keeps cargo-ndk's CFLAGS out: their `--target` would override the
    // toolchain file's. `-g0` undoes the toolchain file's `-g`, which multiplies the archive sizes.
    let flags = format!("{SECTION_FLAGS} -g0");
    config
        .define(
            "CMAKE_TOOLCHAIN_FILE",
            ndk().join("build/cmake/android.toolchain.cmake"),
        )
        .define("ANDROID_ABI", "arm64-v8a")
        .define("ANDROID_PLATFORM", format!("android-{platform}"))
        .define("ANDROID_STL", "c++_static")
        // Becomes `-march=` for the CPU kernels.
        .define(
            "GGML_CPU_ARM_ARCH",
            knob("GGML_CPU_ARM_ARCH").unwrap_or_else(|| ANDROID_ARM_ARCH.to_owned()),
        )
        // Upstream's Android instructions turn it off: llamafile does not support Android.
        .define("GGML_LLAMAFILE", "OFF")
        .define("CMAKE_C_FLAGS", &flags)
        .define("CMAKE_CXX_FLAGS", &flags);
}

fn ndk() -> PathBuf {
    // Every variable is read, so each one is registered for a rerun.
    let found = NDK_VARS.map(knob).into_iter().flatten().next();
    let ndk = PathBuf::from(found.unwrap_or_else(|| {
        panic!(
            "no Android NDK: build with cargo-ndk or set one of {}",
            NDK_VARS.join(", ")
        )
    }));
    assert!(
        ndk.join("build/cmake/android.toolchain.cmake").is_file(),
        "{} is not an Android NDK: it has no build/cmake/android.toolchain.cmake",
        ndk.display()
    );
    ndk
}

/// The Intel simulator triple carries no `-sim` suffix.
fn is_simulator(target: &str) -> bool {
    target.ends_with("-sim") || target.starts_with("x86_64")
}

/// Links clang's runtime, for the `__isPlatformVersionAtLeast` behind ggml-metal's `@available`
/// checks. rustc links with `-nodefaultlibs`, and fat LTO can drop the copy in `std` before the
/// archives ask for it.
///
/// `-bundle` leaves it out of a `staticlib`: Xcode links its own.
fn link_clang_runtime(os: &str, target: &str) {
    let platform = match os {
        "macos" => "osx",
        _ if is_simulator(target) => "iossim",
        _ => "ios",
    };
    // `DEVELOPER_DIR` selects the Xcode whose clang answers.
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    let output = Command::new("xcrun")
        .args(["clang", "--print-resource-dir"])
        .output()
        .unwrap_or_else(|error| panic!("cannot run xcrun clang: {error}"));
    assert!(
        output.status.success(),
        "`xcrun clang --print-resource-dir` failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let resources = String::from_utf8_lossy(&output.stdout);
    let directory = Path::new(resources.trim()).join("lib/darwin");
    let file = format!("libclang_rt.{platform}.a");
    assert!(
        directory.join(&file).is_file(),
        "no {file} under {}",
        directory.display()
    );
    println!("cargo:rustc-link-search=native={}", directory.display());
    println!("cargo:rustc-link-lib=static:-bundle=clang_rt.{platform}");
}

/// Links the NDK's static C++ runtime.
///
/// The two archives are copied out of the sysroot first: that directory also holds `libc.a`, and a
/// search path to it would let the final link pick the static libc over the device's.
fn link_android_cxx() {
    let prebuilt = ndk().join("toolchains/llvm/prebuilt");
    let sysroot = fs::read_dir(&prebuilt)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", prebuilt.display()))
        .flatten()
        .map(|host| host.path().join("sysroot/usr/lib/aarch64-linux-android"))
        .find(|directory| directory.is_dir())
        .unwrap_or_else(|| panic!("no aarch64 sysroot under {}", prebuilt.display()));
    let out = PathBuf::from(var("OUT_DIR")).join("cxx");
    fs::create_dir_all(&out).expect("create the C++ runtime directory");
    println!("cargo:rustc-link-search=native={}", out.display());
    for name in ["c++_static", "c++abi"] {
        let file = format!("lib{name}.a");
        let from = sysroot.join(&file);
        fs::copy(&from, out.join(&file))
            .unwrap_or_else(|error| panic!("cannot copy {}: {error}", from.display()));
        println!("cargo:rustc-link-lib=static={name}");
    }
}

/// The directory below `root` that holds `file`. CMake generators disagree on the layout.
fn find_directory(root: &Path, file: &str) -> Option<PathBuf> {
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        if directory.join(file).is_file() {
            return Some(directory);
        }
        pending.extend(
            fs::read_dir(&directory)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir()),
        );
    }
    None
}

fn on_off(value: bool) -> &'static str {
    if value { "ON" } else { "OFF" }
}

/// A variable cargo always sets for build scripts.
fn var(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("cargo did not set {name}"))
}

/// An optional user setting; changing it reruns the build.
fn knob(name: &str) -> Option<String> {
    println!("cargo:rerun-if-env-changed={name}");
    env::var(name).ok().filter(|value| !value.is_empty())
}
