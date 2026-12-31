# Limitations: File dialogs and clipboard

The file-dialogs and clipboard plugins on every platform.

### `clip-desktop-sensitivity-noop` — `set_text_sensitive` applies no sensitivity marking on desktop

**Observed**: `Clipboard::set_text_sensitive` on macOS, Linux, and Windows (the
`arboard`-backed desktop backend) is a plain alias for `set_text` — no OS-level
sensitivity marking is applied on any of the three desktop targets, unlike
Android (`ClipDescription.EXTRA_IS_SENSITIVE`, API 33+) and iOS
(`UIPasteboard.setItems(_:options:)` with `localOnly`).

**Applies to**: Desktop only (macOS, Linux, Windows); mobile already applies
its own marking (see `plugins/clipboard/src/android.rs`/`apple.rs`).

**Why not fixed**: unlike Linux (X11/Wayland have no equivalent mechanism at
all), Windows and macOS each document a real primitive `arboard` doesn't
expose. Windows: the clipboard-format trio `CanIncludeInClipboardHistory`,
`CanUploadToCloudClipboard`, `ExcludeClipboardContentFromMonitorProcessing`
(suppresses Win+V clipboard history and Cloud Clipboard sync for a format
marked with them). macOS: the community-convention format
`org.nspasteboard.ConcealedType` (no first-party API; an opt-in convention a
number of pasteboard-aware apps honor). Both require writing a custom
clipboard format rather than plain text, which `arboard`'s API doesn't expose
— reaching Windows' trio in particular would need `clipboard-win`'s raw
format surface instead of (or alongside) `arboard`. Deliberately deferred,
not attempted, to keep the desktop backend on one dependency.

