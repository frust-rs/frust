//! Motion module: declarative single-child animation wrappers built over
//! `frust-core`'s `anim` vocabulary
//! ([`frust_core::AnimationController`]/[`frust_core::Curve`]/
//! [`frust_core::Tween`]/[`frust_core::Spring`]) and the paint-only
//! `push_layer`/`push_transform` compositing primitives
//! ([`frust_core::PaintScene`]).
//!
//! # Module map
//!
//! Every motion module is pre-declared here so each module's code lives in
//! its own file and never spills into this module list (mirrors
//! `nav/mod.rs`'s module-map precedent):
//!
//! * [`animated`] — [`AnimatedOpacity`]/[`AnimatedScale`]: declarative
//!   single-child implicit-animation wrappers. A target-value change
//!   retargets smoothly (no jump), timed from the theme's
//!   [`frust_theme::MotionScheme`] by default, or an explicit
//!   [`crate::Timing`] override.
//! * [`animated_size`](mod@animated_size) — [`AnimatedSize`]: a box that
//!   animates its own width and/or height, its child kept mounted and laid
//!   out tight to the interpolated extent.
//! * [`card_switcher`] — [`CardSwitcherView`], an app-switcher stage: the live
//!   page shrinks into a rounded card over a scrim, with peer cards and slots.
//! * [`detent`] — [`Detents`], snap-point math for draggable sheets and
//!   drawers, and [`DetentController`], a headless drag-and-settle driver.
//! * [`switcher`] — [`switcher::PatternSwitcher`], a cross-fading
//!   child-switch wrapper (Flutter's `AnimatedSwitcher`).
//! * [`patterns`] — higher-level motion patterns (e.g. staggered reveals)
//!   composed over [`animated`]/[`switcher`].
//! * [`presence`](mod@presence) — [`Presence`], a kept-mounted enter/exit
//!   driver, and [`presence()`](fn@presence), the owner-controlled view that
//!   fades a child in and out and reports `on_exited` once an exit settles.
//!
//! # Wholesale facade re-export
//!
//! Unlike the baseline widgets' flat per-type re-export lists, the
//! `frust` facade re-exports this module **wholesale**
//! (`pub use frust_widgets::motion;`), mirroring the existing
//! `pub use frust_widgets::icons;` precedent — the only other wholesale
//! module re-export in the facade today. This lets any future addition to
//! this module ride along under `frust::motion::*` with no further facade
//! edits required.

pub mod animated;
pub mod animated_size;
pub mod card_switcher;
pub mod detent;
pub mod patterns;
pub mod presence;
pub mod switcher;

pub use animated::{
    AnimatedOpacity, AnimatedOpacityView, AnimatedOpacityWidget, AnimatedScale, AnimatedScaleView,
    AnimatedScaleWidget, animated_opacity, animated_scale,
};
pub use animated_size::{AnimatedSize, AnimatedSizeView, AnimatedSizeWidget, animated_size};
pub use card_switcher::{
    CardSwitcher, CardSwitcherView, CardSwitcherWidget, PeerCard, card_switcher, peer_card,
};
pub use detent::{
    DetentController, DetentRelease, DetentRules, DetentTarget, Detents, DismissPolicy, Floor,
    Overdrag, ReleaseTargeting,
};
pub use presence::{
    Presence, PresencePhase, PresenceSample, PresenceView, PresenceWidget, presence,
};
