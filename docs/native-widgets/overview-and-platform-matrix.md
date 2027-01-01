# Native Widgets: Overview and Platform Matrix

What the native-widgets plugin renders, its three platform arms and which control or surface each
arm supports.

Owning crates: `plugins/native-widgets`

Read when: orienting in native-widgets or checking which control, chrome or presentation a platform
supports.

## Overview

NATIVE_WIDGETS (`plugins/native-widgets`) is a platform plugin rendering real OS controls from pure
Rust: eleven built-in controls in three membership tiers (eight shared by every platform arm, two
Apple-only (segmented also on Android), one iOS-only — see *Platform Matrix*), arbitrary
plugin-authored native view hierarchies through the public `NativeComponent` trait, native
presentations — host-owned UI (an alert, native or drawn by Frust; a sheet, native on iOS/iPadOS and
Android and drawn elsewhere; a toast on iOS/iPadOS and Android)
requested imperatively and resolved to exactly one outcome, never a node in the `View` tree — and
app chrome: `native_scaffold` publishes one host-level spec (tabs, top bar, search, bottom toolbar)
that iOS and Android realise as real bars, with frust-drawn fallback bars everywhere else, one
scaffold per app. A builder whose control has no arm on the current target renders a frust-drawn
refusal banner, decided at compile time — never an empty slot.

Every control is driven through exactly one generic factory and one generic listener per platform,
in three arms:

- **Android** — the Kotlin pair `FrustNativeControlFactory` (create/update/dispose) and
  `FrustNativeListener` (every listener interface a control needs), shipped as their own Gradle
  library module and driven by four frozen JNI exports (the presenter and chrome add their own,
  below). **Mode A** by default (opaque surface, views above it); **Mode B** when the host sets
  `translucentSurface`, where the differ punches a transparent hole in the frust surface and the
  native view is composited into it.
- **iOS/iPadOS** — a Rust-registered ObjC factory class (`apple/factory.rs`, resolved by the
  embedding through `NSClassFromString`) plus one Rust target class, `FrustNativeControlTarget`
  (`apple/events.rs`), which carries every control's target-action selector and also conforms to
  `UITabBarDelegate` for the tab bar — zero Swift. The same default and opt-in as Android.
- **macOS** — one Rust `frust_plugin::desktop::DesktopViewFactory` (`appkit/factory.rs`, registered
  lazily under a `view_type` string) plus one `define_class!` target class carrying a single action
  selector (`appkit/events.rs`), hosted by `crates/frust-shell-macos`' desktop platform-view
  host. **Mode A**: the frust surface stays opaque and each native view is an AppKit sibling
  composited *above* it — no punch, no Mac Catalyst.

A new control extends the existing dispatch rather than adding per-control platform glue.
`examples/native-widgets-demo` is the plugin's showcase and device-gate vehicle — every control
beside its frust-drawn peer, one page per widget family.

See [ARCHITECTURE.md](../ARCHITECTURE.md) for how NATIVE_WIDGETS relates to the other units.

## Platform Matrix

Membership is per arm, not per vendor: `controls/mod.rs`'s `SHARED_KINDS`/`APPLE_KINDS`/
`IOS_ONLY_KINDS`/`MATERIAL_KINDS` tables are what each arm's `register_controls` registers, and
`api/builders.rs`'s `SEGMENTED_ARM`/`STEPPER_ARM`/`TAB_BAR_ARM` constants are what select a
builder's refusal banner.

| Control / surface | Android | iOS/iPadOS | macOS |
|-------------------|---------|------------|-------|
| Button, Label, Switch, Slider, ProgressBar, Image, Spinner, DatePicker (`SHARED_KINDS`) | native | native | native |
| Segmented (`APPLE_KINDS` + `MATERIAL_KINDS`) | native (`MaterialButtonToggleGroup`, Material3 theme) | native | native |
| Stepper (`APPLE_KINDS`) | refusal banner | native | native |
| TabBar (`IOS_ONLY_KINDS`) | refusal banner | native (a bare `UITabBar`) | refusal banner |
| App chrome (`native_scaffold`) | Material 3 top bar (collapsing for a large title) + AppCompat `SearchView` + bottom navigation + FAB column or floating toolbar (Material3 theme required; else fallback bars) | `UITabBarController` over `UINavigationController`s, a `UISearchController` per page | frust-drawn fallback bars |
| `NativeComponent` (incl. the `demo-components` `DemoCard`) | native | native | native |
| Alert (`show_native_alert`) | `android.app.AlertDialog` | `UIAlertController` | `NSAlert` window sheet |
| Sheet (`show_native_sheet`) | Material `BottomSheetDialog` | page sheet | drawn by Frust ([drawn-presentations.md](drawn-presentations.md)) |
| Sheet with a frust view body (`show_native_sheet_view`) | Material `BottomSheetDialog` hosting a hosted surface below the grabber and title | `PresentError::Unsupported` | `PresentError::Unsupported` |
| Toast (`show_native_toast`) | Material `Snackbar` | plugin-owned capsule view (`UIGlassEffect` on iOS 26 when asked, else a blur) | `PresentError::Unsupported` |

Desktop Linux/Windows and web have no arm at all: no native view is created, the Apple-only and
iOS-only builders render their banner, the scaffold draws fallback bars, the alert and the plain
sheet are [drawn by Frust](drawn-presentations.md) (with `frust-api` and a placed
`native_sheet_host` that has not turned drawing off, else `PresentError::Unsupported`), and the
toast and the view sheet answer `PresentError::Unsupported`. Decisions: D5 keeps the bare
`native_tab_bar` an embedded
`platform_view` slot (iOS only); D2 (no Material dependency, so no Android arm) is superseded for
chrome, sheet and segmented on Android — the module now takes Material Components — while the
stepper stays Apple-only (no framework stepper) and the bare tab bar stays refused on Android (its
chrome sibling is `native_scaffold`). The remaining refusals are
[LIMITATIONS.md](../LIMITATIONS.md)'s `native-widgets-segmented-stepper-apple-only`.
