//! Persistable folder access: [`FolderGrant`], its listing and writing options, and entries.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::backend::{self, GrantState};
use crate::export::{CopyProgress, Staged, io_error, stage_copy, stage_with};
use crate::{CallOptions, CancelToken, FileDialogError, FileFilter, FileProgress};

const DEFAULT_MAX_DEPTH: u32 = 8;
const DEFAULT_MAX_ENTRIES: u32 = 10_000;
const MAX_UNIQUE_NAME_ATTEMPTS: u32 = 1024;

/// Android's `Intent.FLAG_GRANT_READ_URI_PERMISSION`.
#[cfg(any(target_os = "android", test))]
pub(crate) const ACCESS_READ: u8 = 1;
/// Android's `Intent.FLAG_GRANT_WRITE_URI_PERMISSION`.
#[cfg(any(target_os = "android", test))]
pub(crate) const ACCESS_WRITE: u8 = 2;

/// The access a folder pick newly took: what it `requested`, less what the app already `held`
/// on the folder, both as [`ACCESS_READ`] and [`ACCESS_WRITE`] bits.
#[cfg(any(target_os = "android", test))]
pub(crate) fn added_access(requested: u8, held: i32) -> u8 {
    [ACCESS_READ, ACCESS_WRITE]
        .into_iter()
        .filter(|bit| requested & bit != 0 && held & i32::from(*bit) == 0)
        .fold(0, |added, bit| added | bit)
}

/// The [`AddedAccess`] that the bits a pick newly took stand for. Bits other than
/// [`ACCESS_READ`] and [`ACCESS_WRITE`] are ignored.
#[cfg(any(target_os = "android", test))]
pub(crate) fn added_access_kind(added: u8) -> AddedAccess {
    match (added & ACCESS_READ != 0, added & ACCESS_WRITE != 0) {
        (false, false) => AddedAccess::None,
        (true, false) => AddedAccess::Read,
        (false, true) => AddedAccess::Write,
        (true, true) => AddedAccess::ReadWrite,
    }
}

/// The bits [`FolderGrant::release_added_write`] gives back out of the ones a pick newly took:
/// the write bit when the pick added it, otherwise none.
#[cfg(any(target_os = "android", test))]
pub(crate) fn added_write_access(added: u8) -> u8 {
    added & ACCESS_WRITE
}

/// What the pick that made a [`FolderGrant`] newly took, on top of what the app already held
/// for that folder. See [`FolderGrant::added_access`].
///
/// ```
/// use frust_file_dialogs::AddedAccess;
///
/// fn can_give_back_write(added: AddedAccess) -> bool {
///     matches!(added, AddedAccess::Write | AddedAccess::ReadWrite)
/// }
/// assert!(can_give_back_write(AddedAccess::ReadWrite));
/// assert!(!can_give_back_write(AddedAccess::None));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AddedAccess {
    /// Nothing: the app already held what the pick asked for, the grant was
    /// [restored](FolderGrant::restore), or the platform holds no persisted folder permission.
    None,
    /// Read access only, as when a folder the app held nothing on is picked with
    /// [`FileDialog::pick_folder`](crate::FileDialog::pick_folder).
    Read,
    /// Write access only: the app could already read the folder.
    Write,
    /// Both: the app held nothing on a folder picked for writing.
    ReadWrite,
}

/// Access to a user-chosen folder, from
/// [`FileDialog::pick_folder`](crate::FileDialog::pick_folder),
/// [`FileDialog::pick_folder_for_writing`](crate::FileDialog::pick_folder_for_writing) or
/// [`FolderGrant::restore`].
///
/// Listing, copying and writing block; on Android and iOS they refuse the UI thread
/// (see the crate-level blocking contract).
///
/// On iOS the grant holds the folder's security scope for as long as it lives,
/// and the [`FolderEntry`] values it lists are only readable while it does: keep
/// the grant alive for as long as its entries are in use.
pub struct FolderGrant {
    pub(crate) token: String,
    pub(crate) local_path: Option<PathBuf>,
    pub(crate) state: GrantState,
}

const _: () = {
    const fn assert_movable_to_a_worker<T: Send + Sync>() {}
    assert_movable_to_a_worker::<FolderGrant>();
};

impl std::fmt::Debug for FolderGrant {
    /// The token and path identify user files, so neither is printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FolderGrant").finish_non_exhaustive()
    }
}

impl FolderGrant {
    /// An opaque string to persist and hand back to [`FolderGrant::restore`].
    ///
    /// It can differ after a restore, so persist the restored grant's token
    /// again. It identifies user files: treat it as sensitive.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Re-acquires a folder from a persisted [`token`](FolderGrant::token).
    ///
    /// [`FileDialogError::AccessLost`] means the token is no longer honoured
    /// (the folder is gone or the grant was revoked): ask the user again.
    pub fn restore(token: &str) -> Result<FolderGrant, FileDialogError> {
        backend::restore_folder(token)
    }

    /// The folder as a filesystem path, when the platform has one. Always
    /// `None` on Android, where entries are content URIs.
    pub fn local_path(&self) -> Option<&Path> {
        self.local_path.as_deref()
    }

    /// The folder's name for display, such as `Pictures`. A label for the user, not a path:
    /// never join it onto another path or use it to find the folder.
    ///
    /// Where the grant has a [`local_path`](FolderGrant::local_path) (desktop and iOS) this is
    /// the path's last component, converted lossily, and does not block; `Ok(None)` only for a
    /// path with no file name, such as a filesystem root. On Android it is the display name
    /// the document provider reports for the tree's root document, one blocking host query that
    /// refuses the UI thread with [`FileDialogError::UiThread`]. A provider may return no row
    /// or no name, which is `Ok(None)`, so show a fallback label. A grant that is no longer
    /// honoured fails with [`FileDialogError::AccessLost`], as [`FolderGrant::list`] does.
    ///
    /// On Android the call asks the document provider and can be slow for a remote provider:
    /// cache the result instead of calling it per frame or per row.
    pub fn display_name(&self) -> Result<Option<String>, FileDialogError> {
        if let Some(path) = &self.local_path {
            return Ok(path_display_name(path));
        }
        remote_display_name(self)
    }

    /// Lists the regular files in the folder, sorted by relative path. Links
    /// are neither followed nor listed. Blocks.
    pub fn list(&self, options: &ListOptions) -> Result<Vec<FolderEntry>, FileDialogError> {
        backend::list_folder(self, &options.normalized())
    }

