//! The Portfolio tab: the value, its chart and the holdings. The holdings' row
//! and the switch over its figures are the Markets tab's too.

use std::rc::Rc;

use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, Either, GestureDetector, Get,
    MainAxisAlignment, Padding, RwSignal, SizedBox, Update, View, column, component, container,
    icon, row, safe_area, scroll_view, semantics, text,
};

use super::TabProps;
use crate::charts::small_line::SmallLine;
use crate::charts::value::{PORTFOLIO_HEIGHT, ValueChart};
use crate::data::{
    AssetId, HoldingFigure, PricePath, Range, SMALLER_HOLDINGS, Tone, portfolio_path, split_usd,
    usd,
};
use crate::nav::Sheet;
use crate::widgets::{LetterDisc, RangeControl};
use crate::{icons, theme};

/// The space between the change and when it was.
const WORD_GAP: f64 = 4.0;
/// The space between a row's parts.
const ROW_GAP: f64 = 14.0;
/// A small line in a row.
const ROW_LINE: (f64, f64) = (60.0, 26.0);
const ROW_LINE_STROKE: f32 = 1.6;
/// The figure's column in a row with a small line, so the lines stand in one
/// column too.
const FIGURE_WIDTH: f64 = 92.0;
/// The figure switch's icon, and the space before it.
const SWITCH_ICON: f64 = 18.0;
const SWITCH_GAP: f64 = 4.0;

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

/// The button over a list's figure column: it names what the column shows, and
/// a tap moves to the next.
pub(super) struct FigureSwitch {
    pub(super) shown: &'static str,
    pub(super) on_press: Rc<dyn Fn()>,
}

impl Component for FigureSwitch {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let press = Rc::clone(&self.on_press);
        semantics(
            GestureDetector(
                SizedBox(None, Some(theme::CONTROL_SIZE)).child(
                    row()
                        .cross_axis(CrossAxisAlignment::Center)
                        .gap(SWITCH_GAP)
                        .child(text(self.shown).style(theme::CHANGE.style(theme::TEXT_MUTED)))
                        .child(
                            icon(icons::CHEVRON_UP_DOWN)
                                .size(SWITCH_ICON)
                                .color(theme::TEXT_MUTED),
                        ),
                ),
            )
            .on_tap(move |_: &mut ()| press()),
        )
        .button()
        .label("Change what the numbers show")
        .value(self.shown)
    }
}

/// A row of [`theme::HOLDING_ROW`]: a disc, a name, a small line if there is
/// one, and a figure.
pub(super) struct AssetRow {
    pub(super) disc: LetterDisc,
    pub(super) name: &'static str,
    /// The line's values, first to last, and which way they went.
    pub(super) line: Option<(Vec<f64>, Tone)>,
    pub(super) figure: String,
    pub(super) tone: Tone,
    /// What a tap does; `None` for a row that is not a button.
    pub(super) on_press: Option<Rc<dyn Fn()>>,
}

impl Component for AssetRow {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let figure =
            text(self.figure.clone()).style(theme::ROW.style(theme::tone_color(self.tone)));
        let parts = row()
            .cross_axis(CrossAxisAlignment::Center)
            .gap(ROW_GAP)
            .child(component(self.disc.clone()))
            .flex(1, text(self.name).style(theme::TITLE.style(theme::TEXT)));
        let parts = match &self.line {
            Some((values, tone)) => parts
                .child(
                    SizedBox(Some(ROW_LINE.0), Some(ROW_LINE.1)).child(component(SmallLine {
                        values: values.clone(),
                        tone: *tone,
                        stroke: ROW_LINE_STROKE,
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
