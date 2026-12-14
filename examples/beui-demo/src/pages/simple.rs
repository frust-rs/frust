//! Simple screens: the parts the simplified-UI work added, on one page that
//! reads on a phone-width column and on a wide desktop window — a metrics
//! switch, the text steps, a card grid, a form, a choice group, two
//! disclosures, timelines and the status tints.
//!
//! # Metrics
//!
//! The chips at the top pick beUI's [`BeuiMetrics`]: Comfortable, Touch, or
//! Large (comfortable with taller controls and bigger text, see
//! [`large_metrics`]). Each pushes [`metrics_theme`] through
//! `frust::set_app_theme`, the override slot the light/dark toggle writes too,
//! so a change keeps the live brightness. The selection is derived from the
//! live theme, so the chips start on whatever the app installed.
//!
//! # Width
//!
//! The page is a column capped at [`MAX_CONTENT_WIDTH`] and start-aligned; the
//! shell's page slot supplies the scroll view. The card grid and the choice
//! group add columns as the width allows, so a phone gets one column and a
//! desktop window several. State lives in a page-local [`frust::component`],
//! as on every section page.

use frust::{
    Align, Alignment, Brightness, Component, ConstrainedBox, CrossAxisAlignment, EdgeInsets,
    Padding, SizedBox, Theme, View, WrapCrossAlignment, column, component, container, grid, row,
    set_app_theme, text, use_context, wrap,
};
use frust_beui::components::alert::{AlertTone, alert};
use frust_beui::components::avatar::avatar;
use frust_beui::components::card::card;
use frust_beui::components::checkbox::checkbox;
use frust_beui::components::chip::{StatusBadgeTone, chip, status_badge};
use frust_beui::components::choice_group::{choice_card, choice_group};
use frust_beui::components::disclosure::{DisclosureVariant, disclosure};
use frust_beui::components::input::{input, textarea};
use frust_beui::components::key_value::{TimelineStep, TimelineStepState, timeline};
use frust_beui::components::select::{SelectOption, select, select_option, select_trigger};
use frust_beui::components::switch::switch;
use frust_beui::components::tabs::{TabsVariant, tabs, tabs_tab};
use frust_beui::overlay::OverlayAnchor;
use frust_beui::{BeuiMetrics, Density, StatusTone, theme_with_metrics, tint};

use crate::AppState;
use crate::nav::{caption, heading};

/// The widest the page's column lays out, in logical px.
pub const MAX_CONTENT_WIDTH: f64 = 1040.0;

/// The narrowest a card-grid column gets, in logical px.
const CARD_COLUMN_WIDTH: f64 = 220.0;

/// The narrowest a choice card's column gets, in logical px.
const CHOICE_COLUMN_WIDTH: f64 = 180.0;

/// The space between the cards of the grid, in logical px.
const CARD_GAP: f64 = 16.0;

/// The select's options.
const PLANS: [&str; 3] = ["Starter", "Pro", "Team"];

/// The choice group's cards: id (also the title) and description.
const SPEEDS: [(&str, &str); 3] = [
    ("Standard", "Arrives in three to five days"),
    ("Express", "Arrives tomorrow, signed for"),
    ("Overnight", "Arrives before noon, tracked"),
];

/// The six cards of the grid: a title and one line under it.
const CARDS: [(&str, &str); 6] = [
    ("Overview", "Everything that happened this week."),
    ("Orders", "128 new orders, 3 returns."),
    ("Customers", "Who bought, and who came back."),
    ("Reports", "Weekly and monthly summaries."),
    ("Billing", "Invoices, plans and payment methods."),
    ("Settings", "Team, notifications and access."),
];

/// One notice per status the page paints: the tone, its alert and badge
/// counterparts, and the text.
const NOTICES: [(StatusTone, AlertTone, StatusBadgeTone, &str, &str); 4] = [
    (
        StatusTone::Info,
        AlertTone::Info,
        StatusBadgeTone::Info,
        "Maintenance tonight",
        "Sync pauses from 01:00 to 02:00.",
    ),
    (
        StatusTone::Success,
        AlertTone::Success,
        StatusBadgeTone::Success,
        "Profile saved",
        "Your changes are live.",
    ),
    (
        StatusTone::Warning,
        AlertTone::Warning,
        StatusBadgeTone::Warning,
        "Storage almost full",
        "2.1 GB of 2.5 GB used.",
    ),
    (
        StatusTone::Danger,
        AlertTone::Danger,
        StatusBadgeTone::Danger,
        "Payment failed",
        "Update your card to keep your plan.",
    ),
];