**Evidence**: Windows Clipboard History/Cloud Clipboard format documentation;
`org.nspasteboard.org`'s `ConcealedType` convention; `arboard`'s public API
surveyed for a custom-format write (none). See `plugins/clipboard/README.md`'s `## 2.
Security` section for the crate-level writeup.

### `android-uri-clipboard-paste-is-async-and-may-be-dropped` — a paste from a URI-backed clip resolves off the UI thread and is discarded if the focus session moved or it took too long

**Observed**: `ClipData.Item.coerceToText` performs a synchronous
`ContentResolver` round-trip into the clip owner's process when the clip is
URI-backed (a photo, file, or contact copied from another app), so the Android
shell resolves that case on a background thread rather than blocking the frame
loop on another app's `ContentProvider`. A clip that already carries text —
the overwhelmingly common case, including everything frust itself writes — is
still read and pasted synchronously in the same event pass. The asynchronous
half is dispatched only if the framework's focus session is still the one that
asked for it, the native handle is still live, the view has not torn down, and
the answer arrived within two seconds. Any of those failing discards the paste
silently. (2026-09-13)

**Applies to**: Android only, and only a primary clip whose first item has a
`Uri` and no direct text.

**Why accepted**: `EditCommand::Paste` is focus-routed and carries no identity
of its own, so a late answer has to be checked against something, and a paste
landing in the wrong field cannot be taken back. What it is checked against is
the framework's focus *session identity* (`RenderRoot::focus_epoch`, which
moves on every honoured focus claim and every session release, by no fixed
step: a claim moves it one step, a session ending inside a dispatch two, and
a Tab traversal grant, which releases and then claims, two),
so the check is an identity rather than a proxy for one: focus cannot move from one field to
another without moving it, whether or not the field taking focus publishes an
IME surface, and whether or not two fields publish structurally identical
state.

The residue is what remains once misdelivery is closed: **a paste can still be
dropped**, and silently.

It is conservative in one narrow way: any press that re-claims the field's
focus session while the provider is still answering is read as a new session
and discards the paste. Tapping back into the field that already had focus is
one such press. So is a verb taken from the selection toolbar, which re-claims
on the user's behalf so that a copy or a select-all leaves the field exactly as
focused as it found it — that re-claim is indistinguishable from any other, so
a *Copy* or *Select all* tapped during the wait drops the pending paste with
nothing behind it. (Tapping *Paste* again merely replaces one pending answer
with another.) That is the safe direction and costs at worst a paste the user
can ask for again, on the terms below — which are weaker while a provider is
hanging. Nothing else inside one session discards it: editing, moving the
caret, and the field being repositioned — a reflow, the soft keyboard
animating in, a programmatic scroll — all leave the session exactly where it
was, so the paste still lands, in the field that asked for it and at whatever
the caret has since become. A *touch* scroll is a press first, so it is the
press that decides there too: one landing in the field re-claims, one landing
on nothing focusable blurs, and the movement itself decides nothing either
way.

The two-second bound exists because `shutdownNow()` cannot interrupt a thread
already blocked inside another process, so a deadline is the only thing that
can stop a very late answer arriving as a surprise paste. What asking again
buys depends on where the paste was lost. A paste dropped by the arrival
checks — wrong session, past deadline, empty text — is one whose resolution
came back, and the record is released before those checks run, so the resolver
is free and the next press submits a read of its own. While a provider is
still hanging, the next press is neither queued behind that read nor already
past its own deadline when it runs: one resolution is outstanding at a time,
so the press re-points the read already out at itself, replacing the session
that answer is addressed to and re-stamping the deadline from its own press,
and lands if the provider returns inside those fresh two seconds. What it does
not get is a read of its own — the single resolver thread stays parked in the
call that hung it, unreachable until that provider returns or a teardown
(`onPause`, `surfaceDestroyed`, `onDestroy`) discards the executor.

Re-pointing costs staleness: a folded press is answered with the item the
outstanding read captured, so a clip replaced during the wait pastes the one
that was on the clipboard when the first press asked.

**Evidence**:
`crates/frust-shell-android/platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt`'s
`readClipboardText`/`readClipboardTextAsync` doc comments and
`CLIPBOARD_RESOLUTION_TIMEOUT_MS`; the identity it compares crosses JNI as
`nativeFocusEpoch` (`crates/frust-shell-android/src/jni_glue.rs`) from
`AppTree::focus_epoch`. What that counter does where the older surface-change
counter beside it stands still is pinned by `crates/frust-core/src/app/tests/focus_ime.rs`'s
`focus_epoch_moves_when_focus_crosses_two_fields_publishing_alike`,
`focus_epoch_moves_when_the_field_taking_focus_publishes_nothing`, and
`focus_epoch_ignores_an_edit_inside_one_session`, each of which asserts what
*both* counters did at the same moment.

**Trigger for removal**: a resolver that cannot starve — half met. A retry
cannot be starved behind a read that will not drain, but the one resolver
thread can still be parked by a hung provider until it returns or a teardown
discards the executor, so removing this entry needs a resolution path that can
reclaim or replace that thread — a per-request cancel, or a bounded pool. The
device run that watches a URI-backed paste land is done (below). The
misdelivery half of this entry's earlier trigger is done: the per-session
identity it asked for is exposed through `AppTree` and is what the guard
compares.

**Device run** (2026-11-28, Pixel 5, Android 14, the playground Forms page built
from `7b299d189`): with a URI-backed clip served by a helper app's content
provider (a text payload behind a `content://` URI, no direct text), a paste
landed when the provider answered at once and when it answered after 1.5
seconds, and was dropped when it answered after 3 seconds. The drop shows
nothing in the app; logcat carries one warning, `clipboard read answered too
late; dropping the paste`. Not run: a photo, a file and a contact copied from
other apps, and a focus move during the wait.

### `file-dialogs-web-unsupported` — `frust-file-dialogs` has no web backend

**Observed**: on web every terminal call returns `Err(FileDialogError::Unsupported)`; neither `rfd` nor the mobile backends are compiled for it, and the folder API in `frust-photo-library` does not exist on wasm.

**Applies to**: web; every `FileDialog` call.

**Why accepted**: the browser's pickers hand back file handles, not paths or copies, and need their own API shape.

**Trigger for removal**: a web document-picker backend ships.

**Evidence**: `plugins/file-dialogs/src/fallback.rs`; `plugins/file-dialogs/Cargo.toml` (the target tables).

### `file-dialogs-mobile-save-file-unsupported` — `save_file` answers `Unsupported` on Android and iOS

