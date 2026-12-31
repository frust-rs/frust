//! Desktop backend: maps a [`Request`] onto `rfd`'s synchronous dialog; a folder
//! grant is just its absolute path.

use std::path::{Path, PathBuf};

use crate::export::{CopyProgress, copy_file_with};
use crate::folder::write_into;
use crate::{
    AddedAccess, CallOptions, ExportOutcome, FileDialogError, FolderEntry, FolderGrant, Kind,
    ListOptions, Request, WriteOptions, WrittenFile,
};

/// A desktop grant holds nothing beyond its path.
pub(crate) struct GrantState;

/// Shows the dialog and blocks; an empty result means the user dismissed it.
///
/// A native dialog cannot be closed from another thread, so the token is checked before it
/// shows and again once it returns.
pub(crate) fn show(request: Request) -> Result<Vec<PathBuf>, FileDialogError> {
    request.options.check()?;
    let kind = request.kind;
    let options = request.options.clone();
    let dialog = build(request);
    let picked = match kind {
        Kind::OpenFile => dialog.pick_file().into_iter().collect(),
        Kind::OpenFiles => absolute_only(dialog.pick_files().unwrap_or_default()),
        Kind::SaveFile => dialog.save_file().into_iter().collect(),
        Kind::PickFolder => dialog.pick_folder().into_iter().collect(),
    };
    options.check()?;
    Ok(picked)
}

pub(crate) fn pick_folder(request: Request) -> Result<Option<FolderGrant>, FileDialogError> {
    let mut picked = show(request)?;
    picked.pop().map(grant_for).transpose()
}

/// A desktop grant is a plain path, so every one of them is writable.
pub(crate) fn pick_folder_for_writing(
    request: Request,
) -> Result<Option<FolderGrant>, FileDialogError> {
    pick_folder(request)
}

pub(crate) fn is_writable(_grant: &FolderGrant) -> bool {
    true
}

pub(crate) fn write_file(
    grant: &FolderGrant,
    name: &str,
    source: &Path,
    options: &WriteOptions,
) -> Result<WrittenFile, FileDialogError> {
    let root = grant.local_path().ok_or(FileDialogError::AccessLost)?;
    write_into(root, name, source, &options.call)
}

pub(crate) fn restore_folder(token: &str) -> Result<FolderGrant, FileDialogError> {
    let path = PathBuf::from(token);
    if !path.is_absolute() || !path.is_dir() {
        return Err(FileDialogError::AccessLost);
    }
    grant_for(path)
}

pub(crate) fn list_folder(
    grant: &FolderGrant,
    options: &ListOptions,
) -> Result<Vec<FolderEntry>, FileDialogError> {
    let root = grant.local_path().ok_or(FileDialogError::AccessLost)?;
    crate::walk::list(root, options)
}

pub(crate) fn resolve_entry(
    grant: &FolderGrant,
    segments: &[&str],
) -> Result<Option<FolderEntry>, FileDialogError> {
    let root = grant.local_path().ok_or(FileDialogError::AccessLost)?;
    crate::walk::entry(root, segments)
}

pub(crate) fn release_folder(_state: GrantState, _token: &str) {}

/// A path grant holds nothing to give back.
pub(crate) fn release_added(_state: GrantState, _token: &str) {}

/// A path grant shares no persisted permission, so a pick adds none.
pub(crate) fn grant_added_access(_state: &GrantState) -> AddedAccess {
    AddedAccess::None
}

pub(crate) fn release_added_write(_state: GrantState, _token: &str) {}

/// Refuses a bad `source` before asking the user anything, then copies it to the
/// chosen destination. The copy runs in chunks, checks the token between them and reports
/// progress.
pub(crate) fn export_file(
    request: Request,
    source: &Path,
) -> Result<ExportOutcome, FileDialogError> {
    if !source.is_file() {
        log::warn!("frust-file-dialogs: the export source is not a readable file");
        return Err(FileDialogError::Io);
    }
    let options = request.options.clone();
    let Some(destination) = show(request)?.pop() else {
        return Ok(ExportOutcome::Cancelled);
    };
    copy_reporting(source, &destination, &options)?;
    Ok(ExportOutcome::Saved)
}