/// The Large metric set: the comfortable one with taller controls and bigger
/// text, between comfortable and touch.
pub fn large_metrics() -> BeuiMetrics {
    let mut metrics = BeuiMetrics::comfortable();
    metrics.height_md = 44.0;
    metrics.height_lg = 48.0;
    metrics.height_input = 48.0;
    metrics.text_sm = 15.0;
    metrics.text_base = 17.0;
    metrics.min_touch_target = 44.0;
    metrics
}

/// The theme the metrics chips push: beUI's at `metrics`, with `brightness`
/// pinned — the shape the brightness toggle pushes, so either control keeps
/// the other's choice.
pub fn metrics_theme(metrics: BeuiMetrics, brightness: Brightness) -> Theme {
    theme_with_metrics(metrics).with_brightness(brightness)
}

/// Whether `metrics` is the Large set rather than plain comfortable.
fn is_large(metrics: &BeuiMetrics) -> bool {
    metrics.density == Density::Comfortable && metrics.height_md == large_metrics().height_md
}

/// This page's retained values. The metrics are not here: they live on the
/// app theme, which both the chips and the brightness toggle write.
pub struct State {
    name: String,
    notes: String,
    plan: Option<usize>,
    plan_open: bool,
    plan_anchor: OverlayAnchor,
    notify: bool,
    agree: bool,
    tab: String,
    speed: Option<&'static str>,
    nickname: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            name: String::new(),
            notes: String::new(),
            plan: Some(1),
            plan_open: false,
            plan_anchor: OverlayAnchor::new(),
            notify: true,
            agree: false,
            tab: "day".to_string(),
            speed: None,
            nickname: String::new(),
        }
    }
}

/// The page's interactive body.
struct SimplePage;

impl Component for SimplePage {
    type State = State;

    fn init(&self) -> State {
        State::default()
    }

    fn build(&self, state: &mut State) -> impl View<State> {
        let live = use_context::<Theme>();
        column()
            .child(Self::section("Metrics", Self::metrics_bar(live.as_ref())))
            .child(Self::section("Text steps", Self::text_steps(live.as_ref())))
            .child(Self::section("Card grid", Self::cards()))
            .child(Self::section("Form", Self::form(state)))
            .child(Self::section("Choice group", Self::choices(state)))
            .child(Self::section("Disclosures", Self::disclosures(state)))
            .child(Self::section("Timelines", Self::timelines()))
            .child(Self::section("Status tints", Self::notices(live.as_ref())))
            .cross_axis(CrossAxisAlignment::Stretch)
    }
}

impl SimplePage {
    /// A vertical spacer.
    fn gap(height: f64) -> impl View<State> {
        SizedBox(None, Some(height))
    }

    /// One titled block of the column.
    fn section(title: &str, body: impl View<State>) -> impl View<State> {
        column()
            .child(text(title.to_string()).size(16.0))
            .child(Self::gap(10.0))
            .child(body)
            .child(Self::gap(28.0))
            .cross_axis(CrossAxisAlignment::Stretch)
    }

    /// The three metrics chips and what the live set resolves to.
    fn metrics_bar(live: Option<&Theme>) -> impl View<State> {
        let brightness = live.map_or(Brightness::Light, |t| t.brightness);
        let metrics = BeuiMetrics::resolve(live);
        let large = is_large(&metrics);
        let touch = metrics.density == Density::Touch;
        let comfortable = !large && !touch;
        let pick = move |set: BeuiMetrics| {
            move |_: &mut State| set_app_theme(metrics_theme(set, brightness))
        };
        let controls = wrap()
            .spacing(8.0)
            .run_spacing(8.0)
            .cross_alignment(WrapCrossAlignment::Center)
            .child(
                chip("Comfortable")
                    .selected(comfortable)
                    .on_press(pick(BeuiMetrics::comfortable())),
            )
            .child(
                chip("Touch")
                    .selected(touch)
                    .on_press(pick(BeuiMetrics::touch())),
            )
            .child(
                chip("Large")
                    .selected(large)
                    .on_press(pick(large_metrics())),
            );
        column()
            .child(controls)
            .child(Self::gap(6.0))
            .child(caption(format!(
                "A medium button is {:.0} px tall, body text {:.0} px.",
                metrics.height_md, metrics.text_base
            )))
            .cross_axis(CrossAxisAlignment::Stretch)
    }

