//! Add a transaction: a page (`nav::ADD_OPENS_AS`), so that OS controls show in
//! it. Bought or Sold and the date are the OS's own; the amount, the keypad and
//! the rest are drawn.

use std::rc::Rc;

use frust::kurbo::Point;
use frust::peniko::Gradient;
use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, Either, EitherOf3,
    GestureDetector, Get, MainAxisAlignment, Padding, RwSignal, Set, SizedBox, View, WindowMetrics,
    colored_box, column, component, container, icon, ignore_pointer, row, scroll_view, semantics,
    stack, text, use_context,
};
use frust_native_widgets::{CivilDate, native_date_picker, native_segmented};

use super::chooser::Chooser;
use super::keypad::{Amount, Keypad};
use super::wheels::Wheels;
use crate::data::format::{TODAY, date_label};
use crate::data::models::AssetId;
use crate::routing::SheetScope;
use crate::theme;
use crate::theme::TypeToken;
use crate::ui::icons;
use crate::ui::widgets::{PillButton, RoundButton};

/// The OS segmented control's box: the design's.
const SIDE_CONTROL: (f64, f64) = (200.0, theme::CONTROL_SIZE);
/// What a screen reader calls the OS date picker.
pub(super) const DATE_NAME: &str = "Date of the transaction";

/// Where the date is chosen, which differs with the OS.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DateControl {
    /// In the form's row, by an OS picker: a button that opens a calendar on
    /// iOS, a text field on macOS.
    InRow {
        /// The picker's box.
        size: (f64, f64),
        /// The space under the box, for a picker that draws low in it.
        under: f64,
    },
    /// On a screen in the form's place, by an OS picker of this box: Android's
    /// wheels would push the keypad off the screen.
    InPlace((f64, f64)),
    /// Nowhere: the OS has no picker, and its row says the date.
    Missing,
}

impl DateControl {
    const ANDROID: Self = Self::InPlace((240.0, 212.0));
    const IOS: Self = Self::InRow {
        size: (140.0, 36.0),
        under: 0.0,
    };
    /// AppKit's own height for the field; its text stands 2.5 px too low there.
    const MACOS: Self = Self::InRow {
        size: (120.0, 24.0),
        under: 5.0,
    };
    /// This OS's.
    const HERE: Self = if cfg!(target_os = "android") {
        Self::ANDROID
    } else if cfg!(target_os = "ios") {
        Self::IOS
    } else if cfg!(target_os = "macos") {
        Self::MACOS
    } else {
        Self::Missing
    };
}

/// A row of the card.
const ROW: f64 = 56.0;
/// The name of a row of the card.
const ROW_NAME: TypeToken = TypeToken {
    weight: theme::REGULAR,
    ..theme::ROW
};
const ROW_SIDE: f64 = 18.0;
const CHEVRON: f64 = 18.0;
/// The space under the button.
pub(super) const FOOT_BOTTOM: f64 = 28.0;
/// Where the keypad starts, down from the top of the page's body.
const KEYPAD_TOP: f64 = 364.0;
/// Over the button the form fades out on a screen too short for it: that says
/// there is more.
const FOOT_FADE: f64 = 34.0;

/// The page's body.
pub struct AddSheet {
    /// The asset chosen at first, if there is one.
    pub asset: Option<AssetId>,
    /// Closes or replaces the sheet.
    pub scope: SheetScope,
}

impl Component for AddSheet {
    type State = Draft;

    fn init(&self) -> Draft {
        let draft = Draft::new(self.asset);
        #[cfg(test)]
        tests::DRAFT.set(Some(draft));
        draft
    }

    fn build(&self, draft: &mut Draft) -> impl View<Draft> {
        let draft = *draft;
        #[cfg(not(test))]
        let date_control = DateControl::HERE;
        #[cfg(test)]
        let date_control = tests::DATE_CONTROL.get();

        let screen = draft.screen;
        let shown = screen.get();
        if shown == Screen::Form {
            self.scope.release_back();
        } else {
            self.scope.hold_back(move || screen.set(Screen::Form));
        }
        match (shown, date_control) {
            (Screen::Assets, _) => EitherOf3::A(component(Chooser { draft })),
            (Screen::Date, DateControl::InPlace(size)) => {
                EitherOf3::B(component(Wheels { draft, size }))
            }
            _ => {
                let scope = self.scope.clone();
                EitherOf3::C(component(Form {
                    draft,
                    date_control,
                    on_close: Rc::new(move || scope.close()),
                }))
            }
        }
    }
}

