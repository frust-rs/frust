//! Snap-point detents for sheets and drawers: [`Detents`], the pure target
//! math, and [`DetentController`], a headless drag-and-spring driver.
//!
//! Progress runs `0.0` (closed) to `1.0` (open). A point in `0.0..=1.0` is a
//! fraction of the panel's extent along its slide axis, above `1.0` logical px.
//! `close_sign` is `+1.0` when the panel closes toward growing coordinates
//! (bottom/right), else `-1.0`. For finite input the math is exactly the
//! `frust-shadcn`/`frust-material` overlay modals'; nothing here panics or
//! returns `NaN`. Unrelated to the native-widgets `Detent` host-sheet type.

use std::cmp::Ordering;
use std::time::Duration;

use frust_core::{AnimationController, FrameTime, SpringDesc, request_semantics_refresh};

use crate::scroll::OVERSCROLL_RESISTANCE;

/// Progress at or below which a panel counts as closed.
pub const PROGRESS_EPSILON: f64 = 1e-4;

/// Release speed (px/s along the axis) from which a release takes the next
/// detent in its direction of travel instead of the nearest.
///
/// **Community-approximate**: no design system publishes one; 400 px/s is a
/// deliberate flick, both catalog overlay modals' value.
pub const DEFAULT_FLING_VELOCITY: f64 = 400.0;

/// Seconds a projected release extrapolates the fling velocity over:
/// `-1 / ln(0.135)`, the distance a scroll fling travels per unit of initial
/// velocity under the scroll friction curve.
///
/// **Community-approximate**: the scroll friction curve is itself a community
/// approximation of the platform fling, so a release lands where a scroll
/// view released at the same speed would have coasted to.
pub const DEFAULT_FLING_PROJECTION: f64 = 0.499_38;

/// Where the lowest bound of a drag and the lowest resting target sit.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Floor {
    /// Closed (`0.0`) is a bound and a resting target.
    #[default]
    Closed,
    /// The lowest authored detent is the bound; closed is not a target.
    LowestDetent,
}

/// What a drag past the bounding detents does.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overdrag {
    /// Hold at the bound.
    #[default]
    Clamp,
    /// Show the pull past the bound at half its raw travel.
    RubberBand,
}

/// How a release picks its target.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ReleaseTargeting {
    /// A fling takes the next detent in its direction of travel.
    #[default]
    Adjacent,
    /// A fling takes the detent nearest where its velocity carries the panel
    /// over `seconds`, never one behind its direction of travel.
    Projected {
        /// How long the release velocity is extrapolated.
        seconds: f64,
    },
}

impl ReleaseTargeting {
    /// [`Projected`](Self::Projected) over [`DEFAULT_FLING_PROJECTION`].
    pub fn projected() -> Self {
        ReleaseTargeting::Projected {
            seconds: DEFAULT_FLING_PROJECTION,
        }
    }
}

/// Opt-in drag and release policies for the `_with` methods of [`Detents`].
/// The default reproduces the plain methods exactly.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DetentRules {
    /// The lowest bound and resting target.
    pub floor: Floor,
    /// What a drag past the bounds does.
    pub overdrag: Overdrag,
    /// How a release picks its target.
    pub targeting: ReleaseTargeting,
}

impl DetentRules {
    /// The default rules: closed floor, clamped drag, adjacent targeting.
    pub fn new() -> Self {
        Self::default()
    }

    /// These rules with `floor`.
    pub fn with_floor(mut self, floor: Floor) -> Self {
        self.floor = floor;
        self
    }

    /// These rules with `overdrag`.
    pub fn with_overdrag(mut self, overdrag: Overdrag) -> Self {
        self.overdrag = overdrag;
        self
    }

    /// These rules with `targeting`.
    pub fn with_targeting(mut self, targeting: ReleaseTargeting) -> Self {
        self.targeting = targeting;
        self
    }
}

/// What a resolved release does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DetentRelease {
    /// Landed closed on a dismissable panel: the caller runs its own exit.
    Dismiss,
    /// Rest at this progress.
    SnapTo(f64),
}

/// How a closed landing resolves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DismissPolicy {
    /// A closed landing dismisses.
    Dismissable,
    /// A closed landing springs back to [`Detents::open_progress`].
    SpringBack,
}

/// A panel's authored snap points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detents {
    points: Vec<f64>,
}

impl Detents {
    /// Detents from `points`, dropping any NaN or infinite one.
    pub fn new(points: &[f64]) -> Self {
        Detents {
            points: points.iter().copied().filter(|p| p.is_finite()).collect(),
        }
    }

    /// The kept points, in authored order.
    pub fn points(&self) -> &[f64] {
        &self.points
    }

    /// `point` in progress space: clamped into `0.0..=1.0`, px over `extent`
    /// above `1.0` (`1.0` while `extent` is not positive). A would-be `NaN` is
    /// `0.0`, the closed target every set already holds.
    pub fn normalize(point: f64, extent: f64) -> f64 {
        let progress = if point <= 1.0 {
            point.clamp(0.0, 1.0)
        } else if extent > 0.0 {
            (point / extent).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if progress.is_nan() { 0.0 } else { progress }
    }

    /// The resting points, ascending: `0.0` plus every point normalized, or
    /// `{0.0, 1.0}` with none (so "nearest" is the past-the-midpoint commit).
    pub fn targets(&self, extent: f64) -> Vec<f64> {
        let mut targets: Vec<f64> = std::iter::once(0.0)
            .chain(self.points.iter().map(|p| Self::normalize(*p, extent)))
            .collect();
        if targets.len() == 1 {
            targets.push(1.0);
        }
        targets.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
        targets
    }

    /// The furthest target: the last of [`targets`](Self::targets), computed
    /// without building the list.
    fn furthest(&self, extent: f64) -> f64 {
        if self.points.is_empty() {
            return 1.0;
        }
        self.points
            .iter()
            .map(|p| Self::normalize(*p, extent))
            .fold(0.0, f64::max)
    }

    /// Where an open panel rests: the first point normalized, or `1.0` with
    /// none or when that is at most [`PROGRESS_EPSILON`].
    pub fn open_progress(&self, extent: f64) -> f64 {
        self.points
            .first()
            .map(|p| Self::normalize(*p, extent))
            .filter(|p| *p > PROGRESS_EPSILON)
            .unwrap_or(1.0)
    }

    /// Progress after `delta_px` of travel from a drag begun at `from`, bounded
    /// to `0.0..=` the furthest target; `None` while `extent` is not positive.
    /// Bounded by `max`/`min`, not `clamp`, so a NaN input lands on `0.0`.
    pub fn drag_to(&self, from: f64, delta_px: f64, close_sign: f64, extent: f64) -> Option<f64> {
        if extent.is_nan() || extent <= 0.0 {
            return None;
        }
        let open = self.furthest(extent);
        let target = from - close_sign * delta_px / extent;
        Some(target.max(0.0).min(open))
    }

    /// The target a release settles to: the nearest (a tie takes the lower), or
    /// from `|velocity| >= fling_velocity` the next one in the direction of
    /// travel. Always one of [`targets`](Self::targets): a NaN `progress` takes
    /// the lowest; a zero or NaN `velocity` and a NaN `fling_velocity` never
    /// fling.
    pub fn release_target(
        &self,
        progress: f64,
        velocity: f64,
        close_sign: f64,
        extent: f64,
        fling_velocity: f64,
    ) -> f64 {
        let targets = self.targets(extent);
        if velocity != 0.0 && velocity.abs() >= fling_velocity {
            let opening = velocity * close_sign < 0.0;
            let next = if opening {
                targets.iter().copied().find(|t| *t > progress)
            } else {
                targets.iter().rev().copied().find(|t| *t < progress)
            };
            if let Some(next) = next {
                return next;
            }
        }
        targets
            .iter()
            .copied()
            .min_by(|a, b| {
                (a - progress)
                    .abs()
                    .partial_cmp(&(b - progress).abs())
                    .unwrap_or(Ordering::Equal)
            })
            .unwrap_or(0.0)
    }

    /// Resolve a release `target`: at most [`PROGRESS_EPSILON`] is a closed
    /// landing (dismiss, or snap to [`open_progress`](Self::open_progress) per
    /// `policy`); a non-finite one snaps to `open_progress`.
    pub fn settle(&self, target: f64, policy: DismissPolicy, extent: f64) -> DetentRelease {
        if !target.is_finite() {
            return DetentRelease::SnapTo(self.open_progress(extent));
        }
        if target > PROGRESS_EPSILON {
            return DetentRelease::SnapTo(target);
        }
        match policy {
            DismissPolicy::Dismissable => DetentRelease::Dismiss,
            DismissPolicy::SpringBack => DetentRelease::SnapTo(self.open_progress(extent)),
        }
    }

    /// The lowest resting point above [`PROGRESS_EPSILON`]: the smallest
    /// normalized point, or `1.0` when there is none.
    pub fn lowest(&self, extent: f64) -> f64 {
        self.points
            .iter()
            .map(|p| Self::normalize(*p, extent))
            .filter(|p| *p > PROGRESS_EPSILON)
            .fold(1.0, f64::min)
    }

    /// The drag bounds `(lo, hi)` under `floor`; always finite, `lo <= hi`.
    pub fn bounds(&self, extent: f64, floor: Floor) -> (f64, f64) {
        let lo = match floor {
            Floor::Closed => 0.0,
            Floor::LowestDetent => self.lowest(extent),
        };
        (lo, self.furthest(extent).max(lo))
    }

    /// The resting points under `floor`: [`targets`](Self::targets) for
    /// [`Floor::Closed`], else those at or above the lowest detent.
    pub fn resting_targets(&self, extent: f64, floor: Floor) -> Vec<f64> {
        let targets = self.targets(extent);
        match floor {
            Floor::Closed => targets,
            Floor::LowestDetent => {
                let lo = self.lowest(extent);
                let kept: Vec<f64> = targets.into_iter().filter(|t| *t >= lo).collect();
                if kept.is_empty() { vec![lo] } else { kept }
            }
        }
    }

    /// [`drag_to`](Self::drag_to) under `rules`: bounded by
    /// [`bounds`](Self::bounds), with [`Overdrag::RubberBand`] showing a pull
    /// past a bound at [`OVERSCROLL_RESISTANCE`]. `from` is the unresisted
    /// drag origin; `None` while `extent` is not positive. A NaN lands on the
    /// lower bound.
    pub fn drag_to_with(
        &self,
        from: f64,
        delta_px: f64,
        close_sign: f64,
        extent: f64,
        rules: DetentRules,
    ) -> Option<f64> {
        if extent.is_nan() || extent <= 0.0 {
            return None;
        }
        let (lo, hi) = self.bounds(extent, rules.floor);
        let raw = from - close_sign * delta_px / extent;
        Some(resist(raw, lo, hi, rules))
    }

    /// The unresisted drag origin that [`drag_to_with`](Self::drag_to_with)
    /// shows as `shown` after no travel: the inverse of its resistance.
    pub(crate) fn drag_origin_for(&self, shown: f64, extent: f64, rules: DetentRules) -> f64 {
        let (lo, hi) = self.bounds(extent, rules.floor);
        if rules.overdrag == Overdrag::RubberBand {
            if shown > hi {
                return hi + (shown - hi) / OVERSCROLL_RESISTANCE;
            }
            if shown < lo && rules.floor == Floor::LowestDetent {
                return lo - (lo - shown) / OVERSCROLL_RESISTANCE;
            }
        }
        shown.max(lo).min(hi)
    }

    /// [`release_target`](Self::release_target) under `rules`, always one of
    /// [`resting_targets`](Self::resting_targets). A fling never lands behind
    /// its direction of travel and advances at least one detent when one
    /// exists; [`ReleaseTargeting::Projected`] picks among those ahead the one
    /// nearest where the velocity carries the panel.
    pub fn release_target_with(
        &self,
        progress: f64,
        velocity: f64,
        close_sign: f64,
        extent: f64,
        fling_velocity: f64,
        rules: DetentRules,
    ) -> f64 {
        let targets = self.resting_targets(extent, rules.floor);
        if velocity != 0.0 && velocity.abs() >= fling_velocity {
            let opening = velocity * close_sign < 0.0;
            let ahead: Vec<f64> = targets
                .iter()
                .copied()
                .filter(|t| {
                    if opening {
                        *t > progress
                    } else {
                        *t < progress
                    }
                })
                .collect();
            let projected = match rules.targeting {
                ReleaseTargeting::Projected { seconds }
                    if extent > 0.0 && seconds.is_finite() && seconds > 0.0 =>
                {
                    Some(progress + (-close_sign * velocity / extent) * seconds)
                }
                _ => None,
            }
            .filter(|p| p.is_finite());
            let pick = match projected {
                Some(projected) => ahead.iter().copied().min_by(|a, b| {
                    let key = |t: &f64| ((t - projected).abs(), (t - progress).abs());
                    let (ka, kb) = (key(a), key(b));
                    ka.0.partial_cmp(&kb.0)
                        .unwrap_or(Ordering::Equal)
                        .then(ka.1.partial_cmp(&kb.1).unwrap_or(Ordering::Equal))
                }),
                None if opening => ahead.first().copied(),
                None => ahead.last().copied(),
            };
            if let Some(next) = pick {
                return next;
            }
        }
        targets
            .iter()
            .copied()
            .min_by(|a, b| {
                (a - progress)
                    .abs()
                    .partial_cmp(&(b - progress).abs())
                    .unwrap_or(Ordering::Equal)
            })
            .unwrap_or(0.0)
    }

    /// [`settle`](Self::settle) under `floor`: with [`Floor::LowestDetent`]
    /// closed is not a landing, so nothing dismisses and a target below the
    /// lowest detent snaps up to it.
    pub fn settle_with(
        &self,
        target: f64,
        policy: DismissPolicy,
        extent: f64,
        floor: Floor,
    ) -> DetentRelease {
        match floor {
            Floor::Closed => self.settle(target, policy, extent),
            Floor::LowestDetent => {
                let lo = self.lowest(extent);
                if target.is_finite() {
                    DetentRelease::SnapTo(target.max(lo))
                } else {
                    DetentRelease::SnapTo(lo)
                }
            }
        }
    }
}

/// The progress a drag shows for the unresisted `raw`, bounded by `lo..=hi`
/// under `rules`: held at the bound, or resisted past it when rubber-banding.
fn resist(raw: f64, lo: f64, hi: f64, rules: DetentRules) -> f64 {
    let clamped = raw.max(lo).min(hi);
    if rules.overdrag == Overdrag::Clamp || !raw.is_finite() {
        return clamped;
    }
    if raw > hi {
        return hi + (raw - hi) * OVERSCROLL_RESISTANCE;
    }
    if raw < lo && rules.floor == Floor::LowestDetent {
        return (lo - (lo - raw) * OVERSCROLL_RESISTANCE).max(0.0);
    }
    clamped
}

/// Where [`DetentController::animate_to`] and
/// [`DetentController::release_to`] send the panel.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DetentTarget {
    /// `Detents::points()[i]`, authored order.
    Index(usize),
    /// A progress (clamped into the floor..=1.0).
    Progress(f64),
    /// The resting target nearest the current progress (a tie takes the lower).
    Nearest,
}

