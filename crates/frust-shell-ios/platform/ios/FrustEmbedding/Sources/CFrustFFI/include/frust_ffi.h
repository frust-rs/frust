// Frust's C FFI surface, consumed from Swift as `import CFrustFFI`. This is
// the former `Runner/Runner-Bridging-Header.h` of a generated app, moved into
// the embedding package verbatim (declarations byte-identical; only the include
// guard was renamed) — a scaffolded app no longer carries a bridging header at
// all, and `SWIFT_OBJC_BRIDGING_HEADER` is set nowhere.
//
// Every symbol below is DECLARED here and DEFINED nowhere in this package: they
// are `extern "C"` exports of `frust-shell-ios`, linked in from the Rust
// staticlib the consuming app target's "Build Rust staticlib" phase produces.
// Undefined symbols in this target are by design (Xcode links a package target
// to a relocatable `.o`, so they resolve at the app's final link).
//
// Signatures are fixed by contract — keep them in sync with the `extern "C"`
// exports on the Rust side.

#ifndef FRUST_FFI_H
#define FRUST_FFI_H

#include <stdint.h>

// Frust native entry points, exported by the Rust staticlib built by the
// "Build Rust staticlib" run-script phase (frust-shell-ios). Signatures are
// fixed by contract; keep them in sync with the `extern "C"` exports on the
// Rust side.
//
// Lifetime contract: `metal_layer` (the app's CAMetalLayer) must outlive the
// handle returned by frust_init — Swift owns the layer and must call
// frust_destroy before releasing the view.
void *frust_init(void *metal_layer, uint32_t width, uint32_t height, float scale);
// Accessibility: attach the AccessKit adapter to the app's
// FrustView. Separate from frust_init because the adapter subclasses the
// *UIView*, whereas frust_init only gets the CAMetalLayer. Call this once,
// on the first layout, right after frust_init returns a handle and before
// the view is shown — pass the FrustView pointer as `view`. A null handle or
// null view is a no-op.
void  frust_init_accessibility(void *handle, void *view);
void  frust_resize(void *handle, uint32_t width, uint32_t height, float scale);
// `timestamp_ns` is the CADisplayLink tick's `timestamp` (CFTimeInterval
// seconds), converted to nanoseconds by the caller: UInt64(link.timestamp * 1_000_000_000).
// Returns 0 = FATAL, unrecoverable render-thread failure (the first surface
// install could not succeed — an incapable GPU/driver); 1 = keep driving
// frames. On 0 the Swift side latches `initFailed` and invalidates its
// CADisplayLink (see FrustViewController.renderFrame). uint8_t, not C _Bool,
// to match frust_set_appearance's no-<stdbool.h> convention.
uint8_t frust_render_frame(void *handle, uint64_t timestamp_ns);
// Touch delivery. `phase` is a fixed numeric ABI shared with the Rust
// `frust_dispatch_touch` glue — DO NOT renumber without changing both sides:
//   0 = began, 1 = moved, 2 = ended, 3 = cancelled.
// `pointer_id` is the per-sequence contact slot (first contact of a sequence is
// 0; later contacts 1..; see FrustView.swift's slot map and the 'Multi-contact
// contract' rustdoc in crates/frust-core/src/event/input.rs).
// `x`/`y` are logical points (`touch.location(in:)`) — already density-scaled,
// so the Rust side passes them through without dividing by the display scale.
void  frust_dispatch_touch(void *handle, uint32_t phase, uint32_t pointer_id, float x, float y);
// A contact with its tool; `phase`, `pointer_id`, `x` and `y` are
// frust_dispatch_touch's, which is this call for a finger reporting nothing.
// `tool` is a fixed numeric ABI shared with the Rust glue — DO NOT renumber
// without changing both sides:
//   0 = finger, 1 = pen; 2 is reserved for an eraser, which iOS never sends.
// `pressure` is 0..1, or negative for not reported. `tilt` and `orientation`
// are radians as in frust-core's `PenTilt` (tilt 0 upright, pi/2 flat;
// orientation 0 up the screen, pi/2 right), or NaN for not reported. A finger
// reports none of the three.
void  frust_dispatch_contact(void *handle, uint32_t phase, uint32_t pointer_id, float x, float y, uint32_t tool, float pressure, float tilt, float orientation);
// Mouse and trackpad pointer, delivered as the mouse (never a touch contact)
// and never resampled. Coordinates and deltas are logical points, like
// frust_dispatch_touch's. frust_mouse_hover is every pointer move, with or
// without a button held. frust_mouse_button's codes are a fixed numeric ABI
// shared with the Rust glue — DO NOT renumber without changing both sides:
//   phase 0 = down, 1 = up, 2 = cancel (the press ends without a click);
//   button 0 = primary, 1 = secondary, 2 = middle.
// frust_mouse_scroll's dx/dy are in frust's sense: a positive dy moves the
// content up (the scroll offset grows). frust_mouse_left ends any hover.
void  frust_mouse_hover(void *handle, float x, float y);
void  frust_mouse_button(void *handle, uint32_t phase, uint32_t button, float x, float y);
void  frust_mouse_scroll(void *handle, float x, float y, float dx, float dy);
void  frust_mouse_left(void *handle);
// Hardware keyboard, from FrustViewController's pressesBegan/pressesEnded/
// pressesCancelled. `phase` is a fixed numeric ABI shared with the Rust
// key router — DO NOT renumber without changing both sides:
//   0 = began, 1 = ended, 2 = modifiers only, 3 = cancel every held key,
//   4 = began, sent by a key-command action (records no text echo).
// `usage` is UIKey.keyCode (a USB HID usage), `modifier_flags` the raw
// UIKeyModifierFlags; `characters` and `characters_ignoring_modifiers` are
// UIKey's UTF-8 strings and may be NULL. Returns 0 = not delivered, 1 =
// delivered, 2 = handled (a widget took the key; do not pass the press on to
// super). Every press that resolves to a key is delivered, also while a field is
// focused; one no widget takes goes on to the UIKit text routes. A soft-keyboard
// Backspace with nothing to delete comes through frust_soft_backspace below.
uint8_t frust_key(void *handle, uint8_t phase, uint32_t usage, uint32_t modifier_flags, const char *characters, const char *characters_ignoring_modifiers);
// A soft-keyboard Backspace (deleteBackward) that had nothing to delete: delivers
// a Backspace press and release to the focused widget. Returns the same verdict
// codes as frust_key (0 = not delivered, 1 = delivered, 2 = handled). The key
// may move focus or change text, so the caller reads the editing state back
// with frust_ime_state_json instead of re-applying its pre-key mirror.
uint8_t frust_soft_backspace(void *handle);
void  frust_pause(void *handle);
void  frust_resume(void *handle);
// App lifecycle pushes (Flutter iOS mapping): didEnterBackground -> Paused,
// willEnterForeground -> Inactive. Pause/resume above push Inactive/Resumed.
void  frust_did_enter_background(void *handle);
void  frust_will_enter_foreground(void *handle);
// didReceiveMemoryWarningNotification: trims the renderer's caches to the plain
// mobile tier's ceilings, one-way. Safe in the background and the foreground.
void  frust_memory_warning(void *handle);
// Seeds the lifecycle state after frust_init from UIApplication.applicationState:
// state 0 = active (Resumed), 1 = inactive (Inactive), 2 = background (Paused).
// Other values are ignored.
void  frust_sync_lifecycle(void *handle, int32_t state);
void  frust_destroy(void *handle);

