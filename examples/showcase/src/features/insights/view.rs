//! The Insights tab: the allocation ring, and four findings that unfold.

use frust::{
    Color, Component, CrossAxisAlignment, EdgeInsets, GestureDetector, MainAxisAlignment, Padding,
    SizedBox, View, colored_box, column, component, container, row, safe_area, scroll_view,
    semantics, text,
};

use super::dividends::DividendBars;
use super::donut::Donut;
use super::view_model::{Finding, InsightsViewModel};
use crate::data::models::{InsightId, Slice};
use crate::shell::TabProps;
use crate::theme;
use crate::ui::widgets::{DetailText, DisclosureRow};

/// The dot in a pill, the space after it and at the pill's two ends.
const PILL_DOT: f64 = 9.0;
const PILL_GAP: f64 = 5.0;
const PILL_INSET: f64 = 8.0;

/// The tab's body, over the plum wash.
pub struct InsightsView {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub vm: InsightsViewModel,
}

impl Component for InsightsView {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let pills = vm.slices().into_iter().enumerate().fold(
            row().main_axis(MainAxisAlignment::Center),
            |pills, (index, slice)| pills.child(component(SlicePill { index, slice, vm })),
        );
        let findings = vm.findings().into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, Finding { insight, open }| match insight.id {
                InsightId::Dividends => rows.child(component(DisclosureRow {
                    title: insight.title.to_string(),
                    figure: insight.figure.to_string(),
                    tone: insight.tone,
                    height: theme::DISCLOSURE_ROW,
                    open,
                    body: DividendBars {
                        paid: vm.dividends(),
                    },
                })),
                _ => rows.child(component(DisclosureRow {
                    title: insight.title.to_string(),
                    figure: insight.figure.to_string(),
                    tone: insight.tone,
                    height: theme::DISCLOSURE_ROW,
                    open,
                    body: DetailText(insight.detail),
                })),
            },
        );

        scroll_view(
            safe_area(Padding(
                EdgeInsets::symmetric(theme::GUTTER, 0.0),
                column()
                    .cross_axis(CrossAxisAlignment::Stretch)
                    .child(SizedBox(None, Some(10.0)))
                    .child(
                        container(Padding(
                            EdgeInsets {
                                left: 0.0,
                                right: 0.0,
                                top: 24.0,
                                bottom: 14.0,
                            },
                            column()
                                .cross_axis(CrossAxisAlignment::Center)
                                .gap(14.0)
                                .child(component(Donut {
                                    slices: vm.slices(),
                                    selected: vm.slice,
                                }))
                                .child(pills),
                        ))
                        .fill(theme::PANEL)
                        .radius(theme::DONUT_PANEL_RADIUS),
                    )
                    .child(SizedBox(None, Some(12.0)))
                    .child(
                        container(Padding(EdgeInsets::symmetric(0.0, 4.0), findings))
                            .fill(theme::PANEL)
                            .radius(theme::PANEL_RADIUS),
                    )
                    .child(SizedBox(None, Some(theme::GUTTER))),
            ))
            .top(false),
        )
        .controller(self.props.scroll.clone())
    }
}

/// The button under the ring that selects a slice.
struct SlicePill {
    index: usize,
    slice: Slice,
    vm: InsightsViewModel,
}

impl Component for SlicePill {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let (index, vm) = (self.index, self.vm);
        let on = vm.is_selected(index);
        let ground = if on {
            theme::SELECTED_PILL
        } else {
            Color::TRANSPARENT
        };
        let pill = semantics(
            GestureDetector(
                container(Padding(
                    EdgeInsets::symmetric(PILL_INSET, 0.0),
                    SizedBox(None, Some(theme::CONTROL_SIZE)).child(
                        row()
                            .cross_axis(CrossAxisAlignment::Center)
                            .gap(PILL_GAP)
                            .child(
                                colored_box()
                                    .fill(self.slice.color)
                                    .radius(PILL_DOT / 2.0)
                                    .size(PILL_DOT, PILL_DOT),
                            )
                            .child(text(self.slice.label).style(theme::PILL.style(theme::TEXT))),
                    ),
                ))
                .fill(ground)
                .radius(theme::CONTROL_RADIUS),
            )
            .on_tap(move |_: &mut ()| vm.select(index)),
        )
        .button()
        .label(self.slice.label);
        if on { pill.value("Selected") } else { pill }
    }
}