    /// One line per text step, sized from the live metrics.
    fn text_steps(live: Option<&Theme>) -> impl View<State> {
        let m = BeuiMetrics::resolve(live);
        let steps = [
            ("text_xs", m.text_xs),
            ("text_sm", m.text_sm),
            ("text_base", m.text_base),
            ("text_lg", m.text_lg),
            ("text_xl", m.text_xl),
            ("text_2xl", m.text_2xl),
            ("text_3xl", m.text_3xl),
        ];
        column()
            .children(
                steps
                    .into_iter()
                    .map(|(name, size)| text(format!("{name} {size:.0} px")).size(size as f32))
                    .collect::<Vec<_>>(),
            )
            .cross_axis(CrossAxisAlignment::Start)
    }

    /// Six cards in a grid that adds columns as the width allows.
    fn cards() -> impl View<State> {
        let cards = CARDS.map(|(title, body)| {
            card(
                column()
                    .child(text(title.to_string()).size(16.0))
                    .child(Self::gap(4.0))
                    .child(caption(body))
                    .cross_axis(CrossAxisAlignment::Start),
            )
        });
        grid()
            .min_column_width(CARD_COLUMN_WIDTH)
            .gap(CARD_GAP)
            .children(cards)
    }

    /// The select's options.
    fn plans() -> Vec<SelectOption> {
        PLANS.iter().map(|&plan| select_option(plan)).collect()
    }

    /// A switch or checkbox beside its visible text.
    fn labelled(control: impl View<State>, label: &str) -> impl View<State> {
        row()
            .child(control)
            .child(SizedBox(Some(12.0), None))
            .child(text(label.to_string()).size(14.0))
            .cross_axis(CrossAxisAlignment::Center)
    }

    /// The form: every control that follows the metrics.
    fn form(state: &State) -> impl View<State> {
        let plan = state.plan.map(|index| PLANS[index].to_string());
        let tab = |value: &str, label: &str| tabs_tab(value, label, SizedBox(None, Some(0.0)));
        column()
            .child(
                input(state.name.clone(), |s: &mut State, value| s.name = value)
                    .label("Display name")
                    .placeholder("Ada Lovelace"),
            )
            .child(Self::gap(12.0))
            .child(
                textarea(state.notes.clone(), |s: &mut State, value| s.notes = value)
                    .label("Notes")
                    .placeholder("Anything we should know?")
                    .rows(3, 8),
            )
            .child(Self::gap(12.0))
            .child(
                select_trigger(&state.plan_anchor, plan)
                    .placeholder("Choose a plan")
                    .open(state.plan_open)
                    .on_open_change(|s: &mut State, open| s.plan_open = open),
            )
            .child(
                select(Self::plans(), state.plan, |s: &mut State, index| {
                    s.plan = Some(index);
                    s.plan_open = false;
                })
                .anchor(&state.plan_anchor)
                .open(state.plan_open)
                .on_open_change(|s: &mut State, open| s.plan_open = open)
                .floating(true),
            )
            .child(Self::gap(12.0))
            .child(Self::labelled(
                switch(state.notify, |s: &mut State, on| s.notify = on).label("Notifications"),
                "Notifications",
            ))
            .child(Self::gap(8.0))
            .child(Self::labelled(
                checkbox(state.agree, |s: &mut State, on| s.agree = on).label("Accept the terms"),
                "Accept the terms",
            ))
            .child(Self::gap(12.0))
            .child(
                tabs(
                    state.tab.clone(),
                    vec![
                        tab("day", "Day"),
                        tab("week", "Week"),
                        tab("month", "Month"),
                    ],
                    |s: &mut State, value: String| s.tab = value,
                )
                .variant(TabsVariant::Pill),
            )
            .cross_axis(CrossAxisAlignment::Stretch)
    }

