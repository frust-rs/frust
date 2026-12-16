# Controls, Components and the Theme Ladder

The built-in controls, the generic factory and listener per platform, the event vocabulary and
`NativeComponent`.

Owning crates: `plugins/native-widgets`

Read when: changing a built-in control, the dispatch runtime, the event codec, `NativeComponent` or
theme folding.

## Module Structure

| Module | Responsibility |
|--------|-----------------|
| `runtime` / `registry` | Internal type-erased dispatch engine and retained-instance registry driving the create/update/dispose/event lifecycle. Its `NativeCtx`/`NativeView` pair is real on each platform arm and a recording stand-in on a host with none, so the shared dispatch/diff/lifecycle contract is exercised by host tests on Linux/Windows/web only (each arm swaps in its own real types; the gate commands are [DEVELOPMENT.md](../DEVELOPMENT.md)'s) |
| `controls/` | The eleven built-in controls (`button`, `label`, `switch`, `slider`, `progress`, `image`, `spinner`, `date_picker`, `segmented`, `stepper`, `tab_bar`), each one file: a platform-agnostic, host-tested `Props`/`decode`/`plan` half plus one `mod platform` per arm it supports (Android's segmented rides Kotlin statics on `FrustNativeControlFactory` and reports `SELECTION` through `FrustNativeListener.reportSelection`). The button's style crosses as the `buttonStyle` key, written only when not plain, and a style change restyles the live view in place (`Restyle`; Android `buttonSetStyle`, iOS a `UIButtonConfiguration` looked up at run time, macOS bezel colours); on Android a theme fill and corner become the `MaterialButton`'s own tint and shape (`buttonSetThemedBackground`), so a restyle never tints a replaced drawable. `mod.rs` owns the four kind tables (append-only), the flat-params wire keys and the setter cost tiers |
| `events.rs` | The typed event vocabulary (`EventPayload`) and the primitive `(kind, detail)` codec every arm's listener or target packs into; the `EVENT_KIND_*` constants (1-12 and 14-17; 13 is unused) are mirrored verbatim by `FrustNativeListener.kt`'s `KIND_*` |
| `component.rs` | Public `NativeComponent` trait, `ComponentCtx`, `ListenerKinds`/`ListenerHandle`, `register_component`, and the crate-private `Bridge<C>` routing a third-party component through the same runtime as the built-in controls |
| `api/` | App-facing layer behind the default-on `frust-api` feature: `builders.rs` (the eleven builders, `NativeButtonStyle`, the refusal banner, the translucency fallback, and `native_tab_bar`'s inset-aware `TabBarSlot` — 49pt plus the window's bottom safe-area inset), `mount.rs` (`native_component`), `present.rs` (`show_native_alert`/`_into`, `show_native_sheet`/`_into`, `show_native_toast`/`_into`), `signals.rs` (events-as-signals) and `theme.rs` (theme folding) |
| `android/` (Kotlin + JNI) | The Kotlin factory/listener pair and the Rust side of their JNI exports |
| `apple/` (objc2) | The iOS factory class, `FrustNativeControlTarget`, and the iOS halves of theme ladder L1/L2 |
| `appkit/` (objc2) | The macOS `DesktopViewFactory` (`ensure_registered`), its target class, and the macOS halves of theme ladder L1/L2 |
| `coretext.rs` | Theme ladder L3's shared CoreText half (embedded bytes to `CTFontDescriptor`, latch-on-first-publish caching), compiled for both Apple arms so neither can drift from the other's typeface behaviour |
| `demo.rs` | `DemoCard`, one composite `NativeComponent` (a parent, a title and two buttons in one slot) behind the non-default `demo-components` feature — the plugin's end-to-end proof of define → register → mount → attach |

## Data Flow

- **Create/update/dispose** route through the one platform factory into the internal runtime, which
  diffs props before any platform call (an unchanged rebuild costs zero FFI crossings) and resolves
  disposal by view identity, so late or duplicate calls are no-ops. Each control's `plan` emits a
  setter only for a changed field; the controlled controls (switch, slider, segmented, stepper, date
  picker, tab bar) write the app-confirmed value back when the platform has drifted.

- **Events**: the platform listener or target fires on the main thread and routes by slot id into a
  typed payload delivered to app callbacks through signals, bypassing the core render/event system
  in [CORE_ARCHITECTURE.md](../CORE_ARCHITECTURE.md) entirely. Sixteen wire kinds cross that
  boundary, pinned against Kotlin drift by `tests/kotlin_conformance.rs` — kinds 1-8 per control,
  9-12 and 14-17 for chrome (below; 13 is unused): `CLICK`, `TOGGLED`, `VALUE_CHANGED` (1-3, all
  three arms); `DRAG_START`/`DRAG_END` (4-5, Android and iOS only — AppKit target-action carries no
  gesture phase, and macOS never synthesizes one); `SELECTION` (6, the segmented control on all
  three arms and the iOS tab bar); `DATE` (7, all three arms); `RESELECTED` (8, the iOS tab bar's
  tap on the tab the app last confirmed); `CHROME_TAB`/`CHROME_ACTION`/`CHROME_MENU`/ `CHROME_BACK`
  (9-12, decoded against the published chrome spec, not a slot);
  `CHROME_SEARCH_CHANGED`/`_SUBMITTED`/`_BEGAN`/`_ENDED` (14-17, the search field's, its text
  travelling beside the kind, never in `detail`). A Kotlin twin exists for every kind, emitted or
  not, so the two tables stay one append-only table.

- **Bare tab bar**: it never navigates. A tap reports the requested `TabId` through `on_select` (or
  `on_reselect`), the app routes, and the confirmed id comes back as props; which tab counts as
  "showing" is the app's last confirmed selection, not UIKit's highlight.

- **`NativeComponent`** reuses the built-in controls' runtime and factory, so a plugin author's
  native subtree mounts through one slot. A component attaches its platform's one listener class to
  any view it built through `ComponentCtx::attach_listener`, naming a `ListenerKinds` family (click,
  toggled, value changed); on Android that is `FrustNativeListener`, on iOS
  `FrustNativeControlTarget::attach_component`, on macOS the AppKit target's `attach_view`. Each
  attach answers a `ListenerHandle` released on drop or dispose; an attached family's event routes
  by slot id to `NativeComponent::on_event`, and an unattached family is dropped first. An event
  carries only slot id, kind and a primitive detail — never which child fired
  ([LIMITATIONS.md](../LIMITATIONS.md)'s
  `native-widgets-component-same-kind-children-indistinguishable`). `DemoCard` proves the path on
  all three arms, plus a recording host arm on Linux/Windows/web.

- **Theme ladder**: `Theme` folds into control props every frame, diff-gated, so an unchanged theme
  costs zero FFI calls (see [WIDGETS_ARCHITECTURE.md](../WIDGETS_ARCHITECTURE.md) for `Theme`
  itself). L1 is brightness: Android bakes it at construction, while both Apple arms re-pin it on
  every create and update (`overrideUserInterfaceStyle` on iOS, `NSAppearance` over the hosted
  subtree on macOS, so a culled-then-recreated control never diverges from its siblings). L2 maps
  packed ARGB colours per control — `NSSwitch` and `NSProgressIndicator` expose no tintable property
  and draw in the system accent colour, logged and no-op'd rather than faked. L3, the typeface
  ladder, resolves **per slot** (button/body): `NativeTypefaces` — a design system's attached
  `ThemeExtensions` payload — beats the platform's system font, with no design-language shortcut
  (`Theme::design_language` is never read here). Publishing is last-pair-wins and diff-gated, but
  each platform half latches its first published pair until relaunch
  ([LIMITATIONS.md](../LIMITATIONS.md)'s `native-typeface-first-publish-latch`); the two Apple
  halves share `coretext.rs`.

## Frust Parts Inside `native_scaffold`

The demo's Frust parts page (`examples/native-widgets-demo/src/pages/frust_parts.rs`) walks these
on a OnePlus 9, Android 15, 2026-12-14 (the README's Frust parts table and its re-check); no
iPhone row exists.

- **Native controls in scrolling rows.** A `native_switch` inside a scrolling list tracked its row
  at rest and through a scroll, toggled and reported, and survived ten navigation rounds. On the
  first frames of a slow scroll that collapsed the title, a native view trailed its row text by
  about a third of a row before it caught up. Where that lag matters, prefer a drawn switch from
  the active design system; keep the native one where the platform look is the point. A native
  control also shows through a frust-drawn modal over it
  (`native-controls-frust-modal-under-native-views`), and inside content moved by a paint-only
  transform it keeps its untransformed place (`native-views-under-paint-transform`).
- **Pull-to-refresh under a large title.** Pipe the scroll view's `ScrollInfo::overscroll` into
  beUI `pull_to_refresh(..).overscroll(..)` and its `ScrollInfo::offset` into `.scroll_offset(..)`;
  without the offset a downward drag over a scrolled-down page starts a refresh instead of
  scrolling. `default_physics()` clamps on Android, so there the pull comes from the direct drag
  at the top, not from overscroll. Native controls in the pulled content move with the pull.
- **A bottom action bar.** Wrap the bar in `safe_area(..).top(false).keyboard(true)`. Inside
  `native_scaffold` the body is already resized above the keyboard
  (`resize_to_avoid_keyboard`, on by default), so on Android the bar read bottom padding 0 and
  keyboard 0 and sat on the bottom navigation, and on the keyboard while it was up (gesture and
  three-button navigation). On iOS the body runs under the bars, so `safe_area` pads by the bottom
  inset at rest (not device-checked here). Read `window_insets()` to print the live values.
- **Landscape.** A pinned two-button bar under the title and tabs left a phone in landscape no
  body (Android, row 6): on a short screen hide the bar or let it scroll with the body.

## Key Types

| Type | Purpose |
|------|---------|
| `native_button` / `native_label` / `native_switch` / `native_slider` / `native_progress` / `native_image` / `native_spinner` / `native_date_picker` | The eight shared app-facing builders, each composing one `platform_view` slot |
| `NativeButtonStyle` | `native_button(..).style(..)`: `Plain`/`Prominent`/`Destructive`/`Glass`/`ProminentGlass` (the glass pair is iOS 26's, tonal and filled on Android) |
| `native_segmented` / `native_stepper` | `native_segmented` runs on iOS, macOS and Android; `native_stepper` is Apple-only (a refusal banner elsewhere) |
| `native_tab_bar` + `TabItem` / `TabId` / `TabIcon` | The iOS-only controlled bottom tab bar (a refusal banner elsewhere); an item (id, title, icon, optional selected icon, badge, enabled); the app-chosen stable tab identity it selects and reports, never an index; and an icon as encoded bytes, an SF Symbol name, or both (`AppleSymbolWithBytes`, the symbol on Apple and the bytes elsewhere) |
| `CivilDate` | Plain year/month/day value `native_date_picker` takes and its `DATE` event reports |
| `NativeComponent` (+ `ComponentCtx`) | Public trait for a plugin author to drive a native view hierarchy from Rust |
| `ListenerKinds` / `ListenerHandle` | Which event families a component attaches to a view it built, and the RAII handle releasing that attach |
| `native_component` / `register_component` | Generic define → register → mount path for a `NativeComponent` |
