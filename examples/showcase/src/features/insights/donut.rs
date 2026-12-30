//! The allocation ring of the Insights tab.

use std::f64::consts::{FRAC_PI_2, TAU};

use frust::kurbo::{BezPath, Point, Size};
use frust::peniko::Brush;
use frust::{
    Align, Alignment, Color, Component, CrossAxisAlignment, Get, MainAxisAlignment, RwSignal, Set,
    SizedBox, View, canvas, column, component, ignore_pointer, semantics, stack, text,
};
use frust_charts::{angle_of, sector_path, sweep_contains};

use crate::data::format::{usd, whole_percent};
use crate::data::models::Slice;
use crate::theme;

/// The ring's box.
const SIDE: f64 = 236.0;
const CENTER: Point = Point::new(SIDE / 2.0, SIDE / 2.0);
/// The radius of the ring's middle line.
const RADIUS: f64 = 96.0;
const WIDTH: f64 = 24.0;
const SELECTED_WIDTH: f64 = 32.0;
/// How strong a segment that is not selected is.
const FADED: f32 = 0.55;
/// What each end of a segment leaves free, in radians.
const END_GAP: f64 = 0.014;
/// The ring takes taps this wide, more than it is drawn.
const TOUCH_WIDTH: f64 = 44.0;

/// The allocation's slices as a ring, with the selected one's share, name and
/// value in the middle. A tap on a segment selects it.
///
/// Canvas and not `pie_chart`, which gives every section one thickness and
/// takes no taps. A screen reader selects with the pills under the ring.
#[derive(Clone, Debug)]
pub struct Donut {
    /// The slices, clockwise from the top. Together they are the whole ring.
    pub slices: Vec<Slice>,
    /// The index in `slices` of the selected slice.
    pub selected: RwSignal<usize>,
}

impl Component for Donut {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let slices = &self.slices;
        let chosen = self.selected.get();
        let slice = &slices[chosen];
        let ring = (0..slices.len()).fold(stack(), |ring, index| {
            ring.child(component(Segment {
                index,
                color: slices[index].color,
                arc: Arc::of(slices, index),
                selected: self.selected,
            }))
        });
        SizedBox(Some(SIDE), Some(SIDE)).child(
            stack()
                .child(semantics(ring).hidden(true))
                .child(ignore_pointer(Align(
                    Alignment::CENTER,
                    column()
                        .main_axis(MainAxisAlignment::Center)
                        .cross_axis(CrossAxisAlignment::Center)
                        .child(
                            text(whole_percent(fraction(slices, chosen)))
                                .style(theme::SHARE.style(theme::TEXT)),
                        )
                        .child(text(slice.name).style(theme::CHANGE.style(theme::TEXT)))
                        .child(
                            text(usd(slice.value)).style(theme::CAPTION.style(theme::TEXT_MUTED)),
                        ),
                ))),
        )
    }
}

/// One part of the ring. Its canvas is the whole box, but only its own part of
/// the ring takes a tap.
struct Segment {
    index: usize,
    color: Color,
    arc: Arc,
    selected: RwSignal<usize>,
}

impl Component for Segment {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (index, selected) = (self.index, self.selected);
        let (color, arc) = (self.color, self.arc);
        let on = selected.get() == index;
        canvas(move |scene, _, _| {
            let (width, alpha) = if on {
                (SELECTED_WIDTH, 1.0)
            } else {
                (WIDTH, FADED)
            };
            let color = color.with_alpha(alpha);
            scene.fill_path(Point::ZERO, &arc.shape(width), &Brush::Solid(color));
        })
        .size(Size::new(SIDE, SIDE))
        .repaint_key(on)
        .on_hit(move |point, _| arc.takes(point))
        .on_tap(move |_: &mut ()| selected.set(index))
    }
}

/// Slice `index`'s part of what all the slices are worth, `0.0..=1.0`.
fn fraction(slices: &[Slice], index: usize) -> f64 {
    let whole: f64 = slices.iter().map(|slice| slice.value).sum();
    slices[index].value / whole
}

/// A slice's part of the full turn, clockwise from the top, in radians.
#[derive(Clone, Copy, Debug)]
struct Arc {
    start: f64,
    sweep: f64,
}

