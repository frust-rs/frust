# AI Plugins: Overview and Layering

What the two on-device model plugins are and how they sit in the plugin tier.

Owning crates: `plugins/models`, `plugins/onnx`

Read when: orienting in the AI unit, adding a dependency edge or checking the facade boundary.

## Overview

The AI unit is the two on-device model plugins: `frust-models` (`plugins/models`), which stores
model files and downloads them, and `frust-onnx` (`plugins/onnx`), which runs ONNX models over ONNX
Runtime and ships three vision tasks on top. Both sit in the plugin tier beside the `frust` facade,
like every plugin in [PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md): an app lists them in its
own `Cargo.toml`, and the facade never names them. `frust-models` knows no model format and does no
inference; `frust-onnx` knows no download protocol and reads its models from a `frust-models` store.
`examples/onnx-vision` is the reference app (see [ARCHITECTURE.md](../ARCHITECTURE.md)'s Examples
table).

This spoke also carries the unit's pins, gates and manual tests (there is no `AI_DEVELOPMENT.md`;
see [DOC_POLICY.md](../DOC_POLICY.md)). Numbers, tables and full command lines live in the plugin
READMEs, [plugins/models/README.md](../../plugins/models/README.md) and
[plugins/onnx/README.md](../../plugins/onnx/README.md); this doc links to them rather than copying.

## Layer Dependencies

- **Platform tier with optional facade glue.** Each crate is the single-crate shape
  [PLUGINS_CODE_STANDARDS.md](../PLUGINS_CODE_STANDARDS.md) describes: a default-on `frust-api`
  feature gates its one `frust` (published as `frust-ui`, `default-features = false`) edge, so
  `--no-default-features` leaves no framework crate in the graph. `frust-models` otherwise takes
  `frust-paths` (the store root), `frust-plugin` plus `jni` on Android under `hub` (the UI-thread
  check), `objc2`/`objc2-foundation` on Apple, and `ureq`/`rustls`/`webpki-roots`/`sha2` under
  `hub`; with `hub` off it has no HTTP or TLS dependency. `frust-onnx` otherwise takes `ort`
  (target-gated rows, one per prebuilt archive or the run-time loader) and `frust-paths` on Apple
  (the CoreML compiled-model cache).
- **The plugin-to-plugin edge.** `frust-onnx`'s `catalog` feature (default on, implied by `vision`)
  depends on `frust-models` with `default-features = false, features = ["hub"]`: the downloader and
  store only, no `frust-ui`. It is the same kind of edge as `frust-photo-library` on
  `frust-file-dialogs` ([PLUGINS_ARCHITECTURE.md](../PLUGINS_ARCHITECTURE.md)'s Layer Dependencies)
  but gated by a cargo feature rather than a target, since the catalog is used on every target;
  `--no-default-features` removes it. `frust-models` never depends on `frust-onnx`.
- **No third-party type in the public API.** `ort`, `ureq` and the TLS crates stay private:
  sessions, tensors, providers, errors and download events are each crate's own types, so the `ort`
  release candidate can move without an API break.
- **The facade boundary holds.** Neither crate is re-exported by `frust`; tooling reaches them
  through `frust-drive`'s registry entries `models` and `onnx`
  ([CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)'s plugin-add flow).

```
app ──► frust (facade)
 ├────► frust-onnx ──[catalog]──► frust-models ──► frust-paths, frust-plugin (Android), ureq/rustls
 │          └──► ort ──► ONNX Runtime (static archive, or loaded at run time)
 └────► frust-models
        each crate's `api` module ──[frust-api]──► frust
```
