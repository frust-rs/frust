//! Mouse-pointer path contract, checked on the host.
//!
//! The `app` and `jni_glue` modules are Android-only and the JNI exports are
//! hand-written, so this file pins on the source what a host build cannot
//! reach: each export's home and signature, the FFI codes shared with
//! `frust_shell_common::mouse_pointer`, and that the mouse entries deliver a
//! mouse-identity event directly, latch the frame gate, and leave the touch
//! path untouched, and that a surface loss ends held buttons. No cargo gate compiles the Kotlin view either, so the
//! second half pins `FrustSurfaceView`'s side: the external declarations, the
//! mouse-tool diversion ahead of the touch path, the work a mouse press keeps,
//! a cancelled contact's cancel phase, the teardown reset, and the hover
//! routing that leaves touch exploration to accessibility.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/jni_glue.rs");
const INPUT: &str = include_str!("../src/app/input.rs");
const SURFACE: &str = include_str!("../src/app/surface.rs");
const COMMON: &str = include_str!("../../frust-shell-common/src/mouse_pointer.rs");
const KOTLIN: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);

/// `source` with every comment-only line dropped (`//`, `/*` and `*` lines).
fn code(source: &str) -> String {
    source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `source` with all runs of whitespace collapsed to one space.
fn squash(source: &str) -> String {
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text from the first occurrence of `signature` to the end of the brace
/// block that follows it.
fn block<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("`{signature}` not found"));
    let open = start + source[start..].find('{').expect("block opens");
    let mut depth = 0usize;
    for (offset, ch) in source[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..open + offset + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unterminated block after `{signature}`");
}

fn assert_has(haystack: &str, needle: &str, why: &str) {
    assert!(haystack.contains(needle), "{why}: missing `{needle}`");
}

/// The offset of `needle` in `haystack`, or a panic naming it.
fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

/// The Kotlin view without comment lines, whitespace collapsed.
fn view() -> String {
    squash(&code(KOTLIN))
}

/// Each export: its Java method name, the Rust parameters after the handle, and
/// the body function it forwards to.
const EXPORTS: &[(&str, &str, &str)] = &[
    (
        "nativeOnMouseHover",
        "handle: jlong, x: jfloat, y: jfloat, )",
        "native_mouse_hover(handle, x, y)",
    ),
    (
        "nativeOnMouseButton",
        "handle: jlong, phase: jint, button: jint, x: jfloat, y: jfloat, )",
        "native_mouse_button(handle, phase, button, x, y)",
    ),
    (
        "nativeOnMouseScroll",
        "handle: jlong, x: jfloat, y: jfloat, dx: jfloat, dy: jfloat, )",
        "native_mouse_scroll(handle, x, y, dx, dy)",
    ),
    (
        "nativeOnMouseZoom",
        "handle: jlong, x: jfloat, y: jfloat, steps: jfloat, )",
        "native_mouse_zoom(handle, x, y, steps)",
    ),
    (
        "nativeOnMouseLeft",
        "handle: jlong, )",
        "native_mouse_left(handle)",
    ),
];

#[test]
fn the_exports_are_hand_written_in_the_glue() {
    let glue = code(GLUE);
    let lib = code(LIB);
    for (name, params, forward) in EXPORTS {
        let signature = format!("pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_{name}<");
        let export = squash(block(&glue, &signature));
        let at = glue.find(&signature).unwrap();
        assert!(
            glue[..at].trim_end().ends_with("#[unsafe(no_mangle)]"),
            "{name} is exported unmangled"
        );
        assert_has(&export, params, name);
        assert_has(&export, forward, name);
        assert!(
            !lib.contains(name),
            "lib.rs must not declare {name}: it is hand-written in the glue"
        );
    }
}

#[test]
fn every_body_is_guarded_pumps_and_reaches_the_live_handle() {
    let glue = code(GLUE);
    for (body, entry) in [
        ("fn native_mouse_hover(", "app.mouse_hover(x, y)"),
        (
            "fn native_mouse_button(",
            "app.mouse_button(phase, button, x, y)",
        ),
        ("fn native_mouse_scroll(", "app.mouse_scroll(x, y, dx, dy)"),
        ("fn native_mouse_zoom(", "app.mouse_zoom(x, y, steps)"),
        ("fn native_mouse_left(", "app.mouse_left()"),
    ] {
        let body_src = squash(block(&glue, body));
        assert_has(&body_src, "guard(\"nativeOnMouse", body);
        assert_has(&body_src, "pump_reactive_runtime();", body);
        assert_has(&body_src, "handle_mut(handle)", body);
        assert_has(&body_src, entry, body);
    }
}

#[test]
fn button_codes_decode_through_the_shared_tables() {
    let body = squash(block(&code(GLUE), "fn native_mouse_button("));
    assert_has(&body, "mouse_phase_from_code", "phase decode");
    assert_has(&body, "mouse_button_from_code", "button decode");
    let common = squash(&code(COMMON));
    for arm in [
        "0 => Some(PointerPhase::Down)",
        "1 => Some(PointerPhase::Up)",
        "2 => Some(PointerPhase::Cancel)",
        "0 => Some(PointerButton::Primary)",
        "1 => Some(PointerButton::Secondary)",
        "2 => Some(PointerButton::Middle)",
    ] {
        assert_has(&common, arm, "the documented FFI codes");
    }
}

#[test]
fn mouse_entries_deliver_directly_and_latch_the_frame_gate() {
    let input = code(INPUT);
    let dispatch = squash(block(&input, "fn dispatch_mouse("));
    assert_has(
        &dispatch,
        "self.events_since_last_frame = true;",
        "frame latch",
    );
    assert_has(
        &dispatch,
        "under_root_owner(|| app.event(&event))",
        "owner wrap",
    );
    for entry in [
        "fn mouse_hover(",
        "fn mouse_button(",
        "fn mouse_scroll(",
        "fn mouse_zoom(",
        "fn mouse_left(",
        "fn dispatch_mouse(",
    ] {
        let body = block(&input, entry);
        for touch_only in ["resampler", "PointerContact", "touch_slots"] {
            assert!(
                !body.contains(touch_only),
                "{entry} must not use the touch path's `{touch_only}`"
            );
        }
    }
    let button = squash(block(&input, "fn mouse_button("));
    assert_has(
        &button,
        "self.app.is_pointer_captured()",
        "secondary latch input",
    );
    let left = squash(block(&input, "fn mouse_left("));
    assert_has(
        &left,
        "if self.app.pointer_left() {",
        "frame only when a hover ended",
    );
}

#[test]
fn mouse_coordinates_are_divided_by_the_density() {
    let input = code(INPUT);
    let logical = squash(block(&input, "fn mouse_logical("));
    assert_has(
        &logical,
        "sanitize_scale(self.scale)",
        "the touch path's scale",
    );
    for entry in [
        "fn mouse_hover(",
        "fn mouse_button(",
        "fn mouse_scroll(",
        "fn mouse_zoom(",
    ] {
        assert_has(block(&input, entry), "self.mouse_logical(x, y)", entry);
    }
    assert_has(
        block(&input, "fn mouse_scroll("),
        "self.mouse_logical(dx, dy)",
        "scroll deltas are physical px too",
    );
}

#[test]
fn the_touch_path_still_feeds_the_resampler() {
    let input = code(INPUT);
    let touch = block(&input, "fn dispatch_touch(");
    assert_has(touch, "self.resampler.push(", "touch is resampled");
    assert_has(touch, "InputEvent::PointerContact", "touch is a contact");
}

#[test]
fn the_view_declares_each_mouse_external() {
    let view = view();
    for declaration in [
        "private external fun nativeOnMouseHover(handle: Long, x: Float, y: Float)",
        "private external fun nativeOnMouseButton(handle: Long, phase: Int, button: Int, x: Float, y: Float)",
        "private external fun nativeOnMouseScroll(handle: Long, x: Float, y: Float, dx: Float, dy: Float)",
        "private external fun nativeOnMouseZoom(handle: Long, x: Float, y: Float, steps: Float)",
        "private external fun nativeOnMouseLeft(handle: Long)",
    ] {
        assert_has(&view, declaration, "the JNI export's Kotlin twin");
    }
}

#[test]
fn the_view_button_codes_match_the_shared_tables() {
    let view = view();
    for constant in [
        "private const val MOUSE_PHASE_DOWN = 0",
        "private const val MOUSE_PHASE_UP = 1",
        "private const val MOUSE_PHASE_CANCEL = 2",
        "private const val MOUSE_BUTTON_PRIMARY = 0",
        "private const val MOUSE_BUTTON_SECONDARY = 1",
        "private const val MOUSE_BUTTON_MIDDLE = 2",
    ] {
        assert_has(&view, constant, "the FFI codes `mouse_pointer` decodes");
    }
    let codes = squash(block(&code(KOTLIN), "private fun mouseButtonCode("));
    assert_has(
        &codes,
        "MotionEvent.BUTTON_SECONDARY -> MOUSE_BUTTON_SECONDARY",
        "secondary",
    );
    assert_has(
        &codes,
        "MotionEvent.BUTTON_TERTIARY -> MOUSE_BUTTON_MIDDLE",
        "tertiary is middle",
    );
    assert_has(&codes, "else -> MOUSE_BUTTON_PRIMARY", "primary");
}

#[test]
fn mouse_tool_contacts_are_diverted_before_the_touch_path() {
    let touch = squash(block(&code(KOTLIN), "override fun onTouchEvent("));
    let bypass = at(&touch, "forwardTarget.dispatchTouchEvent(copy)");
    let divert = at(
        &touch,
        "if (isMouseContact(event)) { return dispatchMouseContact(event) }",
    );
    let first_touch = at(&touch, "forwardContact(event, ");
    assert!(
        bypass < divert,
        "a mouse click still honours the platform-view bypass"
    );
    assert!(
        divert < first_touch,
        "a mouse contact never reaches the touch entries"
    );
    let contact = squash(block(&code(KOTLIN), "private fun isMouseContact("));
    assert_has(
        &contact,
        "event.getToolType(event.actionIndex) == MotionEvent.TOOL_TYPE_MOUSE",
        "mouse tool type only",
    );
    let dispatch = squash(block(&code(KOTLIN), "private fun dispatchMouseContact("));
    assert!(
        !["nativeOnTouch", "nativeOnContact", "forwardContact"]
            .iter()
            .any(|entry| dispatch.contains(entry)),
        "the mouse contact never forwards a touch"
    );
    assert_has(
        &dispatch,
        "MotionEvent.ACTION_MOVE -> nativeOnMouseHover(handle, event.x, event.y)",
        "a held-button move is a hover (a drag on the Rust side)",
    );
}

#[test]
fn the_finger_touch_path_and_its_bypass_are_unchanged() {
    let touch = squash(block(&code(KOTLIN), "override fun onTouchEvent("));
    for line in [
        "platformViewForwardTarget = platformViewHost?.interactiveTargetAt(event.x, event.y)",
        "platformViewForwardTarget = null",
        "forwardContact(event, 0, event.actionIndex)",
        "forwardContact(event, 1, i)",
        "forwardContact(event, if (liftCanceled) 3 else 2, event.actionIndex)",
        "forwardContact(event, 3, i)",
        "pollImeAfterDispatch(touchUp = isTap)",
    ] {
        assert_has(&touch, line, "touch path");
    }
    assert_has(
        &squash(block(&code(KOTLIN), "private fun forwardContact(")),
        "nativeOnContact( handle, action, event.getPointerId(index), event.getX(index), \
         event.getY(index),",
        "each contact carries its own id and position",
    );
}

#[test]
fn a_mouse_press_keeps_the_focus_modifier_and_ime_work() {
    let source = code(KOTLIN);
    let dispatch = squash(block(&source, "private fun dispatchMouseContact("));
    let down = at(&dispatch, "MotionEvent.ACTION_DOWN -> {");
    let focus = at(&dispatch, "ensureViewFocus()");
    let modifiers = at(&dispatch, "forwardMouseModifiers(event)");
    let buttons = at(&dispatch, "val released = syncMouseButtons(event)");
    let poll = at(&dispatch, "pollImeAfterDispatch(touchUp = click)");
    assert!(
        down < focus && focus < buttons,
        "the press focuses the view first"
    );
    assert!(
        down < modifiers && modifiers < buttons,
        "the modifiers reach the tree before the press"
    );
    assert!(buttons < poll, "the IME is polled after the dispatch");
    let forward = squash(block(&source, "private fun forwardMouseModifiers("));
    assert_has(
        &forward,
        "nativeOnKey(handle, KEY_ACTION_MODIFIERS, 0, 0, 0, event.metaState, 0)",
        "the touch path's modifier push",
    );
    assert_has(
        &forward,
        "lastSentMetaState = event.metaState",
        "deduplicated",
    );
    let generic = squash(block(&source, "override fun onGenericMotionEvent("));
    assert_has(
        &generic,
        "pollImeAfterDispatch(touchUp = isMouseClick(event, released))",
        "a press/release action polls the IME too",
    );
}

#[test]
fn each_button_change_is_forwarded_once() {
    let sync = squash(block(&code(KOTLIN), "private fun syncMouseButtons("));
    assert_has(
        &sync,
        "val released = mouseButtonsSent and held.inv()",
        "release diff",
    );
    assert_has(
        &sync,
        "val pressed = held and mouseButtonsSent.inv()",
        "press diff",
    );
    assert_has(&sync, "mouseButtonsSent = held", "the ledger advances");
    assert_has(
        &sync,
        "nativeOnMouseButton(handle, releasePhase, mouseButtonCode(button), event.x, event.y)",
        "release",
    );
    assert_has(
        &sync,
        "for (button in MOUSE_BUTTONS) {",
        "the buttons are the companion constant",
    );
    assert!(!sync.contains("intArrayOf("), "no per-call button array");
    let view = view();
    assert_has(
        &view,
        "private val MOUSE_BUTTONS = intArrayOf(MotionEvent.BUTTON_PRIMARY, MotionEvent.BUTTON_SECONDARY, MotionEvent.BUTTON_TERTIARY)",
        "hoisted to the companion",
    );
    assert_has(
        &sync,
        "nativeOnMouseButton(handle, MOUSE_PHASE_DOWN, mouseButtonCode(button), event.x, event.y)",
        "press",
    );
    assert_has(
        &sync,
        "if (!mouseContactDown) held = held and mouseButtonsSent",
        "no press outside a contact",
    );
    let generic = squash(block(&code(KOTLIN), "override fun onGenericMotionEvent("));
    assert_has(
        &generic,
        "MotionEvent.ACTION_BUTTON_PRESS, MotionEvent.ACTION_BUTTON_RELEASE -> if (isMouseContact(event)) {",
        "button actions use the contact's own predicate",
    );
    assert_has(
        &generic,
        "val released = syncMouseButtons(event)",
        "the shared ledger",
    );
}

#[test]
fn hover_routes_ahead_of_the_accessibility_listener() {
    let source = code(KOTLIN);
    let view = squash(&source);
    assert!(
        !view.contains("override fun onHoverEvent("),
        "an onHoverEvent override sits behind the accessibility listener"
    );
    assert!(
        !view.contains("setOnHoverListener("),
        "the accessibility adapter's hover listener must not be replaced"
    );
    let dispatch = squash(block(&source, "override fun dispatchGenericMotionEvent("));
    assert_has(
        &dispatch,
        "if (handle != 0L && isMousePointer(event)) {",
        "only a mouse pointer is taken",
    );
    assert_has(
        &dispatch,
        "MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> { nativeOnMouseHover(handle, event.x, event.y) super.dispatchGenericMotionEvent(event) return true }",
        "enter and move hover, still offered to the listener",
    );
    let exit = &dispatch[at(&dispatch, "MotionEvent.ACTION_HOVER_EXIT -> {")..];
    assert_has(
        exit,
        "if (event.buttonState and MOUSE_BUTTON_MASK == 0) { nativeOnMouseLeft(handle) }",
        "hover exit ends the hover unless a button is held",
    );
    assert_has(
        exit,
        "super.dispatchGenericMotionEvent(event)",
        "exit still offered to the listener",
    );
    assert!(
        dispatch
            .trim_end_matches('}')
            .trim_end()
            .ends_with("return super.dispatchGenericMotionEvent(event)"),
        "anything else falls through untouched"
    );
}

#[test]
fn finger_tool_hover_is_not_consumed() {
    let pointer = squash(block(&code(KOTLIN), "private fun isMousePointer("));
    assert_has(
        &pointer,
        "if (tool == MotionEvent.TOOL_TYPE_MOUSE) return true",
        "mouse tool",
    );
    assert_has(
        &pointer,
        "if (tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER) return false",
        "a stylus hover stays the platform's",
    );
    assert_has(
        &pointer,
        "return event.isFromSource(InputDevice.SOURCE_MOUSE)",
        "a finger tool counts only from the mouse source (a trackpad), never the touchscreen",
    );
    assert!(
        !pointer.contains("TOOL_TYPE_FINGER"),
        "a finger tool type alone never makes a mouse pointer"
    );
}

#[test]
fn a_wheel_down_grows_the_scroll_offset() {
    let scroll = squash(block(&code(KOTLIN), "private fun dispatchMouseScroll("));
    assert_has(
        &scroll,
        "val dy = -event.getAxisValue(MotionEvent.AXIS_VSCROLL) * config.scaledVerticalScrollFactor",
        "AXIS_VSCROLL is positive for wheel-up, so it is negated",
    );
    assert_has(
        &scroll,
        "val dx = event.getAxisValue(MotionEvent.AXIS_HSCROLL) * config.scaledHorizontalScrollFactor",
        "AXIS_HSCROLL is positive toward the right",
    );
    assert_has(
        &scroll,
        "nativeOnMouseScroll(handle, event.x, event.y, dx, dy)",
        "at the event position",
    );
    let generic = squash(block(&code(KOTLIN), "override fun onGenericMotionEvent("));
    assert_has(
        &generic,
        "MotionEvent.ACTION_SCROLL -> if (isMousePointer(event)) { dispatchMouseScroll(event) return true }",
        "a mouse or trackpad scroll",
    );
}

#[test]
fn a_ctrl_wheel_zooms_instead_of_scrolling() {
    let scroll = squash(block(&code(KOTLIN), "private fun dispatchMouseScroll("));
    let slot = at(&scroll, "forwardGenericToPlatformView(target, event)");
    let ctrl = at(
        &scroll,
        "if (event.metaState and KeyEvent.META_CTRL_ON != 0) {",
    );
    let wheel = at(&scroll, "nativeOnMouseScroll(");
    assert!(
        slot < ctrl && ctrl < wheel,
        "a native slot keeps its event, then Ctrl is checked before any scroll"
    );
    let zoom = squash(block(
        &code(KOTLIN),
        "if (event.metaState and KeyEvent.META_CTRL_ON != 0)",
    ));
    assert_has(
        &zoom,
        "val steps = event.getAxisValue(MotionEvent.AXIS_VSCROLL) if (steps == 0f) return forwardMouseModifiers(event) nativeOnMouseZoom(handle, event.x, event.y, steps) return }",
        "raw wheel steps, then out without scrolling",
    );
}

#[test]
fn a_cancelled_contact_sends_cancel_and_never_clicks() {
    let source = code(KOTLIN);
    let sync = squash(block(&source, "private fun syncMouseButtons("));
    assert_has(
        &sync,
        "val releasePhase = if (event.actionMasked == MotionEvent.ACTION_CANCEL) MOUSE_PHASE_CANCEL else MOUSE_PHASE_UP",
        "ACTION_CANCEL releases as cancel, never up",
    );
    let click = squash(block(&source, "private fun isMouseClick("));
    assert_has(
        &click,
        "event.actionMasked != MotionEvent.ACTION_CANCEL &&",
        "a cancelled press is never a click",
    );
    let dispatch = squash(block(&source, "private fun dispatchMouseContact("));
    assert_has(
        &dispatch,
        "MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {}",
        "the contact's cancel reaches the button sync",
    );
    assert!(
        !KOTLIN.contains("a release is the only way to end the tree's capture"),
        "the capture ends on Up or Cancel alike"
    );
}

#[test]
fn the_surface_destroyed_path_ends_held_mouse_buttons_before_the_surface_goes() {
    let glue = squash(block(&code(GLUE), "fn native_on_surface_destroyed("));
    assert_has(
        &glue,
        "if let Some(app) = unsafe { handle_mut(handle) } { app.destroy_surface(); }",
        "only a live handle reaches the Rust body",
    );
    let surface = squash(block(&code(SURFACE), "pub(crate) fn destroy_surface("));
    let cancel = at(&surface, "self.cancel_held_mouse_buttons();");
    for teardown in ["match &mut self.executor {", "self.window = None;"] {
        assert!(
            cancel < at(&surface, teardown),
            "the held buttons end before `{teardown}`"
        );
    }
    let input = code(INPUT);
    let entry = squash(block(&input, "pub(crate) fn cancel_held_mouse_buttons("));
    assert_has(
        &entry,
        "for event in self.mouse.cancel_held() { self.dispatch_mouse(Some(event)); }",
        "each cancel goes through the path `mouse_button` uses",
    );
    assert_has(
        &squash(block(&input, "fn mouse_button(")),
        "self.dispatch_mouse(event);",
        "`mouse_button` dispatches through the same helper",
    );
    let common = squash(&code(COMMON));
    assert_has(
        &common,
        "pub fn cancel_held(&mut self) -> Vec<InputEvent> {",
        "the shared adapter owns the held-button state",
    );
    assert_has(
        &common,
        "(&mut self.primary_down_delivered, PointerButton::Primary),",
        "the primary press is cancelled too",
    );
}

#[test]
fn teardown_forgets_the_mouse_button_ledger() {
    let source = code(KOTLIN);
    let forget = squash(block(&source, "private fun forgetMouseButtons("));
    for reset in [
        "mouseButtonsSent = 0",
        "mouseContactDown = false",
        "mouseContactHadButtons = false",
    ] {
        assert_has(&forget, reset, "the whole ledger");
    }
    for teardown in ["override fun surfaceDestroyed(", "fun onDestroy()"] {
        let body = squash(block(&source, teardown));
        assert_has(&body, "lastImeFocusHolderEpoch = null", teardown);
        assert_has(&body, "forgetMouseButtons()", teardown);
    }
}