/// Copies `source` over `destination` as one item, honouring the call's token and reporting
/// its progress.
fn copy_reporting(
    source: &Path,
    destination: &Path,
    options: &CallOptions,
) -> Result<(), FileDialogError> {
    let progress = CopyProgress::start(options);
    copy_file_with(
        source,
        destination,
        options.cancel.as_ref(),
        &mut |copied, total| progress.copied(copied, total),
    )?;
    progress.finish();
    Ok(())
}

pub(crate) fn copy_content_uri(_uri: &str, _destination: &Path) -> Result<(), FileDialogError> {
    Err(FileDialogError::Unsupported)
}

pub(crate) fn read_content_uri(_uri: &str, _max_bytes: u64) -> Result<Vec<u8>, FileDialogError> {
    Err(FileDialogError::Unsupported)
}

pub(crate) fn read_prefix_content_uri(
    _uri: &str,
    _max_bytes: u64,
) -> Result<Vec<u8>, FileDialogError> {
    Err(FileDialogError::Unsupported)
}

/// A token is a `&str`, so a path that is not valid UTF-8 cannot be persisted.
fn grant_for(path: PathBuf) -> Result<FolderGrant, FileDialogError> {
    let Some(token) = path.to_str().map(str::to_owned) else {
        log::warn!("frust-file-dialogs: the chosen folder's path is not valid UTF-8");
        return Err(FileDialogError::Platform);
    };
    Ok(FolderGrant {
        token,
        local_path: Some(path),
        state: GrantState,
    })
}

/// A dialog only ever names absolute paths; the zenity fallback's `|` split can
/// leave relative fragments of one file name, which are never a selection.
fn absolute_only(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().filter(|p| p.is_absolute()).collect()
}