    /// Looks up one file by its path from the folder: the same `/`-separated string a
    /// listing puts in [`FolderEntry::relative_path`]. Blocks.
    ///
    /// Returns the file's entry, readable through [`FolderEntry::read_to_vec`] and
    /// [`FolderEntry::copy_to`] like a listed one, or `Ok(None)` when there is no regular
    /// file at that path: nothing there, a folder, a link at any segment (links are neither
    /// followed nor listed), or a hidden segment (a name starting with `.`, which a listing
    /// skips by default). Matching is exact and case-sensitive, also on a filesystem that
    /// is not.
    ///
    /// A path a listing cannot produce is refused with [`FileDialogError::Io`] before any
    /// platform call: empty, starting with `/`, holding `\` or NUL, or with a segment that is
    /// empty, `.` or `..`. [`FileDialogError::AccessLost`] means the grant is no longer
    /// honoured, as for [`FolderGrant::list`]; like it, this refuses the Android and iOS UI
    /// thread with [`FileDialogError::UiThread`].
    ///
    /// On Android each segment of the path costs one listing of a folder, and where a folder
    /// holds two documents with the same display name, the first in name order wins.
    pub fn entry(&self, relative_path: &str) -> Result<Option<FolderEntry>, FileDialogError> {
        match entry_segments(relative_path)? {
            Some(segments) => backend::resolve_entry(self, &segments),
            None => Ok(None),
        }
    }

    /// Whether [`write_file`](Self::write_file) may write into the folder. Does not block.
    ///
    /// The answer is taken when this grant is made, by a pick or by
    /// [`restore`](Self::restore), and is not asked again. A grant from
    /// [`FileDialog::pick_folder_for_writing`](crate::FileDialog::pick_folder_for_writing) is
    /// writable, and so is one restored from its [`token`](Self::token) while the grant is
    /// still honoured. It says nothing about the folder's filesystem permissions, which a
    /// write can still fail on.
    ///
    /// For a folder picked with [`FileDialog::pick_folder`](crate::FileDialog::pick_folder):
    ///
    /// - On desktop a grant is a plain path, so it is writable too.
    /// - On iOS it is read-only, and so is one restored from its token.
    /// - On Android write access is a permission the app persists per folder. While the app
    ///   holds it for a folder already picked for writing, a later `pick_folder()` of that
    ///   folder returns a writable grant. [Releasing](Self::release) any grant on the folder
    ///   ends write access for it: another grant made earlier still answers `true` here, but
    ///   its `write_file` fails with [`FileDialogError::AccessLost`].
    ///   [`release_added`](Self::release_added) and
    ///   [`release_added_write`](Self::release_added_write) do the same when that grant's
    ///   pick is the one that took the write access.
    pub fn is_writable(&self) -> bool {
        backend::is_writable(self)
    }

    /// Copies the file at `source` into the folder's top level under `name`, and returns the
    /// name it was written under. Blocks, and refuses the Android and iOS UI thread with
    /// [`FileDialogError::UiThread`] as [`FolderGrant::list`] does.
    ///
    /// An existing file is not overwritten, with one gap: on a volume without hard links a file
    /// created under the chosen name in the instant before the final rename can be replaced. On
    /// desktop and iOS, when `name` is taken once the copy is
    /// complete, the file gets a free numbered name (`photo-1.png`); until then it has a hidden
    /// temporary name in the folder. On Android the document provider
    /// chooses the new document's name and the plugin reads it back. On every platform, use
    /// [`WrittenFile::name`] rather than `name` afterwards. A cancelled or failed write
    /// leaves no partial file.
    ///
    /// `name` is one file name: not empty, `.` or `..`, and without a path separator or NUL.
    /// On Windows it also holds none of `<>:"|?*` and no control character, does not end in a
    /// dot or a space, and is not a device name such as `CON`, `LPT1.txt` or `CONIN$`.
    /// Anything else is refused with [`FileDialogError::Io`] before any platform call, as
    /// [`FolderGrant::entry`] refuses a bad path.
    ///
    /// A name the folder's filesystem cannot take, such as an over-long one, is
    /// [`FileDialogError::Io`] too. On desktop and iOS it is refused before the copy when the
    /// system reports it for a lookup of the name. Some filesystems reject a name only when a
    /// file is created, and a numbered name can outgrow the limit: those writes fail after the
    /// whole copy, with nothing left behind.
    ///
    /// A token in `options` that is already
    /// cancelled returns [`FileDialogError::Cancelled`] first. A grant that
    /// [is not writable](Self::is_writable) fails with [`FileDialogError::NotWritable`], as does
    /// a folder that refuses new files on desktop and iOS, and a grant no longer honoured with
    /// [`FileDialogError::AccessLost`].
    pub fn write_file(
        &self,
        source: &Path,
        name: &str,
        options: &WriteOptions,
    ) -> Result<WrittenFile, FileDialogError> {
        options.call.check()?;
        if !is_safe_entry_name(name)
            || !is_single_component(name)
            || (cfg!(windows) && !is_windows_file_name(name))
        {
            log::warn!(
                "frust-file-dialogs: refusing to write under a name that is not a file name"
            );
            return Err(FileDialogError::Io);
        }
        backend::write_file(self, name, source, options)
    }

    /// Gives up the access this grant holds.
    ///
    /// On iOS this leaves the security scope. Every [`FolderEntry`] this grant
    /// listed needs the grant alive to be read: once it is released or dropped,
    /// reading an entry fails ([`FileDialogError::AccessLost`] when the failure can
    /// be told apart, otherwise [`FileDialogError::Io`]).
    ///
    /// On Android this ends the persisted permission for the folder, which also
    /// ends it for any other grant on the same folder (a restored copy, or one
    /// held elsewhere in the app), so their tokens stop being honoured.
    pub fn release(self) {
        backend::release_folder(self.state, &self.token);
    }

