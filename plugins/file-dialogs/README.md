# frust-file-dialogs

Native file dialogs, persistable folder access and file export for Frust apps
on Linux, macOS, Windows, Android and iOS. A platform plugin: add it to your
app's `Cargo.toml` next to `frust`; the facade does not re-export it.

## Platforms

| Target  | Backend                                                   |
|---------|-----------------------------------------------------------|
| Linux   | xdg-desktop-portal (`rfd` default `xdg-portal`), `zenity` fallback |
| macOS   | `NSOpenPanel` / `NSSavePanel` via `rfd`                    |
| Windows | `IFileOpenDialog` / `IFileSaveDialog` via `rfd`            |
| Android | Storage Access Framework                                   |
| iOS     | `UIDocumentPickerViewController`                           |
| Web and others | `FileDialogError::Unsupported`                      |

`rfd` is only compiled on desktop targets.

| Call | Desktop | Android, iOS |
|------|---------|--------------|
| `open_file`, `open_files` | the user's original files | app-private copies |
| `save_file` | a destination path | `Unsupported`: use `export_file` |
| `export_file` | save dialog, then a copy | the platform's export UI |
| `pick_folder`, `pick_folder_for_writing` | a `FolderGrant` over the path | a persistable grant (iOS security-scoped bookmark, Android tree URI) |

### Linux runtime requirements

A running xdg-desktop-portal with a file-chooser backend (GTK, KDE, ...).
libdbus is loaded at runtime, so nothing links at build time. If the portal is
unavailable `rfd` falls back to `zenity`. If neither exists, `rfd` logs an
error and returns no selection: the call yields `Ok(None)` / an empty `Vec`,
indistinguishable from a cancel. On a zenity-only desktop `rfd` splits the
multi-selection on `|`, so `open_files` loses a file name containing `|` (the
relative fragments of such a split are dropped, never returned as paths).

## Usage

```rust
use frust_file_dialogs::{FileDialog, FileFilter};

let picked = FileDialog::new()
    .title("Choose an image")
    .directory("/home/me/Pictures")
    .filter(FileFilter::new("Images", &["png", "jpg"]))
    .open_file()?;            // Result<Option<PathBuf>, FileDialogError>
```

Terminal calls: `open_file()`, `open_files()`, `save_file(Some("name.png"))`
(the suggested file name is the argument), `pick_folder()`,
`pick_folder_for_writing()` and `export_file(&source, Some("name.png"))`. `None`, an empty `Vec` or
`ExportOutcome::Cancelled` means the user cancelled. Filter extensions are
normalised (`*.PNG`, `.png` and `png` are equal).

### Exporting a file

`export_file` lets the user choose where a copy of `source` goes, and writes
it. With no suggested name it pre-fills the source's own file name.

```rust
use frust_file_dialogs::{ExportOutcome, FileDialog};

match FileDialog::new().export_file(&report, Some("report.pdf"))? {
    ExportOutcome::Saved => { /* written */ }
    ExportOutcome::Cancelled => { /* nothing written */ }
    _ => {}
}
```

### Folder access

`pick_folder` returns a `FolderGrant`. Persist `grant.token()` and get back to
the folder after a restart with `FolderGrant::restore(&token)`. A token can
change on restore, so persist the restored grant's token again.
`FileDialogError::AccessLost` means the token is no longer honoured (the folder
is gone or the grant was revoked): ask the user again.

`grant.display_name()` returns `Result<Option<String>, FileDialogError>`: the folder's name for
showing to the user, never a path to join or look the folder up by. Where the grant has a
`local_path()` (desktop and iOS) it is the path's last component, converted lossily, with no
blocking, and `Ok(None)` only for a path with no file name, such as a filesystem root. On Android
it is one blocking query for the tree root document's display name: it refuses the UI thread with
`UiThread`, answers `Ok(None)` when the provider returns no row or no name, and fails with
`AccessLost` once the grant is no longer honoured. A remote provider can be slow, so cache the
result.

