# Photo-Library and Network-Image Gates

Manual device gates for the photo picker, browsing, export, save, decode and the network image view.

Owning crates: `frust-photo-library`, `frust-network-image`

Read when: verifying a pick, a browse page, an export, a decode, an auxiliary-image read or the
image cache behaviour on a device.

## Network-image manual test (desktop + Android + iOS)

A device gate for `frust-network-image` (`plugins/network-image`), against the
playground's **Images** page (six `network_image` views over `picsum.photos`, a stats row, *Clear
caches*):

- **Cold load:** each tile shows its placeholder, then fades to the image; the stats row's memory
  and disk byte counts grow.
- **Airplane mode, caches cleared:** tiles settle on their error slot (a `retry_on_tap` tile retries
  on tap once the network returns).
- **Cold relaunch offline:** after one online pass, force-quit, go offline, relaunch — tiles load
  from the disk cache (disk hits, no error slots).
- **Local fixtures:** the *Use local fixtures* toggle serves the same tiles from an in-process
  loopback server (no internet needed), exercising the same fetch, cache and decode path.

## Photo-library manual test (Android + iOS + desktop)

A device gate for `frust-photo-library` (`plugins/photo-library`), against the
playground's **Photos** section (deep link `frustplay://section/photos`), Picker panel: filter and
limit selectors, *Pick*, *Share picked*, *Clear cache*, *Cancel*, a status line; plus the Browse and
Originals panels below.

- **Pick and list:** *Pick* opens the system picker (a file dialog on desktop); the chosen items
  list with kind, name and `is_copy` (true on mobile). No permission prompt appears on either mobile
  OS.
- **Preview:** the first image previews (PNG and JPEG decode). On iOS a pick carrying an asset id
  previews through the native thumbnail, HEIC included; a HEIC original without access, or on
  Android, shows a decode error.
- **Loading and cancel:** after the picker closes the status reads `Loading n of m (p%)` after
  `Waiting for the picker...`; *Cancel* during it reports `Cancelled`. Swipe the iOS sheet down or
  press the picker's own Cancel: an empty result, no error. On Android a cancel while the picker is
  still open reports `Cancelled` at once, yet the picker stays until closed.
- **iOS waits:** a just-taken photo or an iCloud-only original takes seconds before `pick` returns.
- **Share picked** hands the copies to the share sheet; **Clear cache** removes them.
- **Browse** (Browse panel, the `library` feature; request Photos read/write in the Permissions
  panel first, then *Refresh*): the access line reads Granted or Limited; the album selector
  lists *All* plus the device's albums; the grid shows thumbnails newest first (HEIC and video
  included), 60 per page with the loaded and total counts, and *Load more* appends the next page.
  Scrolling stays smooth while thumbnails fill in.
  - **Limited:** pick *Limit Access* (iOS) or *Select photos* (Android): only the selected assets
    list, and *Manage selection* opens the system selection UI; after it closes the grid shows the
    new set. It is refused while a pick is open (`Busy`); browsing itself works while a pick is
    open.
  - **Denied:** with access revoked in system settings, *Refresh* reads Denied and browsing answers
    `PermissionDenied`, not stale thumbnails.
  - **Not run:** API 29 paging, and a second API 31+ device.
- **Originals and save** (Originals panel, `library` + `save`; select an asset in the Browse grid,
  grant read/write first): *Export* writes the original into the app cache and the result line shows
  name, mime, size and first bytes; a version button picks Original or Current (Android gives the
  same bytes for both); *Cancel* mid-download ends with `Cancelled` and no file. *Save copy back*
  and *Save (no album)* file the exported copy into the library (the newest file of an earlier run
  counts, because iOS ends the app when its Photos access changes and add-only access cannot
  export). Check the saved copy in Photos or Files/Gallery.
  - **Location:** a camera photo with GPS exports byte-identical on iOS and on Android with Media
    location granted; on Android `adb shell pm revoke <app>
    android.permission.ACCESS_MEDIA_LOCATION` (the Android 14 settings have no switch) then export
    zeroes latitude, longitude and GPS date; a Photo Picker pick has them zeroed even when granted
    (`photo-library-android-location-redacted`).
  - **iOS access:** Settings lists *Add Photos Only* only for an app whose first Photos request was
    add-only; an album save with add-only access reads `PermissionDenied`.
  - Gate devices: iPhone SE 2nd gen (iOS 26.7.1), Pixel 5 (Android 14).