/// A headless detent driver: a drag scrubs progress; a release resolves
/// through [`Detents`] under the controller's [`DetentRules`] and springs to
/// the target from the release velocity (unclamped, so an under-damped
/// [`SpringDesc`] overshoots before landing).
///
/// The default rules reproduce the plain [`Detents`] math. Under
/// [`Overdrag::RubberBand`] a drag past a bound is resisted, so progress may
/// read above `1.0`, and a release from there springs back with its outward
/// velocity resisted too. Under [`Floor::LowestDetent`], once the extent is
/// positive, the controller never dismisses and never rests below the lowest
/// detent: a settle that would swing under it is held there, since any spring
/// released away from its target overshoots, even a critically damped one.
///
/// A grab mid-settle leaves no dead zone for any spring:
/// [`begin_drag`](Self::begin_drag) places the controller at what
/// [`progress`](Self::progress) shows, clamped into the drag bounds under
/// [`Overdrag::Clamp`], so a grab during an overshoot snaps by the overshoot at
/// grab time and the drag that follows moves from there. Under
/// [`Overdrag::RubberBand`] the grab keeps the overshoot and resists from it.
///
/// [`release`](Self::release) takes px/s along the axis (positive toward
/// growing coordinates) on the raw input clock (`PaintCtx::input_time`) and
/// converts it to progress/s as `-close_sign * velocity_px_s / extent`: a flick
/// toward the closing edge lowers progress. [`animate_to`](Self::animate_to)
/// and [`release_to`](Self::release_to) move to a chosen [`DetentTarget`].
///
/// [`advance`](Self::advance) is needed only while
/// [`is_settling`](Self::is_settling); call it with the paint context's frame
/// time (`PaintCtx::frame_time`, the animation clock; it agrees with the input
/// clock at time scale `1.0`, see
/// [`AnimationController::spring_to_with_velocity`]). Every release or animate
/// re-seeds the spring's clock, so the first `advance` after one paints the
/// start value and motion begins with the next; idle frames never age it.
/// Under [`set_reduce_motion`](Self::set_reduce_motion) every settle is
/// instant.
#[derive(Clone, Debug)]
pub struct DetentController {
    detents: Detents,
    extent: f64,
    anim: AnimationController,
    drag: Option<Drag>,
    settle: Option<Settle>,
    rules: DetentRules,
    fling_velocity: f64,
    reduce_motion: bool,
}

/// An open drag: travel is measured from `base_px` into the gesture, where
/// the unresisted progress was `origin`; `last_px` is the latest finite travel.
/// `lo..=hi` are the bounds this gesture clamps or resists against.
#[derive(Clone, Copy, Debug)]
struct Drag {
    origin: f64,
    base_px: f64,
    last_px: f64,
    lo: f64,
    hi: f64,
}

/// A running release spring toward `target`: progress reads no lower than
/// `min`, which rises to `floor` once the spring reaches it.
#[derive(Clone, Copy, Debug)]
struct Settle {
    target: f64,
    floor: f64,
    min: f64,
}

impl DetentController {
    /// A controller resting closed, at `0.0`, over a panel `extent` px thick,
    /// under the default [`DetentRules`].
    pub fn new(detents: Detents, extent: f64) -> Self {
        DetentController {
            detents,
            extent,
            anim: AnimationController::new(Duration::ZERO),
            drag: None,
            settle: None,
            rules: DetentRules::default(),
            fling_velocity: DEFAULT_FLING_VELOCITY,
            reduce_motion: false,
        }
    }

    /// Use `fling_velocity` (px/s along the axis) as the release speed from
    /// which [`release`](Self::release) takes the next detent in its direction
    /// of travel ([`DEFAULT_FLING_VELOCITY`] otherwise). A NaN never flings; a
    /// threshold at or below zero flings on any moving release, and a release
    /// with no velocity always takes the nearest detent.
    pub fn with_fling_velocity(mut self, fling_velocity: f64) -> Self {
        self.fling_velocity = fling_velocity;
        self
    }

    /// The release speed from which a release flings to the next detent.
    pub fn fling_velocity(&self) -> f64 {
        self.fling_velocity
    }

    /// Use `rules` for drag, release and settle ([`set_rules`](Self::set_rules)).
    pub fn with_rules(mut self, rules: DetentRules) -> Self {
        self.set_rules(rules);
        self
    }

    /// Use `rules` from now on. Mid-drag the drag continues from the shown
    /// progress, so nothing moves until the next [`drag_by`](Self::drag_by).
    /// At rest with a positive extent, [`Floor::LowestDetent`] raises a
    /// progress below the lowest detent to it. A running settle keeps the
    /// floor it was released under.
    pub fn set_rules(&mut self, rules: DetentRules) {
        self.rules = rules;
        if self.drag.is_some() {
            self.reanchor(self.progress(), false);
        } else if !self.is_settling()
            && let Some(lo) = self.floor()
            && self.anim.value() < lo
        {
            self.anim.set_value(lo);
        }
    }

    /// The rules drag, release and settle run under.
    pub fn rules(&self) -> DetentRules {
        self.rules
    }

    /// The detents this controller resolves against.
    pub fn detents(&self) -> &Detents {
        &self.detents
    }

    /// The panel's extent along its slide axis, in logical px.
    pub fn extent(&self) -> f64 {
        self.extent
    }

    /// Update the extent after a relayout.
    ///
    /// Mid-drag, with the old and new extents both positive, the panel keeps
    /// its pixel height (so its progress scales by the extent ratio) and the
    /// drag continues from there. At rest and while settling it only stores.
    pub fn set_extent(&mut self, extent: f64) {
        let old = self.extent;
        self.extent = extent;
        if old != extent && !(old.is_nan() && extent.is_nan()) {
            // The panel's painted position scales with the extent.
            request_semantics_refresh();
        }
        if self.drag.is_none() {
            return;
        }
        if old.is_finite() && old > 0.0 && extent.is_finite() && extent > 0.0 {
            let shown = self.progress() * old / extent;
            self.reanchor(shown, true);
        } else {
            let (lo, hi) = self.detents.bounds(extent, self.drag_rules().floor);
            if let Some(drag) = &mut self.drag {
                drag.lo = lo;
                drag.hi = hi;
            }
        }
    }

