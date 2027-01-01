# Model Store and Downloader

The `frust-models` on-disk store, Hub client, downloader and reactive handles.

Owning crates: `plugins/models` (`frust-models`)

Read when: changing the store layout, the Hub client, a download job or the download tracker.

## Module Structure

`plugins/models` (`frust-models`):

| Module | Responsibility |
|--------|-----------------|
| `store`, `id` | `ModelStore`: the file layout under `<data_dir>/frust-models`, one file per `namespace/name/path` `ModelId`, with a `.part` file for a download in progress, a `.part.frust-resume.json` record of the version it belongs to, and a `.frust-meta.json` manifest beside each finished file; list, get, import (`import_verified`, behind the default `hub` feature, checks a digest you hold; the `_moving` forms consume the source), remove, partial and total sizes; downloads and imports of one id exclude each other with `ModelsError::Busy`. Identifier rules keep every id inside the root and off the sidecar names |
| `verify` (`hub`) | `ModelStore::verify` and `verify_fresh`: the stored file against its manifest's size and digest, the result cached in a `.frust-verify.json` sidecar keyed on size, modification time and digest |
| `hub` (default `hub` feature) | `HubClient`: a blocking Hugging Face Hub client (search, repository listing with sizes and LFS digests, file URLs, bundle sizes, bearer token sent only to the Hub origin) over `ureq` on rustls with the bundled Mozilla roots; it follows redirects itself and checks every hop |
| `download` (`hub`) | `Downloader`: one job (one or more files, in order) on its own `frust-models-dl` thread, reporting `DownloadEvent`s to a sink; resume by `Range` with the stored `ETag` or `Last-Modified` as `If-Range`, SHA-256 and size checks before a file moves into place, a size bound, a free-space check (skipped when a size is undeclared), bounded retry of 429 and 503 announced as `Waiting`, a `HEAD` size probe, cancel, one job per target file |
| `apple` | Excludes the store and every finished file from iOS and macOS device backups (best effort) |
| `api` (default `frust-api` feature) | `ModelList` and `DownloadTracker`: signals of the stored models and of one download's state and progress, the only code that names `frust` |

## Data Flow

- **A download.** A component handler calls `DownloadTracker::start_hub` (or `start` with a request
  it already has) and returns: the state is `Running` at once, the repository listing is fetched on
  `frust::spawn_blocking`, and `Downloader::start` runs the job on its own thread. That thread
  writes the `.part` file, hashes while writing, checks size and digest, renames the file into the
  store with its manifest, and feeds `DownloadEvent`s back; the tracker queues them as writes the UI
  thread applies in order, and a linked `ModelList` rescans on the download thread, its listing
  written on the UI thread before `Done`. The download thread writes no signal, never reads one,
  never waits on the UI thread and never calls back into the downloader. A blocking Hub call made on
  the UI thread fails at once with `ModelsError::UiThread` on Android and Apple.

## Key Types

| Type | Purpose |
|------|---------|
| `ModelStore` / `ModelId` / `LocalModel` / `ModelManifest` | The on-disk store, a model's `namespace/name/path` identity, a stored file with its manifest (source, size, digest, licence, verified flag) |
| `HubClient` / `DownloadRequest` / `Downloader` / `DownloadHandle` / `DownloadEvent` | Hub access, one download job (one or more files), its start, its cancel/wait handle and its event stream |
| `ModelsError` / `HubError` | The store and download error enums, `UiThread` and `NotEnoughSpace` among them |
| `Verification` | `Verified`, `Unverifiable` or `Mismatch`, from `ModelStore::verify` |
| `ModelList` / `DownloadTracker` / `DownloadState` / `DownloadProgress` | `frust-models`' reactive handles (`frust-api`) |
