# frust-models

The one place on-device model files live in a Frust app. It lays files out under the app data
directory, keeps a sidecar manifest beside each, and lists, imports and removes them. It does no
inference and knows no model format: runtime plugins and apps ask it for a path and take it from
there.

## Add it

```
frust plugin add models
```

or add the dependency yourself: `frust-models = "0.6"`. It needs no Gradle module or plist key.
On Android it needs the `INTERNET` permission, which a scaffolded app declares only in its debug
and profile manifests. `frust plugin add models` writes
`<uses-permission android:name="android.permission.INTERNET" />` to
`android/app/src/main/AndroidManifest.xml` (the main manifest, so release builds have it) when the
project has an `android/` directory. With the dependency added by hand, add that line yourself, or
every download in a release build fails with a DNS or `Operation not permitted` error.
Features:

- `hub` (default): the Hub client and the downloader.
- `frust-api` (default): the reactive handles described under "In a component". Turn it off
  with `default-features = false` (adding `features = ["hub"]` to keep the downloader) for a build with no `frust-ui` in its graph.

## Platform support

`frust-models` is pure Rust on every target. Its only platform code is the best-effort exclusion
of the store from iOS and macOS device backups and the UI-thread check on Android and Apple. The
registry entry sets no minimum iOS version or Android SDK; on Android a release build needs the
`INTERNET` permission described above. Only the Android leg has been run, on one arm64 phone
with downloads served from a host mirror; the iPhone, macOS and Linux desktop legs have not been
run.

## Quick start

```rust,no_run
use frust_models::{ModelId, ModelStore};

let store = ModelStore::open()?;
let id = ModelId::hub("acme/tiny", "onnx/model.onnx")?;
if let Some(model) = store.get(&id) {
    println!("{} bytes at {}", model.size_bytes, model.path.display());
}
# Ok::<(), frust_models::ModelsError>(())
```

## Where models live

The store root is `<data_dir>/frust-models`, where `data_dir` is `frust_paths::data_dir()`. A
model is identified by `namespace/name/path`; for Hugging Face files that is `author/repo/file`.
The file sits at `<root>/<namespace>/<name>/<path>`, and `path` may nest, for example
`onnx/model.onnx`.

Up to four sidecars sit next to each file:

- `<file>.part` is a download in progress. `ModelStore::in_progress` reports its size so a
  download can resume. Finishing renames it to the final name.
- `<file>.part.frust-resume.json` records which version of the file a download in progress belongs
  to, so a resume can tell that it changed upstream. It goes away with the `.part` file.
- `<file>.frust-meta.json` is the manifest: source (Hub repo and revision, URL, or local import), size,
  optional SHA-256, store time, licence and whether the content was verified. A manifest that
  cannot be parsed is logged and treated as absent.
- `<file>.frust-verify.json` caches the result of the last hash `ModelStore::verify` made.

Identifier components may not be empty, start with a dot, end in `.part`, `.frust-meta.json`,
`.part.frust-resume.json` or `.frust-verify.json` in any ASCII case (the file systems of Apple
platforms ignore case), or contain `\`, `:` or control characters, so no identifier can name a
sidecar or leave the root.

On iOS and macOS the root and every finished file are excluded from device backups, since models
are large and can be fetched again. This is best effort: a failure is logged and the file still
works.

On Android `frust_paths::data_dir()` is unavailable until the shell has initialised, so
`ModelStore::open` returns `ModelsError::Storage` if it is called earlier. Open the store after
the app has started rather than in a static initialiser.

## Downloading

The default `hub` feature adds a blocking Hugging Face Hub client and a downloader. Build with
`default-features = false` to keep only the store; that build has no HTTP or TLS dependencies.

**Which calls block.** `HubClient::search`, `HubClient::files`, `HubClient::request_for`,
`HubClient::request_for_main`, `HubClient::bundle_size`, `Downloader::probe_size` and
`DownloadHandle::wait` wait on the network or on a download, and `ModelStore::verify` and
`verify_fresh` hash a file.
Call them on a worker thread (`frust::spawn_blocking` in an app), never in a component's event
handler or `build`; on Android and Apple (iOS and macOS) a call on the UI thread fails at once with
`ModelsError::UiThread`. `Downloader::start`, `DownloadHandle::cancel`,
`DownloadRequest::from_url` and `HubClient::resolve_url` return without waiting. In a component,
`DownloadTracker::start_hub` (under "In a component") does the blocking part for you.

```rust,no_run
use std::sync::Arc;

