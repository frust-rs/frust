//! Source-scan contract for the iOS pen contact, because no cargo gate compiles
//! the C header, the Swift package or the iOS-only `app` module. Pins the
//! `frust_dispatch_contact` export and declaration, the tool codes on both
//! sides, what the Swift view reads off a `UITouch`, and that a pen is sent
//! past the touch resampler.

use std::fs;
use std::path::Path;

const HEADER: &str = "platform/ios/FrustEmbedding/Sources/CFrustFFI/include/frust_ffi.h";
const VIEW: &str = "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustView.swift";
const CONTROLLER: &str =
    "platform/ios/FrustEmbedding/Sources/FrustEmbedding/FrustViewController.swift";

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// `src` without its comment lines.
fn code(src: &str) -> String {
    src.lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn squash(src: &str) -> String {
    src.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The brace-matched body following the first occurrence of `signature`.
fn body<'a>(src: &'a str, signature: &str) -> &'a str {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("`{signature}` not found"));
    let open = start + src[start..].find('{').expect("opening brace");
    let mut depth = 0usize;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open..open + i + 1];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced braces after `{signature}`");
}

fn assert_has(haystack: &str, needle: &str, why: &str) {
    assert!(haystack.contains(needle), "{why}: missing `{needle}`");
}

#[test]
fn the_header_declares_the_contact_entry_beside_the_touch_one() {
    let header = squash(&code(&read(HEADER)));
    for declaration in [
        "void frust_dispatch_contact(void *handle, uint32_t phase, uint32_t pointer_id, float x, float y, uint32_t tool, float pressure, float tilt, float orientation);",
        "void frust_dispatch_touch(void *handle, uint32_t phase, uint32_t pointer_id, float x, float y);",
    ] {
        assert_has(&header, declaration, "frust_ffi.h");
    }
}

#[test]
fn the_macro_exports_the_contact_entry() {
    let lib = code(&read("src/lib.rs"));
    let signature = "pub unsafe extern \"C\" fn frust_dispatch_contact(";
    let at = lib.find(signature).expect("lib.rs macro exports it");
    let head = squash(&lib[at..at + lib[at..].find('{').unwrap()]);
    assert_has(
        &head,
        "handle: *mut ::core::ffi::c_void, phase: u32, pointer_id: u32, x: f32, y: f32, tool: u32, pressure: f32, tilt: f32, orientation: f32, )",
        "parameters",
    );
    assert!(
        squash(&lib[..at]).ends_with("#[cfg(target_os = \"ios\")] #[unsafe(no_mangle)]"),
        "an unmangled iOS-only export"
    );
    assert_has(
        &squash(body(&lib, signature)),
        "$crate::ffi_glue::dispatch_contact( handle, phase, pointer_id, x, y, tool, pressure, tilt, orientation, )",
        "forwards to the glue",
    );
}

#[test]
fn both_glue_entries_share_one_guarded_path() {
    let glue = code(&read("src/ffi_glue.rs"));
    let contact = squash(body(&glue, "pub unsafe fn dispatch_contact("));
    for needle in [
        "guard(\"frust_dispatch_contact\"",
        "pump_reactive();",
        "handle_mut(handle)",
        "IosAppHandle::contact_details(tool, pressure, tilt, orientation)",
        "app.dispatch_touch(touch_phase, pointer_id, x, y, details);",
    ] {
        assert_has(&contact, needle, "dispatch_contact");
    }
    let touch = squash(body(&glue, "pub unsafe fn dispatch_touch("));
    for needle in [
        "let finger = IosAppHandle::TOOL_FINGER;",
        "dispatch_contact( handle, phase, pointer_id, x, y, finger, -1.0, f32::NAN, f32::NAN, )",
    ] {
        assert_has(
            &touch,
            needle,
            "the old entry is a finger reporting nothing",
        );
    }
}

#[test]
fn the_tool_codes_agree_on_both_sides() {
    let input = code(&read("src/app/input.rs"));
    let swift = code(&read(VIEW));
    let codes = squash(body(&swift, "enum FrustContactCode"));
    for (rust, swift_name, value) in [("TOOL_FINGER", "finger", 0), ("TOOL_PEN", "pen", 1)] {
        assert_has(
            &input,
            &format!("const {rust}: u32 = {value};"),
            "Rust code",
        );
        assert_has(
            &codes,
            &format!("static let {swift_name}: UInt32 = {value}"),
            "Swift code",
        );
    }
    assert_eq!(
        codes.matches("static let").count(),
        2,
        "no third Swift code"
    );
    assert_has(
        &squash(&read(HEADER)),
        "0 = finger, 1 = pen; 2 is reserved for an eraser",
        "frust_ffi.h documents the codes",
    );
}

