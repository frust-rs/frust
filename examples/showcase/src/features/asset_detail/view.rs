//! One asset: its price, its figures and, for a stock, its earnings.
//!
//! On a phone this is the body of an OS sheet, where no OS control and no
//! overlay is shown: everything here is drawn, in the sheet's own place.

use std::rc::Rc;

use frust::kurbo::Point;
use frust::peniko::Gradient;
use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, Either, Get, MainAxisAlignment,
    Padding, RwSignal, ScrollController, Set, SizedBox, Update, View, colored_box, column,
    component, container, ignore_pointer, row, scroll_view, semantics, stack, text,
};

use super::earnings::Earnings;
use crate::data::format::{signed_usd, split_usd, usd};
use crate::data::mock::{EARNINGS, LATEST_QUARTER, RATING, RATING_PARTS};
use crate::data::models::{Asset, AssetId, AssetKind, MarketList, PricePath, Range, Tone};
use crate::routing::{Sheet, SheetScope};
use crate::theme;
use crate::ui::charts::value::{ASSET_HEIGHT, ValueChart};
use crate::ui::icons;
use crate::ui::widgets::{
    DisclosureRow, LetterDisc, PillButton, RangeControl, RoundButton, ValueRow,
};

/// The space between the change and when it was.
const WORD_GAP: f64 = 4.0;
const STAR_SIZE: f64 = 22.0;
/// The summary card's box on the design's screen: its glow is laid out for it.
const SUMMARY: (f64, f64) = (350.0, 88.0);
/// The way the summary card's glow runs, from the top right (CSS `200deg`), and
/// how far along it has reached the card's own colour.
const GLOW_DEGREES: f64 = 200.0;
const GLOW_END: f32 = 0.6;
/// The foot: the button, the space under it, and the fade over it.
const FOOT_TOP: f64 = 34.0;
const FOOT_BOTTOM: f64 = 28.0;
const FOOT: f64 = FOOT_TOP + theme::SHEET_BUTTON + FOOT_BOTTOM;
/// How far down the foot the rows behind it are gone.
const FOOT_SOLID: f32 = 0.45;
/// A rating bar, and the columns beside it.
const BAR_HEIGHT: f64 = 6.0;
const BAR_NAME: f64 = 76.0;
const BAR_FIGURE: f64 = 28.0;

/// The sheet's body.
pub struct AssetSheet {
    /// The asset.
    pub asset: AssetId,
    /// Closes or replaces the sheet.
    pub scope: SheetScope,
}

/// What the sheet keeps while the earnings stand in the detail's place. It goes
/// with the sheet, the star too.
#[derive(Clone)]
pub struct AssetSheetState {
    earnings: RwSignal<bool>,
    starred: RwSignal<bool>,
    range: RwSignal<Range>,
    rating: RwSignal<bool>,
    market_cap: RwSignal<bool>,
    scroll: ScrollController,
}

impl Component for AssetSheet {
    type State = AssetSheetState;

    fn init(&self) -> AssetSheetState {
        let watched = MarketList::Watchlist.assets().contains(&self.asset);
        AssetSheetState {
            earnings: RwSignal::new(false),
            starred: RwSignal::new(watched),
            range: RwSignal::new(Range::Year),
            rating: RwSignal::new(false),
            market_cap: RwSignal::new(false),
            scroll: ScrollController::new(),
        }
    }

    fn build(&self, state: &mut AssetSheetState) -> impl View<AssetSheetState> {
        let earnings = state.earnings;
        // On a page Back returns from the earnings. In Android's OS sheet it
        // closes the sheet: the dialog takes the press, and the app never sees it.
        if earnings.get() {
            self.scope.hold_back(move || earnings.set(false));
            Either::Left(component(Earnings {
                asset: self.asset,
                on_close: Rc::new(move || earnings.set(false)),
            }))
        } else {
            self.scope.release_back();
            Either::Right(component(Detail {
                asset: self.asset.asset(),
                scope: self.scope.clone(),
                state: state.clone(),
            }))
        }
    }
}

