//! Design-system-facing default-theme seed seam:
//! `set_default_theme`/`default_theme`.
//!
//! # The gap this closes
//!
//! Every shell seeds itself with a built-in fallback theme
//! (`Theme::neutral()`) that a design-system plugin has no way to
//! replace — the plugin can only reach for [`crate::theme_override::set_app_theme`],
//! but that seam **forces** the active theme end-to-end, pinning it against a
//! live platform appearance change until `clear_app_theme` runs (see
//! [`crate::theme_override::effective_brightness_for_platform_change`]). A
//! Glyph-themed app installed that way would silently stop honouring system
//! dark mode — wrong for a design system that only wants to supply the app's
//! *starting point*, not commandeer its appearance forever. (An *app* that
//! wants its own theme and the platform's light/dark setting at once has
//! [`crate::theme_override::set_app_theme_following_platform`].) This module is
//! the narrower seam that closes that gap: it supplies the **base** theme a
//! shell seeds itself with in place of its own built-in fallback, while
//! leaving brightness free to keep following the platform.
//!
//! # Precedence
//!
//! A shell resolves the active theme in this order, highest wins:
//!
//! 1. [`crate::theme_override::set_app_theme`] or
//!    [`crate::theme_override::set_app_theme_following_platform`] — an
//!    app-forced override, if one is active. Brightness is pinned in the first
//!    mode and follows the platform in the second; see that module's two
//!    override modes.
//! 2. [`set_default_theme`] — the design-system-supplied base, if one was
//!    seeded. Brightness is **not** pinned: the shell's base theme object
//!    re-derives light/dark from the platform's own appearance against this
//!    same base (why [`default_theme`] is a non-destructive read — see
//!    below).
//! 3. The shell's own built-in fallback (`Theme::neutral()`), when neither of
//!    the above was ever set. A design system is installed, never assumed.
//!
//! # Layering choice
//!
//! This process-global slot lives in `frust-shell-common`, mirroring
//! [`crate::theme_override`]'s slot shape (see that module's doc comment for
//! the fuller layering rationale, which applies here unchanged):
//! `frust-shell-common` already owns the shared, non-FFI "poll a
//! process-global once per frame" plumbing every shell composes around, and
//! already depends on `frust-theme` for the [`Theme`] type this slot holds.
//!
//! # Thread contract
//!
//! Like `theme_override` and `font_registry`, this is a plain `Mutex`-guarded
//! slot with **no thread restriction** — [`set_default_theme`] may be called
//! from any thread (documented, not enforced by a panic): a `Mutex` guards
//! every access, and a shell only *reads* the slot at construction time and
//! when `clear_app_theme` is called (to revert to the base seeded here), so a
//! write racing in from a background thread is simply picked up (or not) on
//! the next such read.
//!
//! # Non-destructive read
//!
//! Unlike [`crate::font_registry`]'s drain-on-poll shape,
//! [`default_theme`] does **not** consume the slot: a shell needs the same
//! seeded base again every time it re-seeds itself (when `clear_app_theme` is
//! called to revert from an app override), not just once at construction. Two
//! consecutive calls to [`default_theme`] with no intervening
//! [`set_default_theme`] call return the same value.
//!
//! # Timing
//!
//! Intended to be called before a shell's first frame — typically from a
//! design-system plugin's `install()`, which runs during app construction.
//! A call *after* the first frame changes nothing live on its own: the shell
//! reads this slot only at construction and when an override is cleared. It
//! takes effect when `clear_app_theme()` is called after it — the clear
//! re-seeds from the newest default (the last `set_default_theme` wins) at the
//! platform's current brightness, and the shell follows the platform's
//! light/dark setting from then on. So a runtime re-theme is
//! `set_default_theme(theme)` followed by `clear_app_theme()`; the clear needs
//! no override to have been set.

use std::sync::Mutex;

use frust_theme::Theme;

/// The process-wide default-theme slot: the design-system-supplied base
/// [`Theme`] (`None` when no default has ever been seeded) plus a generation
/// counter bumped on every [`set_default_theme`] call — mirrors
/// [`crate::theme_override`]'s `OverrideSlot` shape.
struct DefaultSlot {
    theme: Option<Theme>,
    #[allow(dead_code)]
    generation: u64,
}

static DEFAULT: Mutex<DefaultSlot> = Mutex::new(DefaultSlot {
    theme: None,
    generation: 0,
});

/// Supply the base theme a shell seeds itself with, in place of its built-in
/// fallback. Call before the first frame — typically from a design-system
/// plugin's `install()`.
///
/// Unlike [`crate::theme_override::set_app_theme`], this does NOT pin
/// brightness: the shell's retained theme object continues to re-derive
/// light/dark from the platform's appearance against this same base (see the
/// module docs' Precedence section). A late call (after the first frame)
/// changes nothing live on its own; it takes effect when `clear_app_theme` is
/// called after it, which re-seeds from this newest default at the platform's
/// current brightness and keeps following the platform afterwards (see the
/// module docs' Timing section). Until then, any active override dominates.
///
/// Callable from any thread (see the module docs' thread contract); the
/// process-wide slot is a plain `Mutex`, not a UI-thread-only primitive.
pub fn set_default_theme(theme: Theme) {
    let mut slot = DEFAULT.lock().unwrap_or_else(|e| e.into_inner());
    slot.theme = Some(theme);
    slot.generation += 1;
}

