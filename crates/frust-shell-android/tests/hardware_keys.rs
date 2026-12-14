//! Hardware-key path contract, checked on the host.
//!
//! No cargo gate compiles the Kotlin view, and the JNI export is hand-written,
//! so this file pins on the source (precedent: `tests/frame_sync.rs`) what a
//! host build cannot reach: the export's home and signature, the numeric ABI
//! shared with `frust_shell_common::hardware_key`, the order and gating of the
//! offers in `FrustSurfaceView` (the framework first, before the IME, then at
//! most one platform fallback for a declined press), the places that release
//! held keys, and that the Rust caller resolves a key without reading what is
//! focused.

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
        ("KEY_VERDICT_LEFT", "LeftToPlatform"),
    ] {
        assert_eq!(
            number_after(&kotlin, k),
            number_after(verdicts, r),
            "{k} must equal KeyVerdict::{r}"
        );
    }
}

/// Guarantee: a press the field left to the platform crosses as its own code,
/// 3, on both sides: `KEY_VERDICT_LEFT` in the view and
/// `KeyVerdict::LeftToPlatform` in Rust, and the JNI export returns the code
/// unchanged. The trace names it.
#[test]
fn the_left_verdict_is_three_on_both_sides() {
    let kotlin = code(KOTLIN);
    assert_eq!(number_after(&kotlin, "KEY_VERDICT_LEFT"), 3);
    let common = code(COMMON);
    assert_eq!(
        number_after(block(&common, "pub enum KeyVerdict"), "LeftToPlatform"),
        3
    );
    let export = squash(block(&code(GLUE), "fn native_on_key("));
    assert_has(
        &export,
        "jint::from(verdict.code())",
        "the verdict code crosses unchanged",
    );
    assert!(
        !export.contains("match verdict") && !export.contains(".min("),
        "nothing clamps or remaps the verdict: {export}"
    );
    assert_has(
        &squash(block(&kotlin, "private fun traceKey(")),
        "KEY_VERDICT_LEFT -> \"left\"",
        "the trace names the left verdict",
    );
}

/// Guarantee: the pre-IME stage treats a left press like a declined one: it is
/// not consumed and goes to the keyboard app through `super`. Only a handled
/// down is consumed there.
#[test]
fn a_left_pre_ime_press_is_not_consumed() {
    let kotlin = code(KOTLIN);
    let pre = squash(block(&kotlin, "override fun onKeyPreIme("));
    assert!(
        !pre.contains("KEY_VERDICT_LEFT"),
        "the pre-IME stage has no rule of its own for a left press: {pre}"
    );
    assert_eq!(
        pre.matches("verdict == KEY_VERDICT_HANDLED").count(),
        2,
        "a down is consumed only when handled"
    );
    assert_has(
        &pre,
        "preImeVerdict = verdict",
        "the verdict is kept for onKeyDown",
    );
}

/// Guarantee: in `onKeyDown`, a left Enter or numpad Enter on a focused field,
/// bare or modified, finishes the keyboard app's composition, then offers the
/// same key event to the tree again, so its modifiers reach the field, and is
/// consumed (its up too). No editor action runs: that would replay a bare Enter.
#[test]
fn a_left_enter_in_a_field_ends_the_composition_then_is_offered_again() {
    let kotlin = code(KOTLIN);
    let helper = squash(block(&kotlin, "private fun leftKeyInField("));
    let gate = at(
        &helper,
        "if (!imeActive || verdict != KEY_VERDICT_LEFT) { return null }",
    );
    let enter = at(&helper, "if (isEnterKey(keyCode)) {");
    let finish = at(&helper, "activeConnection?.finishComposingForKey()");
    let again = at(&helper, "offerKey(event)");
    let consumed = at(&helper, "return \"left-enter\"");
    assert!(
        gate < enter && enter < finish && finish < again && again < consumed,
        "gate, Enter, finish the composition, the second offer, consumed: {helper}"
    );
    assert_eq!(helper.matches("offerKey(").count(), 1, "offered again once");
    assert!(
        !helper.contains("nativeImeAction("),
        "the editor action would replay the Enter without its modifiers: {helper}"
    );
    assert_has(
        &squash(block(&kotlin, "private fun offerKey(")),
        "event.metaState, event.repeatCount, ) pollImeAfterDispatch() return verdict",
        "the second offer carries the event's modifiers and reconciles the IME",
    );
    for narrowing in [
        "isShiftPressed",
        "isCtrlPressed",
        "isAltPressed",
        "isMetaPressed",
    ] {
        let enter_branch = &helper[enter..consumed];
        assert!(
            !enter_branch.contains(narrowing),
            "every left Enter, bare or modified: `{narrowing}`"
        );
    }
    let finish_body = squash(block(&kotlin, "fun finishComposingForKey("));
    assert!(
        at(&finish_body, "finishComposingText()") < at(&finish_body, "pushMirror()"),
        "the composition ends on the mirror, then the mirror is pushed past any batch edit"
    );
    let down = squash(block(&kotlin, "override fun onKeyDown("));
    assert_has(
        &down,
        "val leftRoute = leftKeyInField(keyCode, event, verdict) if (leftRoute != null) \
         { consumedDownKeys.add(keyCode) traceKey(\"post-ime\", leftRoute, event, verdict) \
         return true }",
        "a press the left rules took is consumed, its up too",
    );
    assert!(
        at(&down, "if (verdict == KEY_VERDICT_HANDLED") < at(&down, "leftKeyInField(")
            && at(&down, "leftKeyInField(") < at(&down, "declinedKeyFallback(keyCode, event)"),
        "the left rules run after the handled return and before any fallback"
    );
}