use frust_models::{DownloadEvent, DownloadRequest, Downloader, HubClient, ModelId, ModelStore, ModelsError, SearchOptions};

let store = ModelStore::open()?;
let hub = HubClient::new()?.with_token(std::env::var("HF_TOKEN").ok());

// The Hub calls block, so they run on a worker thread rather than the caller's.
let worker = std::thread::spawn(move || -> Result<(), ModelsError> {
    let found = hub.search(&SearchOptions {
        query: Some("tinyllama".into()),
        filter: Some("gguf".into()),
        ..SearchOptions::default()
    })?;
    println!("{} results", found.len());

    // A Hub bundle: sizes and SHA-256 digests come from the repository listing.
    let request = hub.request_for("ggml-org/models", "main", &["tinyllamas/stories260K.gguf"])?;
    let handle = Downloader::start(&hub, &store, request, Arc::new(|event| match event {
        DownloadEvent::Progress { bytes, total, .. } => println!("{bytes} of {total:?}"),
        DownloadEvent::Done(models) => println!("stored {} files", models.len()),
        DownloadEvent::Error(err) => eprintln!("download failed: {err}"),
        _ => {}
    }))?;
    let models = handle.wait()?;
    println!("{} files ready", models.len());
    Ok(())
});

// Any HTTPS URL, with a digest of your own. Building this request does not touch the network.
let id = ModelId::new("mirror", "tiny", "model.onnx")?;
let request = DownloadRequest::from_url("https://example.com/model.onnx", id, Some("ab".repeat(32)), None)?;
# let _ = (worker, request);
# Ok::<(), frust_models::ModelsError>(())
```

- **Search and listings.** `HubClient::search` returns one page of repositories (id, author,
  gating, downloads, likes, last change, file names). `HubClient::files` lists a repository at a
  revision with each file's size and, for files stored in LFS, its SHA-256. `resolve_url` builds
  a file's download URL.
- **Requests.** `HubClient::request_for(repo, revision, paths)` turns paths into a
  `DownloadRequest` and records the Hub repo and revision in each manifest; `request_for_main`
  uses `main`. `DownloadRequest::from_url` downloads any `https://` URL; plain `http://` is
  accepted only for loopback addresses. A request may hold several files, for example a model,
  its `config.json` and its `tokenizer.json`; they download in order as one job.
- **Events.** `Downloader::start` returns at once and runs the job on a `frust-models-dl`
  thread. The sink sees `Started`, then `Progress` at most every 100 ms or 1 MiB (and when a file
  completes or a wait ends) with byte counts summed over the whole bundle, `Waiting` before a
  repeated request, `Verifying` per file, and exactly one of `Done`,
  `Cancelled` or `Error`. The sink runs on that thread: hand events to the UI and return.
  `DownloadHandle::wait` returns the same outcome; a cancelled job returns
  `ModelsError::Cancelled`; it blocks, so call it off the UI thread. Only one job at a time may
  target a given file, and not while an import of it runs (`ModelsError::Busy`).
- **Resume and verification.** A file already stored with the expected SHA-256 is skipped, on the
  manifest's word and without re-hashing it ([Checking a stored model](#checking-a-stored-model)). An
  existing `.part` is hashed and the rest requested with `Range`, plus `If-Range` when a
  validator was stored (see below); a server that ignores the range, or that finds the file
  changed, sends the whole file and the download restarts from zero. Each file is hashed while it
  is written, then its size and SHA-256 are checked before it is moved into place. A mismatch
  deletes the part and reports `HubError::SizeMismatch` or `HubError::Integrity`; a cancel or a
  network failure keeps it for the next attempt. When a later file of a bundle fails, the files
  before it stay stored. A manifest is marked `verified` only when the file had a published
  digest to check. Only a download with a SHA-256 (a Hub file stored in LFS, or a `from_url`
  request given one) is tamper-evident; without one, the size is the only check and the bytes
  are only as trustworthy as the TLS connection that carried them.
