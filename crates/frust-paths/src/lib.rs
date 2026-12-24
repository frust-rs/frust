//! Shared platform-directory resolution and atomic-write helpers.
//!
//! A leaf substrate crate (like `frust-plugin`/`frust-reactive`): **zero
//! `frust-*` dependencies**. It exists to de-duplicate the XDG/platform
//! directory resolution and atomic-write logic that three desktop-facing
//! sites each independently hand-rolled:
//!
//! - `plugins/shared-preferences/src/file.rs`'s `data_dir`/`preferences_path`
//! - `plugins/secure-storage/src/file.rs`'s atomic `save` (test-only backend,
//!   but the same atomic-write shape)
//! - `crates/frust-shell-desktop/src/cache.rs`'s `cache_dir`/`save_cache_to`
//!
//! # Conventions preserved from those sites
//!
//! - **Data directory** ([`data_dir`]): iOS resolves
//!   `$HOME/Library/Application Support` (`$HOME` is the sandbox container;
//!   the XDG shape would hit the read-only container root — see
//!   [`data_dir`]'s doc). **macOS also diverges from generic Unix**, for a
//!   different reason than iOS: it resolves the platform-conventional
//!   `$HOME/Library/Application Support` as its base, but with a
//!   **read-through legacy-XDG fallback** — if `<legacy base>/<app_stem>`
//!   exists and `<new base>/<app_stem>` does not, `data_dir()` returns the
//!   *legacy* base instead (legacy base: `$XDG_DATA_HOME` if set and
//!   absolute, else `$HOME/.local/share` — what this crate resolved on
//!   macOS before it grew a dedicated arm), so existing installs keep
//!   finding their data. This probe is `app_stem()`-granular, so it serves
//!   only callers that join `app_stem()` onto the returned base (see
//!   *Per-binary namespacing* and *Legacy bases* below); it never
//!   migrates/copies/deletes anything, and XDG vars only feed the fallback
//!   probe — they do **not** override the new base on macOS. Android
//!   resolves the `Context.getFilesDir()` path the host shell installed via
//!   [`install_android_dirs`]; `HOME`/`XDG_*` are never consulted there, and
//!   the result is `None` until the shell has installed the directories.
//!   Other Unix (excluding iOS, macOS and Android) resolves `$XDG_DATA_HOME`
//!   if set *and absolute*, else `$HOME/.local/share`. Windows resolves
//!   `%APPDATA%`. Any other target, or an unresolvable environment (no
//!   `HOME`/`APPDATA`, one that is empty or not absolute, or an Android
//!   process before install), returns `None`
//!   — this crate never guesses a fallback that could silently write into
//!   the process's current directory.
//! - **Cache directory** ([`cache_dir`]): iOS resolves `$HOME/Library/Caches`;
//!   macOS resolves `$HOME/Library/Caches` too, with the same
//!   read-through legacy-XDG fallback as `data_dir` (legacy base:
//!   `$XDG_CACHE_HOME` if absolute, else `$HOME/.cache`). Android resolves
//!   the `Context.getCacheDir()` path installed via [`install_android_dirs`]
//!   (same not-yet-installed `None`, same ignored env vars). Other Unix
//!   (excluding iOS, macOS and Android) resolves `$XDG_CACHE_HOME` if set and
//!   absolute, else `$HOME/.cache`. Windows resolves `%LOCALAPPDATA%`. Same
//!   `None`-on-unresolvable contract as `data_dir`.
//! - **Absolute-validation debug log**: a set-but-relative `XDG_DATA_HOME`/
//!   `XDG_CACHE_HOME` is ignored per the XDG Base Directory spec, and that
//!   ignoring is logged at `debug` (via the `log` crate) so a misconfigured
//!   environment is diagnosable. `cache.rs`'s `cache_dir` already logged
//!   this; `data_dir`'s source sites (shared-preferences, secure-storage)
//!   did not — gaining a debug line there is an accepted, harmless
//!   behavioral delta from consolidating the two.
//! - **Per-binary namespacing** ([`app_stem`]): the current executable's
//!   file stem (falling back to `"app"` if `current_exe()` fails) — the
//!   component a caller that resolves **one directory per app** joins onto
//!   its resolved base directory so that two Frust apps on one machine never
//!   share a file. It is that convention, not a universal path component:
//!   a caller whose on-disk shape is deliberately machine-wide rather than
//!   per-app (`frust-database`'s `<data_dir>/databases/<name>.db`) joins no
//!   stem at all.
//! - **Legacy bases** ([`legacy_data_dir`]/[`legacy_cache_dir`]): the
//!   read-through fallback built into `data_dir()`/`cache_dir()` probes
//!   `<base>/<app_stem>`, so it serves only the app-stem-shaped callers
//!   above. A differently-shaped caller reads through at its own **file**
//!   level instead: resolve the legacy base from these two functions, and
//!   open the legacy file only when the new-shape file is absent and the
//!   legacy one exists (never migrating, copying, or deleting) — what
//!   `frust-database` and `frust-shell-desktop`'s pipeline cache do. Both
//!   functions return `None` on every non-macOS target, where
//!   `data_dir()`/`cache_dir()` already resolve that same location and no
//!   legacy concept exists.
//! - **Atomic write** ([`atomic_write`]): `create_dir_all` the parent
//!   directory, write to a temp file unique to this call (created with
//!   `create_new`, so a pre-placed symlink is never followed), then
//!   `rename` into place. Concurrent callers never share a temp file, so no
//!   caller-side locking is needed; concurrent writers of one path are
//!   last-rename-wins. A reader never observes a partially-written file,
//!   and a process crash mid-write leaves any previous contents intact. No
//!   fsync is done, so after an OS crash or power loss the file may be
//!   empty or truncated on some filesystems. On a failed write or rename the
//!   temp file is best-effort removed before the error is returned; a process
//!   that dies mid-write leaves its temp sibling behind. On Windows a
//!   concurrent replace of the same path can fail with `PermissionDenied`.
//!   Returns `Unsupported` on the web (`wasm32-unknown-unknown`).
//! - **Bundled native libraries** ([`native_library`]): the run-time path to pass to the dynamic
//!   loader for a library the `frust` tool bundled with the app. Pure lookup; the app does the
//!   loading. `FRUST_NATIVE_LIBRARY_DIR` is a development-run mechanism: it is read only with the
//!   `dev-native-library-dir` feature, which the `frust` tool compiles in for `frust run` and the
//!   workbench, and only when it holds an absolute path. A built or installed app ignores it.
//!
//! - **Temporary directory** ([`temp_dir`]): an absolute directory for files
//!   the caller removes itself. The OS temp directory, except on Android
//!   (`<installed cache dir>/tmp`) and the web (`None`).
//! - **Free space** ([`available_bytes`]): the bytes an unprivileged process
//!   can still write on the volume holding a path (`statvfs` on Unix,
//!   `GetDiskFreeSpaceExW` on Windows, `Unsupported` elsewhere).
//!
//! # Compat contract
//!
//! **This crate only resolves base directories and writes bytes
//! atomically — it has no opinion on a caller's on-disk file *shape*
//! (JSON, binary blob, whatever).** The exact on-disk paths/filenames a
//! caller builds on top of `data_dir()`/`cache_dir()`/`app_stem()` remain
//! that caller's own compat contract (e.g. a preferences file's exact
//! path), not something this crate can or does version.
//!
//! Hand-rolled env logic is deliberate: this crate does not depend on the
//! `dirs` crate (a recorded future enhancement, not a correctness gap).

mod native;

pub use native::native_library;
#[doc(hidden)]
pub use native::{framework_name as native_framework_name, valid_name as native_valid_name};

