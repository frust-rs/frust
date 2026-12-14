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
    let caret = block(&src, "private fun caretAtStart(): Boolean");
    assert!(
        caret.contains(
            "val compStart = getComposingSpanStart(editable) \
             val compEnd = getComposingSpanEnd(editable) \
             val composing = compStart >= 0 && compEnd > compStart"
        ),
        "only a NON-EMPTY composing span suppresses the report: a zero-length or stale \
         span at 0 holds nothing for the delete to edit"
    );
    assert!(
        caret.contains(
            "return Selection.getSelectionStart(editable) == 0 \
             && Selection.getSelectionEnd(editable) == 0 \
             && !composing"
        ),
        "a delete with a composing region at the caret edits the composition and must \
         not be reported as a Backspace with nothing to delete"
    );
    assert!(
        !caret.contains("getComposingSpanStart(editable) < 0"),
        "a bare span-start check suppresses the report for an empty span"
    );
}

#[test]
fn soft_backspace_reconciles_the_mirror_before_any_later_push() {
    let src = view();
    let report = block(&src, "private fun reportSoftBackspace");
    let pending = at(report, "pushMirror()");
    let key = at(report, "nativeOnSoftBackspace(handle)");
    let poll = at(report, "pollImeAfterDispatch()");
    let record = at(report, "lastPushed = mirrorSnapshot()");
    assert!(
        pending < key,
        "edits the IME made earlier in the batch (LatinIME's finishComposingText before \
         KEYCODE_DEL) must reach Rust before the key, or the key meets a field that still \
         holds the ended composition"
    );
    assert!(
        key < poll && poll < record,
        "the report must reconcile the mirror to Rust's post-key state and then record \
         it as pushed, in that order: a batch edit still open when the key ran would \
         otherwise push its pre-key mirror into whichever field now has focus"
    );
    assert_eq!(
        report.matches("pushMirror()").count(),
        1,
        "the report pushes once, before the key: no pre-key mirror may be pushed after it"
    );
    assert!(
        !report.contains("sync()") && !report.contains("nativeImeApply"),
        "the report pushes only through pushMirror's dedup, never sync() (a no-op inside \
         the batch) or its own marshalling"
    );

    // The batch gate lives in sync() alone; the push it guards is shared, so the
    // report reuses the same marshalling and dedup instead of a copy.
    let sync = block(&src, "private fun sync()");
    assert!(sync.contains("if (batchDepth > 0 || handle == 0L) return pushMirror()"));
    assert!(!sync.contains("nativeImeApply"));
    let push = block(&src, "private fun pushMirror()");
    assert!(
        !push.contains("batchDepth"),
        "the shared push must not carry the batch gate"
    );
    assert!(push.contains("if (activeConnection !== this) return"));
    assert_eq!(
        src.matches("nativeImeApply(").count(),
        2,
        "one declaration and one call: the push marshalling is not duplicated"
    );

    // The pending batch sync dedups against the very snapshot the report records,
    // before it can push.
    assert!(push.contains(
        "val snapshot = mirrorSnapshot() if (snapshot == lastPushed) return lastPushed = snapshot"
    ));
    assert!(at(push, "if (snapshot == lastPushed) return") < at(push, "nativeImeApply("));
    let end = block(&src, "override fun endBatchEdit");
    assert!(
        end.contains("sync()") && !end.contains("nativeImeApply") && !end.contains("pushMirror"),
        "closing a batch may push only through sync()'s dedup"
    );
}

#[test]
fn reconcile_restarts_input_when_the_text_differs() {
    let src = view();
    let reconcile = block(&src, "fun reconcileTo(state: ImeWireState)");
    let text = at(reconcile, "if (curText != state.text)");
    let restart = at(reconcile, "imm.restartInput(this@FrustSurfaceView)");
    let selection = at(reconcile, "else if (curStart != state.selBase");
    assert!(
        text < restart && restart < selection,
        "a text difference must restart input, and the selection-only branch must not"
    );
    assert!(
        !reconcile[selection..].contains("restartInput"),
        "a selection-only difference must not restart input and drop a composition"
    );
}

#[test]
fn type_change_restarts_input_without_hiding() {
    let src = view();
    let poll = block(&src, "private fun pollImeAfterDispatch");
    let branch = at(
        poll,
        "state.active && (hintsChanged || keyboardTypeChanged)",
    );
    let body = &poll[branch..];
    let end = at(body, "} else if");
    let body = &body[..end];
    assert!(
        body.contains("imm.restartInput(this)"),
        "a type change restarts input"
    );
    assert!(!body.contains("hideSoftInput") && !body.contains("showSoftInput"));
}

/// The focus-move branch of `pollImeAfterDispatch`, up to the type-change branch after it.
fn focus_move_branch(poll: &str) -> &str {
    let branch = at(poll, "state.active && imeActive && focusMoved");
    let body = &poll[branch..];
    let end = at(body, "} else if (state.active && (hintsChanged");
    &body[..end]
}

