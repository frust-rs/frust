//! What the test modules of the ImageIO readers (`apple_decode`, `apple_auxiliary`) share.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// ImageIO loads its private codecs by leaf name through `DYLD_LIBRARY_PATH`, so a directory
/// there holding `libpng`/`libjpeg` (Homebrew's `lib`, for one) replaces them and the first
/// decode dies with `SIGBUS`. When the variable is set, run the calling module's test `$name`
/// again in a child process without it and report its outcome; `true` means the child ran it.
macro_rules! rerun_without_dyld_library_path {
    ($name:expr $(,)?) => {
        $crate::apple_test_support::rerun_in_child(module_path!(), $name)
    };
}
pub(crate) use rerun_without_dyld_library_path;

/// The body of [`rerun_without_dyld_library_path!`], which supplies the caller's `module`.
pub(crate) fn rerun_in_child(module: &str, name: &str) -> bool {
    if std::env::var_os("DYLD_LIBRARY_PATH").is_none_or(|v| v.is_empty()) {
        return false;
    }
    // The test filter takes the path without the crate name.
    let module = module.split_once("::").map_or(module, |(_, rest)| rest);
    let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            &format!("{module}::{name}"),
            "--exact",
            "--quiet",
            "--test-threads",
            "1",
        ])
        .env_remove("DYLD_LIBRARY_PATH")
        .status()
        .expect("rerun the test");
    assert!(status.success(), "{name} failed in the child process");
    true
}

/// A path in the temporary directory that no other `TempFile` of this process has, whose file is
/// removed on drop. Nothing is created here.
pub(crate) struct TempFile(pub(crate) PathBuf);

impl TempFile {
    pub(crate) fn new(tag: &str, ext: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!(
            "frust-photo-apple-{tag}-{}-{n}.{ext}",
            std::process::id()
        )))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