#[cfg(any(target_os = "macos", test))]
use std::ffi::OsStr;
use std::ffi::OsString;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Resolve the user's data directory.
///
/// - iOS: `$HOME/Library/Application Support` — `$HOME` is the app's own
///   sandbox container, and `Library/` is one of its three writable roots;
///   the XDG shape below would land on the container *root*, which the
///   sandbox rejects with `EPERM` on the first `create_dir_all`. XDG vars
///   are ignored here — they have no meaning inside an iOS sandbox.
/// - macOS: `$HOME/Library/Application Support`, the platform-conventional
///   location — a *different* reason to diverge from generic Unix than
///   iOS's sandbox constraint. XDG vars do **not** override this base; they
///   only feed a **read-through legacy fallback**: if
///   `<legacy base>/<app_stem>` exists and
///   `<$HOME/Library/Application Support>/<app_stem>` does not, this
///   function returns the *legacy* base instead (never migrates, copies, or
///   deletes anything), so installs that predate this crate's dedicated
///   macOS arm keep finding their data. Legacy base: `$XDG_DATA_HOME` if
///   set and absolute, else `$HOME/.local/share` — the same resolution
///   generic Unix uses below. **The probe is `app_stem()`-granular**, so
///   this built-in fallback serves only callers that join [`app_stem`]
///   onto the returned base; a caller with a different on-disk shape must
///   read through at its own file level via [`legacy_data_dir`].
/// - Other Unix (excluding iOS and macOS): `$XDG_DATA_HOME` if set and
///   absolute, else `$HOME/.local/share`.
/// - Android: the directory the host shell installed via
///   [`install_android_dirs`] (`Context.getFilesDir()`); `None` until
///   `FrustSurfaceView.surfaceCreated` → `nativeInitPlatform` has run.
///   `HOME`/`XDG_*` are ignored — only the installed slot is consulted.
/// - Windows: `%APPDATA%`.
/// - Any other target: `None`.
///
/// `None` when unresolvable (`HOME`/`APPDATA` unset, empty or not absolute,
/// or — on Android — the directories not yet installed) — never guesses a fallback that could
/// write into the current directory.
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        ios_data_dir_from(std::env::var("HOME").ok().as_deref())
    }
    #[cfg(target_os = "macos")]
    {
        macos_dir_from(
            std::env::var("XDG_DATA_HOME").ok().as_deref(),
            "XDG_DATA_HOME",
            std::env::var("HOME").ok().as_deref(),
            &["Library", "Application Support"],
            &[".local", "share"],
            &app_stem(),
            &|p: &Path| p.exists(),
        )
    }
    #[cfg(target_os = "android")]
    {
        android_data_dir_from(android_dirs())
    }
    #[cfg(all(
        unix,
        not(target_os = "ios"),
        not(target_os = "macos"),
        not(target_os = "android")
    ))]
    {
        data_dir_from(
            std::env::var("XDG_DATA_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        )
    }
    #[cfg(target_os = "windows")]
    {
        data_dir_from(std::env::var("APPDATA").ok().as_deref())
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        None
    }
}

/// Resolve the user's cache directory.
///
/// - iOS: `$HOME/Library/Caches` — same sandbox-container reasoning as
///   [`data_dir`]'s iOS arm; XDG vars are ignored.
/// - macOS: `$HOME/Library/Caches`, with the same read-through legacy
///   fallback as [`data_dir`]'s macOS arm (legacy base: `$XDG_CACHE_HOME` if
///   set and absolute, else `$HOME/.cache`). XDG vars do not override this
///   base, only the fallback probe — which is `app_stem()`-granular here
///   too, so a caller with a different on-disk shape reads through at its
///   own file level via [`legacy_cache_dir`].
/// - Other Unix (excluding iOS and macOS): `$XDG_CACHE_HOME` if set and
///   absolute, else `$HOME/.cache`.
/// - Android: the directory the host shell installed via
///   [`install_android_dirs`] (`Context.getCacheDir()`); `None` until
///   `FrustSurfaceView.surfaceCreated` → `nativeInitPlatform` has run.
///   `HOME`/`XDG_*` are ignored — only the installed slot is consulted.
/// - Windows: `%LOCALAPPDATA%`.
/// - Any other target: `None`.
///
/// `None` when unresolvable (`HOME`/`LOCALAPPDATA` unset, empty or not
/// absolute), or — on Android — the directories not yet
/// installed. Logs at `debug` (via the `log` crate) when a set-but-relative
/// XDG var is ignored per the XDG Base Directory spec.
pub fn cache_dir() -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        ios_cache_dir_from(std::env::var("HOME").ok().as_deref())
    }
    #[cfg(target_os = "macos")]
    {
        macos_dir_from(
            std::env::var("XDG_CACHE_HOME").ok().as_deref(),
            "XDG_CACHE_HOME",
            std::env::var("HOME").ok().as_deref(),
            &["Library", "Caches"],
            &[".cache"],
            &app_stem(),
            &|p: &Path| p.exists(),
        )
    }
    #[cfg(target_os = "android")]
    {
        android_cache_dir_from(android_dirs())
    }
    #[cfg(all(
        unix,
        not(target_os = "ios"),
        not(target_os = "macos"),
        not(target_os = "android")
    ))]
    {
        cache_dir_from(
            std::env::var("XDG_CACHE_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        )
    }
    #[cfg(target_os = "windows")]
    {
        cache_dir_from(std::env::var("LOCALAPPDATA").ok().as_deref())
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        None
    }
}

/// The **legacy** data-directory base a caller reads through to on macOS,
/// or `None` where the concept doesn't exist.
///
/// - macOS: `Some(<legacy base>)` — `$XDG_DATA_HOME` if set and absolute,
///   else `$HOME/.local/share`; `None` without a resolvable `HOME`. This is
///   exactly the base [`data_dir`]'s own read-through fallback probes, and
///   what this crate resolved on macOS before it grew a dedicated arm.
/// - Every other target: `None`. There is no legacy location to read
///   through to — [`data_dir`] already resolves that same directory (Unix)
///   or an unrelated platform one (iOS/Windows) as its *current* base.
///
/// # When to call this instead of relying on [`data_dir`]
///
/// [`data_dir`]'s built-in macOS fallback probes `<base>/<app_stem>`, so it
/// only fires for callers that join [`app_stem`] onto the base it returns.
/// A caller whose on-disk shape has no `app_stem` component (e.g.
/// `frust-database`'s deliberately machine-wide
/// `<data_dir>/databases/<name>.db`) gets no fallback from `data_dir()` at
/// all, and must read through at its own **file** level: build the
/// new-shape path under [`data_dir`], and if that file does not exist,
/// build the same shape under this legacy base and use it only if *that*
/// file exists. Never migrate, copy, or delete — read-through only, exactly
/// like the built-in probe.
pub fn legacy_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        legacy_data_dir_from(
            std::env::var("XDG_DATA_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// The **legacy** cache-directory base a caller reads through to on macOS,
/// or `None` where the concept doesn't exist — [`legacy_data_dir`]'s
/// counterpart, with the same contract and the same file-level read-through
/// obligation on the caller.
///
/// - macOS: `Some(<legacy base>)` — `$XDG_CACHE_HOME` if set and absolute,
///   else `$HOME/.cache`; `None` without a resolvable `HOME`.
/// - Every other target: `None`.
pub fn legacy_cache_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        legacy_cache_dir_from(
            std::env::var("XDG_CACHE_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Resolve a directory for temporary files.
///
/// - Android: `<installed cache dir>/tmp` (`Context.getCacheDir()`, see
///   [`install_android_dirs`]), created if it does not exist. `None` before the
///   host shell has installed the directories, or if it cannot be created.
/// - Web (`wasm32-unknown-unknown`): `None`; there is no filesystem.
/// - Every other target: [`std::env::temp_dir`] (on Unix and Apple platforms
///   `$TMPDIR` when set, else a platform default; on Windows the `GetTempPath`
///   family). Only Android creates the directory here.
///
/// The result is never a relative path: an empty or relative OS value (such as
/// a relative `TMPDIR`) resolves to `None`.
///
/// The system may empty the directory while the app is not running, so keep
/// nothing there that must survive. Do not count on the system to empty it
/// either: callers remove their own files. The directory can be shared with
/// other apps and users, so create files there under unique names and with
/// [`create_new`](std::fs::OpenOptions::create_new), which fails on a name that
/// is taken, also by a link, instead of opening what someone else put there.
pub fn temp_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        android_temp_dir_from(android_dirs())
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        None
    }
    #[cfg(not(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        absolute_temp_dir(std::env::temp_dir())
    }
}

/// `dir` when it is absolute, else `None` (logging one `debug` line).
#[cfg(not(any(
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
fn absolute_temp_dir(dir: PathBuf) -> Option<PathBuf> {
    if dir.is_absolute() {
        return Some(dir);
    }
    log::debug!(
        "frust-paths: ignoring empty or non-absolute temporary directory ({})",
        dir.display()
    );
    None
}

/// Slot-parameterized body of [`temp_dir`]'s Android branch: `tmp` under the
/// installed cache directory, created on each call because the system may
/// have removed it since the last one.
#[cfg(any(target_os = "android", test))]
fn android_temp_dir_from(installed: Option<&AndroidDirs>) -> Option<PathBuf> {
    let dir = android_cache_dir_from(installed)?.join("tmp");
    match fs::create_dir_all(&dir) {
        Ok(()) => Some(dir),
        Err(e) => {
            log::debug!("frust-paths: cannot create {}: {e}", dir.display());
            None
        }
    }
}

/// Bytes an unprivileged process can still write on the volume holding `path`,
/// which must exist (a file or a directory).
///
/// - Unix (Linux, macOS, iOS, Android): `statvfs`, the blocks available to
///   unprivileged processes times the fragment size. On Apple platforms the
///   block count is 32 bits wide, so a very large volume can be under-reported.
/// - Windows: `GetDiskFreeSpaceExW`, the number of bytes available to the
///   caller (which honours per-user quotas).
/// - Every other target, the web included: `Unsupported`.
///
/// The value is a snapshot: other processes can use or free space at any
/// moment. On iOS it excludes space the system could purge to make room, so it
/// is conservative. Whatever it says, still handle a failed write.
///
/// # Errors
///
/// `InvalidInput` when `path` contains a NUL; `Unsupported` on a target with
/// no implementation; otherwise the underlying I/O error (`NotFound` for a
/// missing path).
pub fn available_bytes(path: &Path) -> io::Result<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;

        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "available_bytes: path contains a NUL byte",
            )
        })?;
        let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: `path` is a NUL-terminated string that outlives the call, and
        // `stat` is writable memory of the size and alignment of one
        // `libc::statvfs`. `statvfs` keeps neither pointer.
        let status = unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `statvfs` returned 0, so it filled `stat`.
        let stat = unsafe { stat.assume_init() };
        // The field widths differ between Unix targets.
        #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
        let (blocks, block_size) = (stat.f_bavail as u64, stat.f_frsize as u64);
        Ok(blocks.saturating_mul(block_size))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

        // The call takes a directory only, so a file is asked about through
        // the directory holding it (the target's, for a symlink).
        let file_parent;
        let dir = if fs::metadata(path)?.is_dir() {
            path
        } else {
            file_parent = fs::canonicalize(path)?;
            file_parent.parent().unwrap_or(&file_parent)
        };
        // A UNC share root is only accepted with a trailing separator.
        let mut wide: Vec<u16> = dir.join("").as_os_str().encode_wide().collect();
        wide.push(0);
        let mut available = 0u64;
        // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the
        // call (`fs::metadata` has rejected an interior NUL), `available` is a
        // writable `u64`, and the two totals are optional and passed as null.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(available)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "available_bytes: not supported on this target",
        ))
    }
}

