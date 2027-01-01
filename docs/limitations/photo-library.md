# Limitations: Photo library: shared and iOS

Photo library behavior common to platforms or specific to iOS and desktop.

### `photo-library-picks-are-copies` — mobile picks are app-owned copies that grow until cleared

**Observed**: on Android and iOS every `PickedItem` is a copy in `<cache_dir>/frust-photo-library/picked` (`is_copy` is `true`), made eagerly during `pick`. The cache grows with every pick until `PhotoLibrary::clear_pick_cache()`, and a copy has no size bound because the user chose the file in the system picker. After a clear, earlier `PickedItem` paths are invalid. Desktop returns the user's original files (`is_copy` is `false`) and never copies.

**Applies to**: Android and iOS; apps that pick many or large items.

**Workaround**: call `clear_pick_cache()` when picks are no longer needed (it returns `Busy` during a pick).

**Why accepted**: the system pickers hand out transient access, so a path the app can read after the picker closes needs a copy.

**Trigger for removal**: a streaming or reference-based pick API that keeps no copy.

**Evidence**: (2026-11-08) `plugins/photo-library/src/pick_cache.rs`; `plugins/photo-library/src/lib.rs` (`clear_pick_cache`); device gates on iPhone 13 mini (iOS 27.2) and Pixel 5 (Android 14).

### `photo-library-picker-no-asset-id-without-library` — some picks carry no asset identifier

**Observed**: `PickedItem::asset_id` is `None` on desktop and on iOS built without the `library` feature (the iOS picker is then created without a photo library, which by design never returns asset identifiers). On Android it is `Some` only for a local library item: the Kotlin host matches the picker URI's row id in `MediaStore` and confirms it by media type and byte size, because the picker masks the display name. It stays `None` for a cloud-only item, a document-provider fallback, a picker URI whose provider is not the local picker, a row that fails the size check, and a device where the app lacks media read access (the lookup requests no permission).

**Applies to**: desktop, iOS without the `library` feature, and the Android cases above; apps that want to match a pick back to a library asset.

**Workaround**: on iOS enable `library` (picks then carry the identifier; resolving it through browsing needs Photos access). On Android request media read access through `permissions` before the pick, and treat `None` as "unknown", not "not in the library".

**Why accepted**: returning identifiers needs photo-library authorization on iOS, which this crate deliberately avoids so a pick needs no permission or usage string; on Android the picker exposes no identifier, so a match is recovered best-effort and never fails the pick.

**Trigger for removal**: desktop and every Android and iOS pick path return a library asset identifier where the item has one.

**Evidence**: (2026-11-08) `plugins/photo-library/src/apple.rs` (module docs, *No permission*); `plugins/photo-library/src/apple_picker.rs` (`initWithPhotoLibrary:` under `library`); `plugins/photo-library/platform/android/src/main/kotlin/dev/frust/photolibrary/MediaStoreBrowser.kt` (`libraryIdOfPicked`); `PickedItem::asset_id` in `plugins/photo-library/src/types.rs`.

### `photo-library-ios-export-wait` — on iOS `pick` returns only after the Photos service exports each original

**Observed**: after the picker closes, `pick` waits until the Photos service has exported every chosen original: seconds for a fresh camera photo, as long as the download for an iCloud-only original. On iOS 27.2 a just-taken photo took about 3 s and an iCloud-only video more than 15 s; screenshots and local videos were instant.

**Applies to**: iOS; picks of fresh or iCloud-only items.

**Workaround**: pass `PickOptions::on_progress` to show loading and a `CancelToken` to let the user abort.

**Why accepted**: the app needs a readable file, and the export is the only way the platform produces one.

**Trigger for removal**: none planned; the wait is the platform's export time.

**Evidence**: (2026-11-08) iPhone 13 mini (iOS 27.2) device gate; `plugins/photo-library/src/apple.rs`.

