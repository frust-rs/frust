//! App-facing theme override seam: `frust::set_app_theme`/
//! `clear_app_theme`.
//!
//! # The gap this closes
//!
//! Before this module, only a *shell* could set the active [`Theme`] —
//! `RenderRoot::set_theme` (the widget path) and `provide_context` (the
//! `use_context::<Theme>()` app-code path) were both shell-owned exclusively,
//! seeded from the platform's light/dark preference (`WindowEvent::ThemeChanged`,
//! `nativeSetAppearance`, `frust_set_appearance`). An app that wanted to force
//! a specific `Theme` (e.g. the widget catalog's Material/Cupertino toggle)
//! had nowhere to hook in — the gallery example's brightness toggle
//! only touched the `provide_context` copy, which no widget reads (a
//! documented gap this module closes).
//!
//! # Layering choice
//!
//! This process-global slot lives in `frust-shell-common`, not
//! `frust-reactive` or `frust-theme`:
//!
//! - **Not `frust-theme`**: that crate is pure data + constructors
//!   with no process-global/shell-polling concept of its own — adding one
//!   would give the design-token crate a state-management responsibility it
//!   has never had, and every consumer (including non-shell contexts, if any
//!   ever exist) would inherit it.
//! - **Not `frust-reactive`**: the deep-link slot there
//!   (`frust_reactive::deep_link`) is a genuinely *reactive* source — app
//!   code subscribes to `DeepLinks::latest` via `Get`/`Track` and a write wakes
//!   the shell through the tracked-signal/`FrameWaker` machinery. A theme
//!   override is not: no widget or `Component::build` tracks it reactively:
//!   every shell already polls its *own* theme state once per frame (mirroring
//!   the existing `set_appearance` path) and pushes it through the same two
//!   non-reactive delivery calls (`RenderRoot::set_theme` + a `provide_context`
//!   re-provide) the platform-appearance path already uses. Routing it through
//!   `frust-reactive` would mean a plain `Mutex`-guarded value masquerading
//!   as a signal for no benefit, and it would hand `frust-reactive` a
//!   `frust-theme` dependency it has never needed.
//! - **`frust-shell-common`** already owns the shared, non-FFI plumbing all
//!   three shells compose (`AppTree`, `guard`, `sanitize_scale`) and is the one
//!   crate every shell already imports for exactly this kind of "poll a
//!   process-global once per frame, then push to both theme-delivery paths"
//!   logic — the [`ThemeOverrideWatcher`] here is the per-shell-instance half
//!   of that contract, [`set_app_theme`]/[`clear_app_theme`] the process-global
//!   half. This does add a `frust-theme` dependency to `frust-shell-common`
//!   (previously core+scene+text only) — a deliberate, narrow addition (see
//!   `docs/ARCHITECTURE.md`'s Layer Dependencies), not a general theme-crate
//!   dependency creeping into every layer: `frust-core`/`frust-scene` stay
//!   theme-free.
//!
//! # Thread contract
//!
//! Unlike `push_deep_link`'s UI-thread-only panic contract, this slot is a
//! plain `Mutex<OverrideSlot>` with **no thread restriction** — `set_app_theme`/
//! `clear_app_theme` may be called from any thread (documented, not enforced by
//! a panic): a `Mutex` guards every access, and each shell only *observes* the
//! slot once per frame on its own UI thread via [`ThemeOverrideWatcher::poll`],
//! so a write racing in from a background thread is simply picked up (or not)
//! on the next frame — there is no tracked-signal wake to get racy about, so
//! the stricter `push_deep_link`-style panic-off-thread contract buys nothing
//! here. This is the simpler of the two available contracts.
//!
//! # The two override modes
//!
//! The slot holds the app's theme in one of two modes, and the mode decides
//! what a live platform appearance change
//! (`WindowEvent::ThemeChanged`/`nativeSetAppearance`/`frust_set_appearance`)
//! does to it:
//!
//! - **Pinned** ([`set_app_theme`]): the override-wins-over-appearance rule. A
//!   platform change must NOT flip the active theme's brightness back — the
//!   app-forced theme wins entirely, its own `brightness` included, until
//!   [`clear_app_theme`] runs. [`theme_override_active`] reports `true`.
//! - **Following** ([`set_app_theme_following_platform`]): the app's theme
//!   (its own light and dark schemes) is installed at the platform's current
//!   brightness, and every later platform change flips its brightness in place
//!   — the same way a shell treats its seeded default. The `brightness` field
//!   of the theme passed in is ignored. [`theme_override_active`] reports
//!   `false`.
//!
//! [`effective_brightness_for_platform_change`] is the pure, shared decision
//! function every shell's appearance handler calls to implement this rule
//! identically (see its own doc for the two cases); a shell passes `true` for
//! a pinned override only. [`clear_app_theme`] ends either mode.

