//! Exporting a file: the outcome type and the copy step shared with
//! [`FolderEntry::copy_to`](crate::FolderEntry::copy_to).

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::cancel::ProgressThrottle;
use crate::{CallOptions, CancelToken, FileDialogError, FileProgress};

/// What [`FileDialog::export_file`](crate::FileDialog::export_file) did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportOutcome {
    /// The file was written to the place the user chose.
    Saved,
    /// The user dismissed the dialog; nothing was written.
    Cancelled,
}

/// Logs the detail of a failed file operation and reduces it to the payload-free
/// variant. `std::io::Error`'s text carries the OS reason, never a path.
pub(crate) fn io_error(err: std::io::Error) -> FileDialogError {
    log::warn!("frust-file-dialogs: file operation failed: {err}");
    FileDialogError::Io
}

/// Bytes moved between cancel checks and progress reports.
const CHUNK: usize = 64 * 1024;

/// Staging names tried before giving up.
const MAX_STAGING_ATTEMPTS: u32 = 1024;

/// Copies `source` over `destination` in chunks, calling `progress(copied, total)` after each
/// and checking `cancel` before each.
///
/// The bytes go to a temporary sibling that replaces `destination` only once complete, so a
/// cancel or failure leaves no partial file and an existing destination keeps its contents.
/// The sibling's name does not depend on the destination's (a long destination name cannot
/// overflow the filename limit) and is unique per copy in progress, so two copies to one
/// destination never share it. See [`stage_copy`] for its mode.
#[allow(dead_code)] // Used by the desktop and iOS arms.
pub(crate) fn copy_file_with(
    source: &Path,
    destination: &Path,
    cancel: Option<&CancelToken>,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), FileDialogError> {
    if cancel.is_some_and(CancelToken::is_cancelled) {
        return Err(FileDialogError::Cancelled);
    }
    // Writing onto the source's own path would truncate it.
    if is_same_file(source, destination) {
        return Ok(());
    }
    stage_copy(source, destination, cancel, progress)?
        .replace(destination)
        .map_err(io_error)
}

/// Copies `source` into a staging sibling of `destination`, as [`copy_file_with`] does, and
/// returns it complete. `destination` itself is not touched.
///
/// On Unix the staging file is created with mode 0600 and takes the source's mode once complete.
pub(crate) fn stage_copy(
    source: &Path,
    destination: &Path,
    cancel: Option<&CancelToken>,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Staged, FileDialogError> {
    let cancelled = || cancel.is_some_and(CancelToken::is_cancelled);
    let mut reader = File::open(source).map_err(io_error)?;
    let metadata = reader.metadata().map_err(io_error)?;
    // The guard is bound first, so that on a failure the file is closed before it is removed.
    let (staged, mut writer) = Staged::create(destination)?;
    copy_chunks(
        &mut reader,
        &mut writer,
        metadata.len(),
        &cancelled,
        progress,
    )?;
    writer.sync_all().map_err(io_error)?;
    apply_mode(&writer, &metadata)?;
    Ok(staged)
}

/// Creates an empty staging sibling of `destination`, has `fill` write or replace it by path, and
/// returns it. For a copy done elsewhere, such as by the Android host.
pub(crate) fn stage_with(
    destination: &Path,
    fill: impl FnOnce(&Path) -> Result<(), FileDialogError>,
) -> Result<Staged, FileDialogError> {
    // The open file is closed here; `fill` goes by path.
    let staged = Staged::create(destination)?.0;
    fill(&staged.path)?;
    Ok(staged)
}

/// A staging file, complete once a `stage_*` function returns it. Its name is removed when this drops, also on unwind, unless the file
/// was moved away.
pub(crate) struct Staged {
    path: PathBuf,
    moved: bool,
}

impl Staged {
    /// Creates the empty staging file next to `destination` and returns it open.
    fn create(destination: &Path) -> Result<(Self, File), FileDialogError> {
        let (path, writer) = create_partial(destination)?;
        Ok((Self { path, moved: false }, writer))
    }

    /// Moves the file over `destination`, replacing what is there.
    fn replace(mut self, destination: &Path) -> std::io::Result<()> {
        std::fs::rename(&self.path, destination)?;
        self.moved = true;
        Ok(())
    }

    /// Gives the file the name `destination`, or fails with [`ErrorKind::AlreadyExists`] and
    /// leaves what is there alone. May be tried again with another name.
    ///
    /// Where the volume has hard links (APFS, ext4, NTFS and most others, on macOS, iOS, Linux
    /// and Windows alike) this is one atomic step that cannot replace anything. A volume without
    /// them (FAT and exFAT, some network shares) or a sandbox that denies them gets
    /// [`claim_then_move`](Self::claim_then_move), with its short window.
    pub(crate) fn move_to_new(&mut self, destination: &Path) -> std::io::Result<()> {
        match std::fs::hard_link(&self.path, destination) {
            // The staging name goes when this drops.
            Ok(()) => Ok(()),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Err(err),
            Err(_) => self.claim_then_move(destination),
        }
    }

    /// Creates `destination` empty, which fails if it exists, and renames over it at once. Only a
    /// file put there between those two calls could be replaced.
    fn claim_then_move(&mut self, destination: &Path) -> std::io::Result<()> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        if let Err(err) = std::fs::rename(&self.path, destination) {
            // Only the claim made above, which is empty.
            if std::fs::symlink_metadata(destination).is_ok_and(|meta| meta.len() == 0) {
                let _ = std::fs::remove_file(destination);
            }
            return Err(err);
        }
        self.moved = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.moved {
            return;
        }
        match std::fs::remove_file(&self.path) {
            Err(err) if err.kind() != ErrorKind::NotFound => log::warn!(
                "frust-file-dialogs: a hidden temporary file was not removed: {:?}",
                err.kind()
            ),
            _ => {}
        }
    }
}

