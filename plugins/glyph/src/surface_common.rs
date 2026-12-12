//! Private helpers shared by the popover, menu and dialog surfaces: the
//! reduced-motion check, the `(enter, exit)` timing resolution and the
//! cleared IME surface. Each surface keeps its own fallback constants and
//! passes them in, so every surface's timings stay exactly its own.

use std::time::Duration;

use frust::authoring::{EditingState, ImeState, KeyboardType};
use frust::{Curve, Theme, Timing};

/// Which `theme.motion.durations` token a timing reads.
#[derive(Clone, Copy)]
pub(crate) enum DurationToken {
    Base,
    Fast,
    Instant,
}

/// A theme-less fallback: the duration and easing curve used when no theme is
/// threaded.
#[derive(Clone, Copy)]
pub(crate) struct TimingFallback {
    pub(crate) duration: Duration,
    pub(crate) curve: Curve,
}

/// Whether the theme asks for reduced motion (no theme: no).
pub(crate) fn reduce_motion(theme: Option<&Theme>) -> bool {
    theme.map(|t| t.motion.reduce_motion).unwrap_or(false)
}

/// The `(enter, exit)` [`Timing`]s for the current `reduce_motion` state: the
/// authored durations (read from the named tokens) with the theme's spatial
/// and exit easings, the fallbacks without a theme, or both collapsed to a
/// linear crossfade of `reduce_motion_duration`.
pub(crate) fn resolve_timings(
    theme: Option<&Theme>,
    reduce_motion_duration: Duration,
    enter_token: DurationToken,
    exit_token: DurationToken,
    enter_fallback: TimingFallback,
    exit_fallback: TimingFallback,
) -> (Timing, Timing) {
    if reduce_motion(theme) {
        let t = Timing::Duration(reduce_motion_duration, Curve::Linear);
        return (t, t);
    }
    match theme {
        Some(t) => {
            let ms = |token: DurationToken| {
                let d = &t.motion.durations;
                let v = match token {
                    DurationToken::Base => d.base,
                    DurationToken::Fast => d.fast,
                    DurationToken::Instant => d.instant,
                };
                Duration::from_secs_f64(v / 1000.0)
            };
            (
                Timing::Duration(ms(enter_token), t.motion.easing.spatial),
                Timing::Duration(ms(exit_token), t.motion.easing.exit),
            )
        }
        None => (
            Timing::Duration(enter_fallback.duration, enter_fallback.curve),
            Timing::Duration(exit_fallback.duration, exit_fallback.curve),
        ),
    }
}

/// An inactive IME surface: publishing it ends the live focus session.
///
/// `active: false` makes this a session release rather than a surface
/// refresh; the remaining fields are the empty, no-selection form, spelled out
/// so the value is a valid, self-describing `ImeState`.
pub(crate) fn cleared_ime_state() -> ImeState {
    ImeState {
        active: false,
        editing: EditingState {
            text: String::new(),
            selection_base: -1,
            selection_extent: -1,
            composing_base: -1,
            composing_extent: -1,
        },
        caret: None,
        content_type: Default::default(),
        suppress_soft_keyboard: false,
        keyboard_type: KeyboardType::Text,
        alt_is_meta: false,
    }
}
