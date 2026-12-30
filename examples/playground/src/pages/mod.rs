//! The playground sections listed in [`SECTION_LABELS`], one module per section: `platform_views`,
//! `camera`, `responsive`, `terminal`, `keys`, `i18n`, `video_player`,
//! `url_launcher`, `auth_session`, `database`, `graph_canvas`,
//! `scroll_control`, `drag_drop`, `tabs`, `images`, `slivers`, `desktop_services`, `shortcuts`, `network`, `glass`, `gpu_pass`, `device_memory`, `photos`, `accessibility` (the assistive-technology fixture page), and `forms` (the keyboard / back-swipe fixture page), `start_gate` (the `StartGate` splash / error / ready page), `charts` (live charts fed from a background thread), and `sheet` (a resting bottom sheet on `DetentController`, opened on a pushed route), `floats`, and `page_fade_gate` (a page fade over glass and translucent children, pushed and popped by two big buttons), and `native_library` (loads the bundled probe library and calls it), `assets` (reads the declared probe assets through `frust::assets`), and `pointer_gate` (diagonal resize cursors, a Grab / Grabbing drag area and a two-finger rotation readout), and `notifications` (local notifications: show, schedule, cancel, badge and tap events), and `shader` (a WGSL fragment shader through `shader_view`) — each one an
//! OS-facing capability (or, for `graph_canvas`/`scroll_control`/`drag_drop`/
//! `slivers`, a widget demo: `CanvasView`/`PanZoomView` for the first, a keyed
//! `ListView` bound to a `ScrollController` for the second,
//! `DragCoordinator`/`draggable`/`drag_target`/`reorderable_list` for the
//! third, one `custom_scroll_view` composing every sliver kind for the last;
//! `tabs` is the per-tab navigator and back-fallback gate) exercised end to end
//! rather than a widget gallery.
//!
//! # Page-fn contract (fixed across every section)
//!
//! Each section module exposes exactly:
//!
//! ```ignore
//! pub fn page(state: &PlaygroundState) -> impl View<PlaygroundState>;
//! ```
//!
//! - **Argument**: `state: &PlaygroundState` — the shared reactive handle the
//!   shell owns ([`crate::PlaygroundState`]). A page reads whatever it needs
//!   from it:
//!   - `state.brightness` / `state.reduce_motion` — the live theme flags.
//!   - `state.toasts` — the FIFO toast queue: a page raises a toast by
//!     appending a message **inside an event handler** (e.g. a button's
//!     `on_press`), never during `build`.
//!   - `state.nav` — the shared [`NavigatorController`](frust::NavigatorController):
//!     an overlay page pushes a dialog / sheet onto the same root stack the
//!     shell mounts.
//! - **Return**: an `impl View<PlaygroundState>`; the shell erases it once, at
//!   [`current`]. The shell wraps it in a
//!   [`scroll_view`](frust::scroll_view), so a page returns its content column
//!   directly (no outer scroll of its own).
//!
//! **Reactivity rule** (see `docs/CODE_STANDARDS.md`): a page's `build` may
//! only *read* signals (`.get()` to subscribe). Every *write* to a signal —
//! a toast append, a local demo-state flip — happens in an event handler
//! (`on_press`/`on_toggle`/…), which carries `&mut PlaygroundState`, never in
//! the `build` body.

pub mod accessibility;
pub mod assets;
pub mod auth_session;
pub mod camera;
pub mod charts;
pub mod database;
pub mod desktop_services;
pub mod device_memory;
pub mod drag_drop;
pub mod floats;
pub mod forms;
pub mod glass;
pub mod gpu_pass;
pub mod graph_canvas;
pub mod i18n;
pub mod images;
mod images_server;
pub mod key_capture;
pub mod keys;
pub mod native_library;
pub mod network;
pub mod notifications;
pub mod page_fade_gate;
pub mod photos;
pub mod platform_views;
pub mod pointer_gate;
pub mod responsive;
pub mod scroll_control;
pub mod shader;
pub mod sheet;
pub mod shortcuts;
pub mod slivers;
pub mod start_gate;
pub mod tabs;
pub mod terminal;
pub mod url_launcher;
pub mod video_player;