/// The asset itself, with "Add transaction" pinned over the rows.
struct Detail {
    asset: &'static Asset,
    scope: SheetScope,
    state: AssetSheetState,
}

impl Component for Detail {
    /// The chart's scrubbed sample.
    type State = RwSignal<Option<usize>>;

    fn init(&self) -> Self::State {
        // Back from the earnings, the rows stand where they were.
        let scroll = &self.state.scroll;
        scroll.jump_to(scroll.offset());
        RwSignal::new(None)
    }

    fn build(&self, scrub: &mut Self::State) -> impl View<Self::State> {
        let scrub = *scrub;
        let asset = self.asset;
        let AssetSheetState {
            earnings,
            starred,
            range,
            rating,
            market_cap,
            ref scroll,
        } = self.state;
        let path = asset.path(range.get());
        let (star, star_ink, star_label) = if starred.get() {
            (icons::STAR_FILLED, theme::AMBER, "Stop watching")
        } else {
            (icons::STAR, theme::TEXT, "Watch")
        };
        let (close, add, id) = (self.scope.clone(), self.scope.clone(), asset.id);
        let latest = &EARNINGS[LATEST_QUARTER];

        stack()
            .child(
                scroll_view(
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
                                    icon: icons::BACK,
                                    label: "Back".to_string(),
                                    ink: theme::TEXT,
                                    icon_size: 24.0,
                                    on_press: Rc::new(move || close.close()),
                                }))
                                .child(
                                    row()
                                        .cross_axis(CrossAxisAlignment::Center)
                                        .gap(10.0)
                                        .child(component(LetterDisc::header(asset)))
                                        .child(
                                            text(asset.name)
                                                .style(theme::TITLE.style(theme::TEXT))
                                                .heading(1),
                                        ),
                                )
                                .child(component(RoundButton {
                                    icon: star,
                                    label: star_label.to_string(),
                                    ink: star_ink,
                                    icon_size: STAR_SIZE,
                                    on_press: Rc::new(move || {
                                        starred.update(|starred| *starred = !*starred)
                                    }),
                                })),
                        ))
                        .child(SizedBox(None, Some(18.0)))
                        .child(component(Price {
                            path: path.clone(),
                            scrub,
                        }))
                        .child(SizedBox(None, Some(12.0)))
                        .child(component(ValueChart {
                            path,
                            height: ASSET_HEIGHT,
                            scrub,
                        }))
                        .child(SizedBox(None, Some(14.0)))
                        .child(Padding(
                            EdgeInsets::symmetric(theme::GUTTER, 0.0),
                            column()
                                .cross_axis(CrossAxisAlignment::Stretch)
                                .child(component(RangeControl {
                                    selected: range,
                                    ground: theme::SHEET,
                                }))
                                .child(SizedBox(None, Some(16.0)))
                                .child(component(Summary { asset }))
                                .child(SizedBox(None, Some(12.0)))
                                .child(
                                    container(Padding(
                                        EdgeInsets::symmetric(0.0, 4.0),
                                        column()
                                            .cross_axis(CrossAxisAlignment::Stretch)
                                            .when(asset.kind == AssetKind::Stock, |rows| {
                                                rows.child(component(ValueRow {
                                                    title: "Earnings".to_string(),
                                                    figure: latest.headline(),
                                                    tone: latest.tone(),
                                                    height: theme::DETAIL_ROW,
                                                    open: None,
                                                    on_press: Rc::new(move || earnings.set(true)),
                                                }))
                                                .child(component(DisclosureRow {
                                                    title: "Rating".to_string(),
                                                    figure: RATING.to_string(),
                                                    tone: Tone::Gain,
                                                    height: theme::DETAIL_ROW,
                                                    open: rating,
                                                    body: RatingBars,
                                                }))
                                            })
                                            .child(component(DisclosureRow {
                                                title: "Market cap".to_string(),
                                                figure: asset.market_value.to_string(),
                                                tone: Tone::Plain,
                                                height: theme::DETAIL_ROW,
                                                open: market_cap,
                                                body: Paid { asset },
                                            })),
                                    ))
                                    .fill(theme::SHEET)
                                    .radius(theme::PANEL_RADIUS),
                                ),
                        ))
                        .child(SizedBox(None, Some(FOOT))),
                )
                .controller(scroll.clone()),
            )
            .child(ignore_pointer(Align(
                Alignment::new(0.0, 1.0),
                SizedBox(None, Some(FOOT)).child(
                    colored_box()
                        .fill_brush(
                            Gradient::new_linear(Point::ZERO, Point::new(0.0, FOOT)).with_stops([
                                (0.0, theme::GROUND.with_alpha(0.0)),
                                (FOOT_SOLID, theme::GROUND),
                            ]),
                        )
                        .expand(),
                ),
            )))
            .child(Align(
                Alignment::new(0.0, 1.0),
                Padding(
                    EdgeInsets {
                        left: theme::GUTTER,
                        right: theme::GUTTER,
                        top: 0.0,
                        bottom: FOOT_BOTTOM,
                    },
                    component(PillButton {
                        label: "Add transaction".to_string(),
                        height: theme::SHEET_BUTTON,
                        fill: theme::TEXT,
                        ink: theme::ON_LIGHT,
                        on_press: Rc::new(move || add.replace(Sheet::Add(Some(id)))),
                    }),
                ),
            ))
    }
}

