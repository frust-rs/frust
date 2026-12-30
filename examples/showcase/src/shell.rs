//! The main screen: the OS tab bar, the wash behind the tabs, the header and
//! the body of the chosen tab.

mod tab;

use std::cell::RefCell;
use std::rc::Rc;

use frust::kurbo::{Point, Size};
use frust::motion::animated_opacity;
use frust::motion::patterns::{FadeThrough, SharedAxis};
use frust::motion::switcher::pattern_switcher;
use frust::peniko::{Brush, Gradient};
use frust::{
    Align, Alignment, AnimateTo, Color, Component, CrossAxisAlignment, Curve, EdgeInsets,
    EitherOf3, FrameTime, Get, MotionExtras, Padding, RwSignal, ScrollController, SizedBox, Theme,
    Timing, TransitionDriver, Update, View, canvas, clip, colored_box, column, component,
    container, icon, ignore_pointer, make_driver, row, safe_area, semantics, stack, text,
};
use frust_native_widgets::{TabIcon, TabItem, native_scaffold};

pub use self::tab::{Tab, TabProps};
use crate::data::repository;
use crate::features::insights::{InsightsView, InsightsViewModel};
use crate::features::markets::{MarketsHeader, MarketsState, MarketsTab};
use crate::features::portfolio::{PortfolioView, PortfolioViewModel};
use crate::routing::{AppNav, Sheet};
use crate::theme;
use crate::theme::Tint;
use crate::ui::icons;
use crate::ui::widgets::RoundButton;

/// The avatar's figure, larger than its slot so its shoulders are cut.
const AVATAR_FIGURE_SIZE: f64 = 36.0;
/// The space between the header's three parts.
const HEADER_GAP: f64 = 12.0;
/// How far above the OS bar the page begins to fade.
const FADE_ABOVE_BAR: f64 = 24.0;
/// How far down the fade the ground is solid, as a part of its height.
const FADE_SOLID_FROM: f32 = 0.8;
/// How much of the body's top the wash is drawn over again, fading out.
const TOP_FADE: f64 = 12.0;
/// How long a second tap on a tab takes to reach the top.
const TO_TOP: AnimateTo = AnimateTo {
    duration_ms: 350.0,
    curve: Curve::EaseInOut,
};

/// The chosen tab and the one before it, which gives the change its direction.
#[derive(Clone, Copy, Default)]
struct Selection {
    current: Tab,
    previous: Tab,
}

/// The main screen.
pub struct Shell {
    /// Opens sheets.
    pub nav: AppNav,
}

/// What the main screen keeps, for itself and for the tabs.
pub struct ShellState {
    selection: RwSignal<Selection>,
    /// Second taps on the showing tab, counted by the OS bar's handler.
    to_top: RwSignal<u32>,
    /// How many of them a build has answered.
    answered: u32,
    /// The tab the last build showed.
    shown: Tab,
    scrolls: [ScrollController; 3],
    portfolio: PortfolioViewModel,
    insights: InsightsViewModel,
    markets: MarketsState,
}

impl Component for Shell {
    type State = ShellState;

    fn init(&self) -> ShellState {
        // The tabs' view models live here: they outlast a tab's body.
        let repo = repository();
        ShellState {
            selection: RwSignal::new(Selection::default()),
            to_top: RwSignal::new(0),
            answered: 0,
            shown: Tab::default(),
            scrolls: std::array::from_fn(|_| ScrollController::new()),
            portfolio: PortfolioViewModel::new(repo),
            insights: InsightsViewModel::new(repo),
            markets: MarketsState::default(),
        }
    }

