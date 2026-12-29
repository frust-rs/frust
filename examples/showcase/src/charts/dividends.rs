//! The twelve dividend bars of the Insights tab.

use frust::authoring::CornerRadii;
use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, MainAxisAlignment, Padding,
    SizedBox, View, colored_box, column, component, row, text,
};

use crate::data::{DIVIDENDS, MONTH_LETTERS, TODAY};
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

/// [`DIVIDENDS`] as bars over their months' letters, the current month in its
/// own colour.
///
/// Boxes and not `bar_chart`, which has one colour for all its labels and
/// starts every bar at zero.
#[derive(Clone, Copy, Debug)]
pub struct DividendBars;

impl Component for DividendBars {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let months = (0..DIVIDENDS.len()).fold(
            row()
                .gap(COLUMN_GAP)
                .cross_axis(CrossAxisAlignment::Stretch),
            |months, month| months.flex(1, component(MonthBar { month })),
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
                SizedBox(None, Some(bar_height(DIVIDENDS[self.month]))).child(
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

fn bar_height(paid: f64) -> f64 {
    let largest = DIVIDENDS.into_iter().fold(0.0, f64::max);
    MIN_BAR + paid / largest * BAR_RISE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_scale_to_the_largest_month_and_leave_room_for_the_letters() {
        let largest = DIVIDENDS.into_iter().fold(0.0, f64::max);
        assert_eq!(bar_height(largest), MIN_BAR + BAR_RISE);
        assert_eq!(bar_height(largest / 2.0), MIN_BAR + BAR_RISE / 2.0);
        assert_eq!(bar_height(0.0), MIN_BAR);
        let column = bar_height(largest) + LETTER_GAP + f64::from(theme::TICK.line);
        assert!(column <= HEIGHT);
    }
}
