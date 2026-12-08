//! Source-scan contract for the iOS mouse-pointer entries, because no cargo
//! gate compiles the C header and the `app` module is iOS-only. Pins each
//! `frust_mouse_*` export in the `ios_app!` macro, its matching declaration in
//! `frust_ffi.h`, the glue body behind it, and the FFI codes the header
//! documents.

use std::fs;
use std::path::Path;

use frust_shell_common::mouse_pointer::{mouse_button_from_code, mouse_phase_from_code};

const HEADER: &str = "platform/ios/FrustEmbedding/Sources/CFrustFFI/include/frust_ffi.h";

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
    assert_has(
        &header,
        "phase 0 = down, 1 = up; button 0 = primary, 1 = secondary, 2 = middle.",
        "frust_ffi.h documents the codes",
    );
    // `frust-core` is not a host dependency of this crate, so compare by name.
    let phase = |code| format!("{:?}", mouse_phase_from_code(code));
    let button = |code| format!("{:?}", mouse_button_from_code(code));
    assert_eq!(phase(0), "Some(Down)");
    assert_eq!(phase(1), "Some(Up)");
    assert_eq!(phase(2), "None");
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