- **Tokens.** The token is sent as `Authorization: Bearer` only to the Hub origin (scheme, host
  and port of the base URL), on the first request and on any redirect hop that stays on that
  origin, so the CDN that serves the file bytes never sees it. A download whose first URL is not
  on the Hub origin never carries the token, even when a redirect lands on the Hub. A token with
  a plain-`http://` base URL off loopback is refused with `HubError::InsecureUrl` before any
  request.
  `HubClient`'s `Debug` output redacts it, and it is never logged. Gated or private
  repositories answer `HubError::Unauthorized`, with `gated: true` when the terms still need
  accepting on the Hub; a refused token is `HubError::Forbidden`.
- **Rate limits and retry.** A download's file request answered 429 or 503 is repeated by itself,
  with the same range. The wait is the server's `Retry-After` (seconds or an HTTP date), else 2 s
  doubling, and each wait is held between 1 s and 300 s. The sink gets
  `DownloadEvent::Waiting { retry_in_secs, attempt, status }` before each wait, and the sixth such
  answer for one file fails the download: `HubError::RateLimited` for a 429,
  `HubError::Status { code: 503, .. }` for a 503. A cancel ends a wait at once and keeps the part.
  No other request waits and retries: listing calls (`search`, `files`, `bundle_size`,
  `request_for`), `probe_size` and other error statuses report at the first answer, a 429 as
  `HubError::RateLimited` with `retry_after`.
- **Free space.** Before the first file request a job compares the bytes still to fetch, plus the
  larger of 64 MiB and 1 percent of them, with the free space of the store's volume, and fails with
  `ModelsError::NotEnoughSpace { needed, available }` when they do not fit. Files already stored and
  bytes already in a part are not counted (a part recorded for another URL is counted, although it
  is then discarded and fetched in full). The check is skipped when any file of the request has no
  declared size (a `from_url` request without one), when nothing is left to fetch, and when the
  free space cannot be read (a warning is logged once). It reserves nothing, so a volume that fills
  during the download still fails it with an I/O error.
- **Size before downloading.** `HubClient::bundle_size(repo, revision, paths)` adds up the sizes
  the repository listing declares, and `DownloadRequest::total_size()` does the same for a request
  without touching the network (`None` when any file has no declared size).
  `Downloader::probe_size(url)` asks a plain URL with `HEAD`, following redirects and sending no
  token; `None` when the server names no length or refuses `HEAD` (405, 501).
- **Size limit.** `DownloadRequest::max_bytes` bounds the bundle's total size. It is checked
  against the declared sizes before any request, against the server's announced length, and
  before every write, so a part never grows past it; the part is then deleted and the error is
  `HubError::TooLarge`.
- **Network.** TLS is rustls on the ring provider with the bundled Mozilla roots on every
  target. Connecting times out after 30 s and a stalled response after 60 s without data; there
  is no overall timeout, so large files can take as long as they need.
- **Redirects.** The client follows redirects itself, at most 5 (a sixth is
  `HubError::TooManyRedirects`), and checks every hop before connecting to it: redirects must
  stay on `https://`, and a hop to plain `http://` is `HubError::InsecureUrl` unless the first URL
  and the hop are both on a loopback address. A listing's next page must be on the base URL's
  scheme, host and port, or the call fails with `HubError::CrossOriginPage`.

### Resuming a file that changed upstream

When a download writes a `.part` file it also writes `<file>.part.frust-resume.json` beside it:
the URL, the origin that answered, and the strong `ETag` of that response, or its
`Last-Modified` when there is no strong tag (a weak `W/` tag is never used). A resume sends it as
`If-Range`, so a file replaced between attempts comes back whole and the download restarts from
zero instead of splicing two versions together. A part found without a sidecar resumes as
before, and the validator of that first `206` is then recorded, so a later break is covered. A
server that ignores `If-Range` is caught too when its `206` carries a validator of the stored
kind that differs (a stored `Last-Modified` is compared only with a `Last-Modified`, an `ETag`
only with a strong `ETag`); a validator of the other kind is not evidence of a change. The sidecar
belongs to its URL: one recorded for another URL means the part holds another file's bytes, so
both are discarded and the download starts from zero. An unreadable sidecar is deleted and the
part resumes without a validator. The sidecar is deleted when the file is stored or the part is
discarded, and is not listed as a model.

