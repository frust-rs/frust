//! The eleven catalog sections, one module per section, mirroring the
//! reference builds' section list (foundations, buttons+forms, feedback,
//! navigation, content, overlays, motion) plus `interactions`, `appbar`,
//! `agent_chat` and `workbench` — sections with no reference-build
//! section-list precedent of their own.
//!
//! # Page-fn contract (fixed across every section)
//!
//! Each section module exposes exactly:
//!
//! ```ignore
//! pub fn page(state: &CatalogState) -> AnyView<CatalogState>;
//! ```
//!
//! - **Argument**: `state: &CatalogState` — the shared reactive handle the
//!   shell owns ([`crate::CatalogState`]). A page reads whatever it needs from
//!   it:
//!   - `state.brightness` / `state.reduce_motion` — the live theme flags (a
//!     foundations page reads them to label swatches; a motion page ties its
//!     reduced-motion note to `state.reduce_motion`).
//!   - `state.toasts` — the FIFO toast queue: a page raises a toast by
//!     appending a message **inside an event handler** (e.g. a button's
//!     `on_press`), never during `build`.
//!   - `state.nav` — the shared [`NavigatorController`](frust::NavigatorController):
//!     an overlay page pushes a dialog / command palette / bottom sheet onto
//!     the same root stack the shell mounts.
//! - **Return**: a fully type-erased [`AnyView<CatalogState>`](frust::AnyView).
//!   The shell wraps it in a [`scroll_view`](frust::scroll_view), so a page
//!   returns its content column directly (no outer scroll of its own). The
//!   two exceptions ([`owns_its_bounds`]) are [`AGENT_CHAT`], whose
//!   transcript scrolls itself (the shell also keeps it above the keyboard),
//!   and [`WORKBENCH`], a fixed shell whose panes scroll themselves; the
//!   shell hands each the bounded body.
//!
//! **Reactivity rule** (see `docs/CODE_STANDARDS.md`): a page's `build` may
//! only *read* signals (`.get()` to subscribe). Every *write* to a signal —
//! a toast append, a local demo-state flip — happens in an event handler
//! (`on_press`/`on_toggle`/…), which carries `&mut CatalogState`, never in the
//! `build` body.

pub mod agent_chat;
pub(crate) mod anchor;
pub mod appbar;
pub mod buttons_forms;
pub mod content;
pub mod feedback;
pub mod foundations;
pub mod interactions;
pub mod motion;
pub mod navigation;
pub mod overlays;
pub mod workbench;

use frust::{AnyView, any};

use crate::CatalogState;

/// The eleven section tab labels, in order. Indexed by `CatalogState::section`
/// and dispatched by [`current`].
pub const SECTION_LABELS: [&str; 11] = [
    "Foundations",
    "Buttons + Forms",
    "Feedback",
    "Navigation",
    "Content",
    "Overlays",
    "Motion",
    "Interactions",
    "AppBar",
    "Agent chat",
    "Workbench",
];

/// The Agent chat section's index: a page the shell does not wrap in a
/// scroll view (see the page-fn contract above).
pub const AGENT_CHAT: usize = 9;

/// The Workbench section's index: a page the shell does not wrap in a scroll
/// view (see the page-fn contract above).
pub const WORKBENCH: usize = 10;

/// Whether `section` lays out inside the bounded body itself instead of
/// inside the shell's scroll view (see the page-fn contract above).
pub fn owns_its_bounds(section: usize) -> bool {
    section == AGENT_CHAT || section == WORKBENCH
}

/// Dispatch to the section page for `section` (0..11), falling back to
/// foundations for any out-of-range index (defensive — the tab strip only ever
/// yields a valid index).
// erasure: keep the eleven-arm section dispatch erases each page at this one boundary
pub fn current(section: usize, state: &CatalogState) -> AnyView<CatalogState> {
    match section {
        0 => any(foundations::page(state)),
        1 => any(buttons_forms::page(state)),
        2 => any(feedback::page(state)),
        3 => any(navigation::page(state)),
        4 => any(content::page(state)),
        5 => any(overlays::page(state)),
        6 => any(motion::page(state)),
        7 => any(interactions::page(state)),
        8 => any(appbar::page(state)),
        AGENT_CHAT => any(agent_chat::page(state)),
        WORKBENCH => any(workbench::page(state)),
        _ => any(foundations::page(state)),
    }
}
