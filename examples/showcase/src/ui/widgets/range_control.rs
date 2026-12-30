//! The five range buttons under a value chart.

use frust::{
    Align, Alignment, Color, Component, CrossAxisAlignment, EdgeInsets, GestureDetector, Get,
    Padding, RwSignal, Set, SizedBox, View, component, container, row, semantics, text,
};

use crate::data::models::Range;
use crate::theme;

/// The space between the control's edge and its thumb.
const INSET: f64 = 4.0;

/// The control `1D 1W 1M 1Y All`, [`theme::CONTROL_SIZE`] high and as wide as
/// it is allowed to be. A tap writes the range into `selected`.
#[derive(Clone, Copy)]
pub struct RangeControl {
    /// The chosen range: read to draw the thumb, written by a tap.
    pub selected: RwSignal<Range>,
    /// The control's ground: [`theme::PANEL`] over a tab's wash,
    /// [`theme::SHEET`] on a black page.
    pub ground: Color,
}

impl Component for RangeControl {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let selected = self.selected;
        let buttons = Range::ALL.into_iter().fold(
            row().cross_axis(CrossAxisAlignment::Stretch),
            |buttons, range| {
                buttons.flex(
                    1,
                    component(RangeButton {
                        range,
                        on: range == selected.get(),
                        selected,
                    }),
                )
            },
        );
        SizedBox(None, Some(theme::CONTROL_SIZE)).child(
            container(Padding(EdgeInsets::all(INSET), buttons))
                .fill(self.ground)
                .radius(theme::CONTROL_RADIUS),
        )
    }
}

struct RangeButton {
    range: Range,
    on: bool,
    selected: RwSignal<Range>,
}

impl Component for RangeButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (range, selected) = (self.range, self.selected);
        let (thumb, ink) = if self.on {
            (theme::TEXT, theme::ON_LIGHT)
        } else {
            (Color::TRANSPARENT, theme::TEXT_SOFT)
        };
        let button = semantics(
            GestureDetector(
                container(Align(
                    Alignment::CENTER,
                    text(range.label()).style(theme::RANGE.style(ink)),
                ))
                .fill(thumb)
                .radius(theme::THUMB_RADIUS),
            )
            .on_tap(move |_: &mut ()| selected.set(range)),
        )
        .button()
        .label(range.label());
        if self.on {
            button.value("Selected")
        } else {
            button
        }
    }
}

#[cfg(test)]
mod tests {
    use frust::accesskit::Role;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};

    use super::*;

    #[test]
    fn a_tap_chooses_its_range_and_moves_the_thumb() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(350.0, 44.0), &options, || {
            let selected = RwSignal::new(Range::Day);
            let ground = theme::PANEL;
            (selected, move |_: &mut RwSignal<Range>| {
                component(RangeControl { selected, ground })
            })
        });
        tester.pump_and_settle();
        let buttons = tester.find(&find::role(Role::Button));
        assert_eq!(buttons.len(), 5);
        assert!(
            buttons
                .iter()
                .all(|b| b.bounds.height() == theme::THUMB_RADIUS * 2.0)
        );
        let thumb = |tester: &Tester<_, _>| tester.bounds(&find::value("Selected"));
        assert_eq!(thumb(&tester), buttons[0].bounds);

        tester.tap(find::text("1Y"));
        tester.pump_and_settle();
        assert_eq!(tester.state().get(), Range::Year);
        assert_eq!(thumb(&tester), buttons[3].bounds);
    }
}