use frust::{AnyView, any};

use crate::PlaygroundState;

/// The section labels, in order. Indexed by `PlaygroundState::section`
/// and dispatched by [`current`].
///
/// Kept short on purpose: at phone width the shell's narrow-width bottom nav
/// bar (`crate::bottom_nav_bar`) shows only the first [`PRIMARY_NAV_COUNT`]
/// of these plus a trailing "More" destination (see that function's own
/// doc), and the wide-width side rail (`crate::side_rail`) shows every one of
/// them in a single column — either way a label that wraps to two lines
/// overflows its row's declared height. Every *visible-at-phone-width* label
/// is verified (see `tests/smoke.rs`'s
/// `full_shell_nav_labels_fit_single_line_at_phone_width`) to shape on a
/// single line at that width. A page wanting a longer heading for itself
/// (e.g. `platform_views`'s own on-page title) uses its own string literal
/// rather than this array — see `pages/platform_views.rs`.
pub const SECTION_LABELS: [&str; 35] = [
    "Platform",
    "Camera",
    "Layout",
    "Terminal",
    "Keys",
    "i18n",
    "Video",
    "URL",
    "Auth",
    "DB",
    "Graph",
    "Scroll",
    "Drag",
    "Tabs",
    "Images",
    "Slivers",
    "Desktop",
    "Shortcuts",
    "Network",
    "Glass",
    "GPU pass",
    "Memory",
    "Photos",
    "A11y",
    "Forms",
    "Gate",
    "Charts",
    "Sheet",
    "Floats",
    "Fade",
    "Pointer",
    "NativeLib",
    "Assets",
    "Notifications",
    "Shader",
];

/// How many of [`SECTION_LABELS`], in order, count as "primary" — shown
/// directly in the narrow-width bottom nav bar (`crate::bottom_nav_bar`)
/// alongside a trailing "More" destination that opens the rest. Five matches
/// the M3 navigation-bar convention of showing at most five destinations
/// directly; every section beyond this cutoff is still reachable (through
/// "More" at phone width, or directly in the side rail at desktop width —
/// see `crate::side_rail`), so growing [`SECTION_LABELS`] never drops a
/// section off the shell, only off the bar's own direct row.
pub const PRIMARY_NAV_COUNT: usize = 5;

/// Dispatch to the section page for `section` (0..SECTION_LABELS.len()), falling back to
/// platform views for any out-of-range index (defensive — the navigation bar
/// and side rail only ever yield a valid index).
// erasure: keep the per-section dispatch erases each page at this one boundary
pub fn current(section: usize, state: &PlaygroundState) -> AnyView<PlaygroundState> {
    match section {
        0 => any(platform_views::page(state)),
        1 => any(camera::page(state)),
        2 => any(responsive::page(state)),
        3 => any(terminal::page(state)),
        4 => any(keys::page(state)),
        5 => any(i18n::page(state)),
        6 => any(video_player::page(state)),
        7 => any(url_launcher::page(state)),
        8 => any(auth_session::page(state)),
        9 => any(database::page(state)),
        10 => any(graph_canvas::page(state)),
        11 => any(scroll_control::page(state)),
        12 => any(drag_drop::page(state)),
        13 => any(tabs::page(state)),
        14 => any(images::page(state)),
        15 => any(slivers::page(state)),
        16 => any(desktop_services::page(state)),
        17 => any(shortcuts::page(state)),
        18 => any(network::page(state)),
        19 => any(glass::page(state)),
        20 => any(frust::component(gpu_pass::GpuPassPage)),
        21 => any(device_memory::page(state)),
        22 => any(photos::page(state)),
        23 => any(accessibility::page(state)),
        24 => any(forms::page(state)),
        25 => any(start_gate::page(state)),
        26 => any(frust::component(charts::ChartsPage {
            nav: state.nav.clone(),
        })),
        27 => any(sheet::page(state)),
        28 => any(floats::page(state)),
        29 => any(page_fade_gate::page(state)),
        30 => any(pointer_gate::page(state)),
        31 => any(native_library::page(state)),
        32 => any(assets::page(state)),
        33 => any(notifications::page(state)),
        34 => any(frust::component(shader::ShaderPage)),
        _ => any(platform_views::page(state)),
    }
}

