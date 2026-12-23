# Frust - PLUGINS Architecture

## Overview

PLUGINS is the leaf plugin tier beside the `frust` facade: the shared `frust-plugin` substrate, the
independent OS-capability plugins, the facade-tier plugins and the five design-system catalogs. This
file is an index; each subject below lives in a topic file under `docs/plugins/` that opens with its
purpose, owning crates and a "Read when" line. Read only the one your task touches.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how PLUGINS relates to the other units; the model plugins
(`plugins/models`, `plugins/onnx`) are the AI unit, [AI_ARCHITECTURE.md](AI_ARCHITECTURE.md).

The overview prose of each plugin sits in the Overview section of its topic file:

- [substrate-and-charter.md](plugins/substrate-and-charter.md) — the tier, `frust-plugin`, the charter. Read when adding a plugin.
- [storage.md](plugins/storage.md), [device-services.md](plugins/device-services.md), [camera-and-video.md](plugins/camera-and-video.md), [iap.md](plugins/iap.md), [photo-library.md](plugins/photo-library.md), [file-dialogs-and-share.md](plugins/file-dialogs-and-share.md), [auth-and-url-launcher.md](plugins/auth-and-url-launcher.md) — OS-capability plugins.
- [notifications.md](plugins/notifications.md) — `notifications`: local notifications, actions, remote data and push tokens. Read when changing them.
- [charts-and-qr.md](plugins/charts-and-qr.md), [facade-plugins.md](plugins/facade-plugins.md), [i18n.md](plugins/i18n.md) — facade-tier and pure plugins.
- [design-system-charter.md](plugins/design-system-charter.md) — the five design-system plugins.
- [unsafe-zones-plugins.md](standards/unsafe-zones-plugins.md) — the sanctioned `unsafe` zones of the plugin crates. Read when adding or touching `unsafe` in a plugin.

## Module Structure

Each plugin is a row in the Module Structure section of the topic file for its family:

- [substrate-and-charter.md](plugins/substrate-and-charter.md) — `frust-plugin`.
- [storage.md](plugins/storage.md) — `shared-preferences`, `secure-storage`, `database`. Read when changing persistence.
- [camera-and-video.md](plugins/camera-and-video.md) — `camera`, `video-player`. Read when changing capture, playback or textures.
- [device-services.md](plugins/device-services.md) — `clipboard`, `haptics`, `connectivity`, `device-info`, `permissions`, `background-task`.
- [iap.md](plugins/iap.md) — `iap`. Read when changing purchases.
- `notifications` — its topic file, listed above.
- [photo-library.md](plugins/photo-library.md) — `photo-library`. Read when changing the picker or the browse, export, save and decode tiers.
- [file-dialogs-and-share.md](plugins/file-dialogs-and-share.md) — `file-dialogs`, `share`.
- [auth-and-url-launcher.md](plugins/auth-and-url-launcher.md) — `url-launcher`, `auth-session`, `oauth-native`.
- [charts-and-qr.md](plugins/charts-and-qr.md) — `charts`, `qr`.
- [facade-plugins.md](plugins/facade-plugins.md) — `clean-signals-frust`, `network-image`.
- [i18n.md](plugins/i18n.md) — `i18n`, `material-i18n`.
- [design-system-catalogs.md](plugins/design-system-catalogs.md) — `glyph`, `material`, `cupertino`, `shadcn`; [beui.md](plugins/beui.md) — `beui`.

## Desktop Backend Status

[desktop-backend-status.md](plugins/desktop-backend-status.md) — which plugins have a native, generic or no backend on macOS, Linux and Windows. Read when assuming a plugin works in a desktop preview or bundle.

## Layer Dependencies

Each topic file holds the dependency edges of its own family under this heading; the charter that governs them is in
[substrate-and-charter.md](plugins/substrate-and-charter.md) (read when adding a dependency edge).

- [storage.md](plugins/storage.md), [camera-and-video.md](plugins/camera-and-video.md), [device-services.md](plugins/device-services.md), [iap.md](plugins/iap.md), [photo-library.md](plugins/photo-library.md), [file-dialogs-and-share.md](plugins/file-dialogs-and-share.md), [auth-and-url-launcher.md](plugins/auth-and-url-launcher.md), [charts-and-qr.md](plugins/charts-and-qr.md), [facade-plugins.md](plugins/facade-plugins.md), [i18n.md](plugins/i18n.md) — per-family edges.
- `notifications` — edges in its topic file, listed above.
- [design-system-charter.md](plugins/design-system-charter.md) — why a catalog needs no `frust-plugin` and a direct `frust` edge.

## Design-System Plugins

The shared charter and the per-catalog detail are split by subject; each topic keeps the section heading:

- [design-system-charter.md](plugins/design-system-charter.md) — production and dev dependencies, `install()`, bundled fonts, text families, `NativeTypefaces`. Read when writing or changing a catalog crate.
- [design-system-overlays.md](plugins/design-system-overlays.md) — the `overlay` seams, dismiss veto, appear-focus and exit staging. Read when changing an overlay host.
- [beui.md](plugins/beui.md) — beUI catalogs, motion and the `gpu-effects` substrate. Read when changing `frust-beui`.
- [design-system-catalogs.md](plugins/design-system-catalogs.md) — Glyph, Material, Cupertino and shadcn rows and the deferred-erasure builder. Read when changing one of those catalogs.

## Data Flow

Flows sit beside the plugin they drive, in the Data Flow section of:

- [substrate-and-charter.md](plugins/substrate-and-charter.md) — Android platform-handle init, the one public API per plugin, blocking-call guards.
- [plugin-catalog-and-distribution.md](plugins/plugin-catalog-and-distribution.md) — the plugin catalog, native-module location and wiring, Add Plugin kinds.
- [storage.md](plugins/storage.md) — database engines and transactions. [camera-and-video.md](plugins/camera-and-video.md) — preview slots, barcode decode, video sessions.
- `notifications` — event delivery, in its topic file.
- [iap.md](plugins/iap.md) — the two-phase purchase flow. [i18n.md](plugins/i18n.md) — `locales!`, detection, negotiation, formatting.
- [photo-library.md](plugins/photo-library.md) — see [photo-library-browsing.md](plugins/photo-library-browsing.md) for details, thumbnails and the change feed.
- [facade-plugins.md](plugins/facade-plugins.md) — `clean-signals-frust` component builds.

## Key Types

Each key type is a row in the Key Types section of the topic file for its plugin family. Search the
directory for the type name; [substrate-and-charter.md](plugins/substrate-and-charter.md) holds `PlatformHandleError` and `DesktopViewFactory`, and
[plugin-catalog-and-distribution.md](plugins/plugin-catalog-and-distribution.md) holds `PluginCatalog`.
