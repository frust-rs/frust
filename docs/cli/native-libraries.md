# Native Libraries Shipped With an App

Shipping a native dynamic library beside an app or a plugin: the `frust.toml` and plugin
declaration, where each platform places the library, how the app finds it at run time, and how
`frust` builds and stages it.

Owning crates: `frust-drive` (`native_libs`, `project_wiring`, `desktop_run`, `desktop_build`),
`frust-paths` (`native`), `frust-cli`

Read when: declaring a library, changing how a lane builds, stages or packages one, or loading one
from app code.

## What It Is For

A library that must stay a separate dynamic library instead of linking into the app: a licence that
asks for a replaceable shared library, a different panic strategy or cargo profile, or a prebuilt
vendor binary. Any app can declare one, and any plugin can ship one for every app that depends on
it. A library the app can link statically needs none of this. The playground's `probe-lib`
workspace member and its `NativeLib` section (deep link `frustplay://section/NativeLib`) are the
worked example.

## Declaring a Library

In the app's `frust.toml`, one `[[native-library]]` table per library:

```toml
[[native-library]]
name = "codec"            # lowercase letters, digits, `_`; starts with a letter; at most 64
package = "codec"         # a cargo package with a cdylib target ...
profile = "probe"         # ... optional cargo profile; absent follows the build mode

[[native-library]]
name = "vendor"
[native-library.prebuilt] # ... or prebuilt files, one per target key
macos = "vendor/libvendor.dylib"
linux-x64 = "vendor/libvendor.so"
```

Exactly one of `package` or `prebuilt` is set; `profile` goes with `package` only. A `package`
library's `name` must equal the cargo artifact stem of the package (the package name with `-`
turned to `_`), and the package needs `crate-type = ["cdylib"]`. The `prebuilt` keys are
`android-arm64`, `android-arm`, `android-x64`, `ios`, `ios-sim`, `macos`, `linux-x64`,
`linux-arm64` and `windows-x64`; each path is project-relative, written with `/`, with no `..`.
A `profile` may hold only ASCII letters, digits, `-` and `_`, may not start with `-`, and may not be
`test` or `bench`; a plugin's table follows the same rule.

Unknown keys inside a `[[native-library]]` table are errors. A misspelt top-level section name
(`[[native-libary]]`) is ignored, as any unknown section is. Names are unique across the app and
every plugin, and two names that map to one iOS framework name collide too.

A plugin declares the same fields, with the same rules, in its own `Cargo.toml` as
`[[package.metadata.frust.plugin.native-library]]` (see
[external-plugins.md](../plugins/external-plugins.md)). Prebuilt paths resolve against the plugin
package directory, and a `package` library must be in the app's dependency graph or workspace.

Plugin libraries are discovered by reading the app's dependency graph with one `cargo metadata`
run and come after the app's own. A name declared twice, by the app and a plugin or by two plugins,
is an error naming both. When the read fails, every `frust build` lane (Android, iOS, desktop
bundles and installers) stops before packaging with cargo's own text and a message that native
libraries declared by plugins could not be resolved. A development run (`frust run` on desktop, an
Android device, the iOS simulator or an iOS device, and a hot session) prints one warning and stages
only the app's own libraries. A plugin whose `native-library` table is invalid is dropped by plugin
discovery in both cases.

## Where It Lands

| Platform | Placement | Name rule |
|----------|-----------|-----------|
| iOS | `Frameworks/<Name>.framework/<Name>` in the app, install name `@rpath/<Name>.framework/<Name>` | `<Name>` is the UpperCamelCase of `name` with `_` removed (`kilo_raw` is `KiloRaw`) |
| Android | `lib/<abi>/lib<name>.so` in the APK or App Bundle | staged in `build/android/jniLibs/<abi>/` |
| macOS | `Contents/Frameworks/lib<name>.dylib`, install name `@rpath/lib<name>.dylib` | |
| Linux | `lib/lib<name>.so` in the bundle directory | a `.deb` places it at `usr/lib/<binary>/lib<name>.so`, `<binary>` being the main executable's file name; an AppImage keeps `usr/bin/lib/` inside the image |
| Windows | `<name>.dll` beside the exe | |
| Web | not supported | |

## At Run Time

`frust::paths::native_library(name)` returns the path to hand to the platform loader, or `None`:

| Platform | Result |
|----------|--------|
| Android | the bare file name `lib<name>.so`, always `Some` for a valid name; a missing library is a loader error |
| iOS | `<exe dir>/Frameworks/<Name>.framework/<Name>` when the file exists |
| macOS | `$FRUST_NATIVE_LIBRARY_DIR/lib<name>.dylib` when read and present, else `<exe dir>/../Frameworks/lib<name>.dylib` |
| Linux | `$FRUST_NATIVE_LIBRARY_DIR/lib<name>.so` when read and present, else `<exe dir>/lib/lib<name>.so`, else `<exe dir>/../lib/<exe file name>/lib<name>.so` |
| Windows | `$FRUST_NATIVE_LIBRARY_DIR/<name>.dll` when read and present, else `<exe dir>/<name>.dll` |
| Web | `None` |

