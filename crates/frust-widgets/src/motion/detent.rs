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

use frust_core::{AnimationController, FrameTime, SpringDesc};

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
        let clamped = raw.max(lo).min(hi);
        if rules.overdrag == Overdrag::Clamp || !raw.is_finite() {
            return Some(clamped);
        }
        if raw > hi {
            return Some(hi + (raw - hi) * OVERSCROLL_RESISTANCE);
        }
        if raw < lo && rules.floor == Floor::LowestDetent {
            return Some((lo - (lo - raw) * OVERSCROLL_RESISTANCE).max(0.0));
        }
        Some(clamped)
    }

    /// The unresisted drag origin that [`drag_to_with`](Self::drag_to_with)
    /// shows as `shown` after no travel: the inverse of its resistance.
    #[cfg_attr(not(test), allow(dead_code))]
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

/// A headless detent driver: a drag scrubs progress; a release resolves
/// through [`Detents`] and springs to the target from the release velocity
/// (unclamped, so an under-damped [`SpringDesc`] overshoots before landing).
///
/// A grab mid-settle leaves no dead zone for any spring:
/// [`begin_drag`](Self::begin_drag) clamps an overshoot into `0.0..=` the
/// furthest target and places the controller there in the same step, so a grab
/// during an overshoot snaps by the overshoot at grab time and the drag that
/// follows moves from there.
///
/// [`release`](Self::release) takes px/s along the axis (positive toward
/// growing coordinates) on the raw input clock (`PaintCtx::input_time`) and
/// converts it to progress/s as `-close_sign * velocity_px_s / extent`: a flick
/// toward the closing edge lowers progress. [`advance`](Self::advance) takes
/// the animation clock (`PaintCtx::frame_time`); the two agree at time scale
/// `1.0` (see [`AnimationController::spring_to_with_velocity`]).
///
/// **Provisional**: these clock and sign conventions stand until the first
/// in-tree consumer drives this controller, and may change with it.
#[derive(Clone, Debug)]
pub struct DetentController {
    detents: Detents,
    extent: f64,
    anim: AnimationController,
    drag_from: f64,
    fling_velocity: f64,
}

impl DetentController {
    /// A controller resting closed, at `0.0`, over a panel `extent` px thick.
    pub fn new(detents: Detents, extent: f64) -> Self {
        DetentController {
            detents,
            extent,
            // Zero duration: `animate_to` is then an instant placement.
            anim: AnimationController::new(Duration::ZERO),
            drag_from: 0.0,
            fling_velocity: DEFAULT_FLING_VELOCITY,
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

    /// The detents this controller resolves against.
    pub fn detents(&self) -> &Detents {
        &self.detents
    }

    /// The panel's extent along its slide axis, in logical px.
    pub fn extent(&self) -> f64 {
        self.extent
    }

    /// Update the extent after a relayout.
    pub fn set_extent(&mut self, extent: f64) {
        self.extent = extent;
    }

    /// The current progress.
    pub fn progress(&self) -> f64 {
        self.anim.value()
    }

    /// The rate of change of progress, in progress units per second.
    pub fn velocity(&self) -> f64 {
        self.anim.velocity()
    }

    /// Whether a release's spring is still running.
    pub fn is_settling(&self) -> bool {
        self.anim.is_animating()
    }

    /// Rest at `progress` (clamped to `0.0..=1.0`, non-finite ignored) at once.
    ///
    /// [`progress`](Self::progress) reflects the call immediately; no
    /// [`advance`](Self::advance) is needed for it to change.
    pub fn jump_to(&mut self, progress: f64) {
        if progress.is_finite() {
            self.anim.stop();
            self.anim.animate_to(progress);
        }
    }

    /// Start a drag: halt any settle where it is and record the start progress.
    ///
    /// A progress outside `0.0..=` the furthest target (an under-damped
    /// spring's overshoot) is clamped into it, and the controller is placed
    /// there in the same step: the drag then starts from what
    /// [`progress`](Self::progress) shows, so its first move is not swallowed
    /// by the gap [`Detents::drag_to`]'s bound would otherwise open up.
    pub fn begin_drag(&mut self) {
        self.anim.stop();
        let progress = self.progress();
        let from = progress.max(0.0).min(self.detents.furthest(self.extent));
        if from != progress {
            self.jump_to(from);
        }
        self.drag_from = self.progress();
    }

    /// Scrub by `delta_px` of total travel since [`begin_drag`](Self::begin_drag)
    /// ([`Detents::drag_to`]).
    ///
    /// Like [`jump_to`](Self::jump_to), the new [`progress`](Self::progress) is
    /// visible at once: the drag does not wait for [`advance`](Self::advance).
    pub fn drag_by(&mut self, delta_px: f64, close_sign: f64) {
        let next = self
            .detents
            .drag_to(self.drag_from, delta_px, close_sign, self.extent);
        if let Some(progress) = next {
            self.jump_to(progress);
        }
    }

    /// Release at `velocity_px_s`, flinging from
    /// [`fling_velocity`](Self::fling_velocity). `SnapTo` starts `spring` at
    /// the converted velocity.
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
        let target = self.detents.release_target(
            self.progress(),
            velocity_px_s,
            close_sign,
            self.extent,
            self.fling_velocity,
        );
        let release = self.detents.settle(target, policy, self.extent);
        match release {
            DetentRelease::SnapTo(target) => {
                let velocity = -close_sign * velocity_px_s / self.extent;
                let velocity = if velocity.is_finite() { velocity } else { 0.0 };
                self.anim.spring_to_with_velocity(target, velocity, spring);
            }
            DetentRelease::Dismiss => self.anim.stop(),
        }
        release
    }

    /// Advance a settle to `now`; `true` while it still owes a frame.
    ///
    /// Only the post-release spring (from [`release`](Self::release) with
    /// [`DetentRelease::SnapTo`]) is driven here. [`jump_to`](Self::jump_to)
    /// and [`drag_by`](Self::drag_by) already update
    /// [`progress`](Self::progress), so a drag never needs `advance` to show.
    pub fn advance(&mut self, now: FrameTime) -> bool {
        self.anim.advance(now)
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
}
