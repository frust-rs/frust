//! Pen and palm-cancel contract of the Android touch path, checked on the host.
//!
//! `app` and `jni_glue` are Android-only and no cargo gate compiles the Kotlin
//! view, so this file pins on the source: `nativeOnContact`'s declaration and
//! export, what the touch path reads per pointer, the tool numbers both sides
//! share, the stylus's way around the resampler, and the cancel a rejected
//! lift becomes. `app/input.rs`'s unit tests are type-checked for Android but
//! never run on a host, so the details mapping is pinned here too. Nothing here
//! says what a real pen or palm reports.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/jni_glue.rs");
const INPUT: &str = include_str!("../src/app/input.rs");
const FRAME: &str = include_str!("../src/app/frame.rs");
const KOTLIN: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);

/// `source` without comment-only lines, whitespace runs collapsed to one space.
fn code(source: &str) -> String {
    source
        .lines()
        .map(str::trim_start)
        .filter(|line| !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*')))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text from `signature` to the end of the brace block that follows it.
fn block<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = at(source, signature);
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

/// The offset of `needle` in `haystack`, or a panic naming it.
fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

fn assert_has(haystack: &str, needle: &str) {
    assert!(haystack.contains(needle), "missing `{needle}`");
}

#[test]
fn the_contact_entry_has_one_signature_on_both_sides() {
    assert_has(
        &code(KOTLIN),
        "private external fun nativeOnContact( handle: Long, action: Int, pointerId: Int, \
         x: Float, y: Float, tool: Int, pressure: Float, tilt: Float, orientation: Float, )",
    );
    // The old entry stays exported and declared.
    assert_has(
        &code(KOTLIN),
        "private external fun nativeOnTouch(handle: Long, action: Int, pointerId: Int, \
         x: Float, y: Float)",
    );
    let lib = code(LIB);
    let export = block(
        &lib,
        "Java_dev_frust_FrustSurfaceView_nativeOnContact<'local>(",
    );
    assert_has(
        export,
        "handle: $crate::__jni::jlong, action: $crate::__jni::jint, \
         pointer_id: $crate::__jni::jint, x: $crate::__jni::jfloat, y: $crate::__jni::jfloat, \
         tool: $crate::__jni::jint, pressure: $crate::__jni::jfloat, \
         tilt: $crate::__jni::jfloat, orientation: $crate::__jni::jfloat, )",
    );
    assert_has(
        export,
        "$crate::jni_glue::native_on_contact( handle, action, pointer_id, x, y, tool, pressure, \
         tilt, orientation, )",
    );
    let glue = code(GLUE);
    let body = block(&glue, "pub fn native_on_contact(");
    assert_has(body, "guard(\"nativeOnContact\", (), ||");
    assert!(at(body, "pump_reactive_runtime();") < at(body, "handle_mut(handle)"));
    assert_has(
        body,
        "app.dispatch_contact(phase, pointer_id, x, y, tool, pressure, tilt, orientation);",
    );
    assert_has(
        block(&glue, "pub fn native_on_touch("),
        "app.dispatch_contact(phase, pointer_id, x, y, 0, -1.0, f32::NAN, f32::NAN);",
    );
}

#[test]
fn the_touch_path_reads_each_pointer_and_no_history() {
    let kotlin = code(KOTLIN);
    let touch = block(&kotlin, "override fun onTouchEvent(");
    assert_eq!(touch.matches("forwardContact(event, ").count(), 4);
    assert!(!touch.contains("nativeOnTouch(") && !touch.contains("nativeOnContact("));

    let forward = block(&kotlin, "private fun forwardContact(");
    for needle in [
        "nativeOnContact( handle, action, event.getPointerId(index), event.getX(index), \
         event.getY(index), tool,",
        "val tool = when (event.getToolType(index)) { \
         MotionEvent.TOOL_TYPE_STYLUS -> CONTACT_TOOL_PEN \
         MotionEvent.TOOL_TYPE_ERASER -> CONTACT_TOOL_ERASER else -> CONTACT_TOOL_FINGER }",
        "val pen = tool != CONTACT_TOOL_FINGER",
        "if (pen) event.getPressure(index).coerceIn(0f, 1f) else CONTACT_NO_PRESSURE,",
        "if (pen) event.getAxisValue(MotionEvent.AXIS_TILT, index) else Float.NaN,",
        "if (pen) event.getAxisValue(MotionEvent.AXIS_ORIENTATION, index) else Float.NaN,",
    ] {
        assert_has(forward, needle);
    }
    assert!(!touch.contains("getHistorical") && !forward.contains("getHistorical"));
}

#[test]
fn the_tool_numbers_agree() {
    let kotlin = code(KOTLIN);
    for constant in [
        "const val CONTACT_TOOL_FINGER = 0",
        "const val CONTACT_TOOL_PEN = 1",
        "const val CONTACT_TOOL_ERASER = 2",
        "const val CONTACT_NO_PRESSURE = -1f",
    ] {
        assert_has(&kotlin, constant);
    }
    let input = code(INPUT);
    assert_has(&input, "const CONTACT_TOOL_PEN: i32 = 1;");
    assert_has(&input, "const CONTACT_TOOL_ERASER: i32 = 2;");
}

#[test]
fn only_a_pen_or_eraser_reports_values() {
    let input = code(INPUT);
    let details = block(&input, "fn contact_details(");
    assert_has(
        details,
        "CONTACT_TOOL_PEN => PointerTool::Pen, CONTACT_TOOL_ERASER => PointerTool::Eraser, \
         _ => return PointerDetails::new(PointerTool::Finger),",
    );
    assert_has(
        details,
        "if pressure >= 0.0 { details = details.with_pressure(pressure); }",
    );
    assert_has(
        details,
        "if !tilt.is_nan() && !orientation.is_nan() { \
         details = details.with_tilt(PenTilt { tilt, orientation }); }",
    );
}

#[test]
fn a_stylus_never_enters_the_resampler() {
    let input = code(INPUT);
    let dispatch = block(&input, "fn dispatch_touch(");
    assert_has(
        dispatch,
        "let stylus = details.tool != PointerTool::Finger; \
         if self.resampler.is_enabled() && !stylus {",
    );
    assert_eq!(input.matches("self.resampler.push(").count(), 1);
    let push = at(dispatch, "self.resampler.push(");
    let direct = push + at(&dispatch[push..], "} else { if let Some(tick)");
    assert!(direct < at(dispatch, "let event = PointerEvent {"));
    assert!(direct < at(dispatch, "InputEvent::PointerContactDetailed {"));
    assert_has(
        dispatch,
        "} else { InputEvent::PointerContact { pointer_id, event } };",
    );
    // A stylus takes a touch slot as a finger does.
    assert_has(dispatch, "let pointer_id = PointerId::touch(slot);");
}

#[test]
fn buffered_finger_samples_go_ahead_of_a_stylus() {
    let input = code(INPUT);
    let dispatch = block(&input, "fn dispatch_touch(");
    let direct = &dispatch[at(dispatch, "self.resampler.push(")..];
    let flush = at(
        direct,
        "self.pointer_scratch.clear(); \
         self.resampler.flush(&mut self.pointer_scratch); \
         self.dispatch_pointer_scratch();",
    );
    assert!(at(direct, "} else {") < flush);
    assert!(flush < at(direct, "app.event(&event)"));
    assert_eq!(input.matches("self.resampler.flush(").count(), 1);

    let helper = block(&input, "fn dispatch_pointer_scratch(");
    assert_eq!(helper.matches("under_root_owner(").count(), 1);
    assert_has(
        helper,
        "for sample in scratch { let _ = app.event(&InputEvent::PointerContact { \
         pointer_id: sample.pointer_id, event: sample.event, }); }",
    );
    // The frame drain delivers through the same helper.
    assert_has(
        &code(FRAME),
        "self.resampler .resample(now_nanos, &mut self.pointer_scratch); \
         self.dispatch_pointer_scratch();",
    );
}

#[test]
fn a_stylus_reads_the_latest_tick_as_its_event_time() {
    let input = code(INPUT);
    let dispatch = block(&input, "fn dispatch_touch(");
    let stamp = at(
        dispatch,
        "} else { if let Some(tick) = self.last_frame_time_nanos { \
         self.app.advance_input_time(FrameTime::from_nanos(tick)); }",
    );
    assert!(at(dispatch, "self.resampler.push(") < stamp);
    assert!(stamp < at(dispatch, "self.dispatch_pointer_scratch();"));
    assert!(stamp < at(dispatch, "app.event(&event)"));
    // A skipped frame still records its tick, so an idle app's is current.
    let frame = code(FRAME);
    let tick = at(
        &frame,
        "self.last_frame_time_nanos.replace(frame_time_nanos)",
    );
    assert!(tick < at(&frame, "if decision.is_skip() {"));
}

#[test]
fn a_mouse_contact_reaches_neither_touch_entry() {
    let kotlin = code(KOTLIN);
    let touch = block(&kotlin, "override fun onTouchEvent(");
    assert!(at(touch, "return dispatchMouseContact(event)") < at(touch, "forwardContact(event, "));
    let mouse = block(&kotlin, "private fun dispatchMouseContact(");
    for entry in ["nativeOnTouch", "nativeOnContact", "forwardContact"] {
        assert!(!mouse.contains(entry), "mouse path calls `{entry}`");
    }
}

#[test]
fn a_rejected_lift_is_a_cancel_and_never_a_tap() {
    let kotlin = code(KOTLIN);
    let touch = block(&kotlin, "override fun onTouchEvent(");
    assert_has(
        touch,
        "val liftCanceled = (event.flags and MotionEvent.FLAG_CANCELED) != 0",
    );
    assert_has(
        touch,
        "MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> { \
         forwardContact(event, if (liftCanceled) 3 else 2, event.actionIndex) }",
    );
    assert_has(
        touch,
        "val isTap = event.actionMasked == MotionEvent.ACTION_UP && !liftCanceled && gestureIsTap",
    );
}
