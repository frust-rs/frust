//! A stock's earnings, quarter by quarter. Not a sheet of its own: only one OS
//! sheet can be up, so `AssetSheet` shows this in its own place.

use std::f64::consts::{PI, TAU};
use std::rc::Rc;

use frust::authoring::scene::{StrokeCap, StrokeJoin, StrokeStyle};
use frust::authoring::{CornerRadii, DashPattern, PaintScene};
use frust::kurbo::{Circle, Point, Shape, Size};
use frust::peniko::Brush;
use frust::{
    Align, Alignment, Color, Component, CrossAxisAlignment, EdgeInsets, GestureDetector, Get,
    MainAxisAlignment, Padding, RwSignal, Set, SizedBox, View, canvas, colored_box, column,
    component, container, row, scroll_view, semantics, stack, text,
};

use crate::data::{AssetId, EARNINGS, LATEST_QUARTER, Quarter, Tone, usd};
use crate::widgets::RoundButton;
use crate::{icons, theme};

/// The black over the panel, under the status bar.
const PANEL_TOP: f64 = 16.0;
/// The panel's padding on both sides, and what the columns leave free.
const SIDE: f64 = 22.0;
const COLUMNS_SIDE: f64 = 14.0;
/// A quarter's column.
const COLUMN_HEIGHT: f64 = 296.0;
const COLUMN_LABEL_BOTTOM: f64 = 14.0;
/// The column's scale: a mark for [`SCALE_TOP`] dollars has its top edge
/// [`SCALE_INSET`] down, and one for [`SCALE_SPAN`] less stands
/// [`SCALE_HEIGHT`] lower.
const SCALE_TOP: f64 = 3.7;
const SCALE_SPAN: f64 = 0.65;
const SCALE_INSET: f64 = 20.0;
const SCALE_HEIGHT: f64 = 205.0;
/// A mark in a column, and beside a figure's name.
const MARK: f64 = 18.0;
const SMALL_MARK: f64 = 12.0;
/// The expected mark's line.
const RING_WIDTH: f64 = 2.0;
/// About how long a dash and its gap are together.
const RING_PERIOD: f64 = 4.0 * RING_WIDTH;

/// The earnings of one stock, on a panel of [`theme::SHEET`].
pub struct Earnings {
    /// The stock.
    pub asset: AssetId,
    /// Goes back to the asset.
    pub on_close: Rc<dyn Fn()>,
}

impl Component for Earnings {
    /// The index in [`EARNINGS`] of the chosen quarter.
    type State = RwSignal<usize>;

    fn init(&self) -> RwSignal<usize> {
        RwSignal::new(LATEST_QUARTER)
    }

