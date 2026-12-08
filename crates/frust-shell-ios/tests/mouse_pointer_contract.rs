//! Source-scan contract for the iOS mouse-pointer entries, because no cargo
//! gate compiles the C header, the Swift package or the iOS-only `app`
//! module. Pins each `frust_mouse_*` export in the `ios_app!` macro, its
//! matching declaration in `frust_ffi.h`, the glue body behind it, the FFI
//! codes the header documents, and the Swift side that feeds them: the hover
//! and scroll recognisers on `FrustView` (the hover-left guard and the pencil
//! filter included), the diversion of pointer touches away from `onTouch`, a
//! cancelled pointer touch's cancel phase, and the controller's bindings to
//! the exports.

use std::fs;
use std::path::Path;

use frust_shell_common::mouse_pointer::{mouse_button_from_code, mouse_phase_from_code};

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

/// Each entry: export name, the Rust export's parameters, the C declaration,
/// and the glue call the export forwards to.
const ENTRIES: &[(&str, &str, &str, &str)] = &[
    (
        "frust_mouse_hover",
        "handle: *mut ::core::ffi::c_void, x: f32, y: f32, )",
        "void frust_mouse_hover(void *handle, float x, float y);",
        "$crate::ffi_glue::mouse_hover(handle, x, y)",
    ),
    (
        "frust_mouse_button",
        "handle: *mut ::core::ffi::c_void, phase: u32, button: u32, x: f32, y: f32, )",
        "void frust_mouse_button(void *handle, uint32_t phase, uint32_t button, float x, float y);",
        "$crate::ffi_glue::mouse_button(handle, phase, button, x, y)",
    ),
    (
        "frust_mouse_scroll",
        "handle: *mut ::core::ffi::c_void, x: f32, y: f32, dx: f32, dy: f32, )",
        "void frust_mouse_scroll(void *handle, float x, float y, float dx, float dy);",
        "$crate::ffi_glue::mouse_scroll(handle, x, y, dx, dy)",
    ),
    (
        "frust_mouse_left",
        "handle: *mut ::core::ffi::c_void)",
        "void frust_mouse_left(void *handle);",
        "$crate::ffi_glue::mouse_left(handle)",
    ),
];

#[test]
fn the_macro_exports_every_mouse_entry() {
    let lib = code(&read("src/lib.rs"));
    for (name, params, _, forward) in ENTRIES {
        let signature = format!("pub unsafe extern \"C\" fn {name}(");
        let at = lib
            .find(&signature)
            .unwrap_or_else(|| panic!("lib.rs macro exports {name}"));
        let head = squash(&lib[at..at + lib[at..].find('{').unwrap()]);
        assert_has(&head, params, name);
        let attrs = squash(&lib[..at]);
        assert!(
            attrs.ends_with("#[cfg(target_os = \"ios\")] #[unsafe(no_mangle)]"),
            "{name} is an unmangled iOS-only export"
        );
        assert_has(&squash(body(&lib, &signature)), forward, name);
    }
}

#[test]
fn the_header_declares_every_mouse_entry() {
    let header = squash(&code(&read(HEADER)));
    for (name, _, declaration, _) in ENTRIES {
        assert_has(&header, declaration, name);
    }
}

#[test]
fn every_glue_body_is_guarded_and_reaches_the_live_handle() {
    let glue = code(&read("src/ffi_glue.rs"));
    for (glue_fn, entry) in [
        ("pub unsafe fn mouse_hover(", "app.mouse_hover(x, y)"),
        (
            "pub unsafe fn mouse_button(",
            "app.mouse_button(phase, button, x, y)",
        ),
        (
            "pub unsafe fn mouse_scroll(",
            "app.mouse_scroll(x, y, dx, dy)",
        ),
        ("pub unsafe fn mouse_left(", "app.mouse_left()"),
    ] {
        let src = squash(body(&glue, glue_fn));
        assert_has(&src, "guard(\"frust_mouse_", glue_fn);
        assert_has(&src, "pump_reactive();", glue_fn);
        assert_has(&src, "handle_mut(handle)", glue_fn);
        assert_has(&src, entry, glue_fn);
    }
    let button = squash(body(&glue, "pub unsafe fn mouse_button("));
    assert_has(&button, "mouse_phase_from_code(phase)", "phase decode");
    assert_has(&button, "mouse_button_from_code(button)", "button decode");
}

