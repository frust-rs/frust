//! Frame-retry contract, checked on the host.
//!
//! A frame that presented nothing because its swapchain was reconfigured, or no
//! image could be acquired, must ask for another frame: an idle screen produces
//! none by itself. `src/app/render.rs` is compiled only for Android, so this
//! pins on the source (same pattern as `tests/config_change_contract.rs`).

const RENDER_RS: &str = include_str!("../src/app/render.rs");

/// `source` without comment-only lines, whitespace runs collapsed to one space.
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

const REQUEST: &str = "request_retained_repaint();";
const UNPRESENTED_ARM: &str = "Ok(outcome @ (FrameOutcome::Redraw | FrameOutcome::Skipped)) =>";

/// The `match render_result` that acts on the frame's outcome.
fn outcome_match(source: &str) -> &str {
    block(source, "match render_result {")
}

#[test]
fn a_reconfigured_or_skipped_frame_asks_for_another() {
    let src = code(RENDER_RS);
    let arm = block(outcome_match(&src), UNPRESENTED_ARM);
    let guard = block(
        arm,
        "if wants_another_frame(outcome, renderer.phase(), refused)",
    );
    assert!(
        guard.contains(REQUEST),
        "the decision must reach the request"
    );
    assert_eq!(arm.matches(REQUEST).count(), 1, "one request per frame");
    for looping in ["loop ", "while ", "for "] {
        assert!(
            !arm.contains(looping),
            "the retry is one request, not a loop"
        );
    }
}

#[test]
fn a_lost_or_presented_frame_asks_for_nothing() {
    let src = code(RENDER_RS);
    let outcomes = outcome_match(&src);
    for signature in [
        "Ok(FrameOutcome::SurfaceLost) =>",
        "Ok(FrameOutcome::Rendered) =>",
    ] {
        let arm = block(outcomes, signature);
        assert!(!arm.contains(REQUEST), "{signature}");
        assert!(!arm.contains("wants_another_frame"), "{signature}");
    }
    assert_eq!(
        outcomes.matches(REQUEST).count(),
        1,
        "only the presented-nothing arm asks"
    );
}

/// The retry cannot spin: it needs a held surface, and a frame the engine
/// refused (which would be refused again) is left alone.
#[test]
fn the_retry_needs_a_ready_surface_and_an_accepted_frame() {
    let src = code(RENDER_RS);
    let decision = block(&src, "fn wants_another_frame(");
    let arms = block(decision, "match outcome");
    assert_eq!(
        arms,
        "match outcome { \
         FrameOutcome::Redraw | FrameOutcome::Skipped => { \
         phase == SurfacePhase::SurfaceReady && !refused } \
         FrameOutcome::Rendered | FrameOutcome::SurfaceLost => false, }"
    );
}
