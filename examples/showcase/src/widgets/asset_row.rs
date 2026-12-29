//! A list's row for one asset: disc, name, a small line if asked for, figure.

use std::rc::Rc;

use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, Either, GestureDetector, Padding,
    SizedBox, View, component, row, semantics, text,
};

use crate::charts::small_line::SmallLine;
use crate::data::Tone;
use crate::theme;
use crate::widgets::LetterDisc;

/// The space between a row's parts.
const GAP: f64 = 14.0;
/// A small line's box.
const LINE: (f64, f64) = (60.0, 26.0);
const LINE_STROKE: f32 = 1.6;
/// The figure's column in a row with a small line, so the lines stand in one
/// column too.
const FIGURE_WIDTH: f64 = 92.0;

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
        let parts = row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(GAP)
            .child(component(self.disc.clone()))
            .flex(1, text(self.name).style(theme::TITLE.style(theme::TEXT)));
        let parts = match &self.line {
            Some((values, tone)) => parts
                .child(
                    SizedBox(Some(LINE.0), Some(LINE.1)).child(component(SmallLine {
                        values: values.clone(),
                        tone: *tone,
                        stroke: LINE_STROKE,
                    })),
                )
                .child(
                    SizedBox(Some(FIGURE_WIDTH), Some(f64::from(theme::ROW.line)))
                        .child(Align(Alignment::new(1.0, 0.0), figure)),
                ),
            None => parts.child(figure),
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
                let press = Rc::clone(press);
                Either::Left(
                    semantics(GestureDetector(parts).on_tap(move |_: &mut ()| press()))
                        .button()
                        .label(self.name)
                        .value(self.figure.clone()),
                )
            }
            None => Either::Right(parts),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use frust::accesskit::Role;
    use frust::column;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};

    use super::*;
    use crate::data::AssetId;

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
}