/// Guarantee: a left bare Escape on a focused field is consumed and reaches
/// neither a fallback nor `super`, so Android never reads it as Back. Only a
/// bare one: a modified Escape goes on like any other press.
#[test]
fn a_left_bare_escape_in_a_field_is_consumed() {
    let kotlin = code(KOTLIN);
    let helper = squash(block(&kotlin, "private fun leftKeyInField("));
    assert_has(
        &helper,
        "if (keyCode == KeyEvent.KEYCODE_ESCAPE && event.hasNoModifiers()) \
         { return \"left-escape\" }",
        "a bare Escape is consumed with nothing else",
    );
    for other in [
        "declinedKeyFallback(",
        "super.",
        "dispatchEditCommand(",
        "hardwareTextFallback(",
    ] {
        assert!(
            !helper.contains(other),
            "the left rules reach no fallback and not super: `{other}`"
        );
    }
    assert!(
        helper.ends_with("return null }"),
        "any other left press goes on to declinedKeyFallback: {helper}"
    );
}

/// Guarantee: a press reaches the tree before any platform fallback. Every
/// fallback lives in `declinedKeyFallback`, in the order edit command, then
/// text fallback, and none runs unless a field is focused. The fallback has
/// no Enter step and never runs the editor action.
#[test]
fn declined_fallbacks_run_in_order_behind_ime_active() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "private fun declinedKeyFallback("));
    let gate = at(&body, "if (!imeActive) { return null }");
    let chord = at(&body, "dispatchEditCommand(command)");
    let text = at(&body, "return hardwareTextFallback(keyCode, event)");
    assert!(
        gate < chord && chord < text,
        "the imeActive gate, then the edit command, then the text fallback"
    );
    for enter in [
        "nativeImeAction(",
        "isEnterKey(",
        "KEYCODE_ENTER",
        "KEYCODE_NUMPAD_ENTER",
    ] {
        assert!(
            !body.contains(enter),
            "the fallback has no Enter step: `{enter}`"
        );
    }
    assert_has(
        &body,
        "if (event.isCtrlPressed) { val command = when (keyCode) { \
         KeyEvent.KEYCODE_C -> EDIT_COMMAND_COPY KeyEvent.KEYCODE_X -> EDIT_COMMAND_CUT \
         KeyEvent.KEYCODE_V -> EDIT_COMMAND_PASTE KeyEvent.KEYCODE_A -> EDIT_COMMAND_SELECT_ALL",
        "the edit command answers Ctrl+C/X/V/A only",
    );
    let enter_key = squash(span(
        &kotlin,
        "private fun isEnterKey(",
        "private fun declinedEnterInField(",
    ));
    assert_has(
        &enter_key,
        "keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER",
        "Enter and numpad Enter are both Enter",
    );
    let down = block(&kotlin, "override fun onKeyDown(");
    for fallback in [
        "nativeImeAction(",
        "dispatchEditCommand(",
        "hardwareTextFallback(",
    ] {
        assert!(
            !down.contains(fallback),
            "onKeyDown reaches `{fallback}` only through declinedKeyFallback"
        );
    }
    assert!(
        at(down, "offeredPreIme(event)") < at(down, "declinedKeyFallback(keyCode, event)"),
        "the press is offered (or its pre-IME verdict read) before any fallback"
    );
}