/// What the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Screen {
    Form,
    /// The list of assets, in the form's place.
    Assets,
    /// The date, in the form's place; only for [`DateControl::InPlace`].
    Date,
}

/// Which way the transaction went, in the order of the control's segments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Bought,
    Sold,
}

impl Side {
    const ALL: [Side; 2] = [Side::Bought, Side::Sold];

    const fn label(self) -> &'static str {
        match self {
            Side::Bought => "Bought",
            Side::Sold => "Sold",
        }
    }
}

/// The transaction as it is written. Signals of [`AddSheet`]: the form is torn
/// down while another [`Screen`] shows.
#[derive(Clone, Copy)]
pub struct Draft {
    amount: RwSignal<Amount>,
    side: RwSignal<Side>,
    pub(super) asset: RwSignal<Option<AssetId>>,
    pub(super) date: RwSignal<CivilDate>,
    pub(super) screen: RwSignal<Screen>,
}

impl Draft {
    fn new(asset: Option<AssetId>) -> Self {
        let (year, month, day) = TODAY;
        Self {
            amount: RwSignal::new(Amount::default()),
            side: RwSignal::new(Side::default()),
            asset: RwSignal::new(asset),
            date: RwSignal::new(CivilDate::new(year, month, day).expect("TODAY is a date")),
            screen: RwSignal::new(Screen::Form),
        }
    }

    /// Takes what the OS control asks for: it reports, the app decides.
    fn choose_side(self, segment: usize) {
        if let Some(side) = Side::ALL.get(segment) {
            self.side.set(*side);
        }
    }

    /// Whether there is something to add.
    fn is_ready(self) -> bool {
        self.asset.get().is_some() && self.amount.get().dollars() > 0.0
    }
}

/// The form itself.
struct Form {
    draft: Draft,
    date_control: DateControl,
    on_close: Rc<dyn Fn()>,
}

impl Component for Form {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let draft = self.draft;
        let (width, height) = SIDE_CONTROL;
        let sides = Side::ALL.map(|side| side.label().to_string()).to_vec();
        // The page keeps to the safe area. A new size builds the page again.
        let room = use_context::<WindowMetrics>().map_or(f64::INFINITY, |window| {
            let insets = window.insets.padding();
            let body = window.size.height - insets.top - insets.bottom;
            body - KEYPAD_TOP - theme::SHEET_BUTTON - FOOT_BOTTOM
        });

        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(Padding(
                EdgeInsets {
                    left: theme::GUTTER,
                    right: theme::GUTTER,
                    top: theme::HEADER_TOP,
                    bottom: 0.0,
                },
                row()
                    .main_axis(MainAxisAlignment::SpaceBetween)
                    .cross_axis(CrossAxisAlignment::Center)
                    .child(component(RoundButton {
                        icon: icons::CLOSE,
                        label: "Close".to_string(),
                        ink: theme::TEXT,
                        icon_size: 24.0,
                        on_press: Rc::clone(&self.on_close),
                    }))
                    .child(component(
                        native_segmented(sides, draft.side.get() as usize)
                            .content_description("Bought or sold")
                            .size(width, height)
                            .on_select(move |segment| draft.choose_side(segment)),
                    ))
                    .child(SizedBox(Some(theme::CONTROL_SIZE), None)),
            ))
            .flex(
                1,
                stack()
                    .child(scroll_view(
                        column()
                            .cross_axis(CrossAxisAlignment::Stretch)
                            .child(SizedBox(None, Some(40.0)))
                            .child(component(AmountLines { draft }))
                            .child(SizedBox(None, Some(34.0)))
                            .child(Padding(
                                EdgeInsets::symmetric(theme::GUTTER, 0.0),
                                column()
                                    .cross_axis(CrossAxisAlignment::Stretch)
                                    .child(
                                        container(Padding(
                                            EdgeInsets::symmetric(0.0, 2.0),
                                            column()
                                                .cross_axis(CrossAxisAlignment::Stretch)
                                                .child(component(AssetField { draft }))
                                                .child(component(DateField {
                                                    draft,
                                                    control: self.date_control,
                                                })),
                                        ))
                                        .fill(theme::SHEET)
                                        .radius(theme::PANEL_RADIUS),
                                    )
                                    .child(SizedBox(None, Some(26.0)))
                                    .child(component(Keypad {
                                        amount: draft.amount,
                                        room,
                                    })),
                            )),
                    ))
                    .when(Keypad::outgrows(room), |form| {
                        form.child(ignore_pointer(Align(
                            Alignment::new(0.0, 1.0),
                            SizedBox(None, Some(FOOT_FADE)).child(
                                colored_box()
                                    .fill_brush(
                                        Gradient::new_linear(
                                            Point::ZERO,
                                            Point::new(0.0, FOOT_FADE),
                                        )
                                        .with_stops([
                                            (0.0, theme::GROUND.with_alpha(0.0)),
                                            (1.0, theme::GROUND),
                                        ]),
                                    )
                                    .expand(),
                            ),
                        )))
                    }),
            )
            .child(component(Confirm {
                draft,
                on_press: Rc::clone(&self.on_close),
            }))
    }
}

