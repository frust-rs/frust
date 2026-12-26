//! Keyboard-reopen contract, checked on the host.
//!
//! No cargo gate compiles the Kotlin view, so this file pins on the source
//! (same pattern as `tests/ime_editor_contract.rs`) that the end of a text
//! session also ends the platform's input connection. Hiding the keyboard
//! alone leaves the keyboard app connected to a field that is gone, and it can
//! open again on the next hardware key.

const KOTLIN: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);

/// The view's source without comment-only lines, whitespace collapsed.
fn view() -> String {
    KOTLIN
        .lines()
        .map(str::trim)
        .filter(|line| !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*')))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text of `source` after `start`, up to the next `end`.
fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let (_, rest) = source
        .split_once(start)
        .unwrap_or_else(|| panic!("`{start}` not found"));
    let (body, _) = rest
        .split_once(end)
        .unwrap_or_else(|| panic!("`{end}` not found after `{start}`"));
    body
}

/// The offset of `needle` in `haystack`, or a panic naming it.
fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found in `{haystack}`"))
}

#[test]
fn the_inactive_edge_ends_the_input_connection() {
    let src = view();
    let poll = between(
        &src,
        "private fun pollImeAfterDispatch(",
        "private fun syncClipboard(",
    );
    let edge = between(
        poll,
        "} else if (!state.active && imeActive) {",
        "} else if (state.active",
    );
    let restart = at(edge, "imm.restartInput(endedEditor)");
    assert!(
        at(edge, "val endedEditor = imeEditor") < at(edge, "imeEditor = this"),
        "the session to end is the one of the view that was the editor (a sheet's, for a \
         hosted field), read before the editor goes back to this view"
    );
    for reset in [
        "imeActive = false",
        "imeEditor = this",
        "activeConnection = null",
    ] {
        assert!(
            at(edge, reset) < restart,
            "`{reset}` must precede the restart: the platform asks for a new connection \
             during it, and the old one may still push its text"
        );
    }
    assert!(
        at(edge, "imm.hideSoftInputFromWindow(token, 0)") < restart,
        "the keyboard is hidden while its session is still served"
    );
    assert!(
        !edge.contains("showSoftInput"),
        "the end of a session never shows the keyboard"
    );
}

#[test]
fn no_connection_is_made_while_no_field_is_active() {
    let src = view();
    let create = between(
        &src,
        "internal fun createInputConnection(target: View, outAttrs: EditorInfo): InputConnection? {",
        "private fun editorFor(",
    );
    assert!(
        create
            .trim_start()
            .starts_with("if (!isImeEditor(target)) return null"),
        "the platform calls onCreateInputConnection() whatever onCheckIsTextEditor() answers, \
         so an idle view must refuse before it builds anything"
    );
    assert!(
        src.contains(
            "internal fun isImeEditor(view: View): Boolean = imeActive && imeEditor === view"
        ),
        "a view is the editor only while a field is active"
    );
}