/// `current_exe()`'s file stem, `"app"` fallback — the per-binary
/// namespacing component a caller resolving **one directory per app** joins
/// onto its resolved base directory (e.g. `<data_dir>/<app_stem>/frust/...`).
///
/// It is that convention rather than a universal path component: a caller
/// whose on-disk shape is deliberately machine-wide (`frust-database`'s
/// `<data_dir>/databases/<name>.db`) joins no stem at all — and therefore
/// gets no fallback from [`data_dir`]'s `app_stem`-granular macOS probe,
/// which is what [`legacy_data_dir`]/[`legacy_cache_dir`] exist for.
pub fn app_stem() -> OsString {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_os_string()))
        .unwrap_or_else(|| "app".into())
}

/// Write `bytes` to `path` atomically.
///
/// `create_dir_all`s `path`'s parent, writes to a temp file next to `path`
/// that is unique to this call (opened with `create_new`, which does not
/// follow a pre-placed symlink), then `rename`s it into place.
///
/// - Concurrent calls never share a temp file, so callers need no locking.
///   Concurrent writers of the same `path` are last-rename-wins, with no
///   interleaving and no `NotFound`. On Windows, a rename over a file another
///   writer is replacing at that moment can still fail with
///   `PermissionDenied`; CI runs the concurrency tests on Linux only.
/// - A reader never observes a partially-written file.
/// - A *process* crash mid-write leaves any previous contents at `path`
///   intact. No fsync is done, so after an OS crash or power loss the file
///   may be empty or truncated on some filesystems.
/// - On a failed write or rename the temp file is best-effort removed (its
///   own removal error is swallowed) and the original error is returned. A
///   process that dies between creating and renaming the temp file leaves a
///   `<file_name>.tmp.<pid>.<n>` sibling behind; nothing removes it.
///
/// # Errors
///
/// `InvalidInput` when `path` has no file name (e.g. `..` or `/`);
/// `Unsupported` on the web target (`wasm32-unknown-unknown`), which has no
/// filesystem; otherwise the underlying I/O error.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        let _ = (path, bytes);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic_write: no filesystem on this target",
        ))
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        write_via_temp(path, bytes, &mut || {
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        })
    }
}

/// `<file_name>.tmp.<pid>.<n>` in `path`'s directory. The suffix is appended
/// to the full file name, so `IMG_1.jpg` and `IMG_1.json` never share one.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn temp_candidate(path: &Path, n: u64) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "atomic_write: path has no file name",
        )
    })?;
    let mut temp_name = name.to_os_string();
    temp_name.push(format!(".tmp.{}.{n}", std::process::id()));
    Ok(path.with_file_name(temp_name))
}

/// Body of [`atomic_write`]; `next` supplies the per-call nonce.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn write_via_temp(path: &Path, bytes: &[u8], next: &mut dyn FnMut() -> u64) -> io::Result<()> {
    use std::io::Write;

    const MAX_ATTEMPTS: usize = 16;

    // Reject a path with no file name before creating any directory for it.
    temp_candidate(path, 0)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut attempt = 0;
    let (temp_path, mut file) = loop {
        let candidate = temp_candidate(path, next())?;
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            // A stale leftover of a crashed earlier process with the same pid.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt + 1 < MAX_ATTEMPTS => {
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    };
    if let Err(e) = file.write_all(bytes) {
        drop(file);
        let _ = fs::remove_file(&temp_path);
        return Err(e);
    }
    drop(file);
    let rename_result = fs::rename(&temp_path, path);
    if rename_result.is_err() {
        // Best-effort cleanup so a failed rename doesn't leave the temp
        // file behind indefinitely.
        let _ = fs::remove_file(&temp_path);
    }
    rename_result
}

/// The absolute paths of `Context.getFilesDir()` and `Context.getCacheDir()`
/// the Android host shell installs once per process at `nativeInitPlatform`.
///
/// See [`install_android_dirs`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidDirs {
    /// `Context.getFilesDir()` — the Android arm of [`data_dir`].
    pub data_dir: PathBuf,
    /// `Context.getCacheDir()` — the Android arm of [`cache_dir`].
    pub cache_dir: PathBuf,
}

/// [`install_android_dirs`]'s failure modes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallAndroidDirsError {
    /// [`install_android_dirs`] already succeeded once in this process —
    /// first-wins; the slot keeps the first-installed pair.
    AlreadyInstalled,
    /// The named field was not an absolute Unix-style path.
    NotAbsolute {
        /// `"data_dir"` or `"cache_dir"`.
        field: &'static str,
        /// The rejected path.
        path: PathBuf,
    },
}

