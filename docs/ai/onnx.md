# ONNX Inference and the Vision Tasks

The `frust-onnx` sessions, accelerators, worker, cache, vision tasks and the thread rules of the
reactive handles.

Owning crates: `plugins/onnx` (`frust-onnx`)

Read when: changing a session, the accelerator policy, the session cache, a vision task or
`VisionHandle`.

## Module Structure

`plugins/onnx` (`frust-onnx`, `#![forbid(unsafe_code)]`):

| Module | Responsibility |
|--------|-----------------|
| `session`, `tensor`, `runtime` | `Session` from a file or bytes, its named inputs and outputs, typed tensors (f32, u8, i64) checked against the model before the runtime sees them, `run_blocking`; one process-wide ONNX Runtime environment created on first use, its failure cached; `runtime_info` reports the release and the link kind |
| `accelerator` | `Accelerator` policy and the `Provider` a session really runs on: on Apple targets `Auto` is CoreML only for a model whose inputs are all static in shape (read by a metadata-only probe load) and the CPU otherwise; NNAPI on arm64 Android only when asked for; the CPU elsewhere; a CPU fall back unless `strict_accelerator` |
| `untrusted` | `UntrustedLimits` behind `SessionOptions::with_untrusted`: size caps, CPU only, and a `frust-onnx-wdog` deadline thread per session. Not a sandbox: external data is still read from the working directory (`onnx-untrusted-mode-not-a-sandbox`) |
| `worker` | `Session::run`: one `frust-onnx-run` thread per session, runs queued in order, cancel through ONNX Runtime's terminate flag, exactly one `RunEvent` per run |
| `cache` | `SessionCache`: a bounded LRU of loaded sessions keyed by model path and `SessionOptions`, shared loads, eviction on demand |
| `image` | RGBA views to normalised NCHW tensors and result planes back to display sizes; no image-codec dependency |
| `catalog` (default `catalog` feature) | `VISION_CATALOG`: three vision models with pinned source, size, SHA-256 and licence, each turning into a verified `frust-models` `DownloadRequest` |
| `vision` (default `vision` feature) | `VisionModels`: subject mask, face detection and relative depth, one blocking call each from RGBA pixels, each task on its own cached session read from the store, no fall back when a model is missing; a `VisionCancel` per call, the subject plane before rescaling (`RawPlane`), and optional verification before a load (`require_verified`) |
| `api` (default `frust-api` feature) | `VisionHandle`: the vision tasks on a `frust-onnx-vision` worker thread, results and status as signals, the only code that names `frust` |

## Data Flow

- **An inference.** A handler hands `VisionHandle` an `Arc<[u8]>` of RGBA pixels and returns; the
  status is `Running` before the call returns. The handle's worker thread runs the request through
  `VisionModels`, which loads the task's model from the store on first use through its
  `SessionCache` (one session per task, checked to fit the task), converts the pixels to a tensor,
  runs the session on ONNX Runtime and decodes the output into a `Plane` or `Face`s. The worker
  queues the result signal and `last_run` (provider, run time, whether the run loaded the session),
  then `Idle` once the queue is empty; the UI thread writes them in that order. The newest request
  for a task drops a queued older one, and a superseded result is never published; nor is a
  cancelled task's (`VisionHandle::cancel`), which ends a model run at a node
  boundary. A model missing
  from the store is `OnnxError::ModelMissing`; nothing is substituted.

- **Threads.** The three handles write signals only on the UI thread. Starts, requests, `refresh`
  and `remove` must be called there and panic elsewhere; a call applies waiting writes before it
  returns, and observers (`on_state`, `on_status`) run on the UI thread right after a write.

- **Memory pressure.** The app keeps its own clone of the `Arc<VisionModels>` and clears its session
  cache on the platform's memory-pressure signal. The sizes behind the session-cache bound and the
  memory defaults (no CPU arena, no memory pattern) are in the onnx README's Sessions and Session
  cache sections.

## Key Types

| Type | Purpose |
|------|---------|
| `Session` / `SessionOptions` / `UntrustedLimits` / `Tensor` / `TensorInfo` | A loaded model, its load options (accelerator, threads, optimisation, memory behaviour, untrusted limits), typed tensors and input/output descriptions |
| `Accelerator` / `Provider` / `RuntimeInfo` | The requested execution provider, the one a session really runs on, and the linked ONNX Runtime release and link kind |
| `RunHandle` / `RunEvent` / `SessionCache` | A queued run on a session's worker and its single outcome; the bounded session cache |
| `VisionModels` / `VisionModel` / `Plane` / `RawPlane` / `Face` / `VisionRun` / `VisionCancel` | The vision tasks over a store, a catalog row, a per-pixel result, that result before rescaling, a detected face, one published run's provider and time, a cancel token |
| `VisionHandle` / `VisionStatus` | `frust-onnx`'s reactive handle (`frust-api`) and its status signal value |
| `OnnxError` | The crate's one error enum (`Runtime`, `Load`, `InvalidInput`, `Run`, `Cancelled`, `Unsupported`, `ModelMissing`, `ModelMismatch`, `ModelUnverifiable`, `TooLarge`, `DeadlineExceeded`) |