    /// Gives up only the access the pick that made this grant newly took, so a grant the app
    /// already held on the same folder keeps working.
    ///
    /// Use it after a one-off export into a folder picked with
    /// [`FileDialog::pick_folder_for_writing`](crate::FileDialog::pick_folder_for_writing);
    /// use [`release`](Self::release) to forget the folder entirely.
    ///
    /// On Android the app holds one persisted permission per folder, shared by every grant on
    /// it. This drops the read and write access that was not there before the pick:
    ///
    /// - both, for a folder the app held nothing on, which leaves no permission behind;
    /// - write access only, for a folder already picked for reading;
    /// - nothing, for a folder already picked for writing, or for a grant from
    ///   [`restore`](Self::restore), which adds no access.
    ///
    /// A grant made on the folder after this pick shares the access this pick took, and loses
    /// it here. Where the app may have made one, ask [`added_access`](Self::added_access) what
    /// is at stake and use [`release_added_write`](Self::release_added_write), which never
    /// takes read access away. Android caps the persisted permissions per app and drops the oldest beyond the
    /// cap, so an app that keeps the grant of every one-off export can lose a folder it still
    /// needs.
    ///
    /// On iOS and desktop this is exactly [`release`](Self::release): those platforms hold no
    /// persisted permission for grants to share. Call this explicitly: dropping a grant does
    /// not give up an Android permission.
    pub fn release_added(self) {
        backend::release_added(self.state, &self.token);
    }

    /// What the pick that made this grant newly took, on top of what the app already held for
    /// the folder. Does not block.
    ///
    /// The answer is taken at the pick and is not asked again: releasing access later, through
    /// this grant's folder or another grant on it, does not change it. A grant from
    /// [`restore`](Self::restore) answers [`AddedAccess::None`].
    ///
    /// On iOS and desktop it is always [`AddedAccess::None`]: those platforms hold no
    /// persisted permission for grants to share.
    ///
    /// ```no_run
    /// use frust_file_dialogs::{AddedAccess, FileDialog};
    ///
    /// // Blocks: call inside `frust::spawn_blocking`.
    /// if let Some(grant) = FileDialog::new().pick_folder_for_writing()? {
    ///     if grant.added_access() == AddedAccess::None {
    ///         // Nothing to give back after the export.
    ///     }
    /// }
    /// # Ok::<(), frust_file_dialogs::FileDialogError>(())
    /// ```
    pub fn added_access(&self) -> AddedAccess {
        backend::grant_added_access(&self.state)
    }

    /// Gives back only the write access the pick that made this grant newly took, and never
    /// read access.
    ///
    /// Use it after a one-off export when something else in the app may have started reading
    /// the folder since the pick, so [`release_added`](Self::release_added) would take that
    /// read away. Use [`release_added`](Self::release_added) when nothing else in the app uses
    /// the folder.
    ///
    /// On Android, when the pick added write access:
    ///
    /// - other grants on the folder keep reading and lose writing: one made earlier still
    ///   answers `true` to [`is_writable`](Self::is_writable), but its
    ///   [`write_file`](Self::write_file) fails with [`FileDialogError::AccessLost`];
    /// - a folder the app held nothing on before the pick is left with a read-only persisted
    ///   permission, which still counts toward Android's per-app cap on them.
    ///
    /// Otherwise it gives back nothing: the app could already write the folder, the pick was
    /// for reading, or the grant is from [`restore`](Self::restore).
    ///
    /// On iOS and desktop there is no persisted write access to give back. Unlike
    /// [`release_added`](Self::release_added), which there is [`release`](Self::release), this
    /// releases nothing itself. It still consumes the grant, which is dropped like any other,
    /// and on iOS a dropped grant leaves its security scope.
    ///
    /// ```no_run
    /// use std::path::Path;
    /// use frust_file_dialogs::{FileDialog, WriteOptions};
    ///
    /// // Blocks: call inside `frust::spawn_blocking`.
    /// if let Some(grant) = FileDialog::new().pick_folder_for_writing()? {
    ///     let written = grant.write_file(Path::new("report.pdf"), "report.pdf", &WriteOptions::new());
    ///     grant.release_added_write(); // also after a failed write
    ///     written?;
    /// }
    /// # Ok::<(), frust_file_dialogs::FileDialogError>(())
    /// ```
    pub fn release_added_write(self) {
        backend::release_added_write(self.state, &self.token);
    }
}

/// What [`FolderGrant::list`] returns.
///
/// ```
/// use frust_file_dialogs::ListOptions;
///
/// let options = ListOptions::new().recursive(true).extensions(&["png", "jpg"]);
/// assert_eq!(options.max_depth, 8);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ListOptions {
    /// Descends into subfolders. Off by default.
    pub recursive: bool,
    /// Levels of subfolders entered when `recursive`; `0` lists only the
    /// folder itself. Defaults to 8.
    pub max_depth: u32,
    /// The most entries returned; a listing that reaches it is cut short.
    /// Defaults to 10 000.
    pub max_entries: u32,
    /// Keeps only these extensions, normalised as in
    /// [`FileFilter`](crate::FileFilter). Empty keeps every file.
    pub extensions: Vec<String>,
    /// Includes hidden files and descends into hidden folders. Off by default.
    pub include_hidden: bool,
    #[allow(dead_code)] // Read by the walk and the mobile arms.
    pub(crate) cancel: Option<CancelToken>,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            recursive: false,
            max_depth: DEFAULT_MAX_DEPTH,
            max_entries: DEFAULT_MAX_ENTRIES,
            extensions: Vec::new(),
            include_hidden: false,
            cancel: None,
        }
    }
}

impl ListOptions {
    /// A flat listing of every non-hidden file, with the default caps.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`recursive`](ListOptions::recursive).
    pub fn recursive(mut self, recursive: bool) -> Self {
        self.recursive = recursive;
        self
    }

    /// Sets [`max_depth`](ListOptions::max_depth).
    pub fn max_depth(mut self, max_depth: u32) -> Self {
        self.max_depth = max_depth;
        self
    }

    /// Sets [`max_entries`](ListOptions::max_entries).
    pub fn max_entries(mut self, max_entries: u32) -> Self {
        self.max_entries = max_entries;
        self
    }

    /// Replaces [`extensions`](ListOptions::extensions), normalising each one.
    pub fn extensions(mut self, extensions: &[&str]) -> Self {
        self.extensions = normalize_extensions(extensions);
        self
    }

    /// Sets [`include_hidden`](ListOptions::include_hidden).
    pub fn include_hidden(mut self, include_hidden: bool) -> Self {
        self.include_hidden = include_hidden;
        self
    }

    /// Lets the caller cancel the listing through `token`: the walk checks it between entries
    /// and returns [`FileDialogError::Cancelled`]. A token already cancelled fails the call
    /// at once.
    pub fn cancel(mut self, token: CancelToken) -> Self {
        self.cancel = Some(token);
        self
    }

