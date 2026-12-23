# frust-paths

Shared platform-directory resolution and atomic-write helpers for Frust. It resolves data and cache directories per platform (XDG on Linux, `Library/Application Support` on macOS and iOS, `%APPDATA%` on Windows, the app files directory on Android) and provides atomic file writes. It also resolves a temporary directory and reports the free space on a volume. It is a leaf crate with no `frust-*` dependencies.

It is used by Frust's shells, by `frust-text`, and by plugins that store data. Applications reach it as `frust::paths`; only framework crates and plugins depend on this crate directly.

Documentation: <https://frust.dev>. Source: <https://github.com/frust-rs/frust>.

## Temporary directory

`temp_dir()` returns an absolute directory for temporary files, or `None`.

| Platform | `temp_dir()` |
|----------|--------------|
| Linux and other Unix, macOS, iOS | `std::env::temp_dir()` (`$TMPDIR` when set, else the platform default) |
| Windows | `std::env::temp_dir()` (`GetTempPath` family) |
| Android | `<Context.getCacheDir()>/tmp`, created on demand; `None` before the shell installs the directories or if it cannot be created |
| Web (`wasm32-unknown-unknown`) | `None` |

An empty or relative OS value (such as a relative `TMPDIR`) gives `None`. The system may empty the directory while the app is not running. Remove your own files, and create them under unique names: the directory can be shared.

## Free space

`available_bytes(path)` returns the bytes an unprivileged process can still write on the volume holding `path`, which must exist.

| Platform | `available_bytes(path)` |
|----------|-------------------------|
| Linux, macOS, iOS, Android | `statvfs` (available blocks times fragment size) |
| Windows | `GetDiskFreeSpaceExW`, the value available to the caller |
| Every other target, the web included | `Err` of kind `Unsupported` |

The value is a snapshot: still handle a failed write. On iOS it excludes space the system could purge, so it is conservative. On Apple platforms `statvfs` counts blocks in 32 bits, so a very large volume can be under-reported.

On Apple platforms, disk-space calls are a [required-reason API](https://developer.apple.com/documentation/bundleresources/app-privacy-configuration/nsprivacyaccessedapitypes/nsprivacyaccessedapitype). An app that calls `available_bytes` to check space before writing declares reason `E174.1` in its privacy manifest. Frust generates no privacy manifest.

## License

Licensed under `MIT OR Apache-2.0`, at your option. See `LICENSE-MIT` and `LICENSE-APACHE` in this directory.
