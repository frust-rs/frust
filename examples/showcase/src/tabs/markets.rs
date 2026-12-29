//! The Markets tab and its search field in the header.

use std::rc::Rc;

use frust::{
    Color, Component, CrossAxisAlignment, EdgeInsets, Either, GestureDetector, Get,
    MainAxisAlignment, Padding, RwSignal, Set, SizedBox, Update, View, colored_box, column,
    component, container, icon, ignore_pointer, row, safe_area, scroll_view, semantics, stack,
    text, text_input,
};

use super::TabProps;
use super::portfolio::{AssetRow, FigureSwitch};
use crate::charts::small_line::SmallLine;
use crate::data::{
    AssetId, INDICES, Index, MARKET_STATUS, MarketList, NO_MATCH, Tone, search, signed_percent, usd,
};
use crate::nav::{AppNav, Sheet};
use crate::widgets::LetterDisc;
use crate::{icons, theme};

const STATUS_DOT: f64 = 8.0;
const INDEX_GAP: f64 = 10.0;
const INDEX_LINE_HEIGHT: f64 = 34.0;
const INDEX_LINE_STROKE: f32 = 1.8;
/// The space beside a list's name in its button.
const SEGMENT_INSET: f64 = 15.0;
/// The search field's icon, and where the text begins.
const SEARCH_ICON: f64 = 22.0;
const SEARCH_ICON_LEFT: f64 = 14.0;
const SEARCH_TEXT_LEFT: f64 = 44.0;
const SEARCH_BORDER: f64 = 1.0;

/// What the figure column of the result rows shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarketFigure {
    /// Today's change in percent.
    #[default]
    Today,
    /// The price of one share or coin.
    Price,
}

impl MarketFigure {
    const fn label(self) -> &'static str {
        match self {
            MarketFigure::Today => "Today",
            MarketFigure::Price => "Price",
        }
    }

    const fn next(self) -> Self {
        match self {
            MarketFigure::Today => MarketFigure::Price,
            MarketFigure::Price => MarketFigure::Today,
        }
    }
}

/// What the tab keeps while another one shows: signals, so a clone is the same
/// state. The scroll position needs no place here: the shell restores it.
#[derive(Clone, Copy)]
pub struct MarketsState {
    /// The search text: the header's field writes it, the body reads it.
    pub query: RwSignal<String>,
    /// The list that shows while the search text is blank.
    pub list: RwSignal<MarketList>,
    /// What the figure column shows.
    pub figure: RwSignal<MarketFigure>,
}

impl Default for MarketsState {
    fn default() -> Self {
        Self {
            query: RwSignal::new(String::new()),
            list: RwSignal::new(MarketList::default()),
            figure: RwSignal::new(MarketFigure::default()),
        }
    }
}

/// The tab's body, over the teal wash.
pub struct MarketsTab {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub state: MarketsState,
}

impl Component for MarketsTab {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let MarketsState {
            query,
            list,
            figure,
        } = self.state;
        let query = query.get();
        let searching = !query.trim().is_empty();
        let found = if searching {
            search(&query)
        } else {
            list.get().assets().to_vec()
        };

        scroll_view(
            safe_area(
                column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .child(SizedBox(None, Some(18.0)))
                    .when(!searching, |page| {
                        page.child(component(Indices)).child(Padding(
                            EdgeInsets {
                                // Less than the gutter: the first list's name
                                // stands inside its button.
                                left: 14.0,
                                right: theme::GUTTER,
                                top: 22.0,
                                bottom: 10.0,
                            },
                            row()
                                .main_axis(MainAxisAlignment::SpaceBetween)
                                .cross_axis(CrossAxisAlignment::Center)
                                .child(component(ListControl { selected: list }))
                                .child(component(FigureSwitch {
                                    shown: figure.get().label(),
                                    on_press: Rc::new(move || {
                                        figure.update(|figure| *figure = figure.next())
                                    }),
                                })),
                        ))
                    })
                    .child(if found.is_empty() {
                        Either::Left(Padding(
                            EdgeInsets {
                                left: 24.0,
                                right: 24.0,
                                // The page has given the first 18 px.
                                top: 2.0,
                                bottom: 20.0,
                            },
                            text(NO_MATCH).style(theme::EMPTY.style(theme::TEXT_MUTED)),
                        ))
                    } else {
                        Either::Right(component(Results {
                            assets: found,
                            figure: figure.get(),
                            nav: self.props.nav.clone(),
                        }))
                    })
                    .child(SizedBox(None, Some(theme::GUTTER))),
            )
            .top(false),
        )
        .controller(self.props.scroll.clone())
        .dismiss_keyboard_on_drag(true)
    }
}

/// The market's status and the three index cards.
struct Indices;

impl Component for Indices {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let cards = INDICES
            .into_iter()
            .fold(row().gap(INDEX_GAP), |cards, index| {
                cards.flex(1, component(IndexCard { index }))
            });
        Padding(
            EdgeInsets::symmetric(theme::GUTTER, 0.0),
            column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .gap(12.0)
                .child(
                    row()
                        .cross_axis(CrossAxisAlignment::Center)
                        .gap(8.0)
                        .child(
                            colored_box()
                                .fill(theme::AMBER)
                                .radius(STATUS_DOT / 2.0)
                                .size(STATUS_DOT, STATUS_DOT),
                        )
                        .child(text(MARKET_STATUS).style(theme::CAPTION.style(theme::TEXT_MUTED))),
                )
                .child(cards),
        )
    }
}

