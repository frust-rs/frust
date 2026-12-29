//! Add a transaction: a page (`nav::ADD_OPENS_AS`), so that OS controls show in
//! it. Bought or Sold and the date are the OS's own; the amount, the keypad and
//! the rest are drawn.

mod chooser;
mod keypad;

use std::rc::Rc;

use frust::{
    Component, CrossAxisAlignment, EdgeInsets, Either, GestureDetector, Get, MainAxisAlignment,
    Padding, RwSignal, Set, SizedBox, View, column, component, container, icon, row, scroll_view,
    semantics, text,
};
use frust_native_widgets::{CivilDate, native_date_picker, native_segmented};

use self::chooser::Chooser;
use self::keypad::{Amount, Keypad};
use crate::data::{AssetId, TODAY, date_label};
use crate::nav::SheetScope;
use crate::widgets::{PillButton, RoundButton};
use crate::{icons, theme};

/// The OS segmented control's box: the design's.
const SIDE_CONTROL: (f64, f64) = (200.0, theme::CONTROL_SIZE);
/// The OS date picker's box. It is a button that opens a calendar on iOS and a
/// text field on macOS; Android has no such small form and shows three wheels.
const DATE_CONTROL: (f64, f64) = if cfg!(target_os = "android") {
    (240.0, 180.0)
} else if cfg!(target_os = "ios") {
    (140.0, 36.0)
} else {
    (120.0, 22.0)
};
/// Whether the OS has a date picker. Elsewhere its place would stay empty, so
/// the date is written there.
const HAS_DATE_CONTROL: bool = cfg!(any(
    target_os = "android",
    target_os = "ios",
    target_os = "macos"
));
/// A row of the card, and the date's, which is as high as its control needs.
const ROW: f64 = 56.0;
const DATE_ROW: f64 = if DATE_CONTROL.1 > ROW {
    DATE_CONTROL.1
} else {
    ROW
};
const ROW_SIDE: f64 = 18.0;
const CHEVRON: f64 = 18.0;
/// The space under the button.
const FOOT_BOTTOM: f64 = 28.0;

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
        Draft::new(self.asset)
    }

    fn build(&self, draft: &mut Draft) -> impl View<Draft> {
        let draft = *draft;
        if draft.choosing.get() {
            Either::Left(component(Chooser { draft }))
        } else {
            let scope = self.scope.clone();
            Either::Right(component(Form {
                draft,
                on_close: Rc::new(move || scope.close()),
            }))
        }
    }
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
/// down while the list of assets shows.
#[derive(Clone, Copy)]
pub struct Draft {
    amount: RwSignal<Amount>,
    side: RwSignal<Side>,
    asset: RwSignal<Option<AssetId>>,
    date: RwSignal<CivilDate>,
    /// Whether the list of assets shows, not the form.
    choosing: RwSignal<bool>,
}

impl Draft {
    fn new(asset: Option<AssetId>) -> Self {
        let (year, month, day) = TODAY;
        Self {
            amount: RwSignal::new(Amount::default()),
            side: RwSignal::new(Side::default()),
            asset: RwSignal::new(asset),
            date: RwSignal::new(CivilDate::new(year, month, day).expect("TODAY is a date")),
            choosing: RwSignal::new(false),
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
    on_close: Rc<dyn Fn()>,
}

impl Component for Form {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let draft = self.draft;
        let (width, height) = SIDE_CONTROL;
        let sides = Side::ALL.map(|side| side.label().to_string()).to_vec();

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
                scroll_view(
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
                                            .child(component(DateField { draft })),
                                    ))
                                    .fill(theme::SHEET)
                                    .radius(theme::PANEL_RADIUS),
                                )
                                .child(SizedBox(None, Some(26.0)))
                                .child(component(Keypad {
                                    amount: draft.amount,
                                })),
                        )),
                ),
            )
            .child(component(Confirm {
                draft,
                on_press: Rc::clone(&self.on_close),
            }))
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
        column()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(6.0)
            .child(
                text(amount.label())
                    .style(theme::AMOUNT.style(theme::TEXT))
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
        let choosing = self.draft.choosing;
        let name = self
            .draft
            .asset
            .get()
            .map_or("Choose", |id| id.asset().name);
        semantics(
            GestureDetector(
                SizedBox(None, Some(ROW)).child(Padding(
                    EdgeInsets::symmetric(ROW_SIDE, 0.0),
                    row()
                        .cross_axis(CrossAxisAlignment::Center)
                        .gap(4.0)
                        .flex(1, text("Asset").style(theme::ROW.style(theme::TEXT_MUTED)))
                        .child(text(name).style(theme::TITLE.style(theme::TEXT)))
                        .child(icon(icons::CHEVRON_DOWN).size(CHEVRON).color(theme::TEXT)),
                )),
            )
            .on_tap(move |_: &mut ()| choosing.set(true)),
        )
        .button()
        .label("Asset")
        .value(name)
    }
}

/// The date, chosen with the OS date picker.
struct DateField {
    draft: Draft,
}