### `photo-library-heic-preview-needs-native-decode` — `frust::decode_image_async` cannot read a picked HEIC original

**Observed**: picked bytes are the untranscoded original, so an iPhone HEIC photo arrives as HEIC. `frust::decode_image_async` decodes PNG and JPEG only and fails on HEIC (and on WebP and GIF). With the `library` feature, native thumbnails show HEIC on both platforms (the Browse grid) and, on iOS, a pick that carries an asset id previews through one.

**Applies to**: apps that pass a picked file's bytes to `decode_image_async`, chiefly HEIC from iOS libraries.

**Workaround**: with the `decode` feature, `PhotoLibrary::decode_file` decodes the picked path natively into RGBA8 (HEIC on iOS, macOS and on Android devices with a HEIF decoder; see `photo-library-decode-unsupported-desktop` and `photo-library-android-heif-device-optional`), ready for `ImageSource::from_rgba8`; or preview through `PhotoLibrary::thumbnail`, send the file as is, or convert it outside frust.

**Why accepted**: `decode_image_async` is the facade's portable PNG/JPEG decoder and gains no native codecs; a transcoding pick would change the bytes the user chose.

**Trigger for removal**: `decode_image_async` reads HEIC.

**Evidence**: (2026-11-11) `plugins/photo-library/src/lib.rs` (`decode_file`); `examples/playground/src/pages/photos.rs` (the Picker preview, which falls back to `decode_file` when `decode_image_async` fails); `crates/frust/src/image_async.rs`. Earlier device gates on iPhone 13 mini and Pixel 5 covered the pre-`decode` behaviour only.

### `photo-library-macos-desktop-folder-only` — desktop and the browser have no photo library to browse

**Observed**: with the `library` feature, `albums`, `assets`, `thumbnail` and `manage_limited_selection` answer `PhotoError::Unsupported` on macOS, Linux and Windows (and web); only `pick` works there, through the native file dialog. macOS Photos is not read, even though the machine has a Photos library.

**Applies to**: macOS, Linux, Windows and the browser tier; apps that want an in-app grid of the user's photos.

**Workaround**: use `pick` (the file dialog) on desktop, or list a folder yourself.

**Why accepted**: browsing is a mobile feature of this release; a PhotoKit arm for macOS is separate work.

**Trigger for removal**: a macOS browsing arm ships.

**Evidence**: (2026-11-09) `plugins/photo-library/src/desktop.rs` and `unsupported.rs` (the `library` arms).

### `photo-library-limited-alert-plist-manual` — the iOS Limited-access alert key must be added by hand

**Observed**: iOS shows its own prompt to select more photos while access is Limited. Apps that run their own **Manage selection** UI turn it off with the boolean Info.plist key `PHPhotoLibraryPreventAutomaticLimitedAccessAlert`, but the registry's `PlistEntry` can only write a string value, so the `library` feature does not add it.

**Applies to**: iOS apps with the `library` feature that handle Limited access themselves.

**Workaround**: add `<key>PHPhotoLibraryPreventAutomaticLimitedAccessAlert</key><true/>` to the app's `Info.plist`.

**Why accepted**: the contribution model has no boolean iOS plist entry, and the system prompt is a safe default.

**Trigger for removal**: a boolean `PlistEntry` variant exists and the registry sets it.

**Evidence**: (2026-11-09) `crates/frust-drive/src/plugin/registry.rs` (`PHOTO_LIBRARY_LIBRARY`); `plugins/photo-library/src/apple_library.rs` (*Limited selection*).

### `photo-library-thumbnail-cache-staleness` — cached thumbnails can outlive access or the asset