    /// The token set by [`cancel`](Self::cancel), for the platform listings.
    #[allow(dead_code)] // Read by the walk and the mobile arms.
    pub(crate) fn cancel_token(&self) -> Option<&CancelToken> {
        self.cancel.as_ref()
    }

    /// A copy whose `extensions` are normalised even when the field was set directly.
    fn normalized(&self) -> Self {
        let raw: Vec<&str> = self.extensions.iter().map(String::as_str).collect();
        Self {
            extensions: normalize_extensions(&raw),
            ..self.clone()
        }
    }
}

/// How [`FolderGrant::write_file`] runs.
///
/// ```
/// use frust_file_dialogs::{CancelToken, WriteOptions};
///
/// let options = WriteOptions::new()
///     .cancel(CancelToken::new())
///     .on_progress(|progress| println!("{:.0} %", progress.fraction * 100.0));
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct WriteOptions {
    pub(crate) call: CallOptions,
}

impl WriteOptions {
    /// A write with no cancel token and no progress callback.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets the caller cancel the write through `token`: the copy checks it as it goes,
    /// returns [`FileDialogError::Cancelled`] and leaves no partial file. A cancel that arrives
    /// after the copy has finished returns the written file. A token is for one call: give each
    /// write its own.
    ///
    /// On Android the call returns once the unfinished document is removed, or its removal has
    /// failed (logged), so a slow document provider can delay it.
    pub fn cancel(mut self, token: CancelToken) -> Self {
        self.call.cancel = Some(token);
        self
    }

    /// Reports the write's progress. See [`FileProgress`]; a write is one item.
    pub fn on_progress(mut self, f: impl Fn(FileProgress) + Send + Sync + 'static) -> Self {
        self.call.progress = Some(Arc::new(f));
        self
    }
}

/// The file [`FolderGrant::write_file`] created.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct WrittenFile {
    /// The name in the folder, which can differ from the requested one (see
    /// [`FolderGrant::write_file`]).
    pub name: String,
}

fn normalize_extensions(raw: &[&str]) -> Vec<String> {
    FileFilter::new("", raw).extensions().to_vec()
}

/// One file found by [`FolderGrant::list`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FolderEntry {
    /// The file name.
    pub name: String,
    /// The path from the listed folder, with `/` as the separator on every platform.
    pub relative_path: String,
    /// The size in bytes, when the platform reports one.
    pub size: Option<u64>,
    /// The last modification time in milliseconds since the Unix epoch.
    pub modified_unix_ms: Option<i64>,
    /// Where the file's bytes are.
    pub location: EntryLocation,
}

/// How a [`FolderEntry`] is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EntryLocation {
    /// A filesystem path (desktop, iOS).
    Path(PathBuf),
    /// A `content://` URI (Android).
    ContentUri(String),
}

impl FolderEntry {
    /// Copies the file into `dir`, creating `dir` if needed, and returns the new
    /// path. Blocks. An existing file is not replaced: the copy takes a
    /// numbered name instead (`photo-1.png`). The bytes go to a hidden temporary
    /// file in `dir` and the name is taken once they are complete, so a failed copy
    /// leaves nothing. One gap: where hard links are missing or denied (FAT and exFAT
    /// volumes, Android), a file created under the chosen name in the instant before
    /// the final rename can be replaced.
    ///
    /// On Android and iOS this refuses the UI thread with
    /// [`FileDialogError::UiThread`]. On iOS the [`FolderGrant`] that listed the
    /// entry must still be alive; after that the copy fails, with
    /// [`FileDialogError::AccessLost`] when the system denies access.
    pub fn copy_to(&self, dir: &Path) -> Result<PathBuf, FileDialogError> {
        self.copy_into(dir, &mut |_, _| {})
    }