After a redirect (a Hub file served from a CDN) the validator is the one the serving origin sent,
and it is sent only to that origin, never to another host. When the file is now served from
another origin (the CDN host changed), no validator is sent and that is logged once at debug
level. Such a resume is then protected by the expected SHA-256 alone: with a digest (every Hub
file in LFS, or a `from_url` request given one) a spliced file fails the check and its part is
deleted; without one, only the size check remains.

## Checking a stored model

`ModelStore::verify(id)` (default `hub` feature) compares the stored file with the size and SHA-256
in its manifest and returns `Verification::Verified`, `Mismatch` (size or digest differs) or
`Unverifiable` (no recorded digest, or no readable manifest). A model that is not stored is
`ModelsError::Io` of kind `NotFound`.

`Verified` means the file matched the recorded digest **when it was last hashed**. The result is
cached in `<file>.frust-verify.json` and returned again, without reading the file, while its size,
its modification time and the manifest's digest are unchanged, so a change that keeps both size and
modification time goes unseen until `verify_fresh`, which hashes again. The digest is the one
recorded at download or import: for a plain `import` or a download without a published digest it is
the hash of what arrived, so `Verified` is not the manifest's `verified` flag and says nothing
about who published the file.

Hashing blocks for a time proportional to the file size, cannot be cancelled and holds the id: a
download, an import or another uncached `verify` of it is `ModelsError::Busy` meanwhile. A download
that finds the file already stored trusts the manifest, so a caller that needs certainty calls
`verify` after the download reports completion.

## Importing a file

`ModelStore::import` copies a local file in. The manifest records the SHA-256 of the copy and
stays `verified: false`, because nothing published was compared. When you hold the expected
digest, `ModelStore::import_verified(source, id, licence, expected_sha256)` hashes the copied
bytes (not the source, which can change), compares case-insensitively, and on a match stores the
file with `verified: true`. A mismatch deletes the copy, leaves any model already stored under
that id untouched, and returns `HubError::Integrity`; a digest that is not 64 hex characters is
refused before anything is copied. Both the recorded digest on `import` and `import_verified`
need the default `hub` feature (it carries `sha2`); without it `import` records no digest.

An import holds its id from before the copy until the file is stored, the way a download holds
its files: while a download or another import targets the id, `import` and `import_verified`
return `ModelsError::Busy` and touch nothing, and a download started during an import is
`Busy` too. The hold ends on every outcome, a failure or a panic included.

`import_moving` and `import_verified_moving` (the latter needs `hub`) are the same imports, but they
**consume the source**: after success it is gone. On the store's volume the file is renamed into the
store, so a large model never takes its space twice; across volumes it is copied and the source then
removed (a source that cannot be removed is logged and left, and the import still succeeds). A
symlink source is copied and only the link removed. The source is hashed where it is, before the
rename, and a digest mismatch leaves it in place. A source that is the stored or partial file of the
same id is refused. An error leaves the source where it was, but a process killed between the
rename and the manifest write leaves the file in the store, as a `.part` or as a model without a
manifest, and not at the source.

## In a component

With the default `frust-api` feature, `frust_models::api` turns the store and the downloader
into signals a component's `build` reads.

- `ModelList::new(store)` holds the stored models. It starts empty; call `refresh()` once (for
  example in `init`). `refresh()` and `remove(id)` do their disk work on `frust::spawn_blocking`
  and publish the new listing from the UI thread, so they need the reactive runtime a running app
  has and must be called on the UI thread. `models()` is a `ReadSignal<Vec<LocalModel>>`.
