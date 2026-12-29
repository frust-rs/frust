//! The Insights tab. A placeholder: card b8-02c fills this file.

use frust::{Align, Alignment, Component, SizedBox, View, safe_area, scroll_view, text};

use super::TabProps;
use crate::theme;

/// What the tab keeps while another one shows: signals, so a clone is the same
/// state. The scroll position needs no place here: the shell restores it.
#[derive(Clone, Copy, Default)]
pub struct InsightsState {}

/// The tab's body, over the plum wash.
pub struct InsightsTab {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub state: InsightsState,
}

impl Component for InsightsTab {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        scroll_view(
            safe_area(SizedBox(None, Some(1200.0)).child(Align(
                Alignment::new(0.0, -0.5),
                text("Allocation and findings").style(theme::SECTION.style(theme::TEXT)),
            )))
            .top(false),
        )
        .controller(self.props.scroll.clone())
    }
}