#[test]
fn the_view_reads_a_pencil_as_flutter_does() {
    let view = code(&read(VIEW));
    let contact = squash(body(
        &view,
        "private static func contact(for touch: UITouch)",
    ));
    for needle in [
        "guard touch.type == .pencil else {",
        "tool: FrustContactCode.finger, pressure: -1, tilt: .nan, orientation: .nan",
        "var pressure: Float = -1",
        "if touch.maximumPossibleForce > 0 {",
        "min(max(touch.force / touch.maximumPossibleForce, 0), 1)",
        ".pi / 2 - touch.altitudeAngle",
        "touch.azimuthAngle(in: nil) - .pi / 2",
        "if orientation <= -.pi { orientation += 2 * .pi } else if orientation > .pi { orientation -= 2 * .pi }",
        "tool: FrustContactCode.pen",
    ] {
        assert_has(&contact, needle, "contact(for:)");
    }
    assert_has(
        &squash(body(&view, "private func forward(")),
        "onTouch?(phase, touchSlot, touch.location(in: self), Self.contact(for: touch))",
        "every forwarded contact carries what was read",
    );
}

#[test]
fn the_controller_sends_every_contact_through_the_new_entry() {
    let ctl = code(&read(CONTROLLER));
    assert_has(
        &squash(body(&ctl, "forgeView.onTouch = {")),
        "frust_dispatch_contact( handle, phase, slot, Float(location.x), Float(location.y), contact.tool, contact.pressure, contact.tilt, contact.orientation)",
        "onTouch",
    );
    assert!(!ctl.contains("frust_dispatch_touch("));
}

#[test]
fn neither_coalesced_nor_predicted_touches_are_read() {
    for rel in [VIEW, CONTROLLER] {
        let src = code(&read(rel));
        for unread in [
            "coalescedTouches",
            "predictedTouches",
            "touchesEstimatedPropertiesUpdated",
        ] {
            assert!(!src.contains(unread), "{rel} reads `{unread}`");
        }
    }
}

#[test]
fn a_pen_is_sent_past_the_resampler() {
    let input = code(&read("src/app/input.rs"));
    assert_has(
        &squash(body(&input, "fn is_resampled(")),
        "resampler_enabled && tool != PointerTool::Pen",
        "a pen is never resampled",
    );
    let dispatch = squash(body(&input, "fn dispatch_touch("));
    assert_has(
        &dispatch,
        "if is_resampled(details.tool, self.resampler.is_enabled()) {",
        "the branch",
    );
    assert_has(
        &dispatch,
        "direct_event(pointer_id, contact, details)",
        "the direct branch",
    );
    assert_eq!(
        input.matches("self.resampler.push(").count(),
        1,
        "the branch above is the only way into a lane"
    );
    let direct = squash(body(&input, "fn direct_event("));
    assert_has(
        &direct,
        "if details.tool == PointerTool::Pen { InputEvent::PointerContactDetailed {",
        "a pen carries its details",
    );
    assert_has(
        &direct,
        "} else { InputEvent::PointerContact { pointer_id, event } }",
        "a finger is unchanged",
    );
}

#[test]
fn buffered_finger_samples_go_ahead_of_a_pen() {
    let input = code(&read("src/app/input.rs"));
    let dispatch = squash(body(&input, "fn dispatch_touch("));
    let (buffered, direct) = dispatch.split_once("} else {").expect("two branches");
    assert_has(buffered, "self.resampler.push(", "a finger is buffered");
    let (before, _) = direct
        .split_once("app.event(&event)")
        .expect("the direct event");
    assert_has(
        before,
        "self.pointer_scratch.clear(); self.resampler.flush(&mut self.pointer_scratch); self.dispatch_pointer_scratch();",
        "the pending samples go first",
    );
    assert_eq!(input.matches("self.resampler.flush(").count(), 1);

    let helper = squash(body(&input, "fn dispatch_pointer_scratch("));
    assert_eq!(helper.matches("under_root_owner(").count(), 1);
    assert_has(
        &helper,
        "for sample in scratch { let _ = app.event(&InputEvent::PointerContact { pointer_id: sample.pointer_id, event: sample.event, }); }",
        "one plain contact per sample",
    );
    assert_has(
        &squash(&code(&read("src/app/frame.rs"))),
        "self.resampler .resample(now_nanos, &mut self.pointer_scratch); self.dispatch_pointer_scratch();",
        "the frame drain delivers through the same helper",
    );
}

#[test]
fn a_pen_reads_the_latest_tick_as_its_event_time() {
    let input = code(&read("src/app/input.rs"));
    let dispatch = squash(body(&input, "fn dispatch_touch("));
    let stamp = "} else { if let Some(tick) = self.last_frame_time_nanos { self.app.advance_input_time(FrameTime::from_nanos(tick)); }";
    let (before, after) = dispatch
        .split_once(stamp)
        .expect("the direct branch opens with the clock");
    assert_has(before, "self.resampler.push(", "after the buffered branch");
    assert_has(after, "self.dispatch_pointer_scratch();", "flushed samples");
    assert_has(after, "app.event(&event)", "the direct event");
    // A skipped frame still records its tick, so an idle app's is current.
    let frame = squash(&code(&read("src/app/frame.rs")));
    let (until_skip, _) = frame
        .split_once("self.frame_gate.decide_paced(inputs, pacing).is_skip()")
        .expect("the skip");
    assert_has(
        until_skip,
        "self.last_frame_time_nanos.replace(timestamp_ns)",
        "recorded ahead of the skip",
    );
}