- `DownloadTracker::new()` runs one download at a time. `state()` is a
  `ReadSignal<DownloadState>` (`Idle`, `Running`, `Verifying`, `Done`, `Cancelled`,
  `Failed(String)`) and `progress()` a `ReadSignal<DownloadProgress>` with `bytes`, `total`,
  `bytes_per_sec`, `file_index` and `files`. `retry_in()` is `Some(wait)` while the download
  waits to repeat a request, and the state stays `Running`; it is the announced length and does
  not count down.
- `start_hub(&client, &store, repo, revision, paths)` is the call for an event handler: the
  state is `Running` at once, the repository listing is fetched on `frust::spawn_blocking`, and
  the download then runs on its own thread. A listing that fails or a missing path ends in
  `Failed`. `start(&client, &store, request)` starts a request you already have, such as a
  `DownloadRequest::from_url` one, and also returns at once. `cancel()` stops the download at
  the next chunk, or before it starts if the listing is still being fetched, and keeps the
  partial files.
- For each download the state is `Running` first, then `Verifying` and `Running` may alternate
  (at most one `Verifying` per file), then exactly one of `Done`, `Cancelled` or `Failed` comes
  last. A `build` may miss a short state between frames; `on_state(observer)` sees every one.
- `DownloadTracker::with_list(list)` links a list: the download thread rescans the store and the
  new listing is written just before the state becomes `Done`, so a component that sees `Done`
  already sees the new models.
- Every signal is written on the UI thread. The download thread and the blocking pool never write
  one: they hand each state, progress value and listing to the UI thread, which writes them in
  order on its next pump of the local task queue; a start call writes the waiting ones, `Running`
  included, before it returns. They never read a signal, never block on the UI and never call
  back into the downloader. `on_state` runs on the UI thread, right after the state is written.
  Call `start_hub`, `start`, `refresh` and `remove` on the UI thread: on another thread they panic
  before changing anything. Dropping the tracker does not cancel the download; call `cancel()`
  first.

`examples/download_component.rs` shows the whole shape in one `Component`: a list of stored
models, a download button, a cancel button and a progress line. It compiles under
`cargo test -p frust-models --examples`.

## Large downloads on a phone

The plugin downloads; whether and when to is the app's decision.

1. **Ask first.** Get the size with `HubClient::bundle_size`, `DownloadRequest::total_size` or
   `Downloader::probe_size` and let the user confirm it.
2. **Pick the network.** With `frust-connectivity`, start only when `Connectivity::current()` is
   `Some` path with `expensive == false`. `None` means offline or not yet reported (always, on
   Linux, Windows and web). No events arrive while the app is in the background, and a change of
   `expensive` alone is not an event, so read `current()` again when the app returns to the
   foreground (`frust::AppLifecycleListener`'s `on_resume`). Neither plugin stops a download that
   is already running when the network changes; call `cancel()` if the app should.
3. **Hold a long task.** Add `frust-background-task` with its `long-task` feature, call
   `frust_background_task::install()`, begin a `frust::LongTask` from the user's action and keep it
   for the life of the download. Run the job with `Downloader::start`, report `set_progress` from
   its sink, `finish` the task there on the terminal event, and cancel the `DownloadHandle` when
   `on_change` reports `Stop`. Do not finish it from `DownloadTracker`'s state: signals are written
   on the UI thread, which is serviced only occasionally in the background. Read `grant()`: a task
   can get less than `Long`, or nothing (see that plugin's README).
4. **Resume.** A cancel or a network failure keeps the part file, and the next download of the same
   request continues from it. A failed size or digest check, or passing `max_bytes`, deletes it.

A download stops when iOS suspends the app without a long-task grant. The plugin provides no
out-of-process transfer (no `URLSession` background session, no Android `DownloadManager`): when
the process is gone, so is the download, until the app starts it again.

## Testing

`cargo test -p frust-models` runs everything against an in-process loopback server that stands
in for the Hub and its CDN (`tests/support`); nothing touches the network. Tests that need the
reactive runtime call `frust_reactive::ReactiveRuntime::init` first, which starts the blocking
pool `spawn_blocking` uses, makes the test's thread the UI thread and opens no GPU device; they
pump `ReactiveRuntime::pump_local` while they wait, as a shell does each frame, and check that
every signal write lands on the test's thread. Point a store at a scratch directory with
`ModelStore::with_root`.
