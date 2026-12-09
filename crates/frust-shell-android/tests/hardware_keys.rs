//! Hardware-key path contract, checked on the host.
//!
//! No cargo gate compiles the Kotlin view, and the JNI export is hand-written,
//! so this file pins on the source (precedent: `tests/frame_sync.rs`) what a
//! host build cannot reach: the export's home and signature, the numeric ABI
//! shared with `frust_shell_common::hardware_key`, the order and gating of the
//! offers in `FrustSurfaceView`, the places that release held keys, and that
//! the Rust caller hands the router the focused editable's kind.

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/jni_glue.rs");
const COMMON: &str = include_str!("../../frust-shell-common/src/hardware_key.rs");
const INPUT: &str = include_str!("../src/app/input.rs");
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

/// The text from `from` up to (not including) the next `until` after it, for
/// expression-bodied Kotlin functions that have no brace block.
fn span<'a>(source: &'a str, from: &str, until: &str) -> &'a str {
    let start = source
        .find(from)
        .unwrap_or_else(|| panic!("`{from}` not found"));
    let end = start
        + source[start..]
            .find(until)
            .unwrap_or_else(|| panic!("`{until}` not found after `{from}`"));
    &source[start..end]
}

/// The offset of `needle` in `haystack`, or a panic naming it.
fn at(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

fn assert_has(haystack: &str, needle: &str, why: &str) {
    assert!(haystack.contains(needle), "{why}: missing `{needle}`");
}

#[test]
fn the_export_is_hand_written_in_the_glue() {
    let glue = code(GLUE);
    assert_has(
        &glue,
        "pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_nativeOnKey<",
        "the export lives in jni_glue.rs",
    );
    assert!(
        !code(LIB).contains("nativeOnKey"),
        "lib.rs must not declare nativeOnKey: it is hand-written in the glue"
    );
}

#[test]
fn kotlin_declares_the_same_signature() {
    let kotlin = squash(&code(KOTLIN));
    assert_has(
        &kotlin,
        "private external fun nativeOnKey( handle: Long, action: Int, keyCode: Int, \
         unicodeChar: Int, baseChar: Int, metaState: Int, repeatCount: Int, ): Int",
        "Kotlin declaration",
    );
    let export = squash(block(
        &code(GLUE),
        "pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_nativeOnKey<",
    ));
    let head = squash(span(
        &code(GLUE),
        "pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_nativeOnKey<",
        "{\n    native_on_key(",
    ));
    assert_has(
        &head,
        "handle: jlong, action: jint, key_code: jint, unicode_char: jint, base_char: jint, \
         meta_state: jint, repeat_count: jint, ) -> jint",
        "Rust export parameters mirror the Kotlin ones, in order",
    );
    assert_has(
        &export,
        "native_on_key( handle, action, key_code, unicode_char, base_char, meta_state, repeat_count, )",
        "the export forwards every argument in order",
    );
}

/// `NAME = <n>` for a Kotlin const or a Rust enum variant (whole-word match).
fn number_after(source: &str, name: &str) -> u32 {
    let pat = format!("{name} = ");
    let mut from = 0;
    let start = loop {
        let found = from
            + source[from..]
                .find(&pat)
                .unwrap_or_else(|| panic!("`{name}` not found"));
        let boundary = source[..found]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        if boundary {
            break found + pat.len();
        }
        from = found + pat.len();
    };
    let digits: String = source[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits
        .parse()
        .unwrap_or_else(|_| panic!("`{name}` has no numeric value"))
}

#[test]
fn action_and_verdict_codes_match_shell_common() {
    let kotlin = code(KOTLIN);
    let common = code(COMMON);
    let actions = block(&common, "pub enum KeyAction");
    for (k, r) in [
        ("KEY_ACTION_DOWN", "Down"),
        ("KEY_ACTION_UP", "Up"),
        ("KEY_ACTION_MODIFIERS", "Modifiers"),
        ("KEY_ACTION_CANCEL", "Cancel"),
    ] {
        assert_eq!(
            number_after(&kotlin, k),
            number_after(actions, r),
            "{k} must equal KeyAction::{r}"
        );
    }
    let verdicts = block(&common, "pub enum KeyVerdict");
    for (k, r) in [
        ("KEY_VERDICT_NOT_DELIVERED", "NotDelivered"),
        ("KEY_VERDICT_DELIVERED", "Delivered"),
        ("KEY_VERDICT_HANDLED", "Handled"),
    ] {
        assert_eq!(
            number_after(&kotlin, k),
            number_after(verdicts, r),
            "{k} must equal KeyVerdict::{r}"
        );
    }
}

#[test]
fn existing_enter_and_edit_chords_run_before_the_offer() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "override fun onKeyDown(");
    let enter = at(body, "nativeImeAction(handle, EditorInfo.IME_ACTION_DONE)");
    let chord = at(body, "dispatchEditCommand(command)");
    let offer = at(body, "offerKey(event)");
    assert!(
        enter < chord && chord < offer,
        "Enter and the Ctrl edit chords must run before the key is offered"
    );
}