struct IndexCard {
    index: Index,
}

impl Component for IndexCard {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let tone = Tone::of(self.index.day);
        container(Padding(
            EdgeInsets {
                left: 14.0,
                right: 14.0,
                top: 14.0,
                bottom: 13.0,
            },
            column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .gap(10.0)
                .child(text(self.index.name).style(theme::CARD_TITLE.style(theme::TEXT)))
                .child(
                    SizedBox(None, Some(INDEX_LINE_HEIGHT)).child(component(SmallLine {
                        values: self.index.sparkline(),
                        tone,
                        stroke: INDEX_LINE_STROKE,
                    })),
                )
                .child(
                    text(signed_percent(self.index.day))
                        .style(theme::TITLE.style(theme::tone_color(tone))),
                ),
        ))
        .fill(theme::PANEL)
        .radius(theme::INDEX_RADIUS)
    }
}

/// The control `Watchlist Stocks Crypto`: a tap writes the list into
/// `selected`. An OS segmented control would replace this component and
/// nothing else.
struct ListControl {
    selected: RwSignal<MarketList>,
}

impl Component for ListControl {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        MarketList::ALL.into_iter().fold(row(), |lists, list| {
            lists.child(component(ListButton {
                list,
                selected: self.selected,
            }))
        })
    }
}

struct ListButton {
    list: MarketList,
    selected: RwSignal<MarketList>,
}

impl Component for ListButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (list, selected) = (self.list, self.selected);
        let on = selected.get() == list;
        let (ground, ink) = if on {
            (theme::SELECTED, theme::TEXT)
        } else {
            (Color::TRANSPARENT, theme::TEXT_MUTED)
        };
        let button = semantics(
            GestureDetector(
                container(Padding(
                    EdgeInsets::symmetric(
                        SEGMENT_INSET,
                        (theme::CONTROL_SIZE - f64::from(theme::SEGMENT.line)) / 2.0,
                    ),
                    text(list.label()).style(theme::SEGMENT.style(ink)),
                ))
                .fill(ground)
                .radius(theme::CONTROL_RADIUS),
            )
            .on_tap(move |_: &mut ()| selected.set(list)),
        )
        .button()
        .label(list.label());
        if on { button.value("Selected") } else { button }
    }
}

/// The card with one row for each asset.
struct Results {
    assets: Vec<AssetId>,
    figure: MarketFigure,
    nav: AppNav,
}

impl Component for Results {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let rows = self.assets.iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, &id| {
                let asset = id.asset();
                let nav = self.nav.clone();
                let today = Tone::of(asset.day);
                let (figure, tone) = match self.figure {
                    MarketFigure::Today => (signed_percent(asset.day), today),
                    MarketFigure::Price => (usd(asset.price), Tone::Plain),
                };
                rows.child(component(AssetRow {
                    disc: LetterDisc::row(asset),
                    name: asset.name,
                    line: Some((asset.sparkline(), today)),
                    figure,
                    tone,
                    on_press: Some(Rc::new(move || nav.open(Sheet::Asset(id)))),
                }))
            },
        );
        Padding(
            EdgeInsets::symmetric(theme::GUTTER, 0.0),
            container(Padding(EdgeInsets::symmetric(0.0, 6.0), rows))
                .fill(theme::PANEL)
                .radius(theme::PANEL_RADIUS),
        )
    }
}

/// The middle of the header on this tab, between the avatar and the add
/// button and [`theme::CONTROL_SIZE`] high: the search field's place.
pub struct MarketsHeader {
    /// The state it shares with the body.
    pub state: MarketsState,
}

impl Component for MarketsHeader {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let query = self.state.query;
        let pad_y = (theme::CONTROL_SIZE - f64::from(theme::ROW.line)) / 2.0;
        stack()
            .child(
                // The field is the whole pill, so a tap on the icon types too.
                text_input(query.get(), move |_: &mut (), text| query.set(text))
                    .label("Search")
                    .placeholder("Search")
                    .placeholder_color(theme::TEXT_MUTED)
                    .text_style(theme::ROW.style(theme::TEXT))
                    .autocorrect(false)
                    .background(theme::CONTROL)
                    .border_color(theme::CONTROL_BORDER)
                    .border_width(SEARCH_BORDER)
                    .corner_radius(theme::CONTROL_RADIUS)
                    .padding(SEARCH_TEXT_LEFT, pad_y),
            )
            .child(ignore_pointer(Padding(
                EdgeInsets {
                    left: SEARCH_ICON_LEFT,
                    right: 0.0,
                    top: (theme::CONTROL_SIZE - SEARCH_ICON) / 2.0,
                    bottom: 0.0,
                },
                icon(icons::SEARCH)
                    .size(SEARCH_ICON)
                    .color(theme::TEXT_SEARCH),
            )))
    }
}
