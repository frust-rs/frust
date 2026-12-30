//! The value-over-time chart of the Portfolio tab and the asset sheet.

use frust::authoring::scene::{StrokeCap, StrokeJoin, StrokeStyle};
use frust::authoring::{DashPattern, PaintScene};
use frust::kurbo::{BezPath, Circle, Line, Point, Shape, Size};
use frust::peniko::{Brush, Gradient};
use frust::{
    Color, Component, EdgeInsets, Get, GetUntracked, Padding, RwSignal, Set, SizedBox, View,
    canvas, stack,
};
use frust_charts::{ScrubSample, Series, SeriesStyle, Tone as ToneScale, YDomain, time_series};

use crate::data::models::PricePath;
use crate::theme;

/// The chart's height on the Portfolio tab.
pub const PORTFOLIO_HEIGHT: f64 = 190.0;
/// The chart's height in the asset sheet.
pub const ASSET_HEIGHT: f64 = 200.0;

/// The space after the line's end, where its dot has room.
const INSET_RIGHT: f64 = 14.0;
/// The space over the highest and under the lowest value.
const INSET_Y: f64 = 14.0;
const LINE_WIDTH: f32 = 2.0;
/// The area's strength at the chart's top and bottom edge, and at the base line.
const AREA_EDGE: f32 = 0.42;
const AREA_BASE: f32 = 0.06;
const DOT_RADIUS: f64 = 4.5;
const HALO_RADIUS: f64 = 9.0;
const HALO_ALPHA: f32 = 0.25;
const BASE_WIDTH: f64 = 1.0;
const BASE_DASH: DashPattern = DashPattern::new(3.0, 4.0);

/// A price path as a line, as wide as it is allowed to be and `height` high.
///
/// **The props are a contract between two screens: change the drawing, not them.**
///
/// * The base line is [`PricePath::start`], where the range began. The line is
///   [`theme::GAIN`] above it and [`theme::LOSS`] below, the base line
///   [`theme::CHART_BASE`]; a caller passes no colours.
/// * While a finger is on the chart, `scrub` holds the index of the nearest
///   sample, `0..=PricePath::STEPS`; otherwise `None`. The chart only writes it.
///   The caller hands it to [`PricePath::reading`] for its words.
///
/// A canvas draws the area, the dashed base line and the dot. `time_series` lies
/// over it with the line and the scrub, which it shares with a scroll view
/// around it: a sideways drag stays here, a vertical one scrolls and ends the
/// scrub.
#[derive(Clone, Debug)]
pub struct ValueChart {
    /// What to draw.
    pub path: PricePath,
    /// The height, [`PORTFOLIO_HEIGHT`] or [`ASSET_HEIGHT`].
    pub height: f64,
    /// The scrubbed sample.
    pub scrub: RwSignal<Option<usize>>,
}

/// The line's samples, and the path they were taken from.
pub struct ValueChartState {
    series: Series,
    drawn: Option<PricePath>,
}

impl Component for ValueChart {
    type State = ValueChartState;

    fn init(&self) -> ValueChartState {
        ValueChartState {
            series: Series::new(PricePath::STEPS + 1),
            drawn: None,
        }
    }

    fn build(&self, state: &mut ValueChartState) -> impl View<ValueChartState> {
        if state.drawn.as_ref() != Some(&self.path) {
            let values = self.path.values().iter();
            state
                .series
                .replace(values.map(|value| Some(*value as f32)));
            state.drawn = Some(self.path.clone());
        }
        let scrub = self.scrub;
        let reading = self.path.reading(scrub.get());
        let (index, dot) = (reading.index, theme::tone_color(reading.tone));
        let path = self.path.clone();
        // No colour of its own: that is the scrub marker's, and the canvas has
        // drawn a dot there.
        let line = SeriesStyle::color(Color::TRANSPARENT)
            .tone_along_value(line_tone(&self.path))
            .stroke_width(LINE_WIDTH)
            .no_fill();

        SizedBox(None, Some(self.height)).child(
            stack()
                .child(
                    canvas(move |scene, size, _| {
                        draw_under(scene, size, path.values(), index, dot);
                    })
                    .repaint_key((state.series.revision(), index)),
                )
                .child(Padding(
                    EdgeInsets {
                        left: 0.0,
                        right: INSET_RIGHT,
                        top: 0.0,
                        bottom: 0.0,
                    },
                    time_series()
                        .series(state.series.clone(), line)
                        .domain(domain(self.path.values(), self.height))
                        .height(self.height as f32)
                        .crosshair(theme::TEXT, 1.0)
                        .semantics("Value over time")
                        .on_scrub(move |_: &mut ValueChartState, event| {
                            let sample = match event.and_then(|event| event.sample) {
                                Some(ScrubSample::Index(index)) => Some(index),
                                _ => None,
                            };
                            if scrub.get_untracked() != sample {
                                scrub.set(sample);
                            }
                        }),
                )),
        )
    }
}