impl Arc {
    fn of(slices: &[Slice], index: usize) -> Self {
        let before: f64 = (0..index).map(|slice| fraction(slices, slice)).sum();
        Self {
            start: before * TAU - FRAC_PI_2,
            sweep: fraction(slices, index) * TAU,
        }
    }

    /// Its part of a ring `width` wide: empty when the gaps leave nothing of it.
    fn shape(self, width: f64) -> BezPath {
        sector_path(
            CENTER,
            RADIUS - width / 2.0,
            RADIUS + width / 2.0,
            self.start + END_GAP,
            (self.sweep - 2.0 * END_GAP).max(0.0),
            0.0,
        )
    }

    fn takes(self, point: Point) -> bool {
        (point.distance(CENTER) - RADIUS).abs() <= TOUCH_WIDTH / 2.0
            && sweep_contains(self.start, self.sweep, angle_of(point, CENTER))
    }
}

#[cfg(test)]
mod tests {
    use frust::GetUntracked;
    use frust::testing::{Tester, TesterOptions};
    use frust_charts::point_on_circle;

    use super::*;
    use crate::data::mock::ALLOCATION;

    #[test]
    fn the_segments_sum_to_a_full_turn_from_the_top() {
        let arcs: Vec<Arc> = (0..ALLOCATION.len())
            .map(|index| Arc::of(&ALLOCATION, index))
            .collect();
        assert_eq!(arcs[0].start, -FRAC_PI_2);
        for pair in arcs.windows(2) {
            assert!((pair[0].start + pair[0].sweep - pair[1].start).abs() < 1e-9);
        }
        let turn: f64 = arcs.iter().map(|arc| arc.sweep).sum();
        assert!((turn - TAU).abs() < 1e-6, "{turn}");
    }

    #[test]
    fn a_slice_of_nothing_draws_nothing() {
        for sweep in [0.0, END_GAP] {
            let arc = Arc { start: 1.0, sweep };
            assert!(arc.shape(WIDTH).elements().is_empty(), "{sweep}");
        }
    }

    #[test]
    fn the_selected_segment_is_thicker_than_the_others() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(SIDE, SIDE), &options, || {
            let selected = RwSignal::new(0);
            (selected, move |_: &mut RwSignal<usize>| {
                component(Donut {
                    slices: ALLOCATION.to_vec(),
                    selected,
                })
            })
        });
        for index in [0, 3] {
            tester.state().set(index);
            tester.pump_and_settle();
            let radii: Vec<f64> = tester
                .scene()
                .commands()
                .iter()
                .filter_map(|command| match command {
                    frust_scene::Command::Path { path, .. } => Some(path),
                    _ => None,
                })
                .map(|path| {
                    let ends = path.elements().iter().filter_map(|el| el.end_point());
                    ends.map(|end| end.distance(CENTER)).fold(0.0, f64::max)
                })
                .collect();
            assert_eq!(radii.len(), ALLOCATION.len());
            for (segment, radius) in radii.into_iter().enumerate() {
                let expected = if segment == index { 112.0 } else { 108.0 };
                assert!((radius - expected).abs() < 1e-6, "{segment}: {radius}");
            }
        }
    }

    #[test]
    fn a_tap_on_the_ring_selects_the_segment_under_it() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(SIDE, SIDE), &options, || {
            let selected = RwSignal::new(0);
            (selected, move |_: &mut RwSignal<usize>| {
                component(Donut {
                    slices: ALLOCATION.to_vec(),
                    selected,
                })
            })
        });
        tester.pump_and_settle();
        for index in [3, 0, 4, 1, 2] {
            let arc = Arc::of(&ALLOCATION, index);
            let middle = arc.start + arc.sweep / 2.0;
            // The outer half of the touch band, past the drawn ring.
            tester.tap(point_on_circle(CENTER, RADIUS + 20.0, middle));
            tester.pump_and_settle();
            assert_eq!(tester.state().get_untracked(), index);
        }
        tester.tap(CENTER);
        assert_eq!(tester.state().get_untracked(), 2, "the hole is no button");
    }
}
