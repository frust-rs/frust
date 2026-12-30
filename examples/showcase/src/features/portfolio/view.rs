//! The Portfolio tab: the value, its chart and the holdings.

use std::rc::Rc;

use frust::{
    Component, CrossAxisAlignment, EdgeInsets, MainAxisAlignment, Padding, SizedBox, View, column,
    component, container, row, safe_area, scroll_view, semantics, text,
};

use super::view_model::PortfolioViewModel;
use crate::data::format::{split_usd, usd};
use crate::data::models::PricePath;
use crate::routing::Sheet;
use crate::shell::TabProps;
use crate::theme;
use crate::ui::charts::value::{PORTFOLIO_HEIGHT, ValueChart};
use crate::ui::widgets::{AssetRow, FigureSwitch, LetterDisc, RangeControl};

/// The space between the change and when it was.
const WORD_GAP: f64 = 4.0;

/// The tab's body, over the navy wash.
pub struct PortfolioView {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub vm: PortfolioViewModel,
}

impl Component for PortfolioView {
    type State = ();

    fn init(&self) {
        // A scrub ends with the body it began in.
        self.vm.end_scrub();
    }

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let path = vm.path();

        let holdings = vm.holdings().into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, holding| {
                let nav = self.props.nav.clone();
                let id = holding.asset.id;
                rows.child(component(AssetRow {
                    disc: LetterDisc::row(&holding.asset),
                    name: holding.asset.name,
                    line: None,
                    figure: holding.figure,
                    tone: holding.tone,
                    on_press: Some(Rc::new(move || nav.open(Sheet::Asset(id)))),
                }))
            },
        );
        let smaller = vm.smaller_holdings();

        scroll_view(
            safe_area(
                column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .child(SizedBox(None, Some(14.0)))
                    .child(component(Hero {
                        path: path.clone(),
                        vm,
                    }))
                    .child(SizedBox(None, Some(18.0)))
                    .child(component(ValueChart {
                        path,
                        height: PORTFOLIO_HEIGHT,
                        scrub: vm.scrub,
                    }))
                    .child(SizedBox(None, Some(14.0)))
                    .child(Padding(
                        EdgeInsets::symmetric(theme::GUTTER, 0.0),
                        column()
                            .cross_axis(CrossAxisAlignment::Stretch)
                            .child(component(RangeControl {
                                selected: vm.range,
                                ground: theme::PANEL,
                            }))
                            .child(SizedBox(None, Some(20.0)))
                            .child(
                                row()
                                    .main_axis(MainAxisAlignment::SpaceBetween)
                                    .cross_axis(CrossAxisAlignment::Center)
                                    .child(
                                        text("Holdings")
                                            .style(theme::SECTION.style(theme::TEXT))
                                            .heading(2),
                                    )
                                    .child(component(FigureSwitch {
                                        shown: vm.figure_label(),
                                        on_press: Rc::new(move || vm.show_next_figure()),
                                    })),
                            )
                            .child(SizedBox(None, Some(4.0)))
                            .child(
                                container(Padding(
                                    EdgeInsets::symmetric(0.0, 6.0),
                                    holdings.child(component(AssetRow {
                                        disc: LetterDisc::count(smaller.count),
                                        name: "Smaller holdings",
                                        line: None,
                                        figure: smaller.figure,
                                        tone: smaller.tone,
                                        on_press: None,
                                    })),
                                ))
                                .fill(theme::PANEL)
                                .radius(theme::PANEL_RADIUS),
                            )
                            .child(SizedBox(None, Some(theme::GUTTER))),
                    )),
            )
            .top(false),
        )
        .controller(self.props.scroll.clone())
    }
}

/// The portfolio's value and its change, or both at the scrubbed sample. A
/// component of its own, so a scrub does not build the holdings again.
struct Hero {
    path: PricePath,
    vm: PortfolioViewModel,
}

impl Component for Hero {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let reading = self.vm.reading(&self.path);
        let (whole, cents) = split_usd(reading.value);
        let change = theme::CHANGE.style(theme::tone_color(reading.tone));
        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(
                semantics(
                    row()
                        .main_axis(MainAxisAlignment::Center)
                        .cross_axis(CrossAxisAlignment::Baseline)
                        .child(text(whole).style(theme::HERO.style(theme::TEXT)))
                        .child(text(cents).style(theme::HERO_CENTS.style(theme::TEXT_ON_TINT))),
                )
                .heading(1)
                .label(usd(reading.value)),
            )
            .child(SizedBox(None, Some(4.0)))
            .child(
                row()
                    .main_axis(MainAxisAlignment::Center)
                    .gap(WORD_GAP)
                    .child(text(reading.change).style(change))
                    .child(text(reading.when).style(theme::CHANGE.style(theme::TEXT_ON_TINT))),
            )
    }
}
