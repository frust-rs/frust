# Limitations: Network images and on-device models

The network image view and cache, the ONNX runtime plugin and the model store.

### `network-image-no-http-cache-headers` — the network image cache ignores HTTP caching headers

**Observed**: `frust-network-image` never reads `ETag`, `Last-Modified`, `Cache-Control` or `Expires`, and sends no conditional request. A disk-cached image is served until evicted by the LRU cap or cleared, however stale the origin copy is.

**Applies to**: every `network_image` view whose URL's content changes while the same URL stays cached (memory or disk).

**Why accepted**: the cache keys on the URL (plus a digest of the request headers) and treats a successful fetch as immutable, which is right for the content-addressed and versioned URLs the plugin targets; revalidation needs a conditional-request path through the `ImageFetcher` seam.

**Trigger for removal**: conditional requests (`If-None-Match`/`If-Modified-Since`) and expiry are added to the disk cache.

**Evidence**: `plugins/network-image/src/disk_cache.rs` (index stores only size and last-access time) and `src/fetch.rs` (`FetchedBytes` carries bytes and content type only).

### `network-image-cache-holds-private-bodies` — bodies fetched with credentials persist unencrypted in the app cache directory

**Observed**: an image fetched with request headers (for example `Authorization`) is cached like any other: decoded in memory and, with the disk cache enabled, as raw bytes in a file under the app cache directory. The cache key includes a digest of the headers, so another credential never receives it, but the file is not encrypted and stays until LRU eviction or `clear_disk`/`clear_all`. There is no TTL and no `Cache-Control: no-store`/`private` handling.

**Applies to**: `network_image` views and `ImageLoader` loads carrying credential headers, with the disk cache enabled (the default).

**Why accepted**: the app cache directory is sandboxed per app on Android and iOS, and the README tells apps to call `NetworkImages::loader().clear_all()` on logout or account switch; honouring cache directives needs the response-header path from the `network-image-no-http-cache-headers` entry.

**Trigger for removal**: encrypted storage or `no-store`/`private` handling for responses fetched with credentials.

**Evidence**: `plugins/network-image/src/disk_cache.rs` (`hex_key`, scope-folded file name) and `plugins/network-image/src/loader.rs` (`load`, `acquire_raw`).

### `network-image-full-size-decode-peak` — a large image is fully decoded before it is downscaled

**Observed**: `image` 0.25 has no JPEG DCT-scaled decode, so `target_px` shrinks the image only after a full-resolution decode; the native decoded bitmap is alive for the whole fit. The dominant transient is the resize's `f32` intermediate (source width x pass height x 16 bytes), held alongside the native image. `DecodeLimits::max_alloc_bytes` (default 512 MiB; `LoaderConfig::decode_limits`) budgets the decode-and-fit working set the header can predict (native bitmap plus the resize intermediate or the RGBA copy) and rejects with `DecodeError::OverBudget` before any pixel is decoded; declared dimensions over `max_width`/`max_height` (default 8192) are likewise rejected from the header with `DecodeError::TooLarge`. Only the downscaled result is cached in memory.

**Applies to**: decoding a high-resolution photo on a memory-constrained device; the fetch is capped (20 MiB by default) and the estimated peak is capped by `DecodeLimits`, but a within-budget photo still peaks near that budget. The bound is PER DECODE: concurrent decodes add up.

**Why accepted**: the cap bounds download size, decode runs off the UI thread, and the resident cost after decode is the fitted bitmap; a scaled-decode path needs a different decoder.

**Trigger for removal**: a decoder with DCT-scaled or tiled JPEG decode.

**Evidence**: `plugins/network-image/src/decode.rs` (`peak_estimate` and `decode_and_fit`: header pre-check, Triangle pre-shrink for >2x, then Lanczos3, after the full decode).

### `network-image-no-svg` — the network image view does not decode SVG

**Observed**: an `.svg` URL fetches successfully and then fails to decode, so the view shows its error slot. WebP decodes only with the opt-in `webp` feature; without it the failure is `DecodeError::UnsupportedFormat`.