/// The price and its change, or both at the scrubbed sample. A component of its
/// own, so a scrub does not build the rest again.
struct Price {
    path: PricePath,
    scrub: RwSignal<Option<usize>>,
}

impl Component for Price {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let reading = self.path.reading(self.scrub.get());
        let (whole, cents) = split_usd(reading.value);
        let change = theme::CHANGE.style(theme::tone_color(reading.tone));
        Padding(
            EdgeInsets::symmetric(theme::GUTTER, 0.0),
            column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .child(
                    semantics(
                        row()
                            .cross_axis(CrossAxisAlignment::Baseline)
                            .child(text(whole).style(theme::PRICE.style(theme::TEXT)))
                            .child(text(cents).style(theme::PRICE_CENTS.style(theme::TEXT_MUTED))),
                    )
                    .heading(2)
                    .label(usd(reading.value)),
                )
                .child(SizedBox(None, Some(2.0)))
                .child(
                    row()
                        .gap(WORD_GAP)
                        .child(text(reading.change).style(change))
                        .child(text(reading.when).style(theme::CHANGE.style(theme::TEXT_MUTED))),
                ),
        )
    }
}

/// What the holding is worth and what it gained, on a card that glows in the
/// gain's colour.
struct Summary {
    asset: &'static Asset,
}

impl Component for Summary {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let asset = self.asset;
        let tone = Tone::of(asset.gain());
        let glow = if tone == Tone::Loss {
            theme::GLOW_LOSS
        } else {
            theme::GLOW_GAIN
        };
        let caption = || theme::CAPTION.style(theme::TEXT_BODY);
        container(Padding(
            EdgeInsets {
                left: 18.0,
                right: 18.0,
                top: 16.0,
                bottom: 18.0,
            },
            column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .gap(6.0)
                .child(
                    row()
                        .main_axis(MainAxisAlignment::SpaceBetween)
                        .child(text(format!("You own {}", asset.owned)).style(caption()))
                        .child(text("Total gain").style(caption())),
                )
                .child(
                    row()
                        .main_axis(MainAxisAlignment::SpaceBetween)
                        .child(text(usd(asset.value)).style(theme::SUMMARY.style(theme::TEXT)))
                        .child(
                            text(signed_usd(asset.gain()))
                                .style(theme::SUMMARY.style(theme::tone_color(tone))),
                        ),
                ),
        ))
        .fill_brush({
            let (start, end) = glow_line();
            Gradient::new_linear(start, end).with_stops([(0.0, glow), (GLOW_END, theme::SHEET)])
        })
        .radius(theme::PANEL_RADIUS)
    }
}

