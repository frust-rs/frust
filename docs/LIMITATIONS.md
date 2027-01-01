# Frust - Known Limitations

A register of accepted, known limitations an app author can actually hit —
not a bug list and not a TODO list. Open bugs and unshipped fixes are tracked
separately; this doc is for a degrade that is **measured, understood, and
deliberately shipped anyway** (accepted by the maintainers, or blocked on a documented
constraint), so it is discoverable from the docs instead of only from a gate
report or an old chat.

**Entry bar**: evidence, not suspicion. Every entry below traces to a device
gate, a review finding, or an on-device measurement — cited at the end of
each entry. Each entry has a stable id (`` `id-like-this` ``) other docs and
code comments can cite. When a limitation is fixed, delete its entry rather
than marking it resolved-in-place — this file describes current-state gaps
only.

Entries: 475

Entries live in one file per area under `docs/limitations/`, in their original order.

| Area file | Entries | Scope |
|-----------|--------:|-------|
| [limitations/android-platform.md](limitations/android-platform.md) | 22 | Android thread-local budget, native overlays, texture-bus import and first-frame costs, activity relaunches, windowing modes and foldables, the unannounced expanded state, plus Apple overlay limits. |
| [limitations/auth-session.md](limitations/auth-session.md) | 8 | The auth-session plugin: Android Custom Tabs, loopback listener and https callbacks. |
| [limitations/beui-components.md](limitations/beui-components.md) | 11 | Named gaps in the beUI component, agents and blocks catalogs: focus, consent, density, sidebar, modal back. |
| [limitations/beui-gpu-fidelity.md](limitations/beui-gpu-fidelity.md) | 6 | Not-ported components, backdrop blur, per-character text, 3D approximations and gpu_fx fidelity. |
| [limitations/camera-barcode-video.md](limitations/camera-barcode-video.md) | 12 | The camera, barcode and video plugins and hosted platform views on desktop. |
| [limitations/cli-scaffolding.md](limitations/cli-scaffolding.md) | 23 | The frust CLI/TUI scaffolding, plugin add and manifest limits, build gaps and release-graph quirks. |
| [limitations/dap.md](limitations/dap.md) | 7 | The frust-dap debug adapter and its IDE config generation. |
| [limitations/database.md](limitations/database.md) | 4 | The sqlite and turso engines and their conformance gaps. |
| [limitations/desktop-shells.md](limitations/desktop-shells.md) | 17 | Window, decoration, menu, installer, lifecycle and expanded-state accessibility limits of the macOS, Linux and Windows shells. |
| [limitations/device-connectivity-permissions.md](limitations/device-connectivity-permissions.md) | 13 | The connectivity, device-info and permissions plugins. |
| [limitations/engine-frames-gpu.md](limitations/engine-frames-gpu.md) | 18 | Frame refusal, scheduling, layers, wgpu backend quirks, external passes, window insets and adaptive layout. |
| [limitations/engine-text-glyphs.md](limitations/engine-text-glyphs.md) | 10 | Glyph and bitmap atlases, hinting, faux styles, hvgl faces, ellipsis and the font cache. |
| [limitations/file-dialogs-clipboard.md](limitations/file-dialogs-clipboard.md) | 21 | The file-dialogs and clipboard plugins on every platform. |
| [limitations/hot-reload-devtools.md](limitations/hot-reload-devtools.md) | 9 | Hot patching, the in-app devtools service, metrics, Windows hot-run constraints and the rebuild-panic notice. |
| [limitations/i18n.md](limitations/i18n.md) | 8 | Locale handling, formatting, interval and picker strings. |
| [limitations/native-widgets-chrome-presentation.md](limitations/native-widgets-chrome-presentation.md) | 24 | Native scaffold chrome, tab bar, search, alerts, sheets and toasts. |
| [limitations/native-widgets-controls.md](limitations/native-widgets-controls.md) | 10 | Native controls, typeface publishing, component listeners, density changes and platform parity gaps. |
| [limitations/network-image-models.md](limitations/network-image-models.md) | 19 | The network image view and cache, the ONNX runtime plugin and the model store. |
| [limitations/notifications.md](limitations/notifications.md) | 20 | Local notifications, actions, the headless handler, push tokens, and remote-notification forwarding and launch hooks on iOS. |
| [limitations/overlays-drag-selection.md](limitations/overlays-drag-selection.md) | 13 | Hover, overlay portal, modal dismiss, drag and file drop, selection and its toolbar, and Glyph docked-panel, palette and tooltip limits. |
| [limitations/photo-library.md](limitations/photo-library.md) | 20 | Photo library behavior common to platforms or specific to iOS and desktop. |
| [limitations/photo-library-android.md](limitations/photo-library-android.md) | 11 | Photo library behavior specific to Android. |
| [limitations/rich-text-chat.md](limitations/rich-text-chat.md) | 15 | Rich text links and selection, the Glyph chat components, and the Glyph table. |
| [limitations/scroll-physics.md](limitations/scroll-physics.md) | 21 | Scroll views, physics, overscroll, paging and nested scroll arbitration. |
| [limitations/scrolling-views-layers.md](limitations/scrolling-views-layers.md) | 16 | Keyed lists, slivers, card switcher, retained pages and backdrop blur. |
| [limitations/shadcn-material.md](limitations/shadcn-material.md) | 15 | Limits of the shadcn and Material plugin crates. |
| [limitations/shader-effects.md](limitations/shader-effects.md) | 3 | Fragment shaders (`shader_view`, `draw_shader`): a program shared by several draws, headless rendering and the first-frame warning. |
| [limitations/system-services.md](limitations/system-services.md) | 11 | App lifecycle, background tasks, UI-thread work while backgrounded and accessibility wrappers. |
| [limitations/text-input.md](limitations/text-input.md) | 20 | IME, keyboard avoidance, text fields, focus after a dialog or sheet press, selection toolbar, shortcuts, text scale, undo and stylus handwriting. |
| [limitations/text-rasterize.md](limitations/text-rasterize.md) | 7 | Text drawn into an image on the CPU: screen parity, emoji, Apple's `hvgl` fonts, decorations, size, untrusted fonts. |
| [limitations/tui-mcp.md](limitations/tui-mcp.md) | 11 | The terminal workbench and the MCP server. |
| [limitations/url-launcher-share.md](limitations/url-launcher-share.md) | 15 | The url-launcher, share, secure-storage and IAP plugins and deep-link hand-off. |
| [limitations/view-reconcile-navigation.md](limitations/view-reconcile-navigation.md) | 27 | Child sequences, focus wrappers, gesture arbitration, pen input, navigator back routing, test drivers and unheard hint and live-region speech. |
| [limitations/web-shell.md](limitations/web-shell.md) | 8 | The web shell and desktop pinch input. |

## Find an entry

Cite an id in backticks. To open one, run ``grep -rn '### `<id>`' docs/limitations/``; to find one by
topic, grep the area files for a keyword or an `**Applies to**` platform.