impl std::fmt::Display for InstallAndroidDirsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallAndroidDirsError::AlreadyInstalled => {
                write!(f, "frust-paths: Android directories already installed")
            }
            InstallAndroidDirsError::NotAbsolute { field, path } => {
                write!(
                    f,
                    "frust-paths: Android {field} is not an absolute path: {}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for InstallAndroidDirsError {}

/// The Android host shell's installed data/cache directories, set exactly
/// once by [`install_android_dirs`]. Empty (`None` from [`android_dirs`])
/// until the shell's `nativeInitPlatform` has run.
static ANDROID_DIRS: std::sync::OnceLock<AndroidDirs> = std::sync::OnceLock::new();

/// Pure validation body of [`install_android_dirs`]: both paths must be
/// absolute in the **Unix** sense.
///
/// Checked via `to_str().is_some_and(|s| s.starts_with('/'))`, not
/// `Path::is_absolute()` — like [`legacy_xdg_or_home`]'s equivalent check,
/// this models Android/Unix path semantics unconditionally so the logic is
/// exercisable from a non-Unix test host, where `Path::is_absolute()`
/// answers for the *compiling* host and would reject a genuine
/// `/data/user/0/...` value.
fn validate_android_dirs(dirs: &AndroidDirs) -> Result<(), InstallAndroidDirsError> {
    for (field, path) in [("data_dir", &dirs.data_dir), ("cache_dir", &dirs.cache_dir)] {
        if !path.to_str().is_some_and(|s| s.starts_with('/')) {
            return Err(InstallAndroidDirsError::NotAbsolute {
                field,
                path: path.clone(),
            });
        }
    }
    Ok(())
}

/// Install the Android host shell's data/cache directories for this
/// process — **first-wins**: the first successful call populates the slot;
/// every later call, even with a different valid pair, returns
/// [`InstallAndroidDirsError::AlreadyInstalled`] and leaves the original
/// pair untouched. `dirs` is validated first via [`validate_android_dirs`];
/// an invalid pair is rejected and never reaches the slot — it stays empty,
/// so a subsequent valid call can still succeed.
pub fn install_android_dirs(dirs: AndroidDirs) -> Result<(), InstallAndroidDirsError> {
    validate_android_dirs(&dirs)?;
    ANDROID_DIRS
        .set(dirs)
        .map_err(|_| InstallAndroidDirsError::AlreadyInstalled)
}

/// The Android host shell's installed directories, or `None` before
/// [`install_android_dirs`] has run.
pub fn android_dirs() -> Option<&'static AndroidDirs> {
    ANDROID_DIRS.get()
}

/// `home` when it is an absolute Unix path, else `None` (logging one `debug`
/// line for a set-but-rejected value). Models Unix path semantics
/// unconditionally, like [`legacy_xdg_or_home`], so the iOS/macOS helpers
/// stay testable from any host.
#[cfg(any(target_os = "ios", target_os = "macos", test))]
fn unix_absolute_home(home: Option<&str>) -> Option<&str> {
    let home = home?;
    if home.starts_with('/') {
        return Some(home);
    }
    log::debug!("frust-paths: ignoring empty or non-absolute HOME ({home})");
    None
}

/// Env-parameterized body of [`data_dir`]'s iOS branch: `home` joined with
/// `Library/Application Support`, `None` without a `HOME` — same
/// no-guessing contract as every other arm.
#[cfg(any(target_os = "ios", test))]
fn ios_data_dir_from(home: Option<&str>) -> Option<PathBuf> {
    unix_absolute_home(home).map(|home| {
        let mut p = PathBuf::from(home);
        p.extend(["Library", "Application Support"]);
        p
    })
}

/// Env-parameterized body of [`cache_dir`]'s iOS branch: `home` joined
/// with `Library/Caches`.
#[cfg(any(target_os = "ios", test))]
fn ios_cache_dir_from(home: Option<&str>) -> Option<PathBuf> {
    unix_absolute_home(home).map(|home| {
        let mut p = PathBuf::from(home);
        p.extend(["Library", "Caches"]);
        p
    })
}

/// Slot-parameterized body of [`data_dir`]'s Android branch: the installed
/// [`AndroidDirs::data_dir`], cloned, or `None` (logging one `debug` line)
/// when the host shell has not installed the directories yet — env vars are
/// never consulted on Android (D2), so this takes only the slot contents.
#[cfg(any(target_os = "android", test))]
fn android_data_dir_from(installed: Option<&AndroidDirs>) -> Option<PathBuf> {
    match installed {
        Some(dirs) => Some(dirs.data_dir.clone()),
        None => {
            log::debug!(
                "frust-paths: Android directories not installed yet — nativeInitPlatform has not run"
            );
            None
        }
    }
}

/// Slot-parameterized body of [`cache_dir`]'s Android branch — see
/// [`android_data_dir_from`].
#[cfg(any(target_os = "android", test))]
fn android_cache_dir_from(installed: Option<&AndroidDirs>) -> Option<PathBuf> {
    match installed {
        Some(dirs) => Some(dirs.cache_dir.clone()),
        None => {
            log::debug!(
                "frust-paths: Android directories not installed yet — nativeInitPlatform has not run"
            );
            None
        }
    }
}

/// Absolute-validated `xdg` (logged-and-ignored at `debug` if set but
/// relative), else `home` joined with `suffix` — the shared shape behind
/// both [`data_dir_from`]/[`cache_dir_from`] on non-iOS, non-macOS Unix
/// (iOS resolves inside its sandbox container instead, and macOS resolves
/// its own new base with this same shape only feeding a legacy-fallback
/// probe — see [`data_dir`] and [`legacy_xdg_or_home`]).
#[cfg(all(
    unix,
    not(target_os = "ios"),
    not(target_os = "macos"),
    not(target_os = "android")
))]
fn xdg_or_home(
    xdg: Option<&str>,
    xdg_var_name: &str,
    home: Option<&str>,
    suffix: &[&str],
) -> Option<PathBuf> {
    if let Some(xdg) = xdg {
        let path = PathBuf::from(xdg);
        if path.is_absolute() {
            return Some(path);
        }
        log::debug!("frust-paths: ignoring non-absolute {xdg_var_name} ({xdg})");
    }
    let home = home?;
    if !Path::new(home).is_absolute() {
        log::debug!("frust-paths: ignoring empty or non-absolute HOME ({home})");
        return None;
    }
    let mut p = PathBuf::from(home);
    p.extend(suffix);
    Some(p)
}

/// Env-parameterized body of [`data_dir`]'s Unix branch — lets tests
/// exercise the resolution logic against injected values without ever
/// touching the real `HOME`/`XDG_DATA_HOME`.
#[cfg(all(
    unix,
    not(target_os = "ios"),
    not(target_os = "macos"),
    not(target_os = "android")
))]
fn data_dir_from(xdg_data_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    xdg_or_home(xdg_data_home, "XDG_DATA_HOME", home, &[".local", "share"])
}

/// Env-parameterized body of [`cache_dir`]'s Unix branch.
#[cfg(all(
    unix,
    not(target_os = "ios"),
    not(target_os = "macos"),
    not(target_os = "android")
))]
fn cache_dir_from(xdg_cache_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    xdg_or_home(xdg_cache_home, "XDG_CACHE_HOME", home, &[".cache"])
}

/// Absolute-validated `xdg` (logged-and-ignored at `debug` if set but
/// relative), else `home` joined with `suffix` — computes the **legacy**
/// base, both for [`macos_dir_from`]'s read-through-fallback probe and for
/// the [`legacy_data_dir`]/[`legacy_cache_dir`] a caller doing its own
/// file-level read-through resolves; the one shared computation keeps the
/// two from drifting apart.
/// This duplicates rather than reuses [`xdg_or_home`]'s shape because that
/// helper is compiled only for non-iOS, non-macOS Unix now that macOS has
/// its own dedicated arm (see [`data_dir`]).
#[cfg(any(target_os = "macos", test))]
fn legacy_xdg_or_home(
    xdg: Option<&str>,
    xdg_var_name: &str,
    home: Option<&str>,
    suffix: &[&str],
) -> Option<PathBuf> {
    if let Some(xdg) = xdg {
        // This models macOS/Unix path semantics unconditionally — the
        // function is compiled under `cfg(any(target_os = "macos", test))`
        // precisely so its logic can be exercised from a non-macOS test
        // host — so absoluteness is checked the way a real (Unix) macOS
        // `XDG_DATA_HOME`/`XDG_CACHE_HOME` value is always shaped, not via
        // `Path::is_absolute()`, which answers for the *compiling* host: on
        // Windows a forward-slash value like `/custom/data` is not
        // `is_absolute()` (no drive letter), even though it is exactly what
        // every real macOS value looks like.
        if xdg.starts_with('/') {
            return Some(PathBuf::from(xdg));
        }
        log::debug!("frust-paths: ignoring non-absolute {xdg_var_name} ({xdg})");
    }
    unix_absolute_home(home).map(|home| {
        let mut p = PathBuf::from(home);
        p.extend(suffix);
        p
    })
}

/// Env-parameterized body of [`legacy_data_dir`]: owns the `XDG_DATA_HOME`
/// var name (used only in [`legacy_xdg_or_home`]'s ignored-relative-value
/// debug log) and the `.local/share` legacy suffix — the literals
/// [`legacy_data_dir`] itself no longer inlines. [`legacy_data_dir`] is thin
/// `std::env::var` + `#[cfg]` wiring over this.
#[cfg(any(target_os = "macos", test))]
fn legacy_data_dir_from(xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    legacy_xdg_or_home(xdg, "XDG_DATA_HOME", home, &[".local", "share"])
}

/// Env-parameterized body of [`legacy_cache_dir`] — [`legacy_data_dir_from`]'s
/// counterpart, owning `XDG_CACHE_HOME` and the `.cache` suffix.
#[cfg(any(target_os = "macos", test))]
fn legacy_cache_dir_from(xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    legacy_xdg_or_home(xdg, "XDG_CACHE_HOME", home, &[".cache"])
}

