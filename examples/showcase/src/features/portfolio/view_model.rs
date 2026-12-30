//! The Portfolio tab's state, and what the view shows of it.

use frust::{Get, GetUntracked, RwSignal, Set, Update};

use crate::data::format::Reading;
use crate::data::models::{Asset, HoldingFigure, PricePath, Range, Tone};
use crate::data::repository::Repository;

/// One row of the holdings list.
#[derive(Clone, Debug, PartialEq)]
pub struct HoldingRow {
    /// The asset held.
    pub asset: Asset,
    /// What the figure column says of it.
    pub figure: String,
    /// The figure's tone.
    pub tone: Tone,
}

/// The row that stands for the holdings too small for a row each.
#[derive(Clone, Debug, PartialEq)]
pub struct SmallerRow {
    /// How many holdings it stands for.
    pub count: u32,
    /// What the figure column says of them together.
    pub figure: String,
    /// The figure's tone.
    pub tone: Tone,
}

/// The Portfolio tab's view model: signals, so a copy is the same state. The
/// shell keeps it, and with it the range and the figure while another tab
/// shows.
#[derive(Clone, Copy)]
pub struct PortfolioViewModel {
    repo: Repository,
    /// The time the chart covers. The range control writes it.
    pub range: RwSignal<Range>,
    /// What the holdings' figure column shows.
    pub figure: RwSignal<HoldingFigure>,
    /// The chart's scrubbed sample: `None` unless a finger is on the chart.
    /// The chart writes it.
    pub scrub: RwSignal<Option<usize>>,
}

impl PortfolioViewModel {
    /// The tab as it first shows: today's path, today's change in the column.
    pub fn new(repo: Repository) -> Self {
        Self {
            repo,
            range: RwSignal::new(Range::default()),
            figure: RwSignal::new(HoldingFigure::default()),
            scrub: RwSignal::new(None),
        }
    }

    /// The portfolio's value over the chosen range.
    pub fn path(&self) -> PricePath {
        self.repo.portfolio_path(self.range.get())
    }

    /// The value and its change in words: at the scrubbed sample of `path`, or
    /// over the whole of it.
    pub fn reading(&self, path: &PricePath) -> Reading {
        path.reading(self.scrub.get())
    }

    /// No finger is on the chart: a view calls it when it mounts.
    pub fn end_scrub(&self) {
        if self.scrub.get_untracked().is_some() {
            self.scrub.set(None);
        }
    }

    /// The figure column's header.
    pub fn figure_label(&self) -> &'static str {
        self.figure.get().label()
    }

    /// Moves the figure column to its next figure.
    pub fn show_next_figure(&self) {
        self.figure.update(|figure| *figure = figure.next());
    }

    /// The holdings, largest first, each with the chosen figure.
    pub fn holdings(&self) -> Vec<HoldingRow> {
        let shown = self.figure.get();
        self.repo
            .assets()
            .into_iter()
            .map(|asset| {
                let (figure, tone) = shown.of(&asset);
                HoldingRow {
                    asset,
                    figure,
                    tone,
                }
            })
            .collect()
    }

    /// The row under them, with the chosen figure.
    pub fn smaller_holdings(&self) -> SmallerRow {
        let rest = self.repo.smaller_holdings();
        let (figure, tone) = self.figure.get().written(rest.value, rest.cost, rest.day);
        SmallerRow {
            count: rest.count,
            figure,
            tone,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::mock::{MockRepository, portfolio_path};
    use crate::data::models::AssetId;

    #[test]
    fn the_figure_column_moves_on_and_every_row_follows() {
        let vm = PortfolioViewModel::new(&MockRepository);
        assert_eq!(vm.figure_label(), "Today");
        assert_eq!(vm.holdings().len(), AssetId::ALL.len());
        // The fifth holding is the one that is down in total.
        assert_eq!(vm.holdings()[4].figure, "+3.13%");
        assert_eq!(vm.smaller_holdings().figure, "+0.30%");
        vm.show_next_figure();
        assert_eq!(vm.figure_label(), "Value");
        assert_eq!(vm.holdings()[4].figure, "$15,687.20");
        vm.show_next_figure();
        let down = vm.holdings().remove(4);
        assert_eq!(
            (down.figure.as_str(), down.tone),
            ("−$1,562.80", Tone::Loss)
        );
        vm.show_next_figure();
        assert_eq!(vm.figure_label(), "Today");
    }

    #[test]
    fn the_reading_follows_the_range_and_the_scrub() {
        let vm = PortfolioViewModel::new(&MockRepository);
        let day = vm.path();
        assert_eq!(day, portfolio_path(Range::Day));
        assert_eq!(vm.reading(&day).when, "today");
        vm.scrub.set(Some(45));
        assert_eq!(vm.reading(&day).when, "at 12:45 PM");
        vm.end_scrub();
        assert_eq!(vm.reading(&day), day.reading(None));
        vm.range.set(Range::Week);
        assert_eq!(vm.path(), portfolio_path(Range::Week));
    }
}
