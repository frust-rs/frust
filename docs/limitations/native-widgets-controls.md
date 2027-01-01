# Limitations: Native widgets: controls and components

Native controls, typeface publishing, component listeners, density changes and platform parity gaps.

### `native-typeface-first-publish-latch` — a mid-process design-system-to-design-system face swap doesn't reach native controls until relaunch

**Observed**: `plugins/native-widgets`' typeface resolution (theme ladder L3) is extension-first,
per slot, and re-publishes host-side (`api::theme`'s `PublishGuard`) whenever the active
(button, body) face pair changes — including a live design-system swap. The *platform* halves do
not follow: Android's `set_glyph_bytes` is a `OnceLock::set`, caching each resolved face object
process-wide once registration succeeds; iOS and macOS share one `coretext.rs` module (`apple`'s
`fonts` is a re-export of it, so the two Apple arms cannot drift from each other) with the same
`OnceLock`-published-bytes/cached-descriptor shape, just thread-local rather than process-wide for
the descriptor cache (`CTFontDescriptor` is not `Sync`). On all three platforms, only the *first*
(button, body) pair a process ever publishes actually reaches a native `Button`/`Label`/`Switch`.
A later design-system swap re-publishes the new bytes from the host side with no error, but the
platform keeps rendering the first system's faces until the process relaunches.

Scope: the ladder's step-3 (`Typeface::System`) arm publishes no bytes (`&[]`), and an all-empty
pair never crosses the platform seam (`publish_font_bytes`'s own skip), so an extension-less resolve
latches nothing and a subsequently installed design system's pair becomes the process's first real
publish and registers correctly. The gap is platform-side only: a **mid-process swap from one real face pair to another** (e.g. one design
system's `install()` replaced by a second's — `frust_glyph::baseline()`'s `NativeTypefaces` attach
is the one built-in byte source today, `plugins/glyph/fonts/` — publishing a fresh pair after an
extension-only pair already latched; there is no design-language shortcut in the ladder to special
case here, see NATIVE_WIDGETS_ARCHITECTURE.md's theme ladder) still does not re-register on device
until relaunch.
A half-filled extension (one slot real, one slot `System`) is not itself a new instance of this
gap — the empty slot resolves to `System` in that same resolve, so nothing ever asks the platform
half to register bytes for it; the gap only resurfaces if a *later* resolve wants real bytes for
that same slot, which is the ordinary swap case above.

**Applies to**: the platform halves of the typeface ladder on Android, iOS, **and macOS** — the
AppKit arm resolves L3 through the same `coretext.rs` module the iOS arm re-exports
(`plugins/native-widgets/src/appkit/mod.rs`'s module doc, "L3's CoreText half is the shared
`crate::coretext`"), so a mid-process design-system swap latches on macOS exactly as it does on
iOS.

**Why accepted**: widening the platform halves to re-register on a swap is a platform-side change
with its own device gate, not a host-side one — deferred rather than blocking this feature.
**Also owed**: custom-face rendering (either system's) has never been exercised on real Android/iOS
hardware — this entry covers both the swap gap and that outstanding device gate.

**Evidence**: `plugins/native-widgets/src/api/theme.rs`'s module doc ("Publishing: last-pair-wins,
not once-per-process" and "System publishes nothing"); `plugins/native-widgets/src/android/fonts.rs`
module doc (`OnceLock`/process-wide cache notes); `plugins/native-widgets/src/coretext.rs`'s module
doc (the shared-module rationale and the thread-local descriptor cache, consumed identically by
`crate::apple::fonts`' iOS re-export and `crate::appkit`'s macOS call sites).

### `native-widgets-macos-image-cover-letterboxes` — `Fit::Cover` degrades to a letterbox on macOS instead of cropping

**Observed**: `native_image`'s `Fit::Cover` means "fill the box, keep aspect, crop the overflow" —
Android's `ScaleType.CENTER_CROP` and iOS's `UIViewContentMode.ScaleAspectFill` (plus a
`clipsToBounds` normalization) both implement it exactly. `NSImageScaling` has no equivalent
constant: the only scale-and-keep-aspect option, `ScaleProportionallyUpOrDown`, fits the whole
image inside the box rather than cropping the overflow. The macOS arm maps `Fit::Cover` to that
same constant it uses for `Fit::Contain`, so a `Cover`-fit image on macOS is letterboxed (visible
background around the shorter axis) rather than cropped to fill — the only one of the four `Fit`
variants where macOS's rendered result differs from Android's and iOS's.

**Why accepted**: a real crop-and-fill needs custom drawing (`NSImageScaling` has no primitive for
it), which this control does not do — a platform capability gap recorded per-platform rather than
corrected onto the platform that lacks it (`docs/PLUGINS_CODE_STANDARDS.md`'s Plugin Conventions).

**Evidence**: `plugins/native-widgets/src/controls/image.rs`'s `Fit::image_scaling` doc and its
`NSImageScaling` mapping table (the `Fit::Cover` row explicitly marked "Degraded, not equivalent").

### `native-widgets-macos-slider-no-drag-edges` — `DragStart`/`DragEnd` are never emitted by `native_slider` on macOS

**Observed**: Android (`onStart/StopTrackingTouch`) and iOS (`TouchDown`/`TouchUpInside|Outside`
UIKit control events) both report a slider drag's gesture edges; macOS's `NSSlider` target-action
has no counterpart — an `NSControl` sends its one action on every drag step with no phase
information, so `FrustNativeControlTarget::detail_for` refuses `EVENT_KIND_DRAG_START`/
`EVENT_KIND_DRAG_END` outright rather than guessing one from the value stream. `native_slider` on
macOS therefore only ever delivers `ValueChanged` events; an app whose slider handler relies on
`DragStart`/`DragEnd` (e.g. to suspend other work while scrubbing) sees no signal at all on macOS.

**Why accepted**: recovering the edges would need inspecting `NSApp.currentEvent`'s type inside the
action or overriding `NSSliderCell`'s tracking methods — a new `NSEvent` dependency and a second
target-action class — and a synthesized edge from the value stream alone would be a guess, worse
than an honest absence.

**Evidence**: `plugins/native-widgets/src/appkit/events.rs`'s module doc ("Drag start/end are never
emitted on macOS") and its `the_drag_edges_are_refused_never_synthesized` test;
`plugins/native-widgets/src/controls/slider.rs`'s macOS `platform` module doc ("Which event kinds
this arm emits").

### `native-widgets-macos-imageio-dyld-shadow` — `native_image` silently shows nothing when the host process's ImageIO codecs are DYLD-shadowed

**Observed**: when the running process's `DYLD_LIBRARY_PATH` has replaced one of ImageIO's private
codec dylibs (see [DEVELOPMENT.md](../DEVELOPMENT.md)'s Known Issues for the mechanism and the
developer-side fix), `native_image`'s macOS arm detects the shadow once and refuses every later
`NSImage` decode rather than crashing the process: the slot's view is left empty, and exactly one
process-wide warning names the shadowing file. An app has no API-level way to detect this
degrade — it looks identical to an ordinary undecodable-payload result, the same empty-view
degrade every arm already gives a bad image (`BitmapFactory.decodeByteArray`/`UIImage.imageWithData:`
failing return the same clear-and-warn outcome) — so a QA pass on a contaminated dev machine can
read as "images don't work" with no code-level cause.

**Why accepted**: the alternative is letting the process SIGBUS on first decode, which is strictly
worse; fixing the shadow is a developer-environment problem outside this plugin's own control
(`DEVELOPMENT.md`'s workaround), and the degrade-not-crash contract matches every other undecodable-
payload case this control already handles.

**Evidence**: `plugins/native-widgets/src/controls/image.rs`'s macOS `platform` module doc
("`DYLD_LIBRARY_PATH` can take ImageIO's codecs away") and its `shadowed_codec`/`shadowing_file`
functions and their host tests.

### `native-widgets-segmented-stepper-apple-only` — `native_stepper` is Apple-only; `native_segmented` and `show_native_sheet` have Android arms, `native_tab_bar` stays iOS-only

**Observed**: `native_stepper` is registered in `APPLE_KINDS`
(`plugins/native-widgets/src/controls/mod.rs`), not `SHARED_KINDS`/`MATERIAL_KINDS` — it has no
Android `NativeWidget` impl, nor a Linux/Windows/web one; Android's framework has no
increment/decrement control and a composite (two `ImageButton`s plus a `TextView`) is a named
follow-up. `native_segmented` is in both `MATERIAL_KINDS` (Android: `MaterialButtonToggleGroup`) and
`APPLE_KINDS`; `show_native_sheet` has an Android arm (`present::android_sheet`, a
`BottomSheetDialog`) beside iOS's. Each app-facing builder resolves the rest at compile time:
`SEGMENTED_ARM` is `true` on iOS/macOS/Android and `STEPPER_ARM` on iOS/macOS only
(`plugins/native-widgets/src/api/builders.rs`); elsewhere the builder renders the frust-drawn
`RefusalBanner` naming the missing arm. The sheet has no native arm on macOS, Linux, Windows and
web: there a plain sheet is drawn by Frust (`present::drawn`) under a placed `native_sheet_host`
with the `frust-api` feature, and resolves `PresentError::Unsupported` without either or with the
host's `drawn_presentations(false)`; a view sheet
is `PresentError::Unsupported` there. `native_tab_bar` (a bare
`UITabBar`, `IOS_ONLY_KINDS`) is still iOS-only — macOS has no bottom-tab idiom; on
Android the tab bar is the chrome's `BottomNavigationView` (`native_scaffold`), not this control.

The Android sheet has one draggable half ratio: `BottomSheetBehavior` holds a single half-expanded
ratio, so of several half detents the user drags between the selected (else smallest) one and the
full height (`SheetHandle::select_detent` reaches the others); `largest_undimmed` and
`scrolling_expands` are ignored (the dialog dims at every height, the scroll view always hands
nested scrolls to the behavior). The presentation slots are the same as on iOS: one sheet and one
alert above it, with a second sheet, a second alert or a sheet while an alert is live refused
`PresentError::Busy`. Only a presentation whose caller dropped its future is displaced: a new
request takes that abandoned dialog down first and resolves its abandoned resolver.

**Why accepted**: the stepper composite is follow-up work, no Linux/Windows/web arm exists for the
segmented control, and no native sheet arm exists for those targets or macOS (a macOS `NSPopover`
arm is follow-up; the drawn sheet stands in); the compile-time refusal covers every such control
target uniformly. The Android embedding ships AndroidX and the plugin's
Gradle module takes Material Components (`com.google.android.material:material`, the pin row in
`docs/plugins/pins-native-widgets.md`), whose theme requirement is
`native-chrome-android-material3-theme-required`.

**Evidence**: `plugins/native-widgets/src/controls/mod.rs`'s kind tables and their source-scanning
parity test; `controls/segmented.rs`'s *The Android arm*, `controls/stepper.rs`'s
module doc and `controls/tab_bar.rs`'s *No macOS arm, no Android arm*;
`api/builders.rs`'s `SEGMENTED_ARM`/`STEPPER_ARM`/`TAB_BAR_ARM`; `present/mod.rs`'s *Platform arms*,
`present/android_sheet.rs` and `present/drawn.rs`; `plugins/native-widgets/README.md`'s controls table.

### `native-widgets-component-same-kind-children-indistinguishable` — a `NativeComponent` cannot tell two same-family children's events apart

**Observed**: `ComponentCtx::attach_listener` binds a view to the slot's own id and a
`ListenerKinds` family (click, toggled, value changed); the event it later delivers to
`NativeComponent::on_event` is a `NativeEvent` carrying only a `kind` and a primitive `detail` — no
view or child identity (`plugins/native-widgets/src/component.rs`). Two children of the same
component attached for the same family therefore report identically: a click is `(KIND_CLICK, 0)`
whichever child produced it, so `on_event` cannot distinguish them. The shipped `DemoCard` (this
plugin's own non-default `demo-components` feature) demonstrates the consequence directly: its
**secondary** button is deliberately left unwired, because wiring both buttons to `CLICK` would
make their events indistinguishable — only the primary button's clicks are attached and forwarded.

**Applies to**: any `NativeComponent` implementor that attaches more than one child to the same
`ListenerKinds` family. The documented escape is to give each child a distinct family, or to mount
each as its own slot (a separate `NativeComponent`/builder) rather than as children of one.

**Why accepted**: `NativeEvent`'s wire shape is the same `(slotId, kind, detail)` triple every
built-in control's listener already uses (`crate::events`) — widening it to carry a child/view
identity would mean a new field on the shared wire and every listener class, not a
`NativeComponent`-only fix, and no production component has needed to tell same-family children
apart yet.

**Evidence**: `plugins/native-widgets/src/component.rs`'s `Bridge::on_event` doc comment (the event
gate, and its note that a fabricated id naming a slot that attached a family is "indistinguishable
from the real listener — the runtime asks nothing about which object fired") and `NativeEvent`'s
`kind`/`detail` fields (no view identity); `plugins/native-widgets/src/demo.rs`'s module doc,
*Event wiring: the primary button reports its clicks* (the secondary button is deliberately left
unwired because "two children attached for the same family are indistinguishable in `on_event`").

### `native-widgets-android-date-picker-range` — Android's `DatePicker` resolves a missing bound to its own 1900–2100 range and clamps into it; the Apple arms do not

**Observed**: `android.widget.DatePicker`'s documented default and usable range is 1900-01-01
through 2100-12-31 (`date_picker.rs`'s Android `platform::BOUNDS`, built from `PLATFORM_MIN`/
`PLATFORM_MAX`). A missing `min`/`max` resolves to that range on Android and to this crate's own
unbounded `CivilDate::MIN`/`CivilDate::MAX` on iOS/macOS (`Bounds::APPLE`). At plan time
(`Bounds::effective_range`, called from `DatePickerProps::plan`), an explicit bound outside the
calling arm's own range — or a date outside the resolved range — is clamped into it, never left to
reach a platform setter as an out-of-range or inverted pair; `warn_if_clamped` logs one warning per
process — a static once-guard, the same shape as the stepper's non-positive-step warning — naming
the first offending slot, the clamped values, and the arm's range. On Android the initial date
handed to `DatePicker.init` is the same effective (clamped) date the plan uses for `updateDate`,
through `DatePickerProps::effective_date`. Because this clamp is arm-resolved rather than the
platform-agnostic clamp `DatePickerProps::decode` already applies to an explicit `min > max`, an
app that sets, say, a minimum date after 2100 gets a single-day range on Android (the floor
collapses onto the ceiling) while iOS/macOS honour the same value unclamped.

**Applies to**: `native_date_picker`'s `min`/`max` builders (`NativeDatePickerView::min`/`max`) on
Android specifically; iOS and macOS resolve the same bounds unbounded.

**Why accepted**: the range is the framework's own — `DatePicker`'s calendar/spinner presentation
sizes itself from `max - min` — and never handing it an inverted or out-of-range pair is the safe,
Apple-first contract this crate commits to elsewhere (module doc's *Range*): clamp to what the
platform will actually hold rather than asking it to reject or silently reinterpret an illegal
range.

**Evidence**: `plugins/native-widgets/src/controls/date_picker.rs` — `Bounds::APPLE`, the Android
`platform::BOUNDS`/`PLATFORM_MIN`/`PLATFORM_MAX`, `Bounds::effective_range`, `DatePickerProps::plan`,
`warn_if_clamped`, the module doc's *Range* section, and the tests
`an_explicit_min_above_androids_ceiling_clamps_the_bound_and_the_date`,
`an_explicit_max_below_androids_floor_clamps_the_bound`, and
`the_same_out_of_androids_range_bounds_are_not_clamped_on_apple`; `plugins/native-widgets/src/api/builders.rs`'s
`NativeDatePickerView::min`/`max` rustdoc.

**Workaround**: keep app-supplied bounds inside 1900-01-01..2100-12-31 where Android matters.

### `native-controls-frust-modal-under-native-views` — a frust-drawn modal over native controls shows them through it unless `FRUST_OVERLAYS` is on

**Observed**: a beUI `bottom_sheet`, dialog or scrim is frust paint, and a native control (a
`native_switch`, a field) is a platform view above the frust surface in Mode A. Frust paint recorded
after a slot reaches the screen above that slot's view only through overlay surfaces, which
`FRUST_OVERLAYS` turns on and which is off by default. With it off the controls stay drawn on top of
the modal's scrim (whether a tap on one reaches the control was not checked). On the 2026-12-14
Frust parts page
(OnePlus 9, Android 15) the eight native switches stayed on top of the open bottom sheet's scrim.

**Applies to**: any frust paint recorded after a hosted native view's slot (a modal, popover or
scrim over native controls, or controls drawn over a video or camera picture), on a Mode A surface (macOS always, Android by default, iOS when its host is opaque) while
`FRUST_OVERLAYS` is off; a Mode B surface already shows frust paint above the native views.

**Why accepted**: the overlay path is the one mechanism that can paint frust content above a native
view, and it is opt-in while its cost and the Android ordering limit
(`android-overlays-cover-later-slots`) are open. Apps avoid the case by presenting a native alert
or (on Android and iOS) a native sheet, a pushed page, or a modal over a page with no native controls.

**Trigger for removal**: overlays on by default, or a modal path that hides the slots under it.

**Evidence**: `examples/native-widgets-demo/README.md`, the 2026-12-14 Frust parts table, row 5
(and its re-check paragraph, which leaves row 5 unchanged) and the iPhone 13 mini Mode B table of
2026-12-15, row 5, where no native switch is drawn over the sheet; `docs/native-widgets/composition-modes.md`
(Overlays).

### `native-views-under-paint-transform` — native views, input shields and IME rects inside content drawn under a paint-only scene transform publish untransformed rects

**Observed**: `ChildPod::set_transform` places a child under an `Affine` for paint, hit tests and
events, but window-space rects reported from `paint` are not mapped. A native view slot, an input
shield or an IME rect inside such content is therefore published where the content would sit
untransformed, so it does not follow the transform (a Hero flight, a `Switcher` transition, an
`Animated` offset, any `push_transform` around content). beUI `pull_to_refresh` no longer has this
gap: native views inside the pulled content follow the pull.

**Applies to**: native controls, platform views and text fields inside content moved by a
paint-only transform.

**Why accepted**: mapping reported rects needs the accumulated transform at every publisher; the
pull-to-refresh case was fixed on its own and the general path has not been.

**Trigger for removal**: window-space rects reported from `paint` are mapped through the
accumulated transform.

**Evidence**: `crates/frust-core/src/widget.rs`, the `ChildPod::set_transform` doc;
`examples/native-widgets-demo/README.md`, the re-check of rows 1 and 4 (the switches track the pull).

### `native-widgets-android-density-fixed-at-creation` — Android native controls and chrome bars keep the sizes of the density they were created at

**Observed**: views built by the native-widgets plugin turn dp into pixels once, when they are
created. A display-size change, or a move to a display of another density, no longer recreates the
activity, so paddings, icons, bar metrics and corner radii keep the old pixel sizes while the slot
around them is resized correctly. The themed corner radius goes further: the plugin caches the first
density it reads for the whole process, so a control created after the change uses the old one too.

**Applies to**: `frust-native-widgets` controls and `native_scaffold` chrome on Android, after a
density change that does not recreate the activity.

**Workaround**: for a control, remove it from the tree and add it again when `WindowMetrics::scale`
changes; its corner radius is corrected only by a new process.

**Why accepted**: not built; a density change used to recreate the activity, and the views with it.

**Trigger for removal**: the plugin re-applies its sizes from `onConfigurationChanged`.

**Evidence**: `plugins/native-widgets/src/android/theme.rs` (`DENSITY`, `dp_to_px`);
`plugins/native-widgets/platform/android/src/main/kotlin/dev/frust/nativewidgets/FrustNativeChrome.kt`
(`dp`).

### `native-sheet-drawn-fallback-no-detents` — the Frust-drawn plain sheet has no detents and no swipe to dismiss

**Observed**: on macOS, Linux, Windows and web, `show_native_sheet` is drawn by Frust as one panel at
the bottom of the window, as tall as its content up to 85 percent of the window's height.
`SheetSpec`'s `detents`, `selected`, `grabber`, `scrolling_expands`, `largest_undimmed`, `tint`,
`dark` and `on_detent` have no effect, `SheetHandle::select_detent` does nothing and logs once, a
drag does not dismiss the sheet, and Tab does not scroll an off-screen button into view.

**Applies to**: `show_native_sheet`/`show_native_sheet_into` on macOS, Linux, Windows and web, with a
`native_sheet_host` placed.

**Why accepted**: the drawn sheet stands in where no native sheet arm exists; it follows the app's
Frust theme and does not imitate a platform sheet.

**Workaround**: do not depend on a detent or a swipe there; give the sheet a row that closes it.

**Evidence**: `plugins/native-widgets/src/present/drawn.rs`'s module doc, *The sheet*, and its
`SheetArm::select_detent`; host tests, and on macOS one dark-theme window run ([manual-tests-desktop.md](../shells/manual-tests-desktop.md)); not run on Linux, Windows or in a browser.

### `native-sheet-content-detent-android-medium` — `Detent::Content` behaves as `Medium` on Android

**Observed**: on Android a sheet asked for `Detent::Content` rests half expanded, as `Detent::Medium` does; it is not sized to its content. Not run on an Android device.

**Applies to**: `show_native_sheet` and `show_native_sheet_view` on Android.

**Workaround**: use `Detent::Custom(f)` with a fraction that fits the content.

**Why accepted**: Material's bottom sheet has no content-sized half state in the arm's mapping.

**Trigger for removal**: a content-sized state in the Android sheet arm.

**Evidence**: `plugins/native-widgets/src/present/mod.rs` (`wire::sheet_state`); `plugins/native-widgets/src/present/android_sheet.rs`'s module doc, the `detents` row.

### `native-sheet-ground-see-through-ios-27` — a native sheet's ground is see-through on iOS 27.2

**Observed**: on iOS 27.2 the ground of a native sheet is see-through. Seen on an iPhone 13 mini and an iPhone 18 Pro simulator, both with the filled-button change and at the commit before it. Not fixed.

**Applies to**: native sheets on iOS 27.2. Other iOS versions were not checked.

**Workaround**: none verified.

**Why accepted**: not fixed; it was already there before the sheet's buttons and detents changed.

**Trigger for removal**: a sheet ground that is opaque on iOS 27.2.

**Evidence**: (2027-01-01) screenshots of `show_native_sheet` on both devices; commits `3cf537524` and `ace0f3226`.