// Text input. The Swift `FrustView` adopts the full
// UITextInput protocol over a UTF-16 NSMutableString mirror and syncs it here.
//
// frust_ime_apply pushes the whole editing value: `text` is UTF-8;
// `sel_*`/`comp_*` are UTF-16 code-unit indices (-1 = none for the composing
// region). frust_ime_state_json returns the reconciled editing state as a
// heap-allocated JSON string the CALLER MUST FREE with frust_string_free:
//   {"active":bool,"text":"...","selBase":n,"selExt":n,"compBase":n,
//    "compExt":n,"caretX":f,"caretY":f,"caretW":f,"caretH":f}
// (absent caret => the four caret fields are null). A null return is the
// "no editing state" sentinel. frust_string_free is a no-op on null.
// A lone Return does not go through frust_ime_apply: Swift sends it to
// frust_ime_action, which delivers Enter to the focused widget.
void  frust_ime_apply(void *handle, const char *text, int32_t sel_base, int32_t sel_ext, int32_t comp_base, int32_t comp_ext);
void  frust_ime_action(void *handle, int32_t action);
char *frust_ime_state_json(void *handle);
// Also frees the strings frust_take_clipboard_write,
// frust_selection_toolbar_json and frust_platform_view_commands_json return —
// one ownership contract for every heap-allocated string that crosses this
// boundary. A no-op on null.
void  frust_string_free(char *s);

