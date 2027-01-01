# Frust - AI Architecture

## Overview

The AI unit is the two on-device model plugins: `frust-models` (`plugins/models`), which stores model
files and downloads them, and `frust-onnx` (`plugins/onnx`), which runs ONNX models. This file is an
index; each subject lives in a topic file under `docs/ai/`.

- [overview-and-layering.md](ai/overview-and-layering.md) — the full overview, the dependency edges and the facade boundary. Read when orienting.

## Module Structure

- [models.md](ai/models.md) — `store`, `verify`, `hub`, `download`, `apple`, `api` of `frust-models`.
- [onnx.md](ai/onnx.md) — `session`, `accelerator`, `untrusted`, `worker`, `cache`, `image`, `catalog`,
  `vision`, `api` of `frust-onnx`.

## Platform Status

- [platforms-and-pins.md](ai/platforms-and-pins.md) — per-target runtime table. Read when changing a target.

## Layer Dependencies

- [overview-and-layering.md](ai/overview-and-layering.md) — edges, the plugin-to-plugin `catalog` edge and the diagram. Read when adding a dependency.

## Data Flow

- [models.md](ai/models.md) — a download. [onnx.md](ai/onnx.md) — an inference, threads, memory pressure.

## Key Types

- [models.md](ai/models.md) — store, Hub and tracker types. [onnx.md](ai/onnx.md) — session, vision and handle types.

## Native Runtime and Pins

- [platforms-and-pins.md](ai/platforms-and-pins.md) — packaging, build-time fetch, the `ort` and `ureq` pins and the bump procedure.

## Gates and Manual Tests

- [gates.md](ai/gates.md) — host, compile and ignored network gates and the device checklist.

## See Also

- [PLUGINS_ARCHITECTURE.md](PLUGINS_ARCHITECTURE.md) — the plugin tier and its charter
- [PLUGINS_CODE_STANDARDS.md](PLUGINS_CODE_STANDARDS.md) — plugin conventions, the native-runtime rule included
- [DEVELOPMENT.md](DEVELOPMENT.md) — prerequisites, the verify gate, the mobile compile gates
- [LIMITATIONS.md](LIMITATIONS.md) — the `models-*` and `onnx-*` entries