use std::sync::Mutex;

use frust_theme::{Brightness, Theme};

/// How an installed override treats a live platform appearance change — see
/// the module docs' two override modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverrideMode {
    /// [`set_app_theme`]: the theme's own brightness wins.
    Pinned,
    /// [`set_app_theme_following_platform`]: the platform's brightness wins.
    Following,
}

/// The process-wide override slot: the app's forced [`Theme`] and its
/// [`OverrideMode`] (`None` when no override is active) plus a generation
/// counter bumped on every [`set_app_theme`]/
/// [`set_app_theme_following_platform`]/[`clear_app_theme`] call, so a
/// [`ThemeOverrideWatcher`] can tell "changed since I last looked" apart from
/// "still the same value".
struct OverrideSlot {
    theme: Option<(Theme, OverrideMode)>,
    generation: u64,
}

static OVERRIDE: Mutex<OverrideSlot> = Mutex::new(OverrideSlot {
    theme: None,
    generation: 0,
});

/// One observed change of the override slot, as [`ThemeOverrideWatcher::poll`]
/// reports it to a shell.
#[derive(Debug, Clone, PartialEq)]
pub enum OverridePoll {
    /// [`set_app_theme`]: install this theme as-is and pin its brightness
    /// against later platform appearance changes.
    Pinned(Theme),
    /// [`set_app_theme_following_platform`]: install this theme at the
    /// platform's current brightness (its own `brightness` field is not
    /// meaningful) and keep following later platform appearance changes.
    Following(Theme),
    /// [`clear_app_theme`]: revert to the shell's platform-derived default
    /// theme.
    Cleared,
}

/// Store `theme` in `mode` and bump the generation.
fn install(theme: Theme, mode: OverrideMode) {
    let mut slot = OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
    slot.theme = Some((theme, mode));
    slot.generation += 1;
}

/// Force the app's active [`Theme`], overriding whatever the platform's own
/// light/dark preference would otherwise select — reaching BOTH delivery paths
/// (widget paint/layout via `RenderRoot::set_theme`, and `use_context::<Theme>()`
/// via `provide_context`) the next time the running shell polls
/// [`ThemeOverrideWatcher::poll`] (once per frame — see the module docs).
///
/// The override is **pinned**: the theme's own `brightness` stays in effect
/// through later platform appearance changes until [`clear_app_theme`] runs.
/// Use [`set_app_theme_following_platform`] to install a theme that keeps
/// following the platform's light/dark setting instead. Replaces any earlier
/// override, in either mode.
///
/// Callable from any thread (see the module docs' thread contract); the
/// process-wide slot is a plain `Mutex`, not a UI-thread-only primitive.
pub fn set_app_theme(theme: Theme) {
    install(theme, OverrideMode::Pinned);
}

/// Install the app's own [`Theme`] — both its light and dark schemes — and
/// keep following the platform's light/dark setting: the running shell
/// installs it at the platform's current brightness on its next poll, and
/// every later platform appearance change flips its brightness in place, as it
/// would for a seeded default (see the module docs' two override modes).
///
/// The `brightness` field of `theme` is ignored: the platform decides it.
/// Replaces any earlier override, in either mode; [`clear_app_theme`] ends it.
///
/// Callable from any thread (see the module docs' thread contract).
pub fn set_app_theme_following_platform(theme: Theme) {
    install(theme, OverrideMode::Following);
}

/// Clear a previously-set override, in either mode, returning to the
/// platform's own light/dark-derived default theme on the next poll (see
/// [`set_app_theme`]/[`set_app_theme_following_platform`]).
///
/// A no-op call (no override was ever set) still bumps the generation, so a
/// watcher that polled before any [`set_app_theme`]/[`clear_app_theme`] call
/// and one that polls after a redundant `clear_app_theme` both observe the
/// same "no override" state deterministically rather than depending on
/// whether the slot happened to already be `None`.
pub fn clear_app_theme() {
    let mut slot = OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
    slot.theme = None;
    slot.generation += 1;
}