// Registered shortcuts. frust_shortcut_generation returns a counter that moves
// only when the set of registered shortcuts (chord, label, group, order)
// changed since the last paint; 0 with no handle. frust_shortcut_snapshot
// returns the set as a heap-allocated UTF-8 string the CALLER MUST FREE with
// frust_string_free (NULL with no handle; an empty set is ""). One entry per
// line, five TAB-separated fields, each line ending in \n:
//   kind \t key \t mods \t label \t group
// kind is `c` (key is the character the key types, lowercased, e.g. "k", "[")
// or `n` (key is a named token: Enter, Backspace, Delete, ArrowLeft,
// ArrowRight, ArrowUp, ArrowDown, Home, End, PageUp, PageDown, Escape, Tab,
// Insert, F1..F24). mods is a decimal bitmask: 1 Ctrl, 2 Alt, 4 Shift,
// 8 Meta (Command). group is empty when none. In every field `\` is written
// `\\`, TAB `\t`, LF `\n`, CR `\r`; everything else is raw UTF-8.
uint64_t frust_shortcut_generation(void *handle);
char *frust_shortcut_snapshot(void *handle);

// Clipboard + the SYSTEM edit menu. iOS exempts a paste from its "pasted from"
// banner (14+) and its per-app paste-permission alert (16+) ONLY when the paste
// is system-initiated — a tap in UIKit's own edit menu, or a hardware Cmd+V
// through the responder chain. So on this platform the framework does NOT draw
// the selection toolbar: the Rust side declares the Native selection-toolbar
// policy at frust_init, a focused field then publishes its request and floats
// nothing, and FrustView/FrustViewController present UIKit's own menu at the
// published anchor. The pasteboard and the menu are Swift-side throughout; the
// Rust half never links UIKit.
//
// frust_edit_command delivers one verb from that menu (or from a hardware
// Cmd+C/X/V/A UIKit resolved). `cmd` is a fixed numeric ABI shared with the
// Rust glue — DO NOT renumber without changing both sides:
//   0 = copy, 1 = cut, 2 = paste, 3 = select all.
// An unrecognised code is dropped rather than guessed at (unlike
// frust_dispatch_touch's phase, every verb here mutates or discloses the
// document, so there is no safe default). `text` is the pasted UTF-8 payload
// and is read for cmd == 2 ONLY; pass NULL for the other three. Copy and cut
// carry nothing because the widget owns the selection and answers by filling
// the slot frust_take_clipboard_write drains.
void  frust_edit_command(void *handle, uint8_t cmd, const char *text);
// frust_take_clipboard_write takes (and clears) the text a widget asked to put
// on the pasteboard — the answer to a copy/cut. Returns a heap-allocated
// string the CALLER MUST FREE with frust_string_free, or NULL when nothing was
// copied. DESTRUCTIVE: the slot is an edge, so a caller that drains and drops
// the result loses that write. FrustViewController drains it once per
// CADisplayLink tick into UIPasteboard.general.string.
char *frust_take_clipboard_write(void *handle);
// frust_take_paste_request takes (and clears) whether a widget asked the shell
// to read the pasteboard back to it. 1 = asked, 0 = not (plain uint8_t, the
// same no-<stdbool.h> convention as frust_set_appearance's `dark`).
// DESTRUCTIVE, like the drain above.
//
// This is the one paste route iOS does NOT exempt: answering it means reading
// UIPasteboard.general.string from a display-link tick, which is not a
// system-initiated action and so raises the notice/alert. Only a
// FRAMEWORK-drawn selection toolbar's Paste button reaches it, and iOS never
// draws the framework toolbar (see the Native policy above) — so in practice
// it stays unused. Wired anyway so the shell implements the whole clipboard
// channel rather than half of it.
uint8_t frust_take_paste_request(void *handle);
// frust_selection_toolbar_json reports the focused field's clipboard verbs,
// where a system edit menu should be anchored, and whether one should be
// presented right now — as a heap-allocated JSON string the CALLER MUST FREE
// with frust_string_free, or NULL when NO FIELD IS FOCUSED (the "dismiss
// whatever stands and forget the generation" sentinel):
//   {"generation":n,"presentMenu":bool,"x":f,"y":f,"w":f,"h":f,
//    "copy":bool,"cut":bool,"paste":bool,"selectAll":bool}
// x/y/w/h are LOGICAL POINTS, the same space as the caret rect the IME JSON
// above reports and as frust_dispatch_touch's coordinates — no scale
// conversion on either side. The rect is absolute in the window, and FrustView
// fills the window, so it is already in the view's own coordinates.
//
// A FOCUSED FIELD ANSWERS EVERY TICK, selection or not. The verbs are a LEVEL,
// not an edge: read them on every poll and keep the responder's answer to
// canPerformAction: up to date from them, because a hardware Cmd+C/X/V/A is
// asked for with no menu on screen at all. With no selection the anchor is the
// caret rect, which is the right place for a paste-only menu.
//
// `presentMenu` is the EDGE half: true means the field wants a menu presented
// now (the user long-pressed or tapped inside a selection), false means it
// does not. Present when the generation moves and presentMenu is true; dismiss
// when the generation moves and it is false.
//
// `generation` moves only when presentMenu or the verb set actually changes —
// NOT when the anchor alone moves. That exclusion is deliberate: the anchor is
// recomputed every painted frame and tracks a dragging selection, so moving
// the generation with it would ask the host to re-present its menu on every
// touch sample. Re-read the anchor as a level for the menu's target rect; do
// not treat it as a reason to present.
char *frust_selection_toolbar_json(void *handle);