#[test]
fn terminal_chords_are_offered_before_the_editor_action_and_edit_command() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "override fun onKeyDown(");
    let terminal = at(body, "offerTerminalChordFirst(keyCode, event)");
    let enter = at(body, "nativeImeAction(handle, EditorInfo.IME_ACTION_DONE)");
    let chord = at(body, "dispatchEditCommand(command)");
    assert!(
        terminal < enter && terminal < chord,
        "the Terminal offer must run before the editor action and the edit command"
    );
}

#[test]
fn terminal_offer_is_gated_and_an_unhandled_offer_is_not_consumed() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "private fun offerTerminalChordFirst("));
    assert_has(
        &body,
        "lastKnownState?.contentType != CONTENT_TYPE_TERMINAL",
        "the Terminal branch is gated on the active content type",
    );
    let offer = at(&body, "offerKey(event)");
    let add = at(&body, "consumedDownKeys.add(keyCode)");
    let remove = at(&body, "consumedDownKeys.remove(keyCode)");
    assert!(
        offer < add && add < remove,
        "a handled offer is consumed and an unhandled one is removed again"
    );
}

#[test]
fn a_declined_terminal_enter_is_consumed_without_the_editor_action() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "private fun offerTerminalChordFirst("));
    assert_has(
        &body,
        "val enterDelivered = isEnter && verdict == KEY_VERDICT_DELIVERED",
        "only a delivered Enter is kept from the editor action, never an edit chord",
    );
    assert_has(
        &body,
        "if (verdict == KEY_VERDICT_HANDLED || enterDelivered) { consumedDownKeys.add(keyCode)",
        "a declined Enter the tree received is consumed like a handled one",
    );
}

#[test]
fn non_terminal_order_is_unchanged_by_the_terminal_branch() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "override fun onKeyDown(");
    assert_eq!(
        body.matches("offerKey(event)").count(),
        1,
        "onKeyDown offers a key once; the Terminal helper owns its own offer"
    );
    let general = at(body, "offerKey(event)");
    assert!(
        at(body, "nativeImeAction(handle, EditorInfo.IME_ACTION_DONE)") < general
            && at(body, "dispatchEditCommand(command)") < general,
        "non-Terminal Enter and edit chords still run before the general offer"
    );
}

#[test]
fn edit_command_codes_are_unchanged() {
    let kotlin = code(KOTLIN);
    for (name, value) in [
        ("EDIT_COMMAND_COPY", 0),
        ("EDIT_COMMAND_CUT", 1),
        ("EDIT_COMMAND_PASTE", 2),
        ("EDIT_COMMAND_SELECT_ALL", 3),
    ] {
        assert_eq!(number_after(&kotlin, name), value, "{name}");
    }
}

#[test]
fn pre_ime_offer_is_gated_on_no_editable_or_terminal_press() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "override fun onKeyPreIme("));
    assert_has(
        &body,
        "if (handle == 0L || !offerable(event) || (imeActive && !terminalPreImeOffer(event))) { return super.onKeyPreIme(keyCode, event) }",
        "the pre-IME offer is skipped while an editable is active, bar a Terminal press",
    );
}