/// Read the seeded default, if any (`None` when [`set_default_theme`] has
/// never been called). **Non-destructive** — a shell may need it again when
/// reverting an app override via `clear_app_theme`, to re-seed the base (see
/// the module docs' Non-destructive read section); unlike
/// [`crate::font_registry::FontRegistryWatcher::poll`], repeated calls with
/// no intervening [`set_default_theme`] all return the same value rather than
/// draining the slot.
pub fn default_theme() -> Option<Theme> {
    DEFAULT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .theme
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust_theme::Brightness;
    use std::sync::Mutex as StdMutex;

    // Serializes every test in this module against the shared process-wide
    // `DEFAULT` static — mirrors `theme_override`'s `TEST_LOCK` pattern for a
    // global the crate under test owns.
    static TEST_LOCK: StdMutex<()> = StdMutex::new(());

    /// Reset the process-wide slot to its pristine (never-seeded) state so
    /// each test starts from a known baseline regardless of execution order.
    fn reset_slot() {
        let mut slot = DEFAULT.lock().unwrap_or_else(|e| e.into_inner());
        slot.theme = None;
        slot.generation = 0;
    }

    #[test]
    fn default_theme_is_none_before_any_set() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_slot();

        assert_eq!(default_theme(), None);
    }

    #[test]
    fn default_theme_read_is_non_destructive() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_slot();

        // A design-language-free baseline on purpose: a design system's own
        // baseline lives in that design system's crate, which THIS crate does
        // not depend on. Nothing below is design-system-specific — the slot
        // stores whatever `Theme` it is handed.
        let theme = Theme::neutral();
        set_default_theme(theme.clone());

        // Two (in fact three) consecutive reads all return the same value —
        // no drain-on-read behavior like `font_registry`'s watcher.
        assert_eq!(default_theme(), Some(theme.clone()));
        assert_eq!(default_theme(), Some(theme.clone()));
        assert_eq!(default_theme(), Some(theme));
    }

    #[test]
    fn set_default_theme_replaces_a_previous_default() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_slot();

        set_default_theme(Theme::neutral());
        assert_eq!(default_theme(), Some(Theme::neutral()));

        // The second seed must be *visibly* different from the first, or the
        // read-back below would pass even if the replace were a no-op. The
        // cheapest visible edit over the same baseline: flip its brightness.
        let replacement = Theme::neutral().with_brightness(Brightness::Dark);
        assert_ne!(
            replacement,
            Theme::neutral(),
            "the replacement must differ from the first seed for this test to be able to fail"
        );
        set_default_theme(replacement.clone());
        assert_eq!(default_theme(), Some(replacement));
    }

    #[test]
    fn set_default_theme_from_a_spawned_thread_is_observed() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_slot();

        // Design-system-independent baseline — see the note in
        // `default_theme_read_is_non_destructive`.
        let theme = Theme::neutral();
        let handle = std::thread::spawn({
            let theme = theme.clone();
            move || set_default_theme(theme)
        });
        handle.join().expect("spawned thread must not panic");

        assert_eq!(default_theme(), Some(theme));
    }

    #[test]
    fn a_clear_after_two_default_seeds_reverts_to_the_newest() {
        // The runtime re-theme path: `set_default_theme(a)`, then
        // `set_default_theme(b)`, then `clear_app_theme()`. A shell's cleared
        // arm reads the `default_theme` supplier only after its watcher reports
        // `OverridePoll::Cleared`, so this walks that same shell-independent
        // path: the watcher reports the clear, and the supplier answers `b`.
        // The shell-side composition (`reverted_theme` at the platform's
        // brightness) lives in each shell; the desktop shell's ladder tests
        // cover it on the host.
        use crate::theme_override::{
            OVERRIDE_TEST_LOCK, OverridePoll, ThemeOverrideWatcher, clear_app_theme,
        };
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _override_guard = OVERRIDE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_slot();

        let a = Theme::neutral();
        let b = Theme::neutral().with_brightness(Brightness::Dark);
        assert_ne!(
            a, b,
            "the two seeds must differ for this test to be able to fail"
        );

        let mut watcher = ThemeOverrideWatcher::new();
        // Catch the watcher up with whatever generation earlier tests left.
        let _ = watcher.poll();

        set_default_theme(a);
        set_default_theme(b.clone());
        // Neither seed is an override: nothing for a shell to act on yet.
        assert_eq!(watcher.poll(), None);

        clear_app_theme();
        assert_eq!(watcher.poll(), Some(OverridePoll::Cleared));
        assert_eq!(default_theme(), Some(b));
    }
}