/// Resolve a section index from its label via `frustplay://section/<label>`
/// deep links. Matches case-insensitively against SECTION_LABELS (e.g. "db"/
/// "DB" resolve to index 9, the database section; "keys"/"Keys" resolve to
/// index 4, the on-screen-keyboard/IME section).
///
/// Returns `Some(index)` for a recognized label, or `None` for an unknown one.
pub fn section_index_for(label: &str) -> Option<usize> {
    SECTION_LABELS
        .iter()
        .position(|&s| s.eq_ignore_ascii_case(label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_section_index_for() {
        // Test each label in its exact case
        for (expected_idx, label) in SECTION_LABELS.iter().enumerate() {
            assert_eq!(
                section_index_for(label),
                Some(expected_idx),
                "label {} at index {}",
                label,
                expected_idx
            );
        }

        // Test case-insensitive matching
        assert_eq!(section_index_for("db"), Some(9), "lowercase 'db'");
        assert_eq!(section_index_for("DB"), Some(9), "uppercase 'DB'");
        assert_eq!(
            section_index_for("platform"),
            Some(0),
            "lowercase 'platform'"
        );
        assert_eq!(
            section_index_for("PLATFORM"),
            Some(0),
            "uppercase 'PLATFORM'"
        );
        assert_eq!(section_index_for("camera"), Some(1), "lowercase 'camera'");
        assert_eq!(section_index_for("charts"), Some(26), "lowercase 'charts'");
        assert_eq!(section_index_for("Charts"), Some(26), "exact case 'Charts'");
        assert_eq!(section_index_for("sheet"), Some(27), "sheet stays at 27");
        assert_eq!(section_index_for("floats"), Some(28), "appended last");

        // Test unknown label
        assert_eq!(section_index_for("unknown"), None, "unknown label");
        assert_eq!(section_index_for(""), None, "empty string");
    }

    #[test]
    fn native_library_label_stays_at_its_index() {
        assert_eq!(section_index_for("NativeLib"), Some(31));
        assert_eq!(SECTION_LABELS[31], "NativeLib");
    }

    #[test]
    fn assets_label_stays_at_its_index() {
        assert_eq!(section_index_for("Assets"), Some(32));
        assert_eq!(SECTION_LABELS[32], "Assets");
    }

    #[test]
    fn notifications_label_stays_at_its_index() {
        assert_eq!(section_index_for("Notifications"), Some(33));
        assert_eq!(SECTION_LABELS[33], "Notifications");
    }

    #[test]
    fn shader_label_resolves_to_the_last_section() {
        assert_eq!(
            section_index_for("Shader"),
            Some(SECTION_LABELS.len() - 1),
            "Shader is the last section"
        );
    }

    /// A label with whitespace or a URL delimiter cannot be carried in a
    /// `frustplay://section/<label>` link (the router compares the raw
    /// segment). `"GPU pass"` predates this rule and is the one exception;
    /// do not add another.
    #[test]
    fn every_label_can_be_deep_linked() {
        for label in SECTION_LABELS {
            if label == "GPU pass" {
                continue;
            }
            assert!(!label.is_empty(), "empty label");
            assert!(
                !label.contains(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '%')),
                "label {label:?} cannot be carried in a frustplay://section/ deep link"
            );
        }
    }
}
