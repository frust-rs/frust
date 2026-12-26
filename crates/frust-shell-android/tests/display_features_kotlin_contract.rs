//! Display-features contract of the Kotlin host, checked on the source.
//!
//! No cargo gate compiles the Kotlin (same pattern as
//! `tests/config_change_contract.rs`). The Rust half is pinned by
//! `tests/display_features_contract.rs`.

const GRADLE: &str = include_str!("../platform/android/frust-embedding/build.gradle.kts");
const ACTIVITY: &str =
    include_str!("../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustActivity.kt");
const VIEW: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);
const FEATURES: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustDisplayFeatures.kt"
);
/// `frust-core` is an Android-only dependency of this crate, so the host test reads the limit
/// from its source.
const CORE_INSETS: &str = include_str!("../../frust-core/src/insets.rs");

/// `frust_core::DisplayFeatures::MAX`, read from the declaration in `frust-core`.
fn rust_feature_limit() -> usize {
    let (_, rest) = CORE_INSETS
        .split_once("impl DisplayFeatures {")
        .expect("frust-core no longer has an `impl DisplayFeatures` block");
    let (_, rest) = rest
        .split_once("pub const MAX: usize = ")
        .expect("`DisplayFeatures::MAX` is no longer declared as a `usize` literal");
    let (value, _) = rest.split_once(';').expect("unterminated constant");
    value
        .trim()
        .parse()
        .expect("`DisplayFeatures::MAX` is not a plain number")
}

fn squash<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    lines
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `source` without comment-only lines, whitespace runs collapsed to one space.
fn code(source: &str) -> String {
    squash(source.lines().filter(|line| {
        let line = line.trim_start();
        !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
    }))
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

fn at(source: &str, needle: &str) -> usize {
    source
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` not found"))
}

#[test]
fn the_window_artifacts_are_pinned() {
    let gradle = code(GRADLE);
    for line in [
        "implementation(\"androidx.window:window:1.5.1\")",
        "implementation(\"androidx.window:window-java:1.5.1\")",
    ] {
        assert!(gradle.contains(line), "{line}");
    }
}

#[test]
fn the_layout_listener_lives_from_start_to_stop() {
    let activity = code(ACTIVITY);
    let start = block(&activity, "private fun startWindowLayoutInfo(");
    assert!(start.contains(".addWindowLayoutInfoListener("));
    assert!(start.contains("ContextCompat.getMainExecutor(this), windowLayoutInfoListener,"));
    assert!(
        block(&activity, "private fun stopWindowLayoutInfo(")
            .contains("removeWindowLayoutInfoListener(windowLayoutInfoListener)"),
        "the listener that was added must be the one removed"
    );

    let on_start = block(&activity, "override fun onStart(");
    assert!(at(on_start, "surfaceView.onStart()") < at(on_start, "startWindowLayoutInfo()"));
    for (signature, forward) in [
        ("override fun onStop(", "surfaceView.onStop()"),
        ("override fun onDestroy(", "surfaceView.onDestroy()"),
    ] {
        let body = block(&activity, signature);
        assert!(at(body, "stopWindowLayoutInfo()") < at(body, forward));
    }
}

#[test]
fn the_view_pushes_from_every_source() {
    let view = code(VIEW);
    assert!(
        view.contains(
            "private external fun nativeOnDisplayFeatures(handle: Long, pack: FloatArray)"
        )
    );
    let push = block(&view, "private fun pushDisplayFeatures(");
    let guard = at(push, "if (handle == 0L) return");
    let origin = at(push, "getLocationInWindow(origin)");
    let same = at(push, "if (pack.contentEquals(sentDisplayFeatures)) return");
    let send = at(push, "nativeOnDisplayFeatures(handle, pack)");
    assert!(guard < origin && origin < same && same < send);

    let insets = block(&view, "private fun dispatchInsets(");
    assert!(
        at(
            insets,
            "lastCutouts = windowInsets.displayCutout?.boundingRects"
        ) < at(insets, "pushDisplayFeatures()")
    );
    let folds = block(&view, "internal fun onFoldsChanged(");
    assert!(at(folds, "lastFolds = folds") < at(folds, "pushDisplayFeatures()"));
    let created = block(&view, "override fun surfaceCreated(");
    assert!(at(created, "handle = nativeInit(") < at(created, "pushDisplayFeatures()"));
    assert!(
        block(&view, "override fun onLayout(").contains("if (changed) pushDisplayFeatures()"),
        "native app chrome moves the view with no new insets"
    );
}

#[test]
fn destroy_forgets_the_features() {
    let view = code(VIEW);
    let destroy = block(&view, "fun onDestroy(");
    for reset in [
        "lastFolds = emptyList()",
        "lastCutouts = emptyList()",
        "sentDisplayFeatures = null",
    ] {
        assert!(destroy.contains(reset), "{reset}");
    }
}

#[test]
fn the_pack_follows_the_rust_slot_order() {
    let comments = squash(
        FEATURES
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("//")),
    );
    assert!(comments.contains(
        "Slots: x, y, width, height, marginLeft, marginTop, marginRight, marginBottom, \
         kind, active."
    ));

    let features = code(FEATURES);
    assert!(features.contains("private const val STRIDE = 10"));
    assert!(features.contains("private const val KIND_FOLD = 0f"));
    assert!(features.contains("private const val KIND_CUTOUT = 1f"));
    let pack = block(&features, "fun pack(");
    // One above the Rust limit, so the Rust shell does the capping and logs what it drops.
    let cap = rust_feature_limit() + 1;
    assert!(pack.contains(&format!(
        "folds: List<FoldRect>, cutouts: List<Rect>, max: Int = {cap}"
    )));
    for write in [
        "out[at] = bounds.left.toFloat()",
        "out[at + 1] = bounds.top.toFloat()",
        "out[at + 2] = bounds.width().toFloat()",
        "out[at + 3] = bounds.height().toFloat()",
        "out[at + 8] = if (fold != null) KIND_FOLD else KIND_CUTOUT",
        "out[at + 9] = if (fold == null || fold.halfOpened) 1f else 0f",
    ] {
        assert!(pack.contains(write), "{write}");
    }
    assert!(
        block(&features, "fun folds(").contains("it.state == FoldingFeature.State.HALF_OPENED")
    );
}
