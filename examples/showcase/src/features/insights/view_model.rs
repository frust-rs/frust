//! The Insights tab's state, and what the view shows of it.

use frust::{Get, RwSignal, Set};

use crate::data::models::{Insight, InsightId, Slice};
use crate::data::repository::Repository;

/// One finding and whether its row is open.
#[derive(Clone, Copy)]
pub struct Finding {
    /// The row's label, figure and sentence.
    pub insight: Insight,
    /// Whether the row is open. Its disclosure row writes it.
    pub open: RwSignal<bool>,
}

/// The Insights tab's view model: signals, so a copy is the same state. The
/// shell keeps it, and with it the chosen slice and the open rows while
/// another tab shows.
#[derive(Clone, Copy)]
pub struct InsightsViewModel {
    repo: Repository,
    /// The index in [`InsightsViewModel::slices`] of the slice the ring names.
    /// The ring writes it too.
    pub slice: RwSignal<usize>,
    /// Whether each finding's row is open, in the order of [`InsightId::ALL`].
    open: [RwSignal<bool>; InsightId::ALL.len()],
}

impl InsightsViewModel {
    /// The tab as it first shows: the largest slice chosen, the dividends open.
    pub fn new(repo: Repository) -> Self {
        Self {
            repo,
            slice: RwSignal::new(0),
            open: InsightId::ALL.map(|id| RwSignal::new(id == InsightId::Dividends)),
        }
    }

    /// The allocation's slices, in the order of the ring.
    pub fn slices(&self) -> Vec<Slice> {
        self.repo.allocation()
    }

    /// What each month of the year paid in dividends, January first.
    pub fn dividends(&self) -> Vec<f64> {
        self.repo.dividends()
    }

    /// Whether slice `index` is the chosen one.
    pub fn is_selected(&self, index: usize) -> bool {
        self.slice.get() == index
    }

    /// Chooses slice `index`.
    pub fn select(&self, index: usize) {
        self.slice.set(index);
    }

    /// The findings, top to bottom.
    pub fn findings(&self) -> Vec<Finding> {
        self.repo
            .insights()
            .into_iter()
            .map(|insight| Finding {
                insight,
                open: self.open[insight.id as usize],
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use frust::GetUntracked;

    use super::*;
    use crate::data::mock::{ALLOCATION, MockRepository};

    #[test]
    fn only_the_dividends_are_open_at_first_and_a_slice_can_be_chosen() {
        let vm = InsightsViewModel::new(&MockRepository);
        let findings = vm.findings();
        assert_eq!(findings[0].insight.id, InsightId::Dividends);
        let open: Vec<bool> = findings
            .iter()
            .map(|finding| finding.open.get_untracked())
            .collect();
        assert_eq!(open, [true, false, false, false]);
        assert_eq!(vm.slices(), ALLOCATION);
        assert!(vm.is_selected(0));
        vm.select(3);
        assert!(vm.is_selected(3) && !vm.is_selected(0));
    }
}