/// What lies under the line: the area, the dashed base line, and the dot on
/// sample `index`.
fn draw_under(scene: &mut dyn PaintScene, size: Size, values: &[f64], index: usize, dot: Color) {
    let plot = Plot::new(values, size);
    scene.fill_path(Point::ZERO, &plot.area(values), &plot.area_brush());
    scene.stroke_path_styled(
        Point::ZERO,
        &plot.base_line().to_path(0.1),
        BASE_WIDTH,
        Some(BASE_DASH),
        StrokeStyle::new(StrokeCap::Butt, StrokeJoin::Miter),
        &Brush::Solid(theme::CHART_BASE),
    );
    let end = plot.point(index, values[index]);
    for (radius, alpha) in [(HALO_RADIUS, HALO_ALPHA), (DOT_RADIUS, 1.0)] {
        scene.fill_path(
            Point::ZERO,
            &Circle::new(end, radius).to_path(0.1),
            &Brush::Solid(dot.with_alpha(alpha)),
        );
    }
}

/// Red below the value the range began with, green from it.
fn line_tone(path: &PricePath) -> ToneScale {
    ToneScale::new(theme::LOSS).stop(path.start() as f32, theme::GAIN)
}

/// The lowest and the highest value; around values that are all the same, a
/// span with them in its middle.
fn extent(values: &[f64]) -> (f64, f64) {
    let ends = (f64::INFINITY, f64::NEG_INFINITY);
    let (low, high) = values.iter().fold(ends, |(low, high), value| {
        (low.min(*value), high.max(*value))
    });
    if high > low {
        (low, high)
    } else {
        (low - 0.5, high + 0.5)
    }
}

/// The values at the bottom and the top edge of a chart `height` high, so that
/// `time_series` puts a value where [`Plot::point`] does.
fn domain(values: &[f64], height: f64) -> YDomain {
    let (low, high) = extent(values);
    let margin = (high - low) / (height - 2.0 * INSET_Y) * INSET_Y;
    YDomain::Fixed {
        min: (low - margin) as f32,
        max: (high + margin) as f32,
    }
}

/// Where a path's values lie in a chart of some size.
struct Plot {
    size: Size,
    low: f64,
    high: f64,
    /// The base line's y.
    base: f64,
}

impl Plot {
    fn new(values: &[f64], size: Size) -> Self {
        let (low, high) = extent(values);
        let mut plot = Self {
            size,
            low,
            high,
            base: 0.0,
        };
        plot.base = plot.point(0, values[0]).y;
        plot
    }

    /// The place of sample `index`, whose value is `value`.
    fn point(&self, index: usize, value: f64) -> Point {
        let along = index as f64 / PricePath::STEPS as f64;
        let down = (self.high - value) / (self.high - self.low);
        Point::new(
            along * (self.size.width - INSET_RIGHT),
            INSET_Y + down * (self.size.height - 2.0 * INSET_Y),
        )
    }

    /// The shape between the line and the base line, on both sides of it.
    fn area(&self, values: &[f64]) -> BezPath {
        let mut area = BezPath::new();
        area.move_to((0.0, self.base));
        for (index, value) in values.iter().enumerate() {
            area.line_to(self.point(index, *value));
        }
        area.line_to((self.size.width - INSET_RIGHT, self.base));
        area.close_path();
        area
    }

    /// Green from the top edge down to the base line, red from there to the
    /// bottom edge, faint where they meet.
    fn area_brush(&self) -> Brush {
        let base = (self.base / self.size.height) as f32;
        Brush::Gradient(
            Gradient::new_linear(Point::ZERO, Point::new(0.0, self.size.height)).with_stops([
                (0.0, theme::GAIN.with_alpha(AREA_EDGE)),
                (base, theme::GAIN.with_alpha(AREA_BASE)),
                (base, theme::LOSS.with_alpha(AREA_BASE)),
                (1.0, theme::LOSS.with_alpha(AREA_EDGE)),
            ]),
        )
    }

    fn base_line(&self) -> Line {
        Line::new((0.0, self.base), (self.size.width, self.base))
    }
}

#[cfg(test)]
mod tests {
    use frust::component;
    use frust::kurbo::{Rect, Vec2};
    use frust::testing::{Tester, TesterOptions, find};
    use frust::{ScrollController, column, scroll_view};
    use frust_scene::{Command, PathStyle};

    use super::*;
    use crate::data::mock::portfolio_path;
    use crate::data::models::Range;

    const SIZE: Size = Size::new(390.0, PORTFOLIO_HEIGHT);

    fn chart(scrub: RwSignal<Option<usize>>) -> ValueChart {
        ValueChart {
            path: portfolio_path(Range::Day),
            height: PORTFOLIO_HEIGHT,
            scrub,
        }
    }