    fn build(&self, state: &mut ShellState) -> impl View<ShellState> {
        let Selection { current, previous } = state.selection.get();
        let scroll = state.scrolls[current as usize].clone();
        if state.shown != current {
            state.shown = current;
            // The tab's body is built anew and would start at its top. The
            // jump waits for its scroller and puts it back where it was.
            scroll.jump_to(scroll.offset());
        }
        let taps = state.to_top.get();
        if taps != state.answered {
            state.answered = taps;
            scroll.animate_to(0.0, TO_TOP);
        }

        let props = TabProps {
            nav: self.nav.clone(),
            scroll,
        };
        let body = match current {
            Tab::Portfolio => EitherOf3::A(component(PortfolioView {
                props,
                vm: state.portfolio,
            })),
            Tab::Insights => EitherOf3::B(component(InsightsView {
                props,
                vm: state.insights,
            })),
            Tab::Markets => EitherOf3::C(component(MarketsTab {
                props,
                state: state.markets,
            })),
        };
        let page = safe_area(
            column()
                .cross_axis(CrossAxisAlignment::Stretch)
                .child(SizedBox(None, Some(theme::HEADER_TOP)))
                .child(component(Header {
                    tab: current,
                    nav: self.nav.clone(),
                    markets: state.markets,
                }))
                .child(SizedBox(None, Some(theme::HEADER_BOTTOM)))
                .flex(
                    1,
                    pattern_switcher(current.id(), SharedAxis::X, body)
                        .reverse(current < previous)
                        .timing(theme::TAB_CHANGE),
                ),
        )
        .bottom(false);

        let selection = state.selection;
        let to_top = state.to_top;
        // The bar is the OS's own, over everything Frust draws: a page that
        // covers this screen does not cover the bar. No tabs, no bar.
        let shown: &[Tab] = if self.nav.page_is_up() {
            &[]
        } else {
            &Tab::ALL
        };
        let tabs = shown
            .iter()
            .map(|tab| {
                TabItem::new(
                    tab.id(),
                    tab.title(),
                    TabIcon::apple_symbol_with_bytes(tab.symbol(), tab.png()),
                )
            })
            .collect();
        stack().child(component(Wash { tab: current })).child(
            native_scaffold(
                stack()
                    .child(page)
                    .child(component(TopFade { tab: current }))
                    .child(component(BottomFade)),
            )
            // Its fade has a band at the top too, which would lay the ground
            // over the wash. `BottomFade` is the bottom one.
            .no_edge_fade()
            .tabs(tabs, current.id())
            .on_tab_select(move |id| {
                if let Some(tab) = Tab::from_id(id.as_str()) {
                    selection.update(|selection| {
                        if selection.current != tab {
                            *selection = Selection {
                                current: tab,
                                previous: selection.current,
                            };
                        }
                    });
                }
            })
            .on_tab_reselect(move |_| to_top.update(|taps| *taps += 1)),
        )
    }
}

/// The black ground and the three washes, the chosen tab's shown.
struct Wash {
    tab: Tab,
}

impl Component for Wash {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        Tab::ALL.into_iter().fold(
            stack().child(colored_box().fill(theme::GROUND).expand()),
            |layers, tab| {
                let shown = if tab == self.tab { 1.0 } else { 0.0 };
                layers.child(
                    animated_opacity(
                        shown,
                        colored_box().fill_brush(tab.tint().gradient()).expand(),
                    )
                    .timing(theme::TAB_CHANGE),
                )
            },
        )
    }
}

/// One wash layer's opacity on its way to a new value, on the clock
/// [`Wash`]'s `animated_opacity` runs.
#[derive(Default)]
struct Mix {
    from: f64,
    to: f64,
    driver: Option<TransitionDriver>,
}

impl Mix {
    fn value(&self) -> f64 {
        self.driver.as_ref().map_or(self.to, |driver| {
            self.from + (self.to - self.from) * driver.value()
        })
    }

    fn advance(&mut self, to: f64, now: FrameTime, timing: Timing) -> f64 {
        if to != self.to {
            self.from = self.value();
            self.to = to;
            self.driver = Some(make_driver(timing).0);
        }
        if let Some(driver) = &mut self.driver {
            driver.advance(now);
        }
        self.value()
    }
}