    /// Replace the detents without moving the panel. Mid-drag the shown height
    /// stays and the drag continues from it; mid-settle the spring retargets
    /// the new resting target nearest the old one, keeping its velocity; at
    /// rest a panel off every new target settles onto the nearest (at once
    /// under reduced motion). An equal set is a no-op.
    pub fn set_detents(&mut self, detents: Detents, spring: SpringDesc) {
        if detents == self.detents {
            return;
        }
        self.detents = detents;
        if self.drag.is_some() {
            self.reanchor(self.progress(), true);
        } else if let Some(settle) = self.settle {
            let targets = self
                .detents
                .resting_targets(self.extent, self.drag_rules().floor);
            let nearest = targets.into_iter().min_by(|a, b| {
                (a - settle.target)
                    .abs()
                    .partial_cmp(&(b - settle.target).abs())
                    .unwrap_or(Ordering::Equal)
            });
            let Some(new_target) = nearest else {
                return;
            };
            if new_target == settle.target {
                let floor = self.floor().unwrap_or(f64::NEG_INFINITY);
                self.settle = Some(Settle { floor, ..settle });
            } else {
                let velocity = self.velocity();
                let shown = self.progress();
                self.anim.set_value(shown);
                self.start_settle(shown, new_target, velocity, spring);
            }
        } else if self.extent > 0.0 {
            let shown = self.progress();
            let on_target = self
                .detents
                .resting_targets(self.extent, self.drag_rules().floor)
                .iter()
                .any(|t| (t - shown).abs() <= PROGRESS_EPSILON);
            if !on_target {
                self.animate_to(DetentTarget::Nearest, spring);
            }
        }
    }

    /// The current progress.
    pub fn progress(&self) -> f64 {
        let value = self.anim.value();
        self.settle.map_or(value, |settle| value.max(settle.min))
    }

    /// The rate of change of progress, in progress units per second: `0.0`
    /// while a settle is held at the floor.
    pub fn velocity(&self) -> f64 {
        if self
            .settle
            .is_some_and(|settle| self.anim.value() < settle.min)
        {
            return 0.0;
        }
        self.anim.velocity()
    }

    /// Whether a release's spring is still running.
    pub fn is_settling(&self) -> bool {
        self.anim.is_animating()
    }

