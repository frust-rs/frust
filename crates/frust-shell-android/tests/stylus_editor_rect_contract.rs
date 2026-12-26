//! Stylus editor-rectangle contract, checked on the host.
//!
//! The export and the handle compile only for Android, so this pins on the
//! source (same pattern as `tests/display_features_contract.rs`). The
//! conversion itself is unit-tested in `lib.rs`'s `editor_rect`.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/jni_glue.rs");
const A11Y: &str = include_str!("../src/app/a11y.rs");

/// `source` without comment lines, whitespace runs collapsed to one space.
fn code(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text from `signature` to the end of the brace block that follows it.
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

/// The offset of `needle` in `haystack`, or a panic naming it.
fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

#[test]
fn the_export_is_declared_in_lib_with_its_body_in_the_glue() {
    let lib = code(LIB);
    let signature = "fn Java_dev_frust_FrustSurfaceView_nativeImeEditorRect<";
    let start = at(&lib, signature);
    assert!(lib[..start].ends_with("#[unsafe(no_mangle)] pub extern \"system\" "));
    let export = block(&lib[start..], signature);
    assert!(export.contains("handle: $crate::__jni::jlong, ) -> $crate::__jni::jfloatArray"));
    assert!(export.contains("jni_glue::native_ime_editor_rect(env, handle)"));
    assert!(!code(GLUE).contains(signature), "declared once, in lib.rs");
}

#[test]
fn the_body_is_guarded_and_answers_empty_without_a_rectangle() {
    let glue = code(GLUE);
    let body = block(&glue, "pub fn native_ime_editor_rect(");
    assert!(body.contains("guard(\"nativeImeEditorRect\", None,"));
    assert!(body.contains("unsafe { handle_mut(handle) }.and_then(|app| app.ime_editor_rect())"));
    assert!(body.contains("rect.as_ref().map_or(&[][..], |rect| &rect[..])"));
    assert!(body.contains("JFloatArray::new(env, values.len())"));
    assert!(!body.contains("null_mut()"), "no rectangle is not null");
}

#[test]
fn an_inactive_ime_state_answers_none_before_the_tree_is_collected() {
    let a11y = code(A11Y);
    let body = block(&a11y, "pub(crate) fn ime_editor_rect(");
    let inactive = at(
        body,
        "if !self.ime_state().is_some_and(|ime| ime.active) { return None; }",
    );
    assert!(inactive < at(body, "self.app.semantics()"));
}

#[test]
fn the_rectangle_is_the_focused_nodes_bounds_at_the_sanitized_scale() {
    let a11y = code(A11Y);
    let body = block(&a11y, "pub(crate) fn ime_editor_rect(");
    assert!(body.contains("focused_editable(&update)?.bounds()?"));
    assert!(body.contains("sanitize_scale(self.scale)"));
    assert!(body.contains("physical_editor_rect("));
    let focused = block(&a11y, "fn focused_editable(");
    assert!(
        focused.contains("update.focus?"),
        "with nothing focused the root fallback must not be answered"
    );
}