/// The wash's colour `y` below the screen's top while its layers stand at
/// `opacities`, in [`Tab::ALL`]'s order: the same stops and the same layering as
/// [`Wash`] draws.
fn wash_at(opacities: [f64; 3], y: f64) -> Color {
    let mix = |from: Color, to: Color, part: f64| {
        Color::new(std::array::from_fn(|i| {
            from.components[i] + (to.components[i] - from.components[i]) * part as f32
        }))
    };
    Tab::ALL
        .into_iter()
        .zip(opacities)
        .fold(theme::GROUND, |under, (tab, opacity)| {
            let Tint { top, middle } = tab.tint();
            let tint = if y < Tint::MIDDLE_Y {
                mix(top, middle, y / Tint::MIDDLE_Y)
            } else {
                let part = (y - Tint::MIDDLE_Y) / (Tint::END_Y - Tint::MIDDLE_Y);
                mix(middle, theme::GROUND, part.min(1.0))
            };
            mix(under, tint, opacity)
        })
}

/// The body's top edge: rows fade out as they reach the header. The wash is
/// drawn once more over the first [`TOP_FADE`] of the body, from solid to
/// clear.
///
/// A layer per tab, faded as [`Wash`] fades its own, would not add up to the
/// wash's colour half way through a tab change, so the strip is one gradient in
/// the colour the three layers make together.
struct TopFade {
    tab: Tab,
}

impl Component for TopFade {
    type State = Rc<RefCell<[Mix; 3]>>;

    fn init(&self) -> Self::State {
        let shown = self.tab;
        Rc::new(RefCell::new(Tab::ALL.map(|tab| {
            let opacity = if tab == shown { 1.0 } else { 0.0 };
            Mix {
                from: opacity,
                to: opacity,
                driver: None,
            }
        })))
    }

    fn build(&self, mixes: &mut Self::State) -> impl View<Self::State> {
        let mixes = Rc::clone(mixes);
        let chosen = self.tab;
        // The wash's layers ask for the frames of a tab change; a canvas
        // cannot, and needs none of its own.
        ignore_pointer(canvas(move |scene, size: Size, ctx| {
            let theme = Theme::from_paint_ctx(ctx);
            let timing = if theme.is_some_and(|theme| theme.motion.reduce_motion) {
                let fade = MotionExtras::of(theme).reduced_fade_duration();
                Timing::Duration(fade, Curve::Linear)
            } else {
                theme::TAB_CHANGE
            };
            let mut mixes = mixes.borrow_mut();
            let opacities = std::array::from_fn(|i| {
                let to = if Tab::ALL[i] == chosen { 1.0 } else { 0.0 };
                mixes[i].advance(to, ctx.frame_time(), timing)
            });
            // Where the header ends, under the status bar. Read as it paints:
            // the inset changes without a build.
            let body = ctx.window_insets().padding().top
                + theme::HEADER_TOP
                + theme::CONTROL_SIZE
                + theme::HEADER_BOTTOM;
            let top = Point::new(0.0, body);
            let stops = [0.0, 0.5, 1.0].map(|part: f32| {
                let colour = wash_at(opacities, body + TOP_FADE * f64::from(part));
                (part, colour.with_alpha(1.0 - part))
            });
            let fade =
                Gradient::new_linear(top, Point::new(0.0, body + TOP_FADE)).with_stops(stops);
            scene.fill_rect_brush(top, Size::new(size.width, TOP_FADE), &Brush::Gradient(fade));
        }))
    }
}

/// The row at the top of every tab: the avatar, the tab's own middle and the
/// add button.
struct Header {
    tab: Tab,
    nav: AppNav,
    markets: MarketsState,
}

