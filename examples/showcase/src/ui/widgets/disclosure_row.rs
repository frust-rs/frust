//! Rows with a name, a figure and a chevron: [`DisclosureRow`] unfolds a body
//! under itself, [`ValueRow`] is the row alone, for one that leads elsewhere.

use std::rc::Rc;

use frust::{
    Component, CrossAxisAlignment, EdgeInsets, GestureDetector, Get, Padding, RwSignal, SizedBox,
    Update, View, column, component, icon, row, semantics, text,
};

use crate::data::models::Tone;
use crate::theme;
use crate::ui::icons;

/// The chevron's size.
const CHEVRON: f64 = 18.0;
/// The space between the row's parts.
const GAP: f64 = 8.0;

/// A [`ValueRow`] that shows `body` under itself while `open` is true. A tap
/// anywhere on the row flips `open`.
///
/// `body` is a component, built only while it shows and torn down when the row
/// closes, so what it must keep belongs in signals its owner holds. It brings
/// its own padding; [`DetailText`] is the ready one for a sentence.
pub struct DisclosureRow<B> {
    /// The row's name.
    pub title: String,
    /// The row's figure.
    pub figure: String,
    /// The figure's colour.
    pub tone: Tone,
    /// The row's height without the body: [`theme::DISCLOSURE_ROW`] on the
    /// Insights tab, [`theme::DETAIL_ROW`] in the asset sheet.
    pub height: f64,
    /// Whether the body shows: read, and flipped by a tap.
    pub open: RwSignal<bool>,
    /// What unfolds.
    pub body: B,
}

impl<B: Component + Clone> Component for DisclosureRow<B> {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let open = self.open;
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(component(ValueRow {
                title: self.title.clone(),
                figure: self.figure.clone(),
                tone: self.tone,
                height: self.height,
                open: Some(open.get()),
                on_press: Rc::new(move || open.update(|open| *open = !*open)),
            }))
            .when(open.get(), |rows| rows.child(component(self.body.clone())))
    }
}

/// One tappable row: name, figure, chevron.
#[derive(Clone)]
pub struct ValueRow {
    /// The row's name.
    pub title: String,
    /// The row's figure.
    pub figure: String,
    /// The figure's colour.
    pub tone: Tone,
    /// The row's height.
    pub height: f64,
    /// `Some` for a row that unfolds: the chevron points down while it is open
    /// and a screen reader says which it is. `None` for one that leads elsewhere.
    pub open: Option<bool>,
    /// What a tap does.
    pub on_press: Rc<dyn Fn()>,
}

impl Component for ValueRow {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let press = Rc::clone(&self.on_press);
        let chevron = if self.open == Some(true) {
            icons::CHEVRON_DOWN
        } else {
            icons::CHEVRON_RIGHT
        };
        let figure = theme::TITLE.style(theme::tone_color(self.tone));
        semantics(
            GestureDetector(
                SizedBox(None, Some(self.height)).child(Padding(
                    EdgeInsets {
                        left: 18.0,
                        right: 14.0,
                        top: 0.0,
                        bottom: 0.0,
                    },
                    row()
                        .cross_axis(CrossAxisAlignment::Center)
                        .gap(GAP)
                        .flex(
                            1,
                            text(self.title.clone()).style(theme::ROW.style(theme::TEXT)),
                        )
                        .child(text(self.figure.clone()).style(figure))
                        .child(icon(chevron).size(CHEVRON).color(theme::TEXT_MUTED)),
                )),
            )
            .on_tap(move |_: &mut ()| press()),
        )
        .button()
        .label(self.title.clone())
        .value(self.figure.clone())
        .expanded(self.open)
    }
}

/// The sentence under an open [`DisclosureRow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetailText(pub &'static str);

impl Component for DetailText {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        Padding(
            EdgeInsets {
                left: 18.0,
                right: 44.0,
                top: 0.0,
                bottom: 18.0,
            },
            text(self.0).style(theme::BODY.style(theme::TEXT_BODY)),
        )
    }
}

#[cfg(test)]
mod tests {
    use frust::accesskit::Role;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};

    use super::*;

    const DETAIL: &str = "Your portfolio fell and recovered.";

    #[test]
    fn a_tap_unfolds_the_body_and_another_folds_it() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(350.0, 300.0), &options, || {
            let open = RwSignal::new(false);
            (open, move |_: &mut RwSignal<bool>| {
                component(DisclosureRow {
                    title: "Biggest drop".to_string(),
                    figure: "−13.90%".to_string(),
                    tone: Tone::Loss,
                    height: theme::DISCLOSURE_ROW,
                    open,
                    body: DetailText(DETAIL),
                })
            })
        });
        tester.pump_and_settle();
        let head = find::label(Role::Button, "Biggest drop");
        assert_eq!(tester.bounds(&head).height(), theme::DISCLOSURE_ROW);
        assert!(tester.find(&find::text(DETAIL)).is_empty());

        tester.tap(&head);
        tester.pump_and_settle();
        assert!(tester.state().get());
        assert!(tester.bounds(&find::text(DETAIL)).y0 >= theme::DISCLOSURE_ROW);
        assert_eq!(tester.bounds(&head).height(), theme::DISCLOSURE_ROW);

        tester.tap(&head);
        tester.pump_and_settle();
        assert!(!tester.state().get());
        assert!(tester.find(&find::text(DETAIL)).is_empty());
    }
}