// Appearance: flip the app's theme brightness between
// light and dark. `dark` is 0/1 (no existing bool-ish precedent to match in
// this header, so plain uint8_t) — see FrustViewController's
// traitCollectionDidChange, which also seeds the initial value right after
// frust_init returns a handle.
void  frust_set_appearance(void *handle, uint8_t dark);

// Reduced motion: apply the platform's reduce-motion accessibility
// preference to the app's motion tokens. `reduce` is 0/1 (same convention as
// `dark` above). The source is UIAccessibility.isReduceMotionEnabled — NOT a
// UITraitCollection trait, so FrustViewController observes
// UIAccessibility.reduceMotionStatusDidChangeNotification for live changes and
// seeds the initial value right after frust_init returns a handle. The Rust
// side ORs this over the active theme's own reduce_motion token (a floor, not
// a replacement), so it also reaches a theme forced with frust::set_app_theme.
void  frust_set_reduce_motion(void *handle, uint8_t reduce);

// Text scale: apply the platform's Dynamic Type content size to the app's type
// scale. `scale` is UIFontMetrics.default.scaledValue(for: 17, compatibleWith:
// traitCollection) / 17 (1.0 = the default body size). Dynamic Type is not
// reported through traitCollectionDidChange here, so FrustViewController
// observes UIContentSizeCategory.didChangeNotification for live changes, seeds
// the initial value right after frust_init returns a handle, and re-pushes it
// on every foreground. The Rust side clamps the factor and derives the theme's
// type scale from the authored one, so it also reaches a theme forced with
// frust::set_app_theme.
void  frust_set_text_scale(void *handle, float scale);

