//! The date picker as a screen of its own, for the OS whose picker is too high
//! for a row of the form.

use std::rc::Rc;

use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, Get, Padding, View, column,
    component, container, text,
};
use frust_native_widgets::native_date_picker;

use super::view::{DATE_NAME, FOOT_BOTTOM, ScreenHeader};
use super::view_model::{AddTransactionViewModel, Screen};
use crate::theme;
use crate::ui::widgets::PillButton;

/// The space around the wheels in their card.
const CARD_PADDING: f64 = 18.0;

/// The date in words over the OS picker. The picker writes the transaction at
/// every change, so both ways back keep the date.
pub struct Wheels {
    /// The transaction being written.
    pub vm: AddTransactionViewModel,
    /// The picker's box.
    pub size: (f64, f64),
}

impl Component for Wheels {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let shown = vm.date.get();
        let (width, height) = self.size;
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(component(ScreenHeader {
                title: "Choose a date",
                vm,
            }))
            .child(Padding(
                EdgeInsets::symmetric(theme::GUTTER, theme::HEADER_BOTTOM),
                container(Padding(
                    EdgeInsets::symmetric(0.0, CARD_PADDING),
                    column()
                        .cross_axis(CrossAxisAlignment::Center)
                        .gap(CARD_PADDING)
                        .child(text(vm.date_label()).style(theme::SECTION.style(theme::TEXT)))
                        .child(component(
                            native_date_picker(shown)
                                .content_description(DATE_NAME)
                                .size(width, height)
                                .on_change(move |asked| vm.set_date(asked)),
                        )),
                ))
                .fill(theme::SHEET)
                .radius(theme::PANEL_RADIUS),
            ))
            .flex(
                1,
                Align(
                    Alignment::new(0.0, 1.0),
                    Padding(
                        EdgeInsets {
                            left: theme::GUTTER,
                            right: theme::GUTTER,
                            top: 0.0,
                            bottom: FOOT_BOTTOM,
                        },
                        component(PillButton {
                            label: "Done".to_string(),
                            height: theme::SHEET_BUTTON,
                            fill: theme::TEXT,
                            ink: theme::ON_LIGHT,
                            on_press: Rc::new(move || vm.show(Screen::Form)),
                        }),
                    ),
                ),
            )
    }
}