    /// Whether a drag is open: from [`begin_drag`](Self::begin_drag) or the
    /// first [`drag_by`](Self::drag_by) until [`release`](Self::release).
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The lowest detent while [`Floor::LowestDetent`] binds (a positive
    /// extent), else `None`.
    fn floor(&self) -> Option<f64> {
        (self.rules.floor == Floor::LowestDetent && self.extent > 0.0)
            .then(|| self.detents.lowest(self.extent))
    }

    /// The rules the drag math runs under: the floor binds only once the
    /// extent is measured.
    fn drag_rules(&self) -> DetentRules {
        if self.extent > 0.0 {
            self.rules
        } else {
            self.rules.with_floor(Floor::Closed)
        }
    }

    /// Continue the open drag from `shown` at the latest travel, against the
    /// bounds of the current detents. With `hold`, a [`Overdrag::Clamp`] drag
    /// widens its bounds to include `shown`, so a height the new detents no
    /// longer reach is held for the rest of the gesture instead of snapping.
    fn reanchor(&mut self, shown: f64, hold: bool) {
        let rules = self.drag_rules();
        let (lo, hi) = self.detents.bounds(self.extent, rules.floor);
        let held = hold && rules.overdrag == Overdrag::Clamp && shown.is_finite();
        let (origin, lo, hi) = if held {
            (shown, lo.min(shown), hi.max(shown))
        } else {
            (
                self.detents.drag_origin_for(shown, self.extent, rules),
                lo,
                hi,
            )
        };
        if let Some(drag) = &mut self.drag {
            drag.origin = origin;
            drag.base_px = drag.last_px;
            drag.lo = lo;
            drag.hi = hi;
        }
        self.anim.set_value(shown);
    }

    /// Rest at `progress` at once, clamped to `0.0..=1.0` (from the lowest
    /// detent under a binding [`Floor::LowestDetent`]); non-finite is ignored.
    /// Ends any settle; an open drag continues from the new progress.
    ///
    /// [`progress`](Self::progress) reflects the call immediately; no
    /// [`advance`](Self::advance) is needed for it to change.
    pub fn jump_to(&mut self, progress: f64) {
        if !progress.is_finite() {
            return;
        }
        let placed = progress.max(self.floor().unwrap_or(0.0)).min(1.0);
        let moved = placed != self.progress();
        self.settle = None;
        self.anim.set_value(placed);
        if moved {
            request_semantics_refresh();
        }
        if self.drag.is_some() {
            self.reanchor(placed, false);
        }
    }

    /// Start a drag: halt any settle where it shows and anchor the drag there.
    ///
    /// Under [`Overdrag::Clamp`] a progress outside the drag bounds (an
    /// under-damped spring's overshoot) is clamped into them, and the
    /// controller is placed there in the same step: the drag then starts from
    /// what [`progress`](Self::progress) shows, so its first move is not
    /// swallowed by the gap the bound would otherwise open up. Under
    /// [`Overdrag::RubberBand`] the shown progress is kept (below `0.0` it is
    /// raised to the lower bound) and the drag resists from it.
    pub fn begin_drag(&mut self) {
        let shown = self.progress();
        self.settle = None;
        let rules = self.drag_rules();
        let (lo, hi) = self.detents.bounds(self.extent, rules.floor);
        let shown = if rules.overdrag != Overdrag::RubberBand {
            shown.max(lo).min(hi)
        } else if shown >= 0.0 {
            shown
        } else {
            lo
        };
        self.anim.set_value(shown);
        let origin = self.detents.drag_origin_for(shown, self.extent, rules);
        self.drag = Some(Drag {
            origin,
            base_px: 0.0,
            last_px: 0.0,
            lo,
            hi,
        });
    }

    /// Scrub by `delta_px` of total travel since [`begin_drag`](Self::begin_drag)
    /// ([`Detents::drag_to_with`] under the rules). With no open drag this
    /// begins one first, from the shown progress.
    ///
    /// Like [`jump_to`](Self::jump_to), the new [`progress`](Self::progress) is
    /// visible at once: the drag does not wait for [`advance`](Self::advance).
    pub fn drag_by(&mut self, delta_px: f64, close_sign: f64) {
        if self.drag.is_none() {
            self.begin_drag();
        }
        let Some(drag) = self.drag else {
            return;
        };
        if !self.extent.is_nan() && self.extent > 0.0 {
            let raw = drag.origin - close_sign * (delta_px - drag.base_px) / self.extent;
            let shown = resist(raw, drag.lo, drag.hi, self.drag_rules());
            self.anim.set_value(shown);
        }
        if delta_px.is_finite()
            && let Some(drag) = &mut self.drag
        {
            drag.last_px = delta_px;
        }
    }

    /// Release at `velocity_px_s`, flinging from
    /// [`fling_velocity`](Self::fling_velocity), and end any drag. `SnapTo`
    /// starts `spring` at the converted velocity: resisted when it carries a
    /// rubber-banded panel further out, and zero when it carries a panel at or
    /// below a binding floor further down.
    ///
    /// `Dismiss` stops the controller and holds progress where the release
    /// left it: the caller owns the dismiss exit animation, and should stop
    /// reading [`progress`](Self::progress) for it.
    pub fn release(
        &mut self,
        velocity_px_s: f64,
        close_sign: f64,
        policy: DismissPolicy,
        spring: SpringDesc,
    ) -> DetentRelease {
        let shown = self.progress();
        let target = self.detents.release_target_with(
            shown,
            velocity_px_s,
            close_sign,
            self.extent,
            self.fling_velocity,
            self.rules,
        );
        let release = self
            .detents
            .settle_with(target, policy, self.extent, self.rules.floor);
        let was_dragging = self.drag.take().is_some();
        self.settle = None;
        self.anim.set_value(shown);
        let mut requested = false;
        if let DetentRelease::SnapTo(target) = release {
            requested = self.release_snap(shown, target, velocity_px_s, close_sign, spring);
        }
        self.drag_ended(was_dragging, requested);
        release
    }

    /// Resolve the spring-or-place half of a release from `shown` to `target`;
    /// `true` when it requested a semantics refresh.
    fn release_snap(
        &mut self,
        shown: f64,
        target: f64,
        velocity_px_s: f64,
        close_sign: f64,
        spring: SpringDesc,
    ) -> bool {
        if self.reduce_motion {
            return self.place(target);
        }
        let (lo, hi) = self.detents.bounds(self.extent, self.drag_rules().floor);
        let velocity = -close_sign * velocity_px_s / self.extent;
        let mut velocity = if velocity.is_finite() { velocity } else { 0.0 };
        let outward = (shown > hi && velocity > 0.0) || (shown < lo && velocity < 0.0);
        if self.rules.overdrag == Overdrag::RubberBand && outward {
            velocity *= OVERSCROLL_RESISTANCE;
        }
        self.start_settle(shown, target, velocity, spring);
        false
    }

    /// A call that ended an open drag left the controller at rest without
    /// having requested a refresh: publish the drag's final positions. A
    /// started settle requests when it comes to rest instead.
    fn drag_ended(&self, was_dragging: bool, requested: bool) {
        if was_dragging && !requested && self.settle.is_none() {
            request_semantics_refresh();
        }
    }

    /// Spring from `shown` to `target` at `velocity`, held above a binding
    /// floor.
    fn start_settle(&mut self, shown: f64, target: f64, velocity: f64, spring: SpringDesc) {
        let floor = self.floor();
        let velocity = if floor.is_some_and(|lo| shown <= lo) && velocity < 0.0 {
            0.0
        } else {
            velocity
        };
        self.anim.spring_to_with_velocity(target, velocity, spring);
        let floor = floor.unwrap_or(f64::NEG_INFINITY);
        self.settle = Some(Settle {
            target,
            floor,
            min: floor.min(shown),
        });
    }

    /// Rest at `target` at once, ending any settle; `true` when it moved
    /// progress and so requested a semantics refresh.
    fn place(&mut self, target: f64) -> bool {
        let moved = target != self.progress();
        self.settle = None;
        self.anim.set_value(target);
        if moved {
            request_semantics_refresh();
        }
        moved
    }

    /// The progress `target` names, or `None` when it names nothing.
    fn resolve(&self, target: DetentTarget) -> Option<f64> {
        let lo = self.floor().unwrap_or(0.0);
        match target {
            DetentTarget::Index(i) => self
                .detents
                .points()
                .get(i)
                .map(|p| Detents::normalize(*p, self.extent).max(lo)),
            DetentTarget::Progress(p) => p.is_finite().then(|| p.clamp(lo, 1.0)),
            DetentTarget::Nearest => {
                let shown = self.progress();
                self.detents
                    .resting_targets(self.extent, self.drag_rules().floor)
                    .into_iter()
                    .min_by(|a, b| {
                        (a - shown)
                            .abs()
                            .partial_cmp(&(b - shown).abs())
                            .unwrap_or(Ordering::Equal)
                    })
            }
        }
    }

    /// Move to `target` and end any drag. Reduced motion places it at once;
    /// otherwise a spring carries the running settle's velocity there.
    /// Returns the progress `target` resolved to, or `None` (nothing changes)
    /// when it names nothing.
    pub fn animate_to(&mut self, target: DetentTarget, spring: SpringDesc) -> Option<f64> {
        let resolved = self.resolve(target)?;
        let velocity = self.velocity();
        let shown = self.progress();
        let was_dragging = self.drag.take().is_some();
        let mut requested = false;
        if self.reduce_motion {
            requested = self.place(resolved);
        } else {
            self.anim.set_value(shown);
            self.start_settle(shown, resolved, velocity, spring);
        }
        self.drag_ended(was_dragging, requested);
        Some(resolved)
    }

    /// Release at `velocity_px_s` toward the caller's `target` rather than
    /// the one [`release`](Self::release) would pick; velocity conversion,
    /// overdrag resistance, the floor and reduced motion are those of
    /// `release`'s `SnapTo`. Returns the resolved progress, or `None` when
    /// `target` names nothing, leaving any open drag and the controller as
    /// they were.
    pub fn release_to(
        &mut self,
        target: DetentTarget,
        velocity_px_s: f64,
        close_sign: f64,
        spring: SpringDesc,
    ) -> Option<f64> {
        let resolved = self.resolve(target)?;
        let shown = self.progress();
        let was_dragging = self.drag.take().is_some();
        self.settle = None;
        self.anim.set_value(shown);
        let requested = self.release_snap(shown, resolved, velocity_px_s, close_sign, spring);
        self.drag_ended(was_dragging, requested);
        Some(resolved)
    }

    /// Make every settle instant (`true`) or spring again (`false`). While set,
    /// `release`, `release_to` and `animate_to` place the target at once, so
    /// nothing settles and [`advance`](Self::advance) has nothing to do.
    /// Setting it during a settle lands on that settle's target now. The
    /// controller takes a flag, not a theme: a release happens in the event
    /// pass, which carries none.
    pub fn set_reduce_motion(&mut self, reduced: bool) {
        self.reduce_motion = reduced;
        if reduced && let Some(settle) = self.settle {
            self.place(settle.target);
        }
    }

    /// Whether settles are instant ([`set_reduce_motion`](Self::set_reduce_motion)).
    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// Advance a settle to `now`; `true` while it still owes a frame.
    ///
    /// Only the post-release spring (from [`release`](Self::release) with
    /// [`DetentRelease::SnapTo`]) is driven here. [`jump_to`](Self::jump_to)
    /// and [`drag_by`](Self::drag_by) already update
    /// [`progress`](Self::progress), so a drag never needs `advance` to show.
    /// A settle that would swing below a binding floor on its way to the
    /// floor ends there instead.
    pub fn advance(&mut self, now: FrameTime) -> bool {
        let moving = self.anim.advance(now);
        let Some(mut settle) = self.settle else {
            return moving;
        };
        // One request per settle, on the frame it comes to rest.
        let value = self.anim.value();
        if value >= settle.floor {
            settle.min = settle.floor;
        }
        if value < settle.min && settle.target <= settle.min + PROGRESS_EPSILON {
            self.anim.set_value(settle.target);
            self.settle = None;
            request_semantics_refresh();
            return false;
        }
        self.settle = moving.then_some(settle);
        if !moving {
            request_semantics_refresh();
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAN: f64 = f64::NAN;
    const INF: f64 = f64::INFINITY;

    /// Critically damped, so a settle never overshoots.
    const SPRING: SpringDesc = SpringDesc {
        mass: 1.0,
        stiffness: 400.0,
        damping_ratio: 1.0,
    };

    fn at(ms: u64) -> FrameTime {
        FrameTime::from_nanos(ms * 1_000_000)
    }

    /// One parity row: a point set over an extent, and the values both
    /// catalogs' `open_progress` and `snap_targets` give for it.
    struct Row {
        points: &'static [f64],
        extent: f64,
        open: f64,
        targets: &'static [f64],
        /// `(progress, velocity px/s, close_sign, release_target)`.
        releases: &'static [(f64, f64, f64, f64)],
    }

    /// Worked by hand from `open_progress`, `normalize_snap`, `snap_targets`
    /// and `release_target` in `plugins/shadcn/src/overlay/modal.rs` and
    /// `plugins/material/src/overlay/modal.rs`, which agree for finite points.
    const ROWS: &[Row] = &[
        Row {
            points: &[],
            extent: 400.0,
            open: 1.0,
            targets: &[0.0, 1.0],
            releases: &[
                (0.5, 0.0, 1.0, 0.0), // an exact tie takes the lower target
                (0.6, 0.0, 1.0, 1.0),
                (0.4, 399.0, -1.0, 0.0),
                (0.6, 400.0, 1.0, 0.0),
                (0.4, -400.0, 1.0, 1.0),
                (0.4, 400.0, -1.0, 1.0),
                (0.6, -401.0, -1.0, 0.0),
                (0.6, -399.0, -1.0, 1.0),
                (1.0, -400.0, 1.0, 1.0), // nothing further open: nearest
                (0.0, 400.0, 1.0, 0.0),  // nothing further closed: nearest
            ],
        },
        Row {
            points: &[0.25, 0.75, 1.0],
            extent: 400.0,
            open: 0.25,
            targets: &[0.0, 0.25, 0.75, 1.0],
            releases: &[
                (0.6, 0.0, 1.0, 0.75),
                (0.6, 399.0, 1.0, 0.75),
                (0.6, 400.0, 1.0, 0.25),
                (0.6, 401.0, 1.0, 0.25),
                (0.6, -400.0, 1.0, 0.75),
                (0.8, -400.0, 1.0, 1.0),
                (0.8, -399.0, 1.0, 0.75),
                (0.8, 400.0, -1.0, 1.0),
                (0.8, -400.0, -1.0, 0.75),
                (0.3, 401.0, 1.0, 0.25),
                (0.1, 0.0, -1.0, 0.0),
                (0.1, 400.0, -1.0, 0.25),
            ],
        },
        Row {
            points: &[100.0, 1.0],
            extent: 400.0,
            open: 0.25,
            targets: &[0.0, 0.25, 1.0],
            releases: &[
                (0.5, 0.0, 1.0, 0.25),
                (0.7, 0.0, 1.0, 1.0),
                (0.7, 400.0, 1.0, 0.25),
            ],
        },
        Row {
            points: &[100.0, 1.0],
            extent: 0.0,
            open: 1.0,
            targets: &[0.0, 1.0, 1.0],
            releases: &[(0.5, 0.0, 1.0, 0.0), (0.7, 400.0, 1.0, 0.0)],
        },
        Row {
            points: &[100.0],
            extent: -10.0,
            open: 1.0,
            targets: &[0.0, 1.0],
            releases: &[(0.7, -400.0, 1.0, 1.0)],
        },
        Row {
            points: &[0.0, 0.6],
            extent: 400.0,
            open: 1.0,
            targets: &[0.0, 0.0, 0.6],
            releases: &[
                (0.5, 0.0, 1.0, 0.6),
                (0.2, 0.0, 1.0, 0.0),
                (0.6, -400.0, 1.0, 0.6),
                (0.5, 400.0, 1.0, 0.0),
            ],
        },
        Row {
            points: &[800.0],
            extent: 400.0,
            open: 1.0,
            targets: &[0.0, 1.0],
            releases: &[(0.6, 0.0, 1.0, 1.0)],
        },
        Row {
            points: &[0.75, 0.25],
            extent: 400.0,
            open: 0.75,
            targets: &[0.0, 0.25, 0.75],
            releases: &[(0.4, 0.0, 1.0, 0.25), (0.4, -400.0, 1.0, 0.75)],
        },
        Row {
            points: &[-0.5, 0.5],
            extent: 400.0,
            open: 1.0,
            targets: &[0.0, 0.0, 0.5],
            releases: &[(0.3, 0.0, 1.0, 0.5)],
        },
        Row {
            points: &[1.5],
            extent: 400.0,
            open: 0.00375,
            targets: &[0.0, 0.00375],
            releases: &[(0.5, 0.0, 1.0, 0.00375)],
        },
        Row {
            points: &[2.0],
            extent: 100_000.0,
            open: 1.0,
            targets: &[0.0, 2e-5],
            releases: &[(0.5, 0.0, 1.0, 2e-5)],
        },
    ];

    /// `(points, extent, from, delta px, close_sign, drag_move's scrub target)`.
    type DragRow = (&'static [f64], f64, f64, f64, f64, Option<f64>);
    const DRAGS: &[DragRow] = &[
        (&[], 400.0, 1.0, 100.0, 1.0, Some(0.75)),
        (&[], 400.0, 1.0, -100.0, 1.0, Some(1.0)),
        (&[], 400.0, 0.5, 100.0, -1.0, Some(0.75)),
        (&[], 400.0, 0.25, 200.0, 1.0, Some(0.0)),
        (&[0.5], 400.0, 0.5, -100.0, 1.0, Some(0.5)),
        (&[0.5], 400.0, 0.25, -100.0, 1.0, Some(0.5)),
        (&[0.25, 0.75, 1.0], 400.0, 0.25, -200.0, 1.0, Some(0.75)),
        (&[200.0], 400.0, 0.5, -400.0, 1.0, Some(0.5)),
        (&[0.0, 0.6], 400.0, 1.0, 0.0, 1.0, Some(0.6)),
        (&[], 0.0, 1.0, 100.0, 1.0, None),
        (&[], -1.0, 1.0, 100.0, 1.0, None),
    ];

    /// `(points, extent, target, policy, settle_drag's outcome)`.
    type SettleRow = (&'static [f64], f64, f64, DismissPolicy, DetentRelease);
    const SETTLES: &[SettleRow] = &[
        (
            &[],
            400.0,
            0.0,
            DismissPolicy::Dismissable,
            DetentRelease::Dismiss,
        ),
        (
            &[],
            400.0,
            0.0,
            DismissPolicy::SpringBack,
            DetentRelease::SnapTo(1.0),
        ),
        (
            &[0.25, 0.75],
            400.0,
            1e-4,
            DismissPolicy::Dismissable,
            DetentRelease::Dismiss,
        ),
        (
            &[0.25, 0.75],
            400.0,
            1e-4,
            DismissPolicy::SpringBack,
            DetentRelease::SnapTo(0.25),
        ),
        (
            &[0.25, 0.75],
            400.0,
            2e-4,
            DismissPolicy::Dismissable,
            DetentRelease::SnapTo(2e-4),
        ),
        (
            &[0.25, 0.75],
            400.0,
            0.75,
            DismissPolicy::SpringBack,
            DetentRelease::SnapTo(0.75),
        ),
        (
            &[0.0, 0.6],
            400.0,
            0.0,
            DismissPolicy::SpringBack,
            DetentRelease::SnapTo(1.0),
        ),
    ];

    #[test]
    fn detents_match_the_catalog_modal_math() {
        for row in ROWS {
            let d = Detents::new(row.points);
            let label = format!("{:?} @ {}", row.points, row.extent);
            assert_eq!(d.open_progress(row.extent), row.open, "open {label}");
            assert_eq!(d.targets(row.extent), row.targets, "targets {label}");
            for &(progress, velocity, sign, want) in row.releases {
                let got =
                    d.release_target(progress, velocity, sign, row.extent, DEFAULT_FLING_VELOCITY);
                assert_eq!(
                    got, want,
                    "release {label} ({progress}, {velocity}, {sign})"
                );
            }
        }
        for &(points, extent, from, delta, sign, want) in DRAGS {
            let got = Detents::new(points).drag_to(from, delta, sign, extent);
            assert_eq!(
                got, want,
                "drag {points:?} @ {extent} ({from}, {delta}, {sign})"
            );
        }
        for &(points, extent, target, policy, want) in SETTLES {
            let got = Detents::new(points).settle(target, policy, extent);
            assert_eq!(got, want, "settle {points:?} ({target}, {policy:?})");
        }
    }

    #[test]
    fn non_finite_points_are_dropped() {
        let d = Detents::new(&[NAN, 0.5, INF, -INF]);
        assert_eq!(d.points(), &[0.5]);
        assert_eq!(d.open_progress(400.0), 0.5);
        assert_eq!(d.targets(400.0), [0.0, 0.5]);
        assert_eq!(Detents::new(&[NAN]), Detents::default());
        assert_eq!(Detents::new(&[NAN]).targets(400.0), [0.0, 1.0]);
        // `normalize` is public, so it guards its own input too.
        assert_eq!(Detents::normalize(NAN, 400.0), 0.0);
        assert_eq!(Detents::normalize(INF, 400.0), 1.0);
        assert_eq!(Detents::normalize(-INF, 400.0), 0.0);
        assert_eq!(Detents::normalize(INF, INF), 0.0);
        assert_eq!(Detents::normalize(500.0, NAN), 1.0);
    }

    #[test]
    fn zero_first_point_opens_fully() {
        assert_eq!(Detents::new(&[0.0]).open_progress(400.0), 1.0);
        assert_eq!(Detents::new(&[0.0, 0.5]).open_progress(400.0), 1.0);
        assert_eq!(Detents::new(&[-0.2]).open_progress(400.0), 1.0);
        assert_eq!(Detents::new(&[PROGRESS_EPSILON]).open_progress(400.0), 1.0);
        assert_eq!(Detents::new(&[0.0]).targets(400.0), [0.0, 0.0]);
    }

    #[test]
    fn drag_clamp_is_nan_safe() {
        let d = Detents::new(&[0.25, 0.75]);
        assert_eq!(d.drag_to(NAN, 10.0, 1.0, 400.0), Some(0.0));
        assert_eq!(d.drag_to(0.5, NAN, 1.0, 400.0), Some(0.0));
        assert_eq!(d.drag_to(0.5, 10.0, NAN, 400.0), Some(0.0));
        assert_eq!(d.drag_to(0.5, INF, 1.0, 400.0), Some(0.0));
        assert_eq!(d.drag_to(0.5, -INF, 1.0, 400.0), Some(0.75));
        assert_eq!(d.drag_to(0.5, 10.0, 1.0, NAN), None);
        assert_eq!(d.drag_to(0.5, 10.0, 1.0, INF), Some(0.5));
        assert_eq!(d.drag_to(0.5, INF, 1.0, INF), Some(0.0));
        // Release resolution stays inside the target set on garbage input.
        assert_eq!(d.release_target(NAN, 0.0, 1.0, 400.0, 400.0), 0.0);
        assert_eq!(d.release_target(0.6, NAN, 1.0, 400.0, 400.0), 0.75);
        assert_eq!(d.release_target(0.6, 900.0, 1.0, 400.0, NAN), 0.75);
        assert_eq!(d.release_target(0.6, 900.0, NAN, 400.0, 400.0), 0.25);
    }

    #[test]
    fn settle_below_epsilon_dismisses_or_springs_back() {
        let d = Detents::new(&[0.5, 1.0]);
        let (dismiss, spring_back) = (DismissPolicy::Dismissable, DismissPolicy::SpringBack);
        for target in [0.0, PROGRESS_EPSILON / 2.0, PROGRESS_EPSILON, -0.3] {
            assert_eq!(d.settle(target, dismiss, 400.0), DetentRelease::Dismiss);
            assert_eq!(
                d.settle(target, spring_back, 400.0),
                DetentRelease::SnapTo(0.5)
            );
        }
        let above = PROGRESS_EPSILON * 2.0;
        assert_eq!(
            d.settle(above, dismiss, 400.0),
            DetentRelease::SnapTo(above)
        );
        for target in [NAN, INF, -INF] {
            assert_eq!(d.settle(target, dismiss, 400.0), DetentRelease::SnapTo(0.5));
        }
    }

    fn sheet() -> DetentController {
        DetentController::new(Detents::new(&[0.25, 0.75, 1.0]), 400.0)
    }

    /// Advance from `start_ms` in 16 ms frames until settled; panics if it never does.
    fn settle_from(c: &mut DetentController, start_ms: u64) {
        let settled = (0..400).any(|i| !c.advance(at(start_ms + i * 16)));
        assert!(settled, "the spring never settled");
    }

    #[test]
    fn begin_drag_interrupts_a_settle_without_a_jump() {
        let mut c = sheet();
        c.jump_to(0.25);
        c.begin_drag();
        c.drag_by(-150.0, 1.0);
        assert_eq!(c.progress(), 0.625);
        let release = c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(0.75));
        for ms in [0, 16, 32] {
            assert!(c.advance(at(ms)));
        }
        let mid = c.progress();
        assert!(mid > 0.625 && mid < 0.75, "mid-settle progress {mid}");

        c.begin_drag();
        assert_eq!(c.progress(), mid);
        assert!(!c.is_settling());
        assert!(!c.advance(at(48)));
        assert_eq!(c.progress(), mid);
        c.drag_by(0.0, 1.0);
        assert_eq!(c.progress(), mid);
    }

    #[test]
    fn jump_to_and_drag_by_move_progress_without_advance() {
        let mut c = sheet();
        c.jump_to(0.5);
        assert_eq!(c.progress(), 0.5);
        assert!(!c.is_settling());

        c.begin_drag();
        let expected = c
            .detents()
            .drag_to(0.5, -150.0, 1.0, c.extent())
            .expect("a finite drag resolves to a progress");
        c.drag_by(-150.0, 1.0);
        assert_eq!(c.progress(), expected);
        assert!(!c.is_settling());
    }

    #[test]
    fn release_hands_velocity_to_the_spring() {
        // (close_sign, drag px, release px/s, target, progress velocity):
        // a bottom sheet flicked down, a top sheet flicked up, a bottom sheet
        // flicked up. Velocity is `-close_sign * px_s / extent`.
        let cases = [
            (1.0, 150.0, 800.0, 0.25, -2.0),
            (-1.0, -150.0, -800.0, 0.25, -2.0),
            (1.0, 150.0, -800.0, 0.75, 2.0),
        ];
        for (sign, drag, px_s, target, want) in cases {
            let mut c = sheet();
            c.jump_to(1.0);
            c.begin_drag();
            c.drag_by(drag, sign);
            assert_eq!(c.progress(), 0.625);
            let release = c.release(px_s, sign, DismissPolicy::Dismissable, SPRING);
            assert_eq!(release, DetentRelease::SnapTo(target));
            assert!((c.velocity() - want).abs() < 1e-9, "{}", c.velocity());
            assert!(c.advance(at(0)));
            assert!((c.velocity() - want).abs() < 1e-9, "{}", c.velocity());
            settle_from(&mut c, 16);
            assert_eq!(c.progress(), target);
        }
        // An unmeasured extent hands over no velocity rather than ∞ or NaN.
        let mut c = DetentController::new(Detents::default(), 0.0);
        c.jump_to(0.6);
        let release = c.release(-800.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(1.0));
        assert_eq!(c.velocity(), 0.0);
    }

    #[test]
    fn flick_skips_to_the_next_detent() {
        let open_flick = |px_s: f64| {
            let mut c = sheet();
            c.jump_to(0.75);
            c.begin_drag();
            c.drag_by(-25.0, 1.0);
            assert_eq!(c.progress(), 0.8125);
            let release = c.release(px_s, 1.0, DismissPolicy::Dismissable, SPRING);
            settle_from(&mut c, 0);
            (release, c.progress())
        };
        assert_eq!(open_flick(-399.0), (DetentRelease::SnapTo(0.75), 0.75));
        assert_eq!(open_flick(-400.0), (DetentRelease::SnapTo(1.0), 1.0));

        let mut c = sheet();
        c.jump_to(0.25);
        c.begin_drag();
        c.drag_by(25.0, 1.0);
        let release = c.release(400.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::Dismiss);
        assert!(!c.is_settling());
        assert_eq!(c.progress(), 0.1875);
        c.begin_drag();
        c.drag_by(25.0, 1.0);
        let release = c.release(400.0, 1.0, DismissPolicy::SpringBack, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(0.25));
        assert!(c.is_settling());
    }

    #[test]
    fn begin_drag_interrupts_an_underdamped_overshoot_without_a_dead_zone() {
        let bouncy = SpringDesc {
            mass: 1.0,
            stiffness: 400.0,
            damping_ratio: 0.3,
        };
        let mut c = sheet();
        c.jump_to(0.75);
        c.begin_drag();
        c.drag_by(-25.0, 1.0);
        assert_eq!(c.progress(), 0.8125);
        // An opening flick to the fully open detent, at 5 progress/s.
        let release = c.release(-2000.0, 1.0, DismissPolicy::Dismissable, bouncy);
        assert_eq!(release, DetentRelease::SnapTo(1.0));
        let overshot = (0..100).any(|i| {
            c.advance(at(i * 4));
            c.progress() > 1.0
        });
        assert!(overshot, "the under-damped spring overshoots 1.0");
        assert!(c.is_settling());

        // The grab lands on the furthest target in the same step.
        c.begin_drag();
        assert!(!c.is_settling());
        assert_eq!(c.progress(), 1.0);
        // Every closing pixel moves progress from there: no dead zone.
        let mut last = c.progress();
        for px in 1..=20 {
            let delta = f64::from(px);
            c.drag_by(delta, 1.0);
            let progress = c.progress();
            assert!(progress < last, "{delta} px: {progress} vs {last}");
            assert!((progress - (1.0 - delta / 400.0)).abs() < 1e-12);
            last = progress;
        }
    }

    #[test]
    fn begin_drag_clamps_an_undershoot_below_closed() {
        let mut c = DetentController::new(Detents::default(), 400.0);
        // A spring cannot rest below closed here, so place it there directly.
        c.anim.spring_to_with_velocity(-0.05, 0.0, SPRING);
        settle_from(&mut c, 0);
        assert_eq!(c.progress(), -0.05);
        c.begin_drag();
        assert_eq!(c.progress(), 0.0);
        c.drag_by(-4.0, 1.0);
        assert_eq!(c.progress(), 0.01);
    }

    #[test]
    fn a_motionless_release_never_flings_even_with_a_zero_threshold() {
        for threshold in [0.0, -10.0] {
            let mut c = sheet().with_fling_velocity(threshold);
            c.jump_to(1.0);
            c.begin_drag();
            assert_eq!(
                c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING),
                DetentRelease::SnapTo(1.0)
            );
        }
    }

    #[test]
    fn with_fling_velocity_sets_the_release_threshold() {
        let flick = |c: DetentController| {
            let mut c = c;
            c.jump_to(0.75);
            c.begin_drag();
            c.drag_by(-25.0, 1.0);
            c.release(-800.0, 1.0, DismissPolicy::Dismissable, SPRING)
        };
        assert_eq!(sheet().fling_velocity(), DEFAULT_FLING_VELOCITY);
        assert_eq!(flick(sheet()), DetentRelease::SnapTo(1.0));
        let slow = sheet().with_fling_velocity(1000.0);
        assert_eq!(slow.fling_velocity(), 1000.0);
        assert_eq!(flick(slow), DetentRelease::SnapTo(0.75));
        assert_eq!(
            flick(sheet().with_fling_velocity(NAN)),
            DetentRelease::SnapTo(0.75)
        );
    }

    #[test]
    fn drag_bound_matches_the_last_target() {
        for row in ROWS {
            let d = Detents::new(row.points);
            let last = d.targets(row.extent).last().copied();
            assert_eq!(Some(d.furthest(row.extent)), last, "{:?}", row.points);
        }
    }

    fn rules_all() -> [DetentRules; 4] {
        let base = DetentRules::new();
        [
            base,
            base.with_overdrag(Overdrag::RubberBand),
            base.with_targeting(ReleaseTargeting::projected()),
            base.with_floor(Floor::Closed)
                .with_overdrag(Overdrag::Clamp),
        ]
    }

    #[test]
    fn default_rules_match_the_existing_math() {
        let rules = DetentRules::default();
        for row in ROWS {
            let d = Detents::new(row.points);
            assert_eq!(d.resting_targets(row.extent, Floor::Closed), row.targets);
            for &(progress, velocity, sign, _) in row.releases {
                assert_eq!(
                    d.release_target_with(
                        progress,
                        velocity,
                        sign,
                        row.extent,
                        DEFAULT_FLING_VELOCITY,
                        rules
                    ),
                    d.release_target(progress, velocity, sign, row.extent, DEFAULT_FLING_VELOCITY),
                    "{:?} ({progress}, {velocity}, {sign})",
                    row.points
                );
            }
        }
        for &(points, extent, from, delta, sign, want) in DRAGS {
            let d = Detents::new(points);
            assert_eq!(d.drag_to_with(from, delta, sign, extent, rules), want);
            // Rubber band over a closed floor only resists past the top.
            let band = rules.with_overdrag(Overdrag::RubberBand);
            let got = d.drag_to_with(from, delta, sign, extent, band);
            let raw = from - sign * delta / extent;
            if raw <= d.furthest(extent) {
                assert_eq!(got, want);
            }
        }
        for &(points, extent, target, policy, want) in SETTLES {
            let d = Detents::new(points);
            assert_eq!(d.settle_with(target, policy, extent, Floor::Closed), want);
        }
        assert_eq!(rules_all()[0], DetentRules::new());
    }

    #[test]
    fn a_drag_beyond_the_highest_is_resisted() {
        let d = Detents::new(&[0.25, 0.75, 1.0]);
        let band = DetentRules::new().with_overdrag(Overdrag::RubberBand);
        assert_eq!(d.drag_to_with(1.0, -100.0, 1.0, 400.0, band), Some(1.125));
        let clamp = DetentRules::new();
        assert_eq!(d.drag_to_with(1.0, -100.0, 1.0, 400.0, clamp), Some(1.0));
        let d = Detents::new(&[0.25, 0.75]);
        assert_eq!(d.drag_to_with(0.75, -100.0, 1.0, 400.0, band), Some(0.875));

        for (rules, want) in [(band, 1.125), (clamp, 1.0)] {
            let mut c = sheet().with_rules(rules);
            c.jump_to(1.0);
            c.begin_drag();
            c.drag_by(-100.0, 1.0);
            assert_eq!(c.progress(), want);
            assert!(c.is_dragging());
        }
    }

    #[test]
    fn a_drag_below_the_lowest_is_resisted() {
        let d = Detents::new(&[0.25, 0.75, 1.0]);
        let floor = DetentRules::new().with_floor(Floor::LowestDetent);
        let band = floor.with_overdrag(Overdrag::RubberBand);
        let got = d.drag_to_with(0.25, 40.0, 1.0, 400.0, band).unwrap();
        assert!((got - 0.20).abs() < 1e-12, "{got}");
        assert_eq!(d.drag_to_with(0.25, 40.0, 1.0, 400.0, floor), Some(0.25));
        let closed = DetentRules::new().with_overdrag(Overdrag::RubberBand);
        assert_eq!(d.drag_to_with(0.05, 100.0, 1.0, 400.0, closed), Some(0.0));
        assert_eq!(d.drag_to_with(0.25, 1e12, 1.0, 400.0, band), Some(0.0));

        let mut c = sheet().with_rules(band);
        c.jump_to(0.25);
        c.begin_drag();
        c.drag_by(40.0, 1.0);
        assert!((c.progress() - 0.20).abs() < 1e-12, "{}", c.progress());
        c.drag_by(1e6, 1.0);
        assert!(c.progress() >= 0.0, "{}", c.progress());
        c.drag_by(0.0, 1.0);
        assert!((c.progress() - 0.25).abs() < 1e-12, "{}", c.progress());
    }

    #[test]
    fn resisted_drag_round_trips_through_its_origin() {
        let d = Detents::new(&[0.25, 0.75, 1.0]);
        let band = DetentRules::new()
            .with_floor(Floor::LowestDetent)
            .with_overdrag(Overdrag::RubberBand);
        for shown in [1.3, 1.0, 0.6, 0.25, 0.2, 0.1] {
            let origin = d.drag_origin_for(shown, 400.0, band);
            let back = d.drag_to_with(origin, 0.0, 1.0, 400.0, band).unwrap();
            assert!((back - shown).abs() < 1e-12, "{shown} -> {back}");
        }
    }

    #[test]
    fn the_floor_removes_closed_from_the_targets() {
        let d = Detents::new(&[0.25, 0.75, 1.0]);
        let f = Floor::LowestDetent;
        assert_eq!(d.resting_targets(400.0, f), [0.25, 0.75, 1.0]);
        assert_eq!(Detents::new(&[]).resting_targets(400.0, f), [1.0]);
        assert_eq!(Detents::new(&[0.0]).resting_targets(400.0, f), [1.0]);
        for points in [&[][..], &[0.0], &[0.5], &[0.75, 0.25], &[NAN], &[900.0]] {
            for floor in [Floor::Closed, f] {
                for extent in [400.0, 0.0, -1.0, NAN] {
                    let (lo, hi) = Detents::new(points).bounds(extent, floor);
                    assert!(lo.is_finite() && hi.is_finite() && lo <= hi);
                }
            }
        }
    }

    fn floored(targeting: ReleaseTargeting) -> DetentRules {
        DetentRules::new()
            .with_floor(Floor::LowestDetent)
            .with_targeting(targeting)
    }

    #[test]
    fn a_fast_upward_fling_from_the_lowest_goes_to_the_highest() {
        let d = Detents::new(&[0.25, 0.75, 1.0]);
        let rules = floored(ReleaseTargeting::projected());
        let got = d.release_target_with(0.25, -600.0, 1.0, 400.0, 400.0, rules);
        assert_eq!(got, 1.0);
    }

    #[test]
    fn a_gentle_fling_goes_to_the_adjacent_detent() {
        let d = Detents::new(&[0.25, 0.75, 1.0]);
        let rules = floored(ReleaseTargeting::projected());
        assert_eq!(
            d.release_target_with(0.25, -420.0, 1.0, 400.0, 400.0, rules),
            0.75
        );
        assert_eq!(
            d.release_target_with(0.25, -399.0, 1.0, 400.0, 400.0, rules),
            0.25
        );
    }

    #[test]
    fn a_projected_fling_never_lands_behind_its_direction() {
        let d = Detents::new(&[0.25, 0.75, 1.0]);
        let rules = floored(ReleaseTargeting::projected());
        for progress in [0.25, 0.4, 0.6, 0.75, 0.9, 1.0] {
            for velocity in [-5000.0, -400.0, 400.0, 5000.0] {
                let got = d.release_target_with(progress, velocity, 1.0, 400.0, 400.0, rules);
                if velocity < 0.0 && progress < 1.0 {
                    assert!(got > progress, "{progress} {velocity} -> {got}");
                }
                if velocity > 0.0 && progress > 0.25 {
                    assert!(got < progress, "{progress} {velocity} -> {got}");
                }
            }
        }
    }

    #[test]
    fn the_fling_projection_matches_the_scroll_friction_asymptote() {
        use crate::physics::Tolerance;
        use crate::physics::simulation::{BouncingScrollSimulation, FrictionSimulation};
        let sim = FrictionSimulation::new(
            BouncingScrollSimulation::FRICTION_DRAG,
            0.0,
            1.0,
            Tolerance::for_device_pixel_ratio(1.0),
            0.0,
        );
        assert!((sim.final_x() - DEFAULT_FLING_PROJECTION).abs() < 1e-4);
    }

    #[test]
    fn a_floored_settle_never_dismisses() {
        let d = Detents::new(&[0.25, 0.75]);
        for policy in [DismissPolicy::Dismissable, DismissPolicy::SpringBack] {
            let f = Floor::LowestDetent;
            assert_eq!(
                d.settle_with(0.0, policy, 400.0, f),
                DetentRelease::SnapTo(0.25)
            );
            assert_eq!(
                d.settle_with(NAN, policy, 400.0, f),
                DetentRelease::SnapTo(0.25)
            );
            assert_eq!(
                d.settle_with(0.5, policy, 400.0, f),
                DetentRelease::SnapTo(0.5)
            );
        }
    }

    #[test]
    fn rules_math_is_nan_safe() {
        let d = Detents::new(&[0.25, 0.75]);
        for rules in rules_all()
            .into_iter()
            .chain([floored(ReleaseTargeting::projected())])
        {
            let rules = rules.with_overdrag(Overdrag::RubberBand);
            for v in [NAN, INF, -INF, 0.0, 600.0] {
                for e in [400.0, NAN, 0.0, INF] {
                    if let Some(p) = d.drag_to_with(v, v, v, e, rules) {
                        assert!(!p.is_nan());
                    }
                    let t = d.release_target_with(v, v, v, e, v, rules);
                    assert!(!t.is_nan());
                    let t = d.release_target_with(0.5, v, 1.0, e, 400.0, rules);
                    assert!(!t.is_nan());
                    assert!(!d.drag_origin_for(v, e, rules).is_nan() || !v.is_finite());
                }
            }
        }
        let rules = floored(ReleaseTargeting::Projected { seconds: NAN });
        assert_eq!(
            d.release_target_with(0.25, -600.0, 1.0, 400.0, 400.0, rules),
            0.75
        );
        assert_eq!(
            d.release_target_with(NAN, 0.0, 1.0, 400.0, 400.0, rules),
            0.25
        );
    }

    const BOUNCY: SpringDesc = SpringDesc {
        mass: 1.0,
        stiffness: 400.0,
        damping_ratio: 0.3,
    };

    fn band_floor() -> DetentRules {
        DetentRules::new()
            .with_floor(Floor::LowestDetent)
            .with_overdrag(Overdrag::RubberBand)
    }

    /// Progress after each 16 ms frame from `start_ms` until settled.
    fn settle_frames(c: &mut DetentController, start_ms: u64) -> Vec<f64> {
        let mut frames = Vec::new();
        for i in 0..400 {
            let moving = c.advance(at(start_ms + i * 16));
            frames.push(c.progress());
            if !moving {
                return frames;
            }
        }
        panic!("the spring never settled");
    }

    #[test]
    fn a_release_from_above_the_highest_springs_back_to_it() {
        let band = DetentRules::new().with_overdrag(Overdrag::RubberBand);
        // An outward (opening) release velocity is resisted; an inward one is not.
        for (px_s, want) in [(0.0, 0.0), (-800.0, 1.0), (800.0, -2.0)] {
            let mut c = sheet().with_rules(band);
            c.jump_to(1.0);
            c.begin_drag();
            c.drag_by(-100.0, 1.0);
            assert_eq!(c.progress(), 1.125);
            let release = c.release(px_s, 1.0, DismissPolicy::Dismissable, SPRING);
            assert_eq!(release, DetentRelease::SnapTo(1.0));
            assert!(!c.is_dragging());
            assert!(
                (c.velocity() - want).abs() < 1e-9,
                "{px_s}: {}",
                c.velocity()
            );
            settle_from(&mut c, 0);
            assert_eq!(c.progress(), 1.0);
        }
    }

    #[test]
    fn a_release_from_below_the_floor_springs_back_without_dipping() {
        let mut c = sheet().with_rules(band_floor());
        c.jump_to(0.25);
        c.begin_drag();
        c.drag_by(40.0, 1.0);
        let shown = c.progress();
        assert!((shown - 0.20).abs() < 1e-12, "{shown}");
        let release = c.release(3000.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(0.25));
        assert_eq!(c.velocity(), 0.0);
        let mut last = shown;
        for p in settle_frames(&mut c, 0) {
            assert!(p >= last && p >= shown, "{p} after {last}");
            last = p;
        }
        assert_eq!(c.progress(), 0.25);
    }

    #[test]
    fn a_hard_downward_fling_stops_at_the_floor() {
        // Without a floor the same release swings below the lowest detent.
        let mut free = sheet();
        free.jump_to(0.30);
        let release = free.release(3000.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(0.25));
        assert!(settle_frames(&mut free, 0).iter().any(|p| *p < 0.25));

        let mut c = sheet().with_rules(DetentRules::new().with_floor(Floor::LowestDetent));
        c.jump_to(0.30);
        let release = c.release(3000.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(0.25));
        for p in settle_frames(&mut c, 0) {
            assert!(p >= 0.25, "{p}");
        }
        assert!(!c.is_settling());
        assert_eq!(c.progress(), 0.25);
        assert_eq!(c.velocity(), 0.0);
    }

    #[test]
    fn an_underdamped_settle_never_crosses_the_floor() {
        // (start, release px/s): a hard closing fling, and a still release
        // that lands on the lowest detent.
        for (start, px_s) in [(0.30, 3000.0), (0.40, 0.0), (0.60, 3000.0)] {
            let mut free = sheet();
            free.jump_to(start);
            free.release(px_s, 1.0, DismissPolicy::Dismissable, BOUNCY);
            let dipped = settle_frames(&mut free, 0).iter().any(|p| *p < 0.25);
            assert!(dipped, "{start}: the control never dips");

            for rules in [
                DetentRules::new().with_floor(Floor::LowestDetent),
                band_floor(),
            ] {
                let mut c = sheet().with_rules(rules);
                c.jump_to(start);
                let release = c.release(px_s, 1.0, DismissPolicy::Dismissable, BOUNCY);
                assert_eq!(release, DetentRelease::SnapTo(0.25));
                for p in settle_frames(&mut c, 0) {
                    assert!(p >= 0.25, "{start}: {p}");
                }
                assert_eq!(c.progress(), 0.25);
                assert_eq!(c.velocity(), 0.0);
            }
        }
    }

    #[test]
    fn a_floored_controller_never_dismisses_or_rests_below_the_lowest() {
        let floor = DetentRules::new().with_floor(Floor::LowestDetent);
        let mut c = sheet();
        assert_eq!(c.progress(), 0.0);
        c.set_rules(floor);
        assert_eq!(c.rules(), floor);
        assert_eq!(c.progress(), 0.25);
        for p in [0.0, -3.0, 0.1] {
            c.jump_to(p);
            assert_eq!(c.progress(), 0.25);
        }
        for rules in [floor, band_floor()] {
            c.set_rules(rules);
            for policy in [DismissPolicy::Dismissable, DismissPolicy::SpringBack] {
                for px_s in [0.0, 400.0, 5000.0] {
                    c.begin_drag();
                    c.drag_by(1000.0, 1.0);
                    let mut last = c.progress();
                    assert!(last >= 0.0);
                    let release = c.release(px_s, 1.0, policy, SPRING);
                    assert_eq!(release, DetentRelease::SnapTo(0.25));
                    for p in settle_frames(&mut c, 0) {
                        assert!(p >= last, "{p} after {last}");
                        last = p;
                    }
                    assert_eq!(c.progress(), 0.25);
                }
            }
        }

        // A panel left low by a dismiss is raised once the floor is set.
        let mut c = sheet();
        c.jump_to(0.25);
        c.begin_drag();
        c.drag_by(25.0, 1.0);
        let release = c.release(400.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::Dismiss);
        assert_eq!(c.progress(), 0.1875);
        c.set_rules(floor);
        assert_eq!(c.progress(), 0.25);
    }

    #[test]
    fn a_grab_during_overdrag_spring_back_does_not_snap() {
        let band = DetentRules::new().with_overdrag(Overdrag::RubberBand);
        let mut c = sheet().with_rules(band);
        c.jump_to(1.0);
        c.begin_drag();
        c.drag_by(-100.0, 1.0);
        let release = c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(1.0));
        for ms in [0, 16, 32] {
            assert!(c.advance(at(ms)));
        }
        let mid = c.progress();
        assert!(mid > 1.0 && mid < 1.125, "{mid}");

        c.begin_drag();
        assert_eq!(c.progress(), mid);
        assert!(!c.is_settling());
        c.drag_by(0.0, 1.0);
        assert!((c.progress() - mid).abs() < 1e-12);
        // Past the bound each pixel moves progress at half rate.
        c.drag_by(-8.0, 1.0);
        assert!((c.progress() - (mid + 0.01)).abs() < 1e-12);
    }

    #[test]
    fn drag_by_without_begin_drag_starts_from_the_shown_progress() {
        let mut c = sheet();
        c.jump_to(0.5);
        assert!(!c.is_dragging());
        c.drag_by(-40.0, 1.0);
        assert!(c.is_dragging());
        assert!((c.progress() - 0.6).abs() < 1e-12);
        c.drag_by(-80.0, 1.0);
        assert!((c.progress() - 0.7).abs() < 1e-12);

        let release = c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(0.75));
        assert!(!c.is_dragging());
        for ms in [0, 16, 32] {
            assert!(c.advance(at(ms)));
        }
        let mid = c.progress();
        c.drag_by(-40.0, 1.0);
        assert!(!c.is_settling());
        assert!((c.progress() - (mid + 0.1)).abs() < 1e-12);
    }

    #[test]
    fn jump_to_and_set_rules_mid_drag_continue_from_the_shown_progress() {
        let mut c = sheet();
        c.begin_drag();
        c.drag_by(-40.0, 1.0);
        c.jump_to(0.25);
        assert!(c.is_dragging());
        assert_eq!(c.progress(), 0.25);
        c.drag_by(-80.0, 1.0);
        assert!((c.progress() - 0.35).abs() < 1e-12);

        let mut c = sheet().with_rules(DetentRules::new().with_overdrag(Overdrag::RubberBand));
        c.jump_to(1.0);
        c.begin_drag();
        c.drag_by(-100.0, 1.0);
        c.set_rules(DetentRules::new());
        assert_eq!(c.progress(), 1.125);
        c.drag_by(-100.0, 1.0);
        assert_eq!(c.progress(), 1.0);
        c.drag_by(-60.0, 1.0);
        assert!((c.progress() - 0.9).abs() < 1e-12);
    }

    #[test]
    fn an_unmeasured_extent_does_not_enforce_the_floor() {
        for extent in [0.0, -1.0, NAN] {
            let detents = Detents::new(&[0.25, 0.75, 1.0]);
            let mut c = DetentController::new(detents, extent).with_rules(band_floor());
            assert_eq!(c.progress(), 0.0);
            c.jump_to(0.1);
            assert_eq!(c.progress(), 0.1);
            c.begin_drag();
            assert_eq!(c.progress(), 0.1);
            c.drag_by(40.0, 1.0);
            assert_eq!(c.progress(), 0.1);
            c.release(3000.0, 1.0, DismissPolicy::Dismissable, SPRING);
            assert!(c.velocity().is_finite());
            assert_eq!(c.progress(), 0.1);
        }
        let detents = Detents::new(&[0.25, 0.75, 1.0]);
        let mut c = DetentController::new(detents, 0.0).with_rules(band_floor());
        c.jump_to(0.1);
        c.set_extent(400.0);
        c.set_rules(band_floor());
        assert_eq!(c.progress(), 0.25);
    }

    #[test]
    fn animate_to_a_detent_index_springs_there() {
        let mut c = sheet();
        c.jump_to(0.25);
        assert_eq!(c.animate_to(DetentTarget::Index(2), SPRING), Some(1.0));
        assert!(c.is_settling());
        settle_from(&mut c, 0);
        assert_eq!(c.progress(), 1.0);
    }

    #[test]
    fn animate_to_resolves_progress_nearest_and_bad_indexes() {
        let mut c = sheet();
        c.jump_to(0.25);
        assert_eq!(c.animate_to(DetentTarget::Progress(0.6), SPRING), Some(0.6));
        let mut c = sheet();
        c.jump_to(0.25);
        for bad in [DetentTarget::Progress(NAN), DetentTarget::Index(9)] {
            assert_eq!(c.animate_to(bad, SPRING), None);
            assert!(!c.is_settling());
            assert_eq!(c.progress(), 0.25);
        }
        c.jump_to(0.6);
        assert_eq!(c.animate_to(DetentTarget::Nearest, SPRING), Some(0.75));
        let mut c = sheet().with_rules(DetentRules::new().with_floor(Floor::LowestDetent));
        c.jump_to(0.25);
        assert_eq!(
            c.animate_to(DetentTarget::Progress(0.0), SPRING),
            Some(0.25)
        );
    }

    #[test]
    fn animate_to_mid_settle_carries_velocity() {
        let mut c = sheet();
        c.jump_to(0.25);
        c.animate_to(DetentTarget::Index(2), SPRING);
        c.advance(at(0));
        c.advance(at(64));
        let v = c.velocity();
        assert!(v > 0.0);
        c.animate_to(DetentTarget::Index(1), SPRING);
        assert!((c.velocity() - v).abs() < 1e-9, "{} vs {v}", c.velocity());
    }

    #[test]
    fn animate_to_ends_a_drag() {
        let mut c = sheet();
        c.begin_drag();
        c.drag_by(-100.0, 1.0);
        assert!(c.is_dragging());
        c.animate_to(DetentTarget::Index(0), SPRING);
        assert!(!c.is_dragging());
        settle_from(&mut c, 0);
        assert_eq!(c.progress(), 0.25);
    }

    #[test]
    fn release_to_springs_to_the_callers_target_with_the_release_velocity() {
        let mut c = sheet();
        c.jump_to(1.0);
        c.begin_drag();
        c.drag_by(150.0, 1.0);
        assert_eq!(
            c.release_to(DetentTarget::Index(0), 800.0, 1.0, SPRING),
            Some(0.25)
        );
        assert!(!c.is_dragging());
        assert!((c.velocity() + 2.0).abs() < 1e-9, "{}", c.velocity());
        settle_from(&mut c, 0);
        assert_eq!(c.progress(), 0.25);
        let mut c = sheet();
        c.begin_drag();
        c.drag_by(-100.0, 1.0);
        let before = c.progress();
        assert_eq!(c.release_to(DetentTarget::Index(9), 0.0, 1.0, SPRING), None);
        assert!(c.is_dragging());
        assert_eq!(c.progress(), before);
    }

    #[test]
    fn a_reduced_release_lands_at_once() {
        let mut c = sheet();
        c.set_reduce_motion(true);
        assert!(c.reduce_motion());
        c.jump_to(1.0);
        c.begin_drag();
        c.drag_by(150.0, 1.0);
        let release = c.release(800.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::SnapTo(0.25));
        assert_eq!(c.progress(), 0.25);
        assert!(!c.is_settling());
        assert!(!c.advance(at(0)));
        c.jump_to(0.5);
        c.begin_drag();
        assert_eq!(
            c.release_to(DetentTarget::Index(1), 0.0, 1.0, SPRING),
            Some(0.75)
        );
        assert_eq!(c.progress(), 0.75);
        assert!(!c.is_settling());
    }

    #[test]
    fn a_reduced_animate_to_lands_at_once() {
        let mut c = sheet();
        c.set_reduce_motion(true);
        assert_eq!(c.animate_to(DetentTarget::Index(1), SPRING), Some(0.75));
        assert_eq!(c.progress(), 0.75);
        assert!(!c.is_settling());
        assert!(!c.advance(at(0)));
    }

    #[test]
    fn reducing_mid_settle_lands_on_the_target() {
        let mut c = sheet();
        c.jump_to(0.25);
        c.animate_to(DetentTarget::Index(2), SPRING);
        c.advance(at(0));
        c.advance(at(32));
        c.set_reduce_motion(true);
        assert_eq!(c.progress(), 1.0);
        assert!(!c.is_settling());
    }

    #[test]
    fn a_reduced_dismiss_still_reports_dismiss() {
        let mut c = sheet();
        c.set_reduce_motion(true);
        c.jump_to(0.05);
        let release = c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING);
        assert_eq!(release, DetentRelease::Dismiss);
        assert!(!c.is_settling());
    }