    /// [`copy_to`](Self::copy_to), calling `progress(copied, total)` after each chunk of a path
    /// entry.
    fn copy_into(
        &self,
        dir: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<PathBuf, FileDialogError> {
        refuse_ui_thread()?;
        if !is_single_component(&self.name) {
            log::warn!("frust-file-dialogs: refusing an entry name that is not a file name");
            return Err(FileDialogError::Io);
        }
        fs::create_dir_all(dir).map_err(io_error)?;
        if let EntryLocation::Path(path) = &self.location {
            probe_access(path)?;
        }
        let wanted = dir.join(&self.name);
        refuse_invalid_name(&wanted)?;
        let staged = match &self.location {
            EntryLocation::Path(path) => stage_copy(path, &wanted, None, progress),
            EntryLocation::ContentUri(uri) => {
                stage_with(&wanted, |partial| backend::copy_content_uri(uri, partial))
            }
        }?;
        take_free_name(staged, dir, &self.name).map(|name| dir.join(name))
    }

    /// Reads the whole file. Blocks. A file larger than `max_bytes` is refused
    /// with [`FileDialogError::TooLarge`] rather than returned truncated; its `size` is the
    /// entry's [`size`](Self::size) when known, else the file's length when the platform
    /// gives it cheaply (a path entry), else `None`. Any other failure is
    /// [`FileDialogError::Io`] (or `AccessLost`), so a caller that matched `Io` for an
    /// over-limit file must now match `TooLarge` too.
    ///
    /// On Android and iOS this refuses the UI thread with
    /// [`FileDialogError::UiThread`]. On iOS the [`FolderGrant`] that listed the
    /// entry must still be alive; after that the read fails, with
    /// [`FileDialogError::AccessLost`] when the system denies access.
    pub fn read_to_vec(&self, max_bytes: u64) -> Result<Vec<u8>, FileDialogError> {
        refuse_ui_thread()?;
        match &self.location {
            EntryLocation::Path(path) => read_capped(path, max_bytes),
            EntryLocation::ContentUri(uri) => {
                backend::read_content_uri(uri, max_bytes).map_err(|err| match err {
                    FileDialogError::TooLarge { limit, size: None } => FileDialogError::TooLarge {
                        limit,
                        size: self.size,
                    },
                    other => other,
                })
            }
        }
    }

    /// Reads the first `max_bytes` bytes of the file, or all of it when it is shorter.
    /// Blocks. Never [`FileDialogError::TooLarge`]; `max_bytes == 0` returns an empty `Vec`.
    /// Suits sniffing a file's header without loading the rest.
    ///
    /// Refuses the UI thread and fails otherwise like [`read_to_vec`](Self::read_to_vec).
    /// On Android a read still copies up to `max_bytes` of the document to a temporary
    /// file before reading it.
    pub fn read_prefix(&self, max_bytes: u64) -> Result<Vec<u8>, FileDialogError> {
        refuse_ui_thread()?;
        if max_bytes == 0 {
            return Ok(Vec::new());
        }
        match &self.location {
            EntryLocation::Path(path) => read_prefix_of(path, max_bytes),
            EntryLocation::ContentUri(uri) => backend::read_prefix_content_uri(uri, max_bytes),
        }
    }
}

/// The last component of a grant's path as text, `None` for a path with no file name.
fn path_display_name(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

#[cfg(target_os = "android")]
fn remote_display_name(grant: &FolderGrant) -> Result<Option<String>, FileDialogError> {
    backend::folder_display_name(grant)
}

/// Only Android has grants without a path; elsewhere nothing reaches this.
#[cfg(not(target_os = "android"))]
#[allow(clippy::unnecessary_wraps)]
fn remote_display_name(_grant: &FolderGrant) -> Result<Option<String>, FileDialogError> {
    Ok(None)
}

/// The segments of a [`FolderGrant::entry`] path, checked before any platform call.
///
/// `Err(Io)` for a path no listing can produce: empty, starting with `/`, holding `\` or
/// NUL, or with a segment the listing's own name rule ([`is_safe_entry_name`]) refuses.
/// `Ok(None)` when every segment is safe but one is hidden (starts with `.`), since a
/// listing skips those. Otherwise the segments, in order.
fn entry_segments(relative_path: &str) -> Result<Option<Vec<&str>>, FileDialogError> {
    let refused = relative_path.is_empty()
        || relative_path.starts_with('/')
        || relative_path.contains(['\\', '\0']);
    let segments: Vec<&str> = relative_path.split('/').collect();
    if refused || !segments.iter().all(|segment| is_safe_entry_name(segment)) {
        log::warn!("frust-file-dialogs: refusing an entry path a listing cannot produce");
        return Err(FileDialogError::Io);
    }
    if segments.iter().any(|segment| segment.starts_with('.')) {
        return Ok(None);
    }
    Ok(Some(segments))
}

/// Whether `name` is one path component by the rule the Android listing applies to a
/// provider's display names (`isSafeEntryName` in the Kotlin host): not empty, `.` or `..`
/// once trimmed, and free of `/`, `\` and NUL.
fn is_safe_entry_name(name: &str) -> bool {
    let trimmed = name.trim();
    !(trimmed.is_empty() || trimmed == "." || trimmed == "..") && !name.contains(['/', '\\', '\0'])
}

/// True for a bare file name; a name from a document provider is untrusted and
/// must not be able to climb out of the destination directory.
fn is_single_component(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

/// Whether Windows stores a file under exactly `name`: no reserved or control character (a `:`
/// would name an alternate stream), no trailing dot or space, and no device name, which stays
/// one with an extension. Windows reads a superscript 1, 2 or 3 as the digit in `COM1` and
/// `LPT1`. Plain text rules, so every platform can test them.
fn is_windows_file_name(name: &str) -> bool {
    let reserved = |c: char| c.is_ascii_control() || r#"<>:"/\|?*"#.contains(c);
    if name.is_empty() || name.ends_with(['.', ' ']) || name.contains(reserved) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device)
            .and_then(|rest| {
                let mut chars = rest.chars();
                chars.next().filter(|_| chars.next().is_none())
            })
            .is_some_and(|digit| matches!(digit, '1'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'))
    };
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    );
    !(device || numbered("COM") || numbered("LPT"))
}

/// `name` for attempt 0, then `stem-1.ext`, `stem-2.ext` and so on.
fn numbered_names(name: &str) -> impl Iterator<Item = String> + '_ {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, Some(extension)),
        _ => (name, None),
    };
    (0..MAX_UNIQUE_NAME_ATTEMPTS).map(move |attempt| match (attempt, extension) {
        (0, _) => name.to_owned(),
        (n, Some(extension)) => format!("{stem}-{n}.{extension}"),
        (n, None) => format!("{stem}-{n}"),
    })
}

/// Refuses `path` when the system answers a lookup of it with "not a valid name", which it does
/// for an over-long one, so that a copy is not made for nothing. Creates nothing. Creating a
/// file resolves the same path, so a name refused here could not have been taken; a filesystem
/// that objects only on creation passes, and fails when the name is taken.
fn refuse_invalid_name(path: &Path) -> Result<(), FileDialogError> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == ErrorKind::InvalidFilename => Err(io_error(err)),
        _ => Ok(()),
    }
}

/// Gives `staged` the first free name for `name` in `dir`, and returns that name.
fn take_free_name(mut staged: Staged, dir: &Path, name: &str) -> Result<String, FileDialogError> {
    for candidate in numbered_names(name) {
        match staged.move_to_new(&dir.join(&candidate)) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(io_error(err)),
        }
    }
    log::warn!("frust-file-dialogs: no free file name left in the destination folder");
    Err(FileDialogError::Io)
}

/// The desktop and iOS [`FolderGrant::write_file`]: copies `source` into the folder `root` as
/// one item, under a free name. The name is taken only once the copy is complete, so a cancel
/// or failure has only the staging file to remove.
#[allow(dead_code)] // Used by the desktop and iOS arms.
pub(crate) fn write_into(
    root: &Path,
    name: &str,
    source: &Path,
    options: &CallOptions,
) -> Result<WrittenFile, FileDialogError> {
    if !root.is_dir() {
        return Err(FileDialogError::AccessLost);
    }
    if !source.is_file() {
        log::warn!("frust-file-dialogs: the source to write is not a readable file");
        return Err(FileDialogError::Io);
    }
    let wanted = root.join(name);
    refuse_invalid_name(&wanted)?;
    let progress = CopyProgress::start(options);
    let written = stage_copy(
        source,
        &wanted,
        options.cancel.as_ref(),
        &mut |copied, total| progress.copied(copied, total),
    )
    .and_then(|staged| take_free_name(staged, root, name));
    match written {
        Ok(name) => {
            progress.finish();
            Ok(WrittenFile { name })
        }
        // The copy steps report no error kind, so the folder is asked again.
        Err(FileDialogError::Io) if refuses_writes(root) => Err(FileDialogError::NotWritable),
        Err(error) => Err(error),
    }
}