fn build(request: Request) -> rfd::FileDialog {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = request.title {
        dialog = dialog.set_title(title);
    }
    if let Some(directory) = request.directory {
        dialog = dialog.set_directory(directory);
    }
    if let Some(name) = request.file_name {
        dialog = dialog.set_file_name(name);
    }
    for filter in &request.filters {
        dialog = dialog.add_filter(filter.name(), filter.extensions());
    }
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileFilter;
    use crate::test_dir::TestDir;

    #[test]
    fn relative_fragments_of_a_split_selection_are_dropped() {
        // `temp_dir` is absolute on every target (`/tmp/..`, `C:\\..`); a bare name never is.
        let report = std::env::temp_dir().join("report");
        let picked = absolute_only(vec![report.clone(), PathBuf::from(".env")]);
        assert_eq!(picked, vec![report]);
    }

    #[test]
    fn build_accepts_a_full_request_without_showing_it() {
        let _ = build(Request {
            kind: Kind::SaveFile,
            title: Some("t".into()),
            directory: Some("/tmp".into()),
            file_name: Some("a.txt".into()),
            filters: vec![FileFilter::new("Text", &["txt"])],
            options: Default::default(),
        });
    }

    #[test]
    fn restore_of_a_missing_folder_is_access_lost() {
        let dir = TestDir::new();
        let token = dir.path().join("gone");
        let result = FolderGrant::restore(token.to_str().unwrap());
        assert_eq!(result.unwrap_err(), FileDialogError::AccessLost);
    }

    #[test]
    fn restore_of_a_file_or_relative_token_is_access_lost() {
        let dir = TestDir::new();
        let file = dir.write("file.txt", b"f");
        for token in [file.to_str().unwrap(), "relative/path", ""] {
            let result = FolderGrant::restore(token);
            assert_eq!(
                result.unwrap_err(),
                FileDialogError::AccessLost,
                "{token:?}"
            );
        }
    }

    #[test]
    fn debug_output_hides_the_token_and_path() {
        let dir = TestDir::new();
        let grant = FolderGrant::restore(dir.path().to_str().unwrap()).unwrap();
        assert_eq!(format!("{grant:?}"), "FolderGrant { .. }");
    }

    #[test]
    fn a_restored_grant_exposes_its_path_lists_and_releases() {
        let dir = TestDir::new();
        dir.write("a.txt", b"a");
        let token = dir.path().to_str().unwrap();
        let grant = FolderGrant::restore(token).unwrap();
        assert_eq!(grant.token(), token);
        assert_eq!(grant.local_path(), Some(dir.path()));
        let entries = grant.list(&ListOptions::new()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "a.txt");
        grant.release();
    }

    #[test]
    fn releasing_the_added_access_leaves_the_folder_usable() {
        let dir = TestDir::new();
        dir.write("a.txt", b"a");
        let token = dir.path().to_str().unwrap();
        let older = FolderGrant::restore(token).unwrap();
        FolderGrant::restore(token).unwrap().release_added();
        assert_eq!(older.list(&ListOptions::new()).unwrap().len(), 1);
        assert!(FolderGrant::restore(token).is_ok());
    }

    #[test]
    fn a_path_grant_has_no_added_access() {
        let dir = TestDir::new();
        assert_eq!(grant_on(&dir).added_access(), AddedAccess::None);
    }

    #[test]
    fn releasing_the_added_write_access_leaves_the_folder_listable() {
        let dir = TestDir::new();
        dir.write("a.txt", b"a");
        let older = grant_on(&dir);
        grant_on(&dir).release_added_write();
        assert_eq!(older.list(&ListOptions::new()).unwrap().len(), 1);
        assert!(older.is_writable());
    }

    #[test]
    fn a_grant_whose_folder_disappears_reports_access_lost() {
        let dir = TestDir::new();
        let token = dir.write("kept/a.txt", b"a");
        let kept = token.parent().unwrap();
        let grant = FolderGrant::restore(kept.to_str().unwrap()).unwrap();
        std::fs::remove_dir_all(kept).unwrap();
        assert_eq!(
            grant.list(&ListOptions::new()),
            Err(FileDialogError::AccessLost)
        );
    }

    fn grant_on(dir: &TestDir) -> FolderGrant {
        FolderGrant::restore(dir.path().to_str().unwrap()).unwrap()
    }

    #[test]
    fn an_entry_looked_up_by_path_equals_the_listed_one() {
        let dir = TestDir::new();
        dir.write("top.txt", b"t");
        dir.write("sub/deep/two.png", b"22");
        let grant = grant_on(&dir);
        let listed = grant.list(&ListOptions::new().recursive(true)).unwrap();
        for relative in ["top.txt", "sub/deep/two.png"] {
            let found = grant.entry(relative).unwrap().expect("file found");
            let same = listed
                .iter()
                .find(|e| e.relative_path == relative)
                .expect("file listed");
            assert_eq!(&found, same);
        }
        let two = grant.entry("sub/deep/two.png").unwrap().unwrap();
        assert_eq!(two.read_to_vec(16).unwrap(), b"22");
        let out = dir.path().join("out");
        assert_eq!(two.copy_to(&out).unwrap(), out.join("two.png"));
    }

    #[test]
    fn a_missing_file_or_a_folder_is_no_entry() {
        let dir = TestDir::new();
        dir.write("sub/a.txt", b"a");
        dir.write(".hidden/b.txt", b"b");
        let grant = grant_on(&dir);
        for relative in [
            "missing.txt",
            "sub/missing.txt",
            "missing/a.txt",
            "sub",
            "sub/a.txt/inner",
            "SUB/a.txt",
            "sub/A.txt",
            ".hidden/b.txt",
        ] {
            assert_eq!(grant.entry(relative), Ok(None), "{relative:?}");
        }
    }

    #[test]
    fn an_entry_path_that_climbs_or_is_absolute_is_refused() {
        let dir = TestDir::new();
        dir.write("sub/a.txt", b"a");
        let grant = grant_on(&dir);
        let absolute = dir.path().join("sub").join("a.txt");
        for relative in [
            "..",
            "../a.txt",
            "sub/../sub/a.txt",
            absolute.to_str().unwrap(),
        ] {
            assert_eq!(
                grant.entry(relative),
                Err(FileDialogError::Io),
                "{relative:?}"
            );
        }
    }

    #[test]
    fn an_entry_of_a_folder_that_disappeared_is_access_lost() {
        let dir = TestDir::new();
        dir.write("kept/a.txt", b"a");
        let kept = dir.path().join("kept");
        let grant = FolderGrant::restore(kept.to_str().unwrap()).unwrap();
        std::fs::remove_dir_all(&kept).unwrap();
        assert_eq!(grant.entry("a.txt"), Err(FileDialogError::AccessLost));
    }

    #[cfg(unix)]
    #[test]
    fn an_entry_through_a_link_is_none() {
        use std::os::unix::fs::symlink;
        let outside = TestDir::new();
        let secret = outside.write("secret.txt", b"s");
        let dir = TestDir::new();
        dir.write("real/a.txt", b"a");
        symlink(&secret, dir.path().join("linked-file.txt")).unwrap();
        symlink(outside.path(), dir.path().join("linked-dir")).unwrap();
        symlink(dir.path().join("real"), dir.path().join("linked-real")).unwrap();
        let grant = grant_on(&dir);
        assert!(grant.entry("real/a.txt").unwrap().is_some());
        for relative in [
            "linked-file.txt",
            "linked-dir/secret.txt",
            "linked-real/a.txt",
        ] {
            assert_eq!(grant.entry(relative), Ok(None), "{relative:?}");
        }
    }

    fn folder_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn write_file_copies_the_bytes_and_returns_the_name() {
        let from = TestDir::new();
        let source = from.write("source.bin", b"payload");
        let dir = TestDir::new();
        let written = grant_on(&dir)
            .write_file(&source, "out.bin", &WriteOptions::new())
            .unwrap();
        assert_eq!(written.name, "out.bin");
        assert_eq!(
            std::fs::read(dir.path().join("out.bin")).unwrap(),
            b"payload"
        );
        assert_eq!(folder_names(dir.path()), ["out.bin"]);
    }

    #[test]
    fn write_file_never_overwrites() {
        let from = TestDir::new();
        let first = from.write("first", b"one");
        let second = from.write("second", b"two");
        let dir = TestDir::new();
        let grant = grant_on(&dir);
        let options = WriteOptions::new();
        let a = grant.write_file(&first, "photo.png", &options).unwrap();
        let b = grant.write_file(&second, "photo.png", &options).unwrap();
        assert_eq!(
            (a.name.as_str(), b.name.as_str()),
            ("photo.png", "photo-1.png")
        );
        assert_eq!(std::fs::read(dir.path().join(a.name)).unwrap(), b"one");
        assert_eq!(std::fs::read(dir.path().join(b.name)).unwrap(), b"two");
    }

    #[test]
    fn write_file_refuses_a_name_that_is_not_one_file_name() {
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        let grant = grant_on(&dir);
        for name in [
            "", " ", ".", "..", "sub/a", "../a", "/a", "a/", "a\\b", "a\0b",
        ] {
            assert_eq!(
                grant.write_file(&source, name, &WriteOptions::new()),
                Err(FileDialogError::Io),
                "{name:?}"
            );
        }
        assert_eq!(folder_names(dir.path()), ["sub"]);
        assert!(folder_names(&dir.path().join("sub")).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn write_file_refuses_a_name_windows_cannot_store() {
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        let grant = grant_on(&dir);
        for name in ["a:b", "a?", "a\tb", "a.", "a ", "NUL", "com1.txt"] {
            assert_eq!(
                grant.write_file(&source, name, &WriteOptions::new()),
                Err(FileDialogError::Io),
                "{name:?}"
            );
        }
        assert!(folder_names(dir.path()).is_empty());
    }

    #[test]
    fn a_pre_cancelled_write_leaves_the_folder_empty() {
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        let token = crate::CancelToken::new();
        token.cancel();
        let options = WriteOptions::new().cancel(token);
        let grant = grant_on(&dir);
        // The token wins over a bad name too: it is checked first.
        for name in ["a", "sub/a"] {
            assert_eq!(
                grant.write_file(&source, name, &options),
                Err(FileDialogError::Cancelled)
            );
        }
        assert!(folder_names(dir.path()).is_empty());
    }

    #[test]
    fn a_write_cancelled_part_way_leaves_the_folder_empty() {
        let from = TestDir::new();
        let source = from.write("source", &vec![5u8; 256 * 1024]);
        let dir = TestDir::new();
        let token = crate::CancelToken::new();
        let fire = token.clone();
        // The first report comes before the copy, so the copy sees the token mid-call.
        let options = WriteOptions::new()
            .cancel(token)
            .on_progress(move |_| fire.cancel());
        assert_eq!(
            grant_on(&dir).write_file(&source, "a", &options),
            Err(FileDialogError::Cancelled)
        );
        assert!(folder_names(dir.path()).is_empty());
    }

    #[test]
    fn a_failed_write_leaves_the_folder_empty() {
        let from = TestDir::new();
        let dir = TestDir::new();
        let grant = grant_on(&dir);
        for source in [from.path().join("missing"), from.path().to_path_buf()] {
            assert_eq!(
                grant.write_file(&source, "a", &WriteOptions::new()),
                Err(FileDialogError::Io)
            );
        }
        assert!(folder_names(dir.path()).is_empty());
    }

    #[test]
    fn a_write_into_a_folder_that_disappeared_is_access_lost() {
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        dir.write("kept/a.txt", b"a");
        let kept = dir.path().join("kept");
        let grant = FolderGrant::restore(kept.to_str().unwrap()).unwrap();
        std::fs::remove_dir_all(&kept).unwrap();
        assert_eq!(
            grant.write_file(&source, "a", &WriteOptions::new()),
            Err(FileDialogError::AccessLost)
        );
        assert!(!kept.exists());
    }

    #[test]
    fn write_progress_reaches_the_end() {
        let from = TestDir::new();
        let dir = TestDir::new();
        let grant = grant_on(&dir);
        for (name, bytes) in [("full", vec![1u8; 256 * 1024]), ("empty", Vec::new())] {
            let source = from.write(name, &bytes);
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let log = seen.clone();
            let options = WriteOptions::new().on_progress(move |p| log.lock().unwrap().push(p));
            grant.write_file(&source, name, &options).unwrap();
            let seen = seen.lock().unwrap();
            let last = seen.last().expect("progress reported");
            assert_eq!(
                (last.items, last.done, last.fraction),
                (1, 1, 1.0),
                "{name}"
            );
        }
    }

    #[test]
    fn a_grant_restored_from_its_token_is_writable() {
        let dir = TestDir::new();
        let grant = grant_on(&dir);
        assert!(grant.is_writable());
        assert!(FolderGrant::restore(grant.token()).unwrap().is_writable());
    }

    #[test]
    fn export_refuses_a_missing_source_before_showing_a_dialog() {
        let dir = TestDir::new();
        let request = Request {
            kind: Kind::SaveFile,
            title: None,
            directory: None,
            file_name: None,
            filters: Vec::new(),
            options: Default::default(),
        };
        assert_eq!(
            export_file(request, &dir.path().join("missing.txt")),
            Err(FileDialogError::Io)
        );
    }

    #[test]
    fn show_refuses_a_cancelled_token_before_any_dialog() {
        let token = crate::CancelToken::new();
        token.cancel();
        let request = Request {
            kind: Kind::OpenFile,
            title: None,
            directory: None,
            file_name: None,
            filters: Vec::new(),
            options: crate::CallOptions {
                progress: None,
                cancel: Some(token),
            },
        };
        assert_eq!(show(request), Err(FileDialogError::Cancelled));
    }
}
