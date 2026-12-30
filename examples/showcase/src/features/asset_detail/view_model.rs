//! One asset's state while its sheet is up, and what the views show of it.

use frust::{Get, GetUntracked, RwSignal, Set, Update};

use crate::data::format::Reading;
use crate::data::models::{
    Asset, AssetId, AssetKind, MarketList, PricePath, Quarter, Range, Rating,
};
use crate::data::repository::Repository;

/// The asset sheet's view model: signals, so a copy is the same state. The
/// sheet keeps it, the detail and the earnings share it, and it goes with the
/// sheet.
#[derive(Clone, Copy)]
pub struct AssetDetailViewModel {
    repo: Repository,
    id: AssetId,
    /// The time the chart covers. The range control writes it.
    pub range: RwSignal<Range>,
    /// The chart's scrubbed sample: `None` unless a finger is on the chart.
    /// The chart writes it.
    pub scrub: RwSignal<Option<usize>>,
    /// Whether the rating row is open. Its disclosure row writes it.
    pub rating_open: RwSignal<bool>,
    /// Whether the market cap row is open. Its disclosure row writes it.
    pub market_cap_open: RwSignal<bool>,
    /// The star. It does not change the Watchlist of the Markets tab.
    watched: RwSignal<bool>,
    /// Whether the earnings stand in the detail's place.
    earnings_shown: RwSignal<bool>,
    /// The index of the quarter the earnings name.
    quarter: RwSignal<usize>,
}

impl AssetDetailViewModel {
    /// The sheet as it opens: the past year, the rows closed, the star lit for
    /// an asset of the Watchlist.
    pub fn new(repo: Repository, id: AssetId) -> Self {
        let watched = repo.market_list(MarketList::Watchlist).contains(&id);
        Self {
            repo,
            id,
            range: RwSignal::new(Range::Year),
            scrub: RwSignal::new(None),
            rating_open: RwSignal::new(false),
            market_cap_open: RwSignal::new(false),
            watched: RwSignal::new(watched),
            earnings_shown: RwSignal::new(false),
            quarter: RwSignal::new(repo.latest_quarter(id)),
        }
    }

    /// The asset and what the portfolio holds of it.
    pub fn asset(&self) -> Asset {
        self.repo.asset(self.id)
    }

    /// Whether the asset has earnings and a rating.
    pub fn is_stock(&self) -> bool {
        self.asset().kind == AssetKind::Stock
    }

    /// The asset's price over the chosen range.
    pub fn path(&self) -> PricePath {
        self.repo.price_path(self.id, self.range.get())
    }

    /// The price and its change in words: at the scrubbed sample of `path`, or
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

    /// Whether the star is lit.
    pub fn is_watched(&self) -> bool {
        self.watched.get()
    }

    /// Lights the star, or puts it out.
    pub fn toggle_watch(&self) {
        self.watched.update(|watched| *watched = !*watched);
    }

    /// The stock's rating.
    pub fn rating(&self) -> Rating {
        self.repo.rating(self.id)
    }

    /// Whether the earnings stand in the detail's place.
    pub fn shows_earnings(&self) -> bool {
        self.earnings_shown.get()
    }

    /// Shows the earnings, on the last reported quarter.
    pub fn open_earnings(&self) {
        self.quarter.set(self.repo.latest_quarter(self.id));
        self.earnings_shown.set(true);
    }

    /// Goes back to the detail.
    pub fn close_earnings(&self) {
        self.earnings_shown.set(false);
    }

    /// The quarters of the earnings, oldest first.
    pub fn quarters(&self) -> Vec<Quarter> {
        self.repo.earnings(self.id)
    }

    /// The last reported quarter: the detail's Earnings row names it.
    pub fn latest_quarter(&self) -> Quarter {
        self.quarters()[self.repo.latest_quarter(self.id)]
    }

    /// The quarter the earnings name.
    pub fn chosen_quarter(&self) -> Quarter {
        self.quarters()[self.quarter.get()]
    }

    /// Whether quarter `index` is the one the earnings name.
    pub fn is_chosen(&self, index: usize) -> bool {
        self.quarter.get() == index
    }

    /// Makes quarter `index` the one the earnings name.
    pub fn choose_quarter(&self, index: usize) {
        self.quarter.set(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::mock::{EARNINGS, LATEST_QUARTER, MockRepository};
    use crate::data::repository::PortfolioRepository;

    #[test]
    fn the_star_is_lit_for_the_watchlist_and_is_the_sheets_own() {
        let watched = AssetDetailViewModel::new(&MockRepository, AssetId::Larkwyn);
        let other = AssetDetailViewModel::new(&MockRepository, AssetId::Quillon);
        assert!(watched.is_watched() && !other.is_watched());
        other.toggle_watch();
        assert!(other.is_watched());
        let watchlist = MockRepository.market_list(MarketList::Watchlist);
        assert!(!watchlist.contains(&AssetId::Quillon));
    }

    #[test]
    fn the_earnings_open_on_the_last_reported_quarter() {
        let vm = AssetDetailViewModel::new(&MockRepository, AssetId::Larkwyn);
        assert!(vm.is_stock() && !vm.shows_earnings());
        vm.open_earnings();
        assert!(vm.shows_earnings() && vm.is_chosen(LATEST_QUARTER));
        assert_eq!(vm.chosen_quarter(), vm.latest_quarter());
        vm.choose_quarter(0);
        assert_eq!(vm.chosen_quarter(), EARNINGS[0]);
        vm.close_earnings();
        assert!(!vm.shows_earnings());
        vm.open_earnings();
        assert!(vm.is_chosen(LATEST_QUARTER));
        assert!(!AssetDetailViewModel::new(&MockRepository, AssetId::Tidemint).is_stock());
    }
}