    fn build(&self, chosen: &mut RwSignal<usize>) -> impl View<RwSignal<usize>> {
        let chosen = *chosen;
        let quarter = &EARNINGS[chosen.get()];
        let name = self.asset.asset().name;
        let result = quarter
            .actual
            .map_or(Tone::Plain, |actual| Tone::of(actual - quarter.expected));
        let actual = quarter.actual.map_or_else(|| "Not yet".to_string(), usd);
        let columns = (0..EARNINGS.len()).fold(row(), |columns, index| {
            columns.flex(1, component(QuarterColumn { index, chosen }))
        });

        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(SizedBox(None, Some(PANEL_TOP)))
            .flex(
                1,
                container(scroll_view(
                    column()
                        .cross_axis(CrossAxisAlignment::Stretch)
                        .child(Padding(
                            EdgeInsets {
                                left: SIDE,
                                right: 18.0,
                                top: 18.0,
                                bottom: 0.0,
                            },
                            row()
                                .main_axis(MainAxisAlignment::SpaceBetween)
                                .cross_axis(CrossAxisAlignment::Center)
                                .child(
                                    text(format!("{name} earnings"))
                                        .style(theme::TITLE.style(theme::TEXT))
                                        .heading(1),
                                )
                                .child(component(RoundButton {
                                    icon: icons::CLOSE,
                                    label: "Close".to_string(),
                                    ink: theme::TEXT,
                                    icon_size: 24.0,
                                    on_press: Rc::clone(&self.on_close),
                                })),
                        ))
                        .child(Padding(
                            EdgeInsets {
                                left: SIDE,
                                right: SIDE,
                                top: 20.0,
                                bottom: 0.0,
                            },
                            column()
                                .cross_axis(CrossAxisAlignment::Stretch)
                                .gap(6.0)
                                .child(
                                    text(quarter.headline())
                                        .style(theme::RESULT.style(theme::tone_color(result))),
                                )
                                .child(
                                    text(quarter.caption())
                                        .style(theme::NOTE.style(theme::TEXT_MUTED)),
                                ),
                        ))
                        .child(Padding(
                            EdgeInsets {
                                left: COLUMNS_SIDE,
                                right: COLUMNS_SIDE,
                                top: 28.0,
                                bottom: 28.0,
                            },
                            columns,
                        ))
                        .child(Padding(
                            EdgeInsets::symmetric(SIDE, 0.0),
                            column()
                                .cross_axis(CrossAxisAlignment::Stretch)
                                .child(
                                    row()
                                        .gap(16.0)
                                        .flex(
                                            1,
                                            component(Figure {
                                                mark: Mark::Expected,
                                                name: "Expected",
                                                figure: usd(quarter.expected),
                                            }),
                                        )
                                        .flex(
                                            1,
                                            component(Figure {
                                                mark: Mark::Actual,
                                                name: "Actual",
                                                figure: actual,
                                            }),
                                        ),
                                )
                                .child(SizedBox(None, Some(26.0)))
                                .child(
                                    SizedBox(None, Some(1.0))
                                        .child(colored_box().fill(theme::TRACK).expand()),
                                )
                                .child(SizedBox(None, Some(20.0)))
                                .child(
                                    text(format!(
                                        "{name} beat expectations in all four quarters this \
                                         year. Figures are earnings per share."
                                    ))
                                    .style(theme::LONG_NOTE.style(theme::TEXT_SOFT)),
                                )
                                .child(SizedBox(None, Some(theme::GUTTER))),
                        )),
                ))
                .fill(theme::SHEET)
                .radius(CornerRadii::new(
                    theme::EARNINGS_RADIUS,
                    theme::EARNINGS_RADIUS,
                    0.0,
                    0.0,
                )),
            )
    }
}

/// One quarter: where it was expected, where it came out, and its name. A tap
/// chooses it.
struct QuarterColumn {
    index: usize,
    chosen: RwSignal<usize>,
}

impl Component for QuarterColumn {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (index, chosen) = (self.index, self.chosen);
        let quarter: &'static Quarter = &EARNINGS[index];
        let on = chosen.get() == index;
        let (ground, ink) = if on {
            (theme::SELECTED, theme::TEXT)
        } else {
            (Color::TRANSPARENT, theme::TEXT_MUTED)
        };
        let button = semantics(
            GestureDetector(
                SizedBox(None, Some(COLUMN_HEIGHT)).child(
                    container(
                        stack()
                            .child(
                                canvas(move |scene, size: Size, _| {
                                    let at = |dollars| {
                                        Point::new(size.width / 2.0, mark_center(dollars))
                                    };
                                    Mark::Expected.draw(scene, at(quarter.expected), MARK);
                                    if let Some(actual) = quarter.actual {
                                        Mark::Actual.draw(scene, at(actual), MARK);
                                    }
                                })
                                .repaint_key(index),
                            )
                            .child(Align(
                                Alignment::new(0.0, 1.0),
                                Padding(
                                    EdgeInsets {
                                        left: 0.0,
                                        right: 0.0,
                                        top: 0.0,
                                        bottom: COLUMN_LABEL_BOTTOM,
                                    },
                                    text(quarter.label).style(theme::RANGE.style(ink)),
                                ),
                            )),
                    )
                    .fill(ground)
                    .radius(theme::QUARTER_RADIUS),
                ),
            )
            .on_tap(move |_: &mut ()| chosen.set(index)),
        )
        .button()
        .label(quarter.name);
        if on { button.value("Selected") } else { button }
    }
}