/// Reports a one-file copy through the call's throttled callback.
#[allow(dead_code)] // Used by the desktop and iOS arms.
pub(crate) struct CopyProgress(Option<ProgressThrottle>);

#[allow(dead_code)] // Used by the desktop and iOS arms.
impl CopyProgress {
    /// Reports the start.
    pub(crate) fn start(options: &CallOptions) -> Self {
        let progress = Self(options.progress.clone().map(ProgressThrottle::new));
        progress.report(0, 0.0);
        progress
    }

    /// Reports `copied` of `total` bytes. An empty file has no fraction before it is finished.
    pub(crate) fn copied(&self, copied: u64, total: u64) {
        let fraction = if total == 0 {
            0.0
        } else {
            copied as f64 / total as f64
        };
        self.report(0, fraction);
    }

    pub(crate) fn finish(&self) {
        self.report(1, 1.0);
    }

    fn report(&self, done: usize, fraction: f64) {
        if let Some(throttle) = &self.0 {
            throttle.report(FileProgress {
                items: 1,
                done,
                fraction,
            });
        }
    }
}

/// Applies the source's access bits to the staged file, without setuid, setgid or sticky.
/// Best effort: a volume with fixed modes (exFAT, for one) refuses this, and a finished copy
/// that keeps its private staging mode is better than a lost one.
#[cfg(unix)]
fn apply_mode(writer: &File, metadata: &std::fs::Metadata) -> Result<(), FileDialogError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = metadata.permissions().mode() & 0o777;
    if let Err(err) = writer.set_permissions(std::fs::Permissions::from_mode(mode)) {
        log::warn!("frust-file-dialogs: the copy keeps its private mode: {err}");
    }
    Ok(())
}

/// Other platforms: best effort, as `fs::copy` carries the permissions over.
#[cfg(not(unix))]
fn apply_mode(writer: &File, metadata: &std::fs::Metadata) -> Result<(), FileDialogError> {
    let _ = writer.set_permissions(metadata.permissions());
    Ok(())
}