/// Where the summary card's glow starts and ends, as CSS lays a gradient of
/// [`GLOW_DEGREES`] over a box of [`SUMMARY`].
fn glow_line() -> (Point, Point) {
    let (sin, cos) = GLOW_DEGREES.to_radians().sin_cos();
    let (width, height) = SUMMARY;
    let half = (width * sin.abs() + height * cos.abs()) / 2.0;
    let (x, y) = (sin * half, -cos * half);
    let center = Point::new(width / 2.0, height / 2.0);
    (
        Point::new(center.x - x, center.y - y),
        Point::new(center.x + x, center.y + y),
    )
}

/// The three parts of the rating, under its row.
#[derive(Clone, Copy)]
struct RatingBars;

impl Component for RatingBars {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let line = f64::from(theme::CAPTION.line);
        Padding(
            EdgeInsets {
                left: 18.0,
                right: 18.0,
                top: 2.0,
                bottom: 18.0,
            },
            RATING_PARTS.into_iter().fold(
                column().cross_axis(CrossAxisAlignment::Stretch).gap(10.0),
                |bars, (name, points)| {
                    bars.child(
                        row()
                            .cross_axis(CrossAxisAlignment::Center)
                            .gap(12.0)
                            .child(
                                SizedBox(Some(BAR_NAME), Some(line)).child(
                                    text(name).style(theme::CAPTION.style(theme::TEXT_MUTED)),
                                ),
                            )
                            .flex(
                                1,
                                container(
                                    row()
                                        .flex(
                                            points,
                                            SizedBox(None, Some(BAR_HEIGHT)).child(
                                                colored_box()
                                                    .fill(theme::GAIN)
                                                    .radius(BAR_HEIGHT / 2.0)
                                                    .expand(),
                                            ),
                                        )
                                        .flex(100 - points, SizedBox(None, Some(BAR_HEIGHT))),
                                )
                                .fill(theme::TRACK)
                                .radius(BAR_HEIGHT / 2.0),
                            )
                            .child(SizedBox(Some(BAR_FIGURE), Some(line)).child(Align(
                                Alignment::new(1.0, 0.0),
                                text(points.to_string()).style(theme::CAPTION.style(theme::TEXT)),
                            ))),
                    )
                },
            ),
        )
    }
}

/// What was paid for the holding, under the market cap.
#[derive(Clone, Copy)]
struct Paid {
    asset: &'static Asset,
}

impl Component for Paid {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        Padding(
            EdgeInsets {
                left: 18.0,
                right: 18.0,
                top: 0.0,
                bottom: 18.0,
            },
            row()
                .main_axis(MainAxisAlignment::SpaceBetween)
                .child(text("You paid, in total").style(theme::CAPTION.style(theme::TEXT_MUTED)))
                .child(text(usd(self.asset.cost)).style(theme::CAPTION.style(theme::TEXT))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line is as long as the box is along its direction, so its ends lie on
    /// the lines through the two corners it runs between.
    #[test]
    fn the_glow_runs_from_above_the_top_right_down_to_the_left() {
        let (start, end) = glow_line();
        assert!((start.x - 209.6).abs() < 0.1 && (start.y + 51.1).abs() < 0.1);
        assert!((end.x - 140.4).abs() < 0.1 && (end.y - 139.1).abs() < 0.1);
        let along = (end - start).normalize();
        let corner = Point::new(SUMMARY.0, 0.0);
        assert!((corner - start).dot(along).abs() < 1e-9);
    }
}