    #[test]
    fn a_finger_on_the_chart_names_its_sample_until_it_lifts() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(SIZE, &options, || {
            let scrub = RwSignal::new(None);
            (scrub, move |_: &mut RwSignal<Option<usize>>| {
                component(chart(scrub))
            })
        });
        tester.pump_and_settle();
        let plot = tester.bounds(&find::text("Value over time"));
        assert_eq!((plot.width(), plot.height()), (376.0, PORTFOLIO_HEIGHT));
        assert_eq!(tester.state().get_untracked(), None);

        // The middle of the line, which ends 14 px before the edge.
        let mut finger = tester.press((188.0, 90.0));
        assert_eq!(tester.state().get_untracked(), Some(45));
        tester.move_by(&mut finger, Vec2::new(100.0, 0.0));
        assert_eq!(tester.state().get_untracked(), Some(69));
        tester.move_by(&mut finger, Vec2::new(500.0, 0.0));
        assert_eq!(tester.state().get_untracked(), Some(PricePath::STEPS));
        tester.up(finger);
        tester.pump_and_settle();
        assert_eq!(tester.state().get_untracked(), None);

        // The OS takes the finger away.
        let finger = tester.press((100.0, 90.0));
        assert!(tester.state().get_untracked().is_some());
        tester.cancel(finger);
        tester.pump_and_settle();
        assert_eq!(tester.state().get_untracked(), None);
    }

    #[test]
    fn a_vertical_drag_scrolls_the_page_and_ends_the_scrub() {
        let options = TesterOptions::default().theme(theme::theme());
        let scroll = ScrollController::new();
        let controller = scroll.clone();
        let mut tester = Tester::new_with(Size::new(390.0, 300.0), &options, || {
            let scrub = RwSignal::new(None);
            (scrub, move |_: &mut RwSignal<Option<usize>>| {
                scroll_view(
                    column()
                        .child(component(chart(scrub)))
                        .child(SizedBox(None, Some(600.0))),
                )
                .controller(controller.clone())
            })
        });
        tester.pump_and_settle();

        let mut finger = tester.press((188.0, 150.0));
        for _ in 0..5 {
            tester.move_by(&mut finger, Vec2::new(12.0, 0.0));
        }
        assert_eq!(tester.state().get_untracked(), Some(59));
        assert_eq!(scroll.offset(), 0.0);
        tester.up(finger);

        let mut finger = tester.press((188.0, 150.0));
        for _ in 0..5 {
            tester.move_by(&mut finger, Vec2::new(0.0, -12.0));
        }
        tester.pump_and_settle();
        assert!(scroll.offset() > 20.0, "{}", scroll.offset());
        assert_eq!(tester.state().get_untracked(), None);
        tester.up(finger);
    }

    /// A gradient's y at each hard change of colour.
    fn hard_edges(brush: &Brush) -> Vec<f64> {
        let Brush::Gradient(gradient) = brush else {
            return Vec::new();
        };
        let frust::peniko::GradientKind::Linear(line) = &gradient.kind else {
            return Vec::new();
        };
        gradient
            .stops
            .windows(2)
            .filter(|pair| pair[0].offset == pair[1].offset)
            .map(|pair| line.start.y + f64::from(pair[0].offset) * (line.end.y - line.start.y))
            .collect()
    }

    /// The area, the line and the dashes come from two widgets that must agree.
    #[test]
    fn the_colours_of_line_and_area_change_at_the_base_line() {
        for range in Range::ALL {
            let path = portfolio_path(range);
            let base = Plot::new(path.values(), SIZE).base;
            assert!(base > INSET_Y - 0.01 && base < SIZE.height - INSET_Y + 0.01);

            let options = TesterOptions::default().theme(theme::theme());
            let mut tester = Tester::new_with(SIZE, &options, || {
                let scrub = RwSignal::new(None);
                let chart = ValueChart {
                    path,
                    ..chart(scrub)
                };
                ((), move |_: &mut ()| component(chart.clone()))
            });
            tester.pump_and_settle();
            let edges: Vec<f64> = tester
                .scene()
                .commands()
                .iter()
                .filter_map(|command| match command {
                    Command::Path { brush, .. } => Some(hard_edges(brush)),
                    _ => None,
                })
                .flatten()
                .collect();
            assert_eq!(edges.len(), 2, "the area and the line");
            for edge in edges {
                assert!((edge - base).abs() < 0.05, "{range:?}: {edge}, not {base}");
            }
        }
    }

    /// The base line, the dot with its halo and the scrub line, by what paints them.
    #[test]
    fn the_marks_are_drawn_and_the_scrub_line_only_under_a_finger() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(SIZE, &options, || {
            let scrub = RwSignal::new(None);
            ((), move |_: &mut ()| component(chart(scrub)))
        });
        tester.pump_and_settle();
        assert_marks(&mut tester, None);
        let finger = tester.press((188.0, 90.0));
        tester.pump_and_settle();
        assert_marks(&mut tester, Some(45));
        tester.up(finger);
        tester.pump_and_settle();
        assert_marks(&mut tester, None);
    }

    fn assert_marks<V: View<()>>(tester: &mut Tester<(), V>, scrubbed: Option<usize>) {
        let path = portfolio_path(Range::Day);
        let plot = Plot::new(path.values(), SIZE);
        let reading = path.reading(scrubbed);
        let dot = theme::tone_color(reading.tone);
        let (mut dashes, mut circles, mut rules) = (Vec::new(), Vec::new(), Vec::new());
        for command in tester.scene().commands() {
            match command {
                Command::Path {
                    path, style, brush, ..
                } => match style {
                    PathStyle::StrokeStyled {
                        width,
                        dash: Some(dash),
                        ..
                    } => {
                        assert_eq!(*brush, Brush::Solid(theme::CHART_BASE));
                        dashes.push((path.bounding_box(), *width, *dash));
                    }
                    PathStyle::Fill => {
                        for alpha in [HALO_ALPHA, 1.0] {
                            if *brush == Brush::Solid(dot.with_alpha(alpha)) {
                                circles.push((path.bounding_box(), alpha));
                            }
                        }
                    }
                    _ => {}
                },
                Command::FillRect { rect, brush, .. } => rules.push((*rect, brush.clone())),
                _ => {}
            }
        }

        let base = Rect::new(0.0, plot.base, SIZE.width, plot.base);
        assert_eq!(dashes, [(base, 1.0, DashPattern::new(3.0, 4.0))]);

        let at = plot.point(reading.index, reading.value);
        assert_eq!(circles.len(), 2, "the halo and the dot");
        for ((bounds, alpha), (radius, strength)) in
            circles.into_iter().zip([(9.0, 0.25), (4.5, 1.0)])
        {
            assert_eq!(alpha, strength);
            assert!(
                bounds.center().distance(at) < 0.01,
                "{bounds:?}, not {at:?}"
            );
            assert!((bounds.width() - 2.0 * radius).abs() < 0.01, "{bounds:?}");
        }

        assert_eq!(rules.len(), usize::from(scrubbed.is_some()));
        for (rect, brush) in rules {
            assert_eq!(brush, Brush::Solid(theme::TEXT));
            assert_eq!((rect.width(), rect.height()), (1.0, SIZE.height));
            assert!(
                (rect.center().x - at.x).abs() <= 1.0,
                "{rect:?}, not {at:?}"
            );
        }
    }

    /// No [`PricePath`] is flat today, so this draws from the values.
    #[test]
    fn a_flat_path_lies_in_the_middle() {
        let values = [250.0; PricePath::STEPS + 1];
        let mut tester = Tester::new_with(SIZE, &TesterOptions::default(), || {
            ((), move |_: &mut ()| {
                canvas(move |scene, size, _| {
                    draw_under(scene, size, &values, PricePath::STEPS, theme::GAIN);
                })
            })
        });
        tester.pump_and_settle();
        let mut drawn = 0;
        for command in tester.scene().commands() {
            if let Command::Path { path, brush, .. } = command {
                drawn += 1;
                assert!(path.is_finite(), "{path:?}");
                assert!((path.bounding_box().center().y - SIZE.height / 2.0).abs() < 0.01);
                if let Brush::Gradient(gradient) = brush {
                    assert!(gradient.stops.iter().all(|stop| stop.offset.is_finite()));
                }
            }
        }
        assert_eq!(drawn, 4, "the area, the base line, the halo and the dot");

        let (bottom, top) = domain(&values, SIZE.height).resolve(None);
        assert!(bottom < 250.0 && top > 250.0);
        assert!(((bottom + top) / 2.0 - 250.0).abs() < 0.001);
    }

    #[test]
    fn both_widgets_put_a_value_at_the_same_height() {
        let path = portfolio_path(Range::Year);
        let plot = Plot::new(path.values(), SIZE);
        let (bottom, top) = domain(path.values(), SIZE.height).resolve(None);
        let (low, high) = extent(path.values());
        assert!((plot.point(0, low).y - (SIZE.height - INSET_Y)).abs() < 1e-9);
        assert!((plot.point(0, high).y - INSET_Y).abs() < 1e-9);
        for (index, value) in path.values().iter().enumerate() {
            let up = (value - f64::from(bottom)) / f64::from(top - bottom);
            let line = SIZE.height * (1.0 - up);
            assert!((line - plot.point(index, *value).y).abs() < 0.01);
        }
        assert_eq!(plot.point(PricePath::STEPS, high).x, 376.0);
    }
}