/// Guarantee: a press the tree handled never reaches a fallback, at either
/// stage.
#[test]
fn a_handled_press_reaches_no_fallback() {
    let kotlin = code(KOTLIN);
    let down = squash(block(&kotlin, "override fun onKeyDown("));
    assert_has(
        &down,
        "if (verdict == KEY_VERDICT_HANDLED || declinedEnterInField(keyCode, verdict)) \
         { consumedDownKeys.add(keyCode) traceKey(\"post-ime\", \"core\", event, verdict) return true }",
        "a handled down is consumed and returns",
    );
    assert!(
        at(&down, "if (verdict == KEY_VERDICT_HANDLED")
            < at(&down, "declinedKeyFallback(keyCode, event)"),
        "the handled return comes before the fallback"
    );
    assert_eq!(
        down.matches("declinedKeyFallback(").count(),
        1,
        "onKeyDown runs the fallback at one place only"
    );
    let pre = block(&kotlin, "override fun onKeyPreIme(");
    for fallback in [
        "declinedKeyFallback(",
        "nativeImeAction(",
        "dispatchEditCommand(",
        "hardwareTextFallback(",
    ] {
        assert!(
            !pre.contains(fallback),
            "the pre-IME stage runs no fallback: `{fallback}`"
        );
    }
}

/// Guarantee: an Enter or numpad Enter the tree received and declined
/// (`KEY_VERDICT_DELIVERED`, not left) while a field is focused, bare or
/// modified, is consumed in `onKeyDown` (its up too, through
/// `consumedDownKeys`) and reaches no fallback and no editor action, whatever
/// the field's hint flags. The field gets that Enter once. With no field
/// focused the rule does not apply and the press goes to `super`.
#[test]
fn a_declined_enter_is_consumed_for_every_field() {
    let kotlin = code(KOTLIN);
    let helper = squash(span(
        &kotlin,
        "private fun declinedEnterInField(",
        "private fun declinedKeyFallback(",
    ));
    assert_has(
        &helper,
        "private fun declinedEnterInField(keyCode: Int, verdict: Int): Boolean = \
         imeActive && verdict == KEY_VERDICT_DELIVERED && isEnterKey(keyCode)",
        "every delivered Enter while a field is focused",
    );
    for narrowing in [
        "isShiftPressed",
        "isCtrlPressed",
        "isAltPressed",
        "isMetaPressed",
        "contentType",
        "ImeWireHints",
        "passwordAutofill",
        ".hints",
        "lastKnownState.hints",
    ] {
        assert!(
            !helper.contains(narrowing),
            "the rule holds for every Enter on every field, not only `{narrowing}`: {helper}"
        );
    }
    let down = squash(block(&kotlin, "override fun onKeyDown("));
    let consumed = at(
        &down,
        "if (verdict == KEY_VERDICT_HANDLED || declinedEnterInField(keyCode, verdict)) \
         { consumedDownKeys.add(keyCode)",
    );
    assert!(
        consumed < at(&down, "declinedKeyFallback(keyCode, event)"),
        "a declined Enter in a field returns before any fallback"
    );
    assert!(
        consumed < at(&down, "leftKeyInField("),
        "a declined Enter returns before the left rules, so no editor action follows it"
    );
    assert!(
        !down.contains("nativeImeAction("),
        "onKeyDown itself never runs the editor action"
    );
    assert!(
        down.ends_with("return super.onKeyDown(keyCode, event) }"),
        "with no field focused a declined Enter still reaches super: {down}"
    );
}

/// Guarantee: no hardware Enter is followed by the editor action.
/// `nativeImeAction` is called from one place only, the soft keyboard's
/// `performEditorAction`, and no stage of the hardware key path reaches it.
#[test]
fn no_hardware_enter_reaches_the_editor_action() {
    let kotlin = code(KOTLIN);
    assert_eq!(
        kotlin.matches("nativeImeAction(").count(),
        2,
        "the external declaration and performEditorAction only"
    );
    for sig in [
        "private fun leftKeyInField(",
        "override fun onKeyPreIme(",
        "override fun onKeyDown(",
        "override fun onKeyUp(",
        "private fun declinedKeyFallback(",
        "private fun hardwareTextFallback(",
        "private fun offerKey(",
    ] {
        assert!(
            !block(&kotlin, sig).contains("nativeImeAction("),
            "{sig} never runs the editor action"
        );
    }
}