**Applies to**: `network_image` with an SVG (or, without `webp`, a WebP) source.

**Why accepted**: the plugin decodes raster formats through `image`; vector rendering is a separate capability the baseline widgets do not provide.

**Trigger for removal**: a vector-image capability in the framework, or an SVG-rasterizing decode step.

**Evidence**: `plugins/network-image/src/decode.rs` (`DecodeError`).

### `network-image-disk-hit-decode-failure-not-evicted` — a disk cache entry this build cannot decode is kept, not evicted

**Observed**: a disk-cached body whose bytes are unreadable is evicted and fetched from the network once, and concurrent loads of the URL share that one refetch. A disk hit that fails for any other reason keeps its disk entry and returns the error: an unsupported format (for example WebP with the `webp` feature off), an image over the size limit, or one over the decode budget. The view shows its error slot for that URL on every attempt, with no network request, until the entry is evicted by the LRU or `clear_disk`/`clear_all` is called.

**Applies to**: disk-cache hits that fail with an unsupported format, too large or over budget.

**Why accepted**: a refetch would fetch the same bytes and fail the same way, and the size and budget limits are per request, so an entry another target still decodes stays valid.

**Trigger for removal**: a failure of this kind evicts or bypasses the disk entry.

**Evidence**: `plugins/network-image/src/loader.rs` (`indicates_corrupt_bytes` and the shared recovery of an unreadable disk body); `plugins/network-image/src/disk_cache.rs`.

### `onnx-runtime-build-time-fetch` — `frust-onnx` downloads ONNX Runtime at build time on desktop, Android and iOS, and fails to link offline

**Observed**: the desktop, Android, iOS device and arm64 iOS Simulator builds of `frust-onnx` fetch a prebuilt ONNX Runtime archive from the `ort` distribution CDN while building (about 10.7 MB on Linux), and cache it under the user cache directory. `cargo --offline`, `ORT_SKIP_DOWNLOAD` and `ORT_OFFLINE` skip the download and the cache lookup together, so the link fails even when the archive is already cached.

**Applies to**: any build of an app that depends on `frust-onnx` on a host that has never fetched the archive, including a clean CI runner and an air-gapped build machine.

**Workaround**: point `ORT_LIB_PATH` at a local ONNX Runtime build, which is the supported offline route. Alternatively, build once with network access so the archive is cached, and carry the cache directory to the offline machine; that copied cache links only when none of `ORT_SKIP_DOWNLOAD`, `ORT_OFFLINE` and `cargo --offline` is set.

**Why accepted**: the pinned `ort` fetches its runtime in its build script and offers no vendored alternative that keeps the exact-pinned prebuilt rows.

**Trigger for removal**: `ort` or the crate vendors the archive so the build needs no download, or frust ships its own prebuilt-archive route that needs no network.

**Evidence**: `plugins/onnx/Cargo.toml` (`download-binaries` feature rows) and `plugins/onnx/README.md` (build-time fetch section); the root CI jobs and the `onnx-vision` standalone job rely on the fetch.

### `onnx-ort-release-candidate-pin` — `frust-onnx` pins a release-candidate `ort` exactly

**Observed**: the runtime binding is `ort = "=2.0.0-rc.15"`, a release candidate, pinned to one exact version and owned by frust (ONNX Runtime 1.31.0). A different `ort` release is never picked up by `cargo update`.

**Applies to**: every app that depends on `frust-onnx`; a second crate in the graph that depends on a different `ort` will not resolve against it.

**Workaround**: none needed; keep the other crates in the graph off `ort`.

**Why accepted**: the release candidate is the line that binds the ONNX Runtime version frust ships and tests against; moving it is a deliberate bump with the plugin's gates.

**Trigger for removal**: a stable `ort` 2.x that binds the same or a newer ONNX Runtime, at which point the pin moves to it.

**Evidence**: root `Cargo.toml` (`ort` workspace dependency) and `plugins/onnx/Cargo.toml`.

### `onnx-needs-rust-1-92` — `frust-onnx` needs Rust 1.92, above the workspace minimum of 1.89

