//! Mouse-pointer path contract, checked on the host.
//!
//! The `app` and `jni_glue` modules are Android-only and the JNI exports are
//! hand-written, so this file pins on the source what a host build cannot
//! reach: each export's home and signature, the FFI codes shared with
//! `frust_shell_common::mouse_pointer`, and that the mouse entries deliver a
//! mouse-identity event directly, latch the frame gate, and leave the touch
//! path untouched.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/jni_glue.rs");
const INPUT: &str = include_str!("../src/app/input.rs");
const COMMON: &str = include_str!("../../frust-shell-common/src/mouse_pointer.rs");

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
    for entry in ["fn mouse_hover(", "fn mouse_button(", "fn mouse_scroll("] {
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
