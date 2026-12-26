//! Stylus handwriting contract, checked on the host.
//!
//! No cargo gate compiles the Kotlin views, so this file pins on the source
//! (same pattern as `tests/ime_editor_contract.rs`) that a stylus stroke over
//! the focused field starts a handwriting session and never drags in the tree,
//! that nothing else starts one, and that the soft keyboard stays down for a
//! field a stylus activated only while handwriting is possible in it.

const SURFACE: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);
const HOSTED: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustHostedSurfaceView.kt"
);

/// `source` without comment-only lines, whitespace runs collapsed to one space.
fn code(source: &str) -> String {
    source
        .lines()
        .map(str::trim_start)
        .filter(|line| !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*')))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text from `signature` to the end of the brace block that follows it.
fn block<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = at(source, signature);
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
fn automatic_handwriting_is_off_on_both_views() {
    let surface = code(SURFACE);
    assert!(
        block(&surface, "internal fun disableAutoHandwriting(view: View)")
            .contains("if (Build.VERSION.SDK_INT >= 34) { view.isAutoHandwritingEnabled = false }")
    );
    assert!(block(&surface, "init {").contains("disableAutoHandwriting(this)"));
    assert!(
        block(&code(HOSTED), "init {").contains("FrustSurfaceView.disableAutoHandwriting(this)")
    );
}

#[test]
fn only_a_live_field_that_is_not_secret_or_suppressed_declares_handwriting() {
    let surface = code(SURFACE);
    let create = block(&surface, "internal fun createInputConnection(");
    assert!(create.contains(
        "if (Build.VERSION.SDK_INT >= 35) { \
         outAttrs.setStylusHandwritingEnabled(state != null && allowsHandwriting(state)) }"
    ));
    assert!(surface.contains(
        "private fun allowsHandwriting(state: ImeWireState): Boolean = \
         state.active && !state.suppressSoftKeyboard && !state.hints.secret"
    ));
}

#[test]
fn both_ends_of_a_stylus_count_and_any_other_contact_clears_it() {
    let surface = code(SURFACE);
    let note = block(&surface, "internal fun noteContactTool(event: MotionEvent)");
    assert!(note.contains("if (event.actionMasked != MotionEvent.ACTION_DOWN) return"));
    assert!(note.contains(
        "lastContactStylus = \
         tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER"
    ));
    assert_eq!(
        surface.matches("lastContactStylus =").count(),
        3,
        "the declaration, the one unconditional write, so a finger clears it, and forgetStylus"
    );
    assert!(
        block(&surface, "private fun forgetStylus()").contains("{ lastContactStylus = false }")
    );
}

#[test]
fn the_stylus_is_forgotten_with_its_gesture_and_by_a_key_or_an_accessibility_action() {
    let surface = code(SURFACE);
    let hosted = code(HOSTED);
    assert!(
        block(&surface, "internal fun endContact(event: MotionEvent)").contains(
            "if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) \
             forgetStylus()"
        )
    );
    // Both stages of a key, on either view, reach the tree through offerKey.
    let key = block(&surface, "private fun offerKey(");
    assert!(at(key, "forgetStylus()") < at(key, "nativeOnKey("));

    let noting = block(&surface, "internal fun notingActions(");
    let action = block(noting, "override fun performAction(");
    assert!(
        at(action, "forgetStylus()")
            < at(
                action,
                "return provider.performAction(virtualViewId, action, arguments)"
            )
    );
    assert!(noting.contains("provider.createAccessibilityNodeInfo(virtualViewId)"));
    assert!(noting.contains("provider.findFocus(focusType)"));
    assert!(surface.contains("super.getAccessibilityNodeProvider()?.let { notingActions(it) }"));
    assert!(
        hosted
            .contains("super.getAccessibilityNodeProvider()?.let { frustView.notingActions(it) }")
    );
}

#[test]
fn each_view_decides_on_handwriting_before_the_touch_path_and_tracks_the_down_after_it() {
    let surface = code(SURFACE);
    let hosted = code(HOSTED);
    for (source, note, withhold, track, end) in [
        (
            &surface,
            "noteContactTool(event)",
            "if (withholdStroke(this, event)) return true",
            "if (platformViewForwardTarget == null) trackHandwriting(this, event)",
            "endContact(event)",
        ),
        (
            &hosted,
            "frustView.noteContactTool(event)",
            "if (frustView.withholdStroke(this, event)) return true",
            "frustView.trackHandwriting(this, event)",
            "frustView.endContact(event)",
        ),
    ] {
        let dispatch = block(
            source,
            "override fun dispatchTouchEvent(event: MotionEvent)",
        );
        let touch = at(dispatch, "val handled = super.dispatchTouchEvent(event)");
        assert_eq!(dispatch.matches("super.dispatchTouchEvent(").count(), 1);
        assert!(
            at(dispatch, note) < at(dispatch, withhold) && at(dispatch, withhold) < touch,
            "a move that becomes handwriting, and all that follows it, never reaches the tree"
        );
        assert!(
            touch < at(dispatch, track),
            "the down may focus the field, so the editor is only known after it"
        );
        assert!(
            touch < at(dispatch, end),
            "the poll inside the touch path still sees the stylus on its last event"
        );
        assert!(dispatch.contains("return handled"));
    }
}

#[test]
fn a_handed_over_stroke_is_cancelled_once_and_swallowed_until_the_next_down() {
    let surface = code(SURFACE);
    let withhold = block(&surface, "internal fun withholdStroke(");
    let swallow = at(
        withhold,
        "if (handedOverFrom === view) { \
         if (event.actionMasked != MotionEvent.ACTION_DOWN) return true handedOverFrom = null }",
    );
    let decide = at(
        withhold,
        "if (Build.VERSION.SDK_INT < 34 || !startsHandwriting(view, event)) return false",
    );
    let cancel = at(
        withhold,
        "MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }",
    );
    let send = at(withhold, "view.dispatchTouchEvent(cancel)");
    let recycle = at(withhold, "cancel.recycle()");
    let hand_over = at(withhold, "handedOverFrom = view");
    let start = at(withhold, "imm.startStylusHandwriting(view)");
    assert!(swallow < decide && decide < cancel && cancel < send);
    assert!(
        send < recycle && recycle < hand_over,
        "marked before the cancel, the stroke would swallow it"
    );
    assert!(hand_over < start);
    assert_eq!(withhold.matches("dispatchTouchEvent(").count(), 1);
    assert_eq!(surface.matches("handedOverFrom = null").count(), 1);
    assert_eq!(surface.matches("handedOverFrom = view").count(), 1);
}

#[test]
fn a_session_starts_once_past_the_slop_behind_the_api_and_availability_checks() {
    let surface = code(SURFACE);
    let starts = block(&surface, "private fun startsHandwriting(");
    let armed = at(
        starts,
        "if (!handwritingArmed || event.actionMasked != MotionEvent.ACTION_MOVE) return false",
    );
    let slop = at(starts, "if (dx * dx + dy * dy <= slop * slop) return false");
    let disarm = at(starts, "handwritingArmed = false");
    let check = at(
        starts,
        "return !held && !strokeSelectedText() && canHandwrite(view)",
    );
    assert!(armed < slop && slop < disarm && disarm < check);
    assert_eq!(surface.matches("startStylusHandwriting(").count(), 1);
    assert!(!code(HOSTED).contains("startStylusHandwriting("));

    let track = block(&surface, "internal fun trackHandwriting(");
    assert!(track.contains("if (Build.VERSION.SDK_INT < 34) return"));
    assert!(track.contains("MotionEvent.ACTION_MOVE -> {} else -> handwritingArmed = false"));

    // A double tap or a hold selects a word without passing the slop.
    let selected = block(&surface, "private fun strokeSelectedText()");
    assert!(selected.contains("now.selBase != now.selExt &&"));
    assert!(selected.contains("before.selBase != now.selBase || before.selExt != now.selExt"));

    assert!(surface.contains(
        "private fun canHandwrite(view: View): Boolean = \
         handle != 0L && isImeEditor(view) && stylusWritesIn(lastKnownState)"
    ));
    assert!(surface.contains(
        "private fun stylusWritesIn(state: ImeWireState?): Boolean = \
         lastContactStylus && state != null && allowsHandwriting(state) && \
         isHandwritingAvailable() && usableEditorRect() != null"
    ));
    assert!(surface.contains(
        "private fun isHandwritingAvailable(): Boolean = \
         Build.VERSION.SDK_INT >= 34 && imm.isStylusHandwritingAvailable()"
    ));
}

#[test]
fn only_a_stroke_that_goes_down_in_the_editor_is_armed() {
    let surface = code(SURFACE);
    let track = block(&surface, "internal fun trackHandwriting(");
    assert!(
        track.contains("handwritingArmed = canHandwrite(view) && strokeStartsInEditor(view)"),
        "the availability checks come first"
    );
    assert_eq!(track.matches("strokeStartsInEditor(").count(), 1);
    assert!(
        surface.contains("private external fun nativeImeEditorRect(handle: Long): FloatArray?")
    );
    let bounds = block(&surface, "private fun strokeStartsInEditor(view: View)");
    assert!(bounds.contains("val rect = usableEditorRect() ?: return false"));
    for edge in [
        "maxOf(rect[0] - growX, 0f)",
        "maxOf(rect[1] - growY, 0f)",
        "minOf(rect[0] + rect[2] + growX, view.width.toFloat())",
        "minOf(rect[1] + rect[3] + growY, view.height.toFloat())",
    ] {
        assert!(bounds.contains(edge), "`{edge}` not found");
    }
    assert!(surface.contains("const val HANDWRITING_BOUNDS_X_DP = 10f"));
    assert!(surface.contains("const val HANDWRITING_BOUNDS_Y_DP = 40f"));
}

#[test]
fn the_rectangle_is_usable_and_asked_for_once_per_contact_and_editor() {
    let surface = code(SURFACE);
    let rect = block(&surface, "private fun usableEditorRect(): FloatArray?");
    assert!(rect.contains(
        "if (!editorRectKnown) { editorRectKnown = true \
         editorRect = nativeImeEditorRect(handle) \
         ?.takeIf { it.size >= 4 && it[2] > 0f && it[3] > 0f } }"
    ));
    assert_eq!(surface.matches("= nativeImeEditorRect(handle)").count(), 1);
    assert!(
        block(&surface, "internal fun noteContactTool(event: MotionEvent)")
            .contains("editorRectKnown = false")
    );
    let poll = block(&surface, "private fun pollImeAfterDispatch");
    let forget = at(
        poll,
        "if (!imeActive || focusMoved || suppressSoftKeyboardChanged || editor !== imeEditor) \
         { editorRectKnown = false }",
    );
    assert!(forget < at(poll, "stylusWritesIn(state)"));
}

#[test]
fn a_stylus_tap_on_the_field_that_was_the_editor_already_shows_the_keyboard() {
    let surface = code(SURFACE);
    let note = block(&surface, "internal fun noteContactTool(event: MotionEvent)");
    assert!(note.contains("editorAtDown = if (imeActive) lastImeFocusHolderEpoch else null"));
    assert!(surface.contains(
        "private fun stylusTappedEditor(focusHolder: Long): Boolean = \
         strokeOnField && editorAtDown == focusHolder"
    ));
    assert!(
        block(&surface, "internal fun trackHandwriting(")
            .contains("strokeOnField = handwritingArmed && strokeStartsOnField()")
    );
    let poll = block(&surface, "private fun pollImeAfterDispatch");
    assert!(poll.contains(
        "(!stylusWritesIn(state) || stylusTappedEditor(focusHolderEpoch)) ) { \
         imeEditor?.let { imm.showSoftInput(it, 0) } }"
    ));
}

#[test]
fn every_path_that_shows_the_keyboard_leaves_it_down_for_a_stylus() {
    let surface = code(SURFACE);
    let poll = block(&surface, "private fun pollImeAfterDispatch");
    assert!(poll.contains(
        "if (!state.suppressSoftKeyboard && !stylusWritesIn(state)) { \
         imm.showSoftInput(editor, 0) }"
    ));
    assert!(poll.contains(
        "if (touchUp && !state.suppressSoftKeyboard && \
         (!stylusWritesIn(state) || stylusTappedEditor("
    ));
    assert!(
        block(&surface, "private fun handOffEditor(")
            .contains("else if (!stylusWritesIn(state)) { imm.showSoftInput(editor, 0) }")
    );
    assert!(
        block(&surface, "internal fun hostedWindowFocusChanged(").contains(
            "state?.suppressSoftKeyboard == false && !stylusWritesIn(state)) { \
             view.post { if (isImeEditor(view)) imm.showSoftInput(view, 0) } }"
        )
    );
    assert_eq!(
        surface.matches("imm.showSoftInput(").count(),
        4,
        "a new show path needs the stylus case too"
    );
}
