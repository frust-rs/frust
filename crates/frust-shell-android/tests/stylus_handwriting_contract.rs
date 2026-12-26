//! Stylus handwriting contract, checked on the host.
//!
//! No cargo gate compiles the Kotlin views, so this file pins on the source
//! (same pattern as `tests/ime_editor_contract.rs`) that a stylus stroke over
//! the focused field starts a handwriting session, that nothing else does, and
//! that the soft keyboard stays down for a field a stylus activated.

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
fn only_a_live_field_that_is_not_secret_declares_handwriting() {
    let surface = code(SURFACE);
    let create = block(&surface, "internal fun createInputConnection(");
    assert!(create.contains(
        "if (Build.VERSION.SDK_INT >= 35) { \
         outAttrs.setStylusHandwritingEnabled(state?.active == true && !hints.secret) }"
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
        2,
        "the declaration and the one unconditional write, so a finger clears it"
    );
}

#[test]
fn each_view_notes_the_tool_before_the_touch_path_and_tracks_the_stroke_after_it() {
    let surface = code(SURFACE);
    let hosted = code(HOSTED);
    for (source, note, track) in [
        (
            &surface,
            "noteContactTool(event)",
            "if (platformViewForwardTarget == null) trackHandwriting(this, event)",
        ),
        (
            &hosted,
            "frustView.noteContactTool(event)",
            "frustView.trackHandwriting(this, event)",
        ),
    ] {
        let dispatch = block(
            source,
            "override fun dispatchTouchEvent(event: MotionEvent)",
        );
        let touch = at(dispatch, "val handled = super.dispatchTouchEvent(event)");
        assert!(
            at(dispatch, note) < touch,
            "the poll inside the touch path reads the tool to decide on the keyboard"
        );
        assert!(
            touch < at(dispatch, track),
            "the down may focus the field, so the editor is only known after it"
        );
        assert!(dispatch.contains("return handled"));
    }
}

#[test]
fn a_session_starts_once_past_the_slop_behind_the_api_and_availability_checks() {
    let surface = code(SURFACE);
    let track = block(&surface, "internal fun trackHandwriting(");
    let api = at(track, "if (Build.VERSION.SDK_INT < 34) return");
    let slop = at(track, "if (dx * dx + dy * dy <= slop * slop) return");
    let disarm = slop + at(&track[slop..], "handwritingArmed = false");
    let check = at(track, "if (editor != null && !held && canHandwrite(view))");
    let start = at(track, "imm.startStylusHandwriting(editor)");
    assert!(api < slop && slop < disarm && disarm < check && check < start);
    assert!(track.contains("val editor = imeEditor"));
    assert!(track.contains("else -> handwritingArmed = false"));
    assert_eq!(surface.matches("startStylusHandwriting(").count(), 1);
    assert!(!code(HOSTED).contains("startStylusHandwriting("));

    assert!(surface.contains(
        "private fun canHandwrite(view: View): Boolean = \
         handle != 0L && isImeEditor(view) && stylusWritesIn(lastKnownState)"
    ));
    assert!(surface.contains(
        "private fun stylusWritesIn(state: ImeWireState?): Boolean = \
         lastContactStylus && state != null && !state.hints.secret && isHandwritingAvailable()"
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
        "the cheap checks come first: the rectangle walks the whole tree"
    );
    assert_eq!(track.matches("strokeStartsInEditor(").count(), 1);
    assert!(
        surface.contains("private external fun nativeImeEditorRect(handle: Long): FloatArray?")
    );
    let bounds = block(&surface, "private fun strokeStartsInEditor(view: View)");
    assert!(bounds.contains("if (rect == null || rect.size < 4) return false"));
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
fn every_path_that_shows_the_keyboard_leaves_it_down_for_a_stylus() {
    let surface = code(SURFACE);
    let poll = block(&surface, "private fun pollImeAfterDispatch");
    assert!(poll.contains(
        "if (!state.suppressSoftKeyboard && !stylusWritesIn(state)) { \
         imm.showSoftInput(editor, 0) }"
    ));
    assert!(
        poll.contains("if (touchUp && !state.suppressSoftKeyboard && !stylusWritesIn(state)) {")
    );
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