#[test]
fn the_documented_codes_match_the_shared_decoders() {
    let header = squash(&read(HEADER));
    for table in [
        "phase 0 = down, 1 = up, 2 = cancel (the press ends without a click);",
        "button 0 = primary, 1 = secondary, 2 = middle.",
    ] {
        assert_has(&header, table, "frust_ffi.h documents the codes");
    }
    // `frust-core` is not a host dependency of this crate, so compare by name.
    let phase = |code| format!("{:?}", mouse_phase_from_code(code));
    let button = |code| format!("{:?}", mouse_button_from_code(code));
    assert_eq!(phase(0), "Some(Down)");
    assert_eq!(phase(1), "Some(Up)");
    assert_eq!(phase(2), "Some(Cancel)");
    assert_eq!(phase(3), "None");
    assert_eq!(button(0), "Some(Primary)");
    assert_eq!(button(1), "Some(Secondary)");
    assert_eq!(button(2), "Some(Middle)");
    assert_eq!(button(3), "None");
}

#[test]
fn mouse_entries_bypass_the_touch_resampler() {
    let input = code(&read("src/app/input.rs"));
    for entry in [
        "fn mouse_hover(",
        "fn mouse_button(",
        "fn mouse_scroll(",
        "fn mouse_left(",
        "fn dispatch_mouse(",
    ] {
        let src = body(&input, entry);
        for touch_only in ["resampler", "PointerContact"] {
            assert!(
                !src.contains(touch_only),
                "{entry} must not use the touch path's `{touch_only}`"
            );
        }
    }
    let dispatch = squash(body(&input, "fn dispatch_mouse("));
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
    assert_has(
        &squash(body(&input, "fn dispatch_touch(")),
        "self.resampler.push(",
        "touch is still resampled",
    );
}

#[test]
fn the_view_installs_the_hover_and_scroll_recognizers() {
    let view = code(&read(VIEW));
    for init in [
        "override init(frame: CGRect)",
        "required init?(coder: NSCoder)",
    ] {
        assert_has(
            body(&view, init),
            "installPointerRecognizers()",
            "every initializer installs the recognizers",
        );
    }
    let install = squash(body(&view, "private func installPointerRecognizers("));
    for needle in [
        "let hover = UIHoverGestureRecognizer( target: self, action: #selector(pointerHovered(_:)))",
        "let scroll = UIPanGestureRecognizer( target: self, action: #selector(pointerScrolled(_:)))",
        "scroll.allowedScrollTypesMask = .all",
        "for recognizer in [hover, scroll] as [UIGestureRecognizer] {",
        "addGestureRecognizer(recognizer)",
        "pointerRecognizers = [hover, scroll]",
    ] {
        assert_has(&install, needle, "installPointerRecognizers");
    }
}

#[test]
fn the_recognizers_never_delay_or_cancel_a_touch_and_run_together() {
    let view = code(&read(VIEW));
    let install = squash(body(&view, "private func installPointerRecognizers("));
    for needle in [
        "recognizer.cancelsTouchesInView = false",
        "recognizer.delaysTouchesBegan = false",
        "recognizer.delaysTouchesEnded = false",
        "recognizer.delegate = self",
    ] {
        assert_has(
            &install,
            needle,
            "each pointer recognizer leaves touches alone",
        );
    }
    let simultaneous = squash(body(
        &view,
        "shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer",
    ));
    assert_has(
        &simultaneous,
        "pointerRecognizers.contains(gestureRecognizer) && pointerRecognizers.contains(otherGestureRecognizer)",
        "the pointer recognizers recognize simultaneously with each other",
    );
}

