//! A list's row for one asset: disc, name, a small line if asked for, figure.

use std::rc::Rc;

use frust::{
    Align, Alignment, Component, ConstrainedBox, CrossAxisAlignment, EdgeInsets, Either,
    GestureDetector, Padding, SizedBox, View, component, row, semantics, text,
};

use crate::data::models::Tone;
use crate::theme;
use crate::ui::charts::small_line::SmallLine;
use crate::ui::widgets::LetterDisc;

/// The space between a row's parts.
const GAP: f64 = 14.0;
/// A small line's box. On a screen too narrow for the name, the line and the
/// figure, the line is the part that gives: it is as wide as the room left.
const LINE: (f64, f64) = (60.0, 26.0);
const LINE_STROKE: f32 = 1.6;
/// The figure's column in a row with a small line, so the lines end in one
/// column too. "$49,247.83", the longest figure such a row shows, is 97.2 px
/// wide in [`theme::ROW`]: its figures are tabular, so every price under
/// $100,000 is as wide or narrower.
const FIGURE_WIDTH: f64 = 98.0;

/// A row of [`theme::HOLDING_ROW`], as wide as its place. It knows nothing of
/// the list it stands in.
pub struct AssetRow {
    /// The disc at the start of the row.
    pub disc: LetterDisc,
    /// The row's name, and its button's label.
    pub name: &'static str,
    /// The small line's values, first to last, and which way they went; `None`
    /// for a row without one.
    pub line: Option<(Vec<f64>, Tone)>,
    /// The figure at the end of the row, in words.
    pub figure: String,
    /// The figure's colour.
    pub tone: Tone,
    /// What a tap does; `None` for a row that is not a button.
    pub on_press: Option<Rc<dyn Fn()>>,
}

impl Component for AssetRow {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let figure =
            text(self.figure.clone()).style(theme::ROW.style(theme::tone_color(self.tone)));
        let name = text(self.name).style(theme::TITLE.style(theme::TEXT));
        let parts = row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(GAP)
            .child(component(self.disc.clone()));
        let parts = match &self.line {
            // The name is as wide as its word and the line takes the rest, up
            // to its own width, at the figure's side.
            Some((values, tone)) => parts
                .child(name)
                .flex(
                    1,
                    Align(
                        Alignment::new(1.0, 0.0),
                        ConstrainedBox().max_width(LINE.0).child(
                            SizedBox(None, Some(LINE.1)).child(component(SmallLine {
                                values: values.clone(),
                                tone: *tone,
                                stroke: LINE_STROKE,
                            })),
                        ),
                    ),
                )
                .child(
                    SizedBox(Some(FIGURE_WIDTH), Some(f64::from(theme::ROW.line)))
                        .child(Align(Alignment::new(1.0, 0.0), figure)),
                ),
            None => parts.flex(1, name).child(figure),
        };
        let parts = SizedBox(None, Some(theme::HOLDING_ROW)).child(Padding(
            EdgeInsets {
                left: 14.0,
                right: 18.0,
                top: 0.0,
                bottom: 0.0,
            },
            parts,
        ));
        match &self.on_press {
            Some(press) => {
                let (press, activate) = (Rc::clone(press), Rc::clone(press));
                // A screen reader's activation runs the action itself. As a tap
                // at the row's middle it would land on whatever lies over the
                // row there, such as a tab bar drawn over the list's last rows.
                Either::Left(
                    semantics(GestureDetector(parts).on_tap(move |_: &mut ()| press()))
                        .button()
                        .label(self.name)
                        .value(self.figure.clone())
                        .on_click(move |_: &mut ()| activate()),
                )
            }
            None => Either::Right(parts),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use frust::accesskit::{Action, Role};
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};
    use frust::{column, stack};

    use super::*;
    use crate::data::models::AssetId;

