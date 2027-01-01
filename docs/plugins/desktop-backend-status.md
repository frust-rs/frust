# Desktop Backend Status

Per-plugin desktop coverage: which plugins have a native, generic or no backend on macOS, Linux and
Windows.

Owning crates: every plugin crate

Read when: assuming a plugin works in a desktop preview or a `frust build macos|windows|linux`.

## Desktop Backend Status

Every plugin above targets Android/iOS first; desktop coverage is uneven by design, not omission —
this is the ground truth an app author needs before assuming a plugin "just works" in a desktop
preview or a `frust build macos|windows|linux`. See [CLI_ARCHITECTURE.md](../CLI_ARCHITECTURE.md)'s
Data Flow for how a plugin's desktop-lane `Contribution`s reach an assembled bundle.

| Plugin | Desktop status | Detail |
|--------|-----------------|--------|
| `shared-preferences` | generic-desktop, macOS-native on macOS | NSUserDefaults (macOS, sharing the Apple arm with iOS) / a JSON file backend (Linux, Windows) |
| `secure-storage` | generic-desktop, macOS-native on macOS | Keychain (macOS, sharing the Apple arm with iOS) / `keyring-core` + secret-service or Credential Manager (Linux, Windows); debug builds may opt into a plaintext JSON file under `data_dir()` instead, refused in release |
| `camera` | macOS-native only | AVFoundation (macOS, sharing the Apple arm with iOS); no backend at all on Linux/Windows; the texture preview (`CameraSession::preview_texture`) is implemented for every Apple target, macOS included, and no record shows it run on a Mac (implemented, not run) |
| `clipboard` | generic-desktop | `arboard` on macOS, Linux, and Windows alike — macOS shares this arm rather than its own Apple `UIPasteboard` one (UIKit-only) |
| `haptics` | unavailable-by-design | no first-class OS API to route to, on macOS, Linux, or Windows |
| `connectivity` | no-op | Linux/Windows (and web) never report; iOS and macOS share the `nw_path_monitor` arm |
| `permissions` | macOS-native for camera/microphone | `AVCaptureDevice` (macOS, sharing the Apple arm with iOS); Photos and `MediaLocation` answer `Unsupported` on macOS, and everything answers `Unsupported` on Linux, Windows and web (`permissions-photos-macos-unsupported` in [LIMITATIONS.md](../LIMITATIONS.md)) |
| `notifications` | unavailable | `Unsupported` on macOS, Linux, Windows and web; `create_channel` and `set_foreground_presentation` succeed and do nothing |
| `iap` | deferred (v1) | dependency-free, always-erroring stub on macOS, Linux, and Windows — mobile-first scope, not a capability gap (`iap-desktop-unavailable-v1` in [LIMITATIONS.md](../LIMITATIONS.md)) |
| `video-player` | macOS-native (Mode A) via the desktop platform-view host | AVPlayer (macOS, sharing the Apple arm with iOS), its `NSView` hosted above the window's content view by the desktop shell; Windows and Linux have no backend at all (`video-web-windows-linux-unavailable-v1` in [LIMITATIONS.md](../LIMITATIONS.md)); opt-in texture mode on macOS uses the shared Apple `AVPlayerItemVideoOutput` producer (32BGRA, IOSurface-backed, zero-copy `CVPixelBuffer` when the importer is installed), and Linux/Windows have none |
| `url-launcher` | generic-desktop | `xdg-open` (Linux), `open` (macOS), `ShellExecuteW` (Windows); desktop receives no deep links, so a desktop OAuth round trip goes through `frust-auth-session`'s `LoopbackSession`; native map schemes: `NoHandler` on desktop, `Maps::directions` is the https path |
| `file-dialogs` | generic-desktop | Linux: xdg-desktop-portal file chooser with a `zenity` fallback, both runtime dependencies (libdbus is loaded at runtime, nothing links at build time; `file-dialogs-linux-runtime-deps` in [LIMITATIONS.md](../LIMITATIONS.md)); macOS `NSOpenPanel`/`NSSavePanel` and Windows `IFileOpenDialog`/`IFileSaveDialog` through `rfd`; Android (Storage Access Framework) and iOS (document picker) are covered by the mobile rows above; web is unsupported (`file-dialogs-web-unsupported`) |
| `photo-library` | generic-desktop | the native file dialog through `frust-file-dialogs`, filtered to image and video extensions; returns the user's original files, never copies |
| `share` | generic-desktop, macOS-native for files | text and URLs: clipboard copy through `frust-clipboard` (`CopiedToClipboard`), no sheet; files: `NSSharingServicePicker` on macOS, `Unsupported` on Linux and Windows (`share-files-linux-windows-unsupported` in [LIMITATIONS.md](../LIMITATIONS.md)) |
| `charts` | platform-free | shared data handles plus canvas paint over the facade; no OS integration |
| `qr` | platform-free | pure encode plus canvas paint over the facade; no OS integration |
| `auth-session` | generic-desktop (loopback) plus macOS-native (custom scheme) | `ASWebAuthenticationSession` with an AppKit key-window anchor answers the custom-scheme `AuthSession::start` on macOS only (`NoHandler` on Linux/Windows); `LoopbackSession`'s RFC 8252 §7.3 listener (`127.0.0.1`, ephemeral port) plus `frust-url-launcher`'s system-browser launch backs all three desktop targets instead (exercised on Linux and Windows, 2026-10-01; `plugins/auth-session/README.md` §6 *Tested platforms*) |
| `clean-signals-frust` | platform-free | facade-tier glue with no OS integration to split by platform at all |
| `database` | platform-free | file IO via `rusqlite`/`turso`; no OS integration, so no platform split |
| `i18n` | platform-free | reaches the OS only for a `sys_locale` read; no backend split |
| `glyph` / `material` / `material-i18n` / `cupertino` / `shadcn` / `beui` | platform-free | pure widget/token crates over `frust::authoring`; no OS integration of any kind, desktop included |
| `network-image` | platform-free | reqwest over rustls/ring with `webpki-roots` on every desktop OS; the disk cache lives under `frust_paths::cache_dir()` |
| `native-widgets` (NATIVE_WIDGETS unit) | macOS-native; drawn alert and plain sheet on all three | an AppKit control arm (the eight shared controls plus `Segmented`/`Stepper`, hosted through `frust-shell-macos`'s Mode-A native-view host) and native alerts (`NSAlert` window sheets, presented independently of that host), desktop preview and bundle alike; the iOS-only `native_tab_bar` renders its refusal banner, `show_native_sheet` is drawn by Frust under a placed `native_sheet_host`, a view sheet answers `PresentError::Unsupported` and `native_scaffold` draws frust-drawn fallback bars on macOS (iOS and Android get native chrome: `UITabBarController` and Material 3 bars, the latter needing a Material3 app theme); Linux and Windows have no native-view host of their own, so native controls are unsupported there, while `show_native_alert` and `show_native_sheet` are drawn by Frust under a placed `native_sheet_host` (see [NATIVE_WIDGETS_ARCHITECTURE.md](../NATIVE_WIDGETS_ARCHITECTURE.md)) |
