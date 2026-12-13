# Photo Library Browsing: Details, Thumbnails and the Change Feed

The `library` tier's blocking reads, shared thumbnails, change feed, cursor paging and cloud
identifiers.

Owning crates: `frust-photo-library`

Read when: changing `asset_metadata`, `thumbnail_shared`, `changes_since`, `assets_after` or the
thumbnail cache.

## Data Flow

- `photo-library`'s `library` tier adds three reads, all blocking and refused on the mobile UI
  thread. `AssetQuery::with_details` fills file name, content type, `size_bytes` and `raw`: Android
  reads them in the page's own `MediaStore` query (the Kotlin result class gained the size field, so
  the crate and the Android artifact ship at one version), iOS makes one `assetResourcesForAsset:`
  lookup per row, so a details page costs more there. `Asset::raw` is a `RawResource`
  (`content_type`, `file_name`) and is `None` without details. iOS sets it from the first photo
  resource whose type identifier is one of the eight RAW formats of `media_types.rs`; Android sets
  it when the row itself is a RAW file, by MIME type or file extension, and pairs no JPEG with a RAW
  (`photo-library-raw-detection-scope`). `asset_metadata(&AssetId, &MetadataOptions)` needs only
  `library`, which is why that registry feature links `ImageIO` on iOS; it feeds the one EXIF read
  the decoder uses (the ImageIO property reader on Apple, `ImageDecodeHost.withExif` on Android), so
  `decode_file` and `asset_metadata` fill `ExifData` identically. iOS has no header-only Photos
  read, so it pulls the whole local original into one buffer that ImageIO reads in place (an
  iCloud-only one is `NetworkRequired` unless `allow_network`; 30 s without data times out, over 256
  MiB is `InvalidRequest`); Android opens the content URI as `export_original` does.
  `thumbnail_shared(&AssetId, &ThumbnailRequest, &CancelToken)` shares the process-wide LRU with
  `thumbnail` and returns an `Arc<Thumbnail>`, so a hit shares the cached allocation (building an
  `ImageSource` from the pixels still copies them once); a cancelled miss is never cached. Cancel is
  per platform: iOS calls `cancelImageRequest:` and wakes the waiter at once; Android's hook calls
  the Kotlin `cancelThumbnail(requestId)`, which fires the `CancellationSignal` the host holds for
  that load (a cancel landing before the host registers it lets that load finish, and the call still
  returns `Cancelled`). A consumer keeps one `ImageSource` per asset, since each one built from
  pixels is a new engine image. `assets_by_id(&[AssetId], details)` fetches rows by id, one entry
  per id in order and `None` for a missing id (Android and iOS; desktop `Unsupported`), so a
  change-feed `Delta` needs no re-listing; `Asset::mime_type()` gives a MIME type on both phones.

- `photo-library`'s `library` tier also carries a change feed, cursor paging and a cloud-identifier
  mapping. Token flow: the app persists the `ChangeToken` bytes (`current_change_token` on first
  run), calls `changes_since(&token)`, applies the `Delta` (inserted, updated, deleted ids) or
  re-reads the library on `FullRescan`, and stores the answer's `next`. The Rust registry behind
  `on_library_changed` is platform-independent; each platform arm supplies a start/stop hook for one
  process-wide native observer (a `PHPhotoLibraryChangeObserver` on iOS, a `ContentObserver` on
  Android) that runs while any `ChangeSubscription` lives. Its callback is wake-only: no data, any
  thread, possibly coalesced or spurious, so the app answers it with `changes_since` off the UI
  thread. iOS archives a `PHPersistentChangeToken` (iOS 16+; a fixed placeholder token and an
  always-`FullRescan` answer on iOS 15) and merges the change batches into one delta, an id inserted
  then deleted appearing only as deleted. Android's token is the plugin's own versioned encoding of
  the `MediaStore` volume version, the generation (API 30+) and the sorted id sets; a row visible
  but missing from the id set counts as inserted, and an undecodable token or a changed volume
  version is a `FullRescan` (see `photo-library-change-feed-full-rescan`,
  `photo-library-android-change-token-size` in [LIMITATIONS.md](../LIMITATIONS.md)). A `Delta`
  evicts every id it names (inserted, updated and deleted) from the thumbnail LRU and a `FullRescan`
  clears it, inside `changes_since`. `assets_after(&AssetQuery, Option<&AssetCursor>)` pages without
  an offset or total: Android by keyset on the `assets` order (no count, no seek), iOS by position
  in one `PHFetchResult` snapshot per cursor session (four kept; an evicted session's cursor is
  `InvalidRequest`; `photo-library-ios-cursor-pins-snapshot`). An `AssetCursor` is in memory only
  and bound to its album, filter and platform. `cloud_identifiers(&[AssetId])` resolves a whole
  batch with one expensive blocking Photos call on iOS 15+ and is `Unsupported` elsewhere. An
  `AssetId` is local to one device and best-effort stable across launches, so an app may store it
  but cannot move it to another device or platform; a cloud identifier is the cross-device name.