// Deep links: deliver a platform URL — cold-start, from
// SceneDelegate's connectionOptions.urlContexts, or running, from
// scene(_:openURLContexts:) — into the process-wide deep-link source. `url`
// is the URL's absoluteString as a UTF-8 C string; malformed/null input
// decodes lossily. A missing handle is a no-op (Swift queues the link until
// frust_init has returned a handle — see FrustViewController).
void  frust_on_deep_link(void *handle, const char *url);

// Launch: FrustAppDelegate calls this from didFinishLaunchingWithOptions, before
// it returns, and the Rust side runs the launch hooks linked into the app (none
// in most apps, then it does nothing). No handle: it comes before frust_init and
// starts nothing itself. Call once, on the main thread. `remote_notification` is
// 0/1: whether the launch options carried a remote notification.
void  frust_did_finish_launching(uint8_t remote_notification);

// App-delegate callbacks: FrustAppDelegate forwards the remote-notification
// callbacks UIKit delivers only to the application delegate, and the Rust side
// calls every plugin subscribed to them before returning. No handle: they can
// arrive before frust_init. Call on the main thread. The pointers are read
// during the call only.
//
// frust_on_remote_notification_token: the APNs device token, `len` bytes. A
// null or empty token is ignored.
void  frust_on_remote_notification_token(const uint8_t *token, uint32_t len);
// frust_on_remote_notification_registration_failed: registration failed;
// `error` is a UTF-8 description. A null one is reported as an empty string.
void  frust_on_remote_notification_registration_failed(const char *error);
// frust_on_remote_notification: a remote notification arrived; `payload_json`
// is its userInfo as a UTF-8 JSON object. A null or empty one is ignored.
void  frust_on_remote_notification(const char *payload_json);
// The fetch completion of a background remote notification. Offer it on the
// main thread before frust_on_remote_notification and withdraw it right after.
// withdraw returns 1 when a subscriber took the offer: `completion` is then
// called with `context` exactly once, on any thread, within 25 seconds. It
// returns 0 when nobody did: `completion` is never called and the caller
// answers the OS. `result` is a UIBackgroundFetchResult raw value
// (0 = new data, 1 = no data, 2 = failed). uint8_t, not C _Bool, as above.
typedef void (*frust_fetch_completion_fn)(void *context, uint8_t result);
void  frust_offer_fetch_completion(frust_fetch_completion_fn completion, void *context);
uint8_t frust_withdraw_fetch_completion(void);

// Insets. The eight floats are `view_padding` (vp_*: system-bar/notch/cutout
// occlusion, from the view's safeAreaInsets) then `view_insets` (vi_*: the
// area the on-screen keyboard obscures, not part of safeAreaInsets and
// tracked separately), each left/top/right/bottom, in logical points
// (UIKit's coordinate space — no scale multiplication, the same asymmetry
// frust_dispatch_touch uses). `padding = max(0, view_padding - view_insets)`
// per edge is derived on the Rust side, never transported. See
// FrustViewController's viewSafeAreaInsetsDidChange/keyboard-notification
// handlers.
void  frust_set_insets(
    void *handle,
    float vp_l, float vp_t, float vp_r, float vp_b,
    float vi_l, float vi_t, float vi_r, float vi_b
);

