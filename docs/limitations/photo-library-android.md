# Limitations: Photo library: Android

Photo library behavior specific to Android.

### `photo-library-android-cancel-cannot-dismiss-picker` — cancelling a pick does not close the Android system picker

**Observed**: a `CancelToken` cancelled while the system picker is still open makes `pick` return `PhotoError::Cancelled` at once, but the picker UI stays up until the user closes it; Android has no API to dismiss it. Whatever the user then picks is discarded.

**Also**: right after a `Cancelled`, a new `pick` can briefly return `PhotoError::Busy` while the host copy thread stops (it checks between 64 KiB reads, and a read blocked on a slow provider delays that), and a re-pick made while the old system picker is still open opens a second one on top.

**Applies to**: Android; apps that cancel while the picker is showing.

**Workaround**: none; cancel after the picker has closed (during loading) removes the partial copies and needs no dismissal.

**Why accepted**: `ActivityResultContracts.PickVisualMedia` offers no dismissal call.

**Trigger for removal**: a platform dismissal API for the system picker.

**Evidence**: (2026-11-08) `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/FrustPhotoLibraryHost.kt` (*Cancel and progress*); Pixel 5 (Android 14) device gate.

### `photo-library-android-paging-cost` — each Android asset page counts and sorts the whole match

**Observed**: every `assets` (offset) page runs a `MediaStore` query that counts all matching rows and sorts them by a computed key (`DATE_TAKEN` when positive, else `DATE_ADDED`), and `albums` scans every row. API 29 pages by moving a cursor rather than by a query offset. `assets_after` (cursor paging) takes no count and no seek: each page is a keyset query that reads one row past its page, though it still sorts on the same key; offset paging still pays both. The cost grows with library size and has not been measured on very large libraries.

**Applies to**: Android; libraries with tens of thousands of items.

**Workaround**: page with `PhotoLibrary::assets_after` instead of `assets`, or request larger pages less often; load albums once.

**Why accepted**: acceptable for a first release on the devices tried; the sort key keeps the order identical to the reported timestamp.

**Trigger for removal**: a measurement on a very large library, and an indexed or cached path if it is slow.

**Evidence**: (2026-11-09) `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/MediaStoreBrowser.kt` (`SORT_ORDER`, the paged query); Pixel 5 (Android 14) device gate. API 29 paging leg owed.

### `photo-library-android-change-token-size` — the Android change token grows with the library and each call moves a full snapshot

**Observed**: an Android `ChangeToken` encodes the sorted id sets of the visible images and videos (delta-encoded varints), so it takes about 100 KB per 100,000 assets, and about 200 KB when the ids are very sparse (gaps up to 16,384). Each `changes_since` call also reads every visible row's id, kind and two generations through JNI, about 2.8 MB for a 100,000-asset library, once per call and never kept. Cost and token size grow with library size.

**Applies to**: Android; libraries with tens of thousands of items or more, and an app that persists the token or calls `changes_since` often.

**Workaround**: call `changes_since` off the UI thread in answer to `on_library_changed` rather than on a timer, and store the token in a file or database rather than a preference. The plugin does not coalesce wakes, so the app should coalesce a burst of them into one `changes_since` call; the cost of a call on a large library has not been measured on a device.

**Why accepted**: the id set is how rows that became visible without being added (a published pending item, a restored item, a widened selection) are reported as inserted, and how deletions are found without `MediaStore.DeletedFiles`.

**Trigger for removal**: a device measurement on a large library, and a cheaper snapshot if it is slow.

**Evidence**: (2026-11-11) `plugins/photo-library/src/android_changes.rs` (*The token*; the size is from its host test and arithmetic); `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/MediaStoreChanges.kt`. Code and headless tests. Device (2026-11-11), Pixel 5 (Android 14): the saved token was 73 bytes at 13 assets and 217 bytes at 156 assets. A large library has not been measured, for size or for the per-call snapshot cost.

### `photo-library-android-location-redacted` — stored location survives only some pick and export routes (Android, measured against iOS)

**Observed**: whether an image's stored GPS location survives depends on the route, measured on a Pixel 5 (Android 14) with a camera photo and on an iPhone SE 2nd gen (iOS 26.7.1):