**Observed**: the exact-pinned `ort` requires Rust 1.92, so `frust-onnx` declares `rust-version = "1.92"`. An app on an older toolchain cannot build it.

**Applies to**: apps that add `frust-onnx` (the rest of the workspace still builds on 1.89).

**Workaround**: build the app with Rust 1.92 or newer.

**Why accepted**: the workspace minimum is not raised for one optional plugin.

**Trigger for removal**: the pinned `ort` supports a lower Rust version, or the workspace minimum reaches 1.92.

**Evidence**: `plugins/onnx/Cargo.toml` (`rust-version`).

### `onnx-android-binary-size` — ONNX Runtime adds about 20 MB to an Android APK

**Observed**: ONNX Runtime is linked statically into the app's native library on Android arm64, which added 20.4 MB to the APK (the example's release APK is 33.4 MB). The prebuilt Linux archive downloads at about 10.7 MB.

**Applies to**: Android apps that depend on `frust-onnx`. Per-platform sizes for the other targets are not recorded.

**Workaround**: none; the size is not trimmed per operator set.

**Why accepted**: the prebuilt archive is the full runtime, and frust ships no reduced-operator build.

**Trigger for removal**: a reduced-operator ONNX Runtime build is offered, or a per-platform size is recorded as a gate.

**Evidence**: `examples/onnx-vision` release APK measurement; `plugins/onnx/README.md` (Android packaging).

### `onnx-android-arm64-only` — `frust-onnx` ships an ONNX Runtime for Android arm64-v8a only

**Observed**: no other Android ABI is linked: x86_64 and armeabi-v7a build with a run-time loader and ship no runtime, so every session fails with `OnnxError::Runtime` unless the app bundles its own `libonnxruntime.so`. The 32-bit Android ABI has no prebuilt archive at all.

**Applies to**: Android emulators on x86_64 hosts and 32-bit devices.

**Workaround**: test on an arm64 device or an arm64 emulator image.

**Why accepted**: only the arm64-v8a build has been proven.

**Trigger for removal**: an x86_64 build is proven, or a prebuilt archive exists for 32-bit Android.

**Evidence**: `plugins/onnx/Cargo.toml` (target rows) and `plugins/onnx/README.md` (Android packaging, ABI table).

### `onnx-ios-arm64-from-15-1` — `frust-onnx` runs on arm64 iOS devices and the arm64 Simulator only, from iOS 15.1, and little has run there

**Observed**: on `aarch64-apple-ios` and `aarch64-apple-ios-sim` ONNX Runtime 1.31.0 links statically into the app, and `frust plugin add onnx` adds the three Xcode link lines it needs (`-lc++`, `-framework CoreML`, `-framework Foundation`). The prebuilt archive is built for iOS 15.1, so the plugin requires a deployment target of 15.1 and refuses a 15.0 project; nothing has run on iOS 15.x. The x86_64 Simulator and Mac Catalyst have no prebuilt archive and load the runtime at run time (`onnx-no-intel-mac-or-x86-ios-sim`). Only U2-NetP has run on an iPhone (iPhone 13 mini, iOS 27.2); the face and depth tasks and `examples/onnx-vision` have not.

**Applies to**: iOS apps that depend on `frust-onnx`, in particular those targeting iOS 15.0, the x86_64 Simulator or Mac Catalyst.

**Workaround**: raise `IPHONEOS_DEPLOYMENT_TARGET` to 15.1 in every configuration; use an arm64 Simulator or a device.

**Why accepted**: the pinned `ort` ships prebuilt archives for these two targets only, built for 15.1; the rest needs Apple-device time not yet spent.

**Trigger for removal**: the other vision tasks and the example run on an iPhone, and an iOS 15.x device or a lower-floor archive is gated.

**Evidence**: `plugins/onnx/README.md` (iOS packaging); `crates/frust-drive/src/plugin/registry.rs` (`ONNX_BASE`, `min_ios`).

### `onnx-coreml-unverified` — the CoreML execution provider has run on two Apple devices only, and `Auto` uses it for static input shapes only