#[test]
fn terminal_pre_ime_predicate_names_delete_and_modified_backspace() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "private fun terminalPreImeOffer("));
    assert_has(
        &body,
        "event.keyCode == KeyEvent.KEYCODE_FORWARD_DEL ||",
        "forward Delete is offered unconditionally",
    );
    assert_has(
        &body,
        "event.keyCode == KeyEvent.KEYCODE_DEL && ( event.isShiftPressed || event.isCtrlPressed || event.isAltPressed || event.isMetaPressed )",
        "Backspace is offered only with a modifier",
    );
}

#[test]
fn terminal_pre_ime_predicate_is_gated_on_terminal() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "private fun terminalPreImeOffer("));
    assert_has(
        &body,
        "if (lastKnownState?.contentType != CONTENT_TYPE_TERMINAL) { return false }",
        "the predicate is Terminal only",
    );
}

#[test]
fn terminal_pre_ime_offer_records_event_and_falls_back_to_super() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "override fun onKeyPreIme(");
    let record = at(body, "preImeEventTime = event.eventTime");
    let offer = at(body, "offerKey(event)");
    assert!(record < offer, "the event is recorded before it is offered");
    assert_has(
        &squash(body),
        "traceKey(\"pre-ime\", \"super\", event, verdict) return super.onKeyPreIme(keyCode, event)",
        "a declined pre-IME offer reaches the IME",
    );
    let down = squash(block(&kotlin, "override fun onKeyDown("));
    assert_has(
        &down,
        "offeredPreIme(event) && terminalPreImeOffer(event)",
        "a declined, passed-through Delete still deletes once",
    );
}

#[test]
fn terminal_pre_ime_predicate_kdoc_names_source_of_truth() {
    let at_fn = at(KOTLIN, "private fun terminalPreImeOffer(");
    let kdoc = &KOTLIN[KOTLIN[..at_fn].rfind("/**").expect("kdoc")..at_fn];
    assert_has(
        kdoc,
        "terminal_platform_owned",
        "the predicate names its source of truth",
    );
}

#[test]
fn system_keys_are_never_offered() {
    let kotlin = code(KOTLIN);
    let guard = span(
        &kotlin,
        "private fun offerable(",
        "private fun offeredPreIme(",
    );
    assert_has(guard, "!event.isSystem", "offerable guard");
    assert_has(guard, "!neverIntercepted(event.keyCode)", "offerable guard");
    let never = block(&kotlin, "private fun neverIntercepted(");
    for key in [
        "KEYCODE_BACK",
        "KEYCODE_VOLUME_UP",
        "KEYCODE_MEDIA_PLAY_PAUSE",
    ] {
        assert_has(never, key, "neverIntercepted list");
    }
}

#[test]
fn every_offer_reconciles_the_ime() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "private fun offerKey(");
    assert!(
        at(body, "nativeOnKey(") < at(body, "pollImeAfterDispatch()"),
        "offerKey must reconcile the IME after handing the key over"
    );
}

#[test]
fn native_on_key_marks_the_ime_poll_due() {
    let glue = code(GLUE);
    let body = block(&glue, "fn native_on_key(");
    assert_has(body, "frame_sync_latch().mark_ime_dirty()", "native_on_key");
    assert_has(
        body,
        "app.hardware_key(",
        "native_on_key routes to the handle",
    );
}

#[test]
fn text_fallback_commits_through_the_connection() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "private fun hardwareTextFallback(");
    assert_has(body, "connection.commitHardwareText(", "typed text");
    assert_has(body, "connection.deleteAtSelection(", "deletes");
    assert!(
        !body.contains("nativeOnKey"),
        "typed text goes to the connection, never through nativeOnKey"
    );
    let offer = block(&kotlin, "private fun offerKey(");
    assert!(
        !offer.contains("commitHardwareText"),
        "the offer carries a key, not committed text"
    );
}

#[test]
fn hardware_commit_ends_the_composition_before_it_inserts() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "fun commitHardwareText("));
    let end = at(&body, "removeComposingSpans(editable)");
    let insert = at(&body, "super.commitText(text, 1)");
    let sync = at(&body, "sync()");
    assert!(end < insert, "the composition ends before the insert");
    assert!(insert < sync, "the IME is synced after the insert");
}