A name that breaks the declaration rule (a lowercase letter first, then lowercase letters, digits
and `_`, at most 64 characters) returns `None`. `FRUST_NATIVE_LIBRARY_DIR` is a development-run
mechanism: it is read on macOS, Linux and Windows only, and only when the opt-in cargo feature
`dev-native-library-dir` (`frust-paths`, forwarded as `frust/dev-native-library-dir`, in no default
set) is compiled in. The `frust` tool adds it to a desktop development launch exactly when it sets
the variable; `frust build` and installers never do, so a built or installed app ignores the
variable. The value must be an absolute path; an empty or relative one is ignored.

```rust
if let Some(path) = frust::paths::native_library("probe") {
    let lib = unsafe { libloading::Library::new(&path) }?;
    // look up symbols with `lib.get(..)`
}
```

The app loads the library; the shell does not. The library has its own copy of every dependency it
shares with the app, including the allocator, so pass data through a C ABI and free it on the side
that allocated it. Do not hand Rust types, `Box`es or `Vec`s across.

## Build Behaviour

`frust-drive` builds or copies every declared library before the platform tool runs, so Gradle and
Xcode only package what is already staged.

- **Android.** `frust build apk|appbundle` and `frust run -d <android>` run one `cargo ndk` per
  `package` library for the ABIs Gradle packages, or copy the `android-*` prebuilt file, into
  `build/android/jniLibs/<abi>/` before Gradle (after a hot session's own library stage). Before
  staging, the ABI directories this build does not target are removed from `jniLibs`, files placed
  there by hand included; within a targeted ABI's directory nothing is deleted. The library build
  does not receive the app's `--define`s or `--link-libcxx-shared`.
- **iOS.** Each library is wrapped as a framework under `build/ios/bundle/<sdk>/Frameworks`
  (`iphoneos` or `iphonesimulator`) before every `xcodebuild`, with a generated `Info.plist` and its
  install name set. A `package` library builds for the SDK's target triple; a prebuilt one uses the
  `ios` or `ios-sim` file and is skipped with a warning when it declares none (desktop and Android
  treat a missing key as an error). A library no longer declared is removed from staging, except
  after a failed graph read, which removes nothing.
- **Desktop bundles.** `frust build macos|linux|windows` builds after the app compiles and copies
  the libraries into the bundle once it is assembled. See
  [signing-and-desktop-bundles.md](signing-and-desktop-bundles.md) for signing and installers.
- **Desktop development runs.** `frust run` (plain and `--watch`) and the terminal workbench stage
  once per run into `build/desktop/run`, before the first launch (a `frust.toml` that cannot be
  parsed stops the run with the parse error; a hot session that cannot start falls back to a cold
  run that stages once first), and every launch gets
  `FRUST_NATIVE_LIBRARY_DIR` pointing there, with the `dev-native-library-dir` feature added to the
  build. A hot session stages when it starts, and its build gets the feature too. Run staging does
  not clear `build/desktop/run` when the graph read fails. For an app that declares a library,
  switching between `frust run` and `frust build` changes that feature, so the app rebuilds from
  `frust-paths` up. A relaunch or a hot patch does not rebuild the library.
  Without `-d`, `frust run` with an Android phone attached deploys to the phone; pass `-d` to name
  the desktop.
- **Android Studio and Xcode.** A build started there skips `frust`, so it packages whatever the
  last `frust build` or `frust run` staged. Rebuild a changed library through `frust` first.

### The Xcode Embed Phase

On iOS the Runner target needs the `Embed Frust bundle` script phase, which copies the staged
frameworks into `Runner.app` (and signs them in a signed build) before Xcode signs the app. New
apps carry it. For an app scaffolded earlier, the first iOS lane (`frust build ios|ipa`, or
`frust run` on a simulator or device, or the terminal workbench's iOS device run, plain or hot)
that finds a declared library adds the phase to `ios/Runner.xcodeproj/project.pbxproj` and prints
one line; later runs find it present and write
nothing. Android and desktop builds and runs never touch the Xcode project. When the dependency
graph is unreadable the phase is added only if `frust.toml` itself declares a library. A project
file the edit cannot parse is left unchanged and the error points to the manual steps in
[migrating-scaffolded-apps.md](../development/migrating-scaffolded-apps.md); the CLI stops on it,
the workbench prints it as a `warning:` line and runs on.

## Limits

- Hot patch does not cover the library; only the app's own code is patched.
- Web is not supported: there is no loader, and `native_library` returns `None`.
- The registered limits and their ids are in
  [cli-scaffolding.md](../limitations/cli-scaffolding.md): hot patch, the iOS skip of a prebuilt
  file, an unsigned macOS prebuilt library, development runs staging without plugin libraries
  when the graph cannot be read, a plugin with an invalid table dropped by discovery, and the
  Android library build's missing defines and `--link-libcxx-shared`.
