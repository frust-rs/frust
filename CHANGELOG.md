# Changelog

All notable changes to Frust are recorded here, newest first, in the
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) shape. GitHub release notes are copied
from the section for the tag (see [docs/RELEASING.md](docs/RELEASING.md)).

**Versioning.** Frust is pre-1.0 and in alpha. A 0.x.y patch may contain source-breaking and
behaviour-changing entries. Every such entry is listed under Breaking in that release's section,
with its migration, and named in the release summary. To avoid surprises, pin an exact version
(`version = "=0.6.11"`, the version you tested) on the facade and on every frust plugin crate, which
share one version. Or commit `Cargo.lock` and read the Breaking block before running
`cargo update`. The full rule is in [docs/RELEASING.md](docs/RELEASING.md) § Versioning.

## Unreleased

### Breaking

- `frust-scene`: `Command::ShaderQuad` has a new field, `params: ShaderParams`. Code that builds the
  command itself must add `params: ShaderParams::default()`; code that matches it with every field
  named must add `params` or `..`. Drawing through `draw_shader` is unchanged.
- `frust-gpu`: `ShaderEffects::encode_pass` takes a last argument, `params: [f32; 8]`. Pass
  `[0.0; 8]` for the previous behaviour.
- `frust-beui`: a disabled `pull_to_refresh` now turns off the pull only and passes every event to
  its content. Before, a disabled container passed its content nothing. An app that used
  `disabled(true)` to keep presses off the content wraps that content in `ignore_pointer(..)`.
- `frust-beui`: in the command palette, Home and End move through the list and no longer reach the
  query field, with or without Shift, so they do not move the caret or select there. The left and
  right arrows still do.
- Android: a semantics `hint` is now exposed to assistive technology. A text field gets it as hint
  text. A node that is itself a live region is left unchanged (a node inside one keeps its hint), and
  so is a node with children and no label or text of its own. Any other node gets ", <hint>"
  appended to its content description (the hint alone when the node has no label or text). A UI
  test that matches a content description exactly must match the label as a prefix or include the
  hint. What TalkBack speaks was not heard on a device.
- `frust-widgets`: a drag source no longer publishes the hint "Press Enter to lift" on Android and
  iOS. Other targets still publish it.
  Migration: a UI test on those targets that expects that description on a drag source drops it.
- `frust-widgets`: once a `GestureDetector`'s vertical or horizontal drag is recognised, enclosing
  scroll surfaces on the other axis are held off until the press ends. Before, drift past the
  scroll's slop took the press and cancelled the drag. This affects a press where a child's vertical
  or horizontal drag was already recognised inside a scroll view on the other axis. Three cases are
  unchanged: a surface on the drag's own axis, a pan recogniser, and one move that crosses both
  slops, which the scroll surface still takes. Code that relied on the scroll taking over should use
  a pan recogniser (`on_pan_update`), which holds nothing off.
- `frust-widgets`: `scroll_view` and `custom_scroll_view` now call `on_scroll` once more when the
  fling, spring-back or settle a release started comes to rest, with the at-rest position
  (`overscroll` 0), on the next frame and without waiting for input. An `on_scroll` handler that
  assumed it only ran during input now also runs after each settle.
  Migration: a handler that must act only on movement should ignore a call whose position equals
  the last one it saw.
- `frust-beui`: `pull_to_refresh` now calls `on_refresh` when a pull shown through `overscroll(..)`
  is released at or past the threshold. Before, that route never refreshed. The release must be an
  `Up` ending a press during which the overscroll went further past the top, while the container is
  enabled and not already refreshing; a `Cancel` never refreshes. The surface reporting the
  overscroll must be inside the container.
  Migration: an app that already starts its own refresh when such a pull is released should drop
  that, or it refreshes twice.
- `frust-native-widgets`: with the `frust-api` feature and a `native_sheet_host` placed,
  `show_native_alert` on Linux, Windows and web and `show_native_sheet` on macOS, Linux, Windows and
  web no longer resolve `PresentError::Unsupported`; Frust draws the dialog and it resolves like a
  native one. A view sheet (`show_native_sheet_view`) is still `Unsupported` there.
  Migration: an app that used that error to skip a confirm on desktop now shows one. To keep the
  old behaviour, place the host as `native_sheet_host(child).drawn_presentations(false)`.
- `frust-native-widgets`: `Detent` has a new variant, `Content`.
  Migration: code that matches `Detent` exhaustively adds an arm.
- `frust-native-widgets` (iOS): a native sheet's action rows are now filled buttons (`Default` in
  the sheet's tint, `Destructive` in system red) and a tinted `Cancel`, which takes the sheet's
  tint instead of the secondary label colour.
  Migration: no code change; redo any screenshot baseline of a sheet, and check that the sheet's
  `tint` reads well as a button fill.
- `frust-models`: a download now retries a 429 or 503 by itself before reporting the error. The file
  request is repeated with the same range after the server's `Retry-After`, or 2 s doubling, each
  wait held between 1 s and 300 s, and the sixth such answer for one file fails with the same error
  as before. While it waits the job stays busy and sends `DownloadEvent::Waiting`.
  `HubError::RateLimited::retry_after` is now also filled from a date-valued `Retry-After`, on
  listing calls too, which are still not retried.
  Migration: code that retried these errors itself should drop that, or count the waits against its
  own limit; call `DownloadHandle::cancel` to give up sooner.
- `frust-models`: a download whose files all have a declared size now fails before its first file
  request with `ModelsError::NotEnoughSpace` when the bytes left to fetch, plus the larger of 64 MiB
  and 1 percent, exceed the volume's free space, including where they alone would have fitted.
  Migration: handle it as a full disk, and keep that margin free.
- `frust-models`: a `ModelId` component ending in `.frust-verify.json` is now refused.
  Migration: rename such a file before using it as a model.

### Added

- `frust-native-widgets`: `Detent::Content`, a sheet height that follows its content on iOS 16 and
  later, up to the largest height the sheet can take. Below iOS 16, and for a sheet with a Frust
  body, it is `Detent::Medium`; Android treats it as `Detent::Medium`.
- `frust-widgets` and the facade: `authoring::DragHoldTrack` lets a custom widget hold off the
  scroll surfaces across its drag once the drag has passed the touch slop, as `GestureDetector` and
  the sliders do.
- CLI: `frust doctor` has an iOS bundle name row. It warns when an app's `CFBundleName` is still
  `$(PRODUCT_NAME)`, which system prompts show as "Runner".
- `frust-glyph`: `AppBarView::fill` replaces the app bar's base fill.
- `frust-glyph`: `TabChipStyle` and `TabChipsView::style`; `TabChipStyle::Detached` draws separate,
  bordered chips and marks the selected one with a border in the selection tone's colour and a
  translucent fill, so it shows on a sheet. The default is unchanged.
- `frust-file-dialogs`: `FolderGrant::added_access` and `AddedAccess` report what a folder pick
  newly took, and `FolderGrant::release_added_write` gives back only the write access of it.
- `frust-widgets` and the facade: `SemanticsView::live` marks a live region, with the `Live`
  re-export.
- `frust-native-widgets`: `SheetSpec::background` and `SheetSpec::with_background(argb)` paint an OS
  sheet's own ground, which shows around a body that does not reach the sheet's edges (the grabber's
  band and the bottom safe area). Unset, the system's sheet colour stays.
- `frust-scene` and `frust-core`: a shader draw can carry eight `f32` values chosen by the app.
  `draw_shader_with(&program, dest, time, params)` on `SceneBuilder` and `PaintScene` takes a
  `ShaderParams` (`ShaderParams::new([..])`, or `ShaderParams::default().with(index, value)`), and
  the fragment source reads value `i` as `frust_u.params[i / 4][i % 4]`. `draw_shader` passes zeros,
  and existing shader sources compile and draw as before. When one program is drawn more than once
  in a frame, every draw shows the `time` and `params` of the first one that is rendered; use a
  second `ShaderProgram` to show different values at the same time.
- `frust-widgets` and the facade: `shader_view(program)`, a widget that fills its box with a
  fragment shader. `.set_float(index, value)` sets one of the eight values, `.animating(bool)` runs
  or holds the time (uncalled, it runs unless the platform asks for reduced motion), `.time(seconds)`
  picks the still frame and `.time_scale(scale)` the speed. It animates at the theme's cosmetic loop
  rate (30 Hz by default); `.unpaced(true)` asks for every display frame. `frust::{shader_view,
  ShaderView, ShaderProgram, ShaderParams}` are exported, and `frust::authoring::scene` gains
  `ShaderParams`.
- `frust-widgets`: `text_input(..).caret_color(color)` and `.selection_color(color)` override one
  field's caret and selection highlight, for example on a light field in a dark theme. The selection
  colour is used as given, so choose its alpha. A disabled field dims both. Unset, the colours are
  unchanged.
- `frust-native-widgets`: the feature `test-support`, for tests only (it also turns on the facade's
  `test-support`). Its `testing` module lets a host test mount a `native_scaffold` and read what it
  published, or that it was refused (`install_test_chrome`, `TestChrome`, `ChromeSnapshot`,
  `ScaffoldPublish`, `is_test_chrome_installed`).
- `frust` CLI: a warning on `frust doctor`, `frust build` and `frust run` when the app's `Cargo.lock`
  resolves another `frust-ui` version than the CLI's. It never fails a command.
- `frust-beui`: the command palette takes Home, End, PageUp and PageDown to move through its list
  (see Breaking for Home and End in the query field).
- `frust` and `frust-core`: `set_rebuild_failure_notice` replaces the notice shown after a panic
  during a build or rebuild, with `RebuildFailure` and `RebuildStage` describing the panic. Also
  `RenderRoot::rebuild_failure` and `WidgetTree::remove_root` (`frust-core`),
  `AppTree::rebuild_failure` and `contain_first_rebuild` (`frust-shell-common`).
- `frust-device-info`: `thermal_state` and `ThermalState` (`Nominal`, `Fair`, `Serious`, `Critical`),
  `low_power_mode`, and `device_model` with `DeviceModel` (manufacturer, model and, on Android 12
  and later, SoC manufacturer and model). Each is a reading taken when called, with no event and no
  permission; Linux, Windows and web answer `None`.
- `frust-photo-library`: `PhotoLibrary::auxiliary_images` (iOS, `library` feature) and
  `PhotoLibrary::auxiliary_images_in_file` (iOS and macOS) read the depth, disparity, portrait
  matte and semantic matte planes a photo file carries, as stored. Both take
  `&MetadataOptions` after the asset id or path and return
  `Result<AuxiliaryImages, PhotoError>`: `images` holds the planes read and `skipped` those present
  but not returned, each with a `SkipReason` (`UnsupportedFormat`, `Malformed`, `TooLarge`). A
  plane over `MAX_PLANE_BYTES` (128 MiB), or past `MAX_TOTAL_PLANE_BYTES` (256 MiB) for the call,
  is `TooLarge`; those bound what the crate copies and returns, not ImageIO's own decode. Also new:
  `AuxiliaryImage`, `AuxiliaryKind`, `SemanticMatteKind`, `AuxiliaryFormat` and
  `SkippedAuxiliary`. Other platforms answer `PhotoError::Unsupported`.
- `frust`: `set_status_bar_style`, `status_bar_style` and `StatusBarStyle` (`FollowTheme`,
  `LightIcons`, `DarkIcons`) choose the colour of the status bar's icons on Android and iOS, apart
  from the theme's brightness; desktop and web ignore it. Checked on an Android phone with a dark
  theme, not on iOS.
- `frust-native-widgets`: a Frust-drawn alert (Linux, Windows, web) and plain sheet (macOS, Linux,
  Windows, web) where no native one exists, behind `frust-api` and mounted by `native_sheet_host`.
  They follow the app's theme. The drawn sheet has no detents, and `SheetHandle::select_detent`
  does nothing on it. The drawn sheet was run in a macOS window (dark theme only); the drawn alert
  was not run, and neither was run on Linux, Windows or in a browser.
- `frust-native-widgets`: `NativeSheetHost::drawn_presentations` turns the drawn alert and plain
  sheet off (on by default). View sheets are unaffected, and it does nothing on Android and iOS.
- `frust-models`: `ModelStore::import_moving` and `import_verified_moving` import a file and consume
  the source, renaming it on the store's volume instead of copying it.
- `frust-models`: `ModelStore::verify` and `verify_fresh`, with `Verification` (`Verified`,
  `Unverifiable`, `Mismatch`), re-check a stored file against its manifest; `verify` caches the
  result by size and modification time.
- `frust-models`: `HubClient::bundle_size`, `DownloadRequest::total_size` and
  `Downloader::probe_size` give a download's size before it starts.
- `frust-models`: `ModelsError::NotEnoughSpace`, `DownloadEvent::Waiting` and
  `DownloadTracker::retry_in` (see Breaking).
- `frust-onnx`: `SessionOptions::with_untrusted` (field `untrusted`) with `UntrustedLimits`, and
  `OnnxError::TooLarge` and `DeadlineExceeded`, limit a model's size, tensor sizes and run time on
  the CPU. A model that references external data is refused with `OnnxError::Load`. It is not a
  sandbox (see the plugin README).
- `frust-onnx`: `VisionModels::require_verified` and `VisionHandle::require_verified` (off by
  default), with `OnnxError::ModelMismatch` and `ModelUnverifiable`.
- `frust-onnx`: `Accelerator::Nnapi` and `Provider::Nnapi` (arm64 Android, only when asked for,
  unmeasured; NNAPI is deprecated from Android 15), and `VisionModels::accelerator` and
  `set_accelerator`.
- `frust-onnx`: `VisionModels::segment_subject_raw` and `RawPlane` give the subject plane before it
  is rescaled, with the model output's extremes.
- `frust-onnx`: `VisionCancel`, the `segment_subject_with`, `segment_subject_raw_with`,
  `estimate_depth_with` and `detect_faces_with` variants, and `VisionHandle::cancel`. A cancel takes
  effect at a node boundary.

### Changed

- CLI: a failed signed `frust build ios` or `frust build ipa` now appends a note to the error when
  `xcodebuild`'s output names a recognised provisioning cause (no Apple account, a profile missing a
  capability or entitlement, no matching profile), with the way forward.
- CLI: the version warning of `frust build` and `frust run` is stronger when the CLI and the
  app's `frust-ui` are from different `major.minor` series. A lock version that is not a semantic
  version is reported as unknown and never printed into the suggested install command. A
  workspace path listed in both `members` and `exclude` counts as a member, as in cargo.
- CLI: `frust run` given a project directory uses it on every lane, including watch, the desktop
  fallback and the device prompt. The desktop `cargo run` is started in that directory.
- `frust-widgets`: a child list in `column`, `row`, `grid` or `wrap` may mix keyed and unkeyed
  children. Before, a mixed list asserted on its first rebuild in debug builds, and in release
  builds matched every child by position, ignoring its keys. Now keyed children are matched by key
  and unkeyed children by their order among themselves, and the unkeyed ones drop a held press and
  focus by the same rule as an unkeyed list. An app with such a list sees its keys take effect.
- Android and iOS, debug builds: after a panic during a build or rebuild that the shell catches,
  the app shows a notice with the panic message instead of continuing with a second tree. The
  app's build function does not run again, so restart the app. The shell's log line for a caught
  panic now includes the message. Release builds still abort at the panic.
- iOS: `frust plugin add photo-library` now links ImageIO for the base plugin, which the
  auxiliary-image reader needs without a Cargo feature. An existing iOS project that uses the
  plugin without its `library` or `decode` feature should re-apply it.
- `frust-native-widgets`: a native alert, sheet or toast on a platform without one still resolves
  `PresentError::Unsupported`, and now also logs a warning, once per kind per process. (An alert or
  plain sheet that Frust draws no longer does; see Breaking.)

### Fixed

- `frust-embedding` (Android): a native control on a page that slides in, or in a list that
  scrolls, now shows where it ends up. On an opaque surface the window's transparent region was
  worked out only where the control was first laid out, so a control that started off the screen
  stayed invisible, though it took touches.
- `frust-native-widgets` (Android): controls of a dark theme are built on the framework's night
  theme. They were built on its light theme, so the date picker, which has no colour setter, drew
  dark text in a dark app.
- `frust-beui`: a `pull_to_refresh` direct drag left the pressed row pressed. The content now gets
  one `Cancel` when the drag takes the gesture, and the drag waits for the touch slop first, so the
  pull begins 18 px later.
- `frust-beui`: the content of a disabled `pull_to_refresh` could not be pressed. `disabled` now
  turns off the pull only.
- `frust-beui`: command palette rows beyond the panel could not be reached. The list now scrolls by
  wheel, drag and keys.
- `frust-beui`: a reopened command palette left its highlight pill on the previous row.
- `frust-native-widgets`: a refused `native_scaffold` covered the page with its banner. It now shows
  a strip under the top padding, with the body usable beneath, naming the holder of the chrome.
- `frust-native-widgets`: the banner of a `native_scaffold` whose toolbar repeats an action id
  covered the page too. It is now a strip, with the body usable beneath.
- `frust-widgets`: a list whose children all carry keys was not laid out again when the children
  only changed order, so they stayed where they were on screen until something else caused a
  layout. A reorder now reports `LAYOUT | PAINT`.
- Sliders (core, Material, shadcn, beUI): a horizontal slider in a vertical scroll surface lost its
  drag once the finger drifted up or down past the touch slop. A started slider drag now holds
  the surface off until the press ends.
- `frust-beui`: a disabled `pull_to_refresh` was reported to assistive technology as a disabled
  group, though its content still takes every event.
- `frust-beui`: in the command palette, Home or End with a modifier held moved the row highlight.
  They select or move the caret in the query field again. A list press whose release was lost no
  longer takes the next press on the query row.
- Android and iOS, debug builds: the failure notice of a first build said a previous tree was torn
  down. It now says nothing was built. Panic log lines from the shells escape carriage returns.
- `frust-core`: after a rebuild panic, a key sent before the clean-up no longer leaves
  `key_left_to_platform()` reading the previous key's answer.
- CLI: the web dev server's port could still be bound for a moment after the server was dropped,
  when another thread was starting a process. The listening socket is shut down before it closes.
- `frust-native-widgets`: the crate builds on macOS with `--no-default-features`; clippy with
  warnings denied failed there on dead code.
- `frust-device-info` (Android): one null or unreadable `Build` field discarded the whole
  `DeviceModel`. Each field is now read on its own.
- iOS: a new app's bundle name was "Runner" in system prompts. New apps set `CFBundleName` to
  `$(FRUST_DISPLAY_NAME)`. Existing apps are not rewritten: in `ios/Runner/Info.plist`, set
  `CFBundleName` to `$(FRUST_DISPLAY_NAME)` if it is `$(PRODUCT_NAME)`, or to the app's name if
  `project.pbxproj` defines no `FRUST_DISPLAY_NAME`.
- Android and iOS: a native control that stops being painted without being torn down (one on a tab
  that was just hidden, for example) no longer stays drawn until the next input. Checked on an
  Android phone; the iOS shell has the same change and has not been checked on a device.
- `frust-core`: a view rebuilt as a different type whose new build panics no longer has its old
  widget torn down twice. This covers an `AnyView` type swap, in unwinding builds only; an `Either`
  arm swap can still see a second, contained teardown. On an `AnyView` type swap the old widget is
  torn down before the new view builds and dropped after the build returns.
- `frust-material`: the time picker dial now keeps a drag inside a scroll view once the drag has
  passed the touch slop. A drag that first crosses the slop along the scroll view's own axis is
  still the scroll view's.
- `frust-beui`: a `pull_to_refresh` pull fed by `overscroll(..)` could stay on screen after the
  finger lifted when no later input arrived. The scroll surface now reports where it comes to rest.
- `frust-beui`: the command palette's list now exposes scroll actions to assistive technology. It
  publishes its offset and range, offers `ScrollDown` and `ScrollUp` when it can move that way (a
  page step), and each row offers `ScrollIntoView`. The highlight does not move.

## 0.6.11 — 2026-12-29

### Breaking

- `FrustEmbedding` (iOS): `FrustAppDelegate` now implements the three remote-notification
  callbacks. A subclass that already declares
  `application(_:didRegisterForRemoteNotificationsWithDeviceToken:)`,
  `application(_:didFailToRegisterForRemoteNotificationsWithError:)` or
  `application(_:didReceiveRemoteNotification:fetchCompletionHandler:)` no longer compiles until it
  adds `override`; call `super` too, or Rust subscribers do not hear the event. The `super` call of
  the third one answers the completion handler (with `.noData` unless a subscriber took the
  completion), so do not call it again: to report your own result, pass `super` a closure that
  ignores its argument and call the handler yourself.
- `FrustEmbedding` (iOS): the background remote-notification callback is delivered only when the app
  lists `remote-notification` in `UIBackgroundModes`, and the launch notice is gone for apps that do
  not.
- `FrustEmbedding` (iOS): `application(_:didFinishLaunchingWithOptions:)` now runs the Rust launch
  hooks. A subclass that overrides it must call `super`, or no launch hook runs.
- `frust-widgets`: under a theme, `button`, `checkbox` and `radio` labels take family, size, weight,
  tracking and line height from the theme type scale (`label_large` for a button, `label_medium` for
  a `.small()` button, `body_medium` for a checkbox or radio). Themed apps that use these core
  widgets are affected: labels, and so the controls around them, can change size. Unthemed output is
  unchanged. To shape a label in your own style instead, pass `label_style`. A style given there is
  applied as written and does not follow the theme's text scale (a default color still takes the
  themed ink), so `label_style(TextStyle::default())` restores the previous type but not text
  scaling.
- `frust` (desktop): the stderr logger is now installed before the root component's `init` and the
  `setup` closure for `run`, `run_with_setup`, `run_desktop_config`, `run_with_setup_and_config` and
  `app!`, so records logged there are no longer lost. State built by the caller for `App::new` is
  still created before the logger. An app that installs its own logger from `setup` or `init` now
  gets an error from `log::set_logger`, because the Frust logger is already installed. An
  initializer that panics on that error stops the app at startup, and one that ignores it silently
  leaves the Frust logger in place. Install the app's logger before calling `run`, `run_with_setup`,
  `run_desktop_config` or `run_with_setup_and_config` (with `app!`, in `main` before
  `__frust_main`).
- Android: the activity's `android:configChanges` must now be
  `orientation|screenSize|smallestScreenSize|screenLayout|density|keyboard|keyboardHidden|navigation|uiMode|fontScale`.
  Without the three new tokens (`smallestScreenSize`, `screenLayout`, `density`) a fold, an unfold,
  a split-screen resize or a display-size change relaunches the activity and the app restarts from
  its first screen. New scaffolds have the list. In an existing project, edit
  `android/app/src/main/AndroidManifest.xml` by hand, together with this frust version: `density`
  relies on the updated Android embedding to deliver the new scale. An app with native views of its
  own whose sizes depend on the density must now handle a density change itself, because the
  activity is no longer recreated for it.
- Android: Ctrl + mouse wheel now zooms (`InputEvent::Scale`, the desktop rate) instead of
  scrolling, so content that does not zoom no longer scrolls while Ctrl is held. To keep a scroll on
  that chord, handle `InputEvent::Scale` in a widget of your own.
- `frust-material` and `frust-glyph`: bottom sheets are now at most 640 logical px wide
  (`BOTTOM_SHEET_MAX_WIDTH`, `GLYPH_SHEET_MAX_WIDTH`) and centred in a wider window; the scrim still
  covers the whole window. This covers `bottom_sheet`, a bottom-edge `overlay_modal` and
  `glyph_sheet`; a full-height bottom panel is not capped. To restore the old behaviour, call
  `.max_width(None)` on the sheet's view.
- `frust-widgets`: the navigator's edge swipe back has a new release rule, for every app that uses
  the swipe. A flick of at least one navigator width per second now decides by its direction. The
  old threshold was 1300 logical px per second, so on a narrower navigator a slower rightward flick
  now pops the page. A leftward flick now cancels even past half way. Below the flick speed the page
  pops only past half way, measured from where the navigator takes the gesture. There is no setting
  for the old rule. Speed is measured at the lift, so a finger that rests before lifting no longer
  counts as a flick. On a navigator wider than 1300 logical px a flick must now be faster than
  before to decide the release. To keep a page from being swiped away, push it with
  `PushOptions::pop_swipe(false)`.
- `frust-widgets`: the `PageTransition::IosPush` preset looks different. The page below is no longer
  faded during a push; instead a black scrim covers it and the top page casts a shadow at its start
  edge, both following progress, in a push, a pop and a held edge swipe (also the swipe of a page
  pushed without an animated transition). Neither is painted when the top page is not opaque or
  under reduced motion. The `IosPush` layers no longer carry a dim, and the navigator paints the
  scrim and shadow only for the `IosPush` preset itself, so a `PageTransition::Custom` that reuses
  those layers gets neither. Update any screenshot tests that capture these frames.
- `frust-widgets`: a `Row` or `Column` with `CrossAxisAlignment::Center` now centres its children
  within a cross minimum (a tight height on a `Row`, a tight width on a `Column`). This changes
  layouts: children that sat at the start under a tight cross size move to the centre. The size of
  the `Row` or `Column` itself is unchanged. To keep children at the cross start, use
  `CrossAxisAlignment::Start`, which puts every child there, so a shorter child of a `Row` (a
  narrower one of a `Column`) is no longer centred on its larger siblings. A `Row` or `Column` that
  only shrink-wraps across, with no cross minimum, is unaffected.
- `frust-glyph`: `MenuItem` has the new public fields `enabled`, `checked` and `trailing_text`, and
  `PaletteItem` has the new public fields `mark_tone` and `group_tone`. A struct literal of either
  no longer compiles. Build them with `MenuItem::new` (or `MenuItem::danger`), `PaletteItem::new`
  and the builders.
- `frust-glyph`: `StatCardView` is now generic over the app state, `StatCardView<State = ()>`. Where
  the type is named without a parameter, such as the return type of a helper used in a tree with its
  own state, it now means `StatCardView<()>` and no longer compiles there; write
  `StatCardView<AppState>` with your state type. A `stat_card` value that nothing ties to a state
  type may now need that annotation too.
- `frust-glyph`: command palette rows now keep a gap before the trailing hint and before the key
  caps, so a row whose text ended close to them is now cut with an ellipsis. The hint and key caps
  no longer always show whole: a row too narrow for them keeps a readable label (all of a short
  one, else a few characters and an ellipsis), so the detail gives way first, then the hint is cut
  and at last left out, and the key caps are left out when the label does not fit beside them. Once
  the caps are left out, a hint that fits whole beside the label is shown. A row whose content is
  taller than the row height now makes every row taller instead of overlapping. To keep a hint
  whole, shorten it or widen the panel. Update any screenshot tests that capture such rows.
- `frust-glyph`: a right-to-left `app_bar` title or subtitle, compact or large, now starts at the
  title zone's leading (left) edge, where a left-to-right one starts, or is centred as one, instead
  of at the far side of the zone. The bar does not mirror, and a `title_trailing` mark stays on the
  right of the text. No setting restores the old placement. Update any screenshot tests that capture
  such bars.
- `frust-glyph`: on `app_bar`, only the primary button now completes a held press on the banner
  action and the selection close control; releasing another button used to fire them. A pressable
  title (`on_title_press`) follows the same rule, and a mouse press on it takes keyboard focus, so
  Enter repeats it; a touch press does not. Releasing another button during a held press on any of
  the three ends the press without firing it. Code or tests that completed either control with
  another button's release must use the primary button.
- `frust-glyph`: a display `stat_card` now tells assistive technology its label, value, delta
  direction and text, and sub as one text, the same as a pressable card. The text is the node's
  value, and the node has no label or description any more. Update any tests or automation that find
  the card by its label or description to match its value.
- `frust build` and `frust run` (Android): directories in `build/android/jniLibs` named for an
  Android ABI the build does not target are now deleted before Gradle runs, files you placed there
  by hand included (see Fixed). Declare such a library with `[[native-library]]` instead.
- `frust-core` (also `frust::authoring`): `InputEvent` has a new variant,
  `InputEvent::PointerContactDetailed { pointer_id, event, details }`, the shell-facing form of
  `PointerContact` that also carries the contact's `PointerDetails`. An
  exhaustive `match` on `InputEvent` outside the framework no longer compiles until it adds an arm:
  handle it where `PointerContact` is handled, or add a wildcard arm. Widgets never receive it; the
  root delivers it as `InputEvent::Pointer`, as it does `PointerContact`.

### Added

- `frust-notifications`: a new plugin for local notifications on Android and iOS: show, schedule
  and cancel, Android channels, the badge count (iOS; Android has no badge API), iOS foreground
  presentation, tap events and the tap that started the app. Add it with
  `frust plugin add notifications`; ask for permission with the `permissions` plugin's
  `notifications` feature.
- `frust-notifications`: push device tokens through `register_for_push` and `unregister_for_push`
  (APNs on iOS; Firebase on Android with the cargo feature `fcm` and `configure_fcm`), taps on remote
  notifications, and `UnregistrationFailed` when a Firebase token cannot be deleted. The registry
  features `push` (the iOS `aps-environment` entitlement) and `fcm` wire them. No APNs or Firebase
  token has been obtained on a device yet.
- `examples/playground`: a Notifications page that exercises `frust-notifications`.
- `frust-notifications`: categories and action buttons (`set_categories`, `NotificationCategory`,
  `NotificationAction`), notification tags and threads, and the `ActionTapped` and `RemoteReceived`
  events. Actions and tags ran on an iPhone and a Pixel; remote data only as simulated pushes.
- `frust-notifications`: a headless handler, registered with `background_handler!`, for background
  actions and for remote pushes that arrive with no UI. The registry feature `push-background` adds
  the iOS `remote-notification` background mode and the `aps-environment` entitlement.
- `FrustEmbedding` (Android): `FrustNativeLibrary.ensureLoaded`, for a receiver or service that
  starts the process with no Activity.
- `frust-plugin`: `CompletionToken` and `AppDelegateEvent::take_completion`, so a subscriber can
  hold a remote notification's fetch completion on iOS.
- `frust-widgets`: `TextView::themed_type(role)` takes size, weight, letter spacing, line height and
  family from a theme type-scale role at layout; a value set on the view wins for its own field.
- `frust-widgets`: `label_style` on `button`, `checkbox` and `radio`, `corner_radius` on `button`,
  `box_size` on `checkbox` and `indicator_size` on `radio`.
- `frust-widgets`: `claim_drag_exclusive(axes)` (also `frust::claim_drag_exclusive`) lets a custom
  widget keep a drag along a scroll surface's own axis for one press: a surface at rest takes
  nothing over, even when its content overflows. Plain `claim_drag` and the default behaviour are
  unchanged ([gestures](docs/widgets/gestures.md)).
- `frust-paths`: `temp_dir()` and `available_bytes(path)`, also as `frust::paths`. On Apple
  platforms disk-space calls are a required-reason API: an app that calls `available_bytes` to check
  space before writing declares reason `E174.1` in its privacy manifest, and Frust generates none.
  Both ran on Android, macOS and the iOS Simulator; neither ran on a physical iPhone.
- `frust-share`: `Share::files_with_result` and `Share::text_with_result` return a future of
  `ShareResult`. Android reports the chosen target, and `Unknown`, never `Cancelled`, when the
  chooser ends silently. Keep the source files until the future resolves. The awaited calls ran on
  Android, an iPhone 13 mini (iOS 27.3) and macOS 27.2.1.
- `frust-file-dialogs`: writable folders, with `FileDialog::pick_folder_for_writing`,
  `FolderGrant::is_writable` and `write_file`, `WriteOptions`, `WrittenFile` and
  `FileDialogError::NotWritable`. A write takes a free name rather than overwrite a file; on a
  volume without hard links that guarantee has a short gap (see the plugin README). Writing ran
  on Android, an iPhone 13 mini (iOS 27.3) and macOS 27.2.1.
- `frust-photo-library`: `SaveRequest::cancel` cancels a save until the platform takes over the
  write. It ran on Android; on iOS a cancel that takes effect could not be shown (a 200 MB save
  finishes in about 0.7 s). The iOS byte check passed with full photo access.
- `frust-glyph`: `glyph_list_row` takes `fill`, `corner_radius` and `selected_style` (with the
  `GlyphRowFill` and `GlyphRowSelected` enums); `segmented_control` takes `container_radius`,
  `segment_radius`, `height` and `stretch`; `glyph_stepper` takes `button_radius` and `value_size`;
  `glyph_card` takes `radius`; `glyph_table` takes `border` and `corner_radius`;
  `glyph_status_bar` takes `fill`; `glyph_two_pane` takes `list_footer`, `row_fill`,
  `row_corner_radius` and `row_selected_style`.
- `frust` CLI: `--debug-signed` for `frust run --release` and `frust build apk --release` on
  Android signs the release build with the Android debug key, for your own device. The artifact
  carries the debug certificate and must not be distributed. It is refused without `--release`, for
  app bundles, for non-Android targets and with `--watch`
  ([signing](docs/cli/signing-and-desktop-bundles.md)).
- `frust-permissions`: `Permission::Notifications`, behind the `notifications` cargo feature, and
  the `permissions` plugin's `notifications` registry feature. On iOS, `status` and `request` for it
  must run off the UI thread (they return `PermissionError::UiThread` there).
- `frust-plugin`: `frust_plugin::apple`, with app-delegate events (`AppDelegateEvent`,
  `subscribe_app_delegate`) and `launch_hook!`, which registers a function to run when the app
  finishes launching.
- iOS shell: forwards the launch and remote-notification callbacks to `frust_plugin::apple` and runs
  the launch hooks.
- `frust` / `frust-reactive`: `frust::LongTask` for one long, user-started job, with
  `LongTaskRequest`, `LongTaskGrant` and `LongTaskStop`. It reports progress, relays a request to
  stop and says how much protection it got. `frust-reactive` has the `LongTaskBackend` seam. One
  task is live per process.
- `frust`: `frust::text_raster::rasterize`, behind the new non-default cargo feature `text-raster`,
  draws one styled string into straight-alpha RGBA pixels on the CPU, with no window and no GPU, and
  reports the first line's baseline. The image grows to hold ink outside the text's box and is
  limited to 64 million pixels unless the options raise it. Its size and baseline are the same on
  every CPU; `approximate_bounds` in the result says when the font's own box stood in for a glyph
  that cannot be measured. It lives in the new crate `frust-text-raster`. The pixels are not
  promised to match on-screen text; underline, line-through and bitmap emoji are not drawn, and
  `skipped_glyphs` counts the glyphs left out. On Apple platforms, Chinese in the system font is
  drawn from the system's own outlines when the system confirms the font; elsewhere such glyphs are
  counted in `skipped_glyphs`. Register only fonts you trust ([guide](docs/render/text-rasterize.md)).
- `frust-coretext`: a new crate that reads glyph outlines through CoreText for Apple fonts the Rust
  font stack cannot read. `frust-engine` and `frust-text-raster` use it; apps do not use it
  directly.
- `frust-background-task`: `LongTask` backends for Android (a `mediaProcessing` or `dataSync`
  foreground service with a progress notification and Cancel) and iOS (a continued processing task
  on iOS 26+, else a short background assertion). Add them with
  `frust plugin add background-task --feature long-task`, which adds a second Android module, the
  `FOREGROUND_SERVICE_MEDIA_PROCESSING`, `FOREGROUND_SERVICE_DATA_SYNC` and `POST_NOTIFICATIONS`
  declarations (none is requested by the plugin), the iOS task identifier and the `BackgroundTasks`
  framework. Begin a task while the app is visible; Android 15+ limits its time and Play requires a
  declaration for both service types. New iOS dependency: `objc2-background-tasks` 0.3.2. Checked
  on Android 15 and 13 and on iOS 27.3; iOS 26.x was not run.
- Android: folds and cutouts are reported as `WindowInsets::display_features`, as on iOS 27.1+. A
  fold is active only while the device is half open. The embedding has a new dependency,
  `androidx.window` 1.5.1 (`window` and `window-java`). Checked on foldable emulators only.
- `frust` / `frust-core`: `DisplayFeatures::posture()` (a `FoldPosture`, `Tabletop` or `Book`),
  `fold()` and `cutouts()`, and `DisplayFeature::is_horizontal()`.
- `frust` / `frust-core`: `WindowMetrics::size_class()` returns a `WindowSizeClass`
  (`WidthSizeClass`, `HeightSizeClass`) at Android's breakpoints, on every platform; the breakpoints
  are the `WIDTH_CLASS_*_MIN` and `HEIGHT_CLASS_*_MIN` constants
  ([guide](docs/core/app-lifecycle-and-window.md)).
- `frust` / `frust-widgets`: `two_pane(first, second)` splits along an active fold, shows both panes
  side by side from 840 logical px of its own width (`.breakpoint` changes that), and otherwise
  shows the one chosen with `.single(PaneChoice)`, or the pane that holds keyboard focus
  ([layout](docs/widgets/layout-and-overlays.md)). The split at a fold was checked on a foldable emulator only.
- Android: Ctrl + mouse wheel zooms content that handles `InputEvent::Scale`, such as `pan_zoom`.
  Checked on an emulator with a virtual mouse.
- Android 14+: stylus handwriting in text fields. A stroke that starts on an editable field writes
  into it, the soft keyboard stays down for the pen, and a pen tap on a field that already has focus
  shows the keyboard. Password, read-only and disabled fields are excluded. Checked with a simulated
  pen on an emulator only, not a real one. Handwriting gestures (scratch out, select, insert, join)
  are not supported.
- `scripts/testing/android-foldable-poses.sh`: walks a running Android emulator through fold,
  rotation, density and split-screen steps, checks that the app was not relaunched, and takes the
  foldable screenshots Google Play asks for ([guide](docs/testing/android-emulator-lab.md)).
- `frust` / `frust-reactive`: `ui_queue` and `UiSender`, the route from a worker thread to a
  signal. Make the queue on the UI thread, send from any thread, and the updates are applied on the
  UI thread in send order. A send wakes the shell. The queue ends when its senders are dropped or
  its owner is cleaned up. One queue applies at most 1024 waiting updates and then pauses briefly so
  a frame can be drawn, and the rest follow in order. The bound is per queue: it is a guard, not a
  hard limit on the work per frame. A queue drains about 1024 updates per pause and pump, so a
  sender faster than that should coalesce even when `apply` is cheap. On a phone, updates can wait
  until the app returns from the background, and that backlog is cleared a batch at a time.
- `frust` / `frust-reactive`: `LongTask::on_change` and `LongTaskChange` report the first request to
  stop and each change of grant, so work that waits need not poll `stop_requested`. The callback
  runs on the thread that made the change: write no signal in it (send through a `ui_queue`) and
  return quickly. It may report progress or text, and finish or drop the task. Read `grant()` there,
  not `LongTask::available()`, which works only on the UI thread. Let it capture a cancel token or a
  `Weak` to the task, never the task itself. Where panics unwind, a panic in it is caught and
  logged.
- `frust-file-dialogs`: `FolderGrant::release_added` gives back only the access the folder pick
  newly took, so on Android an older grant on the same folder keeps working. On iOS and desktop it
  does what `release` does.
- `frust-widgets`: `semantics(..).expanded(..)` publishes whether a row or button that opens a
  section in place is expanded or collapsed. iOS (18 or later) and Windows announce the state;
  Android, macOS and Linux do not yet. On Windows such a node offers expand and collapse in place of
  invoke, and the wrapper does not answer those two requests.
- `frust` / `frust-widgets`: `bounds_probe(probe, child)` records a view's window rectangle on every
  paint, read with `BoundsProbe::rect`, for example to anchor a share sheet to the tapped button.
  `on_first_paint` waits for a paint with a non-zero area inside the scrolling viewports around the
  view, then runs once, one frame after that paint. It means painted, not seen. A subtree holding a
  probe is painted live whenever its page paints, never replayed from a retained page
  (`repaint_boundary` or a page transition).
- `frust` / `frust-widgets`: `ignore_pointer(child)` keeps a control visible but inert to the
  pointer while `.ignoring(true)` (the default). Input passes to what is painted beneath, or is
  consumed with `.absorb(true)`. Keyboard input and accessibility actions a widget answers itself
  still reach the child, but an accessibility Focus, or a Click it does not answer, is a synthesized
  tap and is withheld, so also mark the control disabled for assistive technology. The wrapper stops
  pointer input only and is not a way to prevent re-submission: the handler or the control's own
  disabled state does that.
- `frust-glyph`: `SelectionTone` (`Accent`, the default, or `Neutral`), taken by `selection_tone` on
  `tab_chips`, `tabs`, `radio` and `segmented_control`.
- `frust-glyph`: `tab_chips` takes `min_chip_width`; `radio` and `segmented_control` take
  `disabled`; `segmented_control` takes `active_label_color`.
- `frust-glyph`: `section_header` takes `caption_size`, `color` and `min_height`; a status segment
  takes `on_press_at`, which also receives the segment's rectangle in window coordinates;
  `glyph_card` takes `padding` and `slot_gap`; `progress` takes `fill_color` and `track_color`;
  `glyph_dialog` takes `max_width`; `glyph_list_row` takes `matches`, byte ranges of the title drawn
  in the accent ink; `glyph_popover` takes `scrim` (off by default).
- `frust-glyph`: menu items take `enabled`, `checked` and `trailing_text`.
- `frust-glyph`: the command palette takes `row_height`, `top_offset`, `section_dividers`, `prompt`
  and `prompt_icon`, and `PaletteItem` takes `mark_tone` and `group_tone`.
- `frust-glyph`: `app_bar` takes `on_title_press`, which makes the title a button,
  `title_semantics_label` and `title_trailing`, an icon after the title.
- `frust-glyph`: `stat_card` takes `sub`, `sub_color`, `trailing`, `chevron` and `on_press`, which
  makes the whole card a button. Only the primary button completes a press on it; releasing another
  button during a held press ends the press without firing it.
- Pen input on iOS and Android, unverified on pen hardware: `PointerTool`, `PointerDetails` (tool,
  optional pressure and `PenTilt`), `EventCtx::pointer_details()`, a `pointer` field on the gesture
  details and `CanvasView::on_contact` with `CanvasContact`. Shells send a pen or eraser contact as
  the new `InputEvent::PointerContactDetailed` (see Breaking; a finger is still `PointerContact`)
  through `frust_dispatch_contact` and
  `nativeOnContact`; the old touch entries remain and mean a finger. A pen contact is sent at once, behind any finger samples still
  buffered. Desktop and web report no pen details. The playground's Pointer page has a Pen area.
- `frust::testing`: `Tester::start_pen` and `start_contact`, and `Gesture::details`, `set_details`,
  `set_pressure` and `set_tilt`.

### Fixed

- `frust-widgets`: the edge swipe no longer makes the page jump when the navigator takes the
  gesture. The drag is measured from that point, so the page starts from rest and then follows the
  finger.
- `frust-widgets`: a navigator inside a scroll view keeps its edge swipe when the finger drifts
  vertically. The scroll view used to take the drag over and fling.
- `frust-background-task` (Android): an app that removes the `FOREGROUND_SERVICE` permission but
  keeps the service now has `BackgroundTask` refused, with the work running unprotected, instead of
  crashing.
- `frust-file-dialogs` (Android): cancelling `export_file` during the copy removes the unfinished
  document before closing it; a cancel after the copy has finished keeps the file and returns
  `Saved`, unless closing the file then fails.
- `frust-file-dialogs`: `FolderEntry::copy_to` now copies to a hidden temporary file and takes its
  name at the end, so a file that appears under the name meanwhile is kept. Where hard links are
  missing or denied (FAT and exFAT volumes, Android), a file created in the instant before the
  final rename can still be replaced.
- `frust-reactive`: `push_deep_link` no longer panics when it is called before the reactive runtime
  is initialized, on any thread; the link is dropped with a warning on stderr.
- `frust build` and `frust run` (Android): an APK no longer carries the app's own and declared native
  libraries for an ABI that only an earlier build targeted, so an arm64 release built after an
  emulator build does not also ship the x86_64 library. The directories in `build/android/jniLibs`
  named as an Android ABI the build does not target, files placed there by hand included, are
  removed before Gradle runs; other directories are kept. When `build/android/jniLibs` resolves
  outside the project (a symlinked `build/`), nothing is removed and a note says so. Libraries that
  come inside a Gradle dependency (CameraX, for example) are still packaged for every ABI it has. A
  second Android build or run of the same project waits for the first one to finish before it writes
  the app identity, the version or the signing file.
- `frust build` and `frust run` (Android): a `frust.embedding.dir` line in
  `android/gradle.properties` that already points at the embedding, such as a committed relative
  path, is left as written instead of being replaced with an absolute path of this machine.
- Android: a hardware key no longer reopens the soft keyboard after the focused text field has gone,
  for example on a page without a field. The view now ends its input connection when no field is
  focused, and gives the keyboard app none until one is.
- Android: a frame that could not be presented because the surface was being reconfigured or was
  not ready is now followed by another frame. Before, the screen could keep stale or blank content
  until the next input.
- `frust-reactive`: `push_back_press` and `push_menu_event` drop a call made before the reactive
  runtime is initialized, with a warning on stderr, instead of panicking.
- `frust-glyph`: a long command palette label or detail no longer runs under the trailing hint and
  key caps; it ends in an ellipsis before them. A long hint or many key caps on a narrow panel no
  longer leave the label without room.
- Android: a touch the system cancelled as a palm (`FLAG_CANCELED`, API 33 and later) now reaches
  the tree as a cancel, not a completed lift.

### Known issues

Each of these is something that was not checked for this release, not something known to be broken.

- Pen input was not run on pen hardware (`pen-input-mobile-unverified` in
  [docs/limitations/view-reconcile-navigation.md](docs/limitations/view-reconcile-navigation.md)).
- Android stylus handwriting was run with a simulated pen only
  (`stylus-handwriting-android-scope` in
  [docs/limitations/text-input.md](docs/limitations/text-input.md)).
- `frust-notifications`: the iOS forwarding and delivery through APNs and through FCM were not run
  on a device. Action buttons and the headless handler ran on one iPhone and one Pixel 5 in debug
  builds; some of their paths, an action that requires unlocking among them, did not
  (`notifications-ios-forwarding-not-device-run`, `notifications-apns-not-run`,
  `notifications-fcm-not-run` and `notifications-actions-headless-not-device-run` in
  [docs/limitations/notifications.md](docs/limitations/notifications.md)).
- Folds, posture and `two_pane` at a fold were checked on a foldable emulator only
  (`android-foldables-emulator-only` in
  [docs/limitations/android-platform.md](docs/limitations/android-platform.md)).
- `frust build apk --release --debug-signed` was not installed on a phone.
- The iOS edge swipe back was not traced on a 120 Hz display.
- Chinese drawn by `frust::text_raster::rasterize` from Apple's system font was not compared by eye
  with the same text on screen.
- Still open from 0.6.10: the native sheet checks not run on a device
  (`native-sheet-view-device-unchecked` and `native-sheet-view-ios-device-unchecked` in
  [docs/limitations/native-widgets-chrome-presentation.md](docs/limitations/native-widgets-chrome-presentation.md)),
  the memory each open Android sheet takes (`android-hosted-surface-memory` in
  [docs/limitations/android-platform.md](docs/limitations/android-platform.md)), and three phone
  checks: on an iPhone, that a touch shows no focus ring on the beUI controls and that the Material
  filled text field looks right; on an Android phone, a double tap on the camera's capture button.

## 0.6.10 — 2026-12-21

### Breaking

- `frust-shell-common`: `ViewCommand` has two new variants, `HostedSurface` and
  `DisposeHostedSurface`. A shell outside this repository that matches the enum exhaustively must
  add arms for them; ignoring both is correct for a shell that hosts no surface.
- `frust-core`: `EventOutcome` has a new public field, `scroll_consumed`, and no longer derives
  `Eq` (a float field cannot). It is also `#[non_exhaustive]` now, so a later field is not another
  break: outside `frust-core`, start from `EventOutcome::default()` and set the fields you need
  rather than writing a struct literal. Compare outcomes with `==` (`PartialEq` stays).
- `frust-drive`: `[app] description` is a typed key now that it is read. A `frust.toml` that
  already had a `description` that is not a string was accepted before and is now a manifest error
  in every command that reads the manifest, not only in an installer build. Fix the value's type,
  or remove the key.
- `frust-drive` as a library: `InstallerError::StripSignature` is renamed `AdHocSign`, and these
  public enums gain variants, so an exhaustive `match` on one needs a new arm or a wildcard:
  `InstallerError` (`NativeLibraryDeclaration`, `NativeLibraryNotInBundle`, `Assets`,
  `AssetsNotInBundle`, `AssetsUnplaceable`), `InstallerNote` (`DebMaintainerDefaulted`),
  `DesktopBuildError` (`NativeLibraryDeclaration`, `NativeLibrary`, `Assets`, `InstallNameSpawn`,
  `InstallNameFailed`), `BundleNote` and `WebBuildNote` (`AssetsHiddenSkipped`) and `WebBuildError`
  (`Assets`). These public structs gain fields, so a struct literal or a pattern without `..`
  needs them: `Manifest` (`native_library`, `assets`), `AppSection` (`description`),
  `LinuxSection` (`maintainer`, `depends`), `BundleReport` (`assets`) and `WebBuildReport`
  (`assets_dir`). The `frust` command itself is not affected.

### Added

- `frust-drive`: `[app] description`, `[linux] maintainer` and `[linux] depends` are read. The
  description goes to every installer format and is the `.deb` Description; the maintainer
  (`Name <email>`, else `<display name> <noreply@localhost>` with a build note) is its Maintainer;
  `depends` is its Depends, with no default dependencies added.

- `frust-native-widgets` (Android): `show_native_sheet_view` and `show_native_sheet_view_into`
  present a native bottom sheet whose body is a frust view, drawn on a hosted surface of its own
  inside the Material sheet. The app places `native_sheet_host(child)` once above its navigator;
  without it the request is `PresentError::NoViewHost`. The body's text fields take the keyboard
  and its accessibility nodes are served by their own adapter; a platform `Focus` or an unhandled
  `Click` on one of them reaches the hosted surface as its own pointer events. Dragging the body
  down while its scroll rests at the top (or a body with nothing to scroll) moves or dismisses the
  sheet, and dragging up below the large detent expands the sheet before the body scrolls. A sheet
  and the alert over it carry the Activity's `FLAG_SECURE`, and a frust body's surface is secure
  with it, so a secured app does not expose them to screenshots or recording. macOS and the
  desktop targets answer `Unsupported`.

- `frust-native-widgets` (iOS) and `frust-shell-ios`: `show_native_sheet_view` and
  `show_native_sheet_view_into` now present a page sheet on iOS whose body is a frust view. The
  sheet keeps its grabber and native title, and the body is drawn below the title on a hosted
  surface of its own. The iOS shell's `FrustViewHost` serves hosted surfaces: it builds one view
  per hosted id and lends it through `+[FrustViewHost acquireHostedSurface:]` and
  `+[FrustViewHost releaseHostedSurface:]`, backed by six new hosted-surface C exports in the
  embedding's header. The body's text fields take the keyboard, its accessibility nodes get an
  adapter of their own, and a drag frust cannot take (a list at its edge, a body with nothing to
  scroll) moves the sheet. With the keyboard up at a small detent, controls below the focused
  field stay covered until the sheet is enlarged. A shell whose `FrustViewHost` does not serve
  hosted surfaces refuses the request with `PresentError::Platform`.

- An event pass reports how far its scroll surfaces moved in answer to it:
  `EventOutcome::scroll_consumed`, summed from `EventCtx::report_scroll_consumed`, which
  `ScrollView`, `ListView`, `CustomScrollView` and every other surface on the shared scroll core
  call for a drag move or a wheel step. A shell forwarding a drag into the tree can tell a list
  pinned at its edge (zero) from one that scrolled. A fling or settle reports nothing.

- Native libraries: an app (`[[native-library]]` in `frust.toml`) or a plugin
  (`[[package.metadata.frust.plugin.native-library]]`) can ship a separate dynamic library, built
  from a cargo package with a `cdylib` target or taken as a prebuilt file per platform. `frust`
  builds it before Gradle or Xcode, places it in the app on Android, iOS, macOS, Linux and Windows,
  signs it on macOS, and carries it into every desktop installer format. Apps find it with
  `frust::paths::native_library(name)`; the development-run library directory
  (`FRUST_NATIVE_LIBRARY_DIR`) is ignored by a built app. An app scaffolded before this gets the
  Xcode `Embed Frust bundle` phase added on its first iOS lane that needs it. A build stops when a
  plugin's libraries cannot be resolved; a development run warns and goes on. Web is not supported. See
  [docs/cli/native-libraries.md](docs/cli/native-libraries.md).
- Assets: an app can ship files and directories (`[assets] include` in `frust.toml`) and read
  them by key with `frust::assets` (`load`, `load_async`, `list`, `exists`, `path`, `dir`,
  `stamp`). `frust` stages them into the APK, the iOS app, the macOS, Linux and Windows bundles,
  every desktop installer format and the web build. On Android `path` and `dir` extract to the
  data directory on first use; the web reads with `load_async` only. A development run on desktop
  sets `FRUST_ASSET_DIR`, which a built app ignores. An app scaffolded before this gets the Gradle
  assets lines (including `androidResources.ignoreAssetsPatterns += "!.*"`, which also changes
  which names in the app's own `src/main/assets` are ignored) or the Xcode `Embed Frust bundle`
  phase on its first lane that needs them. See [docs/cli/assets.md](docs/cli/assets.md).

### Changed

- `frust run`, `--watch` and the workbench now read `frust.toml` for a desktop run and stop with the
  parse error when it cannot be parsed; before, a desktop run did not read the file. A
  `[[native-library]]` `profile` is limited to letters, digits, `-` and `_`, may not start with `-`
  and may not be `test` or `bench`, and `frust::paths::native_library` returns `None` for a name
  that breaks the declaration rule. Input accepted before is now refused.
- `frust-video-player`: a `VideoSource::Asset` name is now looked up first as a declared asset key
  (`[assets]` in `frust.toml`) and then as a file placed by hand in the platform project, on
  Android and Apple, so an app no longer has to copy a video into `android/` or the Xcode project.
  On Android a name with a `..` component is now refused; it used to be attempted.
- `frust_beui` timeline: a `horizontal` row now shows a step's `leading` view, centred between the
  marker and the label; it used to leave it out. Every cell of a row keeps the tallest leading
  view's height free, so the labels stay on one line, and such a row is taller than before. A row
  with no leading view is unchanged.
- The playground, huddle, shadertoy and glyph-catalog examples use the current Android
  signing block, and the playground's More menu scrolls.

### Fixed

- `frust-drive`: a `.dmg` built with a non-Apple `[macos] signing-identity` now holds an ad-hoc
  signed app that starts on the building Mac (Gatekeeper still blocks it elsewhere); the
  executable's signature used to be stripped, so the app did not start on Apple silicon.

- The terminal workbench's Android and iOS device runs add the one-time project hooks (the Gradle
  lines, the `Embed Frust bundle` phase) as the CLI lanes do; a project file it cannot parse is a
  warning and the run continues.
- A hot session that cannot start falls back to a cold desktop run that still stages libraries and
  assets once. Asset staging also replaces a staged file with a directory of the same name.
- Apple: a window or overlay surface's `CAMetalLayer` is now released when its surface is dropped
  on a thread with no run loop. Surface configure runs inside an explicit Core Animation
  transaction; before, the layer stayed enrolled in an implicit one that was never committed.
- iOS: the render loop drains an autorelease pool on every iteration. Before, each native overlay
  that was opened and closed left its layer and drawable memory behind, about 44 MB a time on an
  iPhone 13 mini.

### Known issues

- The native sheet with a frust body has automated tests and was run on one Pixel 5 and one
  iPhone 13 mini. Not checked on a device for this release: what TalkBack and VoiceOver speak for
  the body, that a secured Android app's sheet is absent from a screenshot, rotation with the
  sheet open, an iPad, a swipe to dismiss that is cancelled on iOS, and a second phone of either
  kind.
- Each open sheet with a frust body on Android has a surface and a renderer of its own, and they
  take memory while the sheet is open (`android-hosted-surface-memory` in
  [docs/limitations/android-platform.md](docs/limitations/android-platform.md)).
- The four phone checks listed under 0.6.9 are still not run: on an iPhone, that a touch shows no
  focus ring on the beUI controls and that the Material filled text field looks right; on an
  Android phone, Back during a held edge swipe and a double tap on the camera's capture button.

## 0.6.9 — 2026-12-17

A patch release (the 0.6.x line continues) about phones and tablets and the design systems built on
Frust: hardware keys reach the widget tree before the platform text system, keyboard assistance is a
set of independent hint flags, a mouse or trackpad on iOS and Android arrives as a mouse, and
shortcuts reach the iPadOS and Android shortcut overlays. It adds the Glyph workbench components,
the beUI parts for simple phone screens, nested drag arbitration, rounded hero flights, a frame
scheduler that serves fading pages it used to refuse, and Tab stops on the beUI and shadcn form
controls. The minimum supported Rust version is unchanged at 1.89 (`frust-onnx` alone needs 1.92),
and no crate is new.

The release has thirty-seven source and behaviour breaks, each listed under Breaking with its
migration. Source breaks: `MenuItemSpec` gains `Edit`, Glyph `MenuItem` and `PaletteItem` gain
fields, `BannerVariant` gains `Info`, `MenuEntry` gains `Header`, `ShortcutDecl` and `ShortcutHint`
gain `group`, `ImeContentType` is replaced by `ImeHints`, `TransitionSpec` is `#[non_exhaustive]`,
`HeroDirective::Morph` gains `radius`, the perf records and devtools `FrameStats` gain the refused
flag, `ScaleEvent` gains `rotation_delta`, `AppTree` gains two required methods, `KeyVerdict` gains
`LeftToPlatform`, `frust_shell_common::hardware_key` drops `KeyRoute` and `route_press`, the web
shell's IME glue takes `ImeHints`, the Android and iOS IME state JSON carries hint flags,
`frust-drive`'s Android theme parent fields change type, `frust-tui`'s engine messages and effects
gain variants, beUI `TimelineStep` takes a state parameter and drops `Clone`, `PartialEq` and `Eq`,
and the beUI animated badge loses `FILL_ALPHA` and `BORDER_ALPHA`. Behaviour changes to published
APIs: an `Either` flip in an unkeyed list cancels only its own slot, `show_glyph_dialog` runs the
caller's `on_close` after removing its page, every hardware key on Android and iOS goes to the tree
first and Alt is a chord there, a soft Backspace with nothing to delete arrives as a key, a mouse on
iOS and Android arrives as a mouse, the Glyph command palette takes the navigation keys, Glyph
tooltips open on hover, overlay content gets every `Housekeeping` pass, macOS takes the desktop GPU
tier, heroes do not fly under `ReducedCrossfade`, the `Tester` fails a frame the scheduler would
refuse, the beUI status colours are solid tints, beUI controls follow `BeuiMetrics` sizes, the beUI,
shadcn and Glyph controls named below are Tab stops, a database handle stuck in a failed transaction
refuses use, a second Android capture is refused, model ids with a reserved suffix in any case are
refused, and an import and a download of one model id exclude each other.

### Breaking

- An unkeyed child list (`column`, `row`, `stack` and every container built on the same reconciler)
  no longer cancels every later sibling when an `Either` / `EitherOfN` child flips arms. In a list
  that keeps its length, the arm swap now drops the held press and the focus of that slot only;
  later siblings keep theirs. Before, every sibling after the first swap was cancelled and blurred.
  Two cases still clear every surviving sibling from the changed slot on: an erased (`AnyView`) slot
  whose concrete widget type changes, which may be a removal that moved the later children up, and
  any swap that comes with a length change. Migration: code that relied on a later field losing
  focus when an earlier `Either` sibling flipped must blur it explicitly; give children a `keyed`
  identity where a list reorders.
- `MenuItemSpec` gains the variant `Edit { command, label }`, a frust-owned Cut, Copy, Paste or
  Select All item (see Added). An exhaustive `match` on `MenuItemSpec` no longer compiles.
  Migration: add an arm. Ids under the `frust.edit.` prefix are reserved for these items, and an
  app item that takes one is dropped with a logged warning.
- `show_glyph_dialog` now runs a caller-set `on_close` after it removes the dialog's own page;
  before, it replaced the caller's hook. Migration: an app that set `on_close` to
  `controller.pop()` on a dialog shown through `show_glyph_dialog` must drop that pop, or it
  removes the page beneath as well.
- `frust_glyph::MenuItem` gains the public field `shortcut`, and `frust_glyph::PaletteItem` gains
  the public fields `group`, `glyph`, `icon`, `detail`, `matches`, `hint_keys` and `enabled`. A
  struct literal of either no longer compiles. Migration: build items with `MenuItem::new` and
  `PaletteItem::new` plus the builders, which are unchanged.
- `frust_glyph::BannerVariant` gains the variant `Info`. An exhaustive `match` on it no longer
  compiles. Migration: add an arm.
- `frust_glyph::MenuEntry` gains the variant `Header`. An exhaustive `match` on it no longer
  compiles. Migration: add an arm.
- `ShortcutDecl` and `ShortcutHint` gain the public field `group: Option<String>`. A struct literal
  of either no longer compiles. Migration: add `group: None`, or name the group (see
  `ShortcutsView::group` under Added).
- `ImeContentType` is replaced by `ImeHints`, carried on `ImeState::hints` (the field
  `content_type` is gone). `ImeHints` is a set of independent bool flags (`secret`, `autocorrect`,
  `suggestions`, `learning`, `smart_punctuation`, `autocapitalize`, `empty_backspace`,
  `password_autofill`) with the presets `ImeHints::DEFAULT`, `ImeHints::SECRET` and
  `ImeHints::EXACT`. `ImeHints` is non-exhaustive and is built from a preset with the `with_*`
  methods, so a struct expression of it does not compile outside the crate. A match on
  `ImeContentType` or a struct literal of `ImeState` no longer compiles. Migration: `Normal` is
  `ImeHints::DEFAULT`; `Password` is `ImeHints::SECRET`; `NoSuggestions` is
  `ImeHints::DEFAULT.with_autocorrect(false).with_suggestions(false).with_learning(false)`;
  `Terminal` is `ImeHints::EXACT`. A `text_input` publishes these through its setters (see Added),
  and `obscured(true)` still makes a secret field. `secret` turns every assistance flag off on
  every platform, whatever the other flags say (`ImeHints::effective` gives the flags a shell
  applies).
- `TransitionSpec` is `#[non_exhaustive]` and gains the public field `pop_timing: Option<Timing>`.
  A struct literal or struct-update of it no longer compiles outside the crate. Migration: build
  specs with `TransitionSpec::new` and the other constructors, and set a pop timing with
  `with_pop_timing`; the fields stay public for reading and assignment.
- `HeroDirective::Morph` is a `#[non_exhaustive]` variant and gains the field `radius`. Migration:
  a pattern adds `..` (`Morph { dest, radius, .. }`), and code that built the variant calls
  `HeroDirective::morph(dest, radius)`.
- `frust_shell_common::perf::FramePasses` and `RenderSpans` gain the public field `refused: bool`,
  `frust_shell_common::perf::FrameSummary` gains `refused_frames: u64`, and the devtools wire
  `FrameStats` gains `refused: bool`. A struct literal of any of them no longer compiles.
  Migration: add `refused: false` or `refused_frames: 0`, or `..Default::default()` for the first
  two. `FrameStats` omits the field from its JSON when false and reads it as false when absent, so
  the protocol version is unchanged and older peers interoperate.
- `ScaleEvent` gains the public field `rotation_delta: f64` (radians, positive clockwise on
  screen, `0.0` where the source has none), and `OverlayEventKind::Scale` gains the same field. A
  struct literal or an exhaustive pattern of either no longer compiles. Migration: add
  `rotation_delta: 0.0`, or `..` in a pattern.
- The `frust_shell_common::AppTree` trait gains two required methods, `set_platform_text_input`
  and `key_left_to_platform`. A custom implementation no longer compiles. Migration: delegate both
  to the `RenderRoot` methods of the same names. It also gains `focus_holder_epoch`,
  `pointer_left` and `shortcut_hints`, which have defaults.
- `frust_shell_common::hardware_key::KeyVerdict` gains the variant `LeftToPlatform` (code 3): the
  tree saw the press and the focused widget left it to the platform text system. An exhaustive
  `match` on it no longer compiles. Migration: add an arm, handled like `Delivered` unless the host
  has a rule of its own for it.
- `frust_shell_common::hardware_key` drops `KeyRoute` and `route_press`, and `resolve_key` loses
  its `editable_focused` argument: `HardwareKeys::dispatch` offers every resolved press to the tree
  (see the hardware-key entry below). This is embedder glue. Migration: a host that routed presses
  with `route_press` sends each through `HardwareKeys::dispatch` and leaves to the platform a press
  answered `KeyVerdict::LeftToPlatform`; a call of `resolve_key` drops the last argument.
- `frust-shell-web`'s IME glue takes `ImeHints`: `ime::OverlayHint` has the field `hints` in place
  of `content_type`, `ime::published_content_type` is replaced by `ime::published_hints`, and
  `ime::overlay_attributes` takes `ImeHints` as its first argument. Migration: read and pass
  `ImeHints` (see the `ImeHints` entry for the old values).
- The IME state JSON the Android shell hands its Kotlin side (`nativeImeState`) and the iOS shell
  hands Swift (`frust_ime_state_json`) carries eight boolean keys (`secret`, `autocorrect`,
  `suggestions`, `learning`, `smartPunctuation`, `autocapitalize`, `emptyBackspace`,
  `passwordAutofill`) in place of the `contentType` string. The bundled Kotlin and Swift read the
  new keys. Migration: a host with its own copy of that native code reads the flags.
- `frust-drive`: `Contribution::AndroidThemeParent`'s `parent` is a `Cow<'static, str>` and
  `PluginAddError::AndroidAppThemeMissing`'s `parent` is a `Box<str>`, so a manifest can name the
  parent at run time (see Added). A pattern or literal that used them as `&'static str` no longer
  compiles. Migration: build the contribution with `parent: "…".into()`, and read either field
  with `&*parent` or `parent.as_ref()`.
- `frust-tui`: the engine's `Message` gains `AddPluginDiscovered`, its `Effect` gains
  `DiscoverPlugins`, `Effect::AddPlugin` gains the field `catalog`, and `AddPluginDialog` gains the
  public fields `catalog` and `warnings`. Neither enum is `#[non_exhaustive]`, so an exhaustive
  `match` or a struct literal no longer compiles. Migration: add the arms and fields.
- `frust_beui::components::key_value::TimelineStep` and `TimelineView` gain a defaulted `State`
  type parameter, and `TimelineStep` no longer implements `Clone`, `PartialEq` or `Eq`, because it
  can hold views; `timeline` is generic over `State`. Migration: build a step again where it was
  cloned, and compare the values the step was built from rather than the step.
- `frust_beui::components::animated_badge::FILL_ALPHA` and `BORDER_ALPHA` are removed; the animated
  badge's fill and border come from `tint`. Migration: use `frust_beui::tint(theme, tone)` for the
  badge's colours.
- On Android and iOS every hardware key is offered to the widget tree before the platform text
  system, a focused text field included. In 0.6.8 the platform text input kept typing, Enter,
  Backspace, Delete, the clipboard and select-all chords and (on iOS) the caret keys while a field
  was focused, and the tree got none of them as keys (Android's Enter came as the field's editor
  action). A handled press is consumed; a declined one falls back
  to the keyboard app or UIKit (on Android, after that, to the edit command for Ctrl+C/X/V/A or the
  text fallback), and a declined Enter in a focused field, bare or modified, reaches the field once
  (on Android it is consumed and no editor action follows). The stock `text_input` leaves typing,
  Backspace and Delete, the platform edit chords and (on iOS) the caret keys to the platform, and
  handles hardware Enter itself at the first offer; an `on_key` hook that returns `Handled` wins.
  While a composition is live it leaves every key to the platform: on Android an Enter the keyboard
  app does not consume ends the composition and then submits (or inserts a newline in a multi-line
  field), and a bare Escape the keyboard app passes on is consumed, never read as Back. A press the
  field leaves to the platform reaches no binding, menu item, modal Escape or Tab traversal around
  it and answers `KeyVerdict::LeftToPlatform`. On Android and iOS an Alt (Option) character press
  is a chord carrying its base character (`Alt+B` reads as `b`), a focused field included; in 0.6.8
  it typed the Option character there. Migration: an `on_key` hook on a field returns `Ignored` for
  every key it does not act on, or the field stops typing those keys; a custom editable calls
  `EventCtx::leave_key_to_platform` for the keys the platform should type (see Added); a field that
  wants the platform to type an Alt character declines that chord.
- A soft-keyboard backspace with nothing to delete (no selection, no composing or marked text, caret
  at 0) is delivered to the focused widget as a Backspace key press and release on iOS and Android,
  the first one after composing text was deleted included, where before it was dropped. On iOS
  `hasText` stays true for a field with `ImeHints::empty_backspace`. Migration: a field whose key
  handling acts on Backspace now also runs for this press; check one that assumed a hardware
  keyboard.
- Mouse and trackpad input from the iOS and Android shells: hover, secondary and middle click and
  scroll reach the app as mouse input, where before a pointer was read as a finger. Finger and
  stylus touches keep their path. Android cancels mouse buttons still held when the surface is
  destroyed, so the tree keeps no pointer capture from them. Migration: an existing iOS app adds
  the Info.plist key `UIApplicationSupportsIndirectInputEvents` (`true`) for iPadOS clicks to
  arrive (the app template and the playground set it), and code that read a mouse as a touch
  handles mouse input.
- The Glyph command palette takes ArrowUp and ArrowDown (wrapping), Home and End, PageUp and
  PageDown and Enter while its field has focus, and a hovered row is highlighted; with two or more
  groups it takes Tab and Shift+Tab to jump between groups, where before it left them to focus
  traversal. Home and End move the highlight, not the caret. The panel stops at 72% of the area's
  height (`DEFAULT_MAX_HEIGHT_FRACTION`) and its rows scroll. Migration: an app that relied on these
  keys reaching the field or the focus traversal handles them in the palette's `on_key` hook (see
  Added), which runs first; set `max_height` for another cap.
- Glyph tooltips also open when a mouse pointer rests on the target (`HOVER_DELAY`, 600 ms, by
  default); a long press still opens them. Migration: `.hover(false)` keeps a tooltip to the long
  press.
- Overlay content receives every `Housekeeping` pass, whether or not its surface is shown; before,
  only while a focus notice was open. Deferred work inside floated content (`use_effect` effects,
  pending results) now drains while the surface is hidden. Migration: a widget inside floated
  content that acts on `InputEvent::Housekeeping` must not assume its surface is shown.
- On macOS an Apple-family adapter that is not downlevel-clamped takes the engine's desktop tier, so
  GPU memory use rises. The image atlas becomes 2048-square with eight layers (128 MiB; it was
  1024-square with four layers, 16 MiB, or 2048-square with four layers, 64 MiB on the large tier),
  and the retained-page budget becomes 256 MiB (it was 32 MiB or 64 MiB). iOS keeps the mobile
  tiers. Migration: none in code; budget for the larger allocation on macOS.
- Under `PageTransition::ReducedCrossfade`, heroes shared by two pages no longer fly: each
  crossfades with its page. The navigator keeps only the resolved preset, so this also holds when
  an app picks `ReducedCrossfade` itself with reduce motion off. Migration: an app that wants hero
  flights picks another preset.
- The `Tester` fails a test whose frame the engine's scheduler would refuse (a layer shape it does
  not serve, say), where before only `validate_scene`'s checks applied. The check cannot see the
  adapter's texture ceiling, retained-page residency or refusals raised while encoding on a device.
  Migration: a test that produces such a frame on purpose opts out with
  `TesterOptions::allow_refused_frames(true)`.
- The beUI `alert`, `status_badge` and `animated_badge` paint from the shared status tint. Their
  fills are now solid mixes of the tone's hue into the surface (14 %) and their borders a 34 % mix,
  where before they were alpha washes of the hue over whatever lay behind. Their ink steps toward
  `on_surface` until it reaches 4.5:1 against the fill. The badges' Info hue now follows the
  accent (`primary_container`), as the alert's already did, where it was `primary`. Migration:
  regenerate golden images of these parts.
- The beUI `tabs`, `switch`, `select`, `combobox`, `multi_select`, `checkbox`, `radio`, `avatar`,
  `range_slider` and `theme_toggle` take their sizes from the theme's `BeuiMetrics`, so under the
  touch set or an app's own metrics they size differently than in 0.6.8: `checkbox`, `radio` and
  `switch` grow their laid-out box and hit box to the touch floor and keep their painted size, tab
  triggers grow their hit box (a press inside a trigger's painted box still selects that tab, and in
  the grown margins only an enabled tab takes it), and select popup rows clear the floor. The
  comfortable set has no touch floor. Migration: check layouts that hold these controls under
  `Density::Touch`, or attach metrics of your own with `theme_with_metrics`.
- Tab order changes in an app that uses the beUI, shadcn and Glyph controls named under Added: Tab
  now stops on them, where before it passed over them. An overlay opened from one of those beUI
  controls returns focus to that control when it closes, not to the field that had focus before.
  The beUI `checkbox`, `radio`, `switch` and `range_slider` and the shadcn controls draw their focus
  ring for keyboard focus only, where a pointer press drew it before. Migration: check the forms and
  overlays that mix these controls with text fields.
- A `frust-database` handle whose recovery `ROLLBACK` failed (an I/O error mid-rollback, disk full)
  is marked as stuck in a failed transaction, on the shared connection, so every clone of an
  `Arc<Database>` sees it. Every later call (`execute`, `query`, `transaction`, `schema_version`,
  `migrate`, `execute_batch`) first retries one `ROLLBACK`; if that succeeds, or the engine reports
  no open transaction, the mark clears and the call proceeds, and otherwise the call runs nothing
  and returns the new `DatabaseError::FailedTransaction`. In 0.6.8 the transaction stayed open with
  no mark, and later bare calls joined it and lost their writes when the handle dropped. The failing
  `transaction` call still returns its own error. Migration: on `DatabaseError::FailedTransaction`
  drop the handle and open the database again.
- On Android a second `CameraSession::take_picture` on a session while an earlier one is still
  waiting returns the new `CameraError::CaptureInFlight` at once and leaves the first call alone.
  In 0.6.8 the second call superseded the first, which then timed out after 15 s although its photo
  might be on disk. Apple is unchanged: overlapping captures proceed. Migration: debounce or ignore
  the second tap; the session takes a capture again once the first call returns.
- `frust-models` refuses more model ids with `ModelsError::InvalidModelId`: a component ending in
  `.part.frust-resume.json` (the new resume sidecar), and the reserved suffixes `.part`,
  `.frust-meta.json` and `.part.frust-resume.json` are matched without regard to ASCII case, so
  `model.PART` is refused too. The store sits on case-insensitive file systems on Apple platforms.
  Migration: rename a model id that ends in one of these suffixes in any case.
- `ModelStore::import` holds the same per-id claim as `Downloader::start`, from before the copy
  until the file is stored, so an import while a download or another import of the same id runs
  returns `ModelsError::Busy` and touches nothing, and a download of an id being imported does too.
  In 0.6.8 an import ran alongside a download of the same id. Migration: retry the import once the
  download has finished, or cancel the download first.

### Added

- `text_input` setters `autocorrect`, `suggestions`, `keyboard_learning`, `smart_punctuation`,
  `autocapitalize` and `password_autofill` (each takes a bool, default `true`) and
  `ime_hints(ImeHints)`, which sets every keyboard-behaviour flag at once. `obscured(true)` makes
  the field secret and overrides them; `ime_hints` never does, since an unobscured field publishes
  `secret` false.
- The `password_autofill` keyboard hint flag (`ImeHints::password_autofill`, default on, with
  `with_password_autofill`) and its setters on `text_input` and the beUI input: `false` marks an
  obscured field as a masked value that is not an account password. iOS then gives the field the
  one-time-code content type, which removes the Passwords QuickType button; web keeps
  `autocomplete=new-password` and adds `data-1p-ignore` and `data-lpignore`; Android and desktop
  ignore it. The default behaves as 0.6.8 did.
- `text_input(..).text_size(f32)` overrides only the size of the typed text and placeholder,
  keeps the themed ink and family, follows the theme's text scale, and wins over a `text_style`
  size when both are set. `glyph_search_field` passes it through.
- `EventCtx::leave_key_to_platform`: a widget handling a `Key` or `KeyUp` marks the press as the
  platform text system's before returning `Ignored`. No ancestor, shortcut, menu item or focus
  traversal then acts on it, its release is left too, the dispatch stays unhandled, and
  `RenderRoot::key_left_to_platform` reads it back. `EventCtx::platform_text_input()` reads the
  host's text system (`PlatformTextInput`). A custom editable on Android and iOS uses them.
- `ActionAvatar` (`Initials` or `Image`) and `ActionItem::avatar`: a native-scaffold action drawn
  as a circle at the leading avatar's size.
- `PullToRefreshView::scroll_offset`: with the offset piped, a downward drag over a scrolled-down
  `ScrollView` scrolls instead of starting a refresh. The native-widgets demo's Frust parts page
  puts pull-to-refresh, native switches, a bottom sheet, a masked field and a bottom action bar
  inside `native_scaffold`.
- `GestureDetector::on_secondary_tap` with `SecondaryTapDetails`: a secondary (right) button
  release inside the bounds, with the local position and modifiers; no pointer capture. It fires
  only for the `Up` of the press that recorded it. `SecondaryTapDetails::new(local_position,
  modifiers)` builds the details, so a design system that recognises a secondary tap itself can
  hand them to its own callbacks.
- `EventCtx::pointer_press_seq()`, a per-thread count of pointer `Down`s of any button or contact,
  for a gesture that acts on `Up` only while no newer `Down` came between.
- `CommandPaletteView::on_key`, a key hook ahead of the palette that also runs on the first key
  after a composition ends, and `on_select_with`, selection that reports the held modifiers.
- `on_long_press` and `on_secondary_tap` on Glyph `tab_chips` and `glyph_list_row`. A chip's
  `on_secondary_tap` takes `|state, index, details: SecondaryTapDetails|` and a row's takes
  `|state, details: SecondaryTapDetails|`; `details.local_position` is in the widget's own
  coordinates (the strip for a chip, the row for a row), not window space. A long press fires at
  its threshold on desktop, and a chorded right-click during a held primary press cancels the
  press rather than selecting a chip or pressing a row.
- `frust::authoring::place_with_side`: `place` that also returns the `OverlaySide` a flipped
  overlay landed on. `place` is unchanged. The Glyph popover places through it.
- `TextInputWidget::is_composing()`, and `TextInputWidget` is exported from the `frust` facade.
- `GlyphDockedView::progress(Option<f64>)`, a controlled open extent for a finger-following drawer
  wired to `edge_pan`; clearing a held progress animates from the extent last shown, also after a
  row-width change.
- `glyph_popover` and `show_glyph_popover`: a free-content popover anchored to a window-space
  rect, with flip and clamp placement and an animated exit, which starts from the current enter
  progress when the popover is closed while opening.
- `show_glyph_menu_with(controller, anchor, entries, configure, on_result)`: `show_glyph_menu` with
  a hook that adjusts the built `GlyphMenuView` (for example `max_width`) before it is pushed. The
  helper's own dismissal is attached after the hook and wins.
- `SegmentedControlView::counts`, a count pill after each segment label.
- `menu_header` and `MenuEntry::Header`, a non-interactive title row in a Glyph menu.
- `secondary`, `secondary_selected` and `on_secondary_select` on `glyph_rail`, a second group of
  tiles pinned at the bottom with its own selection; an app-selected secondary tile is revealed
  when the group flows.
- `ShortcutsView::group(name)` names the group of every chord binding added after it on that
  builder, and hint lists carry it as `ShortcutHint::group`. Menu items are not grouped.
- Registered shortcuts are published to the iPadOS hold-Command overlay and to Android's
  keyboard-shortcut helper. iPadOS shows a group as a `Group: ` prefix on the title.
- `RenderRoot::focus_holder_epoch()` and `AppTree::focus_holder_epoch()`: a generation that moves
  when a widget off the live focus chain takes the focus session, when traversal, a focus return
  or a `FocusHandle` request grants another stop, and when the session ends. It stands still for an
  edit and for a re-claim from the live focus chain, which is the holder's own or one by an ancestor
  of the holder or the root widget, so a dialog page claiming focus on its own chrome keeps the
  field's input surface. `focus_epoch` keeps its meaning. The mobile shells key their input restart
  on it.
- `edge_pan(child)`, a screen-edge pan detector: a drag that starts in a thin zone along one edge
  of the child and travels inward reports start, update, end and cancel, with `.edge`, `.zone`,
  `.extent` and `.enabled`. It exports `EdgePanEdge`, `EdgePanUpdate` and `EdgePanEnd`.
- `animated_size(child)`, a box that animates its own width or height when its `.width(..)` or
  `.height(..)` target changes; an axis without a target takes its child's size.
- `request_semantics_refresh()`, flat and under `frust::authoring`: asks every live root to
  republish its accessibility tree on the next frame without a rebuild and without re-recording
  retained paint. Call it when published geometry moved outside a rebuild, once the motion is at
  rest. It can be called from any thread.
- `text_input` takes `.background(Color)` and `.border_color(Color)` for a per-field fill and
  unfocused border, and `.chromeless()` to paint neither. A chromeless field keeps its padding and
  box model, so toggling it does not move the text, but it also loses the accent focus ring: the
  app must draw its own focus cue. The two colour setters have no effect while chromeless.
- `PushOptions::can_pop(Rc<Cell<bool>>)` lets a mounted page decide each Back press. While the cell
  reads `true` the page pops as before. While it reads `false`, Back and a tap on a dismissible
  barrier do not pop and bump the page's `dismiss_signal` once, the edge swipe does not arm, and
  the navigator claims Back even at depth 1. The cell is read at the press, so a handler can flip
  it with no rebuild. It applies to `BackPolicy::Pop` pages only. `ReplaceOptions` gains `can_pop`
  and `dismiss_signal` with the same meaning for a replacement page.
- `Timer::unowned(duration, callback)` arms a timer that is not cancelled when the reactive owner
  current at arming is cleaned up; its lifetime is the handle alone and its callback runs with no
  owner current. `Timer::cancel_handle()` returns a `TimerCancel`, a `Clone + Send + Sync` handle
  that cancels an owned or unowned timer from any thread. `frust::time` exports `TimerCancel`.
- `Router::replace_with(location, PushOptions)` replaces the top page with a page pushed with those
  options (back policy, barrier, `can_pop`, dismiss signal, transition and result callback). The
  outgoing page's pending result callback moves to the page that takes its place (the leaf, a
  shell page being placed, or the error page) and fires once when that page is popped. A leaf
  given its own `on_result` keeps it, and the outgoing callback is dropped. Plain `replace` drops
  the outgoing callback.
- `FolderGrant::display_name()` returns `Result<Option<String>, FileDialogError>`: the granted
  folder's label, `Ok(None)` when it has none. For a local path (desktop and iOS) it is the last
  path component and does not block. On Android it asks the tree root document for its display name
  in one blocking host query, which fails with `UiThread` on the UI thread and with `AccessLost`
  when the grant is gone.
- `frust-photo-library` gains a `test-support` feature (off by default) with the listing
  constructors an app's tests need: `Asset::for_test(id)`, `Album::for_test(id)` and
  `AssetCursorPage::for_test(items)`, which builds a last page. Every other field takes a neutral
  default.
- `frust-photo-library` finds and exports RAW files. `Asset::raw: Option<RawResource>`
  (`content_type`, `file_name`) is filled under `AssetQuery::with_details`;
  `ExportOptions::resource(ExportResource::{Primary, Raw})` picks the file `export_original` and
  `decode_asset` use, and `PhotoError::NoRawResource` answers a `Raw` request for an asset with no
  RAW file, a video included. On iOS the RAW file is a photo resource of the asset, so a RAW+JPEG
  pair is one item with both files; on Android `raw` is set when the row itself is a RAW file and
  no JPEG is paired with it. Detection covers DNG, CR2, CR3, NEF, ARW, RAF, ORF and RW2. iOS
  `size_bytes` stays `None`. The `test-support` feature adds `Asset::with_raw`; `RawResource::new`
  builds the value.
- `.yield_drag_at_edge()` on `scroll_view` and `list_view` lets an enclosing same-axis
  `GestureDetector` (a bottom sheet around a list) take the drags that would only pull the scroll
  past its edge. One decision is made at the `Down`: resting at an edge the scroll leaves the
  pull-away direction to the detector, and mid-content, moving or displaced it takes both; nothing
  to scroll takes neither. There is no hand-off after the scroll took the drag, it is same-axis
  only, and a detector separated from the flagged scroll by another scroll surface is not covered.
- `use_effect(deps, effect)` runs `effect(&mut State, &D)` when the value `deps` returns changes.
  Call it in `Component::init` of a component hosted with `component(..)`. In a root component's
  `init`, in `build` or in a handler it registers nothing and logs a warning. The effect runs once
  after the first build, then once per changed value, with the latest value when several writes
  land before a frame. A write from any thread runs it on the next frame. An effect that keeps
  writing its own `deps` is bounded per frame, with a rate-limited warning.
- Desktop menu Cut, Copy, Paste and Select All items: `MenuItemSpec::edit(MenuEditCommand)` acts on
  the focused widget at `Mod+X`, `Mod+C`, `Mod+V` and `Mod+A`. A focused text field takes the chord
  first, then the app's shortcuts, then the menu item.
- `set_menu_item_enabled(id, enabled)` and `set_menu_item_label(id, label)` change a native menu
  item at runtime by its id, for example on a language change. A change is applied before the next
  input reads the menu and after the frame's rebuild. Restating an item's current value owes no
  frame. A role item keeps its platform text. The facade re-exports `push_menu_event(id)` under
  `test-support`, so a test can drive a menu activation.
- Desktop exit-path logs in `frust-shell-desktop`, at info level: `exit: event loop returned`,
  `exit: clipboard shutdown took N ms`, `exit: joining the render thread`, `exit: render thread
  joined after N ms` and `exit: shell returned`. If the render thread is still running after 2 s,
  one warning, `exit: still waiting for the render thread after 2000 ms`, is logged, and the wait
  goes on unbounded.
- Navigator `PageToken`, `PushOptions::token` and `NavigatorController::pop_page`,
  `pop_page_with_result` and `has_page`: a page marked with a token is removed by identity, wherever
  it sits in the stack when the pop is applied.
- `ScrollView::shrink_wrap`, `FlexChild::loose` and `ContainerView::fill_brush`.
- Glyph `glyph_list_row` and `GlyphListItem::selected`; accordion `leading`, `count` and `trailing`;
  tag `leading` and `secondary`; dialog `title_trailing` and `semantics_label`; stat_card
  `value_size`, `padding`, `value_color`, `label_color` and `background`.
- Glyph workbench components: `glyph_rail` and `rail_item`, a vertical navigation rail with badges;
  `tab_chips` and `tab_chip`, a chip tab strip with index, status, close and actions;
  `glyph_status_bar`, `status_segment` and `status_view`; `section_header`; `glyph_search_field`;
  `glyph_table`, a sortable data table with a fixed header, a virtualized body and selection;
  `glyph_stepper`, a numeric stepper with press-and-hold repeat; and `glyph_two_pane` and
  `pane_section`, a two-pane settings layout that collapses to one pane on a narrow width.
- Glyph marks and key caps: `count_pill`, `count_pill_n` and `status_dot`; `glyph_kbd`,
  `glyph_kbd_chord` and `glyph_kbd_for`, with `MenuItem::shortcut` and `shortcut_parts` drawing
  trailing key caps on a menu row and `max_width` on the menu view; `AvatarView::status`,
  `status_color` and `corner_badge`.
- Glyph feedback: `alert_with`, an alert with an action slot; `AppBarView::banner_action` and
  `BannerVariant::Info`; `toast_spec`, `toast_host_with` and `ToastDismiss`, a typed toast host with
  actions, a per-toast duration, sticky toasts and ids.
- Glyph overlays: `GlyphSheetSide`, with side sheet `side`, `max_width` and `drag_to_close`, so a
  side sheet can be a leading drawer; `glyph_docked`, a docked panel that shares a row with its
  content and overlays it on a narrow row; command palette `group`, `glyph`, `icon`, `detail`,
  `matches`, `hint_keys`, `enabled`, `highlighted` and `on_highlight`, `max_height`, `width`,
  `footer`, `empty` and `preview`; tooltip `hover`, `hover_delay` and `HOVER_DELAY`.
- The Glyph catalog example gains a Workbench section with a demo of each of these.
- `TransitionSpec::with_pop_timing` gives a page's pop its own `Timing`, used by programmatic and
  staged pops and ignored under reduce motion; the interactive edge-swipe settle keeps its spring.
- `hero(..).corner_radius(..)` rounds a shared element: the radius is declared per endpoint,
  interpolated across the flight and clipped in screen space, and the hero clips its child at rest
  too. `f64::INFINITY` is a capsule. Each endpoint's radius is capped at half its rect's shorter
  side before the two interpolate, and an endpoint with no radius counts as 0.
  `PaintCtx::report_hero_rounded` reports a hero's rect with its radius for a custom hero widget.
- `GestureDetector::defer_to_nested_drags()` is an opt-in (off by default, so nothing changes
  without it): the detector does not start a drag when something inside it claimed that drag's
  axis on the same press, and a vertical or pan drag also stands down for a scroll below that can
  take its vertical direction, flagged with `yield_drag_at_edge` or not. A claimant on the other
  axis never blocks it: a vertical sheet around a vertical slider leaves the drag to the slider,
  and around a horizontal slider it behaves as before. Under an opted-in detector, a scroll whose
  content fits (and is at rest) leaves the press to a control inside it that claimed the scroll's
  own axis, on any physics, so a short `Bouncing` or `RubberBand` scroll holding a slider does not
  rubber-band for that press; without an opted-in detector above, a fitting scroll still takes it.
- `claim_drag(DragAxes)` declares, from a custom widget's pointer-down, the drag axes it will take
  (`DragAxes::NONE`, `HORIZONTAL`, `VERTICAL`, `BOTH`), exported from `frust_widgets`, `frust` and
  `frust::authoring`. Only `GestureDetector`, `pan_zoom` and the core, Material, shadcn and beUI
  sliders declare theirs; every other drag-taking widget (`edge_pan`, `draggable`,
  `card_switcher`, a scrollbar thumb and the rest) declares none.
- Perf records name the frames the render engine refused. The raw line (`FRUST_TRACE_RAW`) is format
  v5 and ends with `refused=0|1`, independent of `skipped`; the `frust-perf frame` summary line
  reports `refused=` and leaves refused frames out of its duration percentiles (they still count
  toward `over_60hz` and `over_120hz`); `benchmarks/harness/stats.py` leaves them out of both.
  Devtools `FrameStats` carries the flag. A line without the token reads as not refused.
- `frust_engine::validate_frame_plan(scene, root, size)`, a device-free check of the plan stage: it
  runs `validate_scene`, then compiles and schedules the frame at fixed capabilities, so a layer
  shape the scheduler refuses is found without a GPU. It is re-exported from `frust_render`. The
  scheduler gains `frust_engine::schedule::Walk` (`Lazy`, `Eager`), `Schedule::build_walk` to run
  one walk alone and `Schedule::build_frame_walked`, which also reports which walk served.
- A continuing run of engine refusals logs a warn-level summary at most once every 2 seconds after
  the first five and the suppression notice: the count since the last summary, the running total
  and the first 160 characters of the latest reason. `EngineRefusalReport` gains `last_reason`.
- `CursorIcon::NwseResize` and `CursorIcon::NeswResize`, the two diagonal resize cursors, mapped
  by the desktop and web shells.
- `GestureDetectorView::drag_cursor(CursorIcon)`: the cursor shown while one of the detector's
  drags is active; it wins over an enclosing `mouse_region` cursor.
- Opt-in two-finger rotation: `pinch_detector(..).rotation(true)`, `PinchRecognizer::with_rotation`
  and `set_rotation`, and `ROTATION_SLOP`. Off by default, so a pinch is unchanged; on, a turn past
  the slop begins a gesture and `ScaleEvent::rotation_delta` reports it. `pan_zoom` ignores it.
- The desktop shell maps the macOS trackpad rotate gesture to a `Scale` event carrying
  `rotation_delta` and a neutral scale.
- `TextLayout::aligned_to(width)`, a copy of a layout with its lines aligned across `width`
  instead of the break width.
- `grid()` (`GridView`) in `frust-widgets`: a non-scrolling grid of equal columns chosen from
  `min_column_width`, with `max_columns`, `gap`, `column_gap`, `row_gap` and `stretch_rows`. Under
  an unbounded width it keeps columns of `min_column_width` (or the widest child) and wraps at
  `max_columns`.
- `frust_beui::theme_with_metrics` and `install_with_metrics`: attach an app's own `BeuiMetrics`
  instead of a `Density` preset, for example larger sizes on a large desktop display.
- `BeuiMetrics` gains the text steps `text_lg`, `text_xl`, `text_2xl` and `text_3xl` (comfortable
  18/20/24/30, touch 19/22/26/32) next to `text_xs`, `text_sm` and `text_base`.
- `frust_beui` tint tokens: `StatusTone`, `Tint` and `tint(theme, tone)`, an opaque fill, a border
  and an ink per tone whose ink reaches a 4.5:1 contrast against the fill (black or white when
  `on_surface` cannot).
- `frust_beui::components::input::textarea`: a multi-line form of the beUI input.
- `frust_beui::components::disclosure`: a header that shows or hides its content, with its own open
  flag or a controlled one. The header answers an accessibility Click itself, so a VoiceOver double
  tap on a plain header opens and closes it.
- `frust_beui::components::choice_group` with `choice_card`: a single-select group of described
  cards, with radio-group arrow keys and optional equal columns.
- `frust_beui` timeline: `TimelineView::horizontal`, `TimelineStep::leading` and
  `TimelineStep::trailing`, and a step's detail line published as its accessibility description.
- The beUI `button`, `checkbox`, `radio`, `switch`, `range_slider`, `select` trigger and `tabs`
  are Tab stops while enabled (a stateful `button` not while it is busy). Each reports itself as
  the focused node to assistive technology and draws its ring for keyboard focus only. A focused
  `button` fires on Enter and on Space, once per press. The `tabs` strip is one stop whose roving
  trigger is always an enabled one, and Tab enters only the active panel.
- The shadcn `checkbox`, `switch`, `slider` and `radio_group` are Tab stops while enabled, with the
  same focus reporting and ring. The radio group is one stop whose roving item is an enabled one.
- The Glyph `fab` is a Tab stop while enabled: Enter or Space presses it once through its tap
  callback, it reports its focus to assistive technology, and it draws a ring for keyboard focus.
- A plugin manifest's `[package.metadata.frust.plugin.android]` table takes an optional
  `theme-parent` key, the parent style of the app's `FrustAppTheme`, checked as a style name before
  it reaches `themes.xml`. When installed plugins declare different parents, the kept one is the
  plugin whose parent `FrustAppTheme` already has, and each other is reported pending, naming both;
  a parent no installed plugin declares, or an activity theme that is itself an accepted Material
  theme, is no conflict. With none applied yet, the first manifest-described plugin by id decides,
  and `sync_plugins` applies plugins in id order.
- The `frust-tui` Add Plugin dialog lists the plugins a project's dependencies declare as well as
  the built-in ones. It opens at once on the built-in cards, discovers off the UI thread, merges
  the result with the cursor and chosen features kept, shows discovery warnings, and adds a declared
  plugin from that catalog.
- `ModelStore::import_verified(source, id, licence, expected_sha256)` (feature `hub`) stores the
  copy as verified only when its SHA-256 matches the expected digest, in either case. A mismatch
  deletes the copy, keeps any model already stored under the id and returns
  `HubError::Integrity`; a malformed digest is refused before copying.
- `frust-secure-storage` option builders, so an app no longer assigns fields on a `Default`:
  `AuthOptions::with_allow_device_credential`, `with_invalidate_on_enrollment`, `with_validity` and
  `with_prompt`; `PromptSpec::new(title)` with `with_subtitle` and `with_negative_button`; and
  `StoreOptions::with_accessibility` and `with_auth`. Each sets one field; the fields stay public
  and the defaults are unchanged.

### Changed

- The VS Code extension no longer offers a `projectRoot` launch setting: the debug adapter never used
  it. A `launch.json` that still has the key keeps working.
- With the `hub` feature, `ModelStore::import` records the SHA-256 of the copied bytes in the
  model's manifest; the model stays unverified.

### Fixed

- beUI `pull_to_refresh`: native views inside the pulled content follow the pull, and the indicator
  stays below the top window inset that reaches it, so over a full-bleed scroller under floating
  bars or a status bar it is no longer drawn under them.
- `native_scaffold`'s bottom edge fade no longer covers a frust bar pinned above the keyboard: while
  the body is resized for the keyboard, the fade uses the body's keyboard-adjusted bottom inset.
- On iOS, `native_scaffold(..).large_title(true)` with `.scroll(..)` now stretches, collapses to the
  inline title and returns at the top as the frust body scrolls, and the scaffold holds the body's
  top padding while it collapses so the content does not jump. Before, the title stayed large and
  the body scrolled under it.
- An aligned `text` or `rich_text` (End, Right or Center) no longer paints outside its box in a
  parent that lets it shrink. Its lines were aligned across the offered maximum width, not the box
  it reports. An aligned text in such a parent now hugs its content; give it a width or align it
  with the parent to place it. `Justify` lines are stretched across the box as well.
- A Glyph menu or dialog closed while it is opening exits from its current enter progress and no
  longer jumps to full size; one closed before its first frame is removed with no animation.
- On Android, connecting or removing a hardware keyboard relaunched the activity and lost the
  app's state. New apps declare `keyboard` and `navigation` in `android:configChanges`; an existing
  app needs the same edit in its `AndroidManifest.xml`:
  `orientation|screenSize|keyboard|keyboardHidden|navigation|uiMode|fontScale`.
- The Glyph command palette takes the keyboard when it is opened from code, even over a focused
  field, and draws its typed query in the theme's ink rather than a fixed light one.
- On iOS, moving focus from one editable to another during a composition could push the first
  field's text into the second; the composition now ends and the input mirror is reseeded on the
  move.
- On Android, moving focus between two active fields holding identical text left the first field's
  composing region live on the second; input now restarts on the move.
- Accessibility bounds of content inside a `DetentController`-driven surface are published at the
  painted position once the surface settles, jumps, is placed or changes extent, and those of
  content inside a scroll surface once the scroll comes to rest. Before, assistive technology and
  UI tests saw the bounds one resting state behind.
- A long press that flips an earlier `Either` sibling (a header that changes when selection starts)
  keeps receiving its move updates and its end, where it used to be cancelled in the same pass.
- On Android a picked item from the local library picker carries its library asset id in
  `PickedItem.asset_id`, where it was always `None`. The host finds the picked URI's MediaStore row
  and confirms it by size when the picker reports one, since the picker masks the display name;
  with no size it requires the display name to match. Cloud-only and document-provider items, other
  picker providers, a missing library permission, an unknown media type and a mismatch stay `None`.
- A Glyph sheet, side sheet or dialog (and the shadcn, Material and beUI modal hosts and the
  Material bottom sheet) whose exit completed after another page was pushed removed that newer page
  and left itself as an invisible modal page; each now removes its own page by token. The Material
  and beUI hosts used to refuse that pop and spring the panel back open, and now close. A Glyph
  sheet or side-sheet handle close and a Material `ModalDismiss` request made on a still screen did
  nothing until the next unrelated frame. An exiting Glyph sheet, side sheet or dialog no longer
  delivers input to its content.
- During a pop, a hero's destination is no longer empty once the leaving page has faded out: a hero
  paints in place on any frame where the page that would paint its morph is fully transparent.
- A page fading during a transition with many translucent children no longer drops its frames: the
  scheduler now serves the tree with a second, eager walk instead of refusing it, at the cost of
  extra render passes for the frame.
- A backdrop inside a layer below full opacity no longer counts toward the per-frame backdrop cap,
  as the engine already drops it, so such a frame is no longer refused for it. The count can still
  run high, and refuse the frame, when a retained body's layer brackets are unbalanced.
- A scroll surface with nothing of its own to report (its content fits, or its physics refuses
  drags) now hands up the report of a same-axis scroll nested inside it, so an outer scroll defers
  to that nested scroll for a direction it can take, as the nested-scroll rule states. Before, the
  outer scroll took the drag over and cancelled it.
- Moving focus from one widget to another reaches assistive technology at once. Before, a screen
  reader could keep naming the previous widget until the next change to the tree. A claim by an
  ancestor of the focused widget (a dialog page claiming focus on a press on its own chrome) is
  told as well, and the field inside keeps its input surface. A focusable root widget that holds
  focus is reported as the focused node.
- `text_input` reports itself as the focused node whenever it holds focus, including after Tab or a
  focus return. A disabled field never does; a read-only one does.
- The shadcn `button` reports itself as the focused node while it holds focus.
- The baseline `button`, `checkbox`, `radio` and `slider` draw the focus ring `FocusRingPolicy`
  describes: a 2 px ring 2 px outside their shape (the slider rings its thumb) in the theme's
  primary role, under the default policy for keyboard focus only. A disabled button draws none, and
  layout is unchanged.
- The Material filled text field paints its `surfaceContainerHighest` container, resolved from the
  theme at paint time (4 % `onSurface` when disabled), as its docs say; the outlined variant is
  unchanged. The Material full-screen dialog's header close button runs the staged exit, like
  Escape and Back, and `on_dismiss` fires once at its end.
- While an interactive edge swipe is undecided, the navigator publishes its depth, `can_pop`, back
  interest and the top page's `can_pop` cell with the dragged page still counted, so a Back press
  while the finger holds the swipe no longer leaves the app at depth 2. A Back press or a pop in
  that window completes the swipe and pops nothing beneath it. A primary press that arrives while a
  swipe is still live settles that swipe as a cancel, for a gesture whose end never arrived.
- A `frust-models` download resumed from a part file sends the stored strong ETag (else
  `Last-Modified`) as `If-Range`, only to the origin that served the bytes, so a file changed
  upstream restarts from zero instead of being appended to. A part recorded for another URL is
  discarded. The resume sidecar is removed with its part and never listed as a model.
- The Glyph chat text filters show the hidden characters U+2060 to U+2064, U+00AD, U+061C, U+180E
  and the tag characters as `?`; the URL filter also replaces the variation selectors. Body text
  keeps emoji presentation and the England, Scotland and Wales flag tag sequences, and no other tag
  run.
- The shadcn `input` and `textarea` paint upstream's `dark:bg-input/30` in a dark theme: the
  `--input` token at 30 % over what is behind the field, halved when disabled, where they painted
  the opaque `surface` role. An `input_group` paints the same wash behind its addons and control,
  and a flush field inside it paints none of its own. Light themes are unchanged.
- A shadcn `radio_group` whose app rejects the value an arrow key reports tells assistive
  technology that focus moved to the new item. Before, the published tree kept naming the previous
  item until something else in it changed.
- On macOS, Windows and Linux a radio button (the baseline, Glyph, Material, beUI and shadcn ones)
  tells assistive technology whether it is selected. Those platforms read a radio's checked state,
  which Frust did not set, so VoiceOver named the button and never said "selected".
- The controls inside a closed beUI modal, drawer, bottom sheet, `command_palette` or
  `morphing_search`, and inside a shadcn sidebar sub-menu hidden by the icon rail, are no longer
  Tab stops. Before, Tab could move into a field nobody could see.

## 0.6.8 — 2026-12-06

A patch release (the 0.6.x line continues) about input and what assistive technology reaches:
keyboard and pointer input (key release, held modifiers, hardware keyboards on phones and tablets,
hover regions), menus and shortcuts that work on every desktop OS, accessibility actions delivered
to the widget that published the node, and overlay floats that hide under a covering route and are
published at the place they are drawn. It also adds text-field and layout pieces (keyboard types,
alignment, baselines, an item strip, sheet detents), themes that follow the OS light/dark setting,
and display features such as a fold. The minimum supported Rust version is unchanged at 1.89
(`frust-onnx` alone needs 1.92), and no crate is new.

The release has twenty-eight source and behaviour breaks, each listed under Breaking with its
migration. Source breaks: `InputEvent` and `OverlayEventKind` gain key-release and
accessibility-action variants, `ImeState` gains `keyboard_type`, `WindowInsets` gains display
features, `CrossAxisAlignment` gains `Baseline`, `AppTree` gains `set_modifiers` and
`cancel_held_keys`, `AppTree::perform_accessibility_action` takes the action data,
`ThemeOverrideWatcher::poll` returns `OverridePoll`, `MenuItemSpec::with_accelerator` becomes
`with_shortcut` and `with_chord`, `frust-shell-web`'s `InputState` drops `Copy` and `PartialEq` and
its `OverlayHint` gains a field, and `frust_glyph::GlyphInk` is `#[non_exhaustive]`. Behaviour
changes to published APIs: a removed view closes the callbacks it still owes, an accessibility Click
is offered to the widget that published the node before a tap (and a radio without `on_select`
offers none), floated surfaces are published in the accessibility tree, an `OverlaySlot` owner
drains edit commands after an unclaimed event, `overlay_portal` floats and the design-system
tooltips hide under a covering route, overlay hosts take focus as they open, hardware keys on
Android and iOS reach the app, menu chords fire on every desktop OS and a native accelerator is
offered to the focused widget and the app's shortcuts first, `shortcut_hints` lists menu chords,
`text_input` keeps its placeholder while focused, a single-line field applies its style's
alignment, and `DetentController`'s `drag_by`, `jump_to` and `set_extent` act on a drag
differently. In the plugins, Glyph colours follow the theme, the Material range slider publishes a
node per thumb, the Material navigation bar and the Glyph app bar consume the side insets, shadcn
and beUI static text is published as a value, and the beUI knockout bracket publishes no in-window
part a small block clips away.

### Breaking

- `InputEvent` gains `KeyUp(KeyEvent)`, a key's release routed down the focus path, and
  `ShortcutReleased(ShortcutId)`, a broadcast naming the shortcut whose key was released;
  `OverlayEventKind` gains `ShortcutReleased(ShortcutId)`. Neither enum is `#[non_exhaustive]`, so
  an exhaustive `match` on either no longer compiles. Migration: add the arms. A container sends
  `KeyUp` to its focused child (route on `InputEvent::is_focus_routed()`) and forwards
  `ShortcutReleased` to every child like any other broadcast (`is_broadcast()`); an overlay owner
  forwards `OverlayEventKind::ShortcutReleased(id)` into its pod as
  `InputEvent::ShortcutReleased(id)`.
- `InputEvent` gains `Semantics(SemanticsAction)`, a broadcast carrying an accessibility action to
  the widget that published its target node, and `OverlayEventKind` gains
  `Semantics(SemanticsAction)` for an action aimed into a modal surface. An exhaustive `match` on
  either no longer compiles. Migration: add the arms. A container forwards `Semantics` to every
  child like any other broadcast (`is_broadcast()`); an overlay owner forwards
  `OverlayEventKind::Semantics(action)` into its pod as `InputEvent::Semantics(action)`.
- `ImeState` gains a public `keyboard_type: KeyboardType` field (`ImeState::keyboard_type`, the
  layout hint under Added). Migration: a struct literal naming every field adds `keyboard_type:
  KeyboardType::Text`, and an exhaustive destructuring pattern adds the field or `..`.
- `WindowInsets` gains the public fields `display_features` and `vertical_bar_edge` (see Added).
  Migration: code that built it with a struct literal switches to `WindowInsets::new(view_padding,
  view_insets)` plus the `with_corner_insets`, `with_display_features` and `with_vertical_bar_edge`
  builders; an exhaustive destructuring pattern adds the two fields or `..`.
- `AppTree` gains two required methods, `set_modifiers(Modifiers) -> bool` and
  `cancel_held_keys() -> EventOutcome`, which the mobile shells call for hardware keys. Migration: a
  custom `AppTree` delegates them to `RenderRoot::set_modifiers` and `RenderRoot::cancel_held_keys`;
  a test double answers `false` and `EventOutcome::default()`.
- `AppTree::perform_accessibility_action` takes the request's `Option<accesskit::ActionData>` as a
  third argument; the desktop, Android and iOS shells pass it. Migration: a custom `AppTree`
  implementation (a shell, an embedder or a test double) adds the `data` parameter to its method; a
  caller passes `request.data`, a test `None`.
- `frust_shell_common::ThemeOverrideWatcher::poll` returns `Option<OverridePoll>`
  (`Pinned(Theme)`, `Following(Theme)` or `Cleared`) in place of `Option<Option<Theme>>`, and
  `frust_shell_web::theme_after_override_poll` takes it. Any code that polls the watcher is
  affected; the facade API is unchanged. Migration: `Some(Some(theme))` becomes
  `Some(OverridePoll::Pinned(theme))`, `Some(None)` becomes `Some(OverridePoll::Cleared)`, and the
  new `Some(OverridePoll::Following(theme))` arm installs the theme at the platform's current
  brightness without setting the pinned flag. `frust_shell_common::theme_override_active()` reports
  a pinned override only: it is `false` while a following override is installed.
- Removing a widget now closes the callbacks it still owed, after the diff that removed it.
  `GestureDetector` fires what a pointer cancel would have (`on_tap_cancel`, drag cancel,
  `on_long_press_cancel`, a held tap); a navigator leaving the tree delivers its queued
  `push_for_result` results, then an empty result for each page still open; `TextInput` reports
  `on_composing_change(false)` and `on_focus_change(false)` if each had reported `true`;
  `DragTarget` fires `on_leave` once if engaged. Delivery needs the removed view's teardown to run
  under the root's or a `Component`'s build context, so a hand-written container calls
  `teardown_child` for a child it drops. These used to die with the widget, except that a focused
  `TextInput` reported `on_focus_change(false)` when it still received a pass before removal.
  Migration: a closing callback can now run after the UI it refers to was removed, so a closure
  that indexes state by a position captured at build time must tolerate the item being gone, and a
  `push_for_result` callback handles the empty result.
- An accessibility Click is offered first, as a routed action, to the widget that published the
  node; the tap at the node's centre is now the fallback when nothing answers. `Button`,
  `checkbox`, `radio`, `icon_button`, the links of `rich_text` and a `drag_target` that accepts a
  click-drop answer a Click aimed at their own node with the callback and gating a tap runs, so a
  float drawn over them no longer takes the activation (before, a `Button` under a floated surface
  activated the float's control at the same point). A baseline `radio` with no `on_select` no
  longer offers Click to assistive technology; before, the activation only pressed it.
  `draggable` still takes the synthesized tap, a node published inside `without_tap_fallback` gets
  no fallback tap (see Added), and a `rich_text` link cut off by `max_lines` still has no node.
  Migration: read a screen reader's activation of these controls from the control's own callback,
  not from a pointer handler around it, which no longer sees a tap; give a radio an `on_select` if
  assistive technology should activate it.
- Floated surfaces are now published in the accessibility tree at the place they are drawn, while
  they are shown: an `overlay_portal` float, the selection toolbar (its buttons follow the text
  field's or the selectable text block's node, and its Cut, Copy, Paste and Select all answer a
  routed Click with no synthesized tap), and a float kept above a transparent route, published
  before the covering page's nodes. A float hosted inside another floated pod is not published. The
  Material tooltip and rich tooltip, the shadcn tooltip and hover card, and the beUI tooltip are
  among them: a tooltip is one node with the tooltip role; the rich tooltip publishes its title,
  body and action buttons; a hover card's content is ordinary content. Before, a screen reader
  could reach none of these. Migration: a test that finds a text by `text(..)` and
  expects one match narrows its finder when a shown float repeats that text; a hand-written
  `OverlaySlot` owner calls `slot.semantics(ctx)` from its own `Widget::semantics` to publish its
  float (see Added).
- An `OverlaySlot` owner that hosts a selection toolbar must drain the queued edit commands
  (`EventCtx::take_edit_commands`) after the slot's `event` returns `None` as well as `Some`: a
  routed accessibility action is forwarded into the float unclaimed, and a verb it queues is lost
  otherwise. Migration: drain after every `event` call on the slot; `text_input` and selectable
  `rich_text` do so.
- `overlay_portal` floats now hide on the first frame another route covers their page, and return
  when the covering route's exit transition has finished; they used to stay painted and tappable
  above the covering route. A page under an opaque route is not painted at rest, so its floats are
  not drawn there. The Material tooltip and rich tooltip, the shadcn tooltip and hover card and the
  beUI tooltip hide the same way, with no opt-out. The beUI floating anchored panels (the select and
  multi-select panels) do not hide, and a portal built outside any page is never gated. Migration:
  call `.keep_when_covered(true)` on a portal to keep it drawn and interactive above a transparent
  route (the old behaviour there).
- Overlay hosts take focus when they open, so Escape closes them and keys stop at a modal with no
  click first. Every shadcn, beUI, Material, Glyph and Cupertino modal host does, except the Glyph
  command palette, which takes focus at its first event as before; an anchored host does when its
  caller opts in with `focus_on_appear(true)`. The design-system menus, selects and popovers take
  focus as they open, through that opt-in or their own `AppearFocus`, except a searchable Material
  dropdown and the comboboxes; tooltips never take focus. A bare Tab moves between a modal's
  controls when the modal is pushed as a
  page. The Glyph bottom and side sheets and the Material bottom sheet also close on an Escape that
  a Tab-focused control inside declines. Migration: an app or test that sent keys to the
  page under an open host closes the host first; a modal host has no opt-out, an anchored one takes
  focus only with `focus_on_appear(true)`.
- Hardware keyboards on Android and iOS: presses and releases now reach the app as
  `InputEvent::Key` and `KeyUp`, so shortcuts, Tab traversal, Escape and the arrow keys work with a
  keyboard attached to a phone or tablet. Before, the only hardware keys either shell
  delivered were Android's in a focused field: Enter as the field's editor action (a plain
  `Key(Enter)`) and Ctrl+C, X, V and A as edit commands. With a text field focused, typing, Enter,
  Backspace, Delete and the clipboard and select-all chords stay with the platform's text input (on
  iOS the caret keys too), so a modified Enter, Backspace or Delete does not reach the app with its
  modifiers from a focused field; on Android an Enter under any modifier still runs the field's
  editor action, which the app sees as a plain Enter. On Android a printable key a soft keyboard
  sends as a key event (the AOSP number pad sends digits so) is typed once on the input connection
  and does not reach the key hook or shortcuts. iOS sends no auto-repeat. A key held when the app
  pauses, goes to the background or loses key focus is released. Run on Android with a physical
  Bluetooth keyboard; not yet run on an iPhone or iPad. Migration: a shortcut meant for desktop only
  is installed under `cfg(not(any(target_os = "android", target_os = "ios")))`.
- Menu chords fire on every desktop OS. An item's chord fires it through the shared key path, after
  the focused widget and the app's own shortcuts decline the key, and `menu_events()` reports it; on
  Linux, the BSDs and the zero-config preview, which have no native menu, the chord did nothing
  before. On macOS and Windows a chord becomes a native accelerator only when the accelerator
  shorthand can spell it and the platform can take it without stealing typed keys (macOS: Command or
  Control, or a function key; Windows: Ctrl plus a letter, digit, Space or named key, or a function
  key other than bare F10 and Alt+F4, and never a chord with Ctrl+Alt or the Windows key); any other
  chord shows no shortcut in the menu and takes the shared path. A native accelerator is replayed
  through that path too, offered to the focused widget and then the app's shortcuts before the item,
  so Cmd+C or Ctrl+C in a text field with a selection copies and does not fire a Copy item; a click
  on the item still fires it. Migration: give an item that must fire while a field is focused a
  chord the field declines. An app shortcut bound to an item's chord now takes the key first on
  every OS (on macOS and Windows the item used to fire instead); remove the duplicate binding if the
  item must fire.
- `MenuItemSpec::with_accelerator(impl Into<String>)` is replaced by `with_shortcut(&str)` and
  `with_chord(Chord)`, and `MenuItemSpec::Item::accelerator: Option<String>` becomes
  `shortcut: Option<Chord>`. The shortcut uses the shortcut chord grammar. Migration: write
  `Mod+O`, not `CmdOrCtrl+O`, and spell a key the old form named by its character (`Mod+,`, not
  `CmdOrCtrl+Comma`); `with_shortcut` panics on any token the chord grammar does not know.
- `RenderRoot::shortcut_hints`, `BuildCtx::shortcut_hints` and `PaintCtx::shortcut_hints` list each
  enabled menu item's chord, as `AppGlobal`, after the paint's own declarations. Migration: a
  palette that already adds its menu entries by hand drops them.
- `frust-shell-web`: the public `InputState` no longer derives `Copy` or `PartialEq`, because it
  now records the keys held, and the public `ime::OverlayHint` gains the field `keyboard_type`.
  Migration: `.clone()` where an `InputState` was copied, and compare through its accessors
  (`cursor_position()`, `modifiers()`, `is_composing()`, `has_open_session()`), since its fields
  are private; an `OverlayHint` literal adds `keyboard_type: KeyboardType::Text`.
- `CrossAxisAlignment` gains a `Baseline` variant on an exhaustive public enum. Migration: add an
  arm to any exhaustive `match`; `column` and `item_strip` treat it as `Start`.
- `text_input` keeps its placeholder visible while the field is focused and empty; it used to hide
  it on focus. The beUI input's placeholder now paints the theme's muted role at 60% alpha, as its
  docs said; it painted at full alpha before. Migration: call `placeholder_while_focused(false)` to
  restore the old behaviour on a field; the design-system fields do not expose the opt-out.
- A single-line text field given a centred, end-aligned or right-aligned text style now aligns its
  text, caret and placeholder; the style's alignment was inert before. Migration: call
  `.text_align(TextAlign::Start)` (see Added) to keep a field start-aligned.
- `DetentController`: `drag_by` with no open drag (before any `begin_drag`, or after a release) now
  begins a drag from the shown progress; it used to scrub from the origin the last `begin_drag`
  recorded, `0.0` on a fresh controller. `jump_to` during a drag continues the drag from the new
  position, and `set_extent` during a drag keeps the panel's pixel position. Migration: a caller
  that relied on scrubbing from the old origin calls `begin_drag` at the point it wants; drop a
  workaround that re-seeded a drag after `jump_to` or `set_extent`.
- `frust_glyph::GlyphInk` is `#[non_exhaustive]` and gains `terminal_outline`,
  `terminal_dot_error`, `terminal_dot_warning`, `terminal_dot_success`, `tooltip_border` and
  `tooltip_shadow`, the `GlyphInk` tokens the term block's outline and header dots and the
  tooltip's border and shadow now read (their defaults are the colours drawn before). Migration:
  code that built it with a struct literal starts from `GlyphInk::default_ink()` and assigns
  fields.
- `frust-glyph` colours follow the theme. The tool-call pressed wash resolves from `on_surface` and
  the card-switcher shadow uses the scheme's shadow role, so under the baselines the pressed wash,
  white at 6% before, is `on_surface` at 6% (`#f2ead9` under the dark baseline), and under the light
  baseline the card-switcher shadow ink is the scheme's shadow role instead of black. Under a theme
  without a `StatusPalette`, the status colours (success, warning, info) of the badge, alert, stat
  card, app bar banner and chat style come from the scheme's primary roles (the alert's Info keeps
  tertiary) instead of fixed dark-palette colours. Migration: regenerate golden images of these
  parts; a theme that wants fixed status colours attaches its own `StatusPalette`.
- `frust-material`: the range slider publishes a group holding one slider node per thumb (named by
  `RangeSliderView::semantic_labels`, "Start" and "End" by default), each stepping its own thumb,
  in place of one slider node announcing the pair as one string. Migration: a test that found the
  slider by its combined text finds each thumb by its own label.
- The Material navigation bar and the Glyph app bar consume the left and right window insets in
  their own layout and paint their fill edge to edge. A bar not wrapped in `safe_area` now lays its
  destinations inside the side insets (the Glyph app bar its slots, and a centred title in the safe
  span between them rather than the full bar width); a bar still wrapped renders as in 0.6.7, its
  fill stopping short of the edge. Migration: drop the `safe_area` wrapper for an edge-to-edge
  fill; the Material navigation bar opts out of inset consumption with `.safe_area(false)`, and the
  Glyph app bar has no opt-out.
- The text of these shadcn and beUI components is published as the node's value, which is what the
  platform bridges read for static text; it was a label, which they ignore for static text. shadcn:
  `label`, `bubble`, `message_header`, `message_footer`, `sidebar_group_label` and
  `sidebar_menu_badge`. beUI: `chip` (when not pressable; a remove-only chip included),
  `infinite_masonry` (its empty and error text), `project_folder` (the count), `not_found` (the code
  and the description), `swap` (two texts), `knockout_bracket` (the round name), `prediction_market`
  (the amount) and `wallet_card` (the balance). A beUI chip with `on_press`, and the beUI button,
  list item and status badge, keep their labels. Migration: a test that found such text with
  `frust::testing::find::label_text` or `label(..)` uses `text(..)` or `value(..)`.
- `frust-beui`: the knockout bracket no longer publishes an in-window round title, match card (the
  third-place card included) or pager button whose rect a narrow or short block clips away entirely;
  rounds outside the paged window were already not published. Migration: a test that reads such a
  part lays the bracket out wide and tall enough to show it, or pages that round to the front.

### Added

- `BuildCtx::defer_final::<State>(f)` queues a closing callback during a view diff; it runs once,
  after the diff, against the state of the root or of the enclosing `Component` (a dying
  `Component`'s run in its teardown, before `on_cleanup`). `FinalCallbacks` is the queue
  (`BuildCtx::take_finals`) and `FinalOutcome` its drain result; both are in `frust::authoring`.
  Only `state_mut` and `request_redraw` take effect in a final.
- Held modifiers: `EventCtx::modifiers()` reads the chord held for the event being handled — a key
  event's own chord, otherwise the chord the shell last saw (`Modifiers::NONE` outside an event
  pass). Every gesture details struct gains `modifiers`, the chord at the event behind that
  callback, and `Modifiers` is re-exported flat as `frust::Modifiers`, with `NONE`, `SHIFT`, `CTRL`,
  `ALT` and `META` constants. On desktop ctrl (⌘ on macOS) plus the wheel is a `Scale` gesture, as
  before, so use Alt or Shift for a wheel chord. Shells push the chord with
  `RenderRoot::set_modifiers`.
- Modifiers for pointer input on Android and iOS: a Shift-, Ctrl- or Command-tap with a hardware
  keyboard attached reads its chord through `EventCtx::modifiers()` and the gesture details.
- Key release delivery (the new variants are under Breaking): every shell delivers one
  `InputEvent::KeyUp` per press (on Android and iOS, per hardware key press), naming the key that
  went down, then `InputEvent::ShortcutReleased` for the shortcut that answered it. A window losing
  focus releases every held key (`RenderRoot::cancel_held_keys`; `RenderRoot::held_keys` lists
  them). The Android and iOS soft-keyboard action, keys the browser carries through the DOM and
  devtools-injected text send their release right after the press, and the web and iOS shells
  release the keys pressed under Cmd when Cmd lifts, for a browser or UIKit sending no key-up there.
- `NamedKey::PageUp` and `NamedKey::PageDown`, delivered by every shell. Chord specs accept
  `PageUp`/`PgUp` and `PageDown`/`PgDn`, displayed ⇞/⇟ on Apple and PgUp/PgDn elsewhere, and the
  desktop menu accelerators name them.
- `EventCtx::input_time()` gives the event pass the raw input clock, with
  `RenderRoot::advance_input_time` and `AppTree::advance_input_time` for shells to report event
  receipt time. Mobile direct deliveries (touch with the resampler off, hardware keys, IME, edit
  commands) read the last paint's clock.
- `frust::input` publishes `LONG_PRESS_MS`, `DOUBLE_TAP_MS`, `DOUBLE_TAP_SLOP` and `PAN_SLOP`, and
  `TapCounter`, a clock-free multi-tap counter for custom raw-pointer widgets.
- Cursors: `CursorIcon::Crosshair`, `Move`, `ZoomIn` and `ZoomOut`, shown on desktop and web.
- Pointer leaving the window: `RenderRoot::pointer_left()` ends the standing hover link and resets
  the cursor to the arrow (a captured drag keeps its shape). The desktop and web shells call it when
  the pointer leaves the window or canvas, so hover tint and tooltips clear. When the hover link
  moves from one widget to another, the root now also repaints the widget that lost it.
- `mouse_region(child)` with `on_enter`, `on_exit`, `on_hover` and `cursor`: hover callbacks and a
  cursor for any child. Enter and exit strictly alternate; the exit runs at the next housekeeping
  pass, and a `mouse_region` removed while hovered runs `on_exit` once after the diff that removed
  it, so an `on_exit` that indexes state by a position captured at build must tolerate the item
  being gone.
- Focus on appear: `AppearFocus` and `PaintCtx::bind_focus_host` let a modal or popover host that
  is no Tab stop take the focus session as it opens, so keys reach it with no press while Tab never
  lands on it. A field inside that autofocuses keeps the session, and so does a field pressed in the
  frame the host appears: `request()` on a handle bound with `bind_focus_host` does nothing while a
  field inside that host holds focus.
- `frust::set_focus_ring_policy` and `frust::set_tab_traversal` choose when the focused control
  draws its ring and whether Tab moves focus, for every window, from setup or any UI-thread handler;
  each window applies the setting at its next event or frame.
- Hold bindings: `shortcuts(child).on_hold(spec, label, |state, held| ..)`, `.global_hold(..)` and
  `.bind_hold(..)` report `true` when the chord goes down and `false` once when its key is released,
  the window loses focus, the wrapper unmounts, or no hold binding with that chord and scope
  remains; auto-repeat does not call the handler again. A hold's identity is its chord and scope,
  so inserting, removing or reordering another binding in `shortcuts(..)` does not end a held
  hold, and a surviving hold on the same chord and scope takes over a dropped held one.
- Menu bindings and the menu table: the desktop shell installs every `MenuSpec` app item into the
  root (chord behaviour under Breaking), and `shortcuts(..).on_menu` answers a menu item from the
  widget tree. `DesktopExtensions` gains `native_accelerator` and `take_menu_activation` (with
  `MenuActivation` and `MenuTrigger`), so a per-OS shell hands its native activations to the
  shared core, which routes them and delivers the menu event itself. In `frust-core`,
  `RenderRoot::set_menu_commands` installs the menu table (`MenuCommand`), `activate_menu_item`
  routes one activation, `take_menu_activations` drains the ids that fired, and
  `PaintCtx::register_menu_handler` declares a widget's handler for an item; `MenuSpec::app_items`
  and `config::accelerator_shorthand` serve a per-OS shell.
- `frust::shortcut_hints()` lists the hints a palette or help sheet shows from `Component::build`
  or an event handler: the last paint's shortcut declarations, then the menu chords. It lags one
  paint and re-runs the build when the set changes.
- Adjustable accessibility actions: a screen reader's Increment, Decrement, SetValue and other
  actions besides Click and Focus reach the widget that published the node, as
  `InputEvent::Semantics`; a `SetValue`, custom, scroll or increment action aimed at a control
  inside a shown float, a non-modal one included, reaches it too. The widget reads which of its
  nodes from `EventCtx::semantics_slot()` (`with_semantics_slot` in a unit test).
  `RenderRoot::perform_accessibility_action_with_data` carries the action data. An action is
  refused when the node does not advertise it, is disabled, or sits outside the topmost open modal
  surface. Focus still lands as a tap at the node's centre, and Click is routed as described under
  Breaking. `frust::authoring` re-exports `SemanticsAction` and `ActionData`.
- `semantics(child).on_increment(..)`, `.on_decrement(..)` and `.on_set_value(..)` make the
  wrapper a control a screen reader steps (a slider unless a role is set); `on_set_value` gets a
  finite number, clamped into the range `.numeric_value(value, min, max)` publishes. Also `.step`,
  `.slider()` and `.disabled(bool)`.
- `semantics(..).on_click(..)` answers an accessibility Click on the wrapper itself, advertising
  the action, so screen reader activation no longer depends on a tap at the node's centre.
- `semantics(..).custom_action(id, label, handler)` publishes a named custom accessibility action
  on the wrapper's node, with `SemanticsAction::custom_action_id` to read the invoked id and
  `CustomAction` in `frust::authoring`. Android exposes them to TalkBack as actions of the node;
  the pinned iOS, macOS, Windows and Linux adapters do not surface custom actions.
- Canvas semantics: `canvas(..).semantics(|nodes, size| ..)` declares accessibility nodes over
  canvas-local rects with `CanvasSemantics::node`, and `.on_semantics_action(|state, index, action|
  ..)` answers an action by the node's declaration index; an `on_semantics_action` that returns
  true for every action also takes Click, so no tap is synthesized. The nodes republish when
  `repaint_key` changes.
- Sliders: the baseline `slider` gains `.label`, `.value_text` and `.step` and answers Increment,
  Decrement and SetValue. The shadcn slider, the beUI range slider, and the Material slider, range
  slider and time-picker dial answer the actions they advertise. Several actions a shell delivers
  before the next rebuild each count. On macOS VoiceOver speaks a stepped slider's value as a
  percent of its range, not its value text.
- Float semantics for widget authors: `OverlaySlot::semantics` publishes the floated pod at its
  painted rect while it is shown (`overlay_portal` does it for its users; a hand-written slot owner
  calls `slot.semantics(ctx)` from its own `Widget::semantics`), through the new
  `ChildPod::semantics_child_at`. A float kept with `keep_when_covered(true)` is published while its
  page is covered through the new public `SemanticsCtx::floats_only` and `ChildPod::is_floated`.
- `SemanticsCtx::without_tap_fallback(f)` publishes the nodes pushed inside `f` with no synthesized
  tap, for a float that takes no pointer input; ids and the published tree are unchanged. An
  accessibility Click or Focus on such a node presses nothing at its centre (a Click the publishing
  widget answers as a routed action still works), and `OverlaySlot::semantics` publishes a float
  the pointer passes through (a plain tooltip panel) this way, so activating it from a screen reader
  never presses the control under the float.
- `PageReach` (`frust::PageReach`): `capture()` in build returns the reach of the page being built
  (`None` at the top level) and `is_reachable()` reads it live at any time. `overlay_portal` gains
  `visible_when(predicate)`, evaluated every paint (call `frust::request_repaint()` when the value
  changes), and `OverlaySlot` gains `set_visible` and `set_page_reach`.
- `text_input().on_key(|state, key| ..)` sees each key press before the field handles it and
  answers a `KeyEventResult`: `Ignored`, `Handled`, or `SkipRemainingHandlers`, which hands the key
  to the surrounding shortcuts, modal Escape and Tab. The shadcn, beUI and Material text fields
  forward it.
- `KeyboardType` (non-exhaustive: Text, Number, SignedNumber, Decimal, SignedDecimal, Phone, Email,
  Url; `KeyboardType::number_with_options(signed, decimal)`) and `text_input().keyboard_type(..)`:
  a soft-keyboard layout hint, never a filter, independent of `ImeContentType`. Android sets
  `EditorInfo.inputType`, iOS the `UIKeyboardType` (with a system Done bar on the pads without a
  Return key), and the web the overlay `inputmode`; desktop ignores it. The shadcn, Material and
  beUI fields forward it. Exported from `frust-core`, `frust::authoring` and the facade root.
- `text_input().text_align(..)` (wins over the alignment in `.text_style(..)`), forwarded by the
  shadcn, Material and beUI fields and the shadcn textarea, and `TextAlign` exported flat from the
  facade root. A single-line field aligns by the free space in its box; Start and End do not follow
  the paragraph direction yet.
- `TextInputView::placeholder_color(Color)` overrides the placeholder colour; a disabled field dims
  it like the themed colour.
- First-line text baselines: `Widget::baseline` (default `None`), `ChildPod::baseline` and
  `baseline_in_parent`, `TextLayout::first_baseline` and `TextEditor::first_baseline`. `Text`,
  `rich_text` and `TextInput` report theirs, transparent wrappers forward it, and
  `row(..).cross_axis(CrossAxisAlignment::Baseline)` aligns its children on it.
  `with_baseline(offset, child)` reports a baseline for a widget that draws its own text.
  Design-system labels and fields report none yet.
- `ConstrainedBox` and `BoxConstraints::enforce`: a min/max size box whose bounds are enforced
  inside the incoming constraints (an inverted pair resolves to the minimum, non-finite bounds are
  sanitised, one child layout).
- `item_strip(items)`: an eager keyed strip of items of unequal main-axis extent, horizontal by
  default. `ItemStrip` and `ItemStripWidget` lay each item out at its own extent with `.gap` between
  neighbours and `.insets` at the ends, and take `.axis`, `.pad_ends`, `.snap`, `.physics`,
  `.overscroll_effect`, `.controller` and `.on_scroll`. `ItemSnap::{Start, Center, End}` names where
  `.snap` settles an item, so a release ends on an item. The strip answers
  `ScrollController::scroll_to_item`, as a keyed `ListView` does. With snap on, a strip at rest on a
  snap offset, or on the offset an item command placed, re-anchors to its item across a resize or a
  keyed reorder; a rest past the first or last snap offset keeps its position across a geometry
  change. With an unbounded cross axis it sizes to its tallest child. Re-exported from `frust`.
- `SnapPoints` and `SnapOffsets` scroll physics: chained over a parent physics, a release ends on
  one of a shared, rewritable list of offsets. A fling never settles behind its release, and a slow
  release past the last offset stays put. Re-exported from `frust`. The drag, fling and snap feel
  of the strip and the physics on a phone has not been checked on a device.
- `DetentRules` (`Floor`, `Overdrag`, `ReleaseTargeting`, `DEFAULT_FLING_PROJECTION`) and the
  `Detents` methods `lowest`, `bounds`, `resting_targets`, `drag_to_with`, `release_target_with` and
  `settle_with`: an opt-in floor above closed, a rubber-band drag past the bounds and a projected
  release. The plain methods keep their results.
- `DetentController::{with_rules, set_rules, rules, is_dragging, animate_to, release_to,
  set_reduce_motion, reduce_motion, set_detents}` and `DetentTarget` (Index, Progress, Nearest):
  move to a chosen detent, keep a mid-drag panel's height across a new detent set, and land moves at
  once under reduce motion. Under the opt-in rubber band `progress()` can exceed `1.0`.
- `AnimationController::set_value`: place the value at once, unclamped, and stop any motion; a
  non-finite value is ignored.
- `set_app_theme_following_platform(theme)` (`frust::set_app_theme_following_platform`) installs
  the app's own theme, light and dark schemes both, at the platform's current light/dark setting
  and keeps following it: a later OS appearance change flips the theme's brightness in place on
  every shell. `set_app_theme` still pins brightness; `clear_app_theme` ends either mode. The
  brightness of the theme passed in is ignored.
- Display features: `WindowInsets::display_features` (a `DisplayFeatures` of at most four
  `DisplayFeature`s, each a fold or cutout rectangle in window logical px with margins and an
  `active` flag) and `WindowInsets::vertical_bar_edge` (a `VerticalBarEdge` hint), exported from
  the facade. Both are window-global and never consumed by `safe_area`. iOS 27.1+ reports them when
  the app's Xcode ships the symbols; Android, desktop and web report empty and `None`.
- `frust::testing::Tester` gains `set_modifiers`, `modifiers` and `with_modifiers` (a held chord),
  `hover` and `scroll_at`, `key_down`, `key_up`, `key_repeat` and `key` (chord specs such as
  `"Mod+K"`), `cancel_held_keys` (window focus loss), `pointer_leave` and `cursor`.
- `frust::testing::Tester::perform_action` routes actions other than Click and Focus to the
  publishing widget, and `perform_action_with` carries action data.
- For iOS embedders, `ios_app!` stamps four new C exports that the `FrustEmbedding` package calls:
  `frust_key` (hardware keys), `frust_set_display_features`, `frust_set_vertical_bar_edge` and
  `frust_app_is_dark`, the app's resolved theme brightness (`1` dark, `0` light).

### Changed

- `DetentController` is no longer marked provisional: the playground's Sheet section is its first
  in-tree consumer. The resting sheet's feel on a phone is not yet judged by hand.
- `ScrollController::scroll_to_item` on a surface that resolves no keys is still ignored; a debug
  build's log for it now names no concrete surface (it always said `ScrollView`).

### Fixed

- A text field and selectable text answer their Copy, Cut, Paste and Select all accessibility
  actions; they were offered and then ignored.
- On desktop, a Copy, Cut or Paste performed through an accessibility action reaches the system
  clipboard at once; before, the write waited for the next pointer or key event.
- The beUI swap, wallet card, not found, knockout bracket, prediction market, project folder and
  infinite masonry blocks and the chip publish each accessibility node at its own rect, not the
  block's frame, clipped to what is drawn. The masonry still publishes every card; one scrolled out
  of view gets a zero-area rect at the viewport edge.
- The beUI multi-select's Remove buttons and the adaptive stepper's buttons publish their own
  accessibility frames; before, each reported its parent's frame.
- The beUI adaptive stepper's buttons activate under a screen reader.
- The beUI knockout bracket keeps its round buttons inside a block narrower than its content, so
  the bracket can be paged on a phone; before, the "Next round" button was drawn and hit-tested
  outside the block.
- The beUI prediction market's quick-amount chips shrink their gaps, then their padding, to fit a
  narrow trade ticket; before, the `Max` chip ran past the ticket's edge.
- On Android, a radio (`RadioButton` or `MenuItemRadio`) is reported as checked or not checked,
  not as selected.
- On Android, the soft keyboard no longer appears at launch or when the app returns to the
  foreground while no text field is focused.
- On iOS, the status-bar style and the soft keyboard's appearance follow the app's resolved theme
  brightness, a theme forced with `set_app_theme` included, read through the new
  `frust_app_is_dark` export; they followed the device appearance, so a light app on a dark-mode
  iPhone drew light status glyphs over a light page and raised a dark keyboard. A keyboard already
  on screen changes the next time it is raised.
- The iOS host reads the display scale from the trait collection (with an observer for the scene
  moving between screens) and the refresh rate from the scene's screen, not `UIScreen.main`, and
  converts the keyboard frame from the scene screen's coordinate space.

## 0.6.7 — 2026-11-28

A patch release (the 0.6.x line continues) with thirty-five source and behaviour breaks, each listed
under Breaking with its migration. The minimum supported Rust version is now 1.89 (`frust-onnx`
alone needs 1.92). `frust-drive`'s plugin model changes (`PluginSpec` and `FeatureSpec` gain
`min_ios` and `min_android_sdk`, `Contribution` and `PluginAddError` gain variants, the plugin types
hold `Cow` data, reports and errors own their plugin ids, and `AppSection` gains `display_name`,
`version` and `build_number`), a newly generated Android app needs the pinned NDK, and an Android
build now fails when `frust.toml` states an identifier that the app's `build.gradle.kts` does not
read. `AppTree` in `frust-shell-common` gains `repaint_pending` and `FrameInputs` gains
`repaint_owed`, `accesskit::Tree` is now `TreeInfo`, `EngineError::InvalidGeometry` and
`InvalidTransform` carry fields, and a `frust::testing::Tester` test that paints a frame the engine
would refuse now fails. Behaviour changes to published APIs: an event handler runs under its
component's owner, `NavigatorController::pop_with_result` is single-shot, an outside press blurs the
focused widget when the tap ends, focus returns to the control that held it when a modal closes, a
vertical `ScrollView` reveals the focused caret by default, a `text_input` publishes its placeholder
as its label, a single-line `text_input` always clips, a held mouse button no longer opens the text
toolbar, iOS Return submits a text field, and a deep link's `#fragment` no longer reaches the
router. `frust-i18n` typed keys take an args struct for two or more variables. In the plugins, a
`frust-shadcn` modal plays its exit on a back press, `frust-beui` gains `ButtonTone::Destructive`
and follows the OS text scale, Material's full-screen search view autofocuses,
`frust-native-widgets` gains enum variants, draws a large title on Android, shows an alert above a
sheet, and adding the plugin refuses an activity theme outside Material3 and MaterialComponents,
`frust-auth-session` replaces `callback_scheme` with `callback` and returns through Auth Tab on
Android instead of a deep link, `FolderEntry::read_to_vec` returns `TooLarge`, the Android photo
permission follows the declared `READ_MEDIA_*` lines, and `frust-mcp` refuses a request whose
`Origin` is not a loopback http origin.

The release adds three plugin crates, `frust-charts`, `frust-models` and `frust-onnx`, and `frust
plugin add beui`. The facade gains `frust::request_repaint()` with a paint-only frame,
`frust::StartGate`, `semantics(child)`, text-field focus control, `Owner` and `ThreadSlot`, and
`wrap()`. `frust.toml` now states the app version, identifiers, display name and flavors, plugins
declared in a crate's own `Cargo.toml` are found by `frust plugin list` and applied by `frust plugin
sync`, and `frust-native-widgets` gains chrome items, search, toasts and button styles.
`frust-glyph` gains a chat family, `frust-beui` phone content parts and a touch density,
`frust-photo-library` a change feed, cursor paging, decode and metadata, and an Android Rust panic
is logged before the abort. Updating accesskit fixes the Android abort when an accessibility client
detaches.

### Breaking

- The minimum supported Rust version is now 1.89 (was 1.88), because rusqlite 0.43.0 requires it,
  and `frust doctor` now fails a `rustc` older than 1.89, where it accepted 1.88. Migration: update
  the toolchain to Rust 1.89 or newer (`rustup update`). `frust-onnx` alone needs Rust 1.92 (see
  Added), so an app that depends on it needs 1.92 or newer.
- `frust-drive`: `PluginSpec` and `FeatureSpec` gained the public fields `min_ios` and
  `min_android_sdk`, so a struct literal written outside the crate no longer compiles. Migration:
  end it with `..PluginSpec::DEFAULT` (`..FeatureSpec::DEFAULT` for a feature). `Contribution` and
  `PluginAddError` are not `#[non_exhaustive]` and gained variants: `Contribution::IosEntitlement`,
  `PlistArrayEntry`, `MavenRepository`, `AndroidThemeParent`, `AndroidLibcxxShared` and
  `IosLibrary`, and `PluginAddError::InvalidContribution`, `PlatformFloorTooLow`,
  `DependencySourceNotWritable` and `AndroidAppThemeMissing`. Migration: an exhaustive `match` on
  either enum adds an arm for each new variant.
- `frust-drive`: the plugin model holds `Cow` data, so a plugin can be described at run time as well
  as in the static registry. In `PluginSpec`, `FeatureSpec`, `Contribution`, `NativeModule` and
  `NativeKind`, every `&'static str` field that existed in 0.6.6 is now `Cow<'static, str>` and
  every `&'static [T]` field `Cow<'static, [T]>` (a string list is `Cow<'static, [Cow<'static,
  str>]>`), and none of these types is `Copy` any more. Migration: wrap each literal in
  `Cow::Borrowed(..)` (it works in a `const` or `static`), match on a reference (`match
  &contribution`), and `.clone()` where a value was copied.
- `frust-drive`: plugin ids in reports and errors are owned. `DesktopContribution` is no longer
  `Copy`: its `plugin_id` is `Cow<'static, str>` and its `contribution` an owned `Contribution` (was
  `&'static Contribution`). `platform_wiring::ModuleWiring::plugin_id`, the `plugin_id` of
  `BundleNote::PluginContribution` / `PluginEntryPresent` and of
  `DesktopBuildError::ContributionUnappliable`, and `platform_wiring::SyncError::EmbeddingMissing`'s
  `package` are `String` (were `&'static str`); `PluginAddError::PlatformFloorTooLow`'s `plugin` is
  `Box<str>`. `platform_wiring::Report` gained the public field `collisions`, so a struct literal
  needs it. Migration: convert with `.to_string()` or `.as_str()` where a `&'static str` was
  expected, clone a `DesktopContribution` where it was copied, and add `collisions` to a `Report`
  literal.
- `frust-drive`: the `[app]` keys `display-name`, `version` and `build-number` of `frust.toml` are
  now read (see Added), and `AppSection` gained the public fields `display_name`, `version` and
  `build_number`, so a struct literal written outside the crate no longer compiles. A `version` that
  is not one to three dot-separated integers (`1.0.0-beta`), an empty `display-name` and a
  `build-number` outside 1 to 2100000000 are refused when the manifest is read, where these keys
  were ignored before. Migration: add the three fields (`None`) to an `AppSection` literal, and
  correct or remove such a key in `frust.toml`.
- A newly generated Android app now needs the pinned NDK installed under the Android SDK
  (`<sdk>/ndk/28.2.13676358`): its Gradle `cargoNdkBuild` task resolves that directory and exports
  it as `ANDROID_NDK_HOME`, so a `frust run` / `frust build` that builds through Gradle no longer
  consults the caller's `ANDROID_NDK_HOME`, and the build fails with an `sdkmanager --install
  "ndk;<version>"` hint when the directory is missing. A hot `frust run --watch` builds the Rust
  library itself and still prefers `ANDROID_NDK_HOME`, then `ANDROID_NDK_ROOT`, then the newest NDK
  under the SDK. An app generated earlier keeps its own Gradle script and builds as before.
  Migration: `sdkmanager --install "ndk;28.2.13676358"`, or set `FRUST_ANDROID_NDK_VERSION` to an
  installed r28+ version. `frust doctor` now checks `<sdk>/ndk/<that version>` instead of
  `ANDROID_NDK_HOME`, and warns, without failing, when it is missing.
- `frust build` and `frust run` for Android now apply `[android] identifier` of `frust.toml`
  through the Gradle property `frust.applicationId` (and the new `[app] display-name` through
  `frust.appLabel`; see Added), and stop before Gradle when `frust.toml` states one and
  `android/app/build.gradle.kts` does not read it. `[android] identifier` was already a key frust
  read, and the `build.gradle.kts` of an app generated by 0.6.6 never reads `frust.applicationId`,
  so such an app now fails to build. Android only: the 0.6.6 iOS `Info.plist` already reads
  `$(PRODUCT_BUNDLE_IDENTIFIER)`, so an iOS project builds as before. Migration: add the template
  lines listed in `docs/CLI_DEVELOPMENT.md` (Migrating an existing project) to
  `android/app/build.gradle.kts`, or remove the key from `frust.toml`.
- `frust-shell-common`: `AppTree` gained the required method `repaint_pending`, and `FrameInputs`
  gained the public field `repaint_owed`. Migration: a type that implements `AppTree` forwards the
  new method to `RenderRoot::repaint_pending`; a `FrameInputs` literal that lists every field adds
  `repaint_owed` or ends with `..FrameInputs::default()`.
- `accesskit::Tree` (re-exported through frust) is now `TreeInfo`; the old name is a deprecated
  alias. Migration: use `TreeInfo`; the old name still compiles, with a deprecation warning.
- An event handler now runs under its nearest enclosing component's owner (it reads that component's
  context and its ancestors'). Owner-scoped work armed in a handler (a signal created there,
  `Timer`, `on_cleanup`, `spawn_local_scoped`) is disposed with the component, not on rebuild, so a
  signal kept somewhere that outlives the component is disposed with it. Migration: arm a timer or
  scoped future meant to outlive a page under a longer-lived owner, one the app captured higher up
  (for example `Owner::current()` in a parent component's `init`) and enters with `owner.with(..)`.
  Likewise `provide_context` called from a handler inside a component now lands on that component's
  owner (visible to that component's subtree only, gone when it is disposed), where before it landed
  on the app's root owner; to provide app-wide from a handler, enter a longer-lived owner first.
- `NavigatorController::pop_with_result` is now single-shot per page: a second call for the same top
  page before the first is applied (a double click on a dialog button, say) is dropped and its
  result discarded, so the `push_for_result` callback receives the first result once and no second
  page is popped. Only an immediate repeat is recognised: once another op is queued between the two
  calls the second is queued as usual. `pop()` is unchanged, and `pop_with_result` followed by
  `pop()` still pops two pages. Migration: remove app-side latches that guarded against a double
  pop. An app that meant to pop two pages with results calls it once per page across frames, or uses
  `pop()`.
- A press outside the focused widget now blurs it when the gesture ends as a tap, not when the press
  lands. A tap is an `Up` within the slop of its `Down` (18 px for touch, 3 px for the mouse), with
  one contact and no cancel; a drag, a cancel or a second contact does not blur, so scrolling a page
  under a focused text field keeps the keyboard up. A press on a focusable widget still moves focus
  at `Down`. Migration: code or tests that expect the blur right after a pointer `Down` must wait
  for the `Up`; an app that relied on a drag outside a field to dismiss the keyboard must dismiss it
  explicitly, or opt in to `ScrollView::dismiss_keyboard_on_drag(true)` on its vertical scroll view
  (it dismisses on a downward drag only).
  A custom container that routes pointer events by hand must follow the same rule: it ends a child's
  focus link only when the same dispatch records a focus claim through another child, never on a
  press that claims nothing, and it reads `holds_live_focus` where it read `is_focused`. The routers
  in `frust-widgets` and the first-party design systems do. `frust::authoring` gains
  `retire_stale_focus_links`, `event_child_reporting_claim` and `route_event_reporting_claim` for
  this.
- Focus now returns to the control that held it when an Interactive `OverlayKeys::Modal` surface or
  a `frust-beui` / `frust-shadcn` modal (including the beUI command palette and the shadcn command
  dialog) closes. It is on by default; a session still held inside the closing surface is ended by
  the return, and on a phone the soft keyboard comes back with the focus. Migration: an app that
  wants focus left where it ended up calls `return_focus(false)` on the `frust-beui` or
  `frust-shadcn` modal host; a surface built directly with `OverlayKeys::Modal` always returns focus
  and has no switch. One Escape still
  closes a modal, even from a focused field; a dialog that holds a draft opts in to the veto
  (`on_dismiss_request`) or to `escape_leaves_field_first(true)` below.
- A vertical `ScrollView` that contains the focused widget now scrolls the minimal distance that
  brings the text caret, plus a 16 px margin, into view when the caret or the viewport size changes,
  so a field at the bottom edge or under the soft keyboard comes back into view; a scroll by the
  user is never undone. `ListView`, `CustomScrollView` and horizontal scrolling do not reveal.
  Migration: an app that places the scroll offset itself around a focused field calls
  `ScrollView::reveal_focused_caret(false)` on that scroll view.
- A `text_input` now publishes its placeholder as the accessibility node's placeholder, and as its
  label when no label is set, where a text field published no accessible name; a label or
  placeholder change repaints. The obscured value is unchanged. Migration: name a field with
  `.label(text)` on the `text_input` (`TextInputView::label`), which takes the place of the
  placeholder as the label; a test that
  asserted the node has no label reads the placeholder instead.
- A single-line `text_input` now always records a clip. It clips selection, text, placeholder and
  caret to its inner box, and scrolls horizontally to keep the caret in view; the placeholder is
  clipped, not ellipsized. Migration: a layout that let text or a placeholder spill out of the
  field's box widens the field, or wraps it in a container that is wide enough; there is no switch
  to turn the clip off.
- `frust-widgets` `text_input`: only a touch hold arms the long-press now. A held mouse button no
  longer selects a word or opens the selection toolbar, as it did before. Migration: none for a
  touch app; with a mouse, select a word with a double click and a range by dragging.
- iOS: Return on a single-line text field now always submits it (`on_submit`, if the field has one)
  instead of inserting a line break, and a multi-line field set to `submit_on_enter(true)` now
  submits on Return too, where both got a line break. Migration: an app that wants a line break
  uses a multi-line field; a single-line field without `on_submit` no longer gets a line break on
  Return, and a multi-line field that should keep taking line breaks leaves `submit_on_enter` off.
- A deep link's `#fragment` no longer ends up in the route the router sees, for every link form; the
  raw URL stays in `deep_links()`. Migration: an app that read a fragment from the route reads it
  from the raw URL in `deep_links()`.
- `EngineError::InvalidGeometry` and `InvalidTransform` (`frust-engine`, re-exported by
  `frust-render`) were unit variants and now carry `{ command: Option<usize>, kind: &'static str }`,
  the offending command's index in the scene and its variant name. Migration: a `match` arm
  `EngineError::InvalidGeometry` becomes `EngineError::InvalidGeometry { .. }` (likewise
  `InvalidTransform`), or binds the fields to report the command.
- A `frust::testing::Tester` test whose view paints a frame the engine would refuse (a non-finite
  corner radius, an infinite rectangle, a transform that leaves the device grid, more backdrop blurs
  than the per-frame cap) now fails, panicking at the call that painted it; before, the test passed
  and only a device showed a blank frame. Migration: fix the view, or opt out for a test that paints
  one on purpose with `TesterOptions::allow_refused_frames(true)` and read
  `Tester::refused_frames()`.
- `frust-i18n` typed keys (`locales!`'s `keys` module): a message with two or more `$variable`s now
  takes one generated `<PascalKey>Args` struct with a named field per variable, instead of
  positional arguments, so two values of the same type cannot be swapped at a call site. A message
  with zero or one variable is unchanged. Migration: for `editor-notice = Working: { $working },
  full: { $full }`, replace `keys::editor_notice(&resolver, 50, 60)` (variables in name order,
  `full` then `working`) with `keys::editor_notice(&resolver, keys::EditorNoticeArgs { working: 60,
  full: 50 })`.
- A platform back press on a page pushed by a `frust-shadcn` `show_modal` (and so `show_dialog`,
  `show_sheet`, `show_drawer`, `show_alert_dialog`, `show_command_dialog`) now plays the staged exit
  and then pops, where it used to pop at once; a non-dismissable host ignores the back press.
  Migration: code or tests that expect the page to be gone on the back press itself must wait for
  the exit to settle.
- `frust-beui`'s `ButtonTone` gains a `Destructive` variant (a fill from the palette's destructive
  role with white ink, in both brightnesses). `ButtonTone` is an exhaustive enum. Migration: a
  `match` over `ButtonTone` adds a `ButtonTone::Destructive` arm.
- `frust-beui` text follows the OS text scale, including the code, diff and tool output in the
  agents parts. A phone with a non-default text size now shows different type sizes; nothing changes
  where the scale is 1.0. Migration: check each page at the largest OS text size; there is nothing
  to change at the default scale.
- Material's full-screen search view now autofocuses its field, so the keyboard comes up when it
  opens. Migration: call `SearchView::autofocus(false)` to keep the old behaviour.
- `frust-native-widgets`: three public enums that are not `#[non_exhaustive]` gained variants:
  `TabIcon::AppleSymbolWithBytes { symbol, bytes }`, `Leading::Icon(TabIcon)` and
  `ChromeEvent::Search(SearchEvent)`. Migration: an exhaustive `match` on any of them adds the new
  arm; a `ChromeEvent` handler that ignores search adds `ChromeEvent::Search(_) => {}`.
- `frust-native-widgets`: on Android `native_scaffold(..).large_title(true)` now draws Material 3's
  medium collapsing top bar with the title and subtitle, collapsing on the `.scroll(..)` state,
  where the flag had no effect there. Migration: an Android app that set the flag and draws its own
  title in the body drops that title, or leaves the flag off.
- `frust-native-widgets`: an alert requested while a native sheet is up is now shown above the
  sheet, where it was refused `PresentError::Busy`. When the sheet ends first, its alert resolves
  `Cancelled` before the sheet's own outcome. A second alert, a second sheet and a sheet while an
  alert is up are still refused `Busy`. Migration: code that treated `Busy` as the answer for an
  alert over a sheet (a retry or a fallback) no longer reaches it; an app that must not show an
  alert over a sheet does not request one while the sheet is up.
- Adding the native-widgets plugin (the TUI's Add Plugin action, and `frust plugin add`) now checks
  the Android activity theme and refuses (`PluginAddError::AndroidAppThemeMissing`), before
  anything is written, an activity on any theme outside the `Theme.Material3`,
  `Theme.Material3Expressive` and `Theme.MaterialComponents` families, an app style of its own
  included; before, the add did not look at the theme. Migration: add `<style
  name="FrustAppTheme" parent="Theme.Material3.DayNight.NoActionBar" />` inside `<resources>` in
  `android/app/src/main/res/values/themes.xml` (create the file), set
  `android:theme="@style/FrustAppTheme"` on the `<application>` and `<activity>` elements of
  `android/app/src/main/AndroidManifest.xml`, then add the plugin again. An activity theme already
  in the Material3 or MaterialComponents families needs nothing.
- `frust-auth-session`: `AuthSessionRequest` is `#[non_exhaustive]` and its public field
  `callback_scheme` is gone, replaced by `callback: AuthCallback` (`CustomScheme(String)` or `Https
  { host, path }`), so a struct literal no longer compiles. Migration: replace `AuthSessionRequest {
  url, callback_scheme: "myapp".into(), ephemeral: false }` with
  `AuthSessionRequest::custom_scheme(url, "myapp")`, and add `.ephemeral(true)` where it was set.
  `AuthSessionError` (already `#[non_exhaustive]`) gained the variant `HttpsCallbackUnsupported`, so
  a wildcard arm catches it and no match stops compiling.
- `frust-auth-session`: on Android, when the browser supports Auth Tab (Chrome 137 or later), the
  sign-in redirect is no longer also delivered to the app as a deep link, and leaving the app and
  coming back no longer resolves the session `Cancelled`. On browsers without Auth Tab the behaviour
  is unchanged. Migration: an app that read the callback URL from its deep-link stream reads it from
  the session's outcome, and one that relied on the return to the app to end the session cancels it
  itself with the `AuthSessionCancel` of `AuthSession::start_with_cancel`.
- `FolderEntry::read_to_vec` (`frust-file-dialogs`) now returns `FileDialogError::TooLarge { limit,
  size }` for a file longer than `max_bytes`, where it returned `Io`. On Android `size` is the
  entry's listed size, or `None` when the entry has none. `TooLarge` is a new variant of the enum.
  Migration: a caller that matched `Io` to detect an over-limit file matches `TooLarge` too; any
  other failure is still `Io`, `AccessLost` or, on a phone's UI thread, `UiThread`.
- On Android 13+ the photo permission (`frust-permissions`' `Photos(ReadWrite)`, and so
  `frust-photo-library`'s browsing) now checks and requests the subset of `READ_MEDIA_IMAGES` and
  `READ_MEDIA_VIDEO` that the app manifest declares, where it needed both and answered `NotDeclared`
  when either was missing. `NotDeclared` is now answered only when neither is declared. Migration:
  an app that uses one media type declares only that line (the new `photos-images` / `photos-videos`
  registry options write it); an app that uses both declares both. The type whose line is missing is
  not requested, and listing it returns the platform's empty result.
- `frust-mcp`: the server now refuses a request whose `Origin` is not a loopback http origin
  (`127.0.0.1`, `localhost` or `[::1]`, on any port): an https origin, any other site and `Origin:
  null` get 403, where it accepted every origin before. A request with no `Origin` header, which is
  every non-browser client, is unaffected. Migration: serve a browser-based MCP tool from a loopback
  http origin, and do not send an `Origin` header from any other client.

### Added

- `frust::request_repaint()` asks for the next frame to repaint without a rebuild or a layout. It
  can be called from any thread and applies to the whole process: every live root repaints its tree
  once, content behind a `repaint_boundary` included, and semantics are published again. Use it for
  data a widget reads at paint time, such as a `canvas` fed from a background thread. When the
  request is the only reason for a frame, the Android, iOS and desktop shells skip the rebuild and
  the layout; the web shell wakes and runs its normal frame. In a test, `Tester::repaint()` records
  that paint-only frame. The desktop shell publishes semantics again after paint on every frame, so
  a frame that also honoured a request leaves the accessibility tree current.
- `frust::repaint_on(read)` requests a repaint whenever a signal that `read` reads changes, without
  marking the tree for rebuild. It returns a `RepaintBinding`; dropping the binding stops it. Create
  it in `Component::init` and keep it in the component's state. Both items are also under
  `frust::authoring`.
- `frust::StartGate`: start-up work behind a splash. `StartGate::new(|| async { .. })` takes a
  closure returning a future of `Result<T, E>`; the task starts when the gate mounts, `Retry::run`
  starts it again, and it is aborted when the gate is dropped. `.splash(view)` shows while the task
  runs, `.error(|message, retry| view)` when it fails, and `.ready(|value| view)` builds the real UI
  from the value. Where panics unwind (debug and test builds), a panic while the future is polled
  shows the error view; under `panic = "abort"` it still ends the process. Use it to open a database
  or run migrations instead of blocking `init`.
- `frust::Owner`: the reactive owner, re-exported so an app can hold a child owner
  (`Owner::current()` then `.child()`) and arm timers under it with `owner.with(..)`. Keep ONE child
  owner in state and call `cleanup()` on it before re-arming under it, because each new child adds
  an entry to its parent that stays until the parent is cleaned up. See the debounce example on
  `Timer::new`.
- `frust::OwnerId`: a stable identity for a reactive owner (`OwnerId::of(&owner)`,
  `OwnerId::current()`).
- `frust::thread_slot!` and `frust::ThreadSlot<T>`: per-thread state for app and plugin code that
  takes no pthread key on Android (`with`, `get`, `set`, `try_with`).
- `frust::testing::Tester` validates every frame it paints, at the physical extent (size times
  scale); see Breaking for what a refused frame does. `TesterOptions::allow_refused_frames`,
  `Tester::refused_frames()` and `RefusedFrame` record refused frames instead of failing;
  `Tester::long_press_then_drag` drives a held press and a drag.
- `frust_engine::validate_scene(&Scene, root, size)` (also `frust_render::validate_scene`): the
  engine's up-front refusals (target size, non-finite transforms and geometry, the per-frame
  backdrop-blur cap) run on the CPU with no compiler or GPU.
- `semantics(child)`: a view that wraps a child with its own accessibility node, with builders
  `label`, `value`, `hint`, `role`, `heading(level)`, `merged(bool)` (folds the subtree into this
  one node), `tappable(bool)` (exposes a click action), `image()`, `button()` and `hidden(bool)`
  (omits the subtree from the semantics tree). With a label, value or hint set and no explicit
  `role` the node is a group (`Role::Group`); with none of the three it is a generic container.
  `heading(level)`, `image()` and `button()` fold the subtree into one node when the wrapper has a
  label or value, and stay a container over the child's nodes otherwise; an explicit `merged(bool)`
  wins in either call order. A click action lands positionally, at the centre of the node's bounds.
  `semantics_label(text)` is a zero-size leaf that only announces its text. Both are re-exported
  from `frust`. A change to a published value alone (a label, role, heading level, hidden flag or
  announced text) reaches the accessibility tree on the next rebuild, and `role(..)` after
  `heading(..)` drops the level.
- `TextView::heading(level)` (the `text(..)` builder) publishes a text view as a heading, and
  `ImageView::label(text)` gives an image an accessible name.
- `RenderRoot::focus_info` / `FocusInfo` and `Tester::focus_info` report the live focus, and
  `SemanticsCtx::has_focus` tells a widget's `semantics` whether it holds it.
- `frust::authoring::{DismissCause, DismissDecision, mark_pending_result_flush}`.
- Programmatic focus: `FocusHandle` (`request`, `release`, `is_focused`) with
  `text_input(..).focus_handle(..)`, `.autofocus(true)` and `.on_focus_change(..)`. A request made
  in an event handler is judged after the following rebuild, so closing a dialog and focusing a
  field in one handler works. The beUI, shadcn and Material fields forward the four setters, and
  Material's `SearchView` has them too.
- `keep_focus(child)` and `EventCtx::keep_focus`: a press inside the wrapped control leaves the
  focused field focused, so the soft keyboard stays up (not the same as
  `overlay_portal(..).preserve_focus(..)`, which is about a floated surface's own presses).
  `EventCtx::focus_notice_open` and `EventCtx::press_keeps_focus` serve widgets that forward focus
  notices or presses.
- Core focus-return scopes: `PaintCtx::register_focus_scope` and `FocusScopeKey` let a widget host
  that owns focus while visible return it to the invoker when it closes; an Interactive
  `OverlayKeys::Modal` overlay entry is a scope already. A custom host that a control inside can
  close registers once more in the paint that closes it, or releases focus itself. When the invoker
  takes focus on a press without being a Tab stop (the beUI controls and most shadcn ones), focus
  returns to the last Tab stop that held it before the press.
- The baseline `Button`, `Checkbox`, `Radio` and `Slider` publish their focused semantics node.
- `wrap()` (`WrapView`, `WrapWidget`, `WrapAlignment`, `WrapCrossAlignment`, re-exported from
  `frust`): a layout widget whose children flow along a main axis and break into runs, like
  Flutter's `Wrap`, with `spacing`, `run_spacing` and alignment setters.
- `frust-widgets` `rich_text`: `SpanView::background` and `themed_background` fill a padded rounded
  rect behind a span (paint only, layout unchanged). `SpanView::link(id)` marks a span as a link and
  `RichTextView::on_link` receives the id on a tap that starts and ends on it; the paragraph's
  semantics gain one link child per link. `RichTextView::selectable(true)` makes a block selectable:
  long-press, handles and toolbar on touch, drag, double-click and triple-click with the mouse, and
  the copy and select-all chords, inside one block. It is off by default, and a block that does not
  opt in is unchanged.
- `frust-widgets` `ListView`: `stick_to_end(true)` keeps a keyed variable-extent list on its live
  edge, for a transcript. `on_stick_change` reports each time the list sticks or lets go, and
  `ListViewWidget::is_stuck_to_end` reads the state. `ListViewWidget::STICK_TO_END_THRESHOLD_PX` is
  the distance from the end that releases it. `ScrollController::jump_to_end` and `animate_to_end`
  move any scroll surface to its end, resolved at layout against the extent known then.
- `ListView::item_extent_of(|index| px)` and `extent_generation(u64)`: declare every row's extent up
  front, for a list whose row heights the app already knows. The content extent, every row's
  position and a `jump_to` to any offset are exact from the first frame. The list keeps a cached
  prefix sum (O(1) total, O(log N) offset-to-row lookup), rebuilt only when the item count or the
  generation changes, so bump the generation when extents change under an unchanged count. It is
  exclusive with `estimated_item_extent`; the builders' `item_extent` argument is unchanged and is
  overridden. A keyed exact list keeps its anchor row in place across count and generation changes
  above the viewport.
- `ListView::on_visible_range(|state, first, last| ..)`: the inclusive first and last indexes of the
  rows intersecting the viewport, with the cache buffer excluded, in all three extent modes. It runs
  one event late like `on_near_start`/`on_near_end`, and only when the range changes.
- `SliverGridDelegate::offset_of_index(index, cross_extent)`: a grid item's row offset in the grid's
  own coordinates. Add the extent of the slivers above the grid and pass the sum to `jump_to` or
  `animate_to`. `scroll_to_item` is documented as honoured only by a keyed `ListView`; a
  `CustomScrollView` drops item commands.
- The playground's Scroll page gains a 100,000-row exact-extent list with jump-to-row and a
  visible-range readout.
- `ScrollView::dismiss_keyboard_on_drag(bool)` (default off): when the vertical scroll view contains
  the focused field, a user drag whose first movement past the slop is downward ends the focus
  session (the soft keyboard goes away) and keeps scrolling; an upward drag, a wheel, a fling, a
  controller move and the caret reveal never dismiss. `ListView` and `CustomScrollView` do not have
  it.
- `ScrollView::reveal_focused_caret(bool)` switches the caret reveal of a vertical scroll view
  (default `true`; see Breaking), and `PaintCtx::focused_caret()` exposes the stored caret to
  widgets that paint.
- `safe_area(..).keyboard(bool)` (default `false`): with the bottom edge enabled, the bottom padding
  is the larger of the system bottom inset and the soft keyboard's inset, so the subtree ends at the
  top of the keyboard; both bottom insets are consumed from the subtree.
- `TextInputView::on_caret_change(|state, CaretInfo| ..)` and `CaretInfo { rect, line, offset,
  selection }` (non-exhaustive): where the caret is, fired when the field gains focus through an
  event it handles and whenever the rect, line, offset or selection then differs from the last
  report. When an event also changes the text, `on_change` runs first. Not reported: a
  controlled-value rebuild that moves the caret, a relayout that reflows it onto another line, and
  focus granted programmatically (the first report then comes with the next handled event).
  `TextEditor::caret_line()` in `frust-text` gives the visual line of the caret.
- `TextInput::label(text)` names a field for accessibility without drawing anything (see Breaking
  for the placeholder).
- `text_input(..).on_composing_change(|state, composing| ..)` reports an IME composition starting
  and ending (`false` follows the `on_change` of the text that ended it);
  `TextEditor::is_composing`.
- `clip(child)` (`.radius(..)`): clips a child's overflow to the view's own bounds.
- `GestureDetector` `on_long_press_move_update`, `on_long_press_end` and `on_long_press_cancel`
  (`LongPressMoveDetails`, `LongPressEndDetails`). While a fired long press owns the pointer, no
  enclosing scroll view takes the drag.
- Baseline icons `frust::icons::WARNING`, `SHIELD` and `INFO`.
- `frust-text` `TextLayout` publishes read-only geometry for a laid-out paragraph: `range_rects`,
  `line_bounds`, `position_at_point`, `word_range_at` and `caret_rect`, over the new `TextPosition`
  and `TextAffinity` types (re-exported from the crate root).
- `frust_i18n::fmt::device_time_zone()` and `device_offset_seconds(unix_seconds)` (the `formatting`
  feature): the device's current IANA zone name and its UTC offset at an instant, read from the
  platform on every call through the `iana-time-zone` crate. Both return `None` when the platform
  reports no zone or one the bundled database does not know.
- `frust-glyph`: the opt-in `chat` cargo feature adds `frust_glyph::chat`, a family of controlled,
  non-reactive components for agent-conversation UIs: `message_scroller`, `message_row`, `markdown`,
  `code_block`, `diff_view` with `compute_diff`, `tool_call`, `plan_block`, `approval_card`,
  `notice_row`, `usage_meter` and `composer`. The feature adds three optional dependencies
  (`pulldown-cmark`, `imara-diff` and `web-time`); a build without it gains none. Markdown emits no
  HTML and fetches no image, and a link is reported only for an `http`, `https` or `mailto` URL. An
  approval request can carry a `request_id`, and `on_select` receives an `ApprovalSelection` naming
  the request and the chosen option. The glyph catalog gains an Agent chat page that plays a
  scripted turn through every component. See `plugins/glyph/README.md` and the `glyph-chat-*`
  entries of `docs/LIMITATIONS.md`. Links, in-progress plan entries and code tones use the
  on-surface ink roles, not the accent container's, so they stay readable in the dark scheme.
- `frust-charts` (`plugins/charts`): live charts drawn on the facade alone, with no platform code.
  Data lives in shared handles that any thread can write: `Series`, a fixed-capacity ring of evenly
  spaced samples where `None` is a gap, and `Samples`, a fixed set of current values. A write
  requests a repaint, so a chart updates with no rebuild and no frame loop. The views are
  `time_series` (area, line or block columns, several series, a mirrored pair, grid rules and corner
  labels), `sparkline`, `meter`, `meter_segments`, `meter_strip` and `heat_cells`. `YDomain` and
  `nice_max` pick the y range and `Tone` maps a value to a threshold colour. Charts are display-only
  by default, so a tap reaches whatever is beneath them, except a `time_series` that sets
  `on_scrub`. `frust plugin add charts` adds it to an app.
- `frust-charts` gains five opt-in features. `TimeSeriesView::y_axis(YAxis)` draws round tick rules
  and labels (`AxisSide`, `TickFormat`, `ticks`) in place of the `.grid` fractions; on an automatic
  domain it asks for one layout pass when new data changes its ticks. `TimedSeries` keeps
  timestamped points bounded by a capacity and/or a time window, with `gap_after`; `SeriesSource`
  lets `series`, `mirrored` and `sparkline` take either handle, and block styles draw a line for
  timed data. `TimeSeriesView::on_scrub` and `crosshair` report a `ScrubEvent` (with a
  `ScrubSample`) while the pointer is down and `None` on release; with `on_scrub` set the plot
  handles presses. `TimeSeriesView::smooth(true)` draws a monotone curve that never overshoots the
  samples, and `SeriesStyle::tone_along_value(Tone)` colours a line and its area fill by value.
- `frust-charts` gains six chart families: `bar_chart` (grouped or stacked, vertical or horizontal,
  with an optional `YAxis`), `pie_chart` (pie or donut, with a centre child), `gauge` (the radial
  sibling of `meter`, with zones, `NeedleStyle`, ticks and `GaugeCap`), `scatter_chart`
  (`ScatterShape`), `radar_chart` (`RadarShape`, `RadarStyle`) and `candlestick_chart`. They read
  three new shared handles: `Categories` (with `CategoryRow`), `Points` (of `ScatterPoint`) and
  `Candles` (a ring of `Candle`, with `update_last`). Each repaints on a write; they are
  display-only except the centre child of `pie_chart` and `gauge`. `bar_chart` and `radar_chart` ask
  for one layout pass when a `Categories` label changes. `YDomain::auto()` (the new `AutoRange`
  variant, resolved by `resolve_range`) spans the data's minimum to maximum with round ends, and the
  polar helpers `arc_path`, `sector_path`, `point_on_circle`, `angle_of`, `normalize_angle` and
  `sweep_contains` are public (radians, 0 at 3 o'clock, clockwise).
- `frust-beui` density: `BeuiMetrics`, a theme extension of size tokens selected by `Density`
  (`Comfortable`, the default and the sizes beUI had, or `Touch`: a 44 px minimum target on Apple
  targets, 48 px elsewhere, and larger type steps), through `theme_with_density(Density)` and
  `install_with_density(Density)`. `theme()` and `install()` are unchanged. Only the parts that read
  `BeuiMetrics` follow it: the components `alert`, `animated_badge`, `animated_toast_stack`,
  `button`, `card`, `chip`, `grouped_list`, `input` and `key_value`, and the agents `message`,
  `message_bubble` and `prompt_input` (`beui-density-partial-coverage` in docs/LIMITATIONS.md).
  Under the default density their sizes are unchanged, and `theme_toggle` keeps the live density
  when it flips light and dark.
- `frust-beui` parts for phone content under `frust_beui::components`, authored in this repository
  rather than ported: `card` (`card`, `hero_card`, `stat_tile`), `grouped_list` (`grouped_list`,
  `list_row`, `section_header`), `chip` (`chip`, `status_badge`, `StatusBadgeTone`), `avatar`
  (`avatar`, `AvatarSize`, `AvatarTone`), `alert` (`alert`, `AlertTone`) and `key_value`
  (`key_value_row`, `timeline`, `TimelineStep`, `TimelineStepState`). A pressable card, chip or list
  row is a Tab stop and activates with Enter or Space.
- `frust-beui` `select` / `multi_select`: `.floating(bool)` (default `false`, the inline panel as
  before). Floating paints the option panel in the root overlay layer, so a select works inside a
  modal or a clipping container. While a floated panel is open it shows no row hover highlight,
  main-tree shortcuts are masked and Tab closes it. The anchored host carries the same switch
  (`anchored(..).floating(bool)`), and `OverlayAnchor::floats_open()` reports an open floated panel.
  A select inside a `center_morph_modal` works with `.floating(true)`: the option panel paints above
  the modal instead of growing it and painting under its clip.
- `frust-beui` and `frust-shadcn` modal hosts: `ModalView::on_dismiss_request(|state, DismissCause|
  -> DismissDecision)`, a dismiss veto asked for Escape, a backdrop press and a back press
  (`DismissDecision::Keep` fires no `on_dismiss`, stages no exit and still consumes the input; the
  close X, handle and drag are explicit closes and are not asked; with a veto installed a back press
  is decided on the next Housekeeping broadcast); `escape_leaves_field_first(bool)`, which makes the
  Escape that blurs a focused field only blur it and the next one dismiss (the host declares a local
  Escape shortcut labelled "Close" while armed); and `return_focus(bool)` to opt out of the focus
  return. A veto does not hold a dialog open across `Router::go`.
- Plugin registry: a `beui` entry (`frust plugin add beui`, a single Cargo dependency; the app still
  calls `frust_beui::install()` or `install_with_density` in its `app!` setup). The registry has
  thirty-two entries, four more than in 0.6.6 (`beui`, `charts`, `models` and `onnx`).
- `examples/beui-demo` gains Android and iOS host projects (`frust run -d <device>` from its
  directory), a Content page for the new parts (20 pages in all) and a phone shell below 720 px of
  layout width: a top bar, the page list in a beUI drawer, the system back press through an app-side
  `BackFallback`, safe-area and keyboard insets, and `Density::Touch` at start-up on Android and
  iOS. It has not yet been run on a device.
- `frust-material`: `SearchViewView::dismiss_handle` and `NavigationDrawerView::dismiss_handle` take
  a `ModalDismiss`, so a control inside the view (a destination's `on_select`, the search view's
  back affordance) closes it through the same staged exit as a scrim tap, `Escape` or a back press,
  not by popping the page at once. `show_search_view` wires one to the back affordance itself.
- `frust-native-widgets` chrome items: `ActionItem::badge` (a count, `"new"` or `""` for a dot; a
  change of badge alone updates the shown item in place) and `ActionItem::prominent`;
  `TabIcon::apple_symbol_with_bytes`, an SF Symbol on iOS and encoded image bytes on Android and in
  the frust-drawn bars, accepted by tabs, actions, toolbar entries and the new `Leading::Icon` (a
  plain, untappable leading icon). iOS draws a badge on top-bar actions only, from iOS 26
  (`native-chrome-ios-badge-navigation-bar-only` in docs/LIMITATIONS.md).
- `frust-native-widgets`: `ToolbarSpec::style(ToolbarStyle)` and `ToolbarSpec::primary_label(bool)`.
  `ToolbarStyle::Floating` gathers the toolbar items into a Material 3 floating toolbar on Android,
  centred above the bottom navigation with the primary beside it and hidden while the keyboard
  shows, and into one pill in the frust-drawn bars. `primary_label(true)` makes an icon primary an
  extended floating action button showing its title. iOS ignores both.
- `frust-native-widgets`: `native_button(..).style(NativeButtonStyle)` with `Plain` (the default),
  `Prominent`, `Destructive`, `Glass` and `ProminentGlass`, mapped to Material button styles on
  Android, `UIButtonConfiguration`s on iOS (the glass ones on iOS 26, a fallback before, looked up
  at run time) and push-button bezels on macOS. A style change restyles a live button in place, and
  the result matches a fresh button of that style. On Android the themed `Plain` button keeps the
  Material ripple: the theme fill and corner radius go into the button's own Material background
  instead of replacing it.
- `frust-native-widgets` search: `native_scaffold(..).search(SearchSpec)` and `.on_search(..)` with
  `SearchEvent` (`Began`, `Changed`, `Submitted`, `Ended`), also delivered as `ChromeEvent::Search`;
  `SearchSpec` has `placeholder`, `text`, `active` and `placement` (`SearchPlacement::Automatic` or
  `NavigationBar`). The app owns the query and the open state and feeds them back; the plugin never
  echoes them into the field. iOS puts a `UISearchController` on each page's navigation item with
  the frust body showing the results, Android a collapsible search field in the top bar, and the
  frust-drawn bars a text-field row with a close button (`Ended` means closed and empty: Escape or
  the close button, not a blur). The placement has no effect on Android and there is no bottom
  placement (`native-search-placement-limited`). Focusing the native field ends a frust text field's
  focus, and the reverse.
- `frust-native-widgets` presentations: `SheetSpec::on_row_tap(id, listener)` makes a sheet row an
  event that keeps the sheet up, so a row can open a confirmation alert above the sheet.
- `frust-native-widgets` toasts: `show_native_toast` and `show_native_toast_into` with `ToastSpec`
  (message, optional action, `with_duration`, `with_glass`), `ToastDuration` (`Short` 1.5 s, `Long`
  2.75 s, `Custom` clamped to 1-10 s) and `ToastOutcome` (`TimedOut`, `Dismissed`, `Action`). A
  toast takes no presentation slot, is never refused `Busy`, and a new one replaces the current one.
  Android shows a Material `Snackbar` above the plugin's bottom bars and the keyboard (behind a
  sheet or alert dialog that is up, `native-toast-android-behind-dialog`); iOS a plugin-owned
  capsule above the on-screen keyboard, with Liquid Glass on request; every other target answers
  `PresentError::Unsupported`. The iOS arm has not yet been run on a device.
- `frust plugin add native-widgets` sets the parent of the app's `FrustAppTheme` style to
  `Theme.Material3.DayNight.NoActionBar` (`Contribution::AndroidThemeParent`), so the plugin's
  Material views work in a newly generated app. An activity theme already in the `Theme.Material3`,
  `Theme.Material3Expressive` or `Theme.MaterialComponents` family needs nothing, and neither does a
  `FrustAppTheme` whose parent is in one of them or is an app style leading to one. A parent that is
  an app style ending in a platform theme is replaced, which takes that style out of the activity
  theme. An activity on any other theme is refused; see Breaking.
- `frust-auth-session`: on Android the plugin uses Auth Tab when the browser it picks supports it
  (Chrome 137 or later), with Custom Tabs as the fallback. With Auth Tab the redirect returns to the
  app as an activity result (see Breaking for what that changes), and an https callback
  (`AuthCallback::Https`) becomes possible on Android; the domain must serve Digital Asset Links. A
  session whose Auth Tab launcher is lost with its activity resolves `Cancelled`, and the Android
  artifact declares `androidx.activity` 1.9.0.
- `frust-auth-session`: `AuthSession::start_with_cancel` returns the future and an
  `AuthSessionCancel` handle (`Clone + Send + Sync`) that ends the session from any thread: the
  future resolves `Cancelled`, the session slot is freed, and the Apple sheet or window is dismissed
  (an Android tab stays open). Call it from another thread to cancel on a deadline, since the app's
  UI-thread timers do not run while the browser is in front.
- `frust-auth-session`: `AuthSessionRequest::https(url, host, path)`, a claimed `https` redirect
  (RFC 8252 section 7.2). It works on iOS 17.4 and macOS 14.4 or later when the host is a domain
  associated with the app, and on Android through Auth Tab (Chrome 137 or later) with Digital Asset
  Links; elsewhere it resolves `HttpsCallbackUnsupported`. Not device-verified end to end: on Apple,
  a domain the app is not associated with resolves `Ok(Cancelled)` at once with no UI.
- `frust-shell-ios`: a universal link (a web-browsing `NSUserActivity`) takes the same path as a
  custom-scheme link, on cold start and while the app runs.
- `frust create --deeplink-https-host <HOST>` adds an `autoVerify` https intent filter on Android
  and writes `ios/Runner/Runner.entitlements` with `applinks:` and `webcredentials:` entries,
  setting `CODE_SIGN_ENTITLEMENTS` on the Runner configurations.
- `frust-photo-library` `decode` feature: `PhotoLibrary::decode_file(path, &DecodeOptions)` and
  `decode_asset(&AssetId, &DecodeOptions, &ExportOptions)` (with `library`) decode an image at full
  resolution, capped to `DecodeOptions::max_dimension`, into a `DecodedImage` of straight-alpha
  RGBA8 with its `ImageColorSpace` and optional `ExifData`. iOS and macOS decode through ImageIO
  (HEIC included) and Android through `ImageDecoder`; Linux and Windows return `Unsupported`, and a
  device with no decoder for the format returns `Unsupported`. The call blocks, refuses the mobile
  UI thread and checks its `CancelToken` between stages. Without the feature both calls return
  `FeatureDisabled`.
- The plugin registry's `photo-library` entry gains a `decode` option (`frust plugin add
  photo-library --feature decode`, or the TUI's Add Plugin dialog): it enables the Cargo feature and
  links ImageIO on iOS, with no permission or plist string.
- `frust-photo-library` (`library` feature): `Asset` gains `modified_unix_ms`, `is_favorite`,
  `burst_id`, `file_name` and `content_type`. `file_name` and `content_type` are filled only when
  the query sets the new `AssetQuery::with_details()`, because on iOS they cost one resource lookup
  per asset. `is_favorite` is `None` below Android API 30, `burst_id` is always `None` on Android,
  and `content_type` is a MIME type on Android and a uniform type identifier on iOS.
- `PhotoLibrary::asset_metadata(&AssetId, &MetadataOptions)` and `MetadataOptions` (`allow_network`,
  `cancel`): one library asset's `ExifData` with only the `library` feature. On iOS the call reads
  the whole local original into one buffer that ImageIO reads in place, a read with no data for 30 s
  times out, an original over 256 MiB is refused with `InvalidRequest`, and an iCloud-only original
  is `NetworkRequired` unless `allow_network` is set. On Android GPS fields need
  `ACCESS_MEDIA_LOCATION`. Desktop returns `Unsupported`.
- `PhotoLibrary::thumbnail_shared(&AssetId, &ThumbnailRequest, &CancelToken)`: returns an
  `Arc<Thumbnail>`. The cache never copies pixels and a hit shares the cached allocation, but
  building an `ImageSource` from them copies them once; a miss can be cancelled on iOS and Android
  with `PhotoError::Cancelled`, caching nothing. `thumbnail` keeps its signature and shares the same
  cache.
- `frust-photo-library` (`library` feature) change feed: `PhotoLibrary::current_change_token()`
  returns an opaque `ChangeToken` (persist it with `as_bytes`, restore it with `from_bytes`), and
  `PhotoLibrary::changes_since(&ChangeToken)` answers a `LibraryChanges`: a `Delta` of `inserted`,
  `updated` and `deleted` ids plus the `next` token to store, or a `FullRescan` with a fresh `next`
  when the platform cannot say what changed. `PhotoLibrary::on_library_changed(callback)` returns a
  `ChangeSubscription` whose drop unregisters it; the callback only wakes the app (no data, any
  thread, possibly coalesced or spurious), so answer it by calling `changes_since` off the UI
  thread. iOS reads Photos' persistent change history (iOS 16+) and merges its batches into one
  delta; Android compares the `MediaStore` generations (API 30+) and the token's id set. A
  `FullRescan` answers iOS 15, Android API 29, a token from another device or platform, an expired
  token (iOS), a changed `MediaStore` volume version (Android) and bytes that do not decode. On
  Android an id that is visible but absent from the token's id set counts as inserted. A `Delta`
  evicts every id it names (inserted, updated and deleted) from the thumbnail cache, and a
  `FullRescan` clears it, before `changes_since` returns. Desktop and web return `Unsupported`.
- `frust-photo-library` cursor paging: `PhotoLibrary::assets_after(&AssetQuery,
  Option<&AssetCursor>)` returns an `AssetCursorPage` (`items`, and `next` until the last page) that
  stays stable while the library changes between pages. `AssetQuery`, `AssetPage` and `assets` are
  unchanged. Android pages by keyset on the `assets` order, with no row count and no seek; iOS pins
  one `PHFetchResult` snapshot per cursor session, so changes are invisible until a new session
  starts from `None`, and four sessions are kept (an evicted session's cursor answers
  `InvalidRequest`). A cursor lives in memory only and is bound to the album and filter that made
  it.
- `PhotoLibrary::cloud_identifiers(&[AssetId])` (iOS 15+): the iCloud identifier of each asset, one
  entry per id in order, `None` where there is none. Unlike an `AssetId` it names the asset on every
  device of the same iCloud Photos library. Every other platform returns `Unsupported`.
- `AssetId` documents its stability: best-effort the same across launches on one device, so an app
  may store it; not portable to another device or platform, and a restore or reinstall may change
  it.
- `PhotoLibrary::assets_by_id(&[AssetId], details)` (`library` feature): the `Asset` rows for given
  ids, one entry per id in order and `None` where an id is missing, so a change-feed delta needs no
  re-listing. Android and iOS implement it; desktop answers `Unsupported`.
- `Asset::mime_type()`: the asset's MIME type on both phones. An iOS uniform type identifier is
  mapped through a fixed table, and `None` stands for an identifier it does not know or a
  `content_type` that was not filled (it needs `AssetQuery::with_details`).
- The plugin registry gains image-only and video-only media options: `photos-images` and
  `photos-videos` for `permissions`, `library-images` and `library-videos` for `photo-library`. Each
  declares only its own `READ_MEDIA_*` line.
- `frust_photo_library::Asset::size_bytes`, filled by `AssetQuery::with_details()` on Android and
  `None` on iOS and desktop. The Rust crate and the Android artifact must ship at the same version,
  because the Kotlin result class gained a field.
- The playground's Photos page gains a Changes panel and a cursor-paging toggle.
- `FolderGrant::entry(relative_path)` in `frust-file-dialogs`: reopen one file of a granted folder
  by its stored relative path without listing the folder. It returns the entry, or `None` for a
  missing file or a directory. On Android each path segment costs one directory listing, so keep the
  entry from a listing when reading many files.
- `FolderEntry::read_prefix(max_bytes)` (`frust-file-dialogs`): reads at most the first `max_bytes`
  of a file, never `TooLarge`, so an app can sniff a file's type without reading all of it.
- `frust-models`: the one place on-device model files live. A store under `data_dir()/frust-models`
  with a `.part` file and a `.frust-meta.json` sidecar beside each model; Hugging Face Hub and HTTPS
  downloads with resume, SHA-256 and size checks; the token goes only to the Hub origin and only on
  requests that start there, and the crate follows redirects itself (at most five, HTTPS only). A
  blocking Hub call refuses the UI thread on Android and Apple. Reactive handles: `DownloadTracker`
  (`start`, `start_hub`, `on_state`) and `ModelList`. The HTTP client is `ureq`, pinned `~3.5`.
  `frust plugin add models` (registry id `models`) adds the dependency and
  `android.permission.INTERNET` to the main manifest. Not done: no free-space check before a
  download and no `If-Range` validator on resume (`models-no-free-space-check`,
  `models-resume-without-validator`). Signals are written on the UI thread only: a download or
  blocking thread hands each write to the UI thread, which applies them in order on its next pump,
  so a `build` that reads a signal never meets a write, and `on_state` runs there. Make starts and
  refreshes on the UI thread: on another thread they panic. Each accessor returns one read signal
  made with the handle, not a new one per call.
- `frust-onnx`: ONNX inference over ONNX Runtime 1.31.0 through `ort = "=2.0.0-rc.15"`, a
  frust-owned exact pin of a release candidate that needs Rust 1.92 (the workspace minimum stays
  1.89). Sessions from a file or bytes, typed tensors, a per-session worker with cancel, a session
  cache and an accelerator policy (on Apple, `Auto` is CoreML for a model whose inputs are all
  static in shape and the CPU for any dynamic input dimension; the CPU elsewhere); the CPU arena and
  memory pattern are off by default. Vision tasks `segment_subject` (U2-NetP), `detect_faces`
  (YuNet) and `estimate_depth` (Depth Anything V2 Small), a catalog of three pinned models, and
  `VisionHandle` with `status`, `results` and `last_run`. Desktop builds fetch a prebuilt ONNX
  Runtime archive at build time (about 10.7 MB on Linux; `cargo --offline` fails the link). Android
  arm64 links it statically (+20.4 MB APK); other Android ABIs ship no runtime. arm64 iOS devices
  and the arm64 Simulator link it statically too (minimum iOS 15.1). Measured on a OnePlus 9
  (Android 15, release, CPU): subject mask 519 ms, faces 58 ms, depth 930 ms warm median, 458 MB
  with the three models loaded. Not done or not verified: the Windows build, Intel macOS, the x86_64
  Simulator and Mac Catalyst, anything on iOS 15, face detection on a real face; see the `onnx-*`
  entries in docs/LIMITATIONS.md. `frust plugin add onnx` (registry id `onnx`) requires iOS 15.1 and
  tells a project still at 15.0 to raise its deployment target (nothing is written until it does);
  an app without `ios/` can add it. It adds the dependency,
  the Gradle property, `android.permission.INTERNET`, and `-lc++`, `-framework CoreML` and
  `-framework Foundation` in every `OTHER_LDFLAGS` list of the iOS project. `VisionHandle` writes
  its signals on the UI thread the same way (`on_status` runs there, and a request made on another
  thread panics), and its accessors return one stored read signal. An app's LTO release build (the
  template's `lto = "fat"` profile) links on Apple-silicon macOS: the crate's build script takes
  `___isPlatformVersionAtLeast` from clang's builtins archive.
- `examples/onnx-vision`: a standalone app that downloads the catalog models and runs the three
  vision tasks on a sample or a picked photo. Its Android device leg passed (the download rows used
  a host mirror, not the internet); the iPhone, macOS and Linux desktop legs have not been run. It
  is in the CI `standalone` matrix.
- `frust-shell-android`: a Rust panic is written to logcat at error priority under the `frust` tag,
  with its location, thread and message, before the process aborts; the hook then runs the hook that
  was installed before it, once per panic. Under `panic = "abort"` the message was otherwise lost to
  a bare `SIGABRT`.
- Debug Android builds log `frust: pthread keys` lines at library load and after the first frame,
  with the keys in use and free, and warn when fewer than 24 are free.
- `frust build` and `frust run` resolve the app version name and build number for every platform
  pipeline: `--build-name` / `--build-number`, else `[app] version` / `build-number` in `frust.toml`
  (`frust_drive::build_info::resolve_version`, whose `ResolvedVersion` records each value's
  `VersionSource`), else the platform default (Android `1.0` / `1`; iOS leaves the Xcode project's
  own values; a generated macOS `Info.plist` `0.1.0` / `1`). `version` is one to three dot-separated
  integers and `build-number` is 1 to 2100000000. `frust create` writes `version = "1.0.0"` and
  `build-number = 1`, and the macOS `Info.plist` it scaffolds agrees with them. A release `frust
  build apk`, `appbundle` or `ipa` that fell back to a default prints a warning, and a project's own
  `macos/Info.plist` is copied as it is, with a note when its version differs from a flag or
  `frust.toml`.
- `frust.toml` states the app's identity for Android and iOS builds: `[android]` and `[ios]`
  `identifier` (else derived from `[app] org` and `name`), an opt-in `[app] display-name`, and
  `[flavors.<name>]` with `app-id-suffix` and `app-name-suffix`. `frust_drive::identity::resolve`
  gives one `AppIdentity` per build: the application id or bundle identifier, and a display name
  only when `display-name` or a flavor's name suffix gives one. Android passes `frust.applicationId`
  and `frust.appLabel` through the gitignored `android/local.properties`, and iOS passes
  `PRODUCT_BUNDLE_IDENTIFIER` and `FRUST_DISPLAY_NAME` to `xcodebuild`; each half is applied only
  when `frust.toml` states it, so a project that states neither keeps its own values. A flavor
  declared only in `[flavors]` builds the plain task with the suffixed identity, and one also
  declared as a Gradle flavor or an Xcode scheme is refused before the build runs. After a build,
  the APK or `.app` is compared with what `frust.toml` states: a different identifier is an error
  and a different label a warning. `frust create` writes both `identifier` keys, a
  commented `display-name` and a commented `[flavors.dev]`. A project created earlier adds the
  template lines of `docs/CLI_DEVELOPMENT.md` (Migrating an existing project) before it states a
  display name.
- `frust-drive` plugin contributions: `Contribution::IosEntitlement` (a key written to
  `ios/Runner/Runner.entitlements`, with `IosEntitlementValue` as Bool, String or StringArray),
  `Contribution::PlistArrayEntry` (a string array in `Info.plist`) and
  `Contribution::MavenRepository` (a url with its groups, added to `android/settings.gradle.kts`).
  `PluginSpec::DEFAULT` and `FeatureSpec::DEFAULT` are the struct-update bases for registry entries.
- `frust plugin add` checks the plugin's minimum platform versions (`min_ios`, `min_android_sdk`)
  against the app before writing anything, and refuses with `PluginAddError::PlatformFloorTooLow`
  (naming `FloorPlatform`) when the app's floor is lower. The app's floor is never raised for it.
- Manifest-declared plugins: a crate outside the frust repository describes its plugin in
  `[package.metadata.frust.plugin]` of its own `Cargo.toml` (id, summary, minimum platform versions,
  an Android Gradle module, permissions and Maven repositories, an iOS Swift package, frameworks,
  `Info.plist` keys and entitlements, and optional features). frust finds every such package in the
  app's resolved dependency graph with one `cargo metadata` run. A built-in plugin's id wins over a
  declared one, and a description with an unknown key, a path that leaves the package or another
  invalid value is skipped whole with a warning. `frust plugin add <id>` accepts a declared id, and
  `frust run` / `frust build` point the machine-local Android and iOS wiring at a declared plugin's
  native modules as they do for a built-in one. For a declared plugin, items for a platform
  directory the app lacks are skipped. A manifest cannot declare desktop entries, an app-crate macro
  or a scaffold file ([docs/LIMITATIONS.md](docs/LIMITATIONS.md),
  `plugin-manifest-no-desktop-macro-scaffold`). The schema is the module documentation of
  `crates/frust-drive/src/plugin/manifest.rs`; a worked example is [the external plugin
  fixture](crates/frust-drive/tests/fixtures/external-plugin/README.md).
- `frust plugin list`: the plugins available to the project in the current directory, the built-in
  ones first and then the declared ones, each with its origin (`built-in`, or the package, its
  version and `path`, `registry` or `other`). A plugin the app depends on is marked `added` or `<n>
  pending`, the number of tracked project edits it still lacks.
- `frust plugin sync`: applies the pending base edits of every declared plugin the app depends on
  and prints what it applied, or `up to date`. Every plugin is checked before the first write, so a
  refusal leaves the project untouched, and a re-run changes nothing. For a declared plugin with a
  Swift package, `sync` and `add` also append `/ios/<Package>` to the app's root `.gitignore`, and
  that line counts as a pending edit until it is there, and is a row of its own in the report, so
  the applied count matches what the pending list showed. Optional features are chosen with `frust
  plugin add --feature`, and built-in plugins are still added with `frust plugin add`. A line covers
  the link by git's rules: a trailing-slash line matches directories only and leading whitespace is
  part of the pattern, so neither counts and the entry is appended.
- `frust run` (device lanes) and `frust build` (Android and iOS) stop before any build process when
  a declared plugin the app depends on has tracked edits pending. The message names the plugin and
  its package, lists each pending edit and says to run `frust plugin sync`. Neither command edits a
  tracked file itself. A check that cannot be made is a warning, not a stop.
- `frust-drive` plugin catalog API: `PluginCatalog` (`built_in`, `with_discovered`, `find`, `iter`,
  `specs`) with `CatalogEntry`, `PluginOrigin` and `DepSource`; `plugin::discover` with `Discovery`
  and `ManifestError`; `project_catalog` and `project_catalog_or_built_in` with `ProjectCatalog` and
  `CatalogWarning`; `add_plugin_from` / `add_plugin_from_with`, `plugin::is_installed` and
  `desktop_contributions_in`, which take a catalog or one of its entries;
  `platform_wiring::sync_with_catalog`, whose report lists each `ModuleCollision` (a Gradle module
  or Swift package name two installed plugins declare, wired for one of them).
- `frust-drive` pending-change API: `pending_contributions` (rows of `PendingContribution`),
  `sync_plugins` (`SyncReport`), `installed_plugin_ids`, `plugin_statuses` (`PluginStatus`) and
  `pending_stop` (`PendingStop`, `PendingPlugin`, `PendingWarning`).
- `frust-drive` `packages`: the `GraphLocator` trait (a `PackageLocator` that also reads the whole
  resolved dependency graph) with `GraphMetadata` and `PackageGraph`; `CargoLocator` and
  `CachedLocator` implement it, and `PackageLocator::as_graph_locator` (default `None`) lets a cache
  serve the graph and every package directory from one `cargo metadata` document.
- `frust plugin add <id> [--feature <f>]...`: adds a plugin to the project in the current directory
  with the same edits as the TUI's Add Plugin dialog. It is idempotent, and an unknown id or feature
  lists the valid ones. A `ManifestPermission` contribution on a project with no `android/`
  directory is skipped, so `frust plugin add haptics` works on a desktop-only app.
- `frust-drive`: `ProcessRunner::run_streaming_with_stderr`, which hands stderr lines to a second
  sink as they arrive.
- `frust-drive`: a new plugin contribution kind, `Contribution::AndroidLibcxxShared` (manifest key
  `link-libcxx-shared = true` under `[package.metadata.frust.plugin.android]`). It sets the Gradle
  property `frust.cargoNdk.linkLibcxxShared`, which the app template's `cargoNdkBuild` task turns
  into `cargo ndk --link-libcxx-shared` so the APK carries `libc++_shared.so`. `frust run --watch`
  packages the NDK's `libc++_shared.so` for such a project too, so a hot run does not die at launch
  with an `UnsatisfiedLinkError`. `frust plugin add` skips the contribution on a project with no
  `android/` directory.
- `frust-drive`: a new plugin contribution kind, `Contribution::IosLibrary` (manifest key `libraries
  = ["c++"]` under `[package.metadata.frust.plugin.ios]`, names of `[A-Za-z0-9_+.-]+`). It adds
  `-l<name>` to every `OTHER_LDFLAGS` list of the app's Xcode project, as
  `Contribution::IosFramework` adds a framework, and counts as already present in a project without
  an `ios/` directory.
- `frust doctor` checks the NDK the generated build uses: `<sdk>/ndk/<version>` under `ANDROID_HOME`
  (else `ANDROID_SDK_ROOT`), where the version is `FRUST_ANDROID_NDK_VERSION` or 28.2.13676358. It
  is ok when that directory holds r28 or later, a warning when it is missing (with the `sdkmanager
  --install "ndk;<version>"` fix), below r28 (its libraries are not 16 KB aligned), or has no
  readable revision ("version not verified"). It cannot read a project's `android/local.properties`
  `sdk.dir`. When `ANDROID_NDK_HOME` is set to another directory, an informational line says `frust
  run` / `frust build` use the SDK copy and only the hot-patch path uses `ANDROID_NDK_HOME`.
- The app template's `app/build.gradle.kts` pins `ndkVersion` to 28.2.13676358; set
  `FRUST_ANDROID_NDK_VERSION` in the environment to build with another NDK installed under the SDK.
- `scripts/ci/page-size-check.sh`: fails when any `PT_LOAD` segment of an Android `.so` is aligned
  below 0x4000, rejects a non-numeric alignment field, and skips 32-bit objects. The
  `android-relr-guard` CI job runs it on the one debug arm64 library that job builds.
- `deny.toml` (advisories only, each ignore with its reason) and an `advisories` CI job that runs a
  pinned `cargo-deny` on pull requests and weekly. It is not a merge gate.
- `frust doctor` prints an informational `Plugins` block inside a project, listing each built-in
  plugin the app depends on whose project edits are still pending (such as a missing Gradle include
  or a stock activity theme), with the fix and the limitation id where one applies. It never changes
  the exit code. `frust_drive::doctor::plugin_findings` and `PluginFinding` serve it.
- `scripts/ci/kotlin-compile.sh` and a `kotlin-compile` CI job compile the Kotlin of every built-in
  plugin's Android module and of the embedding in a throwaway app, without building Rust. The job
  runs when a change touches those paths and is not part of the `ci-ok` merge gate.
- `scripts/ci/tls-key-count.sh <unstripped .so> [budget]` counts the thread-local statics linked
  into an Android library, with a per-crate breakdown, and exits 1 when a given budget is exceeded
  (`android-thread-local-key-limit`).
- Contributor note: `crates/frust/tests/thread_local_budget.rs` fails on a `thread_local!` static
  not listed under `crates/frust/tests/thread_local_budget/` or on a crate over its Android budget.

### Changed

- The pinned toolchain (`rust-toolchain.toml`) is now Rust 1.100.0 (was 1.98.1); rustup installs it
  on first use in a checkout. The minimum supported Rust version is not changed by this.
- `frust-ui` and `frust-shell-web` require `wasm-bindgen` 0.2.128 or newer instead of exactly
  0.2.128. The exact pin, which must equal the installed `wasm-bindgen-cli`, stays in the app's own
  manifest, where new apps already have it and `frust build web` already checks it. Before, an app
  could not use any dependency that needs a newer `wasm-bindgen` (for example SurrealDB 4, which
  needs 0.2.129), even when it never builds for the browser, because Cargo resolves the lockfile for
  every target. No migration: an app that pins `=0.2.128` keeps resolving 0.2.128.
- accesskit 0.25, `accesskit_winit` 0.34, `accesskit_android` 0.9, `accesskit_ios` 0.2.2.
- The framework's Android pthread key use: each crate keeps its per-thread state in one struct, so
  the framework links 7 thread-local statics (57 before). On a OnePlus 9 (Android 15) the
  native-widgets demo links 33 in all (84 before) and ends a full walk with 82 pthread keys free (40
  before).
- The MCP server (`frust-mcp`) now also serves protocol 2026-07-28, which has no handshake or
  session id. Clients on any session version (2024-11-05 through 2025-11-25) keep their sessions
  unchanged, and the tool set is unchanged. See Breaking for the `Origin` rule.
- New apps target iOS 15.1 (15.0 before), the minimum of the ONNX Runtime archive `frust-onnx`
  links.
- `Contribution::IosFramework` counts as already present in a project without an `ios/` directory,
  so the iOS link lines no longer block an add there: an app that has `android/` but no `ios/` can
  add `auth-session` and the other plugins whose iOS side is only link lines. A project with `ios/`
  but no `project.pbxproj` still fails.
- `frust-drive`: `Info.plist` keys and values written by a plugin add are now XML-escaped, and `--`
  in their comments is collapsed. No existing registry entry is affected.
- `frust-drive` `add_plugin` and the other add entry points: an item for an `android/` or `ios/`
  directory the project lacks is left out of the report, where it was listed as already present.
  Nothing is written for it either way.
- A generated Android app's manifest names the app-owned `@style/FrustAppTheme` on both the
  `<application>` and the `<activity>` element, defined in the new
  `android/app/src/main/res/values/themes.xml` with the platform parent the manifest used before
  (`android:Theme.Material.NoActionBar`), so an app without plugins looks the same. Migration for an
  existing app that adds native-widgets: add `<style name="FrustAppTheme"
  parent="Theme.Material3.DayNight.NoActionBar" />` inside `<resources>` in that file (create it if
  it is missing), set `android:theme="@style/FrustAppTheme"` on both elements, then run `frust
  plugin add native-widgets`; an activity theme named directly from the `Theme.Material3`,
  `Theme.Material3Expressive` or `Theme.MaterialComponents` family works as it is.
- The plugin registry's `photo-library` `library` option now also links `ImageIO` on iOS, which
  `asset_metadata` reads through; a project that also enables `decode` links it once.
- The chat message avatar's initials are upper-cased.
- `examples/beui-demo` is a standalone workspace (its own `Cargo.lock`, excluded from the root
  workspace) with the package `beuidemo` and the Android and iOS identifier `it.f0x.beuidemo`. Run
  it with `cargo run` from `examples/beui-demo`; the root workspace no longer has a `beui-demo`
  package, so `cargo run -p beui-demo` fails.

### Fixed

- `frust-i18n` typed keys: a message whose variable is named `args` compiles and binds that
  variable; the generated key functions no longer use names a variable can collide with.
- A text field no longer fires `on_submit` while an IME composition is live. With a composing range
  the platform keyboard owns (Android, iOS), Enter ends the range and then submits or inserts a
  newline.
- `container` and `TextureView` clamp a non-finite or oversized corner radius to half the shorter
  side (infinity is a capsule, NaN or negative is square), where a non-finite radius used to make
  the engine refuse the whole frame.
- `frust-widgets`: a `ScrollController` write that takes its queue from empty to non-empty requests
  a repaint, so an idle desktop loop applies it; before, the write waited for the next unrelated
  frame.
- Under the `test-support` feature a lifecycle or memory-pressure push reaches only the listeners
  created on the pushing thread, and a Back press reaches only the test thread that pushed it, so
  parallel tests no longer see each other's pushes or presses.
- A deep link whose URL has no path, such as `https://host?x=1`, keeps its query (the route is
  `/?x=1`); before, the query was lost. The log line for a link dropped before the runtime exists no
  longer prints the URL, which can carry a code or token, only its scheme and length.
- An Android app no longer aborts when an accessibility client detaches or the host view is detached
  and the UI then changes (for example `uiautomator dump`, then a navigation or a rotation). On a
  OnePlus 9 (Android 15) the build before the bump aborted 10 of 10 and this one 0 of 10; a Pixel 4a
  (Android 16) also ran 10 of 10 clean. TalkBack speech, focus order and typing under TalkBack were
  not verified by hand.
- On Android, a tap on a text field that still has focus shows the soft keyboard again after the
  user dismissed it with back; before, the keyboard stayed down until focus had moved away. A
  composition in progress is kept. Checked on a Pixel 4a (Android 16) and a OnePlus 9 (Android 15).
- On iOS, the shell's text-input view no longer reports the focused field's text to accessibility.
  Before, a screen reader or UI automation could read the text of the focused field, a password
  included, from that view even though the field's own accessibility node was masked. This is a
  privacy fix. An app has nothing to change: update to this version.
- On Android, TalkBack now announces a node's value with its label: a node with both reached the
  platform with the label as its content description and the value as its text, and TalkBack reads
  only the content description, so a button labelled "All, 8" with the value "Selected" was
  announced "All 8, button". The value now goes into the node's state description on API 30 and
  later; an editable field keeps its text.
- `frust-camera`: on Android the camera preview no longer stays shrunk after the device is turned
  from landscape back to portrait (a small portrait picture, as tall as the landscape slot, in the
  middle of the slot until the preview was recreated). The preview is re-fitted after the layout
  pass that resizes its slot instead of inside it. The same holds when the new rotation's geometry
  arrives during that pass, which left the picture stretched past the slot on a Pixel 5.
- `frust-material`: pressing a text field's leading or trailing slot child keeps focus only when
  that field is focused. Otherwise it is an ordinary press, so it blurs the field that holds focus
  instead of leaving it focused. A floating action button's icon is centred in the size its
  constraints give it, where it sat off-centre when that differed from the tier's own size.
- `frust-shadcn`: `bubble()` can be placed in a view tree of any state type, not only `()`.
- `frust-network-image`: a cache directory that is provided after the loader exists (as on Android)
  is picked up, where an unresolved directory used to switch the disk cache off for the process. A
  disk-cached image is evicted and fetched again only when its bytes cannot be read; an over-budget,
  too-large or unsupported-format result leaves the entry alone. Concurrent loads of one URL share a
  single eviction and fetch.
- `frust-beui`: a pinned `message_scroller` no longer snaps back to the end on every layout, so a
  slow touch drag scrolls; it goes back to the end only when a layout measured a different content
  height or viewport, and never under a live drag. The sidebar rail items (`animated_sidebar`)
  publish their own accessibility bounds, where every item reported the whole rail's rectangle and
  an assistive click opened whichever item sat in the middle.
- `frust-photo-library` builds with the `library` feature alone.
- The native-widgets demo no longer aborts on Android when a text field first takes focus. Each page
  signal had its own `thread_local!`, and the process ran out of pthread keys; the page signals now
  share one thread-local map. An app with many `thread_local!` statics can hit the same abort
  (`android-thread-local-key-limit` in docs/LIMITATIONS.md).
- `frust run` on a physical iPhone prints the app's stderr as it arrives, where it used to appear
  only once the launch command exited.
- `frust create --frust-path` with a relative path writes the checkout to the generated `Cargo.toml`
  relative to the new project's directory (the path is still found from the directory the command
  runs in), where the value was written as given and resolved against the project. The plugin path
  dependencies derive from it and are folded (`../../plugins/x`, not
  `../../crates/frust/../../plugins/x`). An absolute path is written as it is, and so is a relative
  one that shares no root with the project.
- `frust run --watch`: a hot start with unchanged sources hot-patches again under cargo 1.100. The
  hot build forces the app crate to relink by removing cargo's fingerprints, and cargo 1.100 moved
  them; a second start then found no captured link step and fell back to relaunching on change.
- `frust-tui`: switching the embedded MCP server off and on again waits for the stopped listener
  before it binds the port again. A start queued behind the stop shows as starting in the sidebar
  row and in the MCP panel, and a requested restart no longer shows a failure toast.
- `frust-tui` builds for Android: `arboard`, which has no Android backend, is no longer a dependency
  there, and a copy falls back to the terminal's OSC 52 clipboard.

### Security

- rusqlite moves from 0.40.1 to 0.43.0, which bundles SQLite 3.54.1 (was 3.53.2). This closes
  RUSTSEC-2026-0459: bundled SQLite before 3.54.0 could return stale page-cache bytes when a
  database is opened beside a `-wal` file that a less-trusted party could write.
- `Cargo.lock` now locks tokio 1.53.3 (RUSTSEC-2026-0386, unsound `AsyncFd` constructors, which
  frust does not use), rustls 0.23.46 (RUSTSEC-2026-0346, -0347, -0348, -0349), rustls-webpki
  0.103.17 (RUSTSEC-2026-0382), webpki-roots 1.0.12 (RUSTSEC-2026-0381) and webpki-root-certs 1.0.12
  (RUSTSEC-2026-0383). `url` moves to 2.5.9 (RUSTSEC-2026-0592: a stack overflow in `Url::origin()`
  on nested `blob:` URLs, reached through reqwest under `frust-network-image`), in the root lockfile
  and the playground's. The `examples/shadertoy` workspace also moves quick-xml 0.39.4 to 0.41.0
  (RUSTSEC-2026-0194, -0195) through wayland-scanner 0.31.11. The standalone example workspaces'
  lockfiles were updated too.
- The workspace now requires rustls 0.23.46 or later and webpki-roots 1.0.12 or later, so an app
  that depends on frust gets the patched releases when it updates frust (before, only frust's own
  lockfiles carried them).
- Three yanked versions are replaced: async-executor 1.14.0 by 1.14.1 (fixes a use-after-free when a
  `Waker` fires during `Executor::drop`), chacha20 0.10.1 by 0.10.2 (fixes use of an SSE4.1
  intrinsic in the SSE2 backend), and clipboard-win 5.4.1 by 5.4.3.
- The bundled TLS trust store now omits roots removed upstream between webpki-roots 1.0.9 and
  1.0.12: the three emSign roots, Buypass Class 2 and Class 3, and Certigna Root CA, plus DigiCert
  Trusted Root G4 and two QuoVadis G3 roots, which are no longer trusted for TLS. Images served from
  a site chained only to one of them stop loading in `frust-network-image`. The current Mozilla
  store (1.0.12) was taken on purpose rather than the smallest fixed release (1.0.10).
- `frust-mcp` moves from rmcp 2.2.0 to 3.10.0, which drops the ignores for RUSTSEC-2026-0457 (OAuth
  client SSRF) and RUSTSEC-2026-0462 (Streamable HTTP clients buffering unbounded response bodies).
  Both advisories are in rmcp client code that frust never compiled: no `client`, `auth` or
  client-transport feature is enabled. The 2.x line ended at 2.2.0 and gets no fixes.

## 0.6.6 — 2026-11-11

A patch release (the 0.6.x line continues) with three breaks, listed under Breaking: `Router::go`
and `RouteNavigator::go` now make the stack exactly the matched chain, `frust-shell-common`'s
non-default `gpu` feature replaces `install_gpu_handle` and `gpu_handle` with `GpuPublisher`,
`with_gpu_handle` and `gpu_handle_generation`, and the `frust-shell-ios` `ffi_glue` functions that
dereference a caller's pointers are now `pub unsafe fn`, with `init` also taking a `pre_init`
closure. Narrow source breaks are marked in Changed with their migrations: new `MainAxisAlignment`
and `PathStyle` variants, `PageParity::SpillPool` with `MAX_LIVE_PAGES` raised to 5,
`#[non_exhaustive]` `TextStyle`, the new `InspectNode::detail` field, the `pre_init` parameter on
Android's `native_init`, and added variants or fields on `Capability`, `Method`, `RenderCommand`,
`RenderEvent` and `CompiledFrame`. Behaviour changes to published APIs are marked there too:
`AnimationController::reverse()` at 0.0, `PaintCtx::frame_time()`, `frust::gpu::with_context`, the
facade's default `complex-scripts` feature (about 3 MB per app), the OS text scale on default-size
`Text`, `frust_paths::atomic_write` and `data_dir`, and `frust-i18n` locale negotiation. The release
adds four plugin crates (`frust-background-task`, `frust-device-info`, `frust-permissions` and
`frust-photo-library`), file and photo access on Android and iOS, `frust::time`, the
`frust::testing::Tester` driver, `frust::motion::presence` and snap-point detents, `glass_surface`,
stroke caps and joins, rich text spans, and font features and decorations. Apple's hvgl-only system
fonts (PingFang) now draw from the glyph atlas.

### Breaking

- `Router::go` and `RouteNavigator::go` now make the stack exactly the matched chain, as their docs
  said and as go_router defines `go`. They used to replace only the top page, so pages below it
  survived. Migration: to keep a page below a shell or another page, make it a parent in the route
  table (`Route::new("/", ..).child(shell_route(..))`); a hand-written pop to the root before `go`
  can go. What follows from it:
  - A page whose matched path is unchanged keeps its state and takes the new params, and a shell
    page survives any `go` whose chain crosses it. A parent page in a matched chain publishes its
    own path in `route_stack`, and a `push` placing a shell from its parent page stacks only the
    shell.
  - A warm deep link replaces the stack (`handle_location` is a `go`), and one matching no route
    makes it a single error page. An app receiving links no route is for, such as an OAuth callback,
    declares a route for them or handles them before `track()`.
  - `go` closes route-less overlays, including a non-dismissable one over a page it keeps; a
    security gate must be a route redirect. A removed page's `on_result` fires once with an empty
    result, on the `go`'s own frame.
  - Only the top page animates, with its route's transition or the navigator's default. Removed
    pages stay alive until it settles, though depth and back already report the new stack. A `go`
    applied in a navigator's first build starts no transition, and when several `go` calls land in
    one frame the last wins and the earlier pages are not built.
- `frust-shell-common`'s non-default `gpu` feature: `install_gpu_handle` and `gpu_handle` are
  removed. A shell now publishes through an RAII `GpuPublisher` into a replaceable,
  generation-tagged slot. Migration: hold a `GpuPublisher` for the device owner's lifetime and call
  `publish(generation, make)`; read with `with_gpu_handle::<T, _>(f)` (the handle is current only
  for the call) and watch `gpu_handle_generation()` to detect a replacement.
- `frust-shell-ios`: 29 of the 32 `ffi_glue` functions, and the matching `ios_app!` exports, are now
  `pub unsafe fn` with a Safety contract each, because they dereference a pointer the caller passes;
  `system_ui_state`, `set_surface_mode` and `set_present_sync` stay safe. `ffi_glue::init` also
  gains a required `pre_init: impl FnOnce()` parameter before `make_app`; it runs first, inside the
  function's panic guard and before the GPU device exists, and a panic in it makes `init` return
  null. C symbols and signatures are unchanged, so Swift callers are unaffected, and so are apps
  using `ios_app!`, which passes the closure. Migration: a Rust caller of those functions wraps the
  call in `unsafe` and honours the contract on each, and passes `|| {}` to `init` or a closure that
  runs early setup such as `frust::gpu::request_optional_features(..)`.

### Added

- `frust-background-task` (new plugin crate): add it from the `frust` TUI's Add Plugin dialog, then
  call `frust_background_task::install()` in the app's setup. It backs `frust::BackgroundTask` with
  an iOS background-task assertion or an Android `shortService` foreground service
  (`FOREGROUND_SERVICE`, a low-priority notification, no `POST_NOTIFICATIONS` request). A refused
  start is the no-op guard with `is_granted()` false; a watchdog of about 150 s bounds the service
  and `expired()` signals the app to cut work short. Apps targeting Android 14+ must make a Play
  Console declaration, or opt out with `tools:node="remove"`. Checked on a Pixel 5 (Android 14) and
  an iPhone SE.
- `frust::BackgroundTask` (`begin`, `expired`, `is_granted`, `end`; dropping it ends the task
  exactly once, from any thread): a no-op on every platform until the plugin provides a backend,
  which it does only on iOS and Android, and a `begin` with no backend logs one warning on those
  two. The plugin installs only when no backend is set. The sanctioned pattern: a
  `Timer::flush_on_background` callback calls `begin` on the UI thread, then
  `spawn_blocking(write + drop(task))` (not on web, where `spawn_blocking` panics).
- `frust::time::{sleep, Timer, Duration}`: `sleep(duration)` is an awaitable wall-clock delay (a
  real browser `setTimeout` on web, cleared when dropped or cancelled; durations above `i32::MAX` ms
  clamp and a background tab may throttle it). `Timer::new(duration, callback)` runs a callback
  once, with `cancel`, `is_active`, `fire_now` and `detach`; it is cancelled when dropped and with
  its owner, and the callback runs under the owner that armed it. A timer fires on the next desktop
  loop turn or mobile display tick while resumed; nothing ticks regularly while backgrounded, so a
  due timer may fire on the first tick after resume or in a shell's background pump.
  `frust::spawn_local_scoped` is `spawn_local` bound to the calling owner.
- `Timer::flush_on_background()` runs a timer's callback synchronously at the first of the app going
  inactive or hidden (also on focus loss, once). Only synchronous work in it is guaranteed to
  complete before suspension; work it spawns is not, and no background-task assertion is provided.
  Native debug builds log a warning when a callback runs over 8 ms or a drain over 16 ms, because
  the OS lifecycle callback is blocked meanwhile; release and web builds do not measure.
- `MemoryPressure` (`Moderate`, `Critical`): `AppLifecycleListener::on_memory_pressure`, the
  shell-facing `push_memory_pressure` and the diagnostic `last_memory_pressure()`, independent of
  `AppLifecycleState`. iOS reports its memory warning as `Critical`; Android maps `onTrimMemory`
  levels (`RUNNING_MODERATE`, `RUNNING_LOW`, `BACKGROUND`, `MODERATE` to `Moderate`,
  `RUNNING_CRITICAL` and `COMPLETE` to `Critical`); macOS reports a libdispatch source; Windows,
  Linux and web report none.
- On `Critical` pressure iOS and Android trim the render caches (`SurfaceRenderer::trim_memory` /
  `EngineRenderer::trim_memory` hold retained pages to the plain 32 MiB budget and clamp atlas
  growth, one-way until the renderer is rebuilt); macOS only reports. iOS reaches this through the
  additive C export `frust_memory_warning` (`frust_ffi.h`, called by `FrustViewController`).
  `frust_render::set_reported_device_memory` reports device memory where there is no
  `/proc/meminfo`, and under `perf-trace` iOS logs
  `frust-perf ios-mem phys_footprint_kib=<n>|unknown` about once a second.
  `frust build ios --define FRUST_FORCE_MOBILE_TIER=1` forces the plain tier.
- `frust::paths::{data_dir, cache_dir, atomic_write}`: the platform data and cache directories and
  the write-to-temp-and-rename helper, re-exported from `frust-paths` so an app depending on the
  facade alone can place caches, sidecars and export staging; the module docs say what each platform
  backs up.
- `frust-photo-library` (new plugin crate): `PhotoLibrary::pick(&PickOptions)` opens the system
  photo picker on Android and iOS (no permission or Info.plist string needed) and a native file
  dialog on desktop, with a media filter, a limit, throttled `on_progress` reports (`PickProgress`)
  and a `CancelToken`. Mobile picks are copies in an app cache, reclaimed with `clear_pick_cache`
  (`PickedItem::is_copy`); `pick` blocks, refuses the UI thread on mobile and allows one pick at a
  time (`PhotoError::Busy`), and cancelling removes partial copies (`PhotoError::Cancelled`). The
  `photo-library` registry entry adds the Gradle module and the `PhotosUI` link.
- `frust-photo-library` optional `library` feature (Android media read permissions,
  `NSPhotoLibraryUsageDescription`, the `Photos` link): browse with `PhotoLibrary::albums`, `assets`
  (newest-first pages with an `AssetQuery`) and `thumbnail` (straight-alpha RGBA8, `Fill` or `Fit`,
  a byte-budgeted cache with `set_thumbnail_cache_budget` and `clear_thumbnail_cache`), plus
  `manage_limited_selection`. Browsing is read-only and never takes the pick guard; iOS picks carry
  `asset_id` under the feature.
- `PhotoLibrary::export_original(&AssetId, &ExportOptions)` (`library`) writes an asset's untouched
  original or edited bytes to a file, with `allow_network`, progress and a `CancelToken`; the
  default destination is left alone by `clear_pick_cache`. `PhotoLibrary::save(&SaveRequest)` (the
  `save` feature) files an image or video into Photos or `MediaStore`, optionally into an album.
  `PhotoLibrary::scan_folder(&FolderGrant, &FolderScan)` pages a granted folder's images and videos,
  newest first. New `PhotoError` variants: `NetworkRequired`, `MissingUsageDescription`,
  `InvalidRequest`. Stored location is kept by Android browse and export with Media location granted
  and by the iOS picker, and zeroed by the Android Photo Picker
  (`photo-library-android-location-redacted`).
- `frust-permissions` (new plugin crate): one `status` / `request` / `open_settings` API over
  Android runtime permissions and Apple authorization for photos (read/write or add-only), camera,
  microphone and media location (the location stored inside photos, never device position). Each
  permission is an opt-in cargo feature, and the registry entry (`photos`, `photos-add`, `camera`,
  `microphone`, `media-location`) adds the matching manifest permissions, Info.plist strings,
  framework links and macOS entitlements. Linux, Windows and web answer `Unsupported`.
- `frust-device-info` (new plugin crate): `DeviceMemory::query()` reports total RAM, the Android
  low-RAM flag, system-available memory (Android, Linux, Windows) and the iOS per-process headroom,
  so an app can size caches on Android 14+, where no foreground trim-memory level is delivered any
  more.
- `frust-file-dialogs` on Android (Storage Access Framework) and iOS
  (`UIDocumentPickerViewController`): `open_file` and `open_files` now work, returning app-private
  copies; `save_file` still answers `Unsupported` there, so use the new `FileDialog::export_file`
  (`ExportOutcome`). Also new: `pick_folder` with persistable `FolderGrant`s (`token`, `restore`,
  `local_path`, `list`, `release`; `FolderEntry`; `ListOptions`) and `FileDialog::cancel` /
  `on_progress` with `CancelToken` and `FileProgress`. UI-thread calls are refused with `UiThread`;
  web is unchanged. `FileDialogError` gains `UiThread`, `NoPresenter`, `PlatformNotInitialized`,
  `AccessLost`, `Io`, `Platform` and `Cancelled`.
- `Share::files` and `Share::files_anchored` share one to 64 files: the Android chooser (through a
  `FileProvider` in the plugin's new Gradle module), the iOS activity sheet and a macOS sharing
  picker; Linux and Windows answer `ShareError::Unsupported`. On Android `Ok` means the share is
  enqueued, with files copied on a background thread and any failure logged under tag `FrustShare`.
  An existing app re-runs Add Plugin for `share` to include the module; text and URL sharing are
  unchanged.
- `frust-database`: `Database::schema_version`, `Database::execute_batch` (many statements in one
  transaction) and `Database::migrate(&[Migration])`, one transaction per step with
  `PRAGMA user_version` bumped inside it, identical on both engines. A stored schema newer than the
  last migration the app knows is an error, `DatabaseError::Migration` (the new variant, also
  returned for an invalid list), so a downgraded binary cannot read a schema it does not know.
- `SharedPreferences::in_memory()`: a public, infallible, process-local store that is never
  persisted; clones share the map.
- `frust::testing::Tester` (facade `test-support` feature): a state-generic headless driver under
  its own child reactive owner. `pump` / `pump_and_settle` / `pump_until`; `tap` / `press` /
  `long_press` / `drag` / `timed_drag`; `start_gesture` / `start_touch` with `move_by` / `move_to` /
  `up` / `up_at` / `cancel`; `find::{text, label, role, by_type}`, `get_semantics` / `bounds` /
  `perform_action`; `scene` / `semantics` / `inspect` / `send`; `set_metrics` / `resize`. Built with
  `new`, `with_options` (`TesterOptions`) or `new_with`, with no process-wide lock, so Tester tests
  run in parallel.
- `Tester::pump(Duration)` drives a per-thread virtual clock: `frust::time` sleeps and `Timer`s fire
  deterministically, stepping through each deadline in order (a chain or re-armed timer inside one
  pump fires at its own virtual time). `pump_until` remains the real-time wait, and any future
  polled off the Tester's thread stays on wall time, including `frust::spawn` and `use_task` fetch
  futures. The hook is `frust-reactive`'s `test-support` feature (forwarded by the facade's):
  `time::test_support::{install_virtual_clock, advance, now}`.
- `Tester::{text_runs, text_overflows, assert_no_text_overflow}` and `TextRun`: list every text run
  with its geometry and flags, and fail a test when one is cut or sticks out. Containment stops at a
  clipping ancestor: content a scroll, list or page viewport hides is `TextRun::hidden` or
  `clipped`, never an overflow. `frust::testing` re-exports `InspectDetail` and `TextInspect` next
  to `InspectNode`, and `frust::authoring` re-exports `TextWidget`.
- `frust::testing::{semantics_of, scene_of, scene_of_with}` (`SceneOptions`): one-shot helpers for
  an out-of-tree design system, enabled by the `frust-ui` `test-support` feature from
  `[dev-dependencies]`, which also makes `PaintCtx::for_test` available. `test-support` on
  `frust-text` and `frust-widgets` exposes the shared `LocaleSlotGuard` over the default-locale
  slot.
- `GestureDetector` tap callbacks: `on_tap_down`, `on_tap_up` (before `on_tap`) and `on_tap_cancel`,
  with `#[non_exhaustive]` `Copy` `TapDownDetails` / `TapUpDetails` (`local_position`) from
  `frust-ui`. Down fires at once; a slop or bounds exit, a stolen or system cancel, or a second Down
  cancels, and exactly one up or cancel follows each down (leaving the bounds cancels but a later
  `on_tap` fires).
- `GestureDetector::on_double_tap` and `DoubleTapDetails { local_position }`: two taps within 300 ms
  and 100 px of each other (each within the 18 px slop), timed on the raw input clock. With it wired
  the single `on_tap` waits out the window and is delivered afterwards, and a second press that
  fails drops the first tap; detectors without it are unchanged.
- `GestureDetector` drag callbacks
  `on_{vertical_drag,horizontal_drag,pan}_{start,update,end,cancel}` with `#[non_exhaustive]`,
  local-only `DragStartDetails` / `DragUpdateDetails` / `DragEndDetails`. Axis recognizers start
  after 18 px along their axis, pan after 36 px; the first to cross wins and a same-axis scroll view
  takes the drag first. Release velocity is on the raw input clock, and `cancel` arrives on the next
  state-bearing pass, not inside the `Cancel` event.
  `drag_start_behavior(DragStartBehavior::{Start, Down})` reports the start where the slop was
  crossed (the default) or at the press point.
- A second pointer contact landing while a `GestureDetector` press is pending fires `on_tap_cancel`
  with no long press, tap or double tap, whenever a contact-capturing widget (`pinch_detector`,
  `pan_zoom`) sits below the detector. A bare detector never hears the second finger
  (`gesture-second-contact-needs-a-contact-captor`).
- Rich text spans: `frust-text` `TextSpan` and `TextContext::layout_rich` / `layout_rich_bounded`
  lay out differently styled pieces as one paragraph, and `frust-widgets` `rich_text(spans)` and
  `span(text)` add per-span size, colour, weight, family, italic, letter spacing, locale, font
  features, decorations and themed roles, resolving theme and the OS text scale like `TextView`. A
  truncated line paints its ellipsis within the width unless the ellipsis alone is wider.
- `TextStyle` `with_<field>` builders for every field, chained from `TextStyle::new(size, color)` or
  `Default`.
- `OverflowWrap` (`Normal`, `Anywhere`; `frust::authoring::text`), `TextStyle::with_overflow_wrap`
  and `TextView::overflow_wrap` set per-paragraph wrapping and join the shape-cache key;
  `TextView::locale(..)` tags a paragraph without marking color or family explicit, so it keeps
  theme defaults and the OS text-scale rule.
- OpenType font features: `TextStyle::with_feature(tag, value)` / `with_features(..)` (a later
  setting of a tag wins) and `TextView::font_feature(s)` / `tabular_figures()`. Text decorations:
  `TextDecoration` on `TextStyle::with_decoration`, `TextView::underline()` / `line_through()` /
  `decoration(..)` and `TextLayout::decoration_rects`, painted as plain fills. `TextInput` draws
  none (see LIMITATIONS).
- `MonospaceFamily` theme extension (`Theme::monospace_family()`, attached by the shadcn, beUI and
  Glyph themes) with `TextView::themed_mono_family()`, and `TextInputView::themed_family(role)` /
  `themed_mono_family()` so a theme swap re-faces typed text; the catalog text fields use them.
- `TextLayout::{line_count, max_width, did_exceed_max_lines, is_ellipsized, overflows_width}` report
  how a laid-out block fit its limits, and `TextLayout` is now `Sync`.
  `TextContext::notdef_glyph_count()` counts `.notdef` glyphs per context across retained layouts,
  the shape cache and the editor.
- `TextContext::font_cache_stats()`
  (`FontCacheStats { write_failures, written_generation, dirty, attached, persistent }`) and
  `BackgroundFlush::went_to_background_outcome()` (`BackgroundFlushOutcome`, per-context results;
  `went_to_background` still returns the flushed count), re-exported through `frust_text`,
  `frust_shell_common` and `frust::authoring::text`. A report whose every flush failed leaves the
  once-per-transition latch unarmed so the next hide retries.
- `frust::authoring::text::LocaleStamp` (`frust_text::LocaleStamp`): `for_style` / `is_current`
  stamp a cached layout with the default-locale generation; read it before shaping and store it with
  the layout. `frust-widgets` `Text` / `TextInput` and the glyph, material, beUI, shadcn and
  native-widgets layout caches follow that rule.
- `frust-theme` OS text scale: `TextScale`, `TypeScale::scaled`, `Theme::with_text_scale`,
  `Theme::text_scale`, `Theme::authored_type_scale`, `TextScale::clamped` and `scale_style`. The
  additive iOS C export `frust_set_text_scale` (`frust_ffi.h`) lets a Swift embedder that hosts
  frust outside `FrustViewController` push Dynamic Type, which the shipped controller does itself.
- `glass_surface(child)` (`GlassSurfaceView`, flat from `frust`) paints one tier of the theme's
  glass scale behind its child: an outside shadow, rounded clip, backdrop blur and washes, specular
  hairline. `.tier(GlassTier)` picks `Control`, `Bar` (default) or `Chrome` from `GlassScale::tier`;
  `.corner_radius(f64)` clamps to a capsule, and `.material(..)` wins over the theme's tier. Without
  either it paints opaque `#EFEFEF`. A material's blur is a Gaussian sigma in logical px (CSS
  `blur(Npx)` is sigma N), clamped by the engine.
- `set_max_backdrops_per_frame(n) -> usize` and `max_backdrops_per_frame()` (flat from `frust` and
  `frust-render`): the per-frame backdrop-blur cap is app-configurable, process-wide and clamped to
  `1..=16` (default `MAX_BACKDROPS_PER_FRAME` 4, ceiling `BACKDROP_CAP_CEILING`). A frame over the
  cap is still refused whole (`EngineError::TooManyBackdrops`), and
  `SceneCompiler::compile_with_backdrop_cap` compiles against an explicit cap.
- Stroke caps, joins and miter limit, and the even-odd fill rule, in `frust-scene` and
  `frust::authoring::scene`: `StrokeCap`, `StrokeJoin`, `StrokeStyle { cap, join, miter_limit }`,
  `FillRule`, and `fill_path_with_rule` / `stroke_path_styled` on `SceneBuilder` and `PaintScene`
  (defaults fall back to `fill_path` / `stroke_path`). A non-finite or below-1 miter limit is
  refused as `InvalidGeometry`. A dashed closed subpath with a skipped stretch joins its seam under
  non-round styles, and the culling reach of a mitred stroke caps the miter factor so a huge limit
  stays finite. The new `PathStyle` variants are a narrow break, below.
- Stroked icons: `IconShape` (`Path` / `Circle` / `Rect`), `IconPaint` (`Stroke` default, `Fill`),
  `IconElement` (`stroke` / `fill`, `with_opacity`, `with_dash`, `with_stroke_width`) and
  `StrokedIconSource`, converted to `IconData` by `From<StrokedIconSource>` or
  `IconData::from_elements` (`from_styled_elements` with `IconElementStyle` for runtime-built
  icons). `IconData::resolve()` returns one fillable outline for fill-only slots and `is_stroked()`
  reports one; `IconView::stroke_width(f64)` overrides the width.
- Framework haptics in `frust-core` (flat from `frust` and `frust::authoring`): `#[non_exhaustive]`
  `HapticFeedback` (`Selection`, `Light`, `Medium`, `Heavy`, `Success`, `Warning`, `Error`),
  `HapticSink`, the last-wins `set_haptic_sink`, `haptic_sink_installed()` and `perform_haptic()` (a
  no-op without a sink); the `frust-haptics` README shows the wiring. `MaterialHaptics` forwards to
  the sink when no Material hook is set (`SliderTick` maps to `Selection`, `None` to nothing).
- Animation time scale: `set_animation_time_scale(f64) -> bool` (`MIN_ANIMATION_TIME_SCALE` 0.01 ..=
  `MAX_ANIMATION_TIME_SCALE` 100.0), `animation_time_scale()` and the raw clock
  `PaintCtx::input_time()`, read by gesture timers, caret blink, velocity timestamps, drag hold,
  auto-scroll, the catalog tooltips and the material and shadcn press latches. Devtools adds the
  authenticated `set_animation_time_scale` method, the `animation_time_scale` capability and
  `DevtoolsClient::set_animation_time_scale`; the protocol stays v1, and a scale a client set resets
  to 1.0 when it disconnects.
- `frust::motion::detent` (flat in `frust::motion`): `Detents`, pure NaN-safe snap-point math
  (`open_progress`, `drag_to`, `release_target`, `settle` returning `DetentRelease` under a
  `DismissPolicy`), and the headless `DetentController`, whose release hands the fling velocity to
  `spring_to_with_velocity` (`with_fling_velocity`, default `DEFAULT_FLING_VELOCITY`). `SpringBack`
  snaps back to open; on `Dismiss` the controller stops and holds progress and the caller owns the
  exit animation.
- `frust::motion::presence`: `Presence` and `presence(open, child)` with `.timing(enter, exit)` and
  `.on_exited`. The child stays mounted: always built and laid out, painted only while visible,
  input only while open, semantics only while visible. Reversing a duration ramp is value-continuous
  and a spring value- and velocity-continuous; `on_exited` is delivered on the next frame's
  Housekeeping event, once and only after an exit has painted, so it is a cleanup cue rather than a
  correctness gate. Under `reduce_motion` it runs a linear reduced fade. A settled child paints
  without an alpha layer.
- `AnimationController::velocity()` and the velocity-carrying retarget
  `spring_to(target, SpringDesc)` / `spring_to_with_velocity(target, velocity, SpringDesc)` in
  `frust-core`, so a fling or release velocity carries into the spring. `frust-theme`
  `MotionExtras { extended: 800.0, reduced_fade: 120.0 }` (ms; read with `MotionExtras::of(theme)` /
  `reduced_fade_duration()`; flat as `frust::MotionExtras`) and
  `resolve_spec_with(spec, scheme, reduced_fade)`.
- `column()` / `row()` `.gap(f64)`: a fixed space between consecutive children (negative or NaN is
  `0`).
- `Route::transition(TransitionSpec)` and `Router::push_with(location, PushOptions)`: precedence
  push options, then route, then navigator default, all collapsing under reduce motion.
  `PushOptions::barrier(Color)` and `barrier_dismissible(bool)` add a route-owned modal scrim
  following the route's eased progress; a press the page leaves unhandled dismisses through its
  `BackPolicy` unless it lands on content.
- `Widget::hit_test_self` (provided, default `true`): `false` makes a widget transparent to pointer
  hits beside its children; layout wrappers such as `Padding`, `SafeArea` and `Align`, and a
  `Container` that paints nothing, return `false`.
- `Widget::inspect_detail`, the `#[non_exhaustive]` `InspectDetail` enum and `TextInspect` let a
  widget attach typed detail to its inspect node. The text and rich-text widgets report their last
  layout through it, `EitherWidget`, `EitherOf3Widget`…`EitherOf8Widget` and `ShortcutsWidget`
  forward it, and `InspectDetail::Clip` marks the scroll, list, page, viewport, pan-zoom, navigator
  and clipping sliver widgets.
- `frust::Layer` (with `Layer::IDENTITY`) and `frust::resolve_layers`, beside `TransitionDriver`,
  `make_driver` and `resolve_spec`, so `PageTransition::Custom` is authorable out of tree.
- `SceneTextureHints` for externally bound textures (`filter`:
  `SceneTextureFilter::{Linear, Nearest, NearestWhenMagnified}`, and a caller-asserted `opaque`):
  `EngineRenderer::bind_texture_with` and `ExternalFrame::bind_texture_with`, re-exported from
  `frust-engine`, `frust-render` and `frust::gpu`. An `opaque` texture joins the depth-writing
  opaque pass; unhinted textures behave as before.
- Texture bus: `SourceFormat::Bgra8` (premultiplied) and sub-rect updates through
  `SourceFrame::with_update_region` / `UpdateRegion` (re-exported as
  `frust::texture::UpdateRegion`), refused with a one-time warning when no same-size, same-format
  texture is shown. The bus detects a GPU device change by generation and recovers region producers
  on the new device.
- GPU device identity: `DeviceHandle::generation()` (process-wide, monotonic, non-zero, shared by
  clones), `DeviceHandle::is_lost()` (latched by the device-lost callback) and
  `frust::gpu::device_generation()`. Android and iOS publish their live device to
  `frust::gpu::with_context`, as desktop does.
- `frust::gpu::request_optional_features` / `requested_optional_features` (and
  `frust_render::missing_requested_features`): a process-wide, adapter-conditioned union of optional
  wgpu features honoured by the shells and the headless renderer; a missing feature is left out.
  `app!(Root, gpu_features = { .. }, ..)` (facade `gpu` feature; `@pre_init` on `android_app!` /
  `ios_app!`) requests them before the device is built, and on Android a pre-init device lacking one
  is rebuilt.
- External passes: `ExternalFrame::drain_id()` and `device_generation()` identify the surface drain
  and device a pass records for. `HeadlessRenderer::render_with_passes` and
  `render_draining_registry` render passes offscreen (`EngineOracle` has the same two), with
  `ExternalFrame::frame_index` counting that renderer's own renders from 0 on the explicit path.
  `frust::gpu::headless` re-exports the headless types and golden env-var names so an app can
  golden-test its own pass. `frust_render::ExternalPassDrain` (doc-hidden, shell-facing) is the
  per-engine drain state a custom shell passes to `run_external_passes`.
- Refused frames: `EngineRenderer::prepare` (every plan-stage refusal) and `encode_prepared` /
  `encode_prepared_traced`, `RegionCopyMode::of_usage`, `SurfaceRenderer::engine_refusals()`
  (`EngineRefusalReport { count, first_reason }`) and `frust_gpu::lifecycle::MAX_TRANSIENT_SKIPS`
  (3). The `FRUST_RENDER_INJECT_REFUSAL` knob (`plan:N` / `record:N`) refuses every Nth frame, in
  release builds too.
- `EngineRenderer::set_synthetic_oblique` / `synthetic_oblique` and `set_glyph_run_cache` /
  `glyph_run_cache` forward those switches on the renderer, matching `SceneCompiler`.
  `SceneCompiler::glyph_resident_texels()` and `glyph_texel_budget()` report what the glyph atlas
  charges against its budget.
- Bitmap-strike colour emoji render on the engine: bitmap-first faces (sbix without outlines, CBDT)
  take an engine-side route, drawn by CoreText on iOS and decoded from PNG/dupe/flip records
  elsewhere, each strike charged and refunded its exact atlas slot. Strikes over 512 px are refused;
  faces with outlines draw outlines; BGRA and mask strikes still do not draw.
- Apple's hvgl-only system faces (PingFang) draw from the glyph atlas instead of as outlines, by
  default (`SceneCompiler::set_hvgl_atlas` / `EngineRenderer::set_hvgl_atlas` switch the route,
  `OutlineReason::Hvgl` is the fallback), checked on an iPhone 13 mini (iOS 27.2). `CompiledFrame`
  gains `hvgl_atlas_draws` and `hvgl_outline_fallbacks`, and the `frust-perf enc` line appends the
  route's counts. Faux bold and faux oblique are not applied on this route
  (`text-hvgl-synthesis-not-applied`), and two macOS system faces have no hinting instance, so a
  hinted faux-bold request on them is nearly invisible (`text-hinted-faux-bold-unhintable-face`).
- hvgl faces are verified against CoreText: each variation copy is read back and each requested axis
  classified as applied, contradicted (refusing the instance, `hvgl_variation_mismatches`) or
  unreported (drawing CoreText's copy, `hvgl_variation_unverified()`), and opening a face compares a
  `cmap` sample (`hvgl_bytes_mismatches`). `SceneCompiler::hvgl_outline_hits` /
  `hvgl_outline_misses`, the per-frame `CompiledFrame::hvgl_unavailable_glyphs` and the cumulative
  counter round out the diagnostics. Each kind warns once per open face; off Apple every
  hvgl-classified glyph counts as unavailable.
- Material `zh-Hans` strings and `frust_i18n::Locale::likely_script`.
- The playground gains Timers and guarded write buttons on its Network page, Picker, Browse,
  Originals and Folders panels, Export file, Pick folder and Cancel on its Desktop page, a Photos
  section and a "GPU pass" section.

### Changed

- **Breaking (narrow):** `MainAxisAlignment` gains `Center`, `End`, `SpaceBetween`, `SpaceAround`
  and `SpaceEvenly`, distributing leftover space only on a bounded main axis with no flexible child.
  Migration: an exhaustive `match` over it adds the arms or a wildcard.
- **Breaking (narrow):** `PathStyle` gains `FillEvenOdd` and `StrokeStyled { width, dash, style }`
  (rendered by the engine and the CPU oracle). Migration: an exhaustive `match` over `PathStyle`
  outside frust adds the two arms, or reads through `PathStyle::fill_rule()` / `stroke()` instead of
  matching.
- **Breaking (narrow):** `frust_engine::schedule::PageParity` gains `SpillPool(SpillSlot)` and
  `MAX_LIVE_PAGES` goes from 3 to 5: three `MAX_SPILL_PAGES` slots serve a fan nested inside a fan
  under a held ancestor and every tree whose isolated layers hold at most two isolated children,
  costing up to +128 MiB of intermediates only on frames that use them. Migration: an exhaustive
  `match` needs a wildcard arm or the new `PageParity::is_spill()` / `spill_slot()`
  (`PageParity::spill(n)` builds one, `None` past the limit).
- **Breaking (narrow):** `TextStyle` is now `#[non_exhaustive]` and gains the public fields
  `overflow_wrap`, `features` and `decoration`. Migration: build it with
  `TextStyle::new(size, color)` or `Default` plus the `with_*` builders; struct literals and
  exhaustive destructures no longer compile outside `frust-text`.
- **Breaking (narrow):** `InspectNode` gains the public field `detail`. Migration: a hand-written
  struct literal adds `detail: None`.
- **Breaking (narrow):** tooling and shell-facing types gained members:
  `frust_devtools_protocol::Capability` and `Method` (`AnimationTimeScale`,
  `SetAnimationTimeScale`), `frust_shell_common::RenderCommand` and `RenderEvent` (`TrimMemory`),
  and `frust_engine::CompiledFrame` (five `hvgl_*` fields). Migration: an exhaustive `match` adds
  the arms or a wildcard; a `CompiledFrame` struct literal or pattern adds the fields or `..`.
- **Breaking (narrow):** `frust_shell_android::jni_glue::native_init` gains a required
  `pre_init: impl FnOnce()` parameter between `cache_dir` and `make_app`; it stays a safe function.
  It runs first, inside the panic guard and before the shell adopts the GPU device built at library
  load, and a panic in it makes `nativeInit` return 0. `android_app!` users are unaffected, since
  the macro passes the closure. Migration: a hand-written embedder passes `|| {}`, or a closure that
  runs early setup such as `frust::gpu::request_optional_features(..)`; if the pre-built device
  lacks a requested feature its adapter offers, the shell rebuilds it, a synchronous device build
  at that launch.
- **Behaviour change:** `AnimationController::reverse()` at exactly 0.0 settles `Dismissed` where it
  settled `Completed`. `forward()` always settles `Completed` and `reverse()` always `Dismissed`,
  whatever the start value (it can lie outside 0..=1 after `spring_to`); `animate_to` settles by
  direction of travel.
- **Behaviour change:** `PaintCtx::frame_time()` returns the scaled animation clock (the shell clock
  under `set_animation_time_scale`). Identical at the default scale of 1.0; code timing input should
  read `input_time()`.
- **Behaviour change:** `frust::gpu::with_context` keeps its signature but answers the current
  device, which may change between calls. Do not keep device or queue clones across frames, and
  rebuild device-owned resources when `device_generation()` changes.
- **Behaviour change:** the facade's default features go from none to `complex-scripts` (also on
  `frust-text`), which carries dictionary line and word segmentation at about 3 MB per app
  (`docs/PERFORMANCE_BASELINES.md`). Unspaced Thai, Lao, Khmer and Myanmar text wraps at dictionary
  word boundaries and a Chinese/Japanese dictionary drives CJ word motion. Opt out by adding
  `default-features = false` to the facade dependency, which a scaffolded app declares as
  `frust = { package = "frust-ui", ... }` (or to `frust-text` likewise): unspaced text then
  overflows and CJ word motion falls back to per-character stops. Cargo unifies features, so every
  library in the graph must also leave these defaults off; frust's own plugins do.
- **Behaviour change:** default-sized `Text` and `TextInput` follow the OS text scale on Android and
  iOS; explicit sizes do not. Scaffolded Android manifests gain `fontScale` in
  `android:configChanges`, and an existing app should add it to keep state across a font-size
  change.
- **Behaviour change:** `frust_paths::atomic_write` (also `frust::paths::atomic_write`) uses a
  per-call temp file opened with `create_new`, so concurrent writers and same-stem files no longer
  collide and a pre-placed symlink is never followed, and it returns `Unsupported` on the web
  instead of panicking. `data_dir` and `cache_dir` return `None` for an empty or relative `HOME`,
  `APPDATA` or `LOCALAPPDATA`.
- **Behaviour change:** `frust-i18n` negotiation is script-aware, so `zh-TW`, `zh-HK` and `zh-MO` no
  longer resolve to a `zh-Hans` bundle, and a language-only switch keeps its script.
- Untagged text shapes (`locl`) and line-breaks in the app default locale. ja/zh spans (style
  locale, else the default) use Normal line-break strictness, so small kana and the prolonged sound
  mark may start a line while kinsoku still keeps `。`, `、` and `，` off line starts; an explicit
  `TextStyle` locale always wins.
- The font-cache flush runs at the lifecycle `Hidden` edge instead of on pause or focus loss: iOS in
  `frust_did_enter_background` (no longer at `willResignActive`), Android in `native_on_stop` (no
  longer at `onPause`), and desktop when every window is minimized, occluded or suspended (no longer
  on focus loss), with a flush at exit, once per exit, including menu Quit. Web flushes nothing,
  having no persistent cache.
- `SurfaceRenderer::encode` now does the engine's planning, so a frame the engine refuses is skipped
  before the swapchain is acquired, and `encode_us` carries the plan CPU time `submit_us` used to.
- Glyph admission is sticky: a run whose every glyph is already resident is served over the texel
  budget, only a run that would insert is refused, and LRU eviction drains the excess. On iOS the
  `mobile_large` tier starts at 3 GiB of `hw.memsize` (4 GiB elsewhere), so 4 GB iPhones reach it,
  raising the glyph atlas from 16 to 64 MiB and the retained-page budget from 32 to 64 MiB.
- Faux-bold embolden is computed per side from the size-quantized basis at the route key, the
  lowering and the resident plan, so the amount keyed and the amount drawn agree;
  `FontHandle::with_synthesis` clamps skew to ±30 degrees and embolden to at most 0.5 em.
- The per-frame backdrop cap counts only backdrops whose blur region reaches the frame target, so
  one scrolled or translated clear of the frame (a `ScrollView`'s warm paint margin) no longer
  counts; the up-front count can still over-count inside clipped or retained regions.
- The `.notdef` warning names only the face, the script and the cluster count, never user text, and
  fires once per (face, script).
- The Material and shadcn overlay modals compute snap progress through `Detents`, unchanged for
  finite snap points; their fling-velocity constants now equal `DEFAULT_FLING_VELOCITY`.
- Every reduce-motion collapse (navigator including the interactive edge-swipe settle, switcher,
  `AnimatedOpacity`, `card_switcher`) runs for `MotionExtras::reduced_fade` (120 ms by default; 0
  snaps with no frame request) instead of a fixed 120 ms, and the `network_image` fade-in collapses
  to it under reduce-motion.
- An `ExternalPass` registration's `record` is never run concurrently, even with two live surfaces.
- The Android logger's level follows the `debug.frust.log` system property
  (`adb shell setprop debug.frust.log debug`; the `FRUST_LOG` vocabulary, cleared on reboot) instead
  of being fixed at `Info`; unset it stays `Info` in every build.

### Deprecated

- `frust_text::notdef_glyph_count()` is deprecated in favour of `TextContext::notdef_glyph_count()`.
  It still returns the process-wide total, now counted once per line table when its memo is filled
  rather than once per paint.

### Fixed

- A frame the engine refuses no longer freezes Android/Vulkan apps: a dropped un-presented swapchain
  texture leaks its image on wgpu-hal 30.0.1
  ([gfx-rs/wgpu#5723](https://github.com/gfx-rs/wgpu/issues/5723)), so frust no longer drops an
  acquired texture while its swapchain lives. The main surface presents a backstop frame, a refused
  overlay keeps its texture un-presented so its previous frame stays on screen, and the swapchain
  reconfigures after `MAX_TRANSIENT_SKIPS` consecutive acquire timeouts
  (`engine-scheduler-skip-on-escalation`, `wgpu-vulkan-discard-texture-noop`).
- An interactive edge-swipe pop honours `reduce_motion`: it collapses to `ReducedCrossfade` on its
  first paint, the drag drives the alpha, the release settles on the reduced timing, and a
  `PageTransition::Custom` fn is not called.
- The motion-token conversions behind reduce-motion, navigation transitions and the switcher no
  longer panic paint: each uses `Duration::try_from_secs_f64` and falls back on a negative,
  non-finite or too-large value.
- The shadcn modal drops non-finite snap points, as Material already did, which fixes a possible
  drag panic, and a non-finite settle target snaps to the open detent.
- A second surface no longer keeps a stale external-pass binding after `unregister_external_pass`:
  each surface's drain reconciles against the registry and unbinds in its own engine.
- Font-cache files: stale temp files are swept on both load paths (this process's after 10 minutes,
  another process's after 24 hours), every live copy of a path writes through one writer so an older
  snapshot never overwrites a newer one (file format v7 unchanged), and the first failed flush a
  hook sees logs at warn.
- The web shell's page-lifecycle listeners are owned by a guard that removes them on drop, and the
  hide flush is skipped while the web tier has no persistent font cache.
- DirectWrite resolution honours generic families for a generic-only request: `Monospace` resolves
  to Consolas and `Serif` to Times New Roman, where every generic used to resolve to the Segoe UI
  fallback.
- A `Checkbox` / `Radio` with an empty label is exactly the control size tall (20 px) instead of
  taking the host UI font's line height.
- `frust-i18n`: the language-id cache is bounded (256 entries) and the currency formatter cache is
  bounded (64 entries), both approximate LRU.

### Known issues

- An Android app aborts when an accessibility client is active (TalkBack, or a tool that queries the
  accessibility tree such as `uiautomator dump`) and the window then changes. This predates 0.6.6.
  The fix is an upstream change to `accesskit_android` plus a pin bump, and there is no workaround in
  app code. Fixed after 0.6.6: see 0.6.7.

## 0.6.5 — 2026-11-02

A patch release (the 0.6.x line continues) whose one source-affecting change is the removal of the
public fn `frust_engine::gpu::targets::atlas_page_fits` (the Changed list gives the migration).
Everything else is additive, a fix, or a deprecation.

It adds the paged container `page_view` with `PageController` and `PageSnap` physics, the live-card
switcher pattern `motion::card_switcher` with its Glyph skin plus Glyph `fab` and `page_dots`, the
pinch vocabulary through the facade, and reduce-motion handling in `AnimatedScale` and
`AnimatedOpacity`. The render-side `TierCaps` name is now `EngineCaps`; the old name is a deprecated
alias that is removed in 0.7.

### Added

- frust facade re-exports the pinch vocabulary (`pinch_detector`, `PinchDetectorView`,
  `PinchDetectorWidget`, `PinchRecognizer`, `PINCH_SLOP`) at the crate root, and the scale/contact
  event types (`ScaleEvent`, `ScalePhase`, `PointerId`, `PointerSource`) both at the crate root and
  under `frust::authoring`. The pinch names are not re-exported under `frust::authoring`.
- `frust_glyph::fab`, a Glyph `FloatingActionButton`-shaped action button that fits
  `scaffold(..).fab(..)`. It has `.mini(..)`, `.tooltip(..)` (the accessible name) and `.disabled(..)`
  variants and rests on the new `floating()` elevation token, which sits between elevation levels
  3 and 4; a standalone `card_stage()` token covers the switcher stage.
- `frust_glyph::page_dots`, a page indicator for `page_view` that takes a page count and the
  current index.
- `frust_glyph::card_switcher` with `switcher_bar` and `switcher_chip`, the Glyph skin over the
  live-card switcher pattern, including an Android back affordance (`SwitcherBack`).
- `frust::motion::card_switcher` (`CardSwitcherView`, `peer_card` / `PeerCard`), a live-card
  switcher pattern. The page shrinks to a card by scaling about the stage centre, with hit testing
  following the transformed card, then takes a rounded clip, a shadow and a scrim, and blocks input
  beneath it. A peer strip snaps
  between cards, and an expanding phase returns to the full page. Under
  `theme.motion.reduce_motion` the transitions collapse.
- `frust::PageSnap`, a port of Flutter's `PageScrollPhysics` on the `ScrollPhysics` seam
  (`PageSnap::fraction(..)` / `PageSnap::extent(..)`, chainable with `Bouncing` and the other
  physics).
- `frust::page_view` with `PageView` and `PageController`, a paged container.
- `frust-shell-common`'s `build_tree_update` and `tree_update_from_parts`: the one AccessKit tree
  assembly the desktop, iOS and Android shells share.

### Changed

- **Breaking (narrow):** `frust_engine::gpu::targets::atlas_page_fits` is removed, because
  frust-engine no longer calls it. Migration: compare the page size with the adapter limit
  yourself, `page.0 > 0 && page.1 > 0 && page.0 <= caps.max_texture_dimension_2d && page.1 <=
  caps.max_texture_dimension_2d` (`caps: &frust_gpu::TierCaps`); `max_texture_size(caps)` in the same
  module gives the engine's own bound.

### Deprecated

- `frust_render::TierCaps` is renamed `EngineCaps`. The old name stays as a deprecated type alias
  through 0.6 and is removed in 0.7. Migration: `use frust_render::EngineCaps;`.
  `frust_gpu::TierCaps`, the adapter-probed type, is unchanged.

### Fixed

- `frust::motion::AnimatedScale` and `AnimatedOpacity` now honour `theme.motion.reduce_motion`:
  `AnimatedOpacity` fades over 120 ms linear and `AnimatedScale` snaps to its target on the first
  paint, each overriding any explicit timing, matching the navigator and `PatternSwitcher`.

- `frust-camera`'s barcode decoder no longer drops a QR code whose payload is not UTF-8 (a
  byte-mode code carrying binary data or Latin-1 text): it is reported with the exact bytes in
  `Barcode::raw_bytes` and a lossy `raw_value`. `DetectionPolicy::NoDuplicates` tells such payloads
  apart by their bytes.
- frust-engine: a dashed stroke whose dash count is unbounded (a tiny period over a huge path) now
  compiles in bounded time. Only the stretch near the viewport is dashed, with the phase carried
  across the skipped length. Runs whose device dash period is below half a pixel, or that pass the
  per-element budget of 65,536 periods, are stroked solid. Oversize strokes keep their outline
  within 0.25 px under rotated and anisotropic transforms (#141).
- Android accessibility: the TalkBack focus rectangles now come from the shared AccessKit tree
  assembly, whose root carries the frame density so node bounds are published in physical pixels,
  and the tree is re-published when the density changes (#142).

## 0.6.4 — 2026-10-28

A patch release (the 0.6.x line continues) whose source-affecting changes are three: Android `minSdk`
is 29 (Breaking), `TextStyle` gained the public fields `width`, `variations` and `locale`, and
`DesktopConfig` gained `decorations` and `title_buttons` (the Changed list gives each struct-literal
migration). Everything else is additive or internal.

The text stack is frust's own (a font oracle, a shaping driver over `parley_engine`, frust's line
layout and editor), the app has a Flutter-parity lifecycle and a `frust-connectivity` plugin, desktop
apps can draw their own title bar, `frust-i18n` moves to CLDR 49 with a localized Material strings
bridge, and the wasm32 browser boot no longer panics on a clock read.

### Breaking

- Android `minSdk` is now 29 (Android 10), up from 26, in the embedding, every plugin module, the
  scaffold template and the example apps. An app scaffolded earlier must set `minSdk = 29` in
  `app/build.gradle.kts` (or its manifest) or the manifest merger fails. The text stack needs the
  NDK font API (`AFontMatcher_match`, API 29+) instead of parsing the `fonts.xml` that Android 15
  deprecates.

### Added

- The Flutter-parity app lifecycle: `frust::AppLifecycleState { Detached, Resumed, Inactive, Hidden,
  Paused }`, `frust::AppLifecycleListener` (`on_show`, `on_resume`, `on_hide`, `on_inactive`,
  `on_pause`, `on_restart`, `on_detach`, `on_state_change`, `on_exit_requested`) with the intermediate
  steps generated as in Flutter, `frust::AppExitResponse` and `frust::app_lifecycle()`. The Android
  shell pushes the state from new `onStart`/`onStop`/`onWindowFocusChanged`/`onDestroy` hooks, the iOS
  shell from new `didEnterBackground`/`willEnterForeground` observers (additive C exports
  `frust_did_enter_background` and `frust_will_enter_foreground` in `frust_ffi.h`), and the desktop and
  web shells from their window state. Desktop window close and the macOS and Windows menu Quit ask
  `on_exit_requested` first. The macOS app-menu Quit is now a frust item (`frust.app.quit`) instead of
  AppKit's predefined `terminate:`, and it asks the same way.
- The new `frust-connectivity` plugin crate: `Connectivity::set_listener` and `Connectivity::current`
  report the default network as `ConnectivityEvent::{Available { path, initial }, Lost}`, with
  `NetworkPath`, `NetworkId` and `Transport`. Android uses the default-network callback (its
  `ACCESS_NETWORK_STATE` permission comes from the plugin's manifest), iOS and macOS use
  Network.framework, and other platforms are a no-op. The TUI Add Plugin picker lists `connectivity`.
- `frust-i18n` on CLDR 49: `th`, `th-TH` and `en-TH` keep the Buddhist-era default (pin Gregorian
  per call with `DateTimeOptions { calendar: Some(Calendar::Gregorian), .. }`); JPY renders `JP¥`
  in fr-FR/es-ES, `¥` in en-US and `￥` in ja-JP; Vietnamese hours read `tiếng`. `fmt::bridge::Cache`
  is one bounded LRU shared with the currency formatters; a failed currency-fraction data load warns
  once and `fraction_fallbacks()` counts every fallback to two digits; a test fails naming any baked
  currency whose rounding is not R1; English `km`/`m` at Long width stay short
  (`i18n-long-unit-width-short`).
- Text-hardening phase 4: macOS oracle tests and the system emoji-fallback test check their real
  precondition and print a counted skip instead of returning early; a bundled COLRv1 emoji subset
  exercises emoji fallback on every host. The Linux T400 golden class grows from 33 to 70 pairs
  (`page-material-home`'s escalation row now names the re-measured 183, no margin). Optional
  macOS/Windows text-oracle CI legs and an Android RELR tag guard job run outside `ci-ok`;
  hot-patch Android `.so` links use `--pack-dyn-relocs=relr --use-android-relr-tags`; hygiene
  clean-ups (parley attributions, `mod shape`, native-widgets 29-floor comments, scaffold RELR
  comment). The `-P 26` NDK gate references in the plugin docs are now `-P 29`.
- `frust::texture::request_frame`: a producer that has a new frame owes the shell one frame, so an
  idle `texture_view` stays live without a ticker. `TextureSink::set_waker` (`SinkWaker`) runs
  after every push; the camera and video-player bridges install `request_frame` there while their
  source is registered. The mobile frame gates and the desktop loop take the owed frame
  (`frust_render::texture_bus::{request_frame, take_frame_owed, set_frame_request_hook}`); the web
  shell does not yet (`texture-bus-no-wake-on-push`).
- The iOS C export `frust_overlay_take_released` (additive, declared in `frust_ffi.h`, emitted by
  `ios_app!`): it hands back the overlay layers whose surface has dropped.
- `frust-shell-common::overlay`: the shared `OverlayTable`, `OverlaySwitch`, `FrameRequest`,
  `assemble_overlay_cuts` and `SkewWindow` that the Android, iOS and macOS overlay hosts now use.
- `frust_native_widgets::native_scaffold`: app chrome the host owns — a tab bar, title, leading
  item, actions and an optional bottom toolbar (iOS `UITabBarController`, Android Material 3 bars
  and floating action buttons, frust-drawn bars elsewhere). It brings `ChromeEvent`, `ActionItem`,
  `MenuItem`, `Leading`, `ScrollState`, `ToolbarSpec` and `EdgeFade`, and the builder methods
  `.toolbar`, `.edge_fade`/`.no_edge_fade` and `.resize_to_avoid_keyboard`.
- `frust-native-widgets` Android arms for `native_segmented` (`MaterialButtonToggleGroup`) and
  `show_native_sheet` (`BottomSheetDialog`).
- iOS embedding: `FrustSceneDelegate.makeWindowRootViewController(hosting:)` and
  `frustViewController`, so a host can place the one frust surface inside its own container.
- `frust-i18n` formatting: `fmt::currency_minor` and `fmt::minor_unit_digits` (exact integer
  minor units, FTL `NUMBER(..., minorUnits: "true")`); zoned formatting over `jiff`'s bundled tz
  database (`datetime_in_zone`, `date_in_zone`, `time_in_zone`, `datetime_at_offset`, FTL
  `DATETIME(timeZone: ...)`, and ISO `Z` or `±HH:MM` suffixes on FTL date strings); `fmt::time_range`,
  `time_range_in_zone`, `date_range` and `datetime_range_in_zone`
  (`i18n-interval-hand-rolled`); `fmt::relative_day` and FTL `RELATIVE_DAY`; `fmt::units` and
  `duration_minutes`; `fmt::list`, `language_name` and `language_endonym` with FTL `LIST`;
  `DateTimeOptions` (calendar, hour cycle) with `_with` variants, and `NumberOptions` with compact
  notation plus the FTL `NUMBER` options (`minimumFractionDigits`, `maximumFractionDigits`,
  `notation`, `compactDisplay`, `useGrouping`). The bundled tz database is recorded as
  `i18n-tzdb-bundled-size`.
- `frust-i18n` optional `persistence` feature: restores the user's chosen locale through
  `frust-shared-preferences`.
- `frust-material` `MaterialStrings`: a theme extension carrying every label and accessibility
  string, read by every widget with explicit setter > theme extension > English precedence, with
  new per-widget setters (`close_label`, `dismiss_label`, `remove_label`, `collapse_label`,
  `expand_label`, `NavigationDrawerView::label`, `back_label`, `clear_label`, `search_hint`); the
  date and time pickers default their strings from it. `SnackbarController::enqueue`,
  `clear_queue` and `queue_len` add a FIFO notice queue beside `show`.
- `frust-material-i18n` (`plugins/material-i18n`): a facade-tier bridge crate with localized
  `MaterialStrings` tables for en, th, vi, ja, es, de and fr (CLDR month and weekday names) and
  `provide_localized_strings`, `localized_theme` and `material_strings_for`. The non-English
  tables are machine-drafted (`material-strings-machine-drafted-locales`).
- The registry lists `frust-material-i18n` as its twenty-fourth plugin entry in the Add Plugin picker.
- `examples/playground` (locale switcher) and `examples/material3-demo` (language toggle on the
  theme settings page) demonstrate the localized Material strings.

- App-drawn title bars on desktop: `DesktopConfig::with_decorations` (`Decorations::{Full, None,
  NoTitleBar}`, creation-time only) and `with_title_buttons` (`TitleButtons`, macOS placement of the
  traffic lights under `NoTitleBar`). `frust::{WindowCommand, ResizeEdge, push_window_command}`
  ask the desktop shell to move, resize, maximize, minimize, fullscreen or close the window, and the
  `WindowState` context reports maximized (false while fullscreen), fullscreen, focused and
  minimized. Off desktop the commands do nothing (`desktop-window-commands-off-desktop-noop`). The
  Linux, Windows and macOS gates passed; open: `desktop-windows-menu-bar-undecorated-unverified`.
- `window_drag_region`: wraps a title bar or edge strip and turns a primary press its child ignored
  into a window move (double press toggles maximize) or, with `.resize(edge)`, a resize drag.
- `examples/custom-titlebar` draws a title bar with the window controls; the playground has a
  Window row for minimize, maximize-restore, fullscreen and the live `WindowState` readout.
- `frust new` apps declare a `frust-debug` feature (never passed by frust) so `Cargo.lock` pins
  `frust-hotpatch`, `frust-devtools` and `frust-devtools-protocol`; an existing app can opt in with
  the one line `frust-debug = ["frust/perf-trace", "frust/devtools", "frust/hotpatch"]` in
  `[features]` (its own dependency key if it renamed `frust`).
- `frust-engine`: `SceneCompiler::set_synthetic_oblique`, a runtime switch for faux oblique, off by
  default (an italic request on a face with no italic stays upright). `FontHandle` carries the
  shaped synthesis (embolden em fraction and skew degrees) that `frust-text` sets from the shaped
  face.
- `TextStyle` variation settings and width, `RenderCapabilities` (what the renderer can draw,
  filtering font-fallback candidates), and `TextEditor::has_preedit`.
- The app default locale, the language of untagged text: `frust_text::set_default_locale`,
  `default_locale` and `default_locale_generation`, re-exported as `frust::authoring::text` and
  written by `frust-i18n`'s active locale. Shells re-lay-out on a change; `Text` and `TextInput`
  key their layout caches on its generation.

### Changed

- The `frust-text` stack is frust's own: a font oracle (CoreText, the NDK font matcher, fontconfig,
  DirectWrite, the web backend), a shaping driver over `parley_engine`, frust's line layout with
  native max-lines and ellipsis, and frust's own editor. `TextEditor` no longer sits on parley's
  `PlainEditor`: backspace over an emoji grapheme removes the whole grapheme, and editors honour
  alignment within the wrap width.
- `DesktopConfig` gained two public fields, `decorations` and `title_buttons`. Builder construction
  is unaffected, and the hand-written `Default` behaves as before. Migration: a struct literal adds
  `..DesktopConfig::default()` (or the builders `with_decorations` and `with_title_buttons`).
- `TextStyle` (re-exported through `frust::authoring::text`) gained three public fields: `width:
  f32`, `variations: Vec<([u8; 4], f32)>` and `locale: Option<String>`. Migration: a struct
  literal adds `..TextStyle::default()` (or starts from `TextStyle::new(size, color)` and chains
  `with_width`, `with_variation`, `with_variations` and `with_locale`); an exhaustive destructure
  adds the fields.
- Native ellipsis cuts at grapheme boundaries, and an ellipsized last line refills from the text
  before the cut (a URL that wrapped early no longer ends at `https://…` far short of the bound).
- `TextEditor` floors the selection to a char boundary after a whole-text replacement and drops a
  stale word-selection base; `TextInput` defers a rebuild caused by a locale change while an IME
  composition is active.
- The app template's `.cargo/config.toml` links the Android targets with
  `--pack-dyn-relocs=relr` and `--use-android-relr-tags` (was `=android`). An existing app may copy
  the rows; the Android-private tags let API 28/29 bionic apply the relative relocations.
- The text shaping engine is `parley_engine` 0.12 with `fontique` 0.12 (no system font scan; the
  oracle owns the OS backends), pinned exactly in the root `Cargo.toml`, with ICU4X held on 2.4
  and `icu_experimental` 0.7.0, replacing `parley` 0.11.
- Overlay withdraw never blocks the UI thread on Android, iOS or macOS. All three hosts share one
  overlay table; a layer comes back only after its surface dropped. On iOS `frust_overlay_detach`
  returns at once, so a host keeps a detached view hidden until `frust_overlay_take_released`
  returns its layer (the shipped `FrustViewHost` does); macOS removes a withdrawn view when the
  release arrives.
- Android: the overlay lock is no longer held across the main-surface acquire, and
  `surfaceDestroyed` for an overlay does not wait. An overlay out for a frame is released when that
  frame lands, so one frame may present into a window Android already destroyed; the present fails
  and is logged at debug (`android-overlay-withdraw-after-return`).
- The overlay switch takes the first non-blank source — runtime `FRUST_OVERLAYS`, compile-time
  `FRUST_OVERLAYS`, then the same two for the `FRUST_OVERLAY_SPIKE` alias — so a runtime
  `FRUST_OVERLAY_SPIKE=0` switches off an alias value baked in at compile time.
- iOS overlay views host their `CAMetalLayer` as a sublayer sized on the main thread, and the
  render thread leaves `drawableSize` alone.
- `frust-native-widgets`' Android module depends on Material Components 1.14.0 (`api`), and a
  consuming app needs a Material3-derived theme (`native-chrome-android-material3-theme-required`).
- iOS tab selection under `native_scaffold` is native: a tap selects at once and the bar converges
  to the app's spec after a ~250 ms settle, so apps must confirm in `on_tab_select`.
- `examples/native-widgets-demo` is rewritten as four native-chrome tabs (Home, Controls, Dialogs,
  Lab); the `section/<label>` deep links still work and `tab/<slug>` opens a tab.
- In the TUI, a Debug/Profile desktop session that cannot spawn `cargo run` reports it in the
  session tab instead of a toast.

### Removed

- The `parley` dependency, and the Hiragino Han stopgap for iOS.

### Fixed

- The wasm32 browser boot no longer panics with "time not implemented on this platform":
  `frust-text`, `frust-render`, `frust-engine`, `frust-gpu` and `frust-shell-common` read time
  through `web_time::Instant` (a plain re-export of std, so zero-cost on native). New gates:
  `scripts/ci/wasm-time-check.sh` (a clippy tripwire against std clock reads in the wasm32 browser
  graph) and `scripts/ci/web-smoke.sh` (a headless-Chrome boot of the web gallery; the `ci.yml` job
  `web-smoke`).

- Bold on variable system faces (Android Roboto, macOS SF) and CJK faux bold now render at the
  requested weight: the engine draws glyphs at the face's variation instance and synthesized
  embolden, and the glyph atlas keys by instance. Faux italic on a face with no italic stays
  upright by default.
- macOS overlays follow the window's backing scale: a move between a 2x and a 1x display
  republishes the overlay layers, which stay sharp at each scale.
- `frust-url-launcher`: `UrlLauncherError::NoHandler` reads "no handler for this URL on this
  device" instead of naming only `http`/`https`, since `open_maps_native` returns it for native
  map schemes on desktop.
- iOS Han text draws in PingFang at the requested weight, Japanese kana draw in Hiragino, and
  untagged kanji follow the app locale. `frust-text` logs a warning once per font when visible text
  shapes to `.notdef`, and `frust_text::notdef_glyph_count()` reports the process total.
- The first Debug/Profile or hot build after a frust release no longer fails with `failed to select
  a version for the requirement frust-hotpatch/frust-devtools ...` when the machine's crates.io
  index cache predates the release: the CLI, TUI and MCP server run a cargo-resolve preflight
  (`frust_drive::lock_refresh`) that refreshes those index entries (manifest untouched) and
  otherwise prints the exact remedy.
- Text hardening, phase 2: a `TextInput` IME `Commit` leaves the caret at the end of the committed
  text; the glyph, material, beui, shadcn and native-widgets plugin widgets re-face cached
  `TextLayout`s on a runtime locale switch (generation-stamped, explicit-locale styles exempt);
  faces registered through `register_fonts` carry a PostScript name and hidden flag, and the `hvgl`
  route refuses a face whose bytes disagree with the CoreText face (`bytes_mismatches`); the font
  oracle pins one Han preference per resolve, stamps the Linux cache with the process locale,
  counts and reaps failed or stale cache writes and loads the persisted copy once per process
  (debug builds of an unconfigured context honour `FRUST_TEXT_FONT_CACHE`, `off` or an absolute
  directory); the shells flush the font cache on background transitions (`frust-shell-common::locale_default`).
  Retires the `text-runtime-locale-switch-plugin-layouts` and `text-registered-hvgl-face-skipped`
  limitations.

## 0.6.3 — 2026-10-20

A patch release (the 0.6.x line continues) that carries source changes for code that matches
exhaustively on `InputEvent`, `OverlayEventKind` or `NamedKey`, builds `OverlayEntry`/`OverlayHit`
literals, or compares `DesktopConfig` with `Eq` (the Changed list marks them); `NamedKey` is
`#[non_exhaustive]` from this release, so its one wildcard arm is the last such change it asks for.

The engine's per-frame and startup work shrank: per-frame uploads go through a reused staging ring,
glyph replay stops re-rasterising slowly moving text, the render thread keeps the UI thread's
priority, Android's per-frame polls collapse into one JNI crossing, and the first frame no longer
waits for the whole pipeline warm-up or for shader modules it does not draw. Desktop apps gain
keyboard shortcuts with a per-paint registry and a command-palette-ready hint list, Tab traversal
with a keyboard-only focus ring, function keys, native file dialogs (`frust-file-dialogs`), window
size limits and opt-in window-state persistence, and an opt-in baseline scrollbar. Measured rows,
misses included, are in docs/PERFORMANCE_BASELINES.md and benchmarks/RESULTS.md.

### Performance

- Engine uploads and glyph replay. The engine's per-frame uploads (coverage, encoded paints,
  instances, viewport and page uniforms) are written into a reused, mapped staging ring and copied
  inside the frame's own encoder instead of one queue write each (`frust_gpu::staging`;
  `FRUST_ENGINE_NO_STAGING_RING=1` or `EngineRenderer::set_staging_ring(false)` restores queue
  writes). Bind groups naming a pooled or retained page are kept across frames. The resident
  glyph-run cache now keeps every subpixel sibling of the glyphs on screen, so slowly moving text
  stops re-rasterising. Inline-path protocol against 0.6.2, S1: `upload_us` Pixel 4a 571 to 216,
  OnePlus 9 358 to 121; `replay_us` 1283 to 0.3 and 1184 to 0.3; enc total 4523 to 2797 and 4103 to
  3350. The `frust-perf enc` line appends `staged_bytes`, `staging_busy`, `staging_too_large`,
  `staging_buffers` and `bind_groups`.
- Thread scheduling and Android polls. The mobile render thread joins a frame thread class that
  keeps the UI thread's inherited priority instead of Android's fixed nice -4, and blocking-pool
  threads drop to a background class (ten steps below the UI thread on Android and Linux,
  `QOS_CLASS_UTILITY` on Apple) on their first job (`frust_reactive::thread_policy`;
  `FRUST_NO_THREAD_TUNING=1` restores the old shape). Kotlin's per-frame polls are gated by one
  `nativeFrameSync` crossing (`FRUST_NO_FRAME_SYNC=1` polls everything): per-frame JNI cost on an
  idle page 166 to 36 us (Pixel 4a) and 140 to 30 us (OnePlus 9); S1, S4 and S5 frame times
  unchanged within noise. An Android performance-hint (ADPF) session over the UI and render threads
  is available with `FRUST_ADPF=1`, default off: it measured no better as a default
  (`android-adpf-opt-in-measured` in docs/LIMITATIONS.md).
- First frame and pipeline cache. The warm-up list opens with the programs a first frame draws and
  ends with the surface layer composite, and the first frame after each surface install takes only
  what it needs from it (`FRUST_FIRST_FRAME_WARM_UP=steal`, the default; `await` and `finish` are
  diagnostics). Android's split render thread persists the pipeline cache once the warm-up is done
  and again on surface destroy. Split path, warm launches: `first_encode_done` to
  `first_frame_presented` median Pixel 4a 194 to 24 ms (pipeline wait 183.5 to 12.5), OnePlus 9 74
  to 11 ms (66 to 3); the persisted blob grows from 328 B (0 pipelines) to 117,143 B (18) and from
  314 B to 116,758 B; S1 steady state unchanged. Method and every row:
  [docs/PERFORMANCE_BASELINES.md](docs/PERFORMANCE_BASELINES.md) § Engine close-out per device.
- Device open. The engine's shader modules are registered at install and created on first use, the
  first frame's four side by side on a short-lived pool, instead of all twelve at install: device
  open (`adapter_ready`) is back to September's figures on the three phones measured, OnePlus 9 111
  to 32 ms, Pixel 5 189 to 40, iPhone SE 82 to 12; `first_frame_presented` 124 to 67 and 214 to 108
  ms on Android (the iPhone's first frame follows the system-font join). On Android the first frame
  now waits for part of the creation (OnePlus 9 11 to 32 ms, Pixel 5 14 to 54 after encode);
  `android-first-frame-carries-shader-module-creation` in docs/LIMITATIONS.md.

### Changed

- `frust-core` internals. `app.rs` and `event.rs` are now the `app/` and `event/` directory modules,
  with no public path changed; `RenderRoot::event` is decomposed into named steps; the crate's
  comments are cut to the contracts they state (at most 25 % of any region); and the
  `comment_density_budget` test in `frust-ui` keeps them there.
- Desktop window sizing. `DesktopConfig` derives `PartialEq` but no longer `Eq` (its new size
  fields are `f64`-backed). An unset or invalid `FRUST_WINDOW_SIZE` now leaves the size to the saved
  window state, then `DesktopConfig::initial_size`, then 800×600; a set `FRUST_WINDOW_MAXIMIZED`
  other than `1`/`true` un-maximizes a saved maximized window. The one-time window log line prints
  `unset` for an unset knob.
- Keyboard input (breaking for exhaustive matches). `InputEvent::Shortcut` and
  `OverlayEventKind::{Shortcut, Key}` are new variants, so a downstream exhaustive `match` on either
  enum needs an arm; `NamedKey` is now `#[non_exhaustive]` (and gains `F1`–`F24`, under Added), so
  an exhaustive `match` on it needs a wildcard arm once — a variant added later no longer breaks it;
  `OverlayEntry` and `OverlayHit` gained a `keys` field, so a struct literal needs
  it (`OverlayKeys::Pass` keeps the old behaviour). The new `Widget::is_focusable` and
  `Widget::visit_focus_children` are defaulted. `TextInput` now declines a chord it does not decode
  instead of consuming it, so app shortcuts reach the registry while a field has focus; it still
  decodes Ctrl/Meta+C/X/V/A and the legacy Insert/Delete chords.
- Shortcut matching and hints. A symbol chord (a character key that is neither alphanumeric nor
  whitespace, such as `?` or `+`) ignores Shift: `Chord::new` clears it, `Chord::matches` ignores
  it, and `"Shift+?"` parses as `"?"`; letters, digits, Space and named keys still compare exactly.
  Shortcut hints are per root: `RenderRoot` owns the previous paint's snapshot and seeds its build
  and paint contexts, a component's inner build included; the thread-local `LAST_HINTS` is gone, and
  a context no root seeded reads empty.
- Focus behaviour. The baseline `Button`, `Checkbox`, `Radio` and `Slider` take focus on a primary
  mouse press (pointer-sourced, so `KeyboardOnly` paints no ring) and the next Tab continues from
  there; a touch tap activates without claiming focus (an unclaimed Down still blurs a plain
  sibling field; a dialog or sheet re-claiming focus on its chrome keeps it). A focused
  `TextInput`'s bare Escape blurs it and is declined, so a modal around it closes on the first
  Escape — an app chord bound to a bare Escape now fires on the press that leaves a field. A paint
  that registers an `OverlayKeys::Modal` surface ends a main-tree focus session (nothing restores it
  on close; a light-dismiss menu does not end it). `OverlaySlot` visits its floated pod for Tab traversal, so a non-modal
  pod's stops follow its owner's. Every shadcn control uses `KeyEvent::is_activation`, so none
  activates on an auto-repeat or a modified Space/Enter any more.
- The baseline scrollbar paces slow fades: a fade whose per-frame step is under one 8-bit opacity
  level holds until the next visible level instead of asking for every frame.
- Desktop window state. A run with a valid `FRUST_WINDOW_SIZE` or any `FRUST_WINDOW_MAXIMIZED` set
  reads and applies the saved state but never writes it (a one-time `window persist=` log line says
  which). The un-maximized geometry is seeded from the creation geometry and tracked on every
  un-maximized change, so a window maximized before its first save keeps its normal size;
  fullscreen saves nothing and is never restored; the first failed write per process warns, later
  ones log at debug.
- `frust-file-dialogs`: the desktop and fallback backends are separate modules behind one desktop
  predicate (no API change); its docs add threading and zenity `|` multi-select notes, and the
  `rfd` cost is recorded in docs/PERFORMANCE_BASELINES.md (+262,632 B stripped, +58.2 s clean
  release build on the reference box; desktop only).

### Added

- `frust_gpu::staging` (`StagingRing`, `StagingFrame`, `StagingStats`) and
  `PipelineCache::{warm_up_done, wait_warm_up}`; `EngineRenderer::{set_staging_ring, staging_ring,
  last_frame_staged_bytes, staging_stats, bind_groups_created, warm_up_done, wait_warm_up}`;
  `SurfaceRenderer::{pipeline_warm_up_done, compiled_pipelines}`.
- `frust_reactive::thread_policy` (`ThreadClass`, `set_current_thread_class`,
  `runtime_policy_summary`, `thread_tuning_enabled`); `frust-reactive` now depends on `libc`.
- Android: the additive `nativeFrameSync` and `nativePerfTrace` JNI exports, and a `frust-perf jni`
  line per 120 frames on a `perf-trace` build.
- Startup sub-step stamps on the `frust-perf startup` line, printed after `adapter_ready` as
  durations in ms: `engine_surface_ms` (with `device_create_ms`, a part of it, on its own),
  `cache_seed_ms`, `caps_probe_ms`, `shader_modules_ms`, `warm_up_start_ms`, `engine_rest_ms` and
  `install_rest_ms` split the renderer's first install, `font_system_ms` and `font_app_sync_ms`
  split `TextContext::new`, and iOS adds `render_thread_start_ms` (the `perf` module of
  `frust-shell-common` documents each). Behind them: `EngineRenderer::construction_timings`
  (`ConstructionTimings`), `SurfaceRenderer::take_install_timings` (`InstallTimings`) and
  `TextContext::new_with_timings`. Measurement only; no behaviour or order of work changed.
- `frust-file-dialogs` (`plugins/file-dialogs`): native open, open-multiple and save-as dialogs on
  Linux (xdg-desktop-portal, `zenity` fallback), macOS and Windows through `rfd` 0.17; blocking
  calls meant for `frust::spawn_blocking`; Android, iOS and web report `Unsupported`. Listed in the
  Add Plugin picker as the registry's twenty-second plugin.
- `DesktopConfig::{with_initial_size, with_min_size, with_max_size, with_persist_window_state}`:
  initial and min/max window sizes, and opt-in persistence of window size, position and maximized
  state under the data directory, fitted to the connected monitors on restore (see
  docs/SHELLS_DEVELOPMENT.md § Desktop window geometry).
- An opt-in baseline scrollbar: `ScrollView::scrollbar` and `ListView::scrollbar` take a
  `ScrollbarStyle` (`ScrollbarShow::{Never, WhileScrolling, Hover, Always}`), re-exported from the
  facade; an overlay bar with hover widening, an idle fade, thumb drag and track paging.
- Keyboard shortcuts: `Chord` (`Chord::parse("Mod+K")`, `Mod` is Command on macOS/iOS and Ctrl
  elsewhere; `Chord::display`), `ShortcutDecl`/`ShortcutId`/`ShortcutScope`/`ShortcutHint`, and a
  per-paint registry declared through `PaintCtx::register_shortcut`; a key the focus path declines
  is matched topmost-overlay, then `Local`, then `AppGlobal`. App code binds chords with the
  `shortcuts(child).on(..)`/`.global(..)`/`.bind(..)` wrapper (`ShortcutsView`), and
  `RenderRoot::shortcut_hints`, `BuildCtx::shortcut_hints` and `PaintCtx::shortcut_hints` list the
  previous frame's declarations for a palette.
- Modal key scoping and declined-key forwarding: `OverlayKeys::{Pass, Modal}` on a floated surface
  (`OverlaySlot::set_keys`/`take_escape`, `OverlayPortalView::keys`/`on_escape`) masks main-tree
  shortcuts and takes a declined Escape; `EventCtx::forward_declined_keys_to` and
  `consume_overlay_key` hand an editable's declined keys to its owner's floated pod.
- Tab / Shift+Tab focus traversal at the root over `Widget::is_focusable` stops, confined to an open
  modal surface, and `FocusRingPolicy::{Never, KeyboardOnly, Always}` with
  `RenderRoot::set_focus_ring_policy` and `PaintCtx::is_focused_for_ring` for a keyboard-only focus
  ring. The baseline `Button`, `Checkbox`, `Radio`, `Slider` and `TextInput` are Tab stops; the
  first three activate on Space/Enter and `Slider` steps on the arrow keys and jumps on Home/End.
  shadcn's button draws its focus ring for keyboard focus only.
- Function keys: `NamedKey::F1`–`F24` (new variants; `NamedKey` is `#[non_exhaustive]` from this
  release, so a downstream exhaustive `match` needs a wildcard arm once — see Changed) with
  `NamedKey::function_number`/`NamedKey::function`; `Chord::parse`
  accepts `F1`–`F24` and `Chord::display` labels them (`F2`, `⌘F2`). The desktop and web shells
  deliver them; `F25` and up are still dropped, and `ChordParseError::UnsupportedKey` is no longer
  produced.
- `KeyEvent::is_activation` (a bare, non-repeat Space or Enter), and
  `RenderRoot::set_tab_traversal`/`tab_traversal`: off, a declined bare Tab or Shift+Tab stays
  unhandled for the host's own tab order.
- Facade: `Chord`, `FocusRingPolicy`, `OverlayKeys`, `ShortcutHint`, `ShortcutScope`, `shortcuts`
  and `ShortcutsView` at the top level, and the full shortcut vocabulary under `frust::authoring`.
- The playground's Shortcuts section: a Mod+K (or `?`) command palette listing the live hints, a
  Mod+B pane, an F2 chord, 1/2/3 tab chords, a row of focusable controls, a readout naming each
  key's consumer, and a precedence-matrix test suite.

### Fixed

- A desktop wheel over a nested `ListView` or `ScrollView` reaches the innermost scroll surface
  under the pointer instead of scrolling the enclosing page: every scroll surface now offers the
  unmodified `Scroll` to its content first (`ScrollSurface::route_wheel`), a notch with no travel on
  the surface's axis or at its pushed edge answers `Ignored` and passes outward, and `ScrollView`,
  `ListView` and the sliver viewport share that entry (docs/WIDGETS_ARCHITECTURE.md § scrolling).
- Tab traversal keeps focus when no grant lands: the session, `focus_epoch` and the keyboard-focus
  flag stay untouched and Tab is reported unhandled. A focusable root widget is now a stop.
- The keyboard-focus flag behind `FocusRingPolicy::KeyboardOnly` clears on any claim honoured
  outside traversal and on any session release, not only on a pointer press.
- A hidden child no longer answers shortcuts: `AnimatedOpacity` settled at opacity 0 forwards no
  `Shortcut` or `Key` (the navigator, `IndexedStack`, pattern switcher, `Stack` and `Either` were
  checked and already forwarded only to what they paint).
- A pointer press that moves focus from a text field to a control publishing no IME state clears
  the IME surface at once, so the soft keyboard goes down when a button is tapped.

## 0.6.2 — 2026-10-16

A patch release (the 0.6.x line continues) that carries source changes for code that implements
`PaintScene`, builds or matches `frust_scene::Command`, or constructs `frust-gpu` pipeline descriptors
directly (the Changed list marks them), and two behaviour changes every widget author should read:
layout skipping is on by default and `pattern_switcher` tears its outgoing child down at the switch.

The render model gained the pieces a mobile-first framework needs to keep frames cheap and to mix
native content with its own paint. Layout now skips pods whose constraints are unchanged and can
audit itself (`FRUST_LAYOUT_AUDIT`); slivers (`custom_scroll_view`, `sliver_list`,
`sliver_persistent_header`) give scrolling a lazy, composable shape; retained layers
(`repaint_boundary`, `AnimatedOpacity::cached`) keep rasterized pages across frames, with path
clips and backdrop blur as engine primitives. Partial repaint was measured and rejected, and was
removed. Platform views can sit between scene slots through an overlay host on Android, iOS and
macOS (`FRUST_OVERLAYS`, default off), and video and camera frames can enter the scene as textures
through `frust::texture` and `texture_view`, with zero-copy import on Apple and, behind
`FRUST_ANDROID_HWBUFFER_IMPORT` (default off), on Android. Every device leg has run: iPhone SE, iOS
Simulator and macOS for the Apple half, a OnePlus 9 for the Android overlays, the hardware-buffer import and the
Phase 3 retained-layer numbers. Gates passed: workspace tests, clippy, the five engine golden arms byte-unchanged, and both
Android app Kotlin compiles. How the model maps onto Flutter's is in
[docs/learning/17-render-model-vs-flutter.md](docs/learning/17-render-model-vs-flutter.md); the
limits are in [docs/LIMITATIONS.md](docs/LIMITATIONS.md).

### Added

- Backdrop blur: `frust_scene::Command::BackdropBlur`, `SceneBuilder::backdrop_blur` and
  `PaintScene::backdrop_blur(origin, size, radius)` (a no-op by default) blur whatever is already
  painted beneath a rectangle, masked by any open clip. The engine cuts the frame there, copies the
  region into a page, blurs it and draws the panel from it; at most four per frame
  (`EngineError::TooManyBackdrops`), none inside a translucent layer, never retained. A swapchain
  frame carrying one renders via an intermediate plus one present copy (`CopyPresentPass`).
- Path clips: `frust_scene::Command::PushClipPath`, `SceneBuilder::push_clip_path` and
  `PaintScene::push_clip_path(origin, path)` clip to an arbitrary outline (nonzero winding), popped
  by the shared `pop_clip`. The engine lowers it to a coverage mask, never a layer page, so a
  retained body under one paints inline; a recorder without its own override clips to the path's
  bounding box.
- Retained layers. `repaint_boundary(child)` (with `.alpha(f32)`) and `AnimatedOpacity::cached(bool)`
  keep a subtree's rasterized page across frames and composite it while nothing under it changes;
  navigator pages and `pattern_switcher` children carry a boundary, so transitions composite
  retained pages while a page at rest paints plain. The engine owns the pages in a budgeted LRU store
  outside the intermediate pool (`FRUST_ENGINE_RETAINED_BUDGET_MB=<n>` overrides the tier budget); a
  page it cannot serve refuses the frame and the shell repaints without pages. Kill switches:
  `FRUST_NO_RETAINED_LAYERS` (widgets) and `FRUST_ENGINE_NO_LAYERS` (engine, now consulted).
  A page is drawn only when the published ledger covers the paint serial it was recorded under;
  re-recording a key whose new recording does not reach its page (refused, nested or unrendered)
  evicts the old page; a hover-link change or focus-epoch advance re-records every boundary once.
  `PaintScene::current_transform()` (default `None`) reports the transform a command would record
  under. Limits are in docs/LIMITATIONS.md (`retained-pages-budget-refusals`).
- Per-paint-class strip programs: `strip.wgsl` is specialised per `PaintClass` (solid + coverage,
  gradient, image, image-filtered, blurred-rect, layer-composite, and the whole Uber program), the
  variants created lazily against one explicit strip pipeline layout. `FRUST_ENGINE_UBER_PROGRAM=1`
  draws every run with Uber again; `FRUST_ENGINE_RUN_SPLIT_MIN=<n>` (default 16) sets the shortest
  run worth a pipeline switch. `EngineRenderer::set_uber_program` / `set_run_split_min` are the
  programmatic counterparts.
- One-pass surface opening: the clear, the opaque strips and the first drawing surface round record
  as a single render pass. `FRUST_ENGINE_NO_PASS_MERGE=1` records them apart again;
  `EngineRenderer::set_pass_merge` is its counterpart and `last_frame_passes` lists a frame's
  `FramePass`es.
- Atlas tier rule: an adapter-family name table places a mobile GPU on the mobile budget whatever
  its capability flags say, and a mobile family with at least 4 GiB of `MemTotal` (Linux/Android)
  earns the new `mobile_large` tier, 2048x2048x4 (1024x1024x16 when the wide shape is refused).
  The tier log line gains `rule=` and `memory_mib=`. An eviction clear that a pending upload
  covers exactly is no longer issued.
- Hardware image sampler program family, on by default: bilinear atlas images are read with one
  filtered fetch instead of four `textureLoad` taps. `FRUST_ENGINE_IMAGE_SAMPLER=0` selects the
  manual family; `EngineRenderer::with_image_sampler` chooses per renderer.
- `frust-gpu`: `RenderPipelineDesc` gains an optional explicit `layout`, the sixth field of the
  pipeline key.
- `EventCtx::request_layout` / `needs_layout`, `ChildPod` layout-skip state,
  `RenderRoot::{set_layout_skip, layout_skip}` and `WidgetTree::inspect_layout_dirty`.
- Layout-audit mode: `RenderRoot::set_layout_audit` or `FRUST_LAYOUT_AUDIT` (any value but `0`)
  compares each skipped pass with a forced one and logs `layout-audit:` warnings;
  `layout_audit_mismatches()` counts them. Shells log `layout skip=.. audit=..` at startup.
- `frust-network-image` (`plugins/network-image`): a `network_image(url)` view with placeholder,
  error and fade-in slots, an `ImageFetcher` seam (default `ReqwestFetcher`: rustls on the ring
  provider with bundled `webpki-roots`), a byte-budgeted memory cache, an LRU disk cache under the
  app cache directory, single-flight fetches, and an opt-in `webp` feature. Install with
  `NetworkImages::install()` in the `app!` setup block. Its Android compile gate needs
  `cargo ndk` (ring compiles C).
- `frust-network-image`: `DecodeLimits::max_alloc_bytes` is now the budget for the header-predictable
  decode-and-fit working set (resize working set and a progressive JPEG's coefficient store,
  counted from its header, included; default 512 MiB); over-budget images fail with
  `DecodeError::OverBudget`.
- The TUI's Add Plugin dialog (`a` from either screen) offers the new plugin; the registry's 0.6.2
  count is twenty-one, reached with the `share` and `qr` entries below.
- The playground's Images section: six `network_image` views, a local-fixtures loopback toggle, a
  cache stats row and a Clear caches button.
- `IndexedStack` / `indexed_stack` in `frust-widgets`, re-exported by the facade: it keeps every
  child mounted, and only the selected child is painted, routed input and reachable for back, so
  per-tab navigator stacks route Android back to the selected tab.
- `frust::BackFallback` and `frust::back_fallback(&fallback, child)`: a non-navigator back
  registrant ranked after every navigator (for example back-to-home-tab at a tab root). It is live
  while its wrapper is mounted.
- The playground's Tabs section: per-tab navigators under an `IndexedStack` with a home-tab
  `back_fallback`, a device-gate surface for Android back routing.
- `frust-share` (`plugins/share`): `Share::text` / `text_anchored` / `url` open the Android chooser or
  the iOS activity sheet (an iPad popover anchored to a `ShareAnchor` rect, or centred); desktop
  copies to the clipboard through `frust-clipboard` (`ShareOutcome::CopiedToClipboard`). Device
  gates have not run yet.
- `frust-qr` (`plugins/qr`): a `qr_code(payload)` view painted on a canvas with `.ecc`,
  `.quiet_zone`, `.colors`, `.size` and `.semantic_label`, plus `encode` / `QrMatrix`. The TUI's
  Add Plugin dialog (`a` from either screen) offers `share` and `qr` (the registry now has
  twenty-one entries).
- `frust-url-launcher` Maps helpers: `Maps::directions` / `directions_to` / `show` (Apple Maps on
  iOS/macOS, Google Maps elsewhere) and `UrlLauncher::open_maps_native` for `geo:` / `maps:` /
  `comgooglemaps:` / `google.navigation:` URIs (`NoHandler` on desktop).
- `frust-secure-storage`: a debug-only, desktop-only plaintext `insecure_file` fallback for hosts
  without a Secret Service, selected by `StoreOptions::with_insecure_file_fallback()` or
  `FRUST_SECURE_STORAGE_INSECURE_FILE=1`; release builds refuse it.
- The playground's URL page gains Share, QR and Maps groups.
- Sliver scrolling: `custom_scroll_view` (`CustomScrollView`, `.axis(ScrollAxis)`, `.cache_extent`,
  `.controller`) composes slivers under a viewport with a cache window and correction-based anchoring,
  with `sliver_box`, `sliver_padding`, `sliver_fill_remaining`, `sliver_fixed_extent_list` / `_keyed`,
  `sliver_list`, `sliver_grid` / `_keyed` (`SliverGridDelegate`), `sliver_persistent_header`
  (pinned and floating) and `keep_alive` / `KeepAliveHandle`. Transparent wrappers (`Either`,
  `EitherOf3..8`, `hero`, `shield`, `auto_scroll_zone`, `GestureDetector`) forward slivers.
- The `SliverWidget` seam in `frust-core`: `Widget::as_sliver`, `ChildPod::layout_sliver_child`,
  `SliverConstraints` / `SliverGeometry`, re-exported by `frust::authoring` with `ScrollAxis`
  (also flat in the facade).
- Material `sliver_app_bar` works as a sliver inside a `custom_scroll_view` (pinned by default,
  `.floating(bool)` opt-in); a set `collapse` / `scroll_offset` prop keeps the box form. The
  playground gains a Slivers page.
- `ScrollSurfaceCore` and the `ScrollSurface` trait: one shared scroll core under `ScrollView`,
  `ListView` and the viewport.
- Native-view z-order and overlays: `Command::is_drawing`, `PlatformViewFrame::command_index`,
  `ViewCommand::Update.z_index` and the `ViewCommand::{Overlay, DisposeOverlay}` commands, emitted
  by `PlatformViewState::ingest_scene(frames, shields, commands, viewport)` (plain `ingest` never
  emits overlays). Z-shields are now input-only.
- Segmented rendering: `frust_render::overlay::OverlaySurface` and `SurfaceRenderer::encode_segmented`,
  `submit_segmented` and `submit_segmented_deferred` draw one compiled frame as a main segment plus
  one segment per cut with a single submit.
- Android overlay host behind `FRUST_OVERLAYS` (default off; frust paint above a native view on an
  opaque surface; `media` selects the `setZOrderMediaOverlay` arm). Two additive JSON ops,
  `overlay` and `disposeOverlay`, and a debuggable-build intent extra `dev.frust.translucentSurface`
  to force the surface mode for one launch. The native-widgets demo gains a `sandwich` page.
  Interleaved content covers later slots (`android-overlays-cover-later-slots`).
- Texture bus: `frust::texture` (`register_texture_source`, `NativeImporter`), the leaf
  `frust_plugin::texture::TextureSink` mailbox and the `texture_view` widget put plugin-produced
  frames in the scene as ordinary paint.
- Android hardware-buffer import behind `FRUST_ANDROID_HWBUFFER_IMPORT` (or
  `debug.frust.hwbuffer_import`; default off): `frust_gpu::import::android::import_hardware_buffer`
  and `frust_render::native_import::install`.
- `frust-video-player`: `VideoOutput::Texture` with `video_texture_view`, `texture_sink` and
  `texture_output`. `frust-camera`: `CameraSession::preview_texture` and `preview_texture_output`,
  and a default-on `frust-api` feature. Both keep the native view as the default; the playground
  gains Texture toggles.
- Apple overlay hosts behind `FRUST_OVERLAYS` (default off): iOS `FrustOverlayView` per cut (Mode A
  only; additive `frust_overlay_mode`/`frust_overlay_attach`/`frust_overlay_detach` exports) and
  macOS `FrustOverlaySurfaceView`, presenting main then overlays from one segmented submit. Each
  overlay sits directly above its own slot, so interleaved content stays under a later native
  control. Limits: `apple-overlay-limits`.
- Apple zero-copy import: `frust_gpu::import::apple::MetalImporter` wraps a 32BGRA IOSurface-backed
  `CVPixelBuffer` as a texture (NV12 stays on the CPU path), installed by
  `frust_render::native_import::install` on iOS and macOS.
- Apple texture producers: `VideoOutput::Texture` (an `AVPlayerItemVideoOutput`) and the camera's
  `preview_texture` (a second 32BGRA data output) hand frames on zero-copy when the importer is
  installed.

### Changed

- Android video/camera texture output logs the path frames take (AHardwareBuffer zero-copy or CPU
  copy) once per session at Info.
- `NativeHandle` is move-only (no `Clone`/`Copy`) and `FramePayload`/`SourcePayload` are no longer
  `Clone`, so a handle cannot be copied. `TextureFrame` and `SourceFrame` keep their payload and
  release callback private (`new`, `payload()`, `meta()`, `has_release()`), so outside `unsafe` a
  handle cannot leave the frame that carries its release; the `unsafe` `into_parts`
  (`FrameMeta`/`SourceMeta`) makes its caller run the returned callback exactly once. Release
  callbacks run under `catch_unwind` in panic=unwind builds (dev and test); the shipped release
  profile sets `panic = "abort"`, where a panicking callback aborts and callbacks must not panic.
- `NativeHandle` (in `frust-render` and `frust-plugin`) keeps its fields private: build one
  through the unsafe `NativeHandle::new(kind, ptr)` and read it with `kind()`/`ptr()`. Texture
  frames run their release callback on drop, so it runs exactly once on every path.
- BREAKING: `frust_scene::Command::PushSnapshot` / `PopSnapshot` are replaced by `PushRetained
  { key, rect, alpha, scale, transform }` / `PopRetained`, plus the new `Command::DrawRetained`;
  `PaintScene::push_snapshot` / `pop_snapshot` are removed in favour of `push_retained` /
  `pop_retained` / `draw_retained` (rename the calls). A renderer that does not retain paints a
  `PushRetained` body inline exactly as the old snapshot bracket did and is never sent
  `DrawRetained`; a renderer that publishes a ledger must serve every key it lists or refuse the
  frame. `PaintCtx::retained_available` takes a fourth `recorded_serial` parameter.
- `PaintOutcome::paint_serial` reports the monotonic serial `RenderRoot::paint` minted for the pass.
- Host paint cost with retained layers on versus off (release, i5-12600 Linux, 300 frames, mean
  us; `relayout_cost_bench`): cached opacity 0.11 vs 49.00, navigator push/pop 32.63 vs 111.52,
  navigator page at rest 48.53 vs 48.54. Device legs (Pixel 5, iPhone SE) are owed. A backdrop
  frame on the direct present arm pays one present copy, about 0.239 ms at 1080x2400 and 0.189 ms
  at 1920x1080 (T400).
- Measured `gpu_main` p50 on the S1 scene, before and after the FAST Phase 1 engine work: Pixel 4a
  32.70 to 12.75 ms, Pixel 4 11.15 to 8.12 ms. Method and the other scenes are in
  [docs/PERFORMANCE_BASELINES.md](docs/PERFORMANCE_BASELINES.md) § Engine close-out per device.
- Layout is skipped per pod by default: a pod laid out before returns its recorded size unless it
  is dirty, its constraints, the window insets or the root layout epoch changed (theme, insets,
  window size, a dirty floated overlay). Widgets must signal layout-affecting changes through
  `LAYOUT` from rebuild, paint `request_layout`/`request_frame`, or a consumed event. Unoptimized
  bench (`relayout_cost_bench`), skip off to on, mean layout us: static tree 76.3 to 0.52,
  scroll-only 75.2 to 1.46, one changed leaf 160.1 to 93.6 (one-leaf vs no-change ratio 2.10x to
  179.9x); paint unchanged. Set `FRUST_NO_LAYOUT_SKIP` to opt out.
- `ScrollView`'s rebuild reports `LAYOUT` while a `ScrollController` command is queued, as
  `ListView` already did.
- `pattern_switcher` tears its outgoing child down when the switch starts, not when the exit
  animation ends; the outgoing child still paints its exit. A child that owns resources (a native
  widget, a subscription, a timer) releases them at the switch.
- `NavigatorController::back_interest()` is false for a navigator that is not mounted.
- A back press that no registrant claims at delivery is dropped instead of being handed to the
  navigator whose wire consumed it.
- Codemod: the accumulator `// erasure: keep` marker now also covers an untyped `let`, one seeded
  with a direct (unwrapped) `any(..)` element (`let mut body = vec![any(..)]`) or started as
  exactly `Vec::new()`, `Vec::with_capacity(..)` or `vec![]` and later pushed or inserted a direct
  `any(..)` in the same fn, so idiomatic accumulators no longer need a `: Vec<AnyView<_>>`
  annotation for rule U.
- The Android overlay spike's JNI symbols and single-overlay path are removed; the overlay host
  uses `nativeOverlayMode`, `nativeOverlaySurfaceChanged` and `nativeOverlaySurfaceDestroyed`.

### Fixed

- Android overlay host: a new, resized or withdrawn overlay surface requests a frame, so an idle app
  no longer keeps frust content under a native view until an unrelated repaint.
- Overlay cuts: content the overlay engine cannot draw (retained pages, external-texture frames,
  backdrop blurs) stays on the main surface under the native view instead of vanishing; plain
  hosting emits no rank-only updates; a cut no longer swallows a slot's hole-punch.
- `frust-shell-ios`: the AccessKit tree is published in the view's physical pixels through a root
  transform equal to the display scale, so VoiceOver frames and hit-tests land on the drawn
  elements on 2x/3x devices (they were half-scale before).
- A navigator inside a `pattern_switcher` child that had been switched away kept claiming Android
  back, so back was swallowed on every other page and could not exit the app.
- `ScrollController::animate_to` now flushes `on_scroll` (and `ListView` near-edge callbacks) on
  every frame the tween moves and the frame it lands on, with no input event needed.
- A `scroll_to_item` request that moves nothing (unknown key, or `Nearest` on a fully visible row)
  now supersedes an in-flight controller tween instead of leaving it running.
- `VideoFit::Cover` no longer spills outside its box on Android in texture mode, where the frames
  are scene content and crop inside the box, and the native player view now clips on Apple too.
- iOS: with present-sync armed, the 6 wgpu validation errors per launch are gone, and the
  present-sync black screen on a phone and the Simulator Mode B black screen no longer reproduce.
- The playground's camera texture preview no longer freezes when its frame requester is culled
  below the fold; the ticker now sits under the picture (`texture-bus-no-wake-on-push`).

## 0.6.1 — 2026-10-12

A patch release that also carries two narrow source changes for code that calls the authoring child
helpers directly (an explicit `build_child::<State>` turbofish, a `&&AnyView` argument) and the
tooling-crate API changes listed under Changed.

### Added

- `EitherOf3` .. `EitherOf8` (variants `A`..`H`) in `frust-widgets`, re-exported by the facade and
  the prelude: a `match` with three to eight arms returns one typed view instead of erasing each
  arm, with `Either`'s swap semantics (a change of arm is a teardown and remount) (3a75095f).
- `BuildCtx::mark_element_replaced` and `BuildCtx::track_element_replaced` in `frust-core`: a view
  whose `rebuild` replaced its element's widget while keeping the element type (an enum view
  switching arms) reports it, and the nearest enclosing reconciler's tracking scope treats the
  rebuild like a concrete-type swap.

### Fixed

- An `Either` / `EitherOf3`..`EitherOf8` arm swap now drops the enclosing child pod's pointer
  capture and focus link (a single-child wrapper, a keyed list, or a component whose body is the
  enum) and, in a positional list, cancels the recorded capture and focus of every later child,
  matching an `AnyView` concrete-type swap; before, a swap mid-gesture kept forwarding `Move`/`Up`
  to the fresh arm and starved its siblings until `Up`.
- The CLI resolves the app's `frust-ui` dependency key, so both `frust-ui = ".."` and
  `frust = { package = "frust-ui", .. }` work for `run`, `build` and hot sessions: every cargo
  argument list, Android `-Pfrust.cargoFeatures`, iOS `FRUST_FEATURES` and hot-patch fat build
  spells features with the app's key, a missing-feature cargo failure on a debug or profile build
  carries a one-line hint naming both forms, and release lanes refuse devtools through either key
  (c801185c, 5fb139c6, fcbb1e91).
- `frust build`'s release lanes also refuse cargo's weak `<key>?/devtools` spelling and the
  `hotpatch` features (`hotpatch`, `<key>/hotpatch`, `<key>?/hotpatch`), which compile the devtools
  listener in through the shells; when cargo cannot report the dependency key, or the app keys the
  facade under a name no feature can spell, the app-alias check fails closed and counts any
  `<dep>/devtools` or `<dep>/hotpatch`, and `<app-package>/<alias>` is checked like `<alias>`
  (601840eb).
- Codemod (`scripts/codemod/frust_any_codemod.py`): the name-list callees and the
  `column`/`row`/`stack` builders resolve by import origin (a strict `frust*` path head), so an
  app fn or an app-imported builder that shares a listed name is skipped with a note, as is a
  `Type::name` callee whose `Type` can only come from a non-frust glob import (412dc49a, 998bc8cf);
  non-private T7 helpers land in a T7-visible bucket and are rewritten only with `--t7-visible`, a
  `return` inside a closure is not an early return, a first-body-line keep marker that rustfmt
  moved is fn-scoped for T7 and rule U (40b6f35f), and a helper whose same-file call is taken by
  `&` is excluded as "taken by reference" (46be57ae).
- Codemod T7 emits a type-only `+ use<..>` whenever the helper (or its impl) has a lifetime
  parameter or an elided reference parameter, in any edition, so a stored borrow of a temporary no
  longer fails E0716; an argument-position `impl Trait` still skips with a note. T7-ref counts a
  use in another file only when it is path-qualified to the helper's module or imported from it,
  `let x = <expr>; any(x)` tails collapse to `<expr>` (no `clippy::let_and_return`) in edition-2024
  crates while an earlier edition skips that helper with a note (tail-expression temporaries
  outlive locals there), and "taken by reference" also covers a same-file call bound by an untyped
  `let` and later borrowed as `&x` or `&mut x` in the same block (bd02b8b7, f3e36a12, 998bc8cf).
- Codemod: a local fn shadows a builder only in its own module and descendants, so a `fn row` in a
  nested `#[cfg(test)] mod` no longer blocks T2/T3 in the parent; a reasoned `// erasure: keep`
  marker on an accumulator `let` of `AnyView`s covers that vec's `push`/`insert`/`extend` calls in
  the same fn, and a reasoned own-line marker inside an erasure call's parentheses (the form rustfmt
  produces for a multi-line `any(..)`) covers that call for rule U and the T1-T7 keep exemption
  (1b015a7b).

### Changed

- **API (tooling crates):** `frust-drive`'s
  `desktop_run::desktop_plan` and `desktop_plan_with_features` return
  `Result<DesktopPlan, FacadeKeyError>` instead of falling back to the `frust/` feature spelling,
  and `try_desktop_plan_with_features` is gone; `frust-drive`'s `DesktopBuildError` and
  `frust-tui`'s `LaunchError` gain a `FacadeKey` variant (neither enum is `#[non_exhaustive]`), so
  an unresolvable facade key is reported as itself rather than as a cargo spawn or feature failure
  (d9589c77).
- Migration guidance: use `Either` or `either(..)` only when the two arms have different concrete
  view types. When both arms produce the same type, build it conditionally (compute the differing
  props or children in an `if`, construct once): `Either` reconciles a Left/Right swap as a
  teardown and remount, which drops in-flight gestures and can orphan focus
  ([docs/WIDGETS_CODE_STANDARDS.md](docs/WIDGETS_CODE_STANDARDS.md)).
- `frust::authoring::build_child`, `rebuild_child` and `teardown_child` take any `V: View<State>`,
  so a hand-written view can store `child: V` (single-boxed); `AnyView` children behave as before
  (double-boxed, concrete-type swap detection kept). Two source changes for callers: (a) an
  explicit turbofish `build_child::<State>(..)` becomes `build_child::<State, _>(..)`; (b) a caller
  that passed a `&&AnyView<State>` (for example `&child` where `child: &AnyView<State>` is a
  loop or closure binding) and relied on deref coercion now fails with E0277 (`V` is inferred as
  `&AnyView`) and must pass `child` or `*child` instead (ebc5b245).
- Codemod: a borrow passed to the `build_child` trio no longer excludes a helper from T7, and
  T7-arms lists the arm count and suggests `EitherOf<n>` (b4baeec0).
- Frust's plugins and examples no longer keep `any()` for `ChildPod`-fed helpers or three-to-eight
  arm bodies; the kept cases are overlay-slot tooltip helpers, `Vec<AnyView>` entries,
  runtime-varying content, and page tables of nine or more arms (1a383163, 3281d802, 3d94eef1,
  fc4b5f39, 57d0e6fc, 7abdd14e).

## 0.6.0 — 2026-10-11

Type erasure moved from the call site to the API boundary: public builders take generic views and
erase internally, and views are composed with fluent builders, child sequences (`ViewSeq<State, M>`)
and `Either<L, R>` instead of `any()` everywhere; helpers return `impl View<S>` instead of
`AnyView<S>` wherever the result is not stored erased. Debug builds hot-patch a saved edit into the
running app on the desktop, an Android device and the iOS simulator, keeping the process and every
component's State.

### Breaking

- `Component::build` returns `impl View<Self::State>` instead of `AnyView<Self::State>`. An impl
  that keeps `-> AnyView<..>` warns (`refining_impl_trait`) and fails under `-D warnings`.
- `Component` is no longer dyn-compatible: `dyn Component` and `Box<dyn Component>` do not
  compile. Use generics, or store the `AnyView`s a component produces.
- Driver closures must erase the build result with `AnyView::new(root.build(state))`; the opaque
  return captures the `&self` and `&mut State` borrows and cannot escape the closure otherwise.
  `frust::run`, `frust::app!` and the templates already do this.
- Public parameters that were typed `AnyView` are generic (`impl View<S>`, `Option<V>`,
  `impl IntoIterator<Item = impl View<S>>`, `impl Fn(..) -> V`, `ViewSeq<S, M>`), with one exception
  that keeps erasure because it lazily produces views: the deprecated `frust_material::list_view`
  item builder (`impl Fn(usize) -> AnyView<State>`; `frust::list_view` is its generic replacement).
  The material button-group icon family (`button_group_icon_action`, `ButtonGroupAction::icon` and
  `checked_icon`, `ButtonGroupView::overflow_icon`), `SplitButtonView::leading_icon`, beui's
  `ChatConversationView::extra_rows` and clean-signals-frust's `async_view` take generic views too.
  Callers passing `any(..)` (or a closure returning it) still compile, but a bare `None`, an empty
  `vec![]`, an explicit turbofish call, or a `.collect()` straight into a list parameter now needs a
  type: a turbofish caller of a plugin list function writes `::<State, _>`, and one of
  `button_group_icon_action` needs one more `_`.
- `InputEvent` gained a `FileDrop(FileDropEvent)` variant (with the new `FileDropPhase`).
  `InputEvent` is not `#[non_exhaustive]`, so an exhaustive `match` over it needs a `FileDrop(_)`
  arm (E0004) (`crates/frust-core/src/event.rs`). The same release adds `OverlayAnchor::Window`
  (`crates/frust-widgets/src/overlay.rs`), which an exhaustive `match` over `OverlayAnchor` must
  also handle.
- Public exhaustive-enum changes in tooling crates (none is `#[non_exhaustive]`, so an exhaustive
  `match` outside the crate breaks): `frust-devtools-protocol` `Capability` gains `HotPatch` and
  `Method` gains `HotpatchInfo`, `PatchChunk`, `TableChunk` and `ApplyPatch`; `frust-tui`'s
  engine `Message` (+`HotPatchNow`, `HotPatchOutcome`, `HotSessionStarted`,
  `RunConfigToggleAutoApply`, `RunConfigToggleRunHot`; -`RunConfigToggleWatch`), `RegionId`
  (+`RunAutoApplyRow`, `RunHotRow`; -`RunWatchRow`), `RunFocus` (+`AutoApply`, `RunHot`;
  -`Watch`), `Effect` (+`HotPatch`, `HotPatchNow`, `LaunchHotSessions`;
  -`LaunchWatchedSessions`) and `SessionTarget` (+`Simulator`). `frust-shell-desktop`'s
  `ShellUserEvent` (doc-hidden) became `#[non_exhaustive]` and gained `HotPatched` (`hotpatch`
  feature only). Files: `crates/frust-devtools-protocol/src/{messages,method}.rs`,
  `crates/frust-tui/src/engine/{message,update,run_config,session_view}.rs`,
  `crates/frust-shell-desktop/src/app_handler.rs` (`git diff v0.5.2 v0.6.0 -- crates`).

### Known limitations, now documented

These behaviours already held before 0.6.0; this release documents them in `docs/LIMITATIONS.md`
rather than introducing them.

- Wrapper views with `type Element = Box<dyn Widget>` that forward to an inner `AnyView` hide
  inner type swaps from focus bookkeeping (`focus-wrapper-erasure-swap-blind`, the renamed
  `focus-double-erasure-swap-blind` entry that 0.5.1 already carried).
- Keyed flex lists are all-or-nothing, and the check is a `debug_assert` (present since 0.5.1,
  `crates/frust-widgets/src/authoring.rs:598` at v0.5.1): a mixed list silently falls back to
  positional reconciliation in release builds (`keyed-list-all-or-nothing-debug-only`).

### Added

- Hot patching (debug builds): `frust run --watch` (the desktop preview),
  `frust run -d <Android device> --watch` and `frust run -d <booted iOS simulator> --watch` patch
  each settled save into the running app. The process, its PID and every component's State are
  kept; the CLI prints `patched in N ms` and relaunches only on `restart required: <reason>`; a
  compile error leaves the app untouched; `--no-hot` keeps the kill-and-relaunch loop. It works on
  a stock `frust create` app.
- Hot-patch targets: macOS, Linux and Windows x64 (MSVC) desktop, Android arm64-v8a and the arm64
  iOS simulator. Not supported: a physical iOS device, the web, Windows on ARM64 and other Android
  ABIs.
- Hot patching in the TUI: debug desktop, Android-device and iOS-simulator sessions run hot by
  default; `r` hot-patches now, `W` toggles the watcher, `R` is a full rebuild and relaunch, and
  `o` opens the run dialog with 'Run hot' and 'Auto-apply on save' (both on by default).
- Hot-patch restart fallbacks, each printed as `restart required: <reason>` and answered with a
  fresh build and launch: a replayed type's layout change, a component State type change, a
  manifest, build script, cargo config, toolchain or `frust.toml` edit, a path-dependency edit on
  Android or the iOS simulator, a proc macro or an uncaptured package, the patch budget (64
  patches or 96 MiB per process by default, set by `[hotpatch]` in `frust.toml`) and a lost
  apply reply. See `no-hot-reload-restart-is-a-rebuild` in `docs/LIMITATIONS.md`.
- New crate `frust-hotpatch`, the in-app hot-patch runtime (a port of Dioxus subsecond 0.7.10),
  and the opt-in `frust/hotpatch` feature, which a hot run switches on for its own build only.
- `ScrollController` for `ScrollView` and `ListView`: programmatic `jump_to`, physics-driven
  `animate_to`, `scroll_to_item` with settle-and-correct, offset publishing and `on_change`; a
  command ends a live drag. shadcn's `scroll_area` thumb can be dragged.
- Drag and drop: a `DragCoordinator`, `draggable` sources and `drag_target` drop targets with
  keyboard and accessibility parity, auto-scroll zones, `reorderable_list`, and desktop file drop
  (`InputEvent::FileDrop` with `FileDropEvent`/`FileDropPhase`).
- `frust::ViewSeq<State, M>` — the child-sequence trait every list parameter now takes (`M` is an
  inference marker callers never name): implemented for a single view, tuples of 1–12 views (nest
  tuples beyond 12), `Vec<V>`, arrays `[V; N]`, `Option<V>` (`None` drops its slot, like
  `.when_some()`), and iterators wrapped in `views(iter)`; erasure happens once, inside the
  container.
- `frust::Either<L, R>` — two-arm typed view composition with `either(cond, || l, || r)` factory.
  Swapping an arm rebuilds; both arms stay typed.
- `frust::views(iter)` — wraps an iterator as a child sequence. A bare `.collect()` passed to a
  sequence API needs `.collect::<Vec<_>>()`.
- Generic view parameters for the icon and row APIs that still took erased closures:
  `button_group_icon_action`, `ButtonGroupAction::icon`/`checked_icon`,
  `ButtonGroupView::overflow_icon` and `SplitButtonView::leading_icon` take `Fn() -> V` with
  `V: View<State>`; beui's `ChatConversationView::extra_rows` takes `Fn() -> Seq` with
  `Seq: ViewSeq<State, M>`; clean-signals-frust's `async_view` takes loading, data and error
  closures returning any view and erases once inside.
- `AnyView::new` and `any()` are idempotent: erasing an `AnyView` returns it unchanged.
- Fluent builders: `column()` and `row()` with `child`, `flex`, `keyed`, `children`, `push`,
  `when` and `when_some`; `stack()` with `child`, `children`, `when` and `when_some`.
- `scripts/codemod/frust_any_codemod.py` migrates an app to the new idiom, including the opt-in
  rule `--t5` that drops `any()` from homogeneous `vec![..]` list arguments, and rules T6 and T7
  (opt-in flags, enforced by the tripwire): T6 rewrites `vec![..]` arguments of sequence APIs to
  tuples when all elements are erasure calls (1–12 of them); T7 converts helpers ending in one
  erasure call to return `impl View<S>` instead of `AnyView<S>`.
- `scripts/ci/erasure-check.sh` guards the repository against redundant erasure (rules T1–T7 in
  strict mode) and runs as a CI hygiene step; a site that must keep `any()` carries a
  `// erasure: keep <why>` comment the tool honours.
- `docs/PERFORMANCE_BASELINES.md` collects the size and build-time measurements.

### Changed

- `frust create`'s default template is a single `src/lib.rs` holding the whole counter app: one
  `Component` whose `build` is one declarative widget tree, helpers as associated functions called
  `Self::name()`, and `frust::app!` default-constructing the root; `src/home_page.rs` is gone. The
  clean-signals template's pages pass generic `async_view` closures with no `any()`.
- `Column`, `Row`, `Stack` fluent builders and all layout/plugin list parameters (`frust-material`,
  `frust-beui`, `frust-shadcn`, `frust-glyph`) accept any child sequence; `Vec<_>` callers compile
  unchanged; iterator callers wrap in `views(..)`.
- Helpers across the examples, benchmarks and the app template return `-> impl View<S>` where the
  result is not stored erased (`-> AnyView` signatures 1,159 → 592 tree-wide in the first pass);
  the sites that must stay erased — stored view tables and page registries, accumulators into
  `Vec<AnyView>`, three-plus-arm bodies, helpers feeding a hand-written view's `ChildPod` — keep
  `AnyView` and carry `// erasure: keep <why>`.
- The example apps, benchmarks and templates carry no redundant erasure: every remaining `any()`
  in `examples/` and `benchmarks/` is marked `// erasure: keep <why>`, and the tripwire enforces it
  (rule U, the codemod's `--unmarked` check).
- Templates, README and rustdoc present erasure at the API boundary and the fluent builders;
  rustdoc examples and the crates.io READMEs are on the 0.6 idiom with 0.6 version pins.
- frust-mcp's `restart_app` description no longer claims Frust has no hot reload.
- frust-engine bounds flattening cost for every finite input: huge viewport-straddling curves are
  split at the viewport before flattening (the pre-flatten viewport split).

### Fixed

- frust-mcp: rmcp 1.8 → 2.2, fixing the Streamable-HTTP session leak.

### Measured

- Hot patch, save to patched frame against a full restart (medians): macOS desktop 1,397 ms vs
  5,218 ms (1b1ef31d); Pixel 5, stock app, 2,883 ms vs 13,458 ms (4c7e25b3); Windows x64 1,468 ms
  vs 10,861 ms (90113508); arm64 iOS simulator 1,694 ms vs 4,395 ms (6b82685e). material3-demo on
  a Pixel 5 patches in 3.5 s (median over four body-only edits), down from 58-72 s (80663b22).
- Cost of erasure at the API boundary (medians of 3 on one host, main 79686b68 → f79b739c; details
  in `docs/PERFORMANCE_BASELINES.md`): stripped arm64 `.so` huddle +0.12 %, material3-demo
  +0.34 %; clean release rebuild frust-gallery +1.6 % (an earlier run at the pull-request head
  measured +3.4 %), material3-demo −2.9 %. Build-time deltas of this size sit inside the host's
  run-to-run noise; the size figures are exact.
- Cost of child sequences and helper return types (i5-12600 Linux, main 721ab1e0 →
  feature/erasure-free-apps b2a41334; see `docs/PERFORMANCE_BASELINES.md`): stripped arm64 `.so`
  (material3-demo) 14,643,024 B → 14,658,576 B (+0.11 %; bar ≤ 2 %); clean release rebuild
  frust-gallery 14.42 s → 13.74 s (−4.7 %; bar ≤ 10 %), material3demo 129.02 s → 125.77 s
  (−2.5 %; bar ≤ 10 %).

### Migration

1. Change every `impl Component` whose `build` returns `AnyView<..>` to `-> impl View<Self::State>`;
   the body may keep `any(..)` for now.
2. Where the app writes its own driver closure, erase the build result there:
   `move |s| AnyView::new(root.build(s))` (`frust::run`, `frust::app!` and the templates already
   do).
3. Run `python3 -I scripts/codemod/frust_any_codemod.py --write --t5 --t6 --t7 <src dirs>`, then
   `cargo fmt` and `cargo check`.
4. Fix what the compiler reports: give a type to any bare `None`, empty `vec![]`, turbofish call or
   `.collect()` it rejects (a `.collect()` passed to a sequence API gets `::<Vec<_>>()`, a turbofish
   caller of a plugin list function writes `::<State, _>`, one of `button_group_icon_action` adds a
   `_`); a caller whose result now lands in a `Vec<AnyView>` or a `match` arm is re-erased with
   `any(..)` (or its list becomes a tuple); two-arm bodies use `either(cond, || a, || b)`, except a
   body whose two arms both consume one moved value, which uses `Either::Left`/`Either::Right` (or a
   `match`) instead of `either(..)`. Only a site that must stay erased (a stored view table, an
   accumulator into `Vec<AnyView>`, a three-plus-arm body, a `ChildPod`-fed helper, a same-head list
   whose elements differ in type) keeps `any()`. Re-run the codemod after each fix until
   `--check --t6 --t7` is quiet.
5. Replace `dyn Component` with generics or stored `AnyView`s; see `docs/LIMITATIONS.md` for the
   two behaviours listed under Known limitations, now documented.
6. Run `scripts/ci/erasure-check.sh`; mark required erasure with `// erasure: keep <why>`.
7. A `// erasure: keep` marker needs a non-empty reason; a bare marker covers nothing under rule U.
   Accepted placements (`docs/WIDGETS_CODE_STANDARDS.md`): on the call's own line, alone on the
   line above it, on the first line of an enclosing `vec![..]`, `let` or `match`, or on the
   enclosing fn signature (the `fn` line, its `->` line, or alone above the `fn`). rustfmt-stable
   forms in 0.6.0: at the end of the `->` line with the `{` on the next line, or at the end of the
   `any(..)` line. Newer placements (a first body line, an accumulator `let`, an in-call own-line
   marker) are listed under Unreleased.
8. An app scaffolded by 0.5.0 (yanked) also follows the 0.5.0 machine-path migration (see
   `scaffold-0.5.0-path-dependency` in `docs/LIMITATIONS.md`).

## 0.5.2 — 2026-10-05

Template, top-app-bar and wording release (`git log v0.5.1..v0.5.2`, 44 commits).

### Changed

- `Image` layout keeps its aspect ratio when the natural size exceeds the bounds (4f42b8bf, merged
  by 3d2287d4).
- The Material top app bar follows the M3 spec: a bare title starts 16dp from the leading edge,
  `AppBarView` gains `container(AppBarContainer)`, `elevation(u8)` and `safe_area(bool)`, and the
  fixed and search bars consume the top and side window insets themselves; a bar that is not at
  the window top opts out with `.safe_area(false)`. `selection_app_bar`'s contextual branch insets
  the same way (903184fa, 95c92de9, 0dce814d, f12c7da9). The examples that wrapped bars in
  `safe_area` were audited to match (2f61d997, 6d88f1e5, 2b8ee475).
- `frust create`'s default template is a Material counter starter built from components, and the
  clean-signals template is a Material counter feature; both use `InversePrimary` with elevation 2
  and self-inset (806c1814, c4d4e5da, c480f7ec). Generated READMEs describe each architecture's
  own layout and their font/theme snippets match the API (f70a92e9, 42a4d372), and the CLI help,
  wizard and scaffold tests no longer carry notes-app wording (d8e725f3).
- The app root closure is named `build` (was `app_logic`) across the shells, `frust-core`, the
  testing harness and the facade docs, which teach all UI in `Component::build` (d9108ee5,
  94689de4, 5346af2a, f2637e9c). The only public effect is renamed type and value parameters:
  `App<State, Logic>` is `App<State, Build>`, and `new_boxed_app`, `new_boxed_app_with`,
  `run_desktop` and `run_desktop_with` name their closure parameter `build`. No public item was
  added or removed, and type-parameter names are not nameable by callers.
- User-visible text no longer describes the framework as pre-release: the generated Gradle
  settings, `.gitignore`, the auth-session runtime error and README, and the TUI wizard no longer
  name a `frust plugin add` command (there never was one; the TUI's Add Plugin action does this),
  and the plugin READMEs and Gradle module headers show the generated
  `frustLocalDir("frust.plugin.<module>.dir")` form read from the gitignored `local.properties`
  instead of `file("<frust checkout>/plugins/...")` includes (d350ec1b, PR #15 / 383444e6).

### Release

- Version bump to 0.5.2, the first release published by `release.yml` through Trusted
  Publishing; the publish step retries a minute apart while crates.io's update rate limit
  applies (a28b2563, PR #16 / 4829391d).
