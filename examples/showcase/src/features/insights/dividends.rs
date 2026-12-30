//! The twelve dividend bars of the Insights tab.

use frust::authoring::CornerRadii;
use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, MainAxisAlignment, Padding,
    SizedBox, View, colored_box, column, component, row, text,
};

use crate::data::format::{MONTH_LETTERS, TODAY};
use crate::theme;

/// A column's height: the bar, the gap and the letter.
const HEIGHT: f64 = 116.0;
/// What the largest month adds to [`MIN_BAR`].
const BAR_RISE: f64 = 88.0;
/// The bar of a month that paid nothing.
const MIN_BAR: f64 = 4.0;
const BAR_RADIUS: f64 = 3.0;
/// The space between two columns.
const COLUMN_GAP: f64 = 5.0;
/// The space between a bar and its letter.
const LETTER_GAP: f64 = 7.0;

/// A year's dividends as bars over their months' letters, the current month in
/// its own colour.
///
/// Boxes and not `bar_chart`, which has one colour for all its labels and
/// starts every bar at zero.
#[derive(Clone, Debug)]
pub struct DividendBars {
    /// What each month paid, January first.
    pub paid: Vec<f64>,
}

impl Component for DividendBars {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let largest = self.paid.iter().copied().fold(0.0, f64::max);
        let months = self.paid.iter().enumerate().fold(
            row()
                .gap(COLUMN_GAP)
                .cross_axis(CrossAxisAlignment::Stretch),
            |months, (month, &paid)| {
                months.flex(
                    1,
                    component(MonthBar {
                        month,
                        paid,
                        largest,
                    }),
                )
            },
        );
        Padding(
            EdgeInsets {
                left: 18.0,
                right: 18.0,
                top: 6.0,
                bottom: 18.0,
            },
            SizedBox(None, Some(HEIGHT)).child(months),
        )
    }
}

/// One month, `0` for January.
struct MonthBar {
    month: usize,
    /// What it paid, and what the year's best month paid.
    paid: f64,
    largest: f64,
}

impl Component for MonthBar {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (bar, letter) = if self.month + 1 == usize::from(TODAY.1) {
            (theme::BAR_NOW, theme::BAR_NOW_TEXT)
        } else {
            (theme::BAR, theme::TEXT_MUTED)
        };
        column()
            .main_axis(MainAxisAlignment::End)
            .cross_axis(CrossAxisAlignment::Stretch)
            .gap(LETTER_GAP)
            .child(
                SizedBox(None, Some(bar_height(self.paid, self.largest))).child(
                    colored_box()
                        .fill(bar)
                        .radius(CornerRadii::new(BAR_RADIUS, BAR_RADIUS, 0.0, 0.0))
                        .expand(),
                ),
            )
            .child(
                SizedBox(None, Some(f64::from(theme::TICK.line))).child(Align(
                    Alignment::CENTER,
                    text(MONTH_LETTERS[self.month]).style(theme::TICK.style(letter)),
                )),
            )
    }
}

/// The bar of a month that paid `paid`, in a year whose best month paid `largest`.
fn bar_height(paid: f64, largest: f64) -> f64 {
    if largest <= 0.0 {
        return MIN_BAR;
    }
    MIN_BAR + paid / largest * BAR_RISE
}

#[cfg(test)]
mod tests {
    use frust::kurbo::Size;
    use frust::peniko::Brush;
    use frust::testing::{Tester, TesterOptions};

    use super::*;
    use crate::data::mock::DIVIDENDS;

    #[test]
    fn the_bars_scale_to_the_largest_month_and_leave_room_for_the_letters() {
        let largest = DIVIDENDS.into_iter().fold(0.0, f64::max);
        assert_eq!(bar_height(largest, largest), MIN_BAR + BAR_RISE);
        assert_eq!(bar_height(largest / 2.0, largest), MIN_BAR + BAR_RISE / 2.0);
        assert_eq!(bar_height(0.0, largest), MIN_BAR);
        let column = bar_height(largest, largest) + LETTER_GAP + f64::from(theme::TICK.line);
        assert!(column <= HEIGHT);
    }

    #[test]
    fn a_year_without_dividends_has_the_smallest_bars() {
        assert_eq!(bar_height(0.0, 0.0), MIN_BAR);
    }

    #[test]
    fn only_december_has_the_current_months_colour() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(390.0, 140.0), &options, || {
            ((), |_: &mut ()| {
                component(DividendBars {
                    paid: DIVIDENDS.to_vec(),
                })
            })
        });
        tester.pump_and_settle();
        let mut bars: Vec<(f64, Brush)> = tester
            .scene()
            .commands()
            .iter()
            .filter_map(|command| match command {
                frust_scene::Command::RoundedRect { rect, brush, .. } => {
                    Some((rect.x0, brush.clone()))
                }
                _ => None,
            })
            .collect();
        bars.sort_by(|a, b| a.0.total_cmp(&b.0));
        let colours: Vec<Brush> = bars.into_iter().map(|(_, brush)| brush).collect();
        let mut expected = vec![Brush::Solid(theme::BAR); 12];
        expected[11] = Brush::Solid(theme::BAR_NOW);
        assert_eq!(colours, expected);
    }
}