| Route | Location |
|---|---|
| Android browse + `export_original`, Media location granted | kept, byte-identical to the camera file |
| Android browse + `export_original`, Media location not granted | latitude, longitude and GPS date zeroed in place, same file size |
| Android Photo Picker (`pick`), even with Media location granted | latitude, longitude and GPS date zeroed |
| iOS `PHPicker` (`pick`), default options | kept |
| Android `scan_folder` / `FolderEntry` read through a Storage Access Framework tree | not measured |

Media location has no user-facing switch on Android 14: it is granted along with Photos.

**Applies to**: Android apps that need stored location from a pick, or from an export without Media location. iOS `PHPicker` keeps location with default options and is listed only for contrast.

**Workaround**: browse and export (`library`), with `permissions`' `media-location` feature requested and granted; that is the route known to keep location. GPS through a folder-grant read on Android has not been measured, so do not rely on it. An app can tell its user that picked photos lose their location on Android and that the library route keeps it.

**Why accepted**: Android redacts the location of Photo Picker items and of items opened without `ACCESS_MEDIA_LOCATION`; the export host falls back to the plain URI instead of failing when redaction is refused.

**Trigger for removal**: the Photo Picker stops redacting location, or the plugin gains a location-preserving pick.

**Evidence**: (2026-11-09) Pixel 5 (Android 14) and iPhone SE 2nd gen (iOS 26.7.1) device gates; `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/FrustPhotoLibraryHost.kt` (*Exports and saves*). A manual denied test needs `adb shell pm revoke <app> android.permission.ACCESS_MEDIA_LOCATION`.

### `photo-library-android-no-rendition-split` — Android export ignores the version and network options

**Observed**: on Android `AssetVersion::Current` and `ExportOptions::allow_network` are ignored: `MediaStore` has no edited-rendition split and its files are local. Original and Current give identical bytes, and an export never fails with `NetworkRequired`.

**Applies to**: Android apps that expect an edited rendition or a cloud-download refusal.

**Workaround**: none; branch on the platform when the distinction matters.

**Why accepted**: `MediaStore` exposes one file per row.

**Trigger for removal**: a platform API for edited renditions on Android.

**Evidence**: (2026-11-09) `plugins/photo-library/src/android_originals.rs` (module docs); Pixel 5 (Android 14) device gate. A DNG export on an iPhone SE 2nd gen (iOS 26.7.1) produced a real DNG 1.4, size-identical to the source. (2026-12-13) An iPhone 13 mini (iOS 27.2.1) exported a DNG, a ProRAW DNG and the RAW half of a RAW+JPEG pair byte-identical to their sources; on a Pixel 5 (Android 14) a DNG row (`image/x-adobe-dng`, image media type) exported with the source's size, GPS fields zeroed without Media location and byte-identical with it granted.

### `photo-library-android-save-no-deadline` — one stuck Android save blocks later saves and its caller

**Observed**: saves run one at a time on a single executor and the Rust wait has no deadline, because the host answers every request exactly once. `SaveRequest::cancel` ends a save until the system publishes the item: a running save stops at the next chunk and removes its unfinished entry, a queued one ends at once, and a cancel that comes after publishing returns the save's own result and leaves the item. What remains is that there is no deadline and a write hung inside the provider is not interrupted: that save, the thread that called `save` and the saves queued behind it wait until the provider returns.

**Applies to**: Android; apps that save large videos or save while storage is stalled.

**Workaround**: give a long save a `SaveRequest::cancel` token, call `save` from a task the UI can abandon, and do not queue saves behind a large one.

**Why accepted**: a `MediaStore` row cannot be half-published safely, and a deadline would have to abandon a write the provider may still complete.

**Trigger for removal**: a deadline for `save`, or a way to interrupt a write blocked in the provider.

**Evidence**: (2026-11-09) `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/MediaStoreWriter.kt`; `plugins/photo-library/src/android_originals.rs` (module docs). (2026-12-24) OnePlus 9 (Android 15, API 35) and Pixel 4 (Android 13, API 33): a 200 MB save cancelled during the copy reported `Cancelled` and left no item; a cancel after the system had published the item returned the save's own result and the item stayed. A write hung inside a provider was not run.

### `photo-library-android-serial-exports` — Android exports run one at a time

**Observed**: all Android exports share one executor, so a slow export (a large video) holds the exports queued behind it. A cancelled queued export is answered at once without opening anything.