// Corner insets (iPadOS 26+ window control). The eight floats are the
// control's protrusion beyond the safe area per PHYSICAL corner — top-left,
// top-right, bottom-left, bottom-right — each width then height, in logical
// points (no scale multiplication, like frust_set_insets). A corner with
// either dimension 0 is pushed as 0x0. The Rust side merges these into
// WindowInsets.corner_insets (keeping the frust_set_insets edges) and never
// consumes them. iOS 26+ only: FrustViewController pushes from both
// pushInsets and viewDidLayoutSubviews; below iOS 26 nothing is pushed and
// the corners stay zero.
void  frust_set_corner_insets(
    void *handle,
    float tl_w, float tl_h, float tr_w, float tr_h,
    float bl_w, float bl_h, float br_w, float br_h
);

// Display features (fold, cutouts). `values` points to `count * 10` floats;
// per feature, in order: x, y, width, height, margin_left, margin_top,
// margin_right, margin_bottom, kind, active. Units are logical points in the
// view's coordinate space (no scale multiplication, like frust_set_insets).
// kind: 0 = fold, 1 = cutout. active: 0 = inactive, anything else = active.
// count == 0 (values may be NULL) clears the collection; NULL values with
// count > 0 is ignored with an error log. A chunk with a non-finite value, a
// negative width/height or an unknown kind is skipped, and at most four
// features are kept. `values` must be valid for reads of count * 10 properly
// aligned, initialised floats for the duration of the call and must not be
// written during it; at most 64 entries are examined (entries past the 64th are
// ignored). Main-thread call; a missing handle is a no-op.
void  frust_set_display_features(void *handle, uint32_t count, const float *values);

// Vertical-bar edge: the side on which the platform places its vertical
// toolbars. 0 = none, 1 = left, 2 = right; any other value is treated as none.
// Main-thread call; a missing handle is a no-op.
void  frust_set_vertical_bar_edge(void *handle, uint8_t edge);

// System UI / SystemChrome: peek the process-wide `frust::set_system_ui_mode`
// override slot, returning `frust_shell_common::system_ui::encoded_state()`'s
// packed `(generation, mode)` u64 verbatim (see that fn's doc comment for the
// exact bit layout). `handle` is taken and ignored (the slot is
// process-global) — see FrustViewController's `pollSystemUiState`.
uint64_t frust_system_ui_state(void *handle);

// The app's resolved theme brightness: 1 dark, 0 light (the forced theme's
// when the app set one via set_app_theme, else the platform-derived one). A
// pure read with no generation or latch; compare with the value last applied.
// A null or dead handle answers 0. Safe to call every display-link tick on the
// thread that calls frust_render_frame.
uint8_t frust_app_is_dark(void *handle);

// The status bar's icon colour: 1 light icons (for a dark background), 0 dark
// icons. The app's set_status_bar_style choice when it made one, else the
// theme's brightness. A pure read with the same calling rules as
// frust_app_is_dark; a null or dead handle answers 0.
uint8_t frust_status_bar_icons_are_light(void *handle);