**Observed**: `PhotoLibrary::thumbnail` serves a cache hit (48 MiB by default) before any platform call, so it skips the access check. The cache empties itself on `manage_limited_selection` success and on a miss answering `PermissionDenied`. A `Delta` from `PhotoLibrary::changes_since` evicts every size of every id it names (inserted, updated and deleted) and a `FullRescan` clears the cache. An app that never calls `changes_since` still keeps a stale entry for an edited or deleted asset until `clear_thumbnail_cache` or eviction, and a selection changed any other way (a `frust-permissions` request on Android while access is Limited) is not noticed either.

**Applies to**: apps showing thumbnails after the user changed photo access or edited photos outside the app, and that do not apply the change feed.

**Workaround**: call `changes_since` (wake it from `on_library_changed`) and keep its `next` token; or call `PhotoLibrary::clear_thumbnail_cache()` after your own permission request or on app resume, or set the budget to 0.

**Why accepted**: a hit costs no platform call, which keeps a scrolling grid cheap; the cache is evicted by the change feed only when the app asks for it, because the wake carries no data.

**Trigger for removal**: none for the access case; the asset case is handled for apps that call `changes_since`.

**Evidence**: (2026-11-09, revised 2026-11-11) `plugins/photo-library/src/lib.rs` (`thumbnail`, `cached_thumbnail`, `changes_since`); `plugins/photo-library/src/changes.rs` (`changes_since_with` and its tests); `plugins/photo-library/src/thumb_cache.rs`. The eviction is established from code and headless tests. On a Pixel 5 (Android 14) an edited photo's thumbnail showed the new picture after the delta reported it; the iOS refresh has not been run on a device.

### `photo-library-change-feed-full-rescan` — the change feed answers a full rescan where Photos or MediaStore keeps no history

**Observed**: `PhotoLibrary::changes_since` answers `LibraryChanges::FullRescan` (with a fresh `next` token) instead of a `Delta` on iOS 15 (Photos keeps a persistent change history from iOS 16; the token is a fixed placeholder), on Android API 29 (`MediaStore` keeps no generations), when the token expired (iOS) or the change details are unavailable, when the `MediaStore` volume version differs from the token's or the generation is below it (Android), and when the token bytes do not decode (another platform's, an older or newer format, empty or truncated). It is not an error; the app re-reads the library.

**Applies to**: iOS 15 and Android API 29 always; any app that stores a token across long gaps, a database rebuild or a device change.

**Workaround**: treat `FullRescan` as "re-list with `assets` or `assets_after`", store its `next`, and keep the rescan path as cheap as the first launch.

**Why accepted**: the platforms keep no older history to answer from; a full rescan is correct, only slower.

**Trigger for removal**: none; a floor raised to iOS 16 and API 30 would remove two of the cases.

**Evidence**: (2026-11-11) `plugins/photo-library/src/apple_changes.rs`, `plugins/photo-library/src/android_changes.rs` and `plugins/photo-library/src/changes.rs`. Code and headless tests. Device (2026-11-11): on a Pixel 5 (Android 14) a forged token answered a full rescan and a fresh token was stored. The iOS expired or forged token, iOS 15 and API 29 have not run on a device.

### `photo-library-ios-cursor-pins-snapshot` — an iOS paging cursor session sees one frozen snapshot

**Observed**: PhotoKit has no keyset fetch, so `PhotoLibrary::assets_after` on iOS pins one `PHFetchResult` snapshot for a cursor session, fetched by the first page (`cursor: None`). Inserts and deletes after that first page do not appear until a new session starts from `None`, and an asset deleted since can answer `NotFound` from `thumbnail`. Only the four most recently used sessions keep their snapshot; the cursor of an evicted session answers `PhotoError::InvalidRequest`. Assets that share a creation date keep PhotoKit's order within the snapshot.

**Applies to**: iOS apps that page with `assets_after`, especially several paging sessions at once (for example one per album) or a long-lived list.

**Workaround**: on `InvalidRequest` restart from `None`; combine paging with `changes_since` to pick up later changes; start a new session on `FullRescan`.

**Why accepted**: a position inside a snapshot is the only stable paging PhotoKit allows, and the bound on sessions keeps the held fetch results from growing.

