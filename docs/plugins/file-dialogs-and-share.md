# File Dialogs and Share

Native open, save, export and folder dialogs with persistable grants, the platform share sheet and
the photo picker overview.

Owning crates: `frust-file-dialogs`, `frust-share`, `frust-photo-library`

Read when: changing a dialog or folder grant, the share sheet, or their desktop fallbacks.

## Overview

`share` opens the platform share sheet for text, a URL or files (Android chooser, iOS activity
sheet, a clipboard copy of text and URLs on desktop, a macOS sharing picker for files).
`Share::files_with_result` and `text_with_result` are awaited and resolve a `ShareResult`; on
Android the choice reaches the module's `FrustShareResultReceiver`, and a chooser that ends with no
report resolves `Unknown`.

`photo-library` picks photos and videos through the system picker.

`file-dialogs` shows native open, export and folder-choosing dialogs on desktop, Android and iOS,
blocking its caller until the user dismisses them.
`pick_folder_for_writing` returns a grant that `FolderGrant::write_file` writes into; on Android
the write grant is a permission persisted per folder, and the document provider chooses a new
file's name.

A grant gives its access back three ways. `FolderGrant::release` forgets the folder: on Android it
ends the app's persisted permission, also for any other grant on that folder.
`FolderGrant::release_added` gives up only the read and write access the pick that made the grant
newly took, so an older grant on the folder keeps working. `FolderGrant::release_added_write` gives
up only the write access that pick newly took, and never read access.
`FolderGrant::added_access` reports what the pick newly took, as `AddedAccess` (`None`, `Read`,
`Write` or `ReadWrite`). Choose by what else uses the folder:

- `release` to forget a folder;
- `release_added` after a one-off export when nothing else in the app uses the folder;
- `release_added_write` when another part of the app may read the same folder.

A grant from `restore` added nothing, so on Android neither `release_added` call removes its
permission. On iOS and desktop `added_access` is always `AddedAccess::None`, `release_added` does
what `release` does, and `release_added_write` releases nothing itself and consumes the grant.

A share anchor (`ShareAnchor { rect }`, a window rectangle) can come from `frust`'s `bounds_probe`
wrapped around the tapped control and read in its handler (see
[layout-and-overlays.md](../widgets/layout-and-overlays.md)).

`FolderGrant::display_name()` is `Result<Option<String>, FileDialogError>`: a label for the user,
never a path to join or look the folder up by. Where the grant has a `local_path` (desktop and iOS)
it is the path's last component, converted lossily, with no blocking; `Ok(None)` only for a path
with no file name, such as a filesystem root. On Android it is one blocking host query for the tree
root document's display name: it refuses the UI thread with `UiThread`, answers `Ok(None)` when the
provider returns no row or no name, and fails with `AccessLost` once the grant is no longer
honoured. It can be slow for a remote provider, so cache the result.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/share` | Share sheet for text, a URL or files (`Share::text` / `text_anchored` / `url` / `files` / `files_anchored`, `ShareOutcome`) over Android `ACTION_SEND` chooser (plain JNI for text; files through a Kotlin `FrustShareHost` in the plugin's own Gradle module that stages snapshots on a background thread and serves them through a `FileProvider` subclass with its own authority), iOS `UIActivityViewController` (main queue, iPad popover anchored to an optional `ShareAnchor` rect or centred), macOS `NSSharingServicePicker` for files, or a desktop clipboard copy of text and URLs |
| `plugins/file-dialogs` | Native file dialogs, persistable folder access and file export: a `FileDialog` builder (title, start directory, `FileFilter`s, `cancel`, `on_progress`) with blocking terminal calls — `open_file`, `open_files`, `save_file`, `export_file` (a save dialog or the platform's export UI, then a copy), `pick_folder`. Desktop goes through `rfd`'s synchronous API and returns the user's own paths; Android (Storage Access Framework, a Kotlin host in the plugin's own Gradle module) and iOS (`UIDocumentPickerViewController`, `UniformTypeIdentifiers` looked up at run time) return app-private copies, and `save_file` answers `Unsupported` there (`file-dialogs-mobile-save-file-unsupported`, `file-dialogs-mobile-open-returns-copies`); web answers `Unsupported` (`file-dialogs-web-unsupported`). `pick_folder` returns a `FolderGrant` (`token`, `restore`, `local_path`, `list`, `entry` (a single file by stored relative path, `None` when absent), `release`, `release_added`, `release_added_write`, `added_access`) whose `FolderEntry`s copy or read bytes (`read_to_vec` refuses an over-limit file with `TooLarge`; `read_prefix(max_bytes)` reads only the head, for sniffing): an iOS security-scoped bookmark, an Android persisted tree URI (`file-dialogs-android-persisted-grant-cap`). A `CancelToken` (the plugin's own type, apart from `photo-library`'s) yields `FileDialogError::Cancelled`, distinct from a dismissed dialog (`Ok(None)`); a dialog already showing is not closed (`file-dialogs-dialog-not-closable-by-token`). Errors are payload-free and never carry paths. Blocking contract: an app calls it inside `frust::spawn_blocking` and delivers the result through `use_task`, never from a paint or event handler (Android and iOS refuse the UI thread with `UiThread`); returned paths are untrusted input |

## Layer Dependencies

`share` depends on the plugin `frust-clipboard`, desktop-gated (`macos`/`linux`/`windows`) for its
copy fallback.

`file-dialogs` depends on `frust-plugin` for the JNI environment on Android only (`jni` there; the
`objc2` family on iOS; `rfd` only under the desktop `target_os` cfg, since it needs no platform
handle) and on no other `frust-*` crate.

## Key Types

| Type | Purpose |
|------|---------|
| `FileDialog` / `FileFilter` / `FileDialogError` | Native file-dialog builder and its blocking terminal calls; a named extension filter (a display hint, not validation; extensions normalised); the error enum (`Unsupported`, never carrying a path) |