/// The middle of the mark for `dollars`, down from the top of its column.
fn mark_center(dollars: f64) -> f64 {
    SCALE_INSET + (SCALE_TOP - dollars) / SCALE_SPAN * SCALE_HEIGHT + MARK / 2.0
}

/// What a mark stands for.
#[derive(Clone, Copy)]
enum Mark {
    /// A dashed ring.
    Expected,
    /// A solid dot.
    Actual,
}

impl Mark {
    /// Draws the mark `size` across, its line included.
    fn draw(self, scene: &mut dyn PaintScene, center: Point, size: f64) {
        match self {
            Mark::Expected => {
                let radius = (size - RING_WIDTH) / 2.0;
                scene.stroke_path_styled(
                    Point::ZERO,
                    &Circle::new(center, radius).to_path(0.01),
                    RING_WIDTH,
                    Some(ring_dash(radius)),
                    StrokeStyle::new(StrokeCap::Butt, StrokeJoin::Miter),
                    &Brush::Solid(theme::EXPECTED),
                );
            }
            Mark::Actual => scene.fill_path(
                Point::ZERO,
                &Circle::new(center, size / 2.0).to_path(0.01),
                &Brush::Solid(theme::GAIN),
            ),
        }
    }
}

/// Dashes and gaps of one length that go round a ring a whole number of times.
fn ring_dash(radius: f64) -> DashPattern {
    let dashes = (radius * TAU / RING_PERIOD).round().max(1.0);
    let length = radius * PI / dashes;
    DashPattern::new(length, length)
}

/// One of the two figures, under its mark and name.
struct Figure {
    mark: Mark,
    name: &'static str,
    figure: String,
}

impl Component for Figure {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let mark = self.mark;
        column()
            .cross_axis(CrossAxisAlignment::Start)
            .gap(6.0)
            .child(
                row()
                    .cross_axis(CrossAxisAlignment::Center)
                    .gap(8.0)
                    .child(
                        canvas(move |scene, size: Size, _| {
                            let center = Point::new(size.width / 2.0, size.height / 2.0);
                            mark.draw(scene, center, SMALL_MARK);
                        })
                        .size(Size::new(SMALL_MARK, SMALL_MARK)),
                    )
                    .child(text(self.name).style(theme::CAPTION.style(theme::TEXT_MUTED))),
            )
            .child(text(self.figure.clone()).style(theme::FIGURE.style(theme::TEXT)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_stands_higher_for_more_and_stays_over_the_label() {
        // The design's own places, from the top edge of the mark.
        let top = |dollars| mark_center(dollars) - MARK / 2.0;
        assert!((top(SCALE_TOP) - 20.0).abs() < 1e-9);
        assert!((top(SCALE_TOP - SCALE_SPAN) - 225.0).abs() < 1e-9);
        let label = COLUMN_HEIGHT - COLUMN_LABEL_BOTTOM - f64::from(theme::RANGE.line);
        for quarter in &EARNINGS {
            let expected = top(quarter.expected);
            assert!(expected >= 0.0 && expected + MARK < label);
            if let Some(actual) = quarter.actual {
                let actual_top = top(actual);
                assert!(actual_top >= 0.0 && actual_top + MARK < label);
                assert_eq!(actual_top < expected, actual > quarter.expected);
            }
        }
    }

    #[test]
    fn a_ring_ends_on_a_whole_dash_and_gap() {
        for (size, dashes) in [(MARK, 6.0), (SMALL_MARK, 4.0)] {
            let radius = (size - RING_WIDTH) / 2.0;
            let dash = ring_dash(radius);
            assert_eq!(dash.on, dash.off);
            assert!((radius * TAU / (dash.on + dash.off) - dashes).abs() < 1e-9);
        }
    }
}
