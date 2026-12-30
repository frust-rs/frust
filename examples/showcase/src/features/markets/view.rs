//! The Markets tab and its search field in the header.

use std::rc::Rc;

use frust::{
    Color, Component, CrossAxisAlignment, EdgeInsets, Either, GestureDetector, Get,
    MainAxisAlignment, Padding, RwSignal, Set, SizedBox, View, colored_box, column, component,
    container, icon, ignore_pointer, row, safe_area, scroll_view, semantics, stack, text,
    text_input,
};

use super::view_model::{IndexQuote, MarketRow, MarketsViewModel};
use crate::data::models::MarketList;
use crate::routing::{AppNav, Sheet};
use crate::shell::TabProps;
use crate::theme;
use crate::ui::charts::small_line::SmallLine;
use crate::ui::icons;
use crate::ui::widgets::{AssetRow, FigureSwitch, LetterDisc};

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

/// What the search shows when no asset matches.
pub const NO_MATCH: &str = "Nothing matches. Try a company, a coin or a ticker like QLLN.";

/// The tab's body, over the teal wash.
pub struct MarketsView {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub vm: MarketsViewModel,
}

impl Component for MarketsView {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let searching = vm.is_searching();
        let rows = vm.rows();

        scroll_view(
            safe_area(
                column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .child(SizedBox(None, Some(18.0)))
                    .when(!searching, |page| {
                        page.child(component(Indices { vm })).child(Padding(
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
                                .child(component(ListControl { selected: vm.list }))
                                .child(component(FigureSwitch {
                                    shown: vm.figure_label(),
                                    on_press: Rc::new(move || vm.show_next_figure()),
                                })),
                        ))
                    })
                    .child(if rows.is_empty() {
                        Either::Left(Padding(
                            EdgeInsets {
                                left: 24.0,
                                right: 24.0,
                                top: 20.0,
                                bottom: 20.0,
                            },
                            text(NO_MATCH).style(theme::EMPTY.style(theme::TEXT_MUTED)),
                        ))
                    } else {
                        Either::Right(component(Results {
                            rows,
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
struct Indices {
    vm: MarketsViewModel,
}

impl Component for Indices {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let cards = self
            .vm
            .indices()
            .into_iter()
            .fold(row().gap(INDEX_GAP), |cards, quote| {
                cards.flex(1, component(IndexCard { quote }))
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
                        .child(
                            text(self.vm.status()).style(theme::CAPTION.style(theme::TEXT_MUTED)),
                        ),
                )
                .child(cards),
        )
    }
}

struct IndexCard {
    quote: IndexQuote,
}

impl Component for IndexCard {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let quote = &self.quote;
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
                .child(text(quote.name).style(theme::CARD_TITLE.style(theme::TEXT)))
                .child(
                    SizedBox(None, Some(INDEX_LINE_HEIGHT)).child(component(SmallLine {
                        values: quote.line.clone(),
                        tone: quote.tone,
                        stroke: INDEX_LINE_STROKE,
                    })),
                )
                .child(
                    text(quote.change.clone())
                        .style(theme::TITLE.style(theme::tone_color(quote.tone))),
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
    rows: Vec<MarketRow>,
    nav: AppNav,
}

impl Component for Results {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let rows = self.rows.iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, market| {
                let nav = self.nav.clone();
                let id = market.asset.id;
                rows.child(component(AssetRow {
                    disc: LetterDisc::row(&market.asset),
                    name: market.asset.name,
                    line: Some(market.line.clone()),
                    figure: market.figure.clone(),
                    tone: market.tone,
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
    pub vm: MarketsViewModel,
}

impl Component for MarketsHeader {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let pad_y = (theme::CONTROL_SIZE - f64::from(theme::ROW.line)) / 2.0;
        stack()
            .child(
                // The field is the whole pill, so a tap on the icon types too.
                text_input(vm.query.get(), move |_: &mut (), text| vm.set_query(text))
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