// Platform views: hosting native UIKit sibling views alongside the Frust
// render surface.
//
// frust_set_surface_mode requests a translucent (non-opaque) render surface.
// Callable BEFORE frust_init (no handle arg — it writes a process-global,
// one-way latch), which is what FrustViewController does from viewDidLoad
// when its `translucentSurface` const is set. `translucent` is 0/1 (plain
// uint8_t, matching frust_set_appearance's no-<stdbool.h> convention). A
// translucent surface lets native sibling views hosted BELOW it (Mode B —
// see FrustViewHost) composite through.
void  frust_set_surface_mode(uint8_t translucent);
// frust_platform_view_commands_json returns the platform-view compositor
// command backlog accumulated since `ack_generation` as a heap-allocated
// JSON string the CALLER MUST FREE with frust_string_free — or NULL when
// nothing changed (generation == ack_generation), the cheap per-frame
// no-change fast path. Rects are PHYSICAL px ([x,y,w,h] arrays);
// byte-identical schema to Android's nativePlatformViewCommands:
//   {"generation":N,"commands":[
//     {"op":"create","slot":n,"viewType":"...","params":"..."},
//     {"op":"update","slot":n,"rect":[x,y,w,h],"clip":[x,y,w,h]|null,"visible":bool},
//     {"op":"updateParams","slot":n,"params":"..."},
//     {"op":"dispose","slot":n}]}
// plus, only with overlay surfaces on (FRUST_OVERLAYS), two additive ops
// byte-identical to Android's (an unknown op is skipped):
//     {"op":"overlay","overlay":n,"aboveSlot":n,"rect":[x,y,w,h],"rangeStart":n,"rangeEnd":n}
//     {"op":"disposeOverlay","overlay":n}
// FrustViewHost parses and applies each batch (see FrustViewController's
// renderFrame, which polls it after frust_render_frame).
char *frust_platform_view_commands_json(void *handle, uint64_t ack_generation);

// Present-sync. iOS's platform-view desync has the OPPOSITE sign to
// Android's: the native sibling LAGS frust's content, so the fix holds
// frust's *present* back to meet the geometry rather than delaying the view.
//
// frust_set_present_sync declares that this host will present the surface
// itself, inside the CATransaction that commits platform-view geometry.
// Callable BEFORE frust_init (no handle arg — a process-global latch, like
// frust_set_surface_mode), which is what FrustViewController does from
// viewDidLoad when its `synchronizesPresentWithPlatformViews` const is set —
// in the SAME branch that sets CAMetalLayer.presentsWithTransaction = true.
// The two halves must move together: the layer flag alone stops presentation
// entirely under the render-thread split (the drawable is handed over on a
// thread that commits no transaction), and this call alone only defers each
// present by a tick. `enabled` is 0/1 (plain uint8_t, matching
// frust_set_appearance's no-<stdbool.h> convention). The render-thread split
// stays ON — this is not a kill switch.
void  frust_set_present_sync(uint8_t enabled);
// frust_present_frame presents the frame the render thread parked for the UI
// thread, and records which frust frame that was. Call it once per
// CADisplayLink tick, inside a CATransaction and BEFORE FrustViewHost.poll:
// the poll then releases exactly the geometry batch that frame painted, so
// pixels and native-sibling geometry land in one visual frame (see
// FrustViewController.renderFrame — the order is load-bearing). A no-op when
// present-sync was never declared, on the inline render path
// (FRUST_NO_RENDER_THREAD), on a frame-gate-skipped tick, or with no live
// handle — safe to call unconditionally.
void  frust_present_frame(void *handle);

// Overlay surfaces (FRUST_OVERLAYS, default off, Mode A only). Each "overlay"
// op names a translucent surface frust draws the commands painted ABOVE a
// hosted native view onto; FrustViewHost backs it with an input-transparent,
// non-opaque CAMetalLayer view stacked directly above that slot's wrapper.
//
// frust_overlay_mode answers 1 when the host should build overlay views for
// the "overlay" ops (switch on, render-thread split), else 0.
uint32_t frust_overlay_mode(void *handle);
// frust_overlay_attach hands overlay `overlay_id`'s CAMetalLayer* (unretained)
// over at width x height PHYSICAL px: a new layer, or the same one resized.
// Rust builds the overlay surface on it on the render thread and requests a
// frame. The layer must stay alive until frust_overlay_take_released hands it
// back (or frust_destroy returns).
void  frust_overlay_attach(
    void *handle, uint64_t overlay_id, void *layer, uint32_t width, uint32_t height
);
// frust_overlay_detach: the overlay's view is going away. Returns at once,
// never waiting on the render thread; keep the view (hidden) until its layer
// comes back from frust_overlay_take_released.
void  frust_overlay_detach(void *handle, uint64_t overlay_id);
// frust_overlay_take_released writes up to `capacity` CAMetalLayer*s whose
// overlay surface (and any frame of it parked for frust_present_frame) is
// dropped into `layers`, oldest first, and returns how many. Each was handed
// to frust_overlay_attach and may now be released with its view. Drain it
// each tick while a detached view waits, until it returns less than
// `capacity`.
uint32_t frust_overlay_take_released(void *handle, void **layers, uint32_t capacity);