#[test]
fn hardware_delete_ends_the_composition_and_the_ime_delete_keeps_it() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "fun deleteAtSelection("));
    let end = at(
        &body,
        "if (endComposition) { removeComposingSpans(editable) }",
    );
    assert!(
        end < at(&body, "editable.delete("),
        "ended before the delete"
    );
    let fallback = squash(block(&kotlin, "private fun hardwareTextFallback("));
    assert_has(
        &fallback,
        "endComposition = true",
        "hardware delete ends it",
    );
    let send = squash(block(&kotlin, "override fun sendKeyEvent("));
    assert!(
        !send.contains("endComposition"),
        "the IME's own delete keeps its composing span"
    );
}

#[test]
fn lifecycle_bodies_cancel_held_keys() {
    let kotlin = code(KOTLIN);
    let cancel = block(&kotlin, "private fun cancelHeldKeys(");
    assert_has(
        &squash(cancel),
        "nativeOnKey(handle, KEY_ACTION_CANCEL, 0, 0, 0, 0, 0)",
        "cancelHeldKeys",
    );
    assert_has(cancel, "clearKeyBookkeeping()", "cancelHeldKeys");
    for sig in [
        "override fun onFocusChanged(",
        "fun onActivityWindowFocusChanged(",
    ] {
        assert_has(block(&kotlin, sig), "cancelHeldKeys()", sig);
    }
    for sig in ["fun onPause()", "fun onStop()"] {
        assert_has(block(&kotlin, sig), "clearKeyBookkeeping()", sig);
    }
    let glue = code(GLUE);
    for sig in ["pub fn native_on_pause(", "pub fn native_on_stop("] {
        assert_has(block(&glue, sig), "app.hardware_keys_cancel()", sig);
    }
}

#[test]
fn a_cancelled_up_is_offered_only_for_an_offered_down() {
    let kotlin = code(KOTLIN);
    let guard = squash(span(
        &kotlin,
        "private fun offerable(",
        "private fun offeredPreIme(",
    ));
    assert_has(
        &guard,
        "(!event.isCanceled || cancelledReleaseOfOfferedDown(event))",
        "a cancelled event is offered only as the release of an offered down",
    );
    let release = squash(span(
        &kotlin,
        "private fun cancelledReleaseOfOfferedDown(",
        "private fun offeredPreIme(",
    ));
    assert_has(
        &release,
        "event.action == KeyEvent.ACTION_UP && event.keyCode in offeredDownKeys",
        "only the up of a key whose down was offered",
    );
    assert!(
        !release.contains("ACTION_DOWN"),
        "a cancelled down is never offered"
    );
}

#[test]
fn every_offer_tracks_the_offered_downs() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "private fun offerKey("));
    assert_has(
        &body,
        "if (action == KEY_ACTION_DOWN) { offeredDownKeys.add(event.keyCode) } else { offeredDownKeys.remove(event.keyCode) }",
        "a down marks the key offered, an up (cancelled or not) clears it",
    );
    assert!(
        at(&body, "offeredDownKeys.add(") < at(&body, "nativeOnKey("),
        "the marker is kept before the key is handed over"
    );
    assert_has(
        block(&kotlin, "private fun clearKeyBookkeeping("),
        "offeredDownKeys.clear()",
        "clearKeyBookkeeping",
    );
}

#[test]
fn an_offered_up_clears_its_consumed_marker() {
    let kotlin = code(KOTLIN);
    let up = squash(block(&kotlin, "override fun onKeyUp("));
    assert_has(
        &up,
        "if (handle != 0L && offerable(event) && !offeredPreIme(event)) { val verdict = offerKey(event) if (consumedDownKeys.remove(keyCode)) {",
        "onKeyUp: the up is offered and consumed only when its down was",
    );
    let pre = squash(block(&kotlin, "override fun onKeyPreIme("));
    assert_has(
        &pre,
        "} else { consumedDownKeys.remove(keyCode) }",
        "onKeyPreIme: an up is consumed only when its down was",
    );
}