`grant.entry(relative_path)` reopens one file whose relative path the app stored,
without listing the folder. It takes the `/`-separated string a listing puts in
`FolderEntry::relative_path` and returns `Ok(Some(entry))`, readable like a listed
one, or `Ok(None)` when there is no regular file there (nothing at the path, a
folder, a link, or a hidden segment). Matching is exact and case-sensitive. A path
a listing cannot produce (empty, leading `/`, `\`, NUL, or an empty, `.` or `..`
segment) is `Io`; a revoked grant is `AccessLost`; Android and iOS refuse the UI
thread with `UiThread`. On Android each path segment costs one directory listing,
so when reading many files in one session keep the `FolderEntry` from a listing
instead of calling `entry` for each.

On iOS the grant holds the folder's security scope while it lives, so a listed
`FolderEntry` can only be read while its `FolderGrant` is alive. Once the grant
is released or dropped, `copy_to` and `read_to_vec` fail: with `AccessLost` when
the system's denial can be told apart, otherwise `Io`. On Android,
`FolderGrant::release` ends the persisted permission for that folder, including
for any other grant on the same folder; see
[Giving a grant back](#giving-a-grant-back) for `release_added`. `copy_to` and
`read_to_vec` refuse the UI thread with `UiThread` on Android and iOS, like the
rest of the plugin.

`read_to_vec(max_bytes)` reads the whole file and fails with
`FileDialogError::TooLarge { limit, size }` when it is longer than `max_bytes`
(`size` is the file's length when the platform reports it, else `None`); other
failures stay `Io` or `AccessLost`. `read_prefix(max_bytes)` returns only the
first `max_bytes` bytes, or the whole file when it is shorter, and is never
`TooLarge`; `0` gives an empty `Vec`. Both refuse the UI thread on Android and
iOS. On Android `read_prefix` copies at most `max_bytes` of the document.

```rust
// Sniff a file's type from its first 16 bytes without loading the rest.
let head = entry.read_prefix(16)?;
let is_png = head.starts_with(b"\x89PNG\r\n\x1a\n");
```

```rust
use frust_file_dialogs::{FileDialog, ListOptions};

if let Some(grant) = FileDialog::new().title("Choose a folder").pick_folder()? {
    save_token(grant.token());
    let photos = grant.list(&ListOptions::new().recursive(true).extensions(&["jpg", "png"]))?;
    for entry in &photos {
        let copy = entry.copy_to(&cache_dir)?;        // numbered if the name is taken
        let bytes = entry.read_to_vec(16 * 1024 * 1024)?;  // refused above the limit
    }
    grant.release();     // iOS: ends the scope; Android: ends the persisted permission
}
```

`copy_to` copies to a hidden `.partial` file in the destination folder and takes the
final name, numbered if taken (`photo-1.png`), once the copy is complete, so it
never holds or deletes a file that appears under that name meanwhile. As
for `write_file` below, where hard links are missing or denied (FAT and exFAT
volumes, Android) a file created at the instant of the final rename could be
replaced.

`list` returns regular files sorted by relative path (`/` separated on every
platform). Links are never followed or listed. Defaults: flat, hidden entries
skipped, at most 8 levels and 10 000 entries when those caps apply; a listing
that reaches `max_entries` is cut short. `local_path()` is `None` on Android,
where `FolderEntry::location` is `EntryLocation::ContentUri`.

### Writing into a picked folder

| Call | What it does |
|------|--------------|
| `FileDialog::pick_folder_for_writing()` | picks a folder, like `pick_folder()`, and returns a grant that can be written to |
| `grant.is_writable()` | whether the grant allows writing; does not block |
| `grant.write_file(&source, name, &options)` | copies the file at `source` into the folder's top level and returns a `WrittenFile` |
| `WriteOptions::new().cancel(token).on_progress(f)` | the write's cancel token and progress callback, both optional |

`name` is one file name, not a path: an empty name, `.`, `..` or a name with a
path separator or NUL is refused with `Io`. On Windows so is a name holding any
of `<>:"|?*` or a control character, ending in a dot or a space, or naming a
device (`CON`, `LPT1.txt`, `COM¹`, `CONIN$`).

A name the folder's filesystem cannot take, such as an over-long one, is `Io` as
well. On desktop and iOS it is refused before the copy when the system reports it
for a lookup of the name. Otherwise (a filesystem that objects only when a file is
created, or a numbered name that outgrows the limit) the write fails after the
whole copy, with nothing left behind.

**Nothing is overwritten.** When `name` is taken, the file gets a free one, so
use `WrittenFile::name` afterwards, not the name you asked for. Desktop and iOS
copy to a hidden `.partial` file and give it the name, numbered if taken
(`photo-1.png`), once the copy is complete; on a volume without hard links (FAT,
exFAT) a file created at that instant could be replaced. If the system refuses to
remove the hidden name afterwards, a warning is logged and the hidden file stays.
On Android the document provider chooses the name it reports back. On an exFAT
volume under macOS 27.2.1 (2026-12-25, the crate's tests run with their folders on
it) writes took the plain and numbered names and left no `.partial` file; macOS
itself adds a `._name` companion file beside each file written there.

**Progress and cancel.** A write is one item: `FileProgress::fraction` goes from
`0.0` to `1.0` for that file, and the callback may run on any thread. A token
that fires during the copy makes the call return `Cancelled` and leaves no
partial file; one that is already cancelled fails before anything is created.
A cancel that arrives after the copy has finished returns the written file.
On Android a cancelled write returns only once the host has removed the
unfinished document, or has failed to (logged), so a slow provider can delay it.
A process killed during a write does leave a partial file: see
`file-dialogs-write-leftover-after-kill` in
[LIMITATIONS.md](https://github.com/frust-rs/frust/blob/main/docs/LIMITATIONS.md).

**`write_file` blocks.** Run it in `frust::spawn_blocking`, off the main thread;
on Android and iOS a call on the UI thread is refused with `UiThread`.

**Persistence.** The token of a grant from `pick_folder_for_writing()` restores
a writable grant. On Android and iOS a token from `pick_folder()` restores a
read-only one, on which `write_file` answers `NotWritable`: pick the folder again
with `pick_folder_for_writing()`. Two cases differ:

- On desktop a grant is a plain path, so every grant is writable, whichever call
  picked it. The folder's own filesystem permissions can still fail a write.
- Android records write access per folder. While the app holds it, a
  `pick_folder()` grant or token for that same folder is writable too.

A write fails with `AccessLost` when the grant is no longer honoured (on desktop
and iOS, also when the folder is gone). A folder that refuses new files is
`NotWritable` on desktop and iOS. On Android it is `NotWritable` when the app
holds no persisted write grant for the folder or the system raises a security
error; a provider that creates nothing, answers a document outside the picked
folder, does not support creating, or fails the copy is `Io`.

On Android 11 and later the system folder picker refuses the storage root,
`Download`, `Android/data` and `Android/obb`, so the user cannot grant those.

Device results for Android, iOS and macOS are under [Tested platforms](#tested-platforms).

A button that asks for a folder and writes a file into it:

```rust
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use frust::{
    AsyncValue, Component, Get, UseTask, View, button, column, spawn_blocking, text, use_task,
};
use frust_file_dialogs::{CancelToken, FileDialog, FileDialogError, WriteOptions};

/// Saves a copy of `source` into a folder the user picks.
pub struct SaveCopy {
    pub source: PathBuf,
}

pub struct SaveCopyState {
    /// Set by a press; the task's mount-time run finds it clear and does nothing.
    pressed: Arc<AtomicBool>,
    /// The running save's token, replaced by each press: a token is single-use.
    cancel: Arc<Mutex<CancelToken>>,
    saved: UseTask<String>,
}

impl SaveCopy {
    /// Blocks: call inside `spawn_blocking`.
    fn save(source: &Path, cancel: CancelToken) -> Result<String, FileDialogError> {
        let picked = FileDialog::new()
            .cancel(cancel.clone())
            .pick_folder_for_writing()?;
        let Some(grant) = picked else {
            return Ok("Nothing picked".to_string());
        };
        let options = WriteOptions::new().cancel(cancel);
        let written = grant.write_file(source, "copy.txt", &options);
        grant.release_added(); // a one-off export; also after a failed write
        Ok(format!("Saved as {}", written?.name))
    }
}

impl Component for SaveCopy {
    type State = SaveCopyState;

    fn init(&self) -> SaveCopyState {
        let pressed = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(Mutex::new(CancelToken::new()));
        let source = self.source.clone();
        let (pressed_in, cancel_in) = (pressed.clone(), cancel.clone());
        let saved = use_task(move || {
            let run = pressed_in.swap(false, Ordering::SeqCst);
            let token = cancel_in.lock().expect("token poisoned").clone();
            let source = source.clone();
            spawn_blocking(move || match run.then(|| Self::save(&source, token)) {
                None => String::new(),
                Some(Ok(line)) => line,
                Some(Err(err)) => format!("Not saved: {err}"),
            })
        });
        SaveCopyState {
            pressed,
            cancel,
            saved,
        }
    }

    fn build(&self, state: &mut SaveCopyState) -> impl View<SaveCopyState> {
        let (busy, line) = match state.saved.signal().get() {
            AsyncValue::Ready(line) => (false, line),
            AsyncValue::Error(err) => (false, err.to_string()),
            AsyncValue::Loading(_) => (true, "Saving...".to_string()),
            AsyncValue::Idle => (false, String::new()),
        };
        column()
            .child(
                button("Save a copy", |state: &mut SaveCopyState| {
                    *state.cancel.lock().expect("token poisoned") = CancelToken::new();
                    state.pressed.store(true, Ordering::SeqCst);
                    state.saved.restart();
                })
                .disabled(busy),
            )
            .child(
                button("Cancel", |state: &mut SaveCopyState| {
                    state.cancel.lock().expect("token poisoned").cancel();
                })
                .disabled(!busy),
            )
            .child(text(line))
    }
}
```

#### Giving a grant back

| Call | When |
|------|------|
| `grant.release()` | to forget the folder entirely: gives up all access, also for any other grant on it |
| `grant.release_added()` | after a one-off export, when nothing else in the app uses the folder: gives up only the access this pick newly took |
| `grant.release_added_write()` | when another part of the app may read the same folder: gives up only the write access this pick newly took, never read access |

`grant.added_access()` says what the pick newly took: `AddedAccess::None`, `Read`
(read only, as for a new folder picked with `pick_folder`), `Write` (the app could
already read it) or `ReadWrite`. It is taken at the pick and does not change when
access is released later.

`release` and `release_added` differ on Android only, where the app holds one persisted permission per
folder, shared by every grant on it. `release_added` drops the read and write
access that was not there before the pick: both for a new folder, write only for a
folder already picked for reading, and nothing for a folder already picked for
writing. An older grant and its token keep working; a grant made on the folder
after this pick shares the access it took and loses it. A restored grant has
nothing added, so `release_added` leaves its permission in place.

Android caps the persisted permissions per app and drops the oldest beyond the
cap, so a one-off export should give its grant back. Dropping a `FolderGrant`
does not do it: call `release_added`. On iOS and desktop there is no persisted
permission to share, and `release_added` does exactly what `release` does.

On Android `release_added_write` drops the write access if this pick took it, and
otherwise nothing. Other grants on the folder keep reading and lose writing. A
folder the app held nothing on is left with a read-only persisted permission,
which still counts toward the cap. On iOS and desktop `added_access` is always
`AddedAccess::None`, and `release_added_write` releases nothing itself: it only
consumes the grant, which is dropped like any other.

### Cancel and progress

`FileDialog::cancel(token)` and `ListOptions::cancel(token)` take a `CancelToken`
(clone it, hand one clone to the call and fire the other from any thread). A
cancelled call returns `FileDialogError::Cancelled`, which is distinct from the
user dismissing a dialog (`Ok(None)`, an empty `Vec`, `ExportOutcome::Cancelled`).
A token is for one call: give each call its own, above all calls that can
overlap (the folder example above hands one token to a pick and then to the
write, which never run at once). A token that is already cancelled fails every
call before any dialog appears.

`FileDialog::on_progress(|p| ...)` reports `FileProgress { items, done, fraction }`
(at most about 20 calls per second; the first and final calls always arrive;
callbacks may run on any thread). The first call means the dialog has closed and
the chosen items are loading.

```rust
let token = CancelToken::new();
let stop = token.clone(); // fire `stop.cancel()` from a Cancel button
let outcome = FileDialog::new()
    .cancel(token)
    .on_progress(|p| set_fraction(p.fraction))
    .export_file(&report, Some("report.pdf"));
```

| Platform | Token semantics |
|----------|-----------------|
| Desktop | A native dialog cannot be closed from another thread: the token is checked before the dialog shows and again when it closes. `export_file` copies in chunks, checks the token between them and reports progress; a cancelled or failed copy removes its partial file and never touches an existing destination. `ListOptions::cancel` is checked between entries. |
| Android | The token cancels the wait and any copy, but cannot close a system dialog that is already showing. An export whose copy already finished returns `Saved`; the call waits briefly for the host's answer. |
| iOS | The token cancels the wait and any copy. |

Desktop `open_file`, `open_files`, `save_file` and `pick_folder` return the user's
own paths and report no progress.

## Blocking contract

Every terminal call blocks the calling thread until the dialog closes, and
`FolderGrant` and `FolderEntry` calls block on storage. Run them in
`frust::spawn_blocking` and deliver the result with `use_task` / `AsyncValue`:

```rust
let picked = use_task(|| frust::spawn_blocking(|| {
    FileDialog::new().filter(FileFilter::new("Images", &["png"])).open_file()
}));
```

Never call from a paint or event handler, and never `signal.set` from the
background thread; hand the value back through the task result. On Android and
iOS a call on the UI thread is refused with `FileDialogError::UiThread`.

Desktop threading follows `rfd`: on macOS it marshals the panel to the main thread
(`dispatch2::run_on_main`) when `NSApplication` is running, so calling from
`spawn_blocking` under the frust desktop shell is correct and the main thread
blocks while the modal panel runs; on Windows it initialises COM per calling
thread, so a worker thread is fine; on Linux the portal call blocks only the
calling thread.

## Tested platforms

Round trips by hand on real hardware: Linux, macOS and Windows desktops (2026-10-18, open, open-multi and
save-as), an iPhone SE 2nd gen (iOS 26.7.1) and a Pixel 5 (Android 14), 2026-11-09 (open copies, export,
folder pick and restore across relaunch), with release on the iPhone and cancel on the Pixel; macOS and
Windows export, folder pick and restore, 2026-11-09. Not measured: GPS location through an Android
folder read; the export and folder legs on Linux; cancel on any desktop. Web only reports
`Unsupported`. See the *File-dialogs manual test* in `docs/PLUGINS_DEVELOPMENT.md`.

Writable folders, on a OnePlus 9 (Android 15, API 35) and a Pixel 4 (Android 13, API 33),
playground debug build, 2026-12-24: a folder picked for writing under `Documents` is writable;
three writes under one name come back as `name.txt`, `name (1).txt` and `name (2).txt` (the system
documents provider's naming); a 200 MB write cancelled part-way reports `Cancelled` and leaves no
file; the picker refuses the storage root and `Download` with "Can't use this folder"; after a
force-stop and relaunch the restored grant still writes; a later read-only pick of the same folder
does not remove its write access. Not checked: a write through a grant from the read-only pick of
a different folder (the system shows that grant as read-only).

Writable folders on an iPhone 13 mini (iOS 27.3) and on macOS 27.2.1, playground debug build,
2026-12-24: three writes under one name come back as `name.txt`, `name-1.txt` and `name-2.txt`; a
200 MB write cancelled part-way reports `Cancelled` and leaves no file; after a relaunch the
restored grant still writes; on the iPhone a folder in iCloud Drive picked for writing takes
files too. Not checked: a write through a grant from the read-only pick.

## Security

Filters are display hints, not validation. Returned paths are untrusted input:
canonicalise and check them before reading or overwriting anything. Errors
never contain paths; the detail goes to the log. A `FolderGrant::token`
identifies user files, so store it as you would a path.
