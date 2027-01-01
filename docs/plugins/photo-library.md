# Photo Library: Pick, Browse, Export, Save and Decode

The photo and video picker, the feature-gated browsing, export, save and decode tiers, and the
auxiliary-image read.

Owning crates: `frust-photo-library`

Read when: changing the picker, `scan_folder`, the `library`, `save` or `decode` features, the
auxiliary-image read, or their platform arms.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `plugins/photo-library` | Photo and video picker: blocking `PhotoLibrary::pick(&PickOptions)` (filter, limit, `on_progress` loading reports, a `CancelToken`) returning `PickedItem`s, plus `clear_pick_cache`. Android: the Photo Picker through a Kotlin host in the plugin's own Gradle module; iOS: `PHPickerViewController` (no permission, no plist string in the base). `scan_folder(&FolderGrant, &FolderScan)` pages the images and videos of a folder the user granted through `frust-file-dialogs`, newest first, on desktop, Android and iOS (absent on wasm). Mobile picks are eagerly copied into an app-private cache (`is_copy`), one pick at a time (`Busy`), refused on the UI thread; cancel returns `Cancelled` and removes the partial copies. Desktop goes through `frust-file-dialogs` and returns the originals. The optional `library` cargo feature (a code gate; the registry feature adds the same `READ_MEDIA_*`, `NSPhotoLibraryUsageDescription` and `Photos` link as `permissions`' `photos`, composing without duplicates, plus the `ImageIO` link `decode` also writes) adds browsing: `albums`, `assets` (newest-first pages of at most 500, `AssetQuery`) and `thumbnail` (native-sized straight-alpha RGBA8, `Fill` exactly the requested box and centre-cropped, `Fit` inside it), over PhotoKit on iOS and `MediaStore` on Android. `Asset` also carries modified time, favourite and burst id, and file name, content type, `size_bytes` and `raw` (a `RawResource`) under `AssetQuery::with_details` (`size_bytes` is the original's size: Android fills it, a size of zero or less reading as unknown; iOS and desktop return `None`, `photo-library-ios-no-size-bytes`); `asset_metadata` and `thumbnail_shared` are described under Data Flow. Thumbnails sit in a process-wide byte-budgeted Rust LRU (48 MiB default; `set_thumbnail_cache_budget`, `clear_thumbnail_cache`). The app requests access through `permissions`; browsing never asks. Limited access: iOS fetches return only the selected assets and `manage_limited_selection` presents the system sheet; Android proceeds on a `READ_MEDIA_VISUAL_USER_SELECTED` grant, and the Kotlin host writes `permissions`' asked-flag keys when it re-prompts. Browsing is read-only, blocking and refused on the mobile UI thread, takes no pick guard, and `manage_limited_selection` does (`Busy` while a pick runs). With `library` iOS picks carry `asset_id`. Desktop answers `Unsupported` for browsing (`photo-library-macos-desktop-folder-only`, `photo-library-thumbnail-cache-staleness` in [LIMITATIONS.md](../LIMITATIONS.md)). Under `library`, `export_original(&AssetId, &ExportOptions)` writes the asset's untouched bytes (no transcode, no metadata strip) into `<cache>/frust-photo-library/originals` (`clear_pick_cache` leaves it; no cleanup API, `photo-library-originals-no-cleanup`): `AssetVersion::{Original, Current}`, `resource(ExportResource::{Primary, Raw})` (`Raw` exports the RAW file unmodified, `NoRawResource` when there is none, a video included; `decode_asset` honours it), `allow_network` (`NetworkRequired`), a progress callback (ends at 1.0 only on success) and the `pick` `CancelToken`, which leaves no partial file. The optional `save` feature (a code gate; the registry feature repeats `permissions`' `photos-add` usage string and `Photos` link) adds `save(&SaveRequest)`, which rejects a bad file name, album or kind with `InvalidRequest` before any platform call. Both calls block, refuse the mobile UI thread and take neither the pick guard nor the Android pick slot, so they run while a pick does. `SaveRequest::cancel` (a `CancelToken`) ends a save until Android publishes the row or iOS submits the change to Photos (on an iPhone a 200 MB save finished before a cancel could take effect). iOS: export streams PhotoKit resource data to a hidden `.<name>.part` file and claims the final name by hard link only once complete, never replacing a file (`-2`, `-3`), needing read-write access (Limited counts); a bare save needs add-only or read-write, an album save read-write plus `NSPhotoLibraryUsageDescription` (add-only with an album is `PermissionDenied`; `photo-library-addonly-no-album`), and a Live Photo exports its still only (`photo-library-live-photo-still-only`). Android: export has its own executor and request map (`photo-library-android-serial-exports`), takes only `content://media/<external|external_primary>/<images|video>/media/<digits>` ids and ignores `Current` and `allow_network` (`photo-library-android-no-rendition-split`); save inserts through `MediaStore` with `IS_PENDING` into `Pictures/` or `Movies/<album or app label>/` on its own executor (`photo-library-android-save-no-deadline`), leaving an interrupted row to MediaStore's `DATE_EXPIRES`. Stored location survives iOS `PHPicker` and Android browse plus export with Media location granted, and is zeroed on the Photo Picker and on export without it (`photo-library-android-location-redacted`). The optional `decode` feature (a code gate; the registry feature also links `ImageIO` on iOS) adds `decode_file(&Path, &DecodeOptions)` and, with `library`, `decode_asset` (export, decode, delete the exported file): straight-alpha RGBA8 with the longest side capped at the required `max_dimension`, an `ImageColorSpace` (Display P3 for wide-gamut sources unless `srgb`) and optional `ExifData`; calls block, take a `CancelToken` checked between stages (the platform decode is not interruptible, `photo-library-decode-not-interruptible`) and answer `FeatureDisabled` without the feature. iOS and macOS share one ImageIO arm over a hand-declared `extern` block, since the workspace has no ImageIO bindings crate; it applies the EXIF orientation, and macOS runs on any thread where iOS refuses the main one (`UiThread`). Android decodes with `ImageDecoder` in a Kotlin host that reports the capped size first; Rust allocates the buffer and wraps it as a direct `ByteBuffer` so full-size pixels never cross JNI as a Java array, which makes peak memory the decoded bitmap plus the Rust buffer, and refuses the UI thread. Linux and Windows answer `Unsupported` (`photo-library-decode-unsupported-desktop`), as does an Android device without a decoder for the format (`photo-library-android-heif-device-optional`) |
| `plugins/photo-library/src/auxiliary.rs` | The public auxiliary-image types (`AuxiliaryImages`, `AuxiliaryImage`, `AuxiliaryKind`, `SemanticMatteKind`, `AuxiliaryFormat`, `SkippedAuxiliary`, `SkipReason`), the plane ceilings and their platform-independent checks; see *Auxiliary Images* |
| `plugins/photo-library/src/apple_auxiliary.rs` | The ImageIO auxiliary-data reader on iOS and macOS, over hand-declared CoreFoundation data and ImageIO symbols |