#[test]
fn a_down_not_handled_clears_its_consumed_marker() {
    let kotlin = code(KOTLIN);
    let pre = squash(block(&kotlin, "override fun onKeyPreIme("));
    assert_has(
        &pre,
        "if (verdict == KEY_VERDICT_HANDLED) { consumedDownKeys.add(keyCode) } else { consumedDownKeys.remove(keyCode) }",
        "onKeyPreIme: a down not handled drops a stale marker",
    );
    let down = block(&kotlin, "override fun onKeyDown(");
    let handled = at(down, "if (verdict == KEY_VERDICT_HANDLED) {");
    let after = &down[handled..];
    let returned = at(after, "return true");
    let cleared = at(after, "consumedDownKeys.remove(keyCode)");
    assert!(
        returned < cleared && cleared < at(after, "hardwareTextFallback("),
        "onKeyDown: a down not handled drops a stale marker before any fallback"
    );
}

#[test]
fn soft_backspace_export_is_hand_written_and_routes_to_the_handle() {
    let glue = code(GLUE);
    assert_has(
        &squash(&glue),
        "pub extern \"system\" fn Java_dev_frust_FrustSurfaceView_nativeOnSoftBackspace<'local>( \
         _env: EnvUnowned<'local>, _class: JClass<'local>, handle: jlong, ) -> jboolean",
        "the export takes only the handle and answers a jboolean",
    );
    assert!(
        !code(LIB).contains("nativeOnSoftBackspace"),
        "lib.rs must not declare nativeOnSoftBackspace: it is hand-written in the glue"
    );
    let body = block(&glue, "fn native_on_soft_backspace(");
    assert_has(body, "guard(\"nativeOnSoftBackspace\"", "panic guard");
    assert_has(body, "frame_sync_latch().mark_ime_dirty()", "ime poll due");
    assert_has(body, "app.soft_backspace()", "routes to the handle");
}

#[test]
fn hardware_key_passes_the_focus_kind_to_resolve_key() {
    let body = squash(block(&code(INPUT), "pub(crate) fn hardware_key("));
    assert_has(
        &body,
        "let focus = editable_focus(&*self.app);",
        "the caller derives the focus kind through the shared helper",
    );
    assert_has(
        &body,
        "&code_point_text(base_char), mods, focus,",
        "the caller hands resolve_key the focus kind",
    );
    let press = squash(block(&code(COMMON), "fn press("));
    assert_has(
        &press,
        "route_press(&key, mods, focus, platform)",
        "the router reads the focus kind itself on press",
    );
}

#[test]
fn terminal_delivered_press_falls_back_to_platform_text() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "override fun onKeyDown("));
    assert_has(
        &body,
        "verdict == KEY_VERDICT_DELIVERED && terminalDeliveredFallsBack(keyCode, event)",
        "a delivered Terminal press takes the text fallback",
    );
    assert_has(
        &body,
        "verdict == KEY_VERDICT_NOT_DELIVERED ||",
        "the NOT_DELIVERED fallback for other content types is unchanged",
    );
    let helper = squash(block(&kotlin, "private fun terminalDeliveredFallsBack("));
    assert_has(
        &helper,
        "lastKnownState?.contentType != CONTENT_TYPE_TERMINAL",
        "the delivered fallback is gated on a Terminal field",
    );
    assert_has(
        &helper,
        "event.isAltPressed && !event.isCtrlPressed && !event.isMetaPressed",
        "Alt characters without Ctrl or Meta",
    );
    assert_has(&helper, "KEYCODE_FORWARD_DEL", "forward Delete falls back");
}

#[test]
fn terminal_chord_list_names_its_source_of_truth() {
    let start = KOTLIN
        .find("private fun offerTerminalChordFirst(")
        .expect("offerTerminalChordFirst exists");
    let preceding = &KOTLIN[..start];
    let comment = &preceding[preceding.rfind("/**").expect("doc comment")..];
    assert!(
        comment.contains("terminal_platform_owned")
            && comment.contains("crates/frust-shell-common/src/hardware_key.rs"),
        "the Kotlin chord list names the Rust source of truth"
    );
}
