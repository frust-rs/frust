//! Display-features contract, checked on the host.
//!
//! The export and the handle compile only for Android, so this pins on the
//! source (same pattern as `tests/frame_sync.rs`).

const LIB: &str = include_str!("../src/lib.rs");
const GLUE: &str = include_str!("../src/jni_glue.rs");
const SURFACE: &str = include_str!("../src/app/surface.rs");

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

#[test]
fn the_export_is_declared_in_lib_and_guarded_in_the_glue() {
    let lib = code(LIB);
    let export = block(
        &lib,
        "fn Java_dev_frust_FrustSurfaceView_nativeOnDisplayFeatures",
    );
    assert!(export.contains("jni_glue::native_on_display_features(env, handle, pack)"));

    let glue = code(GLUE);
    let body = block(&glue, "pub fn native_on_display_features(");
    assert!(body.contains("guard(\"nativeOnDisplayFeatures\""));
    assert!(body.contains("unsafe { handle_mut(handle) }"));
    assert!(body.contains("(DisplayFeatures::MAX + 1) * DISPLAY_FEATURE_STRIDE"));
    assert!(body.contains(".min(cap)"), "the read must stay bounded");
}

#[test]
fn set_insets_keeps_the_display_features() {
    let surface = code(SURFACE);
    let body = block(&surface, "pub(crate) fn set_insets(");
    assert!(body.contains("merge_inset_edges(self.insets, edges)"));
    assert!(
        !body.contains("self.insets ="),
        "set_insets must not replace the stored insets itself"
    );
    assert!(!surface.contains("self.insets = logical_insets("));
    assert!(!surface.contains("self.insets = WindowInsets"));
}

#[test]
fn set_display_features_scales_merges_and_republishes() {
    let surface = code(SURFACE);
    let body = block(&surface, "pub(crate) fn set_display_features(");
    assert!(body.contains("scale_display_feature_pack(pack, scale)"));
    assert!(body.contains("merge_display_features(self.insets, features)"));
    assert!(body.contains("self.commit_insets(insets)"));
    let commit = block(&surface, "fn commit_insets(");
    assert!(commit.contains("self.push_insets(insets)"));
    assert!(commit.contains("self.push_window_metrics()"));
}

#[test]
fn a_scale_change_recomputes_the_display_features() {
    let surface = code(SURFACE);
    for signature in [
        "pub(crate) fn resize_surface(",
        "pub(crate) fn set_window(",
        "pub(crate) fn split_recreate_surface(",
    ] {
        let body = block(&surface, signature);
        assert!(
            body.contains("self.rescale_display_features(old_scale)"),
            "{signature}"
        );
    }
    let rescale = block(&surface, "fn rescale_display_features(");
    assert!(rescale.contains("physical_display_feature_pack(self.insets.display_features"));
    assert!(rescale.contains("self.set_display_features(&pack)"));
}