## Test Support and Picked Asset Ids

The `test-support` feature (off by default; enable it from `[dev-dependencies]` only, since feature
unification would otherwise compile it into the shipped app) adds `Asset::for_test(AssetId)`,
`Album::for_test(AlbumId)` and `AssetCursorPage::for_test(items)`, each with `with_*` setters
(`Asset::with_raw` takes a `RawResource::new(content_type, file_name)`), so an app's tests can build
the listing types. Defaults are neutral and arbitrary; the page is always the last (`next` is
`None`, since an `AssetCursor` has no public constructor).

`PickedItem.asset_id` is `Some` on iOS under `library`, and on Android for a local library item:
the Kotlin host reads the picker URI's row id, requires the media provider's local picker authority,
and confirms the `MediaStore` row by media type and byte size (the picker masks the display name, so
the name is compared only when the size is unknown). It is `None` for a cloud-only item, the
document-provider fallback, missing library access (the lookup requests no permission), a mismatch
and any failure, and always on desktop. It never fails the pick.

## Auxiliary Images

`PhotoLibrary::auxiliary_images(&AssetId, &MetadataOptions)` and
`PhotoLibrary::auxiliary_images_in_file(&Path, &MetadataOptions)` return the planes a photo file
carries beside its main image, as `AuxiliaryImages { images, skipped }`. The calls are in
`src/lib.rs`, with one arm per platform.