**Observed**: `FileDialog::save_file` returns `Err(FileDialogError::Unsupported)` on Android and iOS. The system save UIs hand back no writable path, so the plugin offers `export_file` (the platform's export UI, then a copy) instead.

**Applies to**: Android and iOS; apps that expect a destination path from a save dialog.

**Workaround**: `FileDialog::export_file(&source, Some("name"))`, which works on every platform.

**Why accepted**: a destination path does not exist on those systems; the content is written by the system's export flow.

**Trigger for removal**: none planned; the contract is deliberate.

**Evidence**: `plugins/file-dialogs/src/lib.rs` (crate docs); `plugins/file-dialogs/README.md` (*Platforms*); iPhone SE 2nd gen (iOS 26.7.1) and Pixel 5 (Android 14) device gates.

### `file-dialogs-mobile-open-returns-copies` — mobile `open_file` returns an app-private copy

**Observed**: on Android and iOS `open_file` and `open_files` copy each chosen file into the app's cache and return those paths, not the originals (Android: `<cache>/frust-file-dialogs/<unique>/`, iOS: `Caches/frust-file-dialogs/<unique>/`). On both platforms a call that fails or is cancelled removes its copies; after a successful call the plugin removes nothing, so the copies stay until the app deletes them or the OS clears the cache. A cloud file is fetched in full first.

**Applies to**: Android and iOS; apps that expect the user's original path or write back to it.

**Workaround**: move or delete the copies when done; use a `FolderGrant` to reach originals.

**Why accepted**: neither system hands a stable file path to a picked document; a copy is the only portable result.

**Trigger for removal**: a platform path that survives the picker, or a plugin cleanup call.

**Evidence**: `plugins/file-dialogs/src/ios.rs` and `android.rs` (module docs); iPhone SE 2nd gen and Pixel 5 device gates.

### `file-dialogs-android-persisted-grant-cap` — Android caps the folder grants an app can keep

**Observed**: Android limits the persisted URI permissions per app. At the cap the system either refuses a new grant, which `pick_folder` reports as `FileDialogError::Platform` (distinct from a dismissal), or drops the oldest.

**Applies to**: Android; apps that persist many folders.

**Workaround**: after a one-off export, give the grant back with `FolderGrant::release_added`, which drops only the access that pick added (dropping the grant gives nothing back); call `FolderGrant::release` on folders no longer needed and keep few grants.

**Why accepted**: a platform quota the plugin cannot raise.

**Trigger for removal**: the platform lifts the cap.

**Evidence**: `plugins/file-dialogs/src/android.rs` (*Folder grants*); `FrustFileDialogsHost.kt` (persist failure path).

### `file-dialogs-release-added-write-keeps-read` — `release_added_write` can leave a read-only permission behind

**Observed**: for a folder the app held nothing on before the pick, `FolderGrant::release_added_write` gives back the write access and leaves a read-only persisted permission, which counts toward Android's per-app cap (`file-dialogs-android-persisted-grant-cap`). iOS and desktop have no shared permission, so `FolderGrant::added_access` is always `AddedAccess::None` there.

**Applies to**: Android; apps that export into many new folders with `release_added_write`.

**Workaround**: use `release_added` when nothing else in the app uses the folder.

**Why accepted**: the call never takes read access away, because another part of the app may have started reading the folder since the pick.

**Trigger for removal**: a way for the plugin to know that nothing else in the app reads the folder.

**Evidence**: `plugins/file-dialogs/src/folder.rs` (`release_added_write`, `added_write_access`, `AddedAccess`); `plugins/file-dialogs/src/android.rs` (`release_added_write`).

### `file-dialogs-dialog-not-closable-by-token` — a cancel cannot close a dialog that is already showing

**Observed**: `FileDialog::cancel` and `ListOptions::cancel` take effect before a dialog shows, while the plugin waits and while it copies or lists. A native dialog already on screen cannot be closed: on desktop the token is checked again when the dialog closes, and on Android the call returns `Cancelled` at once while the system dialog stays up until the user dismisses it. If the Android host fails to close the stream after a finished copy and a cancel had arrived, the document is removed and the call reports `Cancelled`. The token is the plugin's own `CancelToken`, separate from `frust-photo-library`'s, because neither crate can depend on the other on every target.

**Applies to**: desktop and Android; apps with a Cancel button beside a dialog. iOS cancels the wait.

**Workaround**: offer Cancel for the loading phase (`on_progress` has started); convert between the two token types in app code.

**Why accepted**: `rfd` and the Storage Access Framework offer no dismissal call.

**Trigger for removal**: a platform dismissal API.

**Evidence**: `plugins/file-dialogs/README.md` (*Cancel and progress*); `plugins/file-dialogs/src/cancel.rs`; Pixel 5 (Android 14) device gate.

### `file-dialogs-ios-icloud-download-in-picker` — the iOS picker downloads an iCloud file before it closes

**Observed**: with copy picks the system picker fetches an iCloud file before it dismisses, so the wait is inside the picker: its own Cancel covers it and the app's Cancel and `on_progress` cannot be reached until it closes.

**Applies to**: iOS; `open_file` and `open_files` on cloud-only files.

**Workaround**: none; tell the user the picker is working.

**Why accepted**: the download is the picker's, not the plugin's.

**Trigger for removal**: a picker mode that returns before the download.

**Evidence**: iPhone SE 2nd gen (iOS 26.7.1) device finding; `plugins/file-dialogs/src/ios.rs`.

### `file-dialogs-android-listing-truncation-unflagged` — a long Android listing is cut short without a flag

**Observed**: the Android listing keeps one path component per provider name and stops after 16 times `max_entries` visits. A tree with many entries that do not match returns a shorter list with no marker that it stopped.

**Applies to**: Android; `FolderGrant::list` and `PhotoLibrary::scan_folder` over large trees. `FolderGrant::entry` does not depend on a listing and is not cut short by this bound.

**Workaround**: filter by extension and narrow the folder; page with `scan_folder`.

**Why accepted**: the bound keeps a slow provider from running unbounded; a flag needs an additive API.

**Trigger for removal**: a truncation flag on the listing result.

**Evidence**: `FrustFileDialogsHost.kt` (`WALK_VISIT_MULTIPLE`); `plugins/file-dialogs/src/android.rs`.

### `file-dialogs-android-entry-name-match` — an Android `FolderGrant::entry` lookup matches display names, one listing per segment

**Observed**: on Android `entry` resolves a relative path by listing each folder on the way and comparing provider display names exactly and case-sensitively. Where a provider returns two documents with the same display name in one folder, the first in name order wins and the other cannot be reached by path. The cost is one directory listing per path segment, so a lookup in a deep tree is slow on a slow provider. The lookup reads every child of a folder, so it is not cut short by the visit bound in `file-dialogs-android-listing-truncation-unflagged`.

**Applies to**: Android; `FolderGrant::entry`, and apps that store a relative path and reopen it. Desktop and iOS resolve through the filesystem.

**Workaround**: keep the `FolderEntry` from a listing when reading many files in one session; do not rely on two same-named files in one folder being told apart by path.

**Why accepted**: the Storage Access Framework has no path-to-document call; a document id comes only from the provider, so the plugin walks listings.

**Trigger for removal**: a provider-side path lookup, or an id-based entry API.

**Evidence**: `plugins/file-dialogs/src/folder.rs` (`FolderGrant::entry`); `FrustFileDialogsHost.kt` (`resolveTree`); OnePlus 9 (Android 15) run recorded in `examples/playground/README.md` (*Photos: Folders panel Open stored path*): a top-level and a nested file found with the listing's sizes, a missing path not found, found again after relaunch and reboot with no re-pick. That run used primary shared storage only. A non-primary provider and duplicate display names were NOT RUN, so neither the first-match rule nor a second provider is device-verified.

### `file-dialogs-android-work-pool-stall` — a hung provider can stall Android file-dialog work

**Observed**: the Android host runs copies and listings on a four-thread pool. Four calls blocked on a hung document provider hold every thread, and later calls wait behind them. A cancel stops the wait but not a read already blocked in the provider.

**Applies to**: Android; apps reading cloud or removable providers.

**Workaround**: cancel and retry later; avoid unresponsive providers.

**Why accepted**: a blocked provider read cannot be interrupted from the app.

**Trigger for removal**: per-call deadlines or isolated pools.

**Evidence**: `FrustFileDialogsHost.kt` (the work executor).

### `file-dialogs-export-stale-temp-after-kill` — a process kill can leave a hidden temporary export file

**Observed**: an export copies in 64 KiB chunks to a hidden temporary sibling of the destination (mode 0600) and renames it once complete. A failure or cancel removes the sibling; killing the process mid-copy leaves it. On Unix the source's access bits are applied best effort (setuid and setgid are dropped) and a volume with fixed modes keeps the private mode. `FolderEntry::copy_to` stages the same way, on Android too, and gives the file its final name with a no-replace link, or a claim and rename where links are missing or denied. A sibling the system refuses to remove also stays, with one logged warning.

**Applies to**: `export_file` on desktop, and `FolderEntry::copy_to` on desktop, iOS and Android (on iOS the pick and export staging copies inside `Caches` go through the same staged copy).

**Workaround**: sweep hidden leftovers beside export destinations after an abnormal exit.

**Why accepted**: no signal-safe cleanup exists; an existing destination is never touched.

**Trigger for removal**: a startup sweep or an exclusive-create staging directory.

**Evidence**: `plugins/file-dialogs/src/export.rs` (`copy_file_with`, `Staged`), `folder.rs` (`copy_to`).

### `file-dialogs-write-leftover-after-kill` — a process kill during `write_file` leaves a partial file in the user's folder

**Observed**: on desktop and iOS `write_file` copies to a hidden `.frust-<pid>-<n>.partial` file in the chosen folder and gives it the final name once complete. A cancel, error or panic removes it; killing the process does not, and a removal the system refuses is logged and leaves it. On Android the host writes into the new document itself, so a kill leaves a partial document under its own, visible name. Nothing sweeps either one. Traced by reading; not run on a device.

**Applies to**: every platform with `FolderGrant::write_file`.

**Workaround**: after an abnormal exit, remove the leftover (desktop and iOS apps can, under the grant's `local_path()` while the grant lives); on Android ask the user to delete it.

**Why accepted**: no cleanup runs in a killed process, and the plugin keeps no record of a write across runs.

**Trigger for removal**: a sweep of unfinished writes on the next restore or write.

**Evidence**: (2026-12-24, traced by reading) `plugins/file-dialogs/src/folder.rs` (`write_into`), `export.rs` (`create_partial`), `FrustFileDialogsHost.kt` (`runWrite`).

### `file-dialogs-entry-reopen-follows-links` — a listed entry is reopened by path

**Observed**: `list` neither follows nor lists links, but `copy_to` and `read_to_vec` reopen the entry by its path. A file replaced by a link between the listing and the read is opened through the link.

**Applies to**: desktop and iOS; folders other programs write to.

**Workaround**: list again just before reading; do not grant folders an untrusted program controls.

**Why accepted**: the platforms give no handle that survives the listing.

**Trigger for removal**: handles kept from the listing.

**Evidence**: `plugins/file-dialogs/src/folder.rs`, `walk.rs`.

### `file-dialogs-ios-entry-needs-grant` — an iOS entry is readable only while its grant is alive

**Observed**: a `FolderGrant` holds the folder's security scope while it lives. After `release` or a drop, `FolderEntry::copy_to` and `read_to_vec` fail with `AccessLost` where the system's denial can be told apart, otherwise `Io`.

**Applies to**: iOS; apps that keep entries after the grant.

**Workaround**: keep the grant alive while any entry is in use.

**Why accepted**: the scope belongs to the bookmark; the system ends it with the grant.

**Trigger for removal**: none planned.

**Evidence**: `plugins/file-dialogs/README.md` (*Folder access*); iPhone SE 2nd gen device gate.

### `file-dialogs-android-release-revokes-all-grants` — Android `release` ends access for every grant on that folder

**Observed**: `FolderGrant::release` revokes the persisted permission for the folder, including for any other `FolderGrant` on it; later calls on those return `AccessLost`.

**Applies to**: Android; apps holding two grants on one folder.

**Workaround**: keep one grant per folder.

**Why accepted**: the persisted permission is the grant, one per tree URI.

**Trigger for removal**: none planned.

**Evidence**: `plugins/file-dialogs/src/android.rs` (*Folder grants*).

### `file-dialogs-windows-app-modal` — the dialog has no owner window

**Observed**: the plugin never gives `rfd` a parent window, so on Windows `rfd` shows the `IFileOpenDialog`/`IFileSaveDialog` with a null owner. The dialog is not modal to the app's window: the window stays interactive (the call runs off the UI thread under `spawn_blocking`) and the dialog can fall behind it. The Linux portal request likewise carries no parent-window identifier. The Windows gate (2026-10-18) recorded the round trips only, not the dialog's modality.

**Applies to**: Windows (observably); every `FileDialog` call.

**Why accepted**: the plugin's desktop build depends on no `frust-*` crate (only its Android arm takes `frust-plugin`) and has no handle to the shell's window, and the facade exposes no window-handle seam to pass one through. The round trip itself is unaffected.

**Trigger for removal**: a shell-provided window-handle seam the plugin can hand to `rfd::FileDialog::set_parent`.

**Evidence**: `plugins/file-dialogs/src/desktop.rs` (`build` sets title, directory, file name and filters, no parent); `rfd` 0.17's Windows backend passes a null owner to `IFileDialog::Show` when no parent is set.

### `file-dialogs-linux-runtime-deps` — Linux dialogs need a portal or `zenity` at runtime

**Observed**: on Linux `rfd` asks xdg-desktop-portal's file chooser over D-Bus (libdbus is loaded at runtime, nothing links at build time) and falls back to `zenity`. With neither present, `rfd` logs an error and returns no selection: the call yields `Ok(None)` or an empty `Vec`, indistinguishable from a user cancel. On a zenity-only desktop `rfd` splits a multi-selection on `|`, so `open_files` splits a file name containing `|` into two paths. Threading follows `rfd`: on macOS it marshals the panel to the main thread through dispatch when `NSApplication` is running (the main thread blocks while the panel runs), on Windows it initialises COM per calling thread, and on Linux the portal call blocks only the calling thread. The playground's Desktop page exercised all three threading legs from `spawn_blocking` on 2026-10-18 (Linux, macOS, Windows).

**Applies to**: Linux desktops without a running xdg-desktop-portal file-chooser backend (GTK, KDE, …) and without `zenity`; the `|` split to zenity-only desktops.

**Why accepted**: `rfd`'s synchronous API cannot report a backend failure, and the default features (`xdg-portal`, not `gtk3`) are what keep GTK out of the build. An app that must tell the two apart has to check for a portal itself.

**Trigger for removal**: `rfd` surfaces backend failures through its synchronous API, or the plugin probes for a backend before showing the dialog.

**Evidence**: `plugins/file-dialogs/src/lib.rs` (*Blocking contract*); `plugins/file-dialogs/README.md` (*Linux runtime requirements*; the threading paragraph under *Blocking contract*).

### `file-dialogs-android-writable-folder-refusals` — Android refuses some folder roots, and a provider can refuse writes

**Observed**: from Android 11 the system folder picker refuses the storage root, `Download`, `Android/data` and `Android/obb`, so no grant on them can be made. On a picked folder `write_file` answers `NotWritable` when the app holds no persisted write grant for it or the system raises a security error, and `Io` when the document provider creates nothing, does not support creating, or fails the copy. `is_writable` reports the grant's permission, not what the provider accepts, so a write can fail on a grant that reads writable.

**Applies to**: Android; folder picks and `FolderGrant::write_file`.

**Workaround**: ask for a folder the picker accepts, such as one under `Documents`; handle `NotWritable` and `Io`; offer `export_file` for a single file.

**Why accepted**: the refused roots are the platform's privacy rule and a write is the provider's to accept; the plugin can override neither.

**Trigger for removal**: the platform lifts the refusals and every provider accepts creation.

**Evidence**: (2026-12-24) `FrustFileDialogsHost.kt` (`runWrite`); `plugins/file-dialogs/README.md` (*Writing into a picked folder*). On a OnePlus 9 (Android 15, API 35) and a Pixel 4 (Android 13, API 33) the picker refused the storage root and `Download` with "Can't use this folder". `Android/data`, `Android/obb` and a provider that refuses writes were not run on a device.

### `file-dialogs-mobile-read-only-pick-restores-read-only` — a token from `pick_folder()` restores read-only on Android and iOS

**Observed**: on Android and iOS a token from `pick_folder()` restores a read-only grant, on which `write_file` answers `NotWritable`. Android persists write access as a permission per folder, not per grant: while the app holds it for a folder already picked for writing, a later `pick_folder()` of that folder, and a token from it, are writable too, and releasing any grant on the folder ends write access for all of them. On iOS the writable mark is part of the token, so a token from `pick_folder()` stays read-only. Desktop grants are plain paths, writable whichever call made them. On iOS this is shown by the token unit tests run on the Simulator, not by a device run.

**Applies to**: Android and iOS; apps that stored a `pick_folder()` token and later want to write.

**Workaround**: pick the folder again with `pick_folder_for_writing()` and persist the new grant's token.

**Why accepted**: a read pick asks for read access only; the plugin does not take write access the app did not ask for.

**Trigger for removal**: none planned; the contract is deliberate.

**Evidence**: (2026-12-24) `plugins/file-dialogs/src/folder.rs` (`FolderGrant::is_writable`), `android.rs`, `ios_bookmark.rs`. On a OnePlus 9 (Android 15, API 35) and a Pixel 4 (Android 13, API 33) a later read-only pick of a folder picked for writing did not remove its write access. A write through a grant from the read-only pick of a different folder was not run (the system shows that grant as read-only). On an iPhone 13 mini (iOS 27.3) a write grant survived a relaunch and a later read-only pick of the same folder; a write through a read-only grant was not run.