impl Component for DateField {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let date = self.draft.date;
        let shown = date.get();
        let (width, height) = DATE_CONTROL;
        SizedBox(None, Some(DATE_ROW)).child(Padding(
            EdgeInsets::symmetric(ROW_SIDE, 0.0),
            row()
                .main_axis(MainAxisAlignment::SpaceBetween)
                .cross_axis(CrossAxisAlignment::Center)
                .child(text("Date").style(theme::ROW.style(theme::TEXT_MUTED)))
                .child(if HAS_DATE_CONTROL {
                    Either::Left(component(
                        native_date_picker(shown)
                            .content_description("Date of the transaction")
                            .size(width, height)
                            .on_change(move |asked| date.set(asked)),
                    ))
                } else {
                    let label = date_label(shown.year(), shown.month(), shown.day());
                    Either::Right(text(label).style(theme::TITLE.style(theme::TEXT)))
                }),
        ))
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
                top: theme::HEADER_BOTTOM,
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
mod tests {
    use frust::accesskit::Role;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};
    use frust::{GetUntracked, Update};

    use super::*;

    /// What [`AddSheet`] shows for a draft, without the navigator.
    struct Body {
        draft: Draft,
        closed: RwSignal<u32>,
    }

    impl Component for Body {
        type State = ();

        fn init(&self) {}

        fn build(&self, _state: &mut ()) -> impl View<()> {
            let (draft, closed) = (self.draft, self.closed);
            if draft.choosing.get() {
                Either::Left(component(Chooser { draft }))
            } else {
                Either::Right(component(Form {
                    draft,
                    on_close: Rc::new(move || closed.update(|times| *times += 1)),
                }))
            }
        }
    }

    type Parts = (Draft, RwSignal<u32>);

    fn body(asset: Option<AssetId>) -> Tester<Parts, impl View<Parts>> {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(390.0, 844.0), &options, || {
            let parts = (Draft::new(asset), RwSignal::new(0));
            (parts, |parts: &mut Parts| {
                component(Body {
                    draft: parts.0,
                    closed: parts.1,
                })
            })
        });
        tester.pump_and_settle();
        tester
    }

    /// The OS controls cannot be pressed here, so this calls what they call.
    #[test]
    fn what_the_os_controls_asked_for_outlives_the_list_of_assets() {
        let mut tester = body(None);
        let draft = tester.state().0;
        assert_eq!(draft.side.get_untracked(), Side::Bought);
        draft.choose_side(1);
        assert_eq!(draft.side.get_untracked(), Side::Sold);
        draft.choose_side(2);
        assert_eq!(draft.side.get_untracked(), Side::Sold, "no such segment");
        let day = CivilDate::new(2026, 11, 5).unwrap();
        draft.date.set(day);

        tester.pump_and_settle();
        tester.tap(find::label(Role::Button, "Asset"));
        tester.pump_and_settle();
        tester.tap(find::label(Role::Button, "Nimbrel"));
        tester.pump_and_settle();
        assert_eq!(draft.side.get_untracked(), Side::Sold);
        assert_eq!(draft.date.get_untracked(), day);
        assert_eq!(draft.asset.get_untracked(), Some(AssetId::Nimbrel));
    }

    #[test]
    fn the_longest_amount_fits_between_the_gutters() {
        let mut tester = body(None);
        let draft = tester.state().0;
        for key in "999999.99".chars() {
            let key = match key {
                '.' => keypad::Key::Point,
                digit => keypad::Key::Digit(digit as u8 - b'0'),
            };
            draft.amount.update(|amount| *amount = amount.press(key));
        }
        tester.pump_and_settle();
        let amount = tester.bounds(&find::text("$999,999.99"));
        assert_eq!(amount.height(), f64::from(theme::AMOUNT.line));
        assert!(amount.x0 >= theme::GUTTER && amount.x1 <= 390.0 - theme::GUTTER);
    }

    #[test]
    fn the_button_adds_only_an_amount_of_an_asset() {
        let mut tester = body(None);
        let (draft, closed) = *tester.state();
        let add = find::label(Role::Button, "Add transaction");
        let mut try_with = |amount: &str, asset| {
            draft.asset.set(asset);
            draft
                .amount
                .set(amount.chars().fold(Amount::default(), |typed, key| {
                    typed.press(keypad::Key::Digit(key as u8 - b'0'))
                }));
            tester.pump_and_settle();
            let before = closed.get_untracked();
            tester.tap(&add);
            tester.pump_and_settle();
            let node = tester.get_semantics(&add).node;
            let tree = tester.semantics();
            let (_, node) = tree.nodes.iter().find(|(id, _)| Some(*id) == node).unwrap();
            let disabled = node.is_disabled();
            let added = closed.get_untracked() > before;
            assert_eq!(added, !disabled);
            added
        };
        assert!(!try_with("0", None));
        assert!(!try_with("5", None));
        assert!(!try_with("0", Some(AssetId::Larkwyn)));
        assert!(try_with("5", Some(AssetId::Larkwyn)));
    }
}
