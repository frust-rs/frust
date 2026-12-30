//! The Portfolio tab: the value, its chart and the holdings.

use std::rc::Rc;

use frust::{
    Component, CrossAxisAlignment, EdgeInsets, Get, MainAxisAlignment, Padding, RwSignal, SizedBox,
    Update, View, column, component, container, row, safe_area, scroll_view, semantics, text,
};

use crate::data::format::{split_usd, usd};
use crate::data::mock::{SMALLER_HOLDINGS, portfolio_path};
use crate::data::models::{AssetId, HoldingFigure, PricePath, Range};
use crate::routing::Sheet;
use crate::shell::TabProps;
use crate::theme;
use crate::ui::charts::value::{PORTFOLIO_HEIGHT, ValueChart};
use crate::ui::widgets::{AssetRow, FigureSwitch, LetterDisc, RangeControl};

/// The space between the change and when it was.
const WORD_GAP: f64 = 4.0;

/// What the tab keeps while another one shows: signals, so a clone is the same
/// state. The scroll position needs no place here: the shell restores it.
#[derive(Clone, Copy)]
pub struct PortfolioState {
    /// The time the chart covers.
    pub range: RwSignal<Range>,
    /// What the holdings' figure column shows.
    pub figure: RwSignal<HoldingFigure>,
}

impl Default for PortfolioState {
    fn default() -> Self {
        Self {
            range: RwSignal::new(Range::default()),
            figure: RwSignal::new(HoldingFigure::default()),
        }
    }
}

/// The tab's body, over the navy wash.
pub struct PortfolioTab {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub state: PortfolioState,
}

impl Component for PortfolioTab {
    /// The chart's scrubbed sample: it ends with the body.
    type State = RwSignal<Option<usize>>;

    fn init(&self) -> Self::State {
        RwSignal::new(None)
    }

    fn build(&self, scrub: &mut Self::State) -> impl View<Self::State> {
        let scrub = *scrub;
        let PortfolioState { range, figure } = self.state;
        let path = portfolio_path(range.get());
        let shown = figure.get();

        let holdings = AssetId::ALL.into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, id| {
                let nav = self.props.nav.clone();
                let (figure, tone) = shown.of(id.asset());
                rows.child(component(AssetRow {
                    disc: LetterDisc::row(id.asset()),
                    name: id.asset().name,
                    line: None,
                    figure,
                    tone,
                    on_press: Some(Rc::new(move || nav.open(Sheet::Asset(id)))),
                }))
            },
        );
        let (smaller, smaller_tone) = shown.of_smaller();

        scroll_view(
            safe_area(
                column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .child(SizedBox(None, Some(14.0)))
                    .child(component(Hero {
                        path: path.clone(),
                        scrub,
                    }))
                    .child(SizedBox(None, Some(18.0)))
                    .child(component(ValueChart {
                        path,
                        height: PORTFOLIO_HEIGHT,
                        scrub,
                    }))
                    .child(SizedBox(None, Some(14.0)))
                    .child(Padding(
                        EdgeInsets::symmetric(theme::GUTTER, 0.0),
                        column()
                            .cross_axis(CrossAxisAlignment::Stretch)
                            .child(component(RangeControl {
                                selected: range,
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
                                        shown: shown.label(),
                                        on_press: Rc::new(move || {
                                            figure.update(|figure| *figure = figure.next())
                                        }),
                                    })),
                            )
                            .child(SizedBox(None, Some(4.0)))
                            .child(
                                container(Padding(
                                    EdgeInsets::symmetric(0.0, 6.0),
                                    holdings.child(component(AssetRow {
                                        disc: LetterDisc::count(SMALLER_HOLDINGS.count),
                                        name: "Smaller holdings",
                                        line: None,
                                        figure: smaller,
                                        tone: smaller_tone,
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
    scrub: RwSignal<Option<usize>>,
}

impl Component for Hero {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let reading = self.path.reading(self.scrub.get());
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