/// Whether a **pinned** app-forced override ([`set_app_theme`]) is active
/// right now, for a shell's appearance-change handler to consult before
/// applying a platform brightness flip (see
/// [`effective_brightness_for_platform_change`]). A following override
/// ([`set_app_theme_following_platform`]) reports `false`: it takes the
/// platform's brightness like a seeded default does. Reads the slot directly —
/// unlike [`ThemeOverrideWatcher::poll`], this does not consume or depend on
/// any per-caller "last seen" state.
pub fn theme_override_active() -> bool {
    matches!(
        OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()).theme,
        Some((_, OverrideMode::Pinned))
    )
}

/// Per-shell-instance watcher over the process-wide override slot: each of the
/// shells owns one, polling it once per frame (desktop and web: before rebuild
/// in `RedrawRequested`; mobile: at the top of the frame callback) to detect a
/// [`set_app_theme`]/[`set_app_theme_following_platform`]/[`clear_app_theme`]
/// call since the last poll.
#[derive(Debug, Default)]
pub struct ThemeOverrideWatcher {
    /// The slot generation as of the last [`poll`](Self::poll) call. Starts at
    /// `0`, matching the slot's initial generation, so a shell that never
    /// observes a `set_app_theme`/`clear_app_theme` call never sees a change
    /// (no behavior change when the API is never called).
    last_generation: u64,
}

impl ThemeOverrideWatcher {
    /// A fresh watcher, matching the slot's initial (never-overridden) state.
    pub fn new() -> Self {
        Self { last_generation: 0 }
    }

    /// Poll the slot once. Returns:
    /// - `None` — no [`set_app_theme`]/[`set_app_theme_following_platform`]/
    ///   [`clear_app_theme`] call since the last poll (or since construction);
    ///   the shell does nothing.
    /// - `Some(OverridePoll::Pinned(theme))` — a new forced `theme` to push to
    ///   both delivery paths as-is, brightness pinned.
    /// - `Some(OverridePoll::Following(theme))` — a new `theme` to push at the
    ///   platform's current brightness, still following the platform.
    /// - `Some(OverridePoll::Cleared)` — the override was cleared; the shell
    ///   should revert to its platform-derived default theme.
    pub fn poll(&mut self) -> Option<OverridePoll> {
        let slot = OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
        if slot.generation == self.last_generation {
            return None;
        }
        self.last_generation = slot.generation;
        Some(match &slot.theme {
            Some((theme, OverrideMode::Pinned)) => OverridePoll::Pinned(theme.clone()),
            Some((theme, OverrideMode::Following)) => OverridePoll::Following(theme.clone()),
            None => OverridePoll::Cleared,
        })
    }
}

/// The override-wins-over-appearance rule (see the module docs), as a pure,
/// shared decision every shell's platform-appearance handler (`WindowEvent::
/// ThemeChanged`/`nativeSetAppearance`/`frust_set_appearance`) calls before
/// mutating its stored theme's brightness:
///
/// - `override_active` (an app called [`set_app_theme`] — the pinned mode —
///   and has not since called [`clear_app_theme`] or
///   [`set_app_theme_following_platform`]): the platform change is ignored entirely —
///   `current` (the override theme's own brightness) passes through unchanged.
/// - Otherwise (no override, or a following one): `platform` (the newly
///   reported platform preference) wins, the pre-override behavior.
pub fn effective_brightness_for_platform_change(
    override_active: bool,
    current: Brightness,
    platform: Brightness,
) -> Brightness {
    if override_active { current } else { platform }
}