**Trigger for removal**: PhotoKit offering a stable secondary sort or keyset fetch.

**Evidence**: (2026-11-11) `plugins/photo-library/src/apple_library.rs` (*Cursor paging*, `Snapshot`); `plugins/photo-library/src/library.rs` (`SnapshotStore`, `SNAPSHOT_SESSIONS`). Code and headless tests (the store). Device (2026-11-11): an iPhone 13 mini (iOS 27.2) paged 6,155 assets in pages of 60, equal to the library's Recents count, with Load more disabled at the end. A session with an item added part-way has not run on iOS.

### `photo-library-live-photo-still-only` — exporting a Live Photo returns its still, not the paired video

**Observed**: `export_original` on an iOS Live Photo writes the still image resource only; the paired video resource is never selected, so the exported file is a plain photo with no motion.

**Applies to**: iOS apps exporting Live Photos.

**Workaround**: none in the plugin; the paired video is not reachable through it.

**Why accepted**: one call returns one file, and an `ExportedOriginal` has no slot for a second resource.

**Trigger for removal**: an export result that carries more than one resource.

**Evidence**: (2026-11-09) `plugins/photo-library/src/apple_originals.rs` (*Choosing the resource*).

### `photo-library-addonly-no-album` — an iOS save into an album needs read-write access

**Observed**: `save` with `SaveRequest::album` returns `PhotoError::PermissionDenied` under add-only access, because add-only access cannot read or change albums. An album save needs read-write access and `NSPhotoLibraryUsageDescription` (the `library` registry feature writes it); a missing key returns `MissingUsageDescription`. Limited access allows an album save, but the fetch sees only what the user shared, so an existing album of that name may not be found and a new one is created. A bare save needs add-only or read-write access.

**Applies to**: iOS; apps that file saves into an album while holding only add-only access. Android has no such split.

**Workaround**: request read-write access (`permissions` `photos`) and add the `library` feature when saving into an album, or save without an album. iOS Settings lists *Add Photos Only* for an app only if its first Photos request was add-only.

**Why accepted**: the platform offers no album write under add-only authorization.

**Trigger for removal**: iOS lets add-only access change albums.

**Evidence**: (2026-11-09) `plugins/photo-library/src/apple_originals.rs` (*Save*); iPhone SE 2nd gen (iOS 26.7.1) device gate.

### `photo-library-originals-no-cleanup` — exported originals accumulate until the app removes them

**Observed**: `export_original` writes into `<cache_dir>/frust-photo-library/originals` by default. `clear_pick_cache` does not touch it and the plugin has no cleanup API, so exports grow the directory until the app deletes them. A process kill during an export can also leave a hidden staging file in the destination: `.<name>.part` on iOS, `.export-<id>` on Android. An Android save interrupted before publishing leaves a pending `MediaStore` row that MediaStore removes after its `DATE_EXPIRES`; the plugin runs no sweep.

**Applies to**: apps exporting many or large originals.

**Workaround**: delete exported files (and stale `.part` and `.export-` files) in the destination yourself, or pass a `dest_dir` you manage.

**Why accepted**: the app decides how long an exported file must live, and a sweep could delete files it did not create.

**Trigger for removal**: a cleanup API for exported originals.

**Evidence**: (2026-11-09) `plugins/photo-library/src/originals.rs` (`ExportOptions::dest_dir`); `plugins/photo-library/src/apple_originals.rs` (*Cancel and cleanup*).

### `photo-library-decode-unsupported-desktop` — native image decode answers `Unsupported` on Linux and Windows

**Observed**: with the `decode` feature, `PhotoLibrary::decode_file` and `decode_asset` return `PhotoError::Unsupported` on Linux, Windows and web; only iOS, macOS and Android decode. The `decode_asset` call also needs the `library` feature, and its export step answers `Unsupported` on desktop.