fn copy_chunks(
    reader: &mut File,
    writer: &mut File,
    total: u64,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), FileDialogError> {
    let mut buffer = vec![0u8; CHUNK];
    let mut copied = 0u64;
    loop {
        if cancelled() {
            return Err(FileDialogError::Cancelled);
        }
        let read = reader.read(&mut buffer).map_err(io_error)?;
        if read == 0 {
            return Ok(());
        }
        writer.write_all(&buffer[..read]).map_err(io_error)?;
        copied += read as u64;
        progress(copied.min(total), total);
    }
}

/// Distinguishes the staging files of copies in progress within this process.
static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Creates the staging file next to `destination` and returns it with its path. The name is
/// `.frust-<pid>-<counter>.partial`, independent of the destination's name; a name already in
/// use (for example a stale file from an earlier process with the same pid) is skipped.
fn create_partial(destination: &Path) -> Result<(PathBuf, File), FileDialogError> {
    for _ in 0..MAX_STAGING_ATTEMPTS {
        let id = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let partial =
            destination.with_file_name(format!(".frust-{}-{id}.partial", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&partial) {
            Ok(file) => return Ok((partial, file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(io_error(err)),
        }
    }
    log::warn!("frust-file-dialogs: no free staging name left in the destination folder");
    Err(FileDialogError::Io)
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    fn copy_file(source: &Path, destination: &Path) -> Result<(), FileDialogError> {
        copy_file_with(source, destination, None, &mut |_, _| {})
    }

    #[test]
    fn copies_over_an_existing_destination() {
        let dir = TestDir::new();
        let source = dir.write("source.txt", b"new contents");
        let destination = dir.write("destination.txt", b"old");
        copy_file(&source, &destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new contents");
        assert_eq!(std::fs::read(&source).unwrap(), b"new contents");
    }

    #[test]
    fn copying_a_file_onto_itself_keeps_its_contents() {
        let dir = TestDir::new();
        let source = dir.write("same.txt", b"keep me");
        copy_file(&source, &source).unwrap();
        assert_eq!(std::fs::read(&source).unwrap(), b"keep me");
    }

    #[test]
    fn a_failed_copy_reports_io_and_creates_nothing() {
        let dir = TestDir::new();
        let destination = dir.path().join("destination.txt");
        let result = copy_file(&dir.path().join("missing.txt"), &destination);
        assert_eq!(result, Err(FileDialogError::Io));
        assert!(!destination.exists());
    }

    fn big_source(dir: &TestDir) -> PathBuf {
        dir.write("big.bin", &vec![7u8; CHUNK * 4 + 123])
    }

    fn leftovers(dir: &TestDir) -> Vec<String> {
        std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_cancelled_copy_leaves_no_partial_file() {
        let dir = TestDir::new();
        let source = big_source(&dir);
        let destination = dir.path().join("out.bin");
        let token = CancelToken::new();
        let mut chunks = 0;
        let result = copy_file_with(&source, &destination, Some(&token), &mut |_, _| {
            chunks += 1;
            if chunks == 2 {
                token.cancel();
            }
        });
        assert_eq!(result, Err(FileDialogError::Cancelled));
        assert_eq!(chunks, 2);
        assert!(!destination.exists());
        assert_eq!(leftovers(&dir), ["big.bin"]);
    }

    #[test]
    fn a_cancelled_copy_keeps_an_existing_destination() {
        let dir = TestDir::new();
        let source = big_source(&dir);
        let destination = dir.write("out.bin", b"old contents");
        let token = CancelToken::new();
        let result = copy_file_with(&source, &destination, Some(&token), &mut |_, _| {
            token.cancel();
        });
        assert_eq!(result, Err(FileDialogError::Cancelled));
        assert_eq!(std::fs::read(&destination).unwrap(), b"old contents");
        assert_eq!(leftovers(&dir).len(), 2);
    }

    #[test]
    fn an_already_cancelled_copy_touches_nothing() {
        let dir = TestDir::new();
        let source = big_source(&dir);
        let destination = dir.write("out.bin", b"old");
        let token = CancelToken::new();
        token.cancel();
        let result = copy_file_with(&source, &destination, Some(&token), &mut |_, _| {});
        assert_eq!(result, Err(FileDialogError::Cancelled));
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");
    }

    #[test]
    fn progress_counts_bytes_up_to_the_total() {
        let dir = TestDir::new();
        let source = big_source(&dir);
        let destination = dir.path().join("out.bin");
        let mut seen = Vec::new();
        copy_file_with(&source, &destination, None, &mut |c, t| seen.push((c, t))).unwrap();
        let total = (CHUNK * 4 + 123) as u64;
        assert_eq!(seen.len(), 5);
        assert!(seen.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(seen.last(), Some(&(total, total)));
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            std::fs::read(&source).unwrap()
        );
        assert_eq!(leftovers(&dir).len(), 2);
    }

    #[test]
    fn a_panicking_progress_callback_leaves_no_partial_file() {
        let dir = TestDir::new();
        let source = big_source(&dir);
        let destination = dir.write("out.bin", b"old");
        let caught = std::panic::catch_unwind(|| {
            copy_file_with(&source, &destination, None, &mut |_, _| panic!("callback"))
        });
        assert!(caught.is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");
        assert_eq!(leftovers(&dir).len(), 2);
    }

    /// Both ways a staged file takes a new name, the second as on a volume without hard links.
    #[test]
    fn a_staged_file_takes_only_a_free_name() {
        type Step = fn(&mut Staged, &Path) -> std::io::Result<()>;
        for step in [Staged::move_to_new as Step, Staged::claim_then_move] {
            let dir = TestDir::new();
            let source = dir.write("source", b"new");
            let taken = dir.write("taken", b"theirs");
            let free = dir.path().join("free");
            let mut staged = stage_copy(&source, &taken, None, &mut |_, _| {}).unwrap();
            let refused = step(&mut staged, &taken).unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read(&taken).unwrap(), b"theirs");
            step(&mut staged, &free).unwrap();
            drop(staged);
            assert_eq!(std::fs::read(&free).unwrap(), b"new");
            assert_eq!(leftovers(&dir).len(), 3);
        }
    }

    /// Keeps the lines this thread logs, for [`logged`].
    struct ThreadLog;

    /// Keyed by thread, so tests running in parallel do not see each other's lines.
    static LINES: std::sync::Mutex<Vec<(std::thread::ThreadId, String)>> =
        std::sync::Mutex::new(Vec::new());

    /// Removes and returns the lines this thread logged.
    fn take_lines() -> Vec<String> {
        let me = std::thread::current().id();
        let mut lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
        let mut mine = Vec::new();
        lines.retain(|(thread, line)| {
            if *thread == me {
                mine.push(line.clone());
            }
            *thread != me
        });
        mine
    }

    impl log::Log for ThreadLog {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }

        fn log(&self, record: &log::Record<'_>) {
            LINES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((std::thread::current().id(), record.args().to_string()));
        }

        fn flush(&self) {}
    }

    /// The lines `f` logs on this thread.
    fn logged(f: impl FnOnce()) -> Vec<String> {
        static INSTALL: std::sync::Once = std::sync::Once::new();
        INSTALL.call_once(|| {
            log::set_logger(&ThreadLog).unwrap();
            log::set_max_level(log::LevelFilter::Warn);
        });
        take_lines();
        f();
        take_lines()
    }

    #[test]
    fn a_staging_name_that_cannot_be_removed_is_logged_once_without_its_path() {
        let dir = TestDir::new();
        let source = dir.write("source", b"new");
        let out = dir.path().join("out");
        let mut staged = stage_copy(&source, &out, None, &mut |_, _| {}).unwrap();
        staged.move_to_new(&out).unwrap();
        // A folder in its place is something `remove_file` refuses everywhere.
        let _ = std::fs::remove_file(&staged.path);
        std::fs::create_dir(&staged.path).unwrap();
        let lines = logged(|| drop(staged));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("was not removed"), "{lines:?}");
        assert!(!lines[0].contains("partial"), "{lines:?}");
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
    }

    #[test]
    fn a_removed_staging_name_logs_nothing() {
        let dir = TestDir::new();
        let source = dir.write("source", b"new");
        let out = dir.path().join("out");
        let mut staged = stage_copy(&source, &out, None, &mut |_, _| {}).unwrap();
        staged.move_to_new(&out).unwrap();
        assert!(logged(|| drop(staged)).is_empty());
        assert_eq!(leftovers(&dir).len(), 2);
    }

    /// The Android host renames its finished copy over the path it is given.
    #[test]
    fn a_staged_file_filled_by_path_is_moved_or_removed() {
        let dir = TestDir::new();
        let out = dir.path().join("out");
        let failed = stage_with(&out, |partial| {
            std::fs::write(partial, b"half").unwrap();
            Err(FileDialogError::Io)
        });
        assert!(failed.is_err());
        assert!(leftovers(&dir).is_empty());
        let replacement = dir.write("replacement", b"whole");
        let mut staged = stage_with(&out, |partial| {
            std::fs::rename(&replacement, partial).map_err(io_error)
        })
        .unwrap();
        assert!(!out.exists());
        staged.move_to_new(&out).unwrap();
        drop(staged);
        assert_eq!(std::fs::read(&out).unwrap(), b"whole");
        assert_eq!(leftovers(&dir), ["out"]);
    }

    #[test]
    fn a_failed_move_removes_only_its_own_claim() {
        let dir = TestDir::new();
        let mut gone = Staged {
            path: dir.path().join("gone"),
            moved: false,
        };
        assert!(gone.claim_then_move(&dir.path().join("out")).is_err());
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn copying_an_empty_file_creates_an_empty_destination() {
        let dir = TestDir::new();
        let source = dir.write("empty", b"");
        let destination = dir.path().join("out");
        copy_file(&source, &destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"");
    }

    #[test]
    fn a_long_destination_name_does_not_overflow_the_staging_name() {
        let dir = TestDir::new();
        let source = dir.write("source.txt", b"payload");
        let name = format!("{}.txt", "n".repeat(240));
        let destination = dir.path().join(&name);
        copy_file(&source, &destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"payload");
        assert_eq!(leftovers(&dir).len(), 2);
    }

    #[test]
    fn staging_names_are_short_and_unique_per_copy() {
        let dir = TestDir::new();
        let destination = dir.path().join("out.bin");
        let (first, _a) = create_partial(&destination).unwrap();
        let (second, _b) = create_partial(&destination).unwrap();
        assert_ne!(first, second);
        for partial in [&first, &second] {
            let name = partial.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.len() < 48 && !name.contains("out.bin"), "{name}");
        }
    }

    #[test]
    fn two_copies_to_one_destination_both_complete() {
        let dir = TestDir::new();
        let source = dir.write("source.bin", &vec![3u8; CHUNK * 3]);
        let destination = dir.path().join("out.bin");
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| copy_file(&source, &destination).unwrap());
            }
        });
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            std::fs::read(&source).unwrap()
        );
        assert_eq!(leftovers(&dir).len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn the_staged_file_is_private_and_takes_the_source_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new();
        let source = dir.write("source.txt", b"data");
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o640)).unwrap();
        let destination = dir.path().join("out.txt");
        let (partial, _file) = create_partial(&destination).unwrap();
        let staged = std::fs::metadata(&partial).unwrap().permissions().mode();
        assert_eq!(staged & 0o077, 0, "group and other get nothing");
        std::fs::remove_file(&partial).unwrap();
        copy_file(&source, &destination).unwrap();
        let mode = std::fs::metadata(&destination)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_drops_the_setuid_and_setgid_bits() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new();
        let source = dir.write("source.txt", b"data");
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o6750)).unwrap();
        let destination = dir.path().join("out.txt");
        copy_file(&source, &destination).unwrap();
        let mode = std::fs::metadata(&destination)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o750);
    }
}