/// Env+probe-parameterized body of [`data_dir`]/[`cache_dir`]'s macOS arm.
///
/// Resolves `home` joined with `new_suffix` (`Library/Application Support`
/// or `Library/Caches`) as the base — `None` without `home`, same
/// no-guessing contract as every other arm — then applies the
/// **read-through legacy fallback**: if `<legacy base>/<app_stem>` exists
/// and `<new base>/<app_stem>` does not, returns the legacy base instead
/// (never migrates, copies, or deletes anything; logs one `debug` line
/// naming both paths when it fires). The legacy base is computed by
/// [`legacy_xdg_or_home`] from `xdg`/`home`/`legacy_suffix` — it is what
/// this crate resolved on macOS before growing this dedicated arm.
///
/// `exists` is an injectable filesystem-existence probe (rather than a
/// direct `Path::exists` call) so unit tests can drive every fallback
/// branch on a Linux host without a real `~/Library`; [`data_dir`]/
/// [`cache_dir`]'s macOS bodies wire in real `std::path::Path::exists`.
#[cfg(any(target_os = "macos", test))]
#[allow(clippy::too_many_arguments)]
fn macos_dir_from(
    xdg: Option<&str>,
    xdg_var_name: &str,
    home: Option<&str>,
    new_suffix: &[&str],
    legacy_suffix: &[&str],
    app_stem: &OsStr,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let home = unix_absolute_home(home)?;
    let mut new_base = PathBuf::from(home);
    new_base.extend(new_suffix);

    if let Some(legacy_base) = legacy_xdg_or_home(xdg, xdg_var_name, Some(home), legacy_suffix) {
        let new_app_dir = new_base.join(app_stem);
        let legacy_app_dir = legacy_base.join(app_stem);
        if !exists(&new_app_dir) && exists(&legacy_app_dir) {
            log::debug!(
                "frust-paths: {} not found, falling back to legacy {}",
                new_app_dir.display(),
                legacy_app_dir.display()
            );
            return Some(legacy_base);
        }
    }

    Some(new_base)
}

/// Env-parameterized body of [`data_dir`]'s Windows branch.
#[cfg(target_os = "windows")]
fn data_dir_from(appdata: Option<&str>) -> Option<PathBuf> {
    absolute_env("APPDATA", appdata)
}

/// Env-parameterized body of [`cache_dir`]'s Windows branch.
#[cfg(target_os = "windows")]
fn cache_dir_from(localappdata: Option<&str>) -> Option<PathBuf> {
    absolute_env("LOCALAPPDATA", localappdata)
}