// Hosted surfaces ("hostedSurface" / "disposeHostedSurface" ops, whatever the
// overlay switch says). FrustViewHost builds one FrustHostedSurfaceView per
// hosted id; a caller such as a native sheet places it and frust draws that
// subtree on its own CAMetalLayer, never on the main surface.
//
// frust_hosted_surface_changed hands hosted surface `surface_id`'s
// CAMetalLayer* (unretained) over at width x height PHYSICAL px and the
// view's display `scale`, with `keyboard_overlap` LOGICAL points of the view
// under the keyboard (its frame's overlap with the keyboard frame, window
// coordinates): the subtree is laid out to the view's size less that overlap.
// A zero size or a NULL layer withdraws the surface instead and reports it not
// ready. Never dereferences the handle, so
// it is safe from layoutSubviews at any time. The layer must stay alive until
// frust_hosted_take_released hands it back (or frust_destroy returns).
void  frust_hosted_surface_changed(
    void *handle, uint64_t surface_id, void *layer, uint32_t width, uint32_t height,
    float scale, float keyboard_overlap
);
// frust_hosted_surface_destroyed: the view left its window or was disposed.
// Withdraws its report and its surface; returns at once and never
// dereferences the handle. End the view's open gesture first. Returns 1 while
// Rust still holds the layer (a surface on it still drawing, or the layer
// queued for frust_hosted_take_released and not yet taken): a disposed view
// waits for its layer there. Returns 0 once Rust holds nothing of the layer
// (never attached, or its hand-back already taken): a disposed view may be
// released at once. A call that cannot finish answers 1, so the view waits
// rather than being freed early. A uint8_t, by the no-<stdbool.h> convention.
uint8_t frust_hosted_surface_destroyed(void *handle, uint64_t surface_id);
// frust_hosted_take_released writes up to `capacity` hosted CAMetalLayer*s
// whose surface is dropped into `layers`, oldest first, and returns how many.
// A disposed view may be released once its layer comes back; a layer of a view
// still in use (withdrawn on a window change) comes back too and is ignored.
// A layer comes back once per withdraw, never while it is attached again.
uint32_t frust_hosted_take_released(void *handle, void **layers, uint32_t capacity);
// frust_dispatch_hosted_touch: one contact on hosted surface `surface_id`'s
// view, delivered at once (never resampled). `phase` is frust_dispatch_touch's
// ABI (0 began, 1 moved, 2 ended, 3 cancelled); `x`/`y` are LOGICAL points
// local to the hosted view. The scroll that pass consumed (logical points,
// positive toward the content's end) is written to `consumed_x`/`consumed_y`
// (each may be NULL); initialise them, they are left untouched on failure.
void  frust_dispatch_hosted_touch(
    void *handle, uint64_t surface_id, uint32_t phase, float x, float y,
    float *consumed_x, float *consumed_y
);
// frust_hosted_init_accessibility attaches an AccessKit adapter of its own to
// the hosted view (pass the FrustHostedSurfaceView pointer as `view`) before it
// is first shown; it vends exactly that surface's nodes, with frames in the
// view's own coordinates. frust_hosted_drop_accessibility removes it before
// the view is let go. A null handle or view is a no-op.
void  frust_hosted_init_accessibility(void *handle, uint64_t surface_id, void *view);
void  frust_hosted_drop_accessibility(void *handle, uint64_t surface_id);

#endif /* FRUST_FFI_H */