**Applies to**: Android; apps that export several assets in parallel.

**Workaround**: export the small assets first, or cancel the slow one.

**Why accepted**: one worker bounds memory and provider load; no measured need for more.

**Trigger for removal**: a measured case that needs parallel exports.

**Evidence**: (2026-11-09) `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/FrustPhotoLibraryHost.kt` (`exportExecutor`).

### `photo-library-android-heif-device-optional` — Android HEIF decoding depends on the device

**Observed**: the Android arm decodes through `ImageDecoder`. A format with no installed decoder returns `PhotoError::Unsupported`, and HEIF additionally needs an HEVC decoder in `MediaCodecList`. HEIF decoding is optional on a device, so the same HEIC file can decode on one phone and answer `Unsupported` on another.

**Applies to**: Android devices without a HEIF or HEVC decoder; apps decoding HEIC from iOS libraries.

**Workaround**: treat `Unsupported` as "show a placeholder or send the file as is".

**Why accepted**: the platform decides which codecs exist, and the plugin bundles none.

**Trigger for removal**: a bundled HEIF decoder, or a minimum Android version that guarantees one.

**Evidence**: (2026-11-11) `plugins/photo-library/src/android_decode.rs` (*Errors*); `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/ImageDecodeHost.kt` (*Missing decoders*). No Android device has run this feature yet.

### `photo-library-android-metadata-not-cancellable` — an Android `asset_metadata` cancel does not interrupt the `ExifInterface` read

**Observed**: the cancel token is checked before the Kotlin host call and once after it, not during. `AssetMetadataHost.read` opens the stream and runs `ExifInterface` to the end, so a slow provider stream is read in full; if the token was cancelled meanwhile, the result is discarded and the call returns `PhotoError::Cancelled`.

**Applies to**: Android; apps that cancel metadata reads as views go away while the provider is slow (for example a cloud-backed `MediaStore` item).

**Workaround**: none needed for correctness; the wasted work is bounded by one metadata read per such cancel, and the caller's thread is held until it ends.

**Why accepted**: `ExifInterface` over a stream exposes no interruption point, and the result is correct either way.

**Evidence**: (2026-11-11) `plugins/photo-library/src/android_metadata.rs` (`asset_metadata`); `plugins/photo-library/src/android.rs` (`asset_metadata` arm); `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/AssetMetadataHost.kt` (`read`). Code paths only; not run on a device.

### `photo-library-android-asset-fields` — `is_favorite` is unknown below API 30 and `burst_id` is never set on Android

**Observed**: `Asset::is_favorite` is `None` below Android API 30, where `MediaStore` has no favourite column, and `Asset::burst_id` is always `None` on Android, which has no burst identifier. iOS fills both.

**Applies to**: Android; apps that group bursts or show a favourites filter.

**Workaround**: treat `None` as unknown, never as false; group bursts on iOS only.

**Why accepted**: the platform does not report either value.

**Trigger for removal**: a `MediaStore` burst identifier, or dropping API 29 support.

**Evidence**: (2026-11-11) `plugins/photo-library/src/android_library.rs` (`assets_from`); `plugins/photo-library/src/library.rs` (`favorite_from_code`); `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/MediaStoreBrowser.kt` (`FAVORITE_UNKNOWN`). Not run on a device.

### `photo-library-android-thumbnail-early-cancel` — an Android thumbnail cancel that lands before the host starts the load does not stop it

**Observed**: `thumbnail_shared` cancels an Android load through a `CancellationSignal` the Kotlin host registers under the request id. A cancel that arrives before the host has registered the signal finds nothing to fire, so that one load runs to its end and its pixels are dropped. The call still returns `PhotoError::Cancelled` (the token is checked on both sides of the host call), and nothing is cached. A cancel during the load stops it only where `MediaStore` honours the signal.

**Applies to**: Android; apps that cancel thumbnail loads as cells leave the screen, in a fast fling.

**Workaround**: none needed for correctness; the wasted work is bounded by one thumbnail per such cancel.

**Why accepted**: the signal exists only once the host call is under way, and the result is correct either way.

**Evidence**: (2026-11-11) `plugins/photo-library/src/android_library.rs` (module docs, `thumbnail`, `cancel_thumbnail`); `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/MediaStoreBrowser.kt` (`cancelThumbnail`). Not run on a device.