- **RAW resource** (Browse grid and Originals panel, `library`): a cell whose asset has a RAW
  resource carries a *RAW* badge, the *RAW resource* line names that file and its type for the
  selected asset, and *Resource: Primary | RAW* picks which file *Export* copies. Put the test
  assets in the library first: a JPEG or HEIC, a DNG on its own, a RAW+JPEG pair (on iOS one that
  Photos shows as one item, on Android a RAW+JPEG capture from the stock camera) and an Apple ProRAW
  DNG. For each, note how many grid items it is, the badge, the RAW line, and the result line of a
  Primary and of a RAW export; pull every exported RAW file off the phone and compare it with its
  source. On Android also read what MediaStore reports for a DNG (`adb shell content query --uri
  content://media/external/images/media --projection _display_name:mime_type:media_type`) and
  whether the system photo picker offers RAW files.
  - **iPhone 13 mini (iOS 27.2.1), 2026-12-13**, limited access with the test
    assets selected. The DNGs and the pair were saved with `PHAssetCreationRequest` (the pair as a
    photo resource plus an alternate-photo resource). Each asset is one grid item, and every
    exported file is byte-identical to its source. Photos renamed the pair's RAW resource from
    `.dng` to `.DNG`.

    | Asset | Cell | RAW resource line | Primary export | RAW export |
    |---|---|---|---|---|
    | JPEG | JPEG, no badge | none | `IMG_0027.JPG`, `image/jpeg`, 1189820 bytes | `No RAW resource` |
    | HEIC | HEIC, no badge | none | `IMG_0020.HEIC`, `image/heic`, 2662684 bytes | `No RAW resource` |
    | DNG on its own (Bayer) | RAW, badge | `IMG_1105.dng (com.adobe.raw-image)` | `IMG_1105.dng`, `image/x-adobe-dng`, 10290665 bytes | the same file |
    | ProRAW DNG (linear) | RAW, badge | `IMG_1361.DNG (com.adobe.raw-image)` | `IMG_1361.DNG`, `image/x-adobe-dng`, 29195592 bytes | the same file |
    | RAW+JPEG pair | JPEG, badge | `PAIR_0001.DNG (com.adobe.raw-image)` | `PAIR_0001.jpg`, `image/jpeg`, 718062 bytes | `PAIR_0001.DNG`, `image/x-adobe-dng`, 10290665 bytes |
  - **Pixel 5 (Android 14), 2026-12-13**, read access granted. The same files
    were pushed with `adb push` and scanned: the two DNGs into `Pictures/`, and the pair as a JPEG
    in `DCIM/Camera/` plus a DNG of the same base name in `Pictures/Raw/`. MediaStore gives each DNG
    `mime_type=image/x-adobe-dng` and `media_type=1` (image). The pair is two grid items. The
    system photo picker lists the DNGs and returns one when picked. Without Media location an
    export has the size of its source and differs only in the zeroed GPS fields
    (`photo-library-android-location-redacted`); with it granted the DNG export is byte-identical.

    | Asset | Cell | RAW resource line | Primary export | RAW export |
    |---|---|---|---|---|
    | JPEG (camera photo) | JPEG, no badge | none | `PXL_20261202_072738988.MP.jpg`, `image/jpeg`, 6273030 bytes | `No RAW resource` |
    | DNG on its own (Bayer) | RAW, badge | `IMG_1105.dng (image/x-adobe-dng)` | `IMG_1105.dng`, `image/x-adobe-dng`, 10290665 bytes | the same file |
    | ProRAW DNG (linear) | RAW, badge | `IMG_1361.DNG (image/x-adobe-dng)` | `IMG_1361.DNG`, `image/x-adobe-dng`, 29195592 bytes | the same file |
    | Pair, JPEG row | JPEG, no badge | none | `PXL_RAWGATE_0001.jpg`, `image/jpeg`, 718062 bytes | `No RAW resource` |
    | Pair, DNG row | RAW, badge | `PXL_RAWGATE_0001.dng (image/x-adobe-dng)` | `PXL_RAWGATE_0001.dng`, `image/x-adobe-dng`, 10290665 bytes | the same file |
  - **Not run:** a pair made by a camera on either phone or by an AirDrop import; full library
    access on iOS; a RAW format other than DNG.