**Observed**: CoreML has run on an Apple M4 Mac and an iPhone 13 mini; no other Apple device and no iPad. On Apple targets `Accelerator::Auto` uses CoreML only for a model whose inputs are all fully static in shape, and the CPU for a model with any dynamic input dimension, because CoreML costs more there: on the M4, Depth Anything V2 Small (input `[?, 3, ?, ?]`) ran 232 ms at 473 MB on the CPU against 728 ms at about 5.2 GB on CoreML, while U2-NetP (static) ran 90 ms on the CPU against 75 ms on CoreML. An explicit `Accelerator::CoreMl` still forces CoreML on a dynamic-shape model.

**Applies to**: Apple-silicon macOS and iOS; dynamic-shape models there, such as the catalog's depth model.

**Workaround**: pass `Accelerator::CoreMl` to try CoreML on a dynamic-shape model, or `Accelerator::Cpu` to stay on the CPU.

**Why accepted**: the rule follows the only measurements taken; a dynamic-shape model on CoreML can take gigabytes.

**Trigger for removal**: CoreML is measured on more devices and models and the rule is confirmed or changed.

**Evidence**: `plugins/onnx/src/accelerator.rs` (`Accelerator::Auto`); `plugins/onnx/README.md` (Sessions and accelerators, iOS packaging).

### `onnx-macos-windows-unverified` — `frust-onnx` and `frust-models` have not been built or run on Windows

**Observed**: on Apple-silicon macOS `frust-onnx` builds and runs (the Apple M4 measurements in `plugins/onnx/README.md`). The Windows (MSVC) builds of both plugins and of `examples/onnx-vision` were never built or run, and the Windows DirectML feature row is likewise unrun. The example's desktop legs on Linux, macOS and Windows have not been walked; only its Android leg of the device gate passed.

**Applies to**: Windows desktop apps using these plugins, and the example's desktop legs.

**Workaround**: none.

**Why accepted**: no Windows machine ran them.

**Trigger for removal**: a Windows gate records a build and a run, and the example's desktop legs are walked.

**Evidence**: `plugins/onnx/Cargo.toml` target rows; `plugins/onnx/src/accelerator.rs` (the M4 measurements); the example's device gate covers Android only.

### `onnx-no-intel-mac-or-x86-ios-sim` — `frust-onnx` has no ONNX Runtime for Intel macOS or the x86_64 iOS Simulator

**Observed**: `ort` ships no prebuilt archive for Intel macOS or the x86_64 iOS Simulator, so those targets take the run-time route: the crate compiles and every session returns `OnnxError::Runtime` unless the app ships its own library.

**Applies to**: Intel Macs and the simulator on an Intel Mac.

**Workaround**: build ONNX Runtime yourself and ship it, or use Apple silicon.

**Why accepted**: the pinned `ort` has no prebuilt row for them.

**Trigger for removal**: `ort` ships a prebuilt row for them.

**Evidence**: `plugins/onnx/README.md` (status and target table).

### `onnx-android-cpu-only` — ONNX on Android runs on the CPU only

**Observed**: the Android archive contains an NNAPI provider but `frust-onnx` registers neither NNAPI nor QNN, and XNNPACK is compiled into no build. `Accelerator::Auto` is CoreML on Apple for models whose inputs are all static in shape, and the CPU elsewhere. Measured on an Android 15 phone (release, CPU): subject mask 519 ms, faces 58 ms, depth 930 ms warm median, 458 MB resident with all three models loaded.

**Applies to**: Android, and every desktop target (CPU only).

**Workaround**: none; an `Xnnpack` request is accepted but has no effect.

**Why accepted**: NNAPI and QNN were not proven to be faster or correct for the catalog models.

**Trigger for removal**: an accelerator is registered and gated per model.

**Evidence**: `plugins/onnx/README.md` (execution providers); device gate timings.

### `models-no-free-space-check` — model downloads do not check free disk space first

**Observed**: `frust-models` starts a download without comparing the file size to the free space on the volume, so a full disk fails part-way as an I/O error, leaving a `.part` file that a resume or a delete clears.