/// Whether creating a file in `dir` is denied, found by creating one and removing it.
fn refuses_writes(dir: &Path) -> bool {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let probe = dir.join(format!(".frust-{}-{stamp:x}.probe", std::process::id()));
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            false
        }
        Err(error) => matches!(
            error.kind(),
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
        ),
    }
}

/// Refuses the UI thread where the platform has one to refuse. Android's content-URI arms
/// refuse it themselves, so only iOS (whose entries are plain paths) needs the check here.
#[cfg(target_os = "ios")]
fn refuse_ui_thread() -> Result<(), FileDialogError> {
    backend::refuse_ui_thread()
}

#[cfg(not(target_os = "ios"))]
#[allow(clippy::unnecessary_wraps)]
fn refuse_ui_thread() -> Result<(), FileDialogError> {
    Ok(())
}

/// On iOS, tells a read denied for lost security scope apart from other failures: the system
/// answers a path outside a live scope with a permission error.
#[cfg(target_os = "ios")]
fn probe_access(path: &Path) -> Result<(), FileDialogError> {
    match File::open(path) {
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            log::warn!("frust-file-dialogs: access to an entry was denied (grant released?)");
            Err(FileDialogError::AccessLost)
        }
        _ => Ok(()),
    }
}

#[cfg(not(target_os = "ios"))]
#[allow(clippy::unnecessary_wraps)]
fn probe_access(_path: &Path) -> Result<(), FileDialogError> {
    Ok(())
}

fn read_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, FileDialogError> {
    probe_access(path)?;
    let file = File::open(path).map_err(io_error)?;
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > max_bytes {
        log::warn!("frust-file-dialogs: file exceeds the {max_bytes} byte read limit");
        let size = file_len(path);
        return Err(FileDialogError::TooLarge {
            limit: max_bytes,
            size,
        });
    }
    Ok(bytes)
}

fn file_len(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|meta| meta.len())
}