/// `value` as a path when it is absolute, else `None` (logging one `debug`
/// line for a set-but-rejected value).
#[cfg(any(target_os = "windows", test))]
fn absolute_env(name: &str, value: Option<&str>) -> Option<PathBuf> {
    let value = value?;
    let path = PathBuf::from(value);
    if path.is_absolute() {
        return Some(path);
    }
    log::debug!("frust-paths: ignoring empty or non-absolute {name} ({value})");
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- ios_data_dir_from / ios_cache_dir_from --------------------------

    #[test]
    fn ios_data_dir_is_application_support_inside_the_container() {
        assert_eq!(
            ios_data_dir_from(Some("/private/var/mobile/Containers/Data/Application/ABC")),
            Some(PathBuf::from(
                "/private/var/mobile/Containers/Data/Application/ABC/Library/Application Support"
            ))
        );
    }

    #[test]
    fn ios_cache_dir_is_library_caches_inside_the_container() {
        assert_eq!(
            ios_cache_dir_from(Some("/private/var/mobile/Containers/Data/Application/ABC")),
            Some(PathBuf::from(
                "/private/var/mobile/Containers/Data/Application/ABC/Library/Caches"
            ))
        );
    }

    #[test]
    fn ios_dirs_are_none_without_a_home() {
        assert_eq!(ios_data_dir_from(None), None);
        assert_eq!(ios_cache_dir_from(None), None);
    }

    // --- android_data_dir_from / android_cache_dir_from ------------------

    #[test]
    fn android_data_dir_from_installed_slot_returns_its_path() {
        let dirs = AndroidDirs {
            data_dir: PathBuf::from("/data/user/0/app/files"),
            cache_dir: PathBuf::from("/data/user/0/app/cache"),
        };
        assert_eq!(
            android_data_dir_from(Some(&dirs)),
            Some(PathBuf::from("/data/user/0/app/files"))
        );
    }

    #[test]
    fn android_data_dir_from_uninstalled_is_none() {
        assert_eq!(android_data_dir_from(None), None);
    }

    #[test]
    fn android_cache_dir_from_installed_slot_returns_its_path() {
        let dirs = AndroidDirs {
            data_dir: PathBuf::from("/data/user/0/app/files"),
            cache_dir: PathBuf::from("/data/user/0/app/cache"),
        };
        assert_eq!(
            android_cache_dir_from(Some(&dirs)),
            Some(PathBuf::from("/data/user/0/app/cache"))
        );
    }

    #[test]
    fn android_cache_dir_from_uninstalled_is_none() {
        assert_eq!(android_cache_dir_from(None), None);
    }

    // --- validate_android_dirs / install_android_dirs --------------------

    #[test]
    fn validate_android_dirs_rejects_relative_data_dir() {
        let dirs = AndroidDirs {
            data_dir: PathBuf::from("relative/files"),
            cache_dir: PathBuf::from("/data/user/0/app/cache"),
        };
        assert_eq!(
            validate_android_dirs(&dirs),
            Err(InstallAndroidDirsError::NotAbsolute {
                field: "data_dir",
                path: PathBuf::from("relative/files"),
            })
        );
    }

    #[test]
    fn validate_android_dirs_rejects_relative_cache_dir() {
        let dirs = AndroidDirs {
            data_dir: PathBuf::from("/data/user/0/app/files"),
            cache_dir: PathBuf::from("relative/cache"),
        };
        assert_eq!(
            validate_android_dirs(&dirs),
            Err(InstallAndroidDirsError::NotAbsolute {
                field: "cache_dir",
                path: PathBuf::from("relative/cache"),
            })
        );
    }

    #[test]
    fn validate_android_dirs_accepts_absolute_pair() {
        let dirs = AndroidDirs {
            data_dir: PathBuf::from("/data/user/0/app/files"),
            cache_dir: PathBuf::from("/data/user/0/app/cache"),
        };
        assert_eq!(validate_android_dirs(&dirs), Ok(()));
    }

    /// The only test allowed to call [`install_android_dirs`] — the
    /// [`ANDROID_DIRS`] `OnceLock` is a single process-wide slot shared by
    /// every test in this binary, so exercising install/first-wins/reject
    /// semantics from more than one test would race. Every case lives here,
    /// in one deterministic sequence.
    #[test]
    fn install_android_dirs_is_first_wins_and_rejects_relative() {
        // An invalid (relative) pair is rejected and leaves the slot empty.
        let invalid = AndroidDirs {
            data_dir: PathBuf::from("relative/files"),
            cache_dir: PathBuf::from("/data/user/0/app/cache"),
        };
        assert_eq!(
            install_android_dirs(invalid),
            Err(InstallAndroidDirsError::NotAbsolute {
                field: "data_dir",
                path: PathBuf::from("relative/files"),
            })
        );
        assert_eq!(android_dirs(), None);

        // The first valid install wins.
        let first = AndroidDirs {
            data_dir: PathBuf::from("/data/user/0/app/files"),
            cache_dir: PathBuf::from("/data/user/0/app/cache"),
        };
        assert_eq!(install_android_dirs(first.clone()), Ok(()));
        assert_eq!(android_dirs(), Some(&first));

        // A second, different, valid pair is rejected — first-wins.
        let second = AndroidDirs {
            data_dir: PathBuf::from("/data/user/0/other/files"),
            cache_dir: PathBuf::from("/data/user/0/other/cache"),
        };
        assert_eq!(
            install_android_dirs(second),
            Err(InstallAndroidDirsError::AlreadyInstalled)
        );
        assert_eq!(android_dirs(), Some(&first));
    }

    #[test]
    fn install_android_dirs_error_display_names_field_and_path() {
        let not_absolute = InstallAndroidDirsError::NotAbsolute {
            field: "data_dir",
            path: PathBuf::from("relative/files"),
        };
        let message = not_absolute.to_string();
        assert!(!message.is_empty());
        assert!(message.contains("data_dir"));
        assert!(message.contains("relative/files"));

        let already = InstallAndroidDirsError::AlreadyInstalled;
        assert!(!already.to_string().is_empty());
    }

    // --- data_dir_from / cache_dir_from (Unix) ---------------------------

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn data_dir_from_absolute_xdg_wins() {
        assert_eq!(
            data_dir_from(Some("/custom/data"), Some("/home/user")),
            Some(PathBuf::from("/custom/data"))
        );
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn data_dir_from_relative_xdg_is_ignored_falls_back_to_home() {
        assert_eq!(
            data_dir_from(Some("relative/data"), Some("/home/user")),
            Some(PathBuf::from("/home/user/.local/share"))
        );
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn data_dir_from_no_xdg_falls_back_to_home() {
        assert_eq!(
            data_dir_from(None, Some("/home/user")),
            Some(PathBuf::from("/home/user/.local/share"))
        );
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn data_dir_from_unresolvable_is_none() {
        assert_eq!(data_dir_from(None, None), None);
        // A relative XDG var with no HOME to fall back to is also None.
        assert_eq!(data_dir_from(Some("relative"), None), None);
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn cache_dir_from_absolute_xdg_wins() {
        assert_eq!(
            cache_dir_from(Some("/custom/cache"), Some("/home/user")),
            Some(PathBuf::from("/custom/cache"))
        );
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn cache_dir_from_relative_xdg_is_ignored_falls_back_to_home() {
        assert_eq!(
            cache_dir_from(Some("relative/cache"), Some("/home/user")),
            Some(PathBuf::from("/home/user/.cache"))
        );
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn cache_dir_from_no_xdg_falls_back_to_home() {
        assert_eq!(
            cache_dir_from(None, Some("/home/user")),
            Some(PathBuf::from("/home/user/.cache"))
        );
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn cache_dir_from_unresolvable_is_none() {
        assert_eq!(cache_dir_from(None, None), None);
    }

    // --- data_dir_from / cache_dir_from (Windows) ------------------------

    #[test]
    #[cfg(target_os = "windows")]
    fn data_dir_from_appdata() {
        assert_eq!(
            data_dir_from(Some("C:\\Users\\user\\AppData\\Roaming")),
            Some(PathBuf::from("C:\\Users\\user\\AppData\\Roaming"))
        );
        assert_eq!(data_dir_from(None), None);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn cache_dir_from_localappdata() {
        assert_eq!(
            cache_dir_from(Some("C:\\Users\\user\\AppData\\Local")),
            Some(PathBuf::from("C:\\Users\\user\\AppData\\Local"))
        );
        assert_eq!(cache_dir_from(None), None);
    }

    // --- macos_dir_from (new base + read-through legacy fallback) --------

    /// Test-only convenience so most cases don't need every `macos_dir_from`
    /// argument spelled out — `new_suffix`/`legacy_suffix` default to the
    /// data-dir shape (`Library/Application Support` / `.local/share`); the
    /// cache-dir shape is exercised explicitly by
    /// `macos_dir_from_cache_new_base_resolves_under_home`.
    fn macos_data_dir_from(
        xdg: Option<&str>,
        home: Option<&str>,
        app_stem: &str,
        exists: &dyn Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        macos_dir_from(
            xdg,
            "XDG_DATA_HOME",
            home,
            &["Library", "Application Support"],
            &[".local", "share"],
            OsStr::new(app_stem),
            exists,
        )
    }

    const NEVER: &dyn Fn(&Path) -> bool = &|_: &Path| false;

    #[test]
    fn macos_dir_from_new_base_no_home_is_none() {
        assert_eq!(macos_data_dir_from(None, None, "myapp", NEVER), None);
    }

    #[test]
    fn macos_dir_from_new_base_resolves_under_home() {
        assert_eq!(
            macos_data_dir_from(None, Some("/Users/alice"), "myapp", NEVER),
            Some(PathBuf::from("/Users/alice/Library/Application Support"))
        );
    }

    #[test]
    fn macos_dir_from_cache_new_base_resolves_under_home() {
        assert_eq!(
            macos_dir_from(
                None,
                "XDG_CACHE_HOME",
                Some("/Users/alice"),
                &["Library", "Caches"],
                &[".cache"],
                OsStr::new("myapp"),
                NEVER,
            ),
            Some(PathBuf::from("/Users/alice/Library/Caches"))
        );
    }

    #[test]
    fn macos_dir_from_fallback_fires_when_legacy_exists_and_new_absent() {
        let legacy_app = PathBuf::from("/Users/alice/.local/share/myapp");
        let exists = move |p: &Path| p == legacy_app;
        assert_eq!(
            macos_data_dir_from(None, Some("/Users/alice"), "myapp", &exists),
            Some(PathBuf::from("/Users/alice/.local/share")),
        );
    }

    #[test]
    fn macos_dir_from_fallback_does_not_fire_when_new_exists_regardless_of_legacy() {
        let new_app = PathBuf::from("/Users/alice/Library/Application Support/myapp");
        let legacy_app = PathBuf::from("/Users/alice/.local/share/myapp");
        let exists = move |p: &Path| p == new_app || p == legacy_app;
        assert_eq!(
            macos_data_dir_from(None, Some("/Users/alice"), "myapp", &exists),
            Some(PathBuf::from("/Users/alice/Library/Application Support")),
        );
    }

    #[test]
    fn macos_dir_from_fallback_does_not_fire_when_legacy_absent() {
        assert_eq!(
            macos_data_dir_from(None, Some("/Users/alice"), "myapp", NEVER),
            Some(PathBuf::from("/Users/alice/Library/Application Support")),
        );
    }

    #[test]
    fn macos_dir_from_fallback_does_not_fire_when_both_exist_new_wins() {
        let new_app = PathBuf::from("/Users/alice/Library/Application Support/myapp");
        let legacy_app = PathBuf::from("/Users/alice/.local/share/myapp");
        let exists = move |p: &Path| p == new_app || p == legacy_app;
        assert_eq!(
            macos_data_dir_from(None, Some("/Users/alice"), "myapp", &exists),
            Some(PathBuf::from("/Users/alice/Library/Application Support")),
        );
    }

    #[test]
    fn macos_dir_from_legacy_base_honors_absolute_xdg() {
        let legacy_app = PathBuf::from("/custom/data/myapp");
        let exists = move |p: &Path| p == legacy_app;
        assert_eq!(
            macos_data_dir_from(Some("/custom/data"), Some("/Users/alice"), "myapp", &exists,),
            Some(PathBuf::from("/custom/data")),
        );
    }

    #[test]
    fn macos_dir_from_legacy_base_ignores_relative_xdg() {
        // A relative XDG_DATA_HOME is ignored for the legacy probe too, so
        // the legacy base still falls back to `~/.local/share`.
        let legacy_app = PathBuf::from("/Users/alice/.local/share/myapp");
        let exists = move |p: &Path| p == legacy_app;
        assert_eq!(
            macos_data_dir_from(
                Some("relative/data"),
                Some("/Users/alice"),
                "myapp",
                &exists,
            ),
            Some(PathBuf::from("/Users/alice/.local/share")),
        );
    }

    // --- legacy_data_dir / legacy_cache_dir ------------------------------

    /// The legacy *base* the public `legacy_data_dir`/`legacy_cache_dir`
    /// return on macOS is computed by `legacy_xdg_or_home` — the same
    /// helper `macos_dir_from`'s built-in probe uses — so driving that
    /// helper with injected env values covers the macOS shape from any
    /// host. (`legacy_data_dir_from`/`legacy_cache_dir_from` now own the
    /// `XDG_*_HOME` var-name and suffix literals over that shared helper;
    /// the public functions themselves only add the `std::env::var` reads
    /// and the `#[cfg]` split — see the full-mapping tests for those two
    /// functions below.)
    #[test]
    fn legacy_data_base_shape_matches_pre_macos_arm_resolution() {
        assert_eq!(
            legacy_xdg_or_home(
                None,
                "XDG_DATA_HOME",
                Some("/Users/alice"),
                &[".local", "share"]
            ),
            Some(PathBuf::from("/Users/alice/.local/share"))
        );
        assert_eq!(
            legacy_xdg_or_home(
                Some("/custom/data"),
                "XDG_DATA_HOME",
                Some("/Users/alice"),
                &[".local", "share"]
            ),
            Some(PathBuf::from("/custom/data")),
            "an absolute XDG_DATA_HOME is the legacy base"
        );
        assert_eq!(
            legacy_xdg_or_home(
                Some("relative/data"),
                "XDG_DATA_HOME",
                Some("/Users/alice"),
                &[".local", "share"]
            ),
            Some(PathBuf::from("/Users/alice/.local/share")),
            "a relative XDG_DATA_HOME is ignored per the XDG spec"
        );
        assert_eq!(
            legacy_xdg_or_home(None, "XDG_DATA_HOME", None, &[".local", "share"]),
            None,
            "no HOME: never guess"
        );
    }

    #[test]
    fn legacy_cache_base_shape_matches_pre_macos_arm_resolution() {
        assert_eq!(
            legacy_xdg_or_home(None, "XDG_CACHE_HOME", Some("/Users/alice"), &[".cache"]),
            Some(PathBuf::from("/Users/alice/.cache"))
        );
        assert_eq!(
            legacy_xdg_or_home(
                Some("/custom/cache"),
                "XDG_CACHE_HOME",
                Some("/Users/alice"),
                &[".cache"]
            ),
            Some(PathBuf::from("/custom/cache"))
        );
        assert_eq!(
            legacy_xdg_or_home(None, "XDG_CACHE_HOME", None, &[".cache"]),
            None
        );
    }

    /// Full env-to-path mapping for [`legacy_data_dir_from`], runnable on
    /// any host: a transposed suffix (e.g. accidentally reusing the
    /// `.cache` suffix here) fails this test's `.local/share` assertions.
    #[test]
    fn legacy_data_dir_from_full_mapping() {
        assert_eq!(
            legacy_data_dir_from(None, Some("/Users/alice")),
            Some(PathBuf::from("/Users/alice/.local/share")),
            "no XDG_DATA_HOME: falls back to $HOME/.local/share"
        );
        assert_eq!(
            legacy_data_dir_from(Some("/custom/data"), Some("/Users/alice")),
            Some(PathBuf::from("/custom/data")),
            "an absolute XDG_DATA_HOME wins outright"
        );
        assert_eq!(
            legacy_data_dir_from(Some("relative/data"), Some("/Users/alice")),
            Some(PathBuf::from("/Users/alice/.local/share")),
            "a relative XDG_DATA_HOME is ignored per the XDG spec"
        );
        assert_eq!(
            legacy_data_dir_from(None, None),
            None,
            "no HOME: never guess"
        );
    }

    /// Full env-to-path mapping for [`legacy_cache_dir_from`] —
    /// [`legacy_data_dir_from_full_mapping`]'s counterpart with a different
    /// suffix (`.cache`), so a suffix or var-name literal transposed between
    /// the two `_from` functions fails one of these two tests.
    #[test]
    fn legacy_cache_dir_from_full_mapping() {
        assert_eq!(
            legacy_cache_dir_from(None, Some("/Users/alice")),
            Some(PathBuf::from("/Users/alice/.cache")),
            "no XDG_CACHE_HOME: falls back to $HOME/.cache"
        );
        assert_eq!(
            legacy_cache_dir_from(Some("/custom/cache"), Some("/Users/alice")),
            Some(PathBuf::from("/custom/cache")),
            "an absolute XDG_CACHE_HOME wins outright"
        );
        assert_eq!(
            legacy_cache_dir_from(Some("relative/cache"), Some("/Users/alice")),
            Some(PathBuf::from("/Users/alice/.cache")),
            "a relative XDG_CACHE_HOME is ignored per the XDG spec"
        );
        assert_eq!(
            legacy_cache_dir_from(None, None),
            None,
            "no HOME: never guess"
        );
    }

    /// The documented non-macOS contract: there is no legacy location to
    /// read through to, so both functions are unconditionally `None` — a
    /// caller's file-level fallback compiles everywhere but only ever fires
    /// on macOS.
    #[test]
    #[cfg(not(target_os = "macos"))]
    fn legacy_dirs_are_none_off_macos() {
        assert_eq!(legacy_data_dir(), None);
        assert_eq!(legacy_cache_dir(), None);
    }

    /// On macOS both resolve to the same legacy base the built-in probe
    /// consults (`Some` on any host with a `HOME`); asserting the exact
    /// path would depend on the running host's environment, so this pins
    /// the agreement between the public function and the shared helper.
    #[test]
    #[cfg(target_os = "macos")]
    fn legacy_dirs_match_the_shared_helper_on_macos() {
        assert_eq!(
            legacy_data_dir(),
            legacy_xdg_or_home(
                std::env::var("XDG_DATA_HOME").ok().as_deref(),
                "XDG_DATA_HOME",
                std::env::var("HOME").ok().as_deref(),
                &[".local", "share"],
            )
        );
        assert_eq!(
            legacy_cache_dir(),
            legacy_xdg_or_home(
                std::env::var("XDG_CACHE_HOME").ok().as_deref(),
                "XDG_CACHE_HOME",
                std::env::var("HOME").ok().as_deref(),
                &[".cache"],
            )
        );
    }

    // --- data_dir / cache_dir (real env, smoke only) ---------------------

    /// `data_dir()`/`cache_dir()` don't panic and resolve to *something* on
    /// a normal dev host — not asserting `Some`/`None` (CI hosts vary in
    /// `HOME`/`APPDATA` presence), only that resolution itself is infallible.
    #[test]
    fn data_and_cache_dir_resolve_without_panicking() {
        let _ = data_dir();
        let _ = cache_dir();
    }

    // --- temp_dir ---------------------------------------------------------

    #[test]
    fn temp_dir_is_some_and_absolute() {
        let dir = temp_dir().expect("a host has a temporary directory");
        assert!(dir.is_absolute(), "{}", dir.display());
    }

    #[test]
    fn empty_or_relative_temp_dir_is_none() {
        for bad in ["", "rel/tmp"] {
            assert_eq!(absolute_temp_dir(PathBuf::from(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn android_temp_dir_is_created_under_the_cache_dir() {
        let scratch = scratch_path("android-temp");
        let root = scratch.parent().unwrap().parent().unwrap();
        let dirs = AndroidDirs {
            data_dir: root.join("files"),
            cache_dir: root.join("cache"),
        };
        let tmp = root.join("cache").join("tmp");

        assert_eq!(android_temp_dir_from(Some(&dirs)), Some(tmp.clone()));
        assert!(tmp.is_dir());

        // A plain file in the way: the directory cannot be created.
        fs::remove_dir(&tmp).unwrap();
        fs::write(&tmp, b"in the way").unwrap();
        assert_eq!(android_temp_dir_from(Some(&dirs)), None);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn android_temp_dir_uninstalled_is_none() {
        assert_eq!(android_temp_dir_from(None), None);
    }

    // --- available_bytes --------------------------------------------------

    #[test]
    fn available_bytes_of_the_temp_dir_is_positive() {
        assert!(available_bytes(&std::env::temp_dir()).unwrap() > 0);
    }

    #[test]
    fn available_bytes_accepts_a_file() {
        let scratch = scratch_path("space-of-file");
        atomic_write(&scratch, b"x").unwrap();
        assert!(available_bytes(&scratch).unwrap() > 0);
        let _ = fs::remove_dir_all(scratch.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn available_bytes_of_a_missing_path_is_an_error() {
        let scratch = scratch_path("space-missing");
        let err = available_bytes(&scratch).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        let _ = fs::remove_dir_all(scratch.parent().unwrap().parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn available_bytes_rejects_an_interior_nul() {
        let err = available_bytes(Path::new("a\0b")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    // --- app_stem ---------------------------------------------------------

    #[test]
    fn app_stem_is_nonempty() {
        // On a test binary, current_exe() resolves to the test harness
        // executable, whose file stem is non-empty; the "app" fallback path
        // is only reachable if current_exe() itself fails, which doesn't
        // happen on a normal test host.
        assert!(!app_stem().is_empty());
    }

    // --- atomic_write -------------------------------------------------------

    /// A unique scratch path under the OS temp dir — tests must never touch
    /// a real data/cache directory.
    ///
    /// The unique leaf directory (`frust-paths-test-<pid>-<tag>-<n>`) is
    /// created eagerly with `fs::create_dir` (fails loudly if the name is
    /// already occupied, e.g. by a planted symlink) rather than left for a
    /// later `create_dir_all` to walk through silently — `atomic_write`'s
    /// own `create_dir_all` then only ever has to create the `nested/`
    /// child underneath an already-verified-real directory.
    fn scratch_path(tag: &str) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("frust-paths-test-{}-{tag}-{n}", std::process::id()));
        fs::create_dir(&root).expect("scratch root must not already exist (planted path?)");
        root.join("nested").join("file.bin")
    }

    /// Asserts `dir` contains exactly the entries named in `expected`.
    fn assert_dir_holds_only(dir: &Path, expected: &[&str]) {
        let mut found: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        let mut want: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(found, want, "unexpected entries in {}", dir.display());
    }

    #[test]
    fn atomic_write_creates_parent_dirs_and_no_temp_left_behind() {
        let path = scratch_path("round-trip");
        atomic_write(&path, b"hello").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"hello");
        assert_dir_holds_only(path.parent().unwrap(), &["file.bin"]);

        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn atomic_write_overwrites_existing_file() {
        let path = scratch_path("overwrite");
        atomic_write(&path, b"first").unwrap();
        atomic_write(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");

        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    /// A reader must never observe a partial write: this is a structural
    /// property of write-to-temp-then-rename rather than something a
    /// single-threaded test can directly force a race on, so this asserts
    /// the shape (final bytes are always exactly what was passed, never a
    /// truncated/partial buffer) across repeated writes.
    #[test]
    fn atomic_write_final_contents_always_complete() {
        let path = scratch_path("no-partial");
        for i in 0..5 {
            let data = vec![i as u8; 4096];
            atomic_write(&path, &data).unwrap();
            assert_eq!(fs::read(&path).unwrap(), data);
        }

        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    /// `create_dir_all(parent)` fails when a path component of the parent is
    /// already a plain file, so `atomic_write` returns via its first `?`
    /// before ever writing a temp file. This covers only that first
    /// short-circuit — it says nothing about the rename-failure cleanup
    /// branch (see `atomic_write_returns_error_and_cleans_up_temp_on_rename_failure`
    /// below for that).
    #[test]
    fn atomic_write_returns_error_when_parent_dir_cannot_be_created() {
        let base = std::env::temp_dir().join(format!(
            "frust-paths-test-{}-fail-parent",
            std::process::id()
        ));
        // Make `base` a *file*, so `<base>/child.bin`'s parent can never be
        // created as a directory - create_dir_all(base) fails.
        fs::write(&base, b"not a directory").unwrap();
        let path = base.join("child.bin");

        let result = atomic_write(&path, b"data");
        assert!(result.is_err());

        assert!(fs::metadata(&base).unwrap().is_file());

        let _ = fs::remove_file(&base);
    }

    /// A failing rename with the temp file *already written* (target `path`
    /// is an existing non-empty directory, so `create_dir_all`/`fs::write`
    /// both succeed and only the final `fs::rename` fails —
    /// EISDIR/ENOTEMPTY-family on Unix/macOS) still returns the underlying
    /// error, cleans up the now-orphaned temp file, and leaves the
    /// directory's existing contents untouched. This is the rename-failure
    /// cleanup branch itself, not just the earlier `create_dir_all` `?`
    /// covered above.
    #[test]
    fn atomic_write_returns_error_and_cleans_up_temp_on_rename_failure() {
        let path = scratch_path("rename-fail");
        // `create_dir_all` on `path` itself creates every ancestor
        // (including `path`'s own parent) *and* `path` as a directory, so
        // the later `atomic_write`'s own `create_dir_all(parent)` call is a
        // no-op success, not the failure point.
        fs::create_dir_all(&path).unwrap();
        let occupant = path.join("occupant");
        fs::write(&occupant, b"do not touch").unwrap();

        let result = atomic_write(&path, b"data");
        assert!(
            result.is_err(),
            "renaming a file onto an existing non-empty directory must fail"
        );

        assert_dir_holds_only(path.parent().unwrap(), &["file.bin"]);
        assert_dir_holds_only(&path, &["occupant"]);
        assert_eq!(
            fs::read(&occupant).unwrap(),
            b"do not touch",
            "occupant must be untouched by the failed write"
        );

        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn same_stem_targets_never_collide() {
        let root = scratch_path("same-stem");
        let dir = root.parent().unwrap().to_path_buf();
        let run = |name: &'static str| {
            let target = dir.join(name);
            std::thread::spawn(move || {
                for i in 0..200 {
                    atomic_write(&target, format!("{name}-{i}").as_bytes()).unwrap();
                }
            })
        };
        let (a, b) = (run("a.jpg"), run("a.json"));
        a.join().unwrap();
        b.join().unwrap();
        assert_eq!(fs::read(dir.join("a.jpg")).unwrap(), b"a.jpg-199");
        assert_eq!(fs::read(dir.join("a.json")).unwrap(), b"a.json-199");
        assert_dir_holds_only(&dir, &["a.jpg", "a.json"]);

        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn concurrent_writers_of_one_path_all_succeed_with_complete_contents() {
        let path = scratch_path("concurrent");
        let payloads: Vec<Vec<u8>> = (0..8u8).map(|i| vec![i; 8192]).collect();
        let handles: Vec<_> = payloads
            .iter()
            .cloned()
            .map(|payload| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        atomic_write(&path, &payload).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let last = fs::read(&path).unwrap();
        assert!(
            payloads.contains(&last),
            "final contents must be one complete payload"
        );
        assert_dir_holds_only(path.parent().unwrap(), &["file.bin"]);

        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    fn seq_of(values: &'static [u64]) -> impl FnMut() -> u64 {
        let mut it = values.iter().copied();
        move || it.next().expect("sequence exhausted")
    }

    #[test]
    fn stale_temp_leftover_is_skipped_and_untouched() {
        let target = scratch_path("stale");
        let dir = target.parent().unwrap().to_path_buf();
        fs::create_dir_all(&dir).unwrap();
        let leftover = temp_candidate(&target, 0).unwrap();
        fs::write(&leftover, b"stale").unwrap();

        let mut seq = seq_of(&[0, 1]);
        write_via_temp(&target, b"new", &mut seq).unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(fs::read(&leftover).unwrap(), b"stale");
        assert!(!temp_candidate(&target, 1).unwrap().exists());

        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn preplaced_symlink_temp_is_never_followed() {
        let target = scratch_path("symlink");
        let dir = target.parent().unwrap().to_path_buf();
        fs::create_dir_all(&dir).unwrap();
        let outside = dir.parent().unwrap().join("outside.txt");
        fs::write(&outside, b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, temp_candidate(&target, 0).unwrap()).unwrap();

        let mut seq = seq_of(&[0, 1]);
        write_via_temp(&target, b"new", &mut seq).unwrap();

        assert_eq!(fs::read(&outside).unwrap(), b"outside");
        assert_eq!(fs::read(&target).unwrap(), b"new");

        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn temp_candidate_rejects_path_without_file_name() {
        for p in ["..", "/"] {
            let err = temp_candidate(Path::new(p), 0).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{p}");
        }
    }

    #[test]
    fn atomic_write_without_file_name_creates_no_directory() {
        let root = scratch_path("nameless");
        let root = root.parent().unwrap().parent().unwrap().to_path_buf();
        let made = root.join("made");
        let err = atomic_write(&made.join(".."), b"x").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(!made.exists(), "parent created for a nameless path");
        let _ = fs::remove_dir_all(&root);
    }

    // --- absolute HOME / APPDATA validation -------------------------------

    #[test]
    fn ios_dirs_reject_empty_and_relative_home() {
        for bad in ["", "rel/home"] {
            assert_eq!(ios_data_dir_from(Some(bad)), None, "{bad:?}");
            assert_eq!(ios_cache_dir_from(Some(bad)), None, "{bad:?}");
        }
        assert_eq!(
            ios_cache_dir_from(Some("/home/x")),
            Some(PathBuf::from("/home/x/Library/Caches"))
        );
    }

    #[test]
    fn macos_dir_from_rejects_empty_and_relative_home() {
        for bad in ["", "rel/home"] {
            assert_eq!(
                macos_data_dir_from(None, Some(bad), "myapp", NEVER),
                None,
                "{bad:?}"
            );
        }
        assert_eq!(
            macos_data_dir_from(None, Some("/Users/a"), "myapp", NEVER),
            Some(PathBuf::from("/Users/a/Library/Application Support"))
        );
    }

    #[test]
    fn legacy_dirs_reject_empty_and_relative_home() {
        for bad in ["", "rel/home"] {
            assert_eq!(legacy_data_dir_from(None, Some(bad)), None, "{bad:?}");
            assert_eq!(legacy_cache_dir_from(None, Some(bad)), None, "{bad:?}");
        }
    }

    #[test]
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    fn unix_dirs_reject_empty_and_relative_home() {
        for bad in ["", "rel/home"] {
            assert_eq!(data_dir_from(None, Some(bad)), None, "{bad:?}");
            assert_eq!(cache_dir_from(None, Some(bad)), None, "{bad:?}");
        }
        assert_eq!(
            data_dir_from(None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.local/share"))
        );
    }

    #[test]
    fn absolute_env_rejects_empty_and_relative_and_keeps_absolute() {
        assert_eq!(absolute_env("APPDATA", None), None);
        assert_eq!(absolute_env("APPDATA", Some("")), None);
        assert_eq!(absolute_env("APPDATA", Some("rel/home")), None);
        let abs = std::env::temp_dir();
        assert_eq!(absolute_env("APPDATA", abs.to_str()), Some(abs.clone()));
    }

    #[test]
    #[cfg(windows)]
    fn windows_dirs_reject_empty_and_relative() {
        for bad in ["", "rel\\home"] {
            assert_eq!(data_dir_from(Some(bad)), None, "{bad:?}");
            assert_eq!(cache_dir_from(Some(bad)), None, "{bad:?}");
        }
    }
}
