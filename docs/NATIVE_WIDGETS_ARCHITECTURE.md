# Frust - NATIVE_WIDGETS Architecture

## Overview

NATIVE_WIDGETS (`plugins/native-widgets`) is a platform plugin rendering real OS controls from pure Rust:
built-in controls, plugin-authored native views, native presentations and app chrome. This file is an
index; each subject lives in a topic file under `docs/native-widgets/`.

- [overview-and-platform-matrix.md](native-widgets/overview-and-platform-matrix.md) — the three arms and the full overview. Read when orienting.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how NATIVE_WIDGETS relates to the other units.

## Platform Matrix

- [overview-and-platform-matrix.md](native-widgets/overview-and-platform-matrix.md) — which control or surface each arm supports. Read when checking platform support.

## Module Structure

Each module is a row in the Module Structure section of the topic file for its subject:

- [controls-and-components.md](native-widgets/controls-and-components.md) — `runtime`, `controls/`, `events.rs`, `component.rs`, `api/`, the Android, Apple and AppKit arms, `coretext.rs`, `demo.rs`.
- [presentations.md](native-widgets/presentations.md) — `present/`. Read when changing alerts, sheets or toasts.
  A sheet can also host a frust view as its body (`show_native_sheet_view`, `native_sheet_host`; Android and iOS) — see `plugins/native-widgets/README.md` § Native presentations.
- [sheet-actions-and-detents.md](native-widgets/sheet-actions-and-detents.md) — sheet action rows by role and `Detent::Content`. Read when changing a sheet's buttons or detents.
- [drawn-presentations.md](native-widgets/drawn-presentations.md) — `present/drawn.rs`. Read when changing the drawn alert or sheet.
- [chrome.md](native-widgets/chrome.md) — `chrome/`, `api/scaffold.rs` and the chrome hosts. Read when changing app chrome.

## Layer Dependencies

- [layering-and-ffi.md](native-widgets/layering-and-ffi.md) — dependencies, frozen exports, Material and thread-key limits. Read when adding a dependency or an FFI symbol.

## Data Flow

- [controls-and-components.md](native-widgets/controls-and-components.md) — create/update/dispose, events, bare tab bar, `NativeComponent`, theme ladder.
- [chrome.md](native-widgets/chrome.md) — the chrome publish, diff and per-platform realisation.
- [presentations.md](native-widgets/presentations.md) — the slot, outcome and per-platform alert, sheet and toast flow.
- [drawn-presentations.md](native-widgets/drawn-presentations.md) — how the host mounts a drawn alert or sheet.

## Composition

- [composition-modes.md](native-widgets/composition-modes.md) — Mode A and Mode B, overlays and shields. Read when changing how a slot composites.

## Key Types

Each type is a row in the Key Types section of the topic file for its subject:

- [controls-and-components.md](native-widgets/controls-and-components.md) — builders, `NativeComponent`, listeners, `CivilDate`, tab bar.
- [chrome.md](native-widgets/chrome.md) — `native_scaffold`, `ChromeEvent`, `ActionItem`, `ToolbarSpec`, `SearchSpec`, `EdgeFade`.
- [presentations.md](native-widgets/presentations.md) — alert, sheet and toast specs and outcomes, `PresentError`, `Presentation<T>`.
