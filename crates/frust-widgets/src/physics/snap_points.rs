//! [`SnapPoints`] — a release settles on one of an arbitrary, unevenly spaced
//! list of scroll offsets: the sibling of [`PageSnap`](super::page_snap::PageSnap)
//! for items of unequal extent.
//!
//! **Direction rule:** a fling never settles behind its release in the fling
//! direction. It lands on the offset nearest where the parent's fling would
//! rest when that offset is ahead, else on the next offset ahead; with no
//! offset ahead it is handed to the parent physics and rests where the parent
//! would, within range. A release with no fling direction takes the nearest
//! offset, except past the last offset (or before the first) and inside the
//! range, where it stays put — so the tail of a first or last item longer
//! than the viewport can rest in view. A long item between other items still
//! snaps to its neighbours' offsets. The exact thresholds are on
//! [`SnapPoints::create_ballistic_simulation`].
//!
//! The offsets live in a cloneable [`SnapOffsets`] handle, so a widget or an
//! app rewrites them after layout and the next release reads the new list.
//! Like `PageSnap`, it overrides only [`ScrollPhysics::create_ballistic_simulation`]
//! and walks every other method up the [`chain`](SnapPoints::chain) to its
//! parent, [`default_physics`] unless one is named. Physics composition:
//! `docs/WIDGETS_ARCHITECTURE.md` § Scroll Physics.

use std::cell::RefCell;
use std::rc::Rc;

use super::simulation::ScrollSpringSimulation;
use super::{ScrollMetrics, ScrollPhysics, Simulation, default_physics};

/// Two offsets closer than this (px) are one snap point; the lower one is kept.
pub const SNAP_MERGE_EPSILON_PX: f64 = 0.5;

/// How far ahead (s) the parent's fling is sampled to find where it would
/// rest; long enough for every shipped parent simulation to have settled.
const PROJECTION_HORIZON_SECS: f64 = 60.0;

/// The shared, rewritable list of offsets a [`SnapPoints`] snaps to. Clones
/// share one list; it is kept sorted ascending, finite and merged.
#[derive(Clone, Debug, Default)]
pub struct SnapOffsets(Rc<RefCell<Vec<f64>>>);

impl SnapOffsets {
    /// An empty handle: a [`SnapPoints`] over it scrolls like its parent.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the list. Non-finite values are dropped, the rest sorted
    /// ascending, and values within [`SNAP_MERGE_EPSILON_PX`] merged.
    pub fn set(&self, offsets: impl IntoIterator<Item = f64>) {
        let mut sorted: Vec<f64> = offsets.into_iter().filter(|o| o.is_finite()).collect();
        sorted.sort_by(f64::total_cmp);
        let mut merged: Vec<f64> = Vec::with_capacity(sorted.len());
        for offset in sorted {
            if merged
                .last()
                .is_none_or(|last| offset - last > SNAP_MERGE_EPSILON_PX)
            {
                merged.push(offset);
            }
        }
        *self.0.borrow_mut() = merged;
    }

    /// A copy of the current list.
    pub fn get(&self) -> Vec<f64> {
        self.0.borrow().clone()
    }

    /// Whether the list holds no offset.
    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    /// The offset nearest `x`; an exact tie takes the higher one.
    pub(crate) fn nearest(&self, x: f64) -> Option<f64> {
        let list = self.0.borrow();
        let mut best: Option<f64> = None;
        for &offset in list.iter() {
            // Ascending order, so `<=` lets the later (higher) offset win a tie.
            if best.is_none_or(|b| (offset - x).abs() <= (b - x).abs()) {
                best = Some(offset);
            }
        }
        best
    }

    /// A new, unshared handle holding this list clamped to `[min, max]` (and
    /// merged again, so offsets past an edge become one candidate on it).
    fn clamped(&self, min: f64, max: f64) -> SnapOffsets {
        let clamped = SnapOffsets::new();
        clamped.set(self.0.borrow().iter().map(|o| o.clamp(min, max)));
        clamped
    }
}

/// Snap a release onto the nearest offset of a [`SnapOffsets`] list.
#[derive(Debug)]
pub struct SnapPoints {
    offsets: SnapOffsets,
    parent: Rc<dyn ScrollPhysics>,
}

impl SnapPoints {
    /// Snap to `offsets`, parented on [`default_physics`].
    pub fn new(offsets: SnapOffsets) -> Self {
        Self {
            offsets,
            parent: default_physics(),
        }
    }