**Applies to**: downloads of the catalog models (0.2 MB to 27 MB) on a nearly full device.

**Workaround**: free space before downloading, and delete the model to remove its partial file.

**Why accepted**: free-space queries differ per platform and were not built.

**Trigger for removal**: the downloader checks free space (or the app does, through a hook).

**Evidence**: `plugins/models/src/download.rs`.

### `models-resume-without-validator` — a model download resume does not send an ETag or If-Range validator

**Observed**: resume continues from the `.part` file with a `Range` request but does not send `If-Range`. If the file changed upstream between attempts, the server can answer the range from the new file. The final SHA-256 and size checks catch this for a model with a known digest, not for one without.

**Applies to**: interrupted downloads resumed after the upstream file changed, mainly Hub files addressed by a moving revision.

**Workaround**: address Hub files by a commit revision and give the download a SHA-256.

**Why accepted**: the checks at the end of a download cover the pinned catalog models.

**Trigger for removal**: resume stores the validator and sends `If-Range`.

**Evidence**: `plugins/models/src/download.rs`.

### `models-no-split-or-non-https-sources` — `frust-models` does not join split model files, and fetches only HTTPS or loopback HTTP

**Observed**: a request may hold several files, which download in order as one job (a bundle). A model that its publisher split into parts is not reassembled into one file, and a source other than HTTPS is refused, except plain `http://` to a loopback host. A redirect to plain `http://` is refused unless the first URL and the redirect are both loopback.

**Applies to**: models published as several parts that must be joined, and HTTP mirrors or redirects that leave HTTPS.

**Workaround**: download the parts as the files of one bundle and join them in your own code; serve a mirror over HTTPS.

**Why accepted**: the supported shape is one ONNX model file, with any config or tokenizer files fetched in the same bundle.

**Trigger for removal**: a consumer needs split models joined by the crate, or a non-loopback plain-HTTP source.

**Evidence**: `plugins/models/README.md` ("Downloading": Requests and Redirects), `plugins/models/src/download.rs` (`DownloadRequest::from_url`), `plugins/models/src/hub.rs` (`check_hop`).

### `models-user-installed-unverified` — a model imported by the user is stored without verification

**Observed**: `ModelStore` imports a local file and records it with no SHA-256 check and `verified = false` in its manifest. The store cannot tell a corrupted or substituted file from a good one, and a session on a malformed model fails or misbehaves inside ONNX Runtime.

**Applies to**: models added through import rather than downloaded with a known digest.

**Workaround**: supply and compare the digest yourself before importing.

**Why accepted**: an imported file has no expected digest to check against.

**Trigger for removal**: an import path accepts an expected digest.

**Evidence**: `plugins/models/src/store.rs` (manifest `verified` field).

### `onnx-face-detection-unverified` — face detection is unverified on real faces and stretches the input

**Observed**: `detect_faces` (YuNet) stretches any photo to 640x640 instead of letterboxing it, so boxes on a non-square photo are distorted before mapping back, and it has not been run on a real photograph of a face.

**Applies to**: apps that use `detect_faces`.

**Workaround**: crop to a square before calling it.

**Why accepted**: the gate ran the plumbing, not recall on faces.

**Trigger for removal**: a face fixture is added and the input is letterboxed.

**Evidence**: `plugins/onnx/src/vision/`; `examples/onnx-vision` (the bundled sample is a generated image, not a photograph of a face).

### `onnx-vision-android-polish` — the onnx-vision example labels picked Android photos by media id and its accessibility tree can go stale during a download

**Observed**: on Android a photo picked with the system picker is labelled by its media id rather than its file name, and while a model downloads the accessibility tree is not refreshed with the progress line, so a screen reader can read stale text.

**Applies to**: `examples/onnx-vision` on Android.

**Workaround**: none.

**Why accepted**: the example is a demonstration and neither gap blocks it.

**Trigger for removal**: the picker returns a display name; the progress line is announced.

**Evidence**: `examples/onnx-vision` Android device gate.
