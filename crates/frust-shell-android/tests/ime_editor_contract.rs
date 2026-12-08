//! IME editor contract, checked on the host.
//!
//! No cargo gate compiles the Kotlin view, so this file pins on the source
//! (same pattern as `tests/hardware_keys.rs`) that `FrustSurfaceView` reports
//! as a text editor only while a frust field is active.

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

/// The offset of `needle` in `haystack`, or a panic naming it.
fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

fn view() -> String {
    squash(&code(KOTLIN))
}

#[test]
fn view_is_a_text_editor_only_while_a_field_is_active() {
    let src = view();
    assert!(
        src.contains("override fun onCheckIsTextEditor(): Boolean = imeActive"),
        "the surface must answer onCheckIsTextEditor() from imeActive, or an idle app \
         raises the soft keyboard on every window-focus gain"
    );
    assert!(
        !src.contains("onCheckIsTextEditor(): Boolean = true"),
        "onCheckIsTextEditor() must not be unconditionally true: the keyboard would \
         appear at launch and on return from Home with no field focused"
    );
}

#[test]
fn active_edge_sets_the_flag_before_focus_and_keyboard_calls() {
    let src = view();
    let poll = block(&src, "private fun pollImeAfterDispatch");
    let flag = at(poll, "imeActive = true");
    for call in [
        "requestFocus()",
        "imm.restartInput(this)",
        "imm.showSoftInput(this, 0)",
    ] {
        assert!(
            flag < at(poll, call),
            "`imeActive = true` must precede `{call}`: the system asks \
             onCheckIsTextEditor() during it, and a stale false makes the field's \
             keyboard fail to open on a phone"
        );
    }
}

#[test]
fn inactive_edge_clears_the_flag_before_hiding_the_keyboard() {
    let src = view();
    let poll = block(&src, "private fun pollImeAfterDispatch");
    assert!(
        at(poll, "imeActive = false") < at(poll, "imm.hideSoftInputFromWindow(windowToken, 0)"),
        "`imeActive = false` must precede hideSoftInputFromWindow: otherwise the view \
         still reports as an editor while the keyboard is dismissed and it can reopen"
    );
}

#[test]
fn soft_backspace_is_reported_only_when_a_backward_delete_has_nothing_to_delete() {
    let src = view();
    assert!(
        src.contains("private external fun nativeOnSoftBackspace(handle: Long): Boolean"),
        "the soft-backspace JNI entry must be declared"
    );
    // The only call site is the helper; every route guards it.
    assert_eq!(src.matches("nativeOnSoftBackspace(handle)").count(), 1);

    let send = block(&src, "override fun sendKeyEvent");
    assert!(
        send.contains(
            "val nothingToDelete = event.keyCode == KeyEvent.KEYCODE_DEL && caretAtStart()"
        ),
        "only the backward key may be a soft backspace; forward delete never reports"
    );
    assert!(send.contains("if (nothingToDelete) { reportSoftBackspace() }"));
    assert_eq!(send.matches("reportSoftBackspace()").count(), 1);
    assert!(
        send.contains("event.action == KeyEvent.ACTION_UP") && send.contains("return true"),
        "the release of a soft delete must be consumed, not offered as a hardware key"
    );

    for signature in [
        "override fun deleteSurroundingText(",
        "override fun deleteSurroundingTextInCodePoints(",
    ] {
        let route = block(&src, signature);
        assert!(
            route.contains("beforeLength > 0 && afterLength == 0 && caretAtStart()"),
            "{signature} must report only a backward delete at the start"
        );
        assert!(route.contains("if (nothingToDelete) { reportSoftBackspace() }"));
    }

    // The shared delete (also the physical-keyboard fallback) never reports.
    let delete = block(&src, "fun deleteAtSelection");
    assert!(!delete.contains("reportSoftBackspace") && !delete.contains("nativeOnSoftBackspace"));
    let fallback = block(&src, "private fun hardwareTextFallback");
    assert!(
        !fallback.contains("reportSoftBackspace") && !fallback.contains("nativeOnSoftBackspace")
    );
}

#[test]
fn soft_backspace_needs_no_composing_span_at_the_caret() {
    let src = view();
    assert!(
        src.contains(
            "private fun caretAtStart(): Boolean = Selection.getSelectionStart(editable) == 0 \
             && Selection.getSelectionEnd(editable) == 0 \
             && getComposingSpanStart(editable) < 0"
        ),
        "a delete with a composing region at the caret edits the composition and must \
         not be reported as a Backspace with nothing to delete"
    );
}

#[test]
fn soft_backspace_reconciles_the_mirror_before_any_later_push() {
    let src = view();
    let report = block(&src, "private fun reportSoftBackspace");
    let key = at(report, "nativeOnSoftBackspace(handle)");
    let poll = at(report, "pollImeAfterDispatch()");
    let record = at(report, "lastPushed = mirrorSnapshot()");
    assert!(
        key < poll && poll < record,
        "the report must reconcile the mirror to Rust's post-key state and then record \
         it as pushed, in that order: a batch edit still open when the key ran would \
         otherwise push its pre-key mirror into whichever field now has focus"
    );
    assert!(
        !report.contains("sync()") && !report.contains("nativeImeApply"),
        "the report itself must push nothing to Rust"
    );

    // The pending batch sync dedups against the very snapshot the report records,
    // before it can push.
    let sync = block(&src, "private fun sync()");
    assert!(sync.contains(
        "val snapshot = mirrorSnapshot() if (snapshot == lastPushed) return lastPushed = snapshot"
    ));
    assert!(at(sync, "if (snapshot == lastPushed) return") < at(sync, "nativeImeApply("));
    let end = block(&src, "override fun endBatchEdit");
    assert!(
        end.contains("sync()") && !end.contains("nativeImeApply"),
        "closing a batch may push only through sync()'s dedup"
    );
}