    /// Chain `parent` behind this physics, replacing the default parent — the
    /// module-wide composition convention ([`ScrollPhysics`]' *Chaining*).
    pub fn chain(self, parent: impl ScrollPhysics + 'static) -> Self {
        self.chain_shared(Rc::new(parent))
    }

    /// [`chain`](Self::chain) over an already shared parent.
    pub(crate) fn chain_shared(self, parent: Rc<dyn ScrollPhysics>) -> Self {
        Self {
            offsets: self.offsets,
            parent,
        }
    }

    /// Where the parent's fling would rest, clamped to the range; the release
    /// position when the parent builds nothing or the sample is non-finite.
    fn projected_rest(&self, metrics: &ScrollMetrics, velocity: f64) -> f64 {
        let (min, max) = (metrics.min_scroll_extent, metrics.max_scroll_extent);
        self.parent
            .create_ballistic_simulation(metrics, velocity)
            .map(|sim| sim.x(PROJECTION_HORIZON_SECS))
            .filter(|x| x.is_finite())
            .map_or(metrics.pixels, |x| x.clamp(min, max))
    }
}

impl ScrollPhysics for SnapPoints {
    fn parent(&self) -> Option<&dyn ScrollPhysics> {
        Some(self.parent.as_ref())
    }

    /// A spring from the release onto the chosen offset, or the parent's
    /// motion where no offset may be chosen. An out-of-range release, an
    /// empty list or an unusable range is the parent's outright. Otherwise,
    /// over the list clamped to the range, with `d` the distance tolerance:
    ///
    /// - **A slow release** (speed at most the velocity tolerance) springs to
    ///   the nearest offset — unless it lies more than `d` past the last
    ///   offset or before the first, where it stays put (the parent's motion):
    ///   the tail of a long first or last item rests in view, while a long
    ///   item between others still snaps to its neighbours' offsets.
    /// - **A fling** springs to the offset nearest the parent's projected
    ///   rest when that offset lies more than `d` ahead of the release in the
    ///   fling direction, else to the first offset that does. When no offset
    ///   lies ahead it is the parent's motion, so it never settles behind its
    ///   release.
    ///
    /// Every in-range release is owned (never `None`): where the parent's
    /// motion is taken and the parent builds nothing, a simulation already at
    /// rest on the release is returned, so a surface never falls through to
    /// its legacy fling.
    fn create_ballistic_simulation(
        &self,
        metrics: &ScrollMetrics,
        velocity: f64,
    ) -> Option<Box<dyn Simulation>> {
        let parent = || self.parent.create_ballistic_simulation(metrics, velocity);
        let (min, max) = (metrics.min_scroll_extent, metrics.max_scroll_extent);
        // `f64::clamp` panics on a NaN or inverted range.
        let usable_range = matches!(min.partial_cmp(&max), Some(o) if o.is_le());
        if metrics.out_of_range() || !usable_range {
            return parent();
        }
        let candidates = self.offsets.clamped(min, max);
        let list = candidates.get();
        let (Some(&first), Some(&last)) = (list.first(), list.last()) else {
            return parent();
        };
        let pixels = metrics.pixels;
        let tol = self.tolerance_for(metrics);
        let target = if velocity.abs() <= tol.velocity {
            let outside = pixels > last + tol.distance || pixels < first - tol.distance;
            (!outside).then(|| candidates.nearest(pixels)).flatten()
        } else {
            let nearest = candidates.nearest(self.projected_rest(metrics, velocity));
            if velocity > 0.0 {
                let ahead = pixels + tol.distance;
                nearest
                    .filter(|&t| t > ahead)
                    .or_else(|| list.iter().copied().find(|&o| o > ahead))
            } else {
                let ahead = pixels - tol.distance;
                nearest
                    .filter(|&t| t < ahead)
                    .or_else(|| list.iter().rev().copied().find(|&o| o < ahead))
            }
        };
        let spring = |target: f64, velocity: f64| -> Box<dyn Simulation> {
            Box::new(ScrollSpringSimulation::new(
                self.spring(),
                pixels,
                target,
                velocity,
                tol,
            ))
        };
        match target {
            Some(target) => Some(spring(target, velocity)),
            None => parent().or_else(|| Some(spring(pixels, 0.0))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::parity::{Bouncing, Clamping};

    const OFFSETS: [f64; 6] = [0.0, 70.0, 190.0, 240.0, 520.0, 1000.0];

    fn metrics(pixels: f64) -> ScrollMetrics {
        ScrollMetrics {
            pixels,
            min_scroll_extent: 0.0,
            max_scroll_extent: 1000.0,
            viewport_dimension: 300.0,
            device_pixel_ratio: 1.0,
        }
    }

    /// The settle position of the simulation `physics` builds, far in the
    /// future; `None` when it builds nothing.
    fn settle(physics: &SnapPoints, pixels: f64, velocity: f64) -> Option<f64> {
        let sim = physics.create_ballistic_simulation(&metrics(pixels), velocity)?;
        Some(sim.x(100.0))
    }

    fn handle(offsets: &[f64]) -> SnapOffsets {
        let h = SnapOffsets::new();
        h.set(offsets.iter().copied());
        h
    }

    fn snap() -> SnapPoints {
        SnapPoints::new(handle(&OFFSETS)).chain(Bouncing::new())
    }

    fn velocity_tolerance(p: &SnapPoints) -> f64 {
        p.tolerance_for(&metrics(0.0)).velocity
    }

    #[test]
    fn a_slow_release_takes_the_nearest_offset() {
        let p = snap();
        let slow = velocity_tolerance(&p) * 0.5;
        for v in [0.0, slow, -slow] {
            assert_eq!(settle(&p, 100.0, v), Some(70.0), "v {v}");
            assert_eq!(settle(&p, 140.0, v), Some(190.0), "v {v}");
            assert_eq!(settle(&p, 400.0, v), Some(520.0), "v {v}");
            assert_eq!(settle(&p, 760.0, v), Some(1000.0), "v {v}");
        }
        // An exact tie takes the higher offset.
        assert_eq!(settle(&p, 215.0, 0.0), Some(240.0));
        let sim = p
            .create_ballistic_simulation(&metrics(190.0), 0.0)
            .expect("an in-range release is owned");
        assert!(sim.is_done(0.0));
        assert_eq!(sim.x(0.0), 190.0);
    }

    #[test]
    fn a_fling_lands_on_the_offset_nearest_the_projected_rest() {
        let p = snap();
        let bouncing = Bouncing::new();
        for (px, v) in [
            (0.0, 900.0),
            (70.0, 1500.0),
            (1000.0, -1200.0),
            (300.0, 600.0),
        ] {
            let rest = bouncing
                .create_ballistic_simulation(&metrics(px), v)
                .expect("a fling")
                .x(PROJECTION_HORIZON_SECS);
            let expected = handle(&OFFSETS).nearest(rest.clamp(0.0, 1000.0));
            assert_eq!(settle(&p, px, v), expected, "px {px} v {v} rest {rest}");
        }
        // A strong fling skips past the neighbouring offsets.
        let far = settle(&p, 0.0, 3000.0).expect("owned");
        assert!(far >= 520.0, "landed at {far}");
    }

    #[test]
    fn a_fling_never_settles_behind_its_direction() {
        for p in [
            snap(),
            SnapPoints::new(handle(&OFFSETS)).chain(Clamping::new()),
        ] {
            // Faster than the tolerance, slower than the parent's min fling:
            // the parent builds nothing, so the projection is the release.
            let weak = velocity_tolerance(&p) * 1.5;
            let forward = settle(&p, 190.0, weak).expect("owned");
            assert!(forward >= 240.0, "forward landed at {forward}");
            let back = settle(&p, 190.0, -weak).expect("owned");
            assert!(back <= 70.0, "backward landed at {back}");
            for (px, v) in [(200.0, 300.0), (230.0, -300.0), (600.0, 150.0)] {
                let x = settle(&p, px, v).expect("owned");
                assert!(
                    (x - px) * v.signum() > 0.0,
                    "px {px} v {v} settled behind at {x}"
                );
            }
            // At the range edge a fling has nowhere to go and is absorbed.
            assert_eq!(settle(&p, 1000.0, 2000.0), Some(1000.0));
            assert_eq!(settle(&p, 0.0, -2000.0), Some(0.0));
        }
    }

    /// Metrics over `[0, max]` in the 300 px window.
    fn metrics_to(pixels: f64, max: f64) -> ScrollMetrics {
        ScrollMetrics {
            max_scroll_extent: max,
            ..metrics(pixels)
        }
    }

    /// [`settle`] over `[0, max]`.
    fn settle_to(physics: &SnapPoints, pixels: f64, max: f64, velocity: f64) -> Option<f64> {
        let sim = physics.create_ballistic_simulation(&metrics_to(pixels, max), velocity)?;
        Some(sim.x(100.0))
    }

    /// Where `parent` alone rests a release over `[0, max]`: the release
    /// position when it builds nothing.
    fn parent_rest(parent: &dyn ScrollPhysics, pixels: f64, max: f64, velocity: f64) -> f64 {
        parent
            .create_ballistic_simulation(&metrics_to(pixels, max), velocity)
            .map_or(pixels, |sim| sim.x(100.0))
    }

    #[test]
    fn a_forward_fling_with_no_snap_point_ahead_does_not_reverse() {
        // Start snap, no end padding, one 400 px item in the 300 px window:
        // the range is [0, 100] and the only snap offset is 0.
        let parents: [Rc<dyn ScrollPhysics>; 2] =
            [Rc::new(Bouncing::new()), Rc::new(Clamping::new())];
        for parent in parents {
            let p = SnapPoints::new(handle(&[0.0])).chain_shared(Rc::clone(&parent));
            let weak = velocity_tolerance(&p) * 1.5;
            for v in [weak, 400.0, 1500.0, 6000.0] {
                let x = settle_to(&p, 50.0, 100.0, v).expect("an in-range release is owned");
                assert!(x >= 50.0, "v {v}: released at 50, pulled back to {x}");
                let rest = parent_rest(parent.as_ref(), 50.0, 100.0, v);
                assert!(
                    (x - rest).abs() < 1e-6,
                    "v {v}: rests at {x}, parent at {rest}"
                );
            }
            // A fling released past the last of several offsets is the same.
            let p = SnapPoints::new(handle(&OFFSETS[..4])).chain_shared(Rc::clone(&parent));
            let x = settle(&p, 300.0, 900.0).expect("owned");
            assert!(x >= 300.0, "released at 300, pulled back to {x}");
        }
    }

    #[test]
    fn a_backward_fling_with_no_snap_point_behind_does_not_reverse() {
        // End snap over the same one 400 px item: the only offset is 100.
        let parents: [Rc<dyn ScrollPhysics>; 2] =
            [Rc::new(Bouncing::new()), Rc::new(Clamping::new())];
        for parent in parents {
            let p = SnapPoints::new(handle(&[100.0])).chain_shared(Rc::clone(&parent));
            let weak = velocity_tolerance(&p) * 1.5;
            for v in [-weak, -400.0, -1500.0, -6000.0] {
                let x = settle_to(&p, 50.0, 100.0, v).expect("an in-range release is owned");
                assert!(x <= 50.0, "v {v}: released at 50, pushed on to {x}");
                let rest = parent_rest(parent.as_ref(), 50.0, 100.0, v);
                assert!(
                    (x - rest).abs() < 1e-6,
                    "v {v}: rests at {x}, parent at {rest}"
                );
            }
            let p = SnapPoints::new(handle(&OFFSETS[2..])).chain_shared(Rc::clone(&parent));
            let x = settle(&p, 150.0, -900.0).expect("owned");
            assert!(x <= 150.0, "released at 150, pushed on to {x}");
        }
    }

    #[test]
    fn a_slow_release_past_the_last_snap_point_stays_put() {
        let p = SnapPoints::new(handle(&[0.0])).chain(Bouncing::new());
        let slow = velocity_tolerance(&p) * 0.5;
        for v in [0.0, slow, -slow] {
            // The tail of the 400 px item rests in view.
            assert_eq!(settle_to(&p, 80.0, 100.0, v), Some(80.0), "v {v}");
            assert_eq!(settle_to(&p, 100.0, 100.0, v), Some(100.0), "v {v}");
        }
        let sim = p
            .create_ballistic_simulation(&metrics_to(80.0, 100.0), 0.0)
            .expect("an in-range release is owned");
        assert!(sim.is_done(0.0));
        // Before the first offset is the mirror case.
        let p = SnapPoints::new(handle(&[100.0])).chain(Bouncing::new());
        assert_eq!(settle_to(&p, 20.0, 100.0, 0.0), Some(20.0));
        // Between the first and last offsets a slow release still snaps.
        let p = SnapPoints::new(handle(&[0.0, 60.0])).chain(Bouncing::new());
        assert_eq!(settle_to(&p, 20.0, 100.0, 0.0), Some(0.0));
        assert_eq!(settle_to(&p, 40.0, 100.0, 0.0), Some(60.0));
        assert_eq!(settle_to(&p, 90.0, 100.0, 0.0), Some(90.0));
    }

    #[test]
    fn targets_clamp_to_the_range_and_merge_duplicates() {
        let h = handle(&[-50.0, 300.0, 300.3, 1200.0, 1500.0]);
        assert_eq!(h.get(), vec![-50.0, 300.0, 1200.0, 1500.0]);
        assert_eq!(h.clamped(0.0, 1000.0).get(), vec![0.0, 300.0, 1000.0]);
        let p = SnapPoints::new(h).chain(Bouncing::new());
        assert_eq!(settle(&p, 20.0, 0.0), Some(0.0));
        assert_eq!(settle(&p, 900.0, 0.0), Some(1000.0));
        assert_eq!(settle(&p, 980.0, 5000.0), Some(1000.0));
        assert_eq!(settle(&p, 290.0, -5000.0), Some(0.0));
    }

    #[test]
    fn an_empty_handle_defers_to_the_parent() {
        let p = SnapPoints::new(SnapOffsets::new()).chain(Bouncing::new());
        let bouncing = Bouncing::new();
        assert!(
            p.create_ballistic_simulation(&metrics(190.0), 0.0)
                .is_none()
        );
        let m = metrics(190.0);
        let a = p.create_ballistic_simulation(&m, 2000.0).expect("sim");
        let b = bouncing
            .create_ballistic_simulation(&m, 2000.0)
            .expect("sim");
        for t in [0.0, 0.1, 0.5, 2.0, 10.0] {
            assert_eq!(a.x(t), b.x(t), "x({t})");
            assert_eq!(a.dx(t), b.dx(t), "dx({t})");
        }
    }

    #[test]
    fn an_overscrolled_release_is_the_parents() {
        let p = snap();
        let bouncing = Bouncing::new();
        for px in [1030.0, -30.0] {
            let m = metrics(px);
            let a = p.create_ballistic_simulation(&m, 0.0).expect("sim");
            let b = bouncing.create_ballistic_simulation(&m, 0.0).expect("sim");
            for t in [0.0, 0.05, 0.2, 0.6, 3.0] {
                assert_eq!(a.x(t), b.x(t), "px {px} x({t})");
                assert_eq!(a.dx(t), b.dx(t), "px {px} dx({t})");
            }
        }
    }

    #[test]
    fn set_drops_non_finite_and_sorts() {
        let h = handle(&[
            520.0,
            f64::NAN,
            70.0,
            f64::INFINITY,
            0.0,
            f64::NEG_INFINITY,
            190.0,
        ]);
        assert_eq!(h.get(), vec![0.0, 70.0, 190.0, 520.0]);
        assert!(!h.is_empty());
        h.set([f64::NAN]);
        assert!(h.is_empty());
        assert_eq!(h.nearest(10.0), None);
        // Merging compares with the kept value, so a run of close values
        // does not drift: 0.4 joins 0.0, 0.8 is its own point.
        h.set([0.8, 0.0, 0.4]);
        assert_eq!(h.get(), vec![0.0, 0.8]);
    }

    #[test]
    fn updating_the_handle_changes_the_next_release() {
        let h = handle(&OFFSETS);
        let p = SnapPoints::new(h.clone()).chain(Bouncing::new());
        assert_eq!(settle(&p, 400.0, 0.0), Some(520.0));
        h.set([0.0, 380.0, 1000.0]);
        assert_eq!(settle(&p, 400.0, 0.0), Some(380.0));
        h.set([]);
        assert!(
            settle(&p, 400.0, 0.0).is_none(),
            "an emptied handle is the parent's"
        );
    }

    #[test]
    fn chains_every_other_method_to_the_parent() {
        let p = snap();
        let bouncing = Bouncing::new();
        let m = metrics(990.0);
        assert!(p.parent().is_some());
        assert_eq!(
            p.apply_physics_to_user_offset(&m, 25.0),
            bouncing.apply_physics_to_user_offset(&m, 25.0)
        );
        assert_eq!(
            p.apply_boundary_conditions(&m, 1030.0),
            bouncing.apply_boundary_conditions(&m, 1030.0)
        );
        assert_eq!(
            p.should_accept_user_offset(&m),
            bouncing.should_accept_user_offset(&m)
        );
        assert_eq!(p.carried_momentum(800.0), bouncing.carried_momentum(800.0));
        assert_eq!(p.min_fling_velocity(), bouncing.min_fling_velocity());
        assert_eq!(p.max_fling_velocity(), bouncing.max_fling_velocity());
        assert_eq!(p.tolerance_for(&m), bouncing.tolerance_for(&m));
        assert_eq!(p.spring(), bouncing.spring());
        let clamped = SnapPoints::new(handle(&OFFSETS)).chain(Clamping::new());
        assert_eq!(
            clamped.apply_boundary_conditions(&m, 1030.0),
            Clamping::new().apply_boundary_conditions(&m, 1030.0)
        );
        // The default parent is the platform default physics.
        let default = SnapPoints::new(SnapOffsets::new());
        assert_eq!(
            default.min_fling_velocity(),
            default_physics().min_fling_velocity()
        );
    }
}