/// Guarantee: the soft keyboard's own editor action (its Done key) still
/// submits through `nativeImeAction` and reconciles the IME.
#[test]
fn the_soft_keyboard_editor_action_path_is_kept() {
    let kotlin = code(KOTLIN);
    let body = squash(block(
        &kotlin,
        "override fun performEditorAction(actionCode: Int): Boolean",
    ));
    assert_has(
        &body,
        "if (handle != 0L) { nativeImeAction(handle, actionCode) pollImeAfterDispatch() } \
         return true",
        "performEditorAction forwards the action and polls the IME",
    );
}

/// Guarantee: exactly one stage offers each event. `onKeyDown` reuses the
/// pre-IME verdict for an event the pre-IME stage offered, and `onKeyUp`
/// offers only an up that had no pre-IME stage.
#[test]
fn on_key_down_never_offers_an_event_the_pre_ime_stage_offered() {
    let kotlin = code(KOTLIN);
    let down = squash(block(&kotlin, "override fun onKeyDown("));
    assert_has(
        &down,
        "val verdict = if (offeredPreIme(event)) preImeVerdict else offerKey(event)",
        "a pre-IME offered event is not offered again",
    );
    assert_eq!(
        down.matches("offerKey(").count(),
        1,
        "onKeyDown offers at one place only"
    );
    let pre = squash(block(&kotlin, "override fun onKeyPreIme("));
    assert!(
        at(&pre, "val verdict = offerKey(event)") < at(&pre, "preImeVerdict = verdict"),
        "the pre-IME stage records the verdict it got"
    );
    let up = squash(block(&kotlin, "override fun onKeyUp("));
    assert_has(
        &up,
        "if (handle != 0L && offerable(event) && !offeredPreIme(event)) { val verdict = offerKey(event)",
        "onKeyUp offers only an up the pre-IME stage did not",
    );
    assert_has(
        block(&kotlin, "private fun clearKeyBookkeeping("),
        "preImeVerdict = KEY_VERDICT_NOT_DELIVERED",
        "clearKeyBookkeeping forgets the recorded verdict",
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

/// Guarantee: every offerable press is offered before the IME, with or
/// without a focused field. The pre-IME offer is gated only on a live handle
/// and `offerable`.
#[test]
fn pre_ime_offer_is_gated_only_on_the_handle_and_offerable() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "override fun onKeyPreIme("));
    assert_has(
        &body,
        "if (handle == 0L || !offerable(event)) { return super.onKeyPreIme(keyCode, event) }",
        "only a missing handle or an unofferable event skips the pre-IME offer",
    );
    for focus in [
        "imeActive",
        "lastKnownState",
        "contentType",
        "ImeWireHints",
        "passwordAutofill",
        ".hints",
        "lastKnownState.hints",
    ] {
        assert!(
            !body.contains(focus),
            "the pre-IME offer does not depend on the focused field: `{focus}`"
        );
    }
}

/// Guarantee: a down the tree handled at the pre-IME stage is consumed, so
/// the IME never sees it, and the up of a consumed down is consumed too.
#[test]
fn a_handled_pre_ime_down_is_consumed_and_its_up_too() {
    let kotlin = code(KOTLIN);
    let body = squash(block(&kotlin, "override fun onKeyPreIme("));
    assert_has(
        &body,
        "val consumed = if (event.action == KeyEvent.ACTION_DOWN) { \
         if (verdict == KEY_VERDICT_HANDLED) { consumedDownKeys.add(keyCode) } \
         else { consumedDownKeys.remove(keyCode) } verdict == KEY_VERDICT_HANDLED } \
         else { consumedDownKeys.remove(keyCode) }",
        "a handled down is consumed; an up is consumed exactly when its down was",
    );
    assert_has(
        &body,
        "if (consumed) { traceKey(\"pre-ime\", \"core\", event, verdict) return true }",
        "a consumed press is kept from the IME",
    );
}

/// Guarantee: a press the pre-IME stage offered and the tree declined
/// reaches the IME through `super`, and the stage records the event so the
/// post-IME stage does not offer it again.
#[test]
fn a_declined_pre_ime_press_is_recorded_and_returns_super() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "override fun onKeyPreIme(");
    let record = at(body, "preImeEventTime = event.eventTime");
    let offer = at(body, "offerKey(event)");
    assert!(record < offer, "the event is recorded before it is offered");
    assert_has(
        &squash(body),
        "traceKey(\"pre-ime\", \"super\", event, verdict) return super.onKeyPreIme(keyCode, event) }",
        "a declined pre-IME offer reaches the IME",
    );
}