- **Result:** `images` holds the planes read; `skipped` lists the planes the file carries that could
  not be returned, each a `SkippedAuxiliary { kind, reason }`. Both lists empty means the file
  carries none of the kinds this crate reads. An empty `images` with a non-empty `skipped` means
  planes were present and are not returned.
- **Reasons:** `SkipReason::UnsupportedFormat` (a sample layout this crate does not return),
  `Malformed` (the plane cannot be read as described: its description or its samples are missing,
  or they do not agree with each other) and `TooLarge` (over `MAX_PLANE_BYTES`, or would take the
  call past `MAX_TOTAL_PLANE_BYTES`). Each skip is also logged.
- **Ceilings:** `MAX_PLANE_BYTES` is 128 MiB of samples (`bytes_per_row * height`) for one plane;
  `MAX_TOTAL_PLANE_BYTES` is 256 MiB for all returned `images` of one call, and planes after a
  refused one are still returned when they fit. They bound what this crate copies and returns, not
  what the platform uses to decode the file: ImageIO has already decoded a plane into its own
  memory, at its full size, before the size can be checked. The metadata text is not counted
  ([`photo-library-auxiliary-decode-memory-unbounded`](../limitations/photo-library.md)).

- **Kinds:** `AuxiliaryKind` is `Disparity`, `Depth`, `PortraitMatte` or
  `SemanticMatte(SemanticMatteKind)`, where the matte is `Hair`, `Skin`, `Teeth`, `Glasses` or
  `Sky`.
- **Fields:** `kind`, `width`, `height`, `bytes_per_row`, `format`, `data`, `orientation` and
  `metadata_xmp` (the plane's metadata as XMP text, when there is any).
- **Format:** `AuxiliaryFormat` is `Uint8`, `Float16` or `Float32`, one channel per sample,
  multi-byte samples little-endian. A plane in another layout is reported as skipped.
- **As stored:** a plane has its stored size, rows may be padded (`data` is `bytes_per_row * height`
  bytes), and it is in the main image's unrotated orientation; `orientation` is the main image's
  EXIF value. Nothing is rendered, upsampled, rotated, converted or estimated.
- **Asset call:** iOS only, under `library` (`FeatureDisabled` without it). It reads the original,
  never the edited rendition, with the errors, UI-thread refusal, cancel, `allow_network`, deadline
  and 256 MiB ceiling of `asset_metadata`; a video gives both lists empty. Android, desktop and
  web return `Unsupported`.
- **File call:** iOS and macOS, with no feature and no photo access; of `MetadataOptions` only the
  cancel token applies. iOS refuses the main thread (`UiThread`), macOS reads on the calling thread,
  and a file over 256 MiB is `InvalidRequest`. Android, Linux, Windows and web return `Unsupported`.
  The registry's base plugin entry links `ImageIO` on iOS, and the `library` and `decode` options
  write the same link; an existing project re-applies the plugin (`frust plugin add photo-library`)
  to get it.
- **Android:** the original file `export_original` writes carries depth data as XMP plus appended
  images (Dynamic Depth, `GDepth`), which the app reads itself.

## Layer Dependencies

`photo-library` depends on `frust-paths`, on `frust-plugin` and `jni` on Android only, and on the
plugin `frust-file-dialogs`, gated off wasm (its picker on desktop, `scan_folder` on desktop,
Android and iOS). It has no crate edge to `permissions`: system pickers need no grant, and browsing
only shares its asked-flag key contract.