    /// A choice group of three described cards and a readout of the choice.
    fn choices(state: &State) -> impl View<State> {
        let group = SPEEDS.iter().fold(
            choice_group(state.speed, |s: &mut State, id: &'static str| {
                s.speed = Some(id)
            })
            .label("Delivery speed")
            .columns_min_width(CHOICE_COLUMN_WIDTH),
            |group, &(id, description)| group.option(id, choice_card(id).description(description)),
        );
        let readout = match state.speed {
            Some(speed) => format!("Delivery: {speed}"),
            None => "Delivery: not chosen".to_string(),
        };
        column()
            .child(group)
            .child(Self::gap(8.0))
            .child(caption(readout))
            .cross_axis(CrossAxisAlignment::Stretch)
    }

    /// Two independent disclosures: a plain one and a card holding a field.
    fn disclosures(state: &State) -> impl View<State> {
        column()
            .child(disclosure(
                "Technical details",
                caption("Build 42, rendered by the strip pipeline."),
            ))
            .child(Self::gap(12.0))
            .child(
                disclosure(
                    "More options",
                    input(state.nickname.clone(), |s: &mut State, value| {
                        s.nickname = value
                    })
                    .label("Nickname"),
                )
                .variant(DisclosureVariant::Card),
            )
            .cross_axis(CrossAxisAlignment::Stretch)
    }

    /// A vertical timeline with an avatar and a badge, then a horizontal one.
    fn timelines() -> impl View<State> {
        let vertical = timeline([
            TimelineStep::new("Ordered", TimelineStepState::Done)
                .detail("Mon 10 Nov, 09:41")
                .leading(avatar("AL").label("Ada Lovelace"))
                .trailing(status_badge("Paid", StatusBadgeTone::Success)),
            TimelineStep::new("Shipped", TimelineStepState::Current)
                .detail("Left the warehouse")
                .leading(avatar("GH").label("Grace Hopper"))
                .trailing(status_badge("On time", StatusBadgeTone::Info)),
            TimelineStep::new("Delivered", TimelineStepState::Pending),
        ]);
        let horizontal = timeline([
            TimelineStep::new("Cart", TimelineStepState::Done),
            TimelineStep::new("Payment", TimelineStepState::Current),
            TimelineStep::new("Receipt", TimelineStepState::Pending),
        ])
        .horizontal();
        column()
            .child(vertical)
            .child(Self::gap(16.0))
            .child(horizontal)
            .cross_axis(CrossAxisAlignment::Stretch)
    }

    /// Each notice painted from `tint`, beside the matching alert.
    fn notices(live: Option<&Theme>) -> impl View<State> {
        let rows = NOTICES.map(|(status, alert_tone, badge_tone, title, message)| {
            let colours = tint(live, status);
            let notice = container(Padding(
                EdgeInsets::all(12.0),
                row()
                    .flex(
                        1,
                        column()
                            .child(text(title.to_string()).size(14.0).color(colours.ink))
                            .child(text(message.to_string()).size(12.0).color(colours.ink))
                            .cross_axis(CrossAxisAlignment::Start),
                    )
                    .child(SizedBox(Some(8.0), None))
                    .child(status_badge(title, badge_tone).dot(true))
                    .cross_axis(CrossAxisAlignment::Center),
            ))
            .fill(colours.fill)
            .border(colours.border, 1.0)
            .radius(12.0);
            column()
                .child(Self::gap(12.0))
                .child(
                    grid()
                        .min_column_width(320.0)
                        .gap(12.0)
                        .child(notice)
                        .child(alert(alert_tone, title).message(message)),
                )
                .cross_axis(CrossAxisAlignment::Stretch)
        });
        column()
            .children(rows)
            .cross_axis(CrossAxisAlignment::Stretch)
    }
}

pub fn page() -> impl View<AppState> {
    let content = column()
        .child(heading("Simple screens"))
        .child(SizedBox(None, Some(8.0)))
        .child(caption(
            "The parts a simple screen is made of, in a column that grows \
             from a phone to a desktop window. Switch the metrics to see \
             which parts follow them.",
        ))
        .child(SizedBox(None, Some(20.0)))
        .child(component(SimplePage))
        .cross_axis(CrossAxisAlignment::Stretch);
    Align(
        Alignment::new(-1.0, -1.0),
        ConstrainedBox().max_width(MAX_CONTENT_WIDTH).child(content),
    )
}