#[test]
fn the_scroll_recognizer_cannot_be_started_by_direct_touches() {
    let view = code(&read(VIEW));
    let install = squash(body(&view, "private func installPointerRecognizers("));
    assert_has(
        &install,
        "scroll.allowedTouchTypes = []",
        "no touch type, finger or pencil, starts the scroll recognizer",
    );
    assert_eq!(
        view.matches("allowedTouchTypes").count(),
        1,
        "nothing widens the scroll recognizer's touch types afterwards"
    );
    let scrolled = squash(body(&view, "@objc private func pointerScrolled("));
    for needle in [
        "let delta = recognizer.translation(in: self) recognizer.setTranslation(.zero, in: self)",
        "onMouseScroll?(recognizer.location(in: self), -delta.x, -delta.y)",
    ] {
        assert_has(
            &scrolled,
            needle,
            "scroll sends the per-callback delta, negated into frust's sense",
        );
    }
}

#[test]
fn hover_moves_report_the_position_and_hover_end_calls_mouse_left() {
    let view = code(&read(VIEW));
    let hovered = squash(body(&view, "@objc private func pointerHovered("));
    assert_has(
        &hovered,
        "case .began, .changed: guard !Self.isPencilHover(recognizer) else { return } mouseHovering = true onMouseHover?(recognizer.location(in: self))",
        "hover began and changed, a pencil's hover skipped",
    );
    assert_has(
        &hovered,
        "case .ended, .cancelled: guard mouseHovering, pointerButtons.isEmpty else { return } mouseHovering = false onMouseLeft?()",
        "hover end calls the mouse-left closure, never while a button is held",
    );
}

#[test]
fn pencil_hover_is_told_apart_by_the_header_documented_axes() {
    let view = code(&read(VIEW));
    let pencil = squash(body(&view, "private static func isPencilHover("));
    for needle in [
        "if #available(iOS 16.4, *), recognizer.altitudeAngle > 0 { return true }",
        "if #available(iOS 16.1, *) { return recognizer.zOffset > 0 }",
        "return false",
    ] {
        assert_has(&pencil, needle, "isPencilHover");
    }
}

#[test]
fn a_press_ending_outside_the_view_leaves() {
    let view = code(&read(VIEW));
    let pointer = squash(body(&view, "private func forwardPointer("));
    assert_has(
        &pointer,
        "if pointerButtons.isEmpty, !bounds.contains(location) { mouseHovering = false onMouseLeft?() }",
        "the hover the press paused will not resume here",
    );
}

#[test]
fn a_cancelled_pointer_touch_sends_cancel_not_up() {
    let view = code(&read(VIEW));
    let pointer = squash(body(&view, "private func forwardPointer("));
    assert_has(
        &pointer,
        "let release = phase == 3 ? FrustMouseCode.cancel : FrustMouseCode.up",
        "touchesCancelled is phase 3",
    );
    assert_has(
        &pointer,
        "for button in held.sorted() { onMouseButton?(release, button, location) }",
        "each held button ends once",
    );
}

#[test]
fn indirect_pointer_touches_are_diverted_before_on_touch() {
    let view = code(&read(VIEW));
    for (callback, phase) in [
        ("override func touchesBegan(", 0),
        ("override func touchesMoved(", 1),
        ("override func touchesEnded(", 2),
        ("override func touchesCancelled(", 3),
    ] {
        let src = squash(body(&view, callback));
        let divert =
            format!("let touches = divertPointerTouches(touches, phase: {phase}, event: event)");
        let forward = format!("forward(touches, phase: {phase})");
        let at_divert = src
            .find(&divert)
            .unwrap_or_else(|| panic!("{callback} diverts pointer touches"));
        let at_forward = src
            .find(&forward)
            .unwrap_or_else(|| panic!("{callback} forwards the remaining contacts"));
        assert!(
            at_divert < at_forward,
            "{callback}: the diversion runs before the touch path"
        );
        assert!(
            !src.contains("onTouch?("),
            "{callback} reaches onTouch only through forward"
        );
    }
    let divert = squash(body(&view, "private func divertPointerTouches("));
    for needle in [
        "for touch in touches where touch.type == .indirectPointer {",
        "contacts.remove(touch)",
        "forwardPointer(touch, phase: phase, event: event)",
        "return contacts",
    ] {
        assert_has(&divert, needle, "divertPointerTouches");
    }
    let pointer = body(&view, "private func forwardPointer(");
    assert!(
        !pointer.contains("onTouch") && !pointer.contains("slot(for:"),
        "a pointer touch never reaches the touch closure or takes a contact slot"
    );
}