**Applies to**: Linux, Windows and the browser tier; apps that decode HEIC or other non-PNG/JPEG picks natively.

**Workaround**: on those targets decode PNG and JPEG with `frust::decode_image_async`, or convert the file outside frust.

**Why accepted**: decode is a mobile-first feature and the plugin carries no desktop codec; each arm wraps a system decoder.

**Trigger for removal**: a Linux or Windows decode arm ships.

**Evidence**: (2026-11-11) `plugins/photo-library/src/desktop.rs` and `unsupported.rs` (the `decode_file` arms). Not run on Linux or Windows.

### `photo-library-decode-not-interruptible` — a started decode cannot be cancelled mid-flight

**Observed**: a `CancelToken` on `DecodeOptions` is checked before the call and between stages, but the platform decode itself cannot be interrupted. On iOS and macOS a cancel that lands during the ImageIO decode takes effect when it returns. On Android the token reaches the host, which checks between the decode and the pixel copy, so the call still waits for the running `ImageDecoder` decode.

**Applies to**: apps that cancel a decode of a large image (for example when the user scrolls away).

**Workaround**: cap the work with `DecodeOptions::max_dimension`, and drop the result when the request is stale.

**Why accepted**: neither ImageIO nor `ImageDecoder` offers an abort for a decode in progress.

**Trigger for removal**: a platform decode API with an abort.

**Evidence**: (2026-11-11) `plugins/photo-library/src/apple_decode.rs` (*Cancel*); `plugins/photo-library/src/android_decode.rs` (*Cancel*).

### `photo-library-apple-decode-truncated-pixels` — on iOS and macOS a file cut inside its pixel data decodes with the missing part blank

**Observed**: ImageIO reports a file whose pixel data stops early as a complete source, so `decode_file` returns an image with the missing part left blank instead of an error. Only a file cut inside its headers, or one with no image, is `PhotoError::Platform`. The behaviour is documented for JPEG, PNG and HEIC in the decoder's module docs.

**Applies to**: iOS and macOS; apps that decode partly downloaded or damaged files.

**Workaround**: check the file's length or checksum against its source before decoding.

**Why accepted**: telling a short file apart from a complete one needs a per-format container check that the plugin does not do.

**Trigger for removal**: a container-length check in the Apple arm.

**Evidence**: (2026-11-11) `plugins/photo-library/src/apple_decode.rs` (module docs, *Errors*); `plugins/photo-library/src/lib.rs` (`decode_file` rustdoc).

### `photo-library-no-local-availability` — an asset row does not say whether its original is on the device

**Observed**: `Asset` has no cloud or locally-available field, on either platform. An iCloud-only original on iOS looks like any other row; it surfaces as `PhotoError::NetworkRequired` only when `asset_metadata`, `export_original` or `decode_asset` is asked to read it with `allow_network` off.

**Applies to**: iOS; apps that want to badge or skip cloud-only photos before the user opens them.

**Workaround**: treat `NetworkRequired` as the answer and show the asset as not downloaded.

**Why accepted**: PhotoKit offers no per-asset flag for this without a resource lookup per row, the cost `AssetQuery::with_details` documents for iOS pages.

**Trigger for removal**: a cheap per-row availability signal from Photos.

**Evidence**: (2026-11-11) `plugins/photo-library/src/library.rs` (`Asset`); `plugins/photo-library/src/apple_metadata.rs` (*Network*); `plugins/photo-library/src/apple_library.rs` (`asset_of`). Not run on a device.

### `photo-library-ios-metadata-reads-original` — on iOS `asset_metadata` reads the whole local original