/// Guarantee: the Terminal-specific key helpers are gone, and the key path
/// treats every field alike. The hint flags themselves still map to an input
/// type outside the key path.
#[test]
fn terminal_key_helpers_are_gone() {
    for name in [
        "offerTerminalChordFirst",
        "terminalPreImeOffer",
        "terminalDeliveredFallsBack",
        "terminal_platform_owned",
    ] {
        assert!(!KOTLIN.contains(name), "`{name}` is still in the view");
    }
    let kotlin = code(KOTLIN);
    for sig in [
        "override fun onKeyPreIme(",
        "override fun onKeyDown(",
        "override fun onKeyUp(",
        "private fun declinedKeyFallback(",
        "private fun hardwareTextFallback(",
        "private fun offerKey(",
    ] {
        let body = block(&kotlin, sig);
        for hint in [
            "CONTENT_TYPE_TERMINAL",
            "contentType",
            "ImeWireHints",
            "passwordAutofill",
            ".hints",
            "lastKnownState.hints",
        ] {
            assert!(!body.contains(hint), "{sig} reads no hint state: `{hint}`");
        }
    }
}

/// Guarantee: system, media, gamepad and never-intercept keys are never
/// offered, at either stage.
#[test]
fn system_keys_are_never_offered() {
    let kotlin = code(KOTLIN);
    for sig in ["override fun onKeyPreIme(", "override fun onKeyDown("] {
        assert_has(
            &squash(block(&kotlin, sig)),
            "if (handle == 0L || !offerable(event)) {",
            sig,
        );
    }
    let guard = span(
        &kotlin,
        "private fun offerable(",
        "private fun offeredPreIme(",
    );
    assert_has(guard, "!event.isSystem", "offerable guard");
    assert_has(guard, "!neverIntercepted(event.keyCode)", "offerable guard");
    assert_has(
        guard,
        "!KeyEvent.isGamepadButton(event.keyCode)",
        "offerable guard",
    );
    let never = block(&kotlin, "private fun neverIntercepted(");
    for key in [
        "KEYCODE_BACK",
        "KEYCODE_VOLUME_UP",
        "KEYCODE_MEDIA_PLAY_PAUSE",
    ] {
        assert_has(never, key, "neverIntercepted list");
    }
}

/// Guarantee: every offer, and every fallback that edits the field, still
/// reconciles the IME in the same event pass.
#[test]
fn every_offer_reconciles_the_ime() {
    let kotlin = code(KOTLIN);
    let body = block(&kotlin, "private fun offerKey(");
    assert!(
        at(body, "nativeOnKey(") < at(body, "pollImeAfterDispatch()"),
        "offerKey must reconcile the IME after handing the key over"
    );
    for sig in [
        "override fun onKeyPreIme(",
        "override fun onKeyDown(",
        "override fun onKeyUp(",
    ] {
        assert!(
            !block(&kotlin, sig).contains("nativeOnKey("),
            "{sig} offers only through offerKey"
        );
    }
    assert_has(
        block(&kotlin, "private fun dispatchEditCommand("),
        "pollImeAfterDispatch()",
        "the edit command reconciles the IME",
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
    let handled = at(down, "if (verdict == KEY_VERDICT_HANDLED");
    let after = &down[handled..];
    let returned = at(after, "return true");
    let cleared = at(after, "consumedDownKeys.remove(keyCode)");
    assert!(
        returned < cleared && cleared < at(after, "declinedKeyFallback("),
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
fn hardware_key_passes_no_focus_and_press_has_no_route_check() {
    let body = squash(block(&code(INPUT), "pub(crate) fn hardware_key("));
    assert_has(
        &body,
        "&code_point_text(unicode_char), &code_point_text(base_char), mods, );",
        "the caller hands resolve_key only the key data and the modifiers",
    );
    assert!(
        !body.contains("focus"),
        "the caller reads nothing about focus: {body}"
    );
    let press = squash(block(&code(COMMON), "fn press("));
    assert!(
        !press.contains("route_press"),
        "every resolved press is delivered, with no route check: {press}"
    );
}