impl Component for Header {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let middle = match self.tab {
            Tab::Portfolio => EitherOf3::A(SizedBox(None, Some(theme::CONTROL_SIZE))),
            Tab::Insights => EitherOf3::B(Align(
                Alignment::CENTER,
                semantics(text(self.tab.title()).style(theme::TITLE.style(theme::TEXT)))
                    .heading(1)
                    .label(self.tab.title()),
            )),
            Tab::Markets => EitherOf3::C(component(MarketsHeader {
                state: self.markets,
            })),
        };
        let nav = self.nav.clone();
        Padding(
            EdgeInsets::symmetric(theme::GUTTER, 0.0),
            SizedBox(None, Some(theme::CONTROL_SIZE)).child(
                row()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .gap(HEADER_GAP)
                    .child(component(Avatar))
                    .flex(
                        1,
                        pattern_switcher(self.tab.id(), FadeThrough, middle)
                            .timing(theme::TAB_CHANGE),
                    )
                    .child(component(RoundButton {
                        icon: icons::PLUS,
                        label: "Add transaction".to_string(),
                        ink: theme::TEXT,
                        icon_size: 24.0,
                        on_press: Rc::new(move || nav.open(Sheet::Add(None))),
                    })),
            ),
        )
    }
}

/// The owner's picture: a figure cut by its disc.
struct Avatar;

impl Component for Avatar {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let size = theme::CONTROL_SIZE;
        SizedBox(Some(size), Some(size)).child(
            clip(
                container(Align(
                    Alignment::new(0.0, 1.0),
                    icon(icons::PERSON)
                        .size(AVATAR_FIGURE_SIZE)
                        .color(theme::AVATAR_FIGURE),
                ))
                .fill(theme::AVATAR)
                .expand(),
            )
            .radius(theme::CONTROL_RADIUS),
        )
    }
}

/// The page's end at the bottom of the screen: rows fade out where the OS bar
/// floats over them. Only iOS floats it, and the bottom inset the page is given
/// says so. The Android bar and the drawn one stand under the page and take
/// that inset, so nothing is drawn there.
struct BottomFade;

impl Component for BottomFade {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        // Read as it paints: the inset changes without a build.
        ignore_pointer(canvas(|scene, size: Size, ctx| {
            let inset = ctx.window_insets().padding().bottom;
            if inset <= 0.0 {
                return;
            }
            let height = inset + FADE_ABOVE_BAR;
            let top = Point::new(0.0, size.height - height);
            let fade = Gradient::new_linear(top, Point::new(0.0, size.height)).with_stops([
                (0.0, theme::GROUND.with_alpha(0.0)),
                (FADE_SOLID_FROM, theme::GROUND),
                (1.0, theme::GROUND),
            ]);
            scene.fill_rect_brush(top, Size::new(size.width, height), &Brush::Gradient(fade));
        }))
    }
}

#[cfg(test)]
mod tests {
    use frust::kurbo::Rect;
    use frust::testing::{Tester, TesterOptions};
    use frust::{WindowEdgeInsets, WindowInsets, WindowMetrics};
    use frust_scene::Command;

    use super::*;

    /// The gradient boxes a [`BottomFade`] alone on the screen paints.
    fn fades<V: View<()>>(tester: &mut Tester<(), V>) -> Vec<Rect> {
        tester
            .scene()
            .commands()
            .iter()
            .filter_map(|command| match command {
                Command::FillRect {
                    rect,
                    brush: Brush::Gradient(_),
                    transform,
                } => Some(transform.transform_rect_bbox(*rect)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_page_fades_out_under_a_floating_bar_only() {
        let size = Size::new(390.0, 844.0);
        let mut tester = Tester::new_with(size, &TesterOptions::default(), || {
            ((), |_: &mut ()| component(BottomFade))
        });
        tester.pump_and_settle();
        assert_eq!(fades(&mut tester), []);

        // The bar comes, and goes again.
        for (bottom, expected) in [
            (83.0, vec![Rect::new(0.0, 737.0, 390.0, 844.0)]),
            (0.0, vec![]),
        ] {
            let insets = WindowInsets {
                view_padding: WindowEdgeInsets::new(0.0, 47.0, 0.0, bottom),
                ..WindowInsets::default()
            };
            tester.set_metrics(WindowMetrics::new(size, 1.0, insets));
            tester.pump_and_settle();
            assert_eq!(fades(&mut tester), expected, "{bottom}");
        }
    }
}