#[test]
fn focus_move_between_active_fields_restarts_without_showing() {
    let src = view();
    let poll = block(&src, "private fun pollImeAfterDispatch");
    assert!(
        poll.contains("val focusHolderEpoch = nativeFocusHolderEpoch(handle)"),
        "the poll must read the holder generation to see a move between identical fields"
    );
    let body = focus_move_branch(poll);
    assert!(
        body.contains("dropComposition()"),
        "the composition must be dropped"
    );
    assert!(
        body.contains("imm.restartInput(this)"),
        "a fresh IME session is required"
    );
    assert!(
        !body.contains("showSoftInput"),
        "a move between two active fields must not show the keyboard"
    );
    // The edge branches come first, so the move branch is never an edge.
    let branch = at(poll, "state.active && imeActive && focusMoved");
    assert!(at(poll, "state.active && !imeActive") < branch);
    assert!(at(poll, "!state.active && imeActive") < branch);
}

#[test]
fn focus_move_onto_a_suppressed_field_still_hides_the_keyboard() {
    let src = view();
    let poll = block(&src, "private fun pollImeAfterDispatch");
    let body = focus_move_branch(poll);
    let restart = at(body, "imm.restartInput(this)");
    let hide = at(
        body,
        "if (state.suppressSoftKeyboard) { imm.hideSoftInputFromWindow(windowToken, 0) }",
    );
    assert!(
        restart < hide,
        "the hide follows the restart, not instead of it"
    );
}

#[test]
fn focus_move_decision_reads_the_holder_generation_not_the_session_epoch() {
    let src = view();
    let poll = block(&src, "private fun pollImeAfterDispatch");
    assert!(
        !poll.contains("nativeFocusEpoch"),
        "a re-claim by the focused field moves `nativeFocusEpoch` and must not restart input"
    );
    assert!(src.contains("private external fun nativeFocusHolderEpoch(handle: Long): Long"));
    assert!(
        src.contains("private external fun nativeFocusEpoch(handle: Long): Long"),
        "the clipboard resolver still binds to the session epoch"
    );
    for teardown in [
        "override fun surfaceDestroyed(holder: SurfaceHolder)",
        "fun onDestroy()",
    ] {
        assert!(
            block(&src, teardown).contains("lastImeFocusHolderEpoch = null"),
            "{teardown} resets the stored holder generation"
        );
    }
}

#[test]
fn drop_composition_clears_spans_and_the_dedup_snapshot() {
    let src = view();
    let drop = block(&src, "fun dropComposition()");
    assert!(drop.contains("removeComposingSpans(editable)"));
    assert!(drop.contains("lastPushed = null"));
    assert!(
        !drop.contains("sync()"),
        "dropping must not push the stale mirror"
    );
}

#[test]
fn editor_configuration_reads_hint_flags_not_a_content_type_string() {
    let src = view();
    assert!(!src.contains("CONTENT_TYPE_") && !src.contains("\"contentType\""));
    let apply = block(&src, "private fun applyImeHints");
    for needle in [
        "TYPE_TEXT_VARIATION_PASSWORD",
        "hints.secret || !hints.suggestions",
        "hints.secret || !hints.learning",
    ] {
        assert!(apply.contains(needle), "applyImeHints lost `{needle}`");
    }
    // A secret field keeps its input type and IME flags whatever
    // `passwordAutofill` says: the surface publishes no autofill structure.
    assert!(
        !apply.contains("hints.passwordAutofill"),
        "applyImeHints must not branch on passwordAutofill: {apply}"
    );
}

#[test]
fn hint_flags_parse_fail_closed() {
    let src = view();
    let parse = block(&src, "private fun parseImeState");
    // A missing or non-boolean `secret` reads as secret.
    assert!(
        parse.contains("secret = wireFlag(obj, \"secret\", missing = true)"),
        "{parse}"
    );
    // Every assistance flag, the empty-field Backspace and password autofill
    // read as off.
    for (field, key) in [
        ("autocorrect", "autocorrect"),
        ("suggestions", "suggestions"),
        ("learning", "learning"),
        ("smartPunctuation", "smartPunctuation"),
        ("autocapitalize", "autocapitalize"),
        ("emptyBackspace", "emptyBackspace"),
        ("passwordAutofill", "passwordAutofill"),
    ] {
        let needle = format!("{field} = wireFlag(obj, \"{key}\", missing = false)");
        assert!(parse.contains(&needle), "parseImeState lost `{needle}`");
    }
    // No hint flag goes through `optBoolean`'s lenient string coercion.
    for key in [
        "secret",
        "autocorrect",
        "suggestions",
        "learning",
        "passwordAutofill",
    ] {
        assert!(!parse.contains(&format!("optBoolean(\"{key}\"")), "{key}");
    }
    assert!(
        src.contains(
            "private fun wireFlag(obj: JSONObject, name: String, missing: Boolean): Boolean = \
             obj.opt(name) as? Boolean ?: missing"
        ),
        "wireFlag must take only a real JSON boolean"
    );
}