    #[test]
    fn a_row_with_an_action_is_a_button_and_one_without_is_not() {
        let options = TesterOptions::default().theme(theme::theme());
        let asset = AssetId::Larkwyn.asset();
        let presses = Rc::new(Cell::new(0));
        let counted = Rc::clone(&presses);
        let mut tester = Tester::new_with(Size::new(350.0, 200.0), &options, || {
            ((), move |_: &mut ()| {
                let counted = Rc::clone(&counted);
                column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .child(component(AssetRow {
                        disc: LetterDisc::row(asset),
                        name: "Pressed",
                        line: Some((asset.sparkline(), Tone::Gain)),
                        figure: "$1.00".to_string(),
                        tone: Tone::Plain,
                        on_press: Some(Rc::new(move || counted.set(counted.get() + 1))),
                    }))
                    .child(component(AssetRow {
                        disc: LetterDisc::count(2),
                        name: "Still",
                        line: None,
                        figure: "$2.00".to_string(),
                        tone: Tone::Plain,
                        on_press: None,
                    }))
            })
        });
        tester.pump_and_settle();
        let pressed = find::label(Role::Button, "Pressed");
        assert_eq!(tester.bounds(&pressed).height(), theme::HOLDING_ROW);
        assert!(tester.find(&find::label(Role::Button, "Still")).is_empty());
        assert!(tester.texts().iter().any(|shown| shown == "$2.00"));
        tester.tap(&pressed);
        tester.pump_and_settle();
        assert_eq!(presses.get(), 1);
    }

    /// As under a tab bar drawn over a list's last rows: a tap at the row's
    /// middle goes to what lies over it, a screen reader's activation does not.
    #[test]
    fn an_activation_reaches_a_row_that_something_covers() {
        let options = TesterOptions::default().theme(theme::theme());
        let asset = AssetId::Larkwyn.asset();
        let (row_presses, cover_presses) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let counted = (Rc::clone(&row_presses), Rc::clone(&cover_presses));
        let mut tester = Tester::new_with(Size::new(350.0, 200.0), &options, || {
            ((), move |_: &mut ()| {
                let (on_row, on_cover) = counted.clone();
                stack()
                    .child(component(AssetRow {
                        disc: LetterDisc::row(asset),
                        name: "Covered",
                        line: None,
                        figure: "$1.00".to_string(),
                        tone: Tone::Plain,
                        on_press: Some(Rc::new(move || on_row.set(on_row.get() + 1))),
                    }))
                    .child(
                        GestureDetector(SizedBox(Some(350.0), Some(theme::HOLDING_ROW)))
                            .on_tap(move |_: &mut ()| on_cover.set(on_cover.get() + 1)),
                    )
            })
        });
        tester.pump_and_settle();
        let row = find::label(Role::Button, "Covered");
        tester.tap(&row);
        tester.pump_and_settle();
        assert_eq!((row_presses.get(), cover_presses.get()), (0, 1));
        tester.perform_action(row, Action::Click);
        tester.pump_and_settle();
        assert_eq!((row_presses.get(), cover_presses.get()), (1, 1));
    }

    /// In the app's own font, at [`theme::ROW`]. Figures are tabular, so the
    /// longest price of the sample data is as wide as any under $100,000.
    #[test]
    fn the_figure_column_holds_the_longest_price() {
        let options = TesterOptions::default().theme(theme::theme());
        let longest = AssetId::ALL.map(|id| crate::data::format::usd(id.asset().price));
        let longest = longest.into_iter().max_by_key(String::len).unwrap();
        assert_eq!(longest, "$49,247.83");
        for figure in ["$49,247.83", "$99,999.99", "\u{2212}88.88%"] {
            let mut tester = Tester::new_with(Size::new(350.0, 200.0), &options, || {
                ((), move |_: &mut ()| {
                    text(figure).style(theme::ROW.style(theme::TEXT))
                })
            });
            tester.pump_and_settle();
            let width = tester.text_runs()[0].laid_out.width;
            assert!(width > 60.0 && width <= FIGURE_WIDTH, "{figure}: {width}");
        }
    }
}