fn read_prefix_of(path: &Path, max_bytes: u64) -> Result<Vec<u8>, FileDialogError> {
    probe_access(path)?;
    let file = File::open(path).map_err(io_error)?;
    let mut bytes = Vec::new();
    file.take(max_bytes)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    fn entry(name: &str, path: PathBuf) -> FolderEntry {
        FolderEntry {
            name: name.to_owned(),
            relative_path: name.to_owned(),
            size: None,
            modified_unix_ms: None,
            location: EntryLocation::Path(path),
        }
    }

    #[test]
    fn added_bits_map_to_the_access_they_stand_for() {
        assert_eq!(added_access_kind(0), AddedAccess::None);
        assert_eq!(added_access_kind(ACCESS_READ), AddedAccess::Read);
        assert_eq!(added_access_kind(ACCESS_WRITE), AddedAccess::Write);
        assert_eq!(
            added_access_kind(ACCESS_READ | ACCESS_WRITE),
            AddedAccess::ReadWrite
        );
    }

    #[test]
    fn each_pick_reports_what_it_added() {
        let both = ACCESS_READ | ACCESS_WRITE;
        let kind = |requested, held: u8| added_access_kind(added_access(requested, held.into()));
        assert_eq!(kind(both, 0), AddedAccess::ReadWrite);
        assert_eq!(kind(both, ACCESS_READ), AddedAccess::Write);
        assert_eq!(kind(both, both), AddedAccess::None);
        assert_eq!(kind(ACCESS_READ, 0), AddedAccess::Read);
        assert_eq!(kind(ACCESS_READ, ACCESS_READ), AddedAccess::None);
    }

    #[test]
    fn releasing_the_added_write_asks_for_the_write_bit_only_when_added() {
        assert_eq!(added_write_access(ACCESS_READ | ACCESS_WRITE), ACCESS_WRITE);
        assert_eq!(added_write_access(ACCESS_WRITE), ACCESS_WRITE);
        assert_eq!(added_write_access(ACCESS_READ), 0);
        assert_eq!(added_write_access(0), 0);
    }

    #[test]
    fn a_pick_adds_only_the_access_not_already_held() {
        const BOTH: u8 = ACCESS_READ | ACCESS_WRITE;
        for (requested, held, added) in [
            (BOTH, 0, BOTH),
            (BOTH, ACCESS_READ, ACCESS_WRITE),
            (BOTH, ACCESS_WRITE, ACCESS_READ),
            (BOTH, BOTH, 0),
            (ACCESS_READ, 0, ACCESS_READ),
            (ACCESS_READ, ACCESS_READ, 0),
            (ACCESS_READ, ACCESS_WRITE, ACCESS_READ),
            (ACCESS_READ, BOTH, 0),
            // A restore requests nothing.
            (0, 0, 0),
            (0, BOTH, 0),
        ] {
            assert_eq!(
                added_access(requested, i32::from(held)),
                added,
                "requested {requested}, held {held}"
            );
        }
    }

    #[test]
    fn unknown_access_bits_are_never_added() {
        assert_eq!(added_access(0xff, 0), ACCESS_READ | ACCESS_WRITE);
        assert_eq!(added_access(0xff, !0), 0);
        assert_eq!(added_access(ACCESS_READ, 0x40), ACCESS_READ);
    }

    #[test]
    fn display_name_is_the_last_path_component() {
        for (path, expected) in [
            ("/home/me/Pictures", Some("Pictures")),
            ("/home/me/Pictures/", Some("Pictures")),
            ("Pictures", Some("Pictures")),
            ("/home/me/My Photos", Some("My Photos")),
            ("/", None),
            ("", None),
        ] {
            assert_eq!(
                path_display_name(Path::new(path)).as_deref(),
                expected,
                "{path:?}"
            );
        }
    }

    #[test]
    fn defaults_match_the_documented_caps() {
        let options = ListOptions::default();
        assert_eq!((options.max_depth, options.max_entries), (8, 10_000));
        assert!(!options.recursive && !options.include_hidden && options.extensions.is_empty());
    }

    #[test]
    fn extensions_set_directly_are_normalised_for_the_backend() {
        let mut options = ListOptions::new();
        options.extensions = vec!["*.PNG".to_owned(), ".png".to_owned(), "".to_owned()];
        assert_eq!(options.normalized().extensions, ["png"]);
    }

    #[test]
    fn copy_to_creates_the_directory_and_never_replaces_a_file() {
        let dir = TestDir::new();
        let source = dir.write("photo.png", b"one");
        let out = dir.path().join("nested/out");
        let e = entry("photo.png", source);
        let first = e.copy_to(&out).unwrap();
        let second = e.copy_to(&out).unwrap();
        assert_eq!(first, out.join("photo.png"));
        assert_eq!(second, out.join("photo-1.png"));
        assert_eq!(std::fs::read(second).unwrap(), b"one");
    }

    #[test]
    fn copy_to_numbers_names_without_an_extension_and_dotfiles() {
        let dir = TestDir::new();
        let source = dir.write("source", b"x");
        let out = dir.path().join("out");
        for (name, expected) in [("README", "README-1"), (".env", ".env-1")] {
            let e = entry(name, source.clone());
            e.copy_to(&out).unwrap();
            assert_eq!(e.copy_to(&out).unwrap(), out.join(expected));
        }
    }

    #[test]
    fn copy_to_refuses_a_name_that_climbs_out_of_the_directory() {
        let dir = TestDir::new();
        let source = dir.write("source", b"x");
        let out = dir.path().join("out");
        for name in ["../evil", "a/b", "..", ""] {
            assert_eq!(
                entry(name, source.clone()).copy_to(&out),
                Err(FileDialogError::Io),
                "{name:?} must be refused"
            );
        }
        assert!(!dir.path().join("evil").exists());
    }

    #[test]
    fn a_failed_copy_to_leaves_no_placeholder() {
        let dir = TestDir::new();
        let out = dir.path().join("out");
        let e = entry("missing.png", dir.path().join("missing.png"));
        assert_eq!(e.copy_to(&out), Err(FileDialogError::Io));
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    }

    #[test]
    fn a_file_that_appears_under_the_name_during_a_copy_to_is_kept() {
        let from = TestDir::new();
        let e = entry("a.bin", from.write("source", &[5u8; 256 * 1024]));
        let dir = TestDir::new();
        let theirs = dir.path().join("a.bin");
        let mut first = true;
        let copied = e.copy_into(dir.path(), &mut |_, _| {
            if std::mem::take(&mut first) {
                assert!(!theirs.exists(), "the name is not held during the copy");
                fs::write(&theirs, b"theirs").unwrap();
            }
        });
        assert_eq!(copied.unwrap(), dir.path().join("a-1.bin"));
        assert_eq!(names_in(dir.path()), ["a-1.bin", "a.bin"]);
        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
    }

    #[test]
    fn a_failed_copy_to_keeps_a_file_that_appeared_under_the_name() {
        let from = TestDir::new();
        let e = entry("a.bin", from.write("source", &[5u8; 256 * 1024]));
        let dir = TestDir::new();
        let theirs = dir.path().join("a.bin");
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            e.copy_into(dir.path(), &mut |_, _| {
                fs::write(&theirs, b"theirs").unwrap();
                panic!("callback");
            })
        }));
        assert!(caught.is_err());
        assert_eq!(names_in(dir.path()), ["a.bin"]);
        assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
    }

    #[test]
    fn a_copy_to_whose_progress_callback_panics_leaves_no_partial() {
        let from = TestDir::new();
        let e = entry("a.bin", from.write("source", &[5u8; 256 * 1024]));
        let dir = TestDir::new();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            e.copy_into(dir.path(), &mut |_, _| {
                assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
                panic!("callback");
            })
        }));
        assert!(caught.is_err());
        assert!(names_in(dir.path()).is_empty());
    }

    #[test]
    fn a_name_the_system_calls_invalid_is_refused_before_the_copy() {
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        // Longer than any supported filesystem takes.
        let name = "n".repeat(2000);
        let reports = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let seen = reports.clone();
        let options = CallOptions {
            progress: Some(Arc::new(move |_| {
                seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })),
            cancel: None,
        };
        let written = write_into(dir.path(), &name, &source, &options);
        assert_eq!(written, Err(FileDialogError::Io));
        assert_eq!(reports.load(std::sync::atomic::Ordering::Relaxed), 0);
        let copied = entry(&name, source).copy_into(dir.path(), &mut |_, _| panic!("copied"));
        assert_eq!(copied, Err(FileDialogError::Io));
        assert!(names_in(dir.path()).is_empty());
    }

    /// The name fits, but not with a number added.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_numbered_name_that_is_too_long_fails_after_the_copy_and_leaves_nothing() {
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        let name = "n".repeat(255);
        for expected in [
            Ok(WrittenFile { name: name.clone() }),
            Err(FileDialogError::Io),
        ] {
            let written = write_into(dir.path(), &name, &source, &CallOptions::default());
            assert_eq!(written, expected);
            assert_eq!(names_in(dir.path()), [name.as_str()]);
        }
    }

    #[test]
    fn entry_paths_a_listing_cannot_produce_are_refused() {
        for path in [
            "",
            "/",
            "/a.txt",
            "/sub/a.txt",
            "a\\b.txt",
            "sub\\a.txt",
            "a\0.txt",
            "sub/\0",
            "a//b.txt",
            "sub/",
            "/sub/",
            ".",
            "..",
            "./a.txt",
            "../a.txt",
            "sub/./a.txt",
            "sub/../a.txt",
            "sub/..",
            " ",
            "sub/ /a.txt",
            " .. ",
            "sub/ . /a.txt",
            ".hidden/..",
        ] {
            assert_eq!(
                entry_segments(path),
                Err(FileDialogError::Io),
                "{path:?} must be refused"
            );
        }
    }

    #[test]
    fn entry_paths_with_a_hidden_segment_find_nothing() {
        for path in [".env", ".cache/a.txt", "sub/.hidden.txt", "sub/.deep/a.txt"] {
            assert_eq!(entry_segments(path), Ok(None), "{path:?}");
        }
    }

    #[test]
    fn entry_paths_a_listing_produces_are_split_into_segments() {
        for (path, expected) in [
            ("a.txt", vec!["a.txt"]),
            ("noext", vec!["noext"]),
            ("sub/deep/two.png", vec!["sub", "deep", "two.png"]),
            ("with space.txt", vec!["with space.txt"]),
            ("a..b/c.d.e", vec!["a..b", "c.d.e"]),
            ("ünï/文件.txt", vec!["ünï", "文件.txt"]),
        ] {
            assert_eq!(entry_segments(path), Ok(Some(expected)), "{path:?}");
        }
    }

    #[test]
    fn the_entry_name_rule_matches_the_listing() {
        for name in ["a", "a.txt", ".env", "...", " a "] {
            assert!(is_safe_entry_name(name), "{name:?}");
        }
        for name in ["", " ", ".", "..", " .. ", "a/b", "a\\b", "a\0b"] {
            assert!(!is_safe_entry_name(name), "{name:?}");
        }
    }

    #[test]
    fn windows_file_names_exclude_what_windows_cannot_store() {
        for name in [
            "a.txt",
            ".env",
            " a",
            "a b.c",
            "console.txt",
            "COM.txt",
            "COM0",
            "COM10",
            "lpt",
            "nul-1.txt",
            "a.con",
            "ünï.png",
            "COM\u{2074}",
            "COM\u{b9}\u{b2}",
            "COM\u{b9}1.txt",
            "\u{b9}COM",
            "CONIN",
            "conout.txt",
            "CONIN$1",
            "a.CONIN$",
            "$",
        ] {
            assert!(is_windows_file_name(name), "{name:?}");
        }
        for name in [
            "",
            "a:b",
            "a.txt:stream",
            "a<b",
            "a>b",
            "a\"b",
            "a/b",
            "a\\b",
            "a|b",
            "a?",
            "*.txt",
            "a\u{1}b",
            "a\tb",
            "a\u{7f}",
            "a.",
            "a ",
            "a. .",
            "CON",
            "con",
            "Prn.txt",
            "aux.tar.gz",
            "NUL",
            "nul .txt",
            "COM1",
            "com9.log",
            "LPT1",
            "lpt9.txt",
            "COM\u{b9}",
            "com\u{b2}.txt",
            "Com\u{b3} .log",
            "LPT\u{b9}.tar.gz",
            "lpt\u{b2}",
            "LPT\u{b3}.txt",
            "CONIN$",
            "conin$.txt",
            "CONOUT$",
            "ConOut$.log",
        ] {
            assert!(!is_windows_file_name(name), "{name:?}");
        }
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Options whose callback runs `f` on the first report, which comes before the copy.
    fn on_start(f: impl Fn() + Send + Sync + 'static) -> CallOptions {
        let first = std::sync::Once::new();
        CallOptions {
            progress: Some(Arc::new(move |_| first.call_once(&f))),
            cancel: None,
        }
    }

    #[test]
    fn a_write_numbers_a_taken_name() {
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        for expected in ["a.bin", "a-1.bin", "a-2.bin"] {
            let written = write_into(dir.path(), "a.bin", &source, &CallOptions::default());
            assert_eq!(written.unwrap().name, expected);
        }
        assert_eq!(names_in(dir.path()), ["a-1.bin", "a-2.bin", "a.bin"]);
    }

    #[test]
    fn a_file_that_appears_under_the_name_during_the_copy_is_kept() {
        let from = TestDir::new();
        let source = from.write("source", &vec![5u8; 256 * 1024]);
        for cancelled in [false, true] {
            let dir = TestDir::new();
            let theirs = dir.path().join("a.bin");
            let (appearing, token) = (theirs.clone(), CancelToken::new());
            let fire = token.clone();
            let mut options = on_start(move || {
                assert!(!appearing.exists(), "the name is not held during the copy");
                fs::write(&appearing, b"theirs").unwrap();
                if cancelled {
                    fire.cancel();
                }
            });
            options.cancel = Some(token);
            let written = write_into(dir.path(), "a.bin", &source, &options);
            if cancelled {
                assert_eq!(written, Err(FileDialogError::Cancelled));
                assert_eq!(names_in(dir.path()), ["a.bin"]);
            } else {
                assert_eq!(written.unwrap().name, "a-1.bin");
                assert_eq!(names_in(dir.path()), ["a-1.bin", "a.bin"]);
            }
            assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
        }
    }

    #[test]
    fn a_write_whose_progress_callback_panics_leaves_nothing() {
        let from = TestDir::new();
        let source = from.write("source", &vec![5u8; 256 * 1024]);
        let dir = TestDir::new();
        let root = dir.path().to_path_buf();
        // Not on the first report: the staging file has to exist by then.
        let options = CallOptions {
            progress: Some(Arc::new(move |progress: FileProgress| {
                if progress.fraction > 0.0 {
                    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
                    panic!("callback");
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            })),
            cancel: None,
        };
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            write_into(dir.path(), "a.bin", &source, &options)
        }));
        assert!(caught.is_err());
        assert!(names_in(dir.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_refuses_new_files_is_not_writable() {
        use std::os::unix::fs::PermissionsExt;
        let from = TestDir::new();
        let source = from.write("source", b"x");
        let dir = TestDir::new();
        let mode = |mode| fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode));
        mode(0o500).unwrap();
        // Root is refused nothing.
        let enforced = refuses_writes(dir.path());
        let result = write_into(dir.path(), "a", &source, &CallOptions::default());
        mode(0o700).unwrap();
        if enforced {
            assert_eq!(result, Err(FileDialogError::NotWritable));
            assert!(names_in(dir.path()).is_empty());
        }
    }

    #[test]
    fn read_to_vec_enforces_the_limit_exactly() {
        let dir = TestDir::new();
        let e = entry("a", dir.write("a", b"12345"));
        assert_eq!(e.read_to_vec(5).unwrap(), b"12345");
        assert_eq!(e.read_to_vec(u64::MAX).unwrap(), b"12345");
        assert_eq!(
            e.read_to_vec(4),
            Err(FileDialogError::TooLarge {
                limit: 4,
                size: Some(5)
            })
        );
    }

    #[test]
    fn read_prefix_truncates_without_failing() {
        let dir = TestDir::new();
        let e = entry("a", dir.write("a", b"0123456789"));
        assert_eq!(e.read_prefix(4).unwrap(), b"0123");
        assert_eq!(e.read_prefix(10).unwrap(), b"0123456789");
        assert_eq!(e.read_prefix(100).unwrap(), b"0123456789");
        assert_eq!(e.read_prefix(0).unwrap(), b"");
    }

    #[test]
    fn unreadable_path_is_still_io() {
        let dir = TestDir::new();
        let e = entry("gone", dir.path().join("gone"));
        assert_eq!(e.read_to_vec(4), Err(FileDialogError::Io));
        assert_eq!(e.read_prefix(4), Err(FileDialogError::Io));
    }
}