    #[test]
    fn advance_is_not_needed_at_rest() {
        let run = |idle: bool| {
            let mut c = sheet();
            c.jump_to(0.25);
            c.begin_drag();
            c.drag_by(-150.0, 1.0);
            let release = c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING);
            assert!(matches!(release, DetentRelease::SnapTo(_)));
            let shown = c.progress();
            let (t0, t1) = if idle { (10_000, 10_016) } else { (0, 16) };
            assert!(c.advance(at(t0)));
            assert_eq!(c.progress(), shown);
            c.advance(at(t1));
            c.progress()
        };
        assert_eq!(run(true), run(false));
    }

    #[test]
    fn idle_advances_do_not_age_the_release_clock() {
        let mut c = sheet();
        c.jump_to(0.25);
        for i in 0..50 {
            assert!(!c.advance(at(i * 1000)));
        }
        c.begin_drag();
        c.drag_by(-150.0, 1.0);
        c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING);
        let shown = c.progress();
        assert!(c.advance(at(60_000)));
        assert_eq!(c.progress(), shown);
    }

    fn band() -> DetentRules {
        DetentRules::new().with_overdrag(Overdrag::RubberBand)
    }

    fn dragged_to_nine_tenths(rules: DetentRules) -> DetentController {
        let mut c =
            DetentController::new(Detents::new(&[0.25, 0.75, 1.0]), 400.0).with_rules(rules);
        c.jump_to(1.0);
        c.begin_drag();
        c.drag_by(40.0, 1.0);
        assert!((c.progress() - 0.9).abs() < 1e-12);
        c
    }

    #[test]
    fn changing_detents_mid_drag_keeps_the_height() {
        for rules in [DetentRules::new(), band()] {
            let mut c = dragged_to_nine_tenths(rules);
            c.set_detents(Detents::new(&[0.25, 0.6]), SPRING);
            assert!(c.is_dragging());
            assert!((c.progress() - 0.9).abs() < 1e-12);
        }
    }

    #[test]
    fn a_drag_continues_from_the_re_anchored_height() {
        let mut c = dragged_to_nine_tenths(DetentRules::new());
        c.set_detents(Detents::new(&[0.25, 0.6]), SPRING);
        c.drag_by(80.0, 1.0);
        assert!((c.progress() - 0.8).abs() < 1e-12, "{}", c.progress());
        c.drag_by(-40.0, 1.0);
        assert!(c.progress() <= 0.9 + 1e-12);

        let mut c = dragged_to_nine_tenths(band());
        c.set_detents(Detents::new(&[0.25, 0.6]), SPRING);
        c.drag_by(40.0, 1.0);
        assert!((c.progress() - 0.9).abs() < 1e-12);
        c.drag_by(0.0, 1.0);
        assert!((c.progress() - 0.95).abs() < 1e-12, "{}", c.progress());
        let mut last = c.progress();
        for px in [20.0, 40.0, 60.0, 80.0, 120.0, 160.0] {
            c.drag_by(px, 1.0);
            assert!(c.progress() <= last);
            assert!(last - c.progress() < 0.06);
            last = c.progress();
        }
    }

    #[test]
    fn a_release_after_re_anchoring_lands_on_the_new_set() {
        for rules in [DetentRules::new(), band()] {
            let mut c = dragged_to_nine_tenths(rules);
            c.set_detents(Detents::new(&[0.25, 0.6]), SPRING);
            let release = c.release(0.0, 1.0, DismissPolicy::Dismissable, SPRING);
            assert_eq!(release, DetentRelease::SnapTo(0.6));
            settle_from(&mut c, 0);
            assert_eq!(c.progress(), 0.6);
        }
    }

    #[test]
    fn changing_detents_mid_settle_retargets_without_a_velocity_jump() {
        let mut c = sheet();
        c.jump_to(0.25);
        c.animate_to(DetentTarget::Index(2), SPRING);
        c.advance(at(0));
        c.advance(at(64));
        let v = c.velocity();
        assert!(v > 0.0);
        c.set_detents(Detents::new(&[0.25, 0.5]), SPRING);
        assert!(c.is_settling());
        assert!((c.velocity() - v).abs() < 1e-9);
        settle_from(&mut c, 80);
        assert_eq!(c.progress(), 0.5);
    }

    #[test]
    fn changing_detents_at_rest_settles_onto_the_new_set() {
        let mut c = sheet();
        c.jump_to(0.75);
        c.set_detents(Detents::new(&[0.25, 0.5]), SPRING);
        assert!(c.is_settling());
        settle_from(&mut c, 0);
        assert_eq!(c.progress(), 0.5);

        let mut c = sheet();
        c.set_reduce_motion(true);
        c.jump_to(0.75);
        c.set_detents(Detents::new(&[0.25, 0.5]), SPRING);
        assert!(!c.is_settling());
        assert_eq!(c.progress(), 0.5);

        let mut c = sheet();
        c.jump_to(0.75);
        c.set_detents(Detents::new(&[0.25, 0.75, 1.0]), SPRING);
        assert!(!c.is_settling());
        assert_eq!(c.progress(), 0.75);
        c.jump_to(0.0);
        c.set_detents(Detents::new(&[0.5]), SPRING);
        assert!(!c.is_settling());
        assert_eq!(c.progress(), 0.0);
    }

    #[test]
    fn raising_the_floor_at_rest_lifts_the_sheet() {
        let mut c = sheet().with_rules(DetentRules::new().with_floor(Floor::LowestDetent));
        c.jump_to(0.25);
        c.set_detents(Detents::new(&[0.5, 1.0]), SPRING);
        assert!(c.is_settling());
        settle_from(&mut c, 0);
        assert_eq!(c.progress(), 0.5);
    }

    #[test]
    fn changing_the_extent_mid_drag_keeps_the_pixel_height() {
        let mut c = sheet();
        c.jump_to(0.5);
        c.begin_drag();
        c.drag_by(0.0, 1.0);
        c.set_extent(800.0);
        assert!((c.progress() - 0.25).abs() < 1e-12);
        c.drag_by(-80.0, 1.0);
        assert!((c.progress() - 0.35).abs() < 1e-12, "{}", c.progress());
    }

    #[test]
    fn set_extent_at_rest_is_unchanged() {
        let mut c = sheet();
        c.jump_to(0.5);
        c.set_extent(800.0);
        assert_eq!(c.progress(), 0.5);
        assert_eq!(c.extent(), 800.0);
        c.animate_to(DetentTarget::Index(2), SPRING);
        c.advance(at(0));
        c.advance(at(32));
        let shown = c.progress();
        c.set_extent(400.0);
        assert_eq!(c.progress(), shown);
    }
}