- **Decode** (`decode` feature; no playground panel): **not run on a device**, Android or iOS. The
  only recorded run is a macOS host test that encoded and decoded a HEIC through ImageIO. A device
  gate decodes a HEIC and a JPEG with `decode_file` off the UI thread, checks `UiThread` on the main
  one, and on Android checks a device with no HEIF decoder answers `Unsupported`
  (`photo-library-android-heif-device-optional`).
  - **Mac host tests:** a `DYLD_LIBRARY_PATH` that contains Homebrew's `lib` directory makes ImageIO
    load Homebrew's `libpng`/`libjpeg` and crash on the first decode. When it is set, the
    photo-library ImageIO tests re-run themselves in a child process without it.
- **Asset details, metadata and shared thumbnails** (`library`; no playground panel, so a throwaway
  harness calls them): **not run on a device**, Android or iOS; only host tests and the Android
  contract test have run. Check on iOS that a project given the registry's `library` option alone
  links `ImageIO` and that `asset_metadata` builds without `decode`.
  - **Page cost:** list the same 60-asset page with and without `AssetQuery::with_details`, on a
    library of thousands of photos, and record both times (iOS logs `photo-library page:` at debug).
    iOS pays one resource lookup per row, Android none extra; the page without details must touch no
    resource.
  - **Metadata:** `asset_metadata` on a camera photo with GPS, a screenshot and a video: the first
    fills the camera fields, the others return an empty `ExifData`. On iOS an iCloud-only original
    answers `NetworkRequired` and downloads only with `MetadataOptions::allow_network(true)`; a
    cancel mid-download ends in `Cancelled`. On Android revoke `ACCESS_MEDIA_LOCATION` and expect no
    GPS fields. Compare against `decode_file` on the exported original: the `ExifData` should match.
  - **Thumbnail cancel on a fling:** scroll a thumbnail grid fast, giving each cell's
    `thumbnail_shared` call its own `CancelToken` and cancelling it when the cell leaves the screen.
    Expect `Cancelled` for abandoned cells, no stall on iOS (the cancel wakes the waiter), and no
    cached entry for a cancelled load. Keep one `ImageSource` per asset; a second hit on the same
    asset must return the same `Arc`.
- **Auxiliary images** (`auxiliary_images`, `auxiliary_images_in_file`; no playground panel): the
  iPhone results came from temporary scratch readouts in the playground, on an iPhone 13 mini (iOS
  27.2). Planes reported `orientation` 6.
  - [x] **Portrait capture:** returned a `Disparity` plane (640x480 or 768x576, 16-bit float).
  - [x] **Front-camera Portrait with a person:** also returned a `PortraitMatte` and `Hair`, `Skin`,
    `Teeth` and `Glasses` mattes (1544x1158, 8-bit, row padded).
  - [x] **Ordinary photo:** returned none.
  - [ ] An edited Portrait photo.
  - [ ] A `Depth` plane from a real capture.
  - [ ] The values in a plane.
  - [ ] Any other iPhone.
- **Open:** the API 29/30 emulator leg (the `ACTION_OPEN_DOCUMENT` fallback picker) has not been
  run.
