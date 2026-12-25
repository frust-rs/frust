//! Density-change contract, checked on the host.
//!
//! The manifests declare `density` in `configChanges`, so a density change
//! reaches Rust only if `FrustSurfaceView` sends it. No cargo gate compiles the
//! Kotlin view, so this pins on the source (same pattern as
//! `tests/ime_editor_contract.rs`).

const KOTLIN: &str = include_str!(
    "../platform/android/frust-embedding/src/main/kotlin/dev/frust/FrustSurfaceView.kt"
);

/// `KOTLIN` without comment-only lines, whitespace runs collapsed to one space.
fn view() -> String {
    KOTLIN
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !(line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        })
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

const SEND: &str = "nativeOnSurfaceChanged(handle, holder.surface,";

#[test]
fn configuration_change_sends_a_changed_density() {
    let src = view();
    let changed = block(&src, "override fun onConfigurationChanged(");
    let guard = block(
        changed,
        "if (density != sentDensity && surfaceHeld && holder.surface.isValid)",
    );
    assert!(changed.contains("val density = scaleFactor"));
    assert!(
        guard.contains(SEND) && guard.contains("frame.height(), density)"),
        "a changed density must be sent with the held surface"
    );
    assert_eq!(changed.matches(SEND).count(), 1, "only the guarded send");
    assert!(guard.contains("noteDensitySent(density)"));
    assert!(changed.contains("resendHostedSurfaces()"));
}

#[test]
fn a_changed_density_sends_the_insets_again() {
    let src = view();
    let note = block(&src, "private fun noteDensitySent(");
    assert!(note.contains("if (density == sentDensity) return"));
    assert!(note.contains("sentDensity = density"));
    assert!(note.contains("lastInsets?.let { dispatchInsets(it) }"));
    assert!(note.contains("ViewCompat.requestApplyInsets(this)"));
}

#[test]
fn every_main_surface_send_records_its_density() {
    let src = view();
    // The surface callbacks may run first: they must refresh the insets too.
    for signature in [
        "override fun surfaceCreated(",
        "override fun surfaceChanged(",
        "override fun onConfigurationChanged(",
    ] {
        let body = block(&src, signature);
        assert_eq!(body.matches(SEND).count(), 1, "{signature}");
        assert!(body.contains("noteDensitySent(density)"), "{signature}");
    }
    assert_eq!(
        src.matches(SEND).count(),
        3,
        "a new send site must record it"
    );
    assert!(block(&src, "override fun surfaceCreated(").contains("sentDensity = scaleFactor"));
}

#[test]
fn hosted_surfaces_are_sent_again_at_a_changed_density() {
    let src = view();
    let resend = block(&src, "private fun resendHostedSurfaces(");
    assert!(resend.contains("sent.density != density && sent.surface.isValid"));
    assert!(resend.contains("hostedSurfaceChanged(surfaceId, sent.surface,"));
    assert!(
        block(&src, "internal fun hostedSurfaceDestroyed(")
            .contains("sentHostedSurfaces.remove(surfaceId)"),
        "a withdrawn surface must not be sent again"
    );
}