/// Serializes every test that touches the process-wide `OVERRIDE` slot —
/// this module's own and `theme_default`'s clear-arm test — mirroring
/// `frust_reactive`'s `WAKER_TEST_LOCK` pattern for a global the crate under
/// test owns.
#[cfg(test)]
pub(crate) static OVERRIDE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    /// Take the shared slot lock, poison-tolerant.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        OVERRIDE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reset the process-wide slot to its pristine (never-overridden) state so
    /// each test starts from a known baseline regardless of execution order.
    fn reset_slot() {
        let mut slot = OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
        slot.theme = None;
        slot.generation = 0;
    }

    #[test]
    fn set_app_theme_bumps_generation_and_watcher_observes_it_once() {
        let _guard = lock();
        reset_slot();

        let mut watcher = ThemeOverrideWatcher::new();
        // No call yet: a fresh watcher sees no pending change.
        assert_eq!(watcher.poll(), None);

        let theme = Theme::neutral();
        set_app_theme(theme.clone());
        assert!(theme_override_active());

        let observed = watcher.poll();
        assert_eq!(observed, Some(OverridePoll::Pinned(theme)));
        // The same generation is not re-delivered on a second poll.
        assert_eq!(watcher.poll(), None);
    }

    #[test]
    fn clear_app_theme_delivers_cleared_and_deactivates() {
        let _guard = lock();
        reset_slot();

        let mut watcher = ThemeOverrideWatcher::new();
        set_app_theme(Theme::neutral());
        watcher.poll(); // consume the set

        clear_app_theme();
        assert!(!theme_override_active());
        assert_eq!(watcher.poll(), Some(OverridePoll::Cleared));
        assert_eq!(watcher.poll(), None);
    }

    #[test]
    fn a_following_set_is_observed_as_following_and_is_not_pinned() {
        let _guard = lock();
        reset_slot();

        let mut watcher = ThemeOverrideWatcher::new();
        let theme = Theme::neutral().with_brightness(Brightness::Dark);
        set_app_theme_following_platform(theme.clone());
        // Following mode is not a pinned override: a shell's appearance
        // handler keeps applying the platform's brightness.
        assert!(!theme_override_active());

        assert_eq!(watcher.poll(), Some(OverridePoll::Following(theme)));
        assert_eq!(watcher.poll(), None);
    }

    #[test]
    fn a_following_set_after_a_pinned_set_replaces_it() {
        let _guard = lock();
        reset_slot();

        let mut watcher = ThemeOverrideWatcher::new();
        set_app_theme(Theme::neutral().with_brightness(Brightness::Light));
        assert!(theme_override_active());
        assert!(matches!(watcher.poll(), Some(OverridePoll::Pinned(_))));

        let following = Theme::neutral().with_brightness(Brightness::Dark);
        set_app_theme_following_platform(following.clone());
        assert!(
            !theme_override_active(),
            "the following set must drop the earlier pin"
        );
        assert_eq!(watcher.poll(), Some(OverridePoll::Following(following)));

        // ...and a pinned set after it pins again.
        let pinned = Theme::neutral();
        set_app_theme(pinned.clone());
        assert!(theme_override_active());
        assert_eq!(watcher.poll(), Some(OverridePoll::Pinned(pinned)));
    }

    #[test]
    fn clearing_a_following_override_delivers_cleared() {
        let _guard = lock();
        reset_slot();

        let mut watcher = ThemeOverrideWatcher::new();
        set_app_theme_following_platform(Theme::neutral());
        watcher.poll(); // consume the set

        clear_app_theme();
        assert!(!theme_override_active());
        assert_eq!(watcher.poll(), Some(OverridePoll::Cleared));
    }

    #[test]
    fn independent_watchers_each_see_the_change_once() {
        let _guard = lock();
        reset_slot();

        let mut a = ThemeOverrideWatcher::new();
        let mut b = ThemeOverrideWatcher::new();
        let theme = Theme::neutral();
        set_app_theme(theme.clone());

        assert_eq!(a.poll(), Some(OverridePoll::Pinned(theme.clone())));
        assert_eq!(b.poll(), Some(OverridePoll::Pinned(theme)));
        assert_eq!(a.poll(), None);
        assert_eq!(b.poll(), None);
    }

    #[test]
    fn never_calling_the_api_leaves_a_fresh_watcher_silent() {
        // Acceptance criterion 2: no behavior change when the API is never
        // called. A watcher that never sees a set/clear call must never report
        // a pending change, regardless of what earlier tests left in the slot
        // (reset to the pristine state here, then only ever polled).
        let _guard = lock();
        reset_slot();

        let mut watcher = ThemeOverrideWatcher::new();
        assert_eq!(watcher.poll(), None);
        assert_eq!(watcher.poll(), None);
        assert!(!theme_override_active());
    }

    #[test]
    fn effective_brightness_respects_override_wins_rule() {
        // No override: the platform's newly reported preference wins (the
        // pre-override behavior).
        assert_eq!(
            effective_brightness_for_platform_change(false, Brightness::Light, Brightness::Dark),
            Brightness::Dark
        );
        // Override active: the platform change is ignored; the override
        // theme's own current brightness passes through unchanged.
        assert_eq!(
            effective_brightness_for_platform_change(true, Brightness::Light, Brightness::Dark),
            Brightness::Light
        );
    }
}