#[test]
fn pointer_buttons_become_one_down_and_one_up() {
    let view = code(&read(VIEW));
    let pointer = squash(body(&view, "private func forwardPointer("));
    for needle in [
        "var pressed = Self.mouseButtons(in: event?.buttonMask)",
        "onMouseButton?(FrustMouseCode.down, button, location)",
        "onMouseHover?(location)",
        "pointerButtons.removeValue(forKey: id)",
        "for button in held.sorted() { onMouseButton?(release, button, location) }",
    ] {
        assert_has(&pointer, needle, "forwardPointer");
    }
    let buttons = squash(body(&view, "private static func mouseButtons("));
    for needle in [
        "if mask.contains(.primary) { buttons.insert(FrustMouseCode.primary) }",
        "if mask.contains(.secondary) { buttons.insert(FrustMouseCode.secondary) }",
        "if mask.contains(.button(3)) { buttons.insert(FrustMouseCode.middle) }",
    ] {
        assert_has(&buttons, needle, "UIEvent.buttonMask decode");
    }
    // The Swift codes are the ABI the header documents and the Rust glue decodes.
    let codes = squash(body(&view, "enum FrustMouseCode"));
    for needle in [
        "static let down: UInt32 = 0",
        "static let up: UInt32 = 1",
        "static let cancel: UInt32 = 2",
        "static let primary: UInt32 = 0",
        "static let secondary: UInt32 = 1",
        "static let middle: UInt32 = 2",
    ] {
        assert_has(&codes, needle, "FrustMouseCode");
    }
}

#[test]
fn the_controller_binds_the_mouse_closures_to_the_exports() {
    let ctl = code(&read(CONTROLLER));
    for (closure, call) in [
        (
            "forgeView.onMouseHover = {",
            "frust_mouse_hover(handle, Float(location.x), Float(location.y))",
        ),
        (
            "forgeView.onMouseButton = {",
            "frust_mouse_button(handle, phase, button, Float(location.x), Float(location.y))",
        ),
        (
            "forgeView.onMouseScroll = {",
            "frust_mouse_scroll( handle, Float(location.x), Float(location.y), Float(dx), Float(dy))",
        ),
        ("forgeView.onMouseLeft = {", "frust_mouse_left(handle)"),
    ] {
        let src = squash(body(&ctl, closure));
        assert_has(&src, "[weak self]", closure);
        assert_has(
            &src,
            "guard let self, let handle = self.handle else { return }",
            closure,
        );
        assert_has(&src, call, closure);
    }
    let click = squash(body(&ctl, "forgeView.onMouseButton = {"));
    let send = click.find("frust_mouse_button(").expect("click is sent");
    let reconcile = click
        .find("self.syncImeFocus(userInitiated: true)")
        .expect("a click runs the IME and keyboard reconcile a touch runs");
    assert!(send < reconcile, "the reconcile follows the click");
}

#[test]
fn the_shipped_plists_opt_in_to_indirect_input() {
    assert_has(
        &squash(&read(VIEW)),
        "without the key, clicks arrive as direct touches",
        "FrustView documents what the key changes",
    );
    for plist in [
        "../frust-drive/templates/app/ios.tmpl/Runner/Info.plist.tmpl",
        "../../examples/playground/ios/Runner/Info.plist",
    ] {
        assert_has(
            &squash(&read(plist)),
            "<key>UIApplicationSupportsIndirectInputEvents</key> <true/>",
            plist,
        );
    }
}