**Observed**: Photos has no call that returns an asset's EXIF from its header alone, so `asset_metadata` reads the original photo resource in full into one in-memory buffer (never to a file) and ImageIO reads that buffer in place, with no second copy. Peak memory is that one buffer plus growth slack (its capacity is at most twice the bytes received while it grows). Cost grows with the original's size, and an iCloud-only original is downloaded when `MetadataOptions::allow_network` is set. A read that receives neither data nor its completion for the inactivity interval (`INACTIVITY_TIMEOUT`, 30 s) is cancelled and returns a `PhotoError::Platform` timeout, with or without a cancel token; each chunk restarts the interval. An original above `MAX_FILE_BYTES` (256 MiB) is refused with `PhotoError::InvalidRequest`. A cancel through the token stops the transfer sooner.

**Applies to**: iOS; apps that read metadata for many assets, or for very large originals, in a row.

**Workaround**: read metadata for the asset the user opened rather than for a whole page, one original at a time, keep `allow_network` off unless the user asked, and cancel through `MetadataOptions::cancel` when the view goes away.

**Why accepted**: no header-only path exists in Photos or ImageIO for a library asset; Android reads through an opened stream with `ExifInterface`. The ceiling and deadline bound the cost; iOS can still end the app under memory pressure while a large buffer is held.

**Trigger for removal**: a Photos API that returns EXIF without the full resource.

**Evidence**: (2026-11-11) `plugins/photo-library/src/apple_metadata.rs` (*Byte ceiling and memory*, *Inactivity deadline and cancel*, `INACTIVITY_TIMEOUT`, `MAX_FILE_BYTES`); `plugins/photo-library/src/apple_auxiliary.rs` (defines `MAX_FILE_BYTES`); `plugins/photo-library/src/apple_decode.rs` (`exif_from_data`); `plugins/photo-library/src/lib.rs` (`asset_metadata` rustdoc). Memory and time not measured on a device.

### `photo-library-ios-no-size-bytes` — `Asset::size_bytes` is `None` on iOS

**Observed**: `AssetQuery::with_details()` fills `Asset::size_bytes` on Android from `MediaStore`; on iOS it stays `None`, as it does on desktop. A size of zero or less from the platform also reads as `None`.

**Applies to**: apps that show or budget by an asset's original size on iOS.

**Workaround**: export the original (`export_original`) and read the file's length, or treat `None` as unknown.

**Why accepted**: PhotoKit exposes no documented accessor for an asset resource's file size, so iOS reports no figure rather than one read from an undocumented key.

**Trigger for removal**: Apple documents a size accessor for `PHAssetResource`.

**Evidence**: `plugins/photo-library/src/apple_library.rs` (the detail row builder), `plugins/photo-library/README.md`.

### `photo-library-raw-detection-scope` — `Asset::raw` covers eight RAW formats, and on Android only a row that is itself a RAW file

**Observed**: RAW detection on both phones covers the eight formats in `media_types.rs`: DNG, CR2, CR3, NEF, ARW, RAF, ORF and RW2. A RAW file of another format (for example PEF or SRW) gives `raw: None` and no RAW export. On iOS `Asset::raw` is the first photo resource of the asset whose type identifier is one of those eight, so a RAW+JPEG pair that Photos shows as one item reports its RAW file while the item stays a JPEG. On Android `Asset::raw` is set only when the `MediaStore` row is itself a RAW file, judged by its MIME type or, because the type `MediaStore` gives RAW files is not documented, by the file extension of its display name. The plugin does not pair a JPEG row with a RAW row, so a RAW+JPEG capture that lands as two rows lists as two assets: the JPEG row has `raw: None` and `ExportResource::Raw` on it returns `PhotoError::NoRawResource`.

**Applies to**: apps that offer a RAW export, or a RAW badge, on both phones.

**Workaround**: on Android, list both rows and match a pair by file name and time; export the RAW row with `ExportResource::Primary` or `ExportResource::Raw`. For another RAW format, classify by `Asset::file_name` and export the primary file.

**Why accepted**: the eight formats are the ones the plugin's type tables map, and a guessed pairing across `MediaStore` rows would attach the wrong file to a photo.