/// The advance of a figure or the dollar sign of [`theme::AMOUNT`], and of a
/// comma or a point, as fractions of the type size. Measured on a phone in the
/// bundled Inter with tabular figures and the token's tracking, and rounded up.
const WIDE_ADVANCE: f64 = 0.63;
const NARROW_ADVANCE: f64 = 0.21;

/// The type size at which `label` fits `width`: the design's size while it
/// fits, smaller for a long amount on a narrow screen.
fn amount_size(label: &str, width: f64) -> f32 {
    let ems: f64 = label
        .chars()
        .map(|c| {
            if matches!(c, ',' | '.') {
                NARROW_ADVANCE
            } else {
                WIDE_ADVANCE
            }
        })
        .sum();
    let full = f64::from(theme::AMOUNT.size);
    #[allow(clippy::cast_possible_truncation)]
    let fitted = (width / ems).floor() as f32;
    if ems * full <= width {
        theme::AMOUNT.size
    } else {
        fitted.max(24.0)
    }
}

/// The amount, and how much of the asset it is. A component of its own, so a
/// key does not build the OS controls again.
struct AmountLines {
    draft: Draft,
}

impl Component for AmountLines {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let amount = self.draft.amount.get();
        let units = match self.draft.asset.get() {
            Some(id) => id.asset().units_line(amount.dollars()),
            None => "No asset chosen".to_string(),
        };
        let label = amount.label();
        let width = use_context::<WindowMetrics>().map_or(f64::INFINITY, |window| {
            let padding = window.insets.padding();
            window.size.width - padding.left - padding.right - 2.0 * theme::GUTTER
        });
        let size = amount_size(&label, width);
        column()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(6.0)
            .child(
                text(label)
                    .style(
                        theme::AMOUNT
                            .style(theme::TEXT)
                            .with_size(size)
                            .with_letter_spacing(size * theme::AMOUNT.tracking),
                    )
                    .heading(1),
            )
            .child(text(units).style(theme::NOTE.style(theme::TEXT_MUTED)))
    }
}

/// The row that opens the list of assets.
struct AssetField {
    draft: Draft,
}

impl Component for AssetField {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let asset = self.draft.asset.get();
        component(OpenRow {
            name: "Asset",
            value: asset.map_or("Choose", |id| id.asset().name).to_string(),
            opens: Screen::Assets,
            screen: self.draft.screen,
        })
    }
}

/// The row of the date: the OS picker, or what leads to it.
struct DateField {
    draft: Draft,
    control: DateControl,
}