**Trigger for removal**: the plugin pairing a RAW row with its JPEG on Android and covering more RAW formats.

**Evidence**: (2026-12-13) `plugins/photo-library/src/media_types.rs` (`RAW_MIMES`); `plugins/photo-library/src/android_library.rs` (`raw_resource`); `plugins/photo-library/src/android_originals.rs` (`ensure_raw_row`); `plugins/photo-library/src/apple_originals.rs` (RAW resource choice). iOS: an iPhone 13 mini (iOS 27.2.1) ran a DNG on its own, an Apple ProRAW DNG and a RAW+JPEG pair; each was one grid item and every exported file was byte-identical to its source. Android: a Pixel 5 (Android 14) ran two DNGs and a JPEG plus DNG pair pushed with `adb push`; MediaStore gave the DNGs `image/x-adobe-dng`, the pair listed as two assets with `raw` only on the DNG row, and `ExportResource::Raw` on the JPEG row answered `NoRawResource`. Detection by file extension and formats other than DNG are from the code only.

### `photo-library-auxiliary-images-apple-only` — depth, disparity and matte planes are read on Apple platforms only

**Observed**: `PhotoLibrary::auxiliary_images` answers on iOS only and `auxiliary_images_in_file` on iOS and macOS; Android, Linux, Windows and web return `PhotoError::Unsupported`. What has been read on a device is one iPhone only, an iPhone 13 mini (iOS 27.2): Portrait captures returned a `Disparity` plane (640x480 or 768x576, 16-bit float); with a person in front of the front camera, a `PortraitMatte` and `Hair`, `Skin`, `Teeth` and `Glasses` mattes (1544x1158, 8-bit, row padded); ordinary photos returned none; planes reported `orientation` 6. Not checked: an edited Portrait photo, a `Depth` plane from a real capture, the values in a plane, and any other iPhone.

**Applies to**: apps that read depth, disparity or mattes from photos.

**Workaround**: on Android, export the original (`export_original`) and read the Dynamic Depth or `GDepth` data from its XMP and appended images in the app. Treat an empty `images` with an empty `skipped`, or a missing kind, as normal.

**Why accepted**: ImageIO reads these planes on Apple platforms; the plugin has no reader for the Android formats, and it renders and estimates nothing.

**Trigger for removal**: an Android reader in the plugin, and device checks of the cases listed as not checked.

**Evidence**: `plugins/photo-library/src/apple_auxiliary.rs`; `plugins/photo-library/src/android.rs`, `desktop.rs` and `unsupported.rs` (`auxiliary_images_in_file`); iPhone 13 mini (iOS 27.2) readout through temporary scratch code in the playground.

### `photo-library-auxiliary-decode-memory-unbounded` — ImageIO's own decode of an auxiliary plane is not bounded by the plugin

**Observed**: `MAX_PLANE_BYTES` (128 MiB) and `MAX_TOTAL_PLANE_BYTES` (256 MiB) bound what `auxiliary_images` and `auxiliary_images_in_file` copy and return. ImageIO has already decoded a plane into its own memory, at its full size, before the size can be checked. Measured on macOS 27.3 with a 4096x4096 `Float32` depth plane (64 MiB): the process footprint was about 3 MiB before and about 213 MiB (HEIC) or 196 MiB (JPEG) with the info dictionary held, and it did not drop after release. Allocator caching was not told apart from ImageIO retention.

**Applies to**: iOS and macOS; apps that read auxiliary planes from files they did not make.

**Workaround**: none inside the plugin.

**Why accepted**: ImageIO hands a plane over already decoded, so the plugin can check its size only afterwards.

**Trigger for removal**: a way to bound or learn a plane's decoded size before ImageIO decodes it.

**Evidence**: `plugins/photo-library/src/apple_auxiliary.rs` (module doc, *Memory*); `plugins/photo-library/src/auxiliary.rs` (`MAX_PLANE_BYTES`).