impl Component for DateField {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let Draft { date, screen, .. } = self.draft;
        let shown = date.get();
        let picker = match self.control {
            DateControl::InPlace(_) => {
                return Either::Left(component(OpenRow {
                    name: "Date",
                    value: written(shown),
                    opens: Screen::Date,
                    screen,
                }));
            }
            DateControl::InRow {
                size: (width, height),
                under,
            } => Either::Left(Padding(
                EdgeInsets {
                    left: 0.0,
                    right: 0.0,
                    top: 0.0,
                    bottom: under,
                },
                component(
                    native_date_picker(shown)
                        .content_description(DATE_NAME)
                        .size(width, height)
                        .on_change(move |asked| date.set(asked)),
                ),
            )),
            DateControl::Missing => {
                Either::Right(text(written(shown)).style(theme::TITLE.style(theme::TEXT)))
            }
        };
        Either::Right(
            SizedBox(None, Some(ROW)).child(Padding(
                EdgeInsets::symmetric(ROW_SIDE, 0.0),
                row()
                    .main_axis(MainAxisAlignment::SpaceBetween)
                    .cross_axis(CrossAxisAlignment::Center)
                    .child(text("Date").style(ROW_NAME.style(theme::TEXT_MUTED)))
                    .child(picker),
            )),
        )
    }
}

/// `date` in words.
pub(super) fn written(date: CivilDate) -> String {
    date_label(date.year(), date.month(), date.day())
}

/// A row of the card that opens another [`Screen`] in the form's place.
struct OpenRow {
    name: &'static str,
    value: String,
    opens: Screen,
    screen: RwSignal<Screen>,
}

impl Component for OpenRow {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (opens, screen) = (self.opens, self.screen);
        semantics(
            GestureDetector(
                SizedBox(None, Some(ROW)).child(Padding(
                    EdgeInsets::symmetric(ROW_SIDE, 0.0),
                    row()
                        .cross_axis(CrossAxisAlignment::Center)
                        .gap(4.0)
                        .flex(1, text(self.name).style(ROW_NAME.style(theme::TEXT_MUTED)))
                        .child(text(self.value.clone()).style(theme::TITLE.style(theme::TEXT)))
                        .child(icon(icons::CHEVRON_DOWN).size(CHEVRON).color(theme::TEXT)),
                )),
            )
            .on_tap(move |_: &mut ()| screen.set(opens)),
        )
        .button()
        .label(self.name)
        .value(self.value.clone())
    }
}

/// The header of a [`Screen`] that stands in the form's place: back to the form,
/// and the title in the middle.
pub(super) struct ScreenHeader {
    pub(super) title: &'static str,
    pub(super) screen: RwSignal<Screen>,
}

impl Component for ScreenHeader {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let screen = self.screen;
        Padding(
            EdgeInsets {
                left: theme::GUTTER,
                right: theme::GUTTER,
                top: theme::HEADER_TOP,
                bottom: theme::HEADER_BOTTOM,
            },
            row()
                .cross_axis(CrossAxisAlignment::Center)
                .child(component(RoundButton {
                    icon: icons::BACK,
                    label: "Back".to_string(),
                    ink: theme::TEXT,
                    icon_size: 24.0,
                    on_press: Rc::new(move || screen.set(Screen::Form)),
                }))
                .flex(
                    1,
                    SizedBox(None, Some(f64::from(theme::TITLE.line))).child(Align(
                        Alignment::CENTER,
                        text(self.title)
                            .style(theme::TITLE.style(theme::TEXT))
                            .heading(1),
                    )),
                )
                .child(SizedBox(Some(theme::CONTROL_SIZE), None)),
        )
    }
}

/// The button at the foot. Dim, and nothing to press, until there is something
/// to add. It only closes the page: the app is a sample and records nothing.
struct Confirm {
    draft: Draft,
    on_press: Rc<dyn Fn()>,
}

impl Component for Confirm {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let ready = self.draft.is_ready();
        let (fill, ink) = if ready {
            (theme::TEXT, theme::ON_LIGHT)
        } else {
            (theme::SELECTED, theme::TEXT_MUTED)
        };
        let press = Rc::clone(&self.on_press);
        Padding(
            EdgeInsets {
                left: theme::GUTTER,
                right: theme::GUTTER,
                top: 0.0,
                bottom: FOOT_BOTTOM,
            },
            semantics(component(PillButton {
                label: "Add transaction".to_string(),
                height: theme::SHEET_BUTTON,
                fill,
                ink,
                on_press: Rc::new(move || {
                    if ready {
                        press();
                    }
                }),
            }))
            .button()
            .label("Add transaction")
            .disabled(!ready),
        )
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
