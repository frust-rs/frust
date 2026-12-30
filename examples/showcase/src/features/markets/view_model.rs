//! The Markets tab's state, and what the view shows of it.

use frust::{Get, RwSignal, Set, Update};

use crate::data::format::{signed_percent, usd};
use crate::data::models::{Asset, MarketList, Tone};
use crate::data::repository::Repository;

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

/// One row of a list or of the search's results.
#[derive(Clone, Debug, PartialEq)]
pub struct MarketRow {
    /// The asset.
    pub asset: Asset,
    /// Its small line, and whether it went up or down today.
    pub line: (Vec<f64>, Tone),
    /// What the figure column says of it.
    pub figure: String,
    /// The figure's tone.
    pub tone: Tone,
}

/// One index card.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexQuote {
    /// The index's name.
    pub name: &'static str,
    /// Its small line.
    pub line: Vec<f64>,
    /// Today's change in percent, written: `+0.82%`.
    pub change: String,
    /// Whether it went up or down today.
    pub tone: Tone,
}

/// The Markets tab's view model: signals, so a copy is the same state. The
/// shell keeps it, and with it the search text, the list and the figure while
/// another tab shows. The header's search field and the body share it.
#[derive(Clone, Copy)]
pub struct MarketsViewModel {
    repo: Repository,
    /// The search text.
    query: RwSignal<String>,
    /// The list that shows while the search text is blank. The list control
    /// writes it.
    pub list: RwSignal<MarketList>,
    /// What the figure column shows.
    figure: RwSignal<MarketFigure>,
}

impl MarketsViewModel {
    /// The tab as it first shows: no search, the stocks, today's change.
    pub fn new(repo: Repository) -> Self {
        Self {
            repo,
            query: RwSignal::new(String::new()),
            list: RwSignal::new(MarketList::default()),
            figure: RwSignal::new(MarketFigure::default()),
        }
    }

    /// The search text, for the field that shows it.
    pub fn query(&self) -> String {
        self.query.get()
    }

    /// Takes what was typed into the search field.
    pub fn set_query(&self, text: String) {
        self.query.set(text);
    }

    /// Whether there is a search text, so the results show and not a list.
    pub fn is_searching(&self) -> bool {
        !self.query.get().trim().is_empty()
    }

    /// The rows that show: what the search finds, or the chosen list. Empty
    /// when nothing matches.
    pub fn rows(&self) -> Vec<MarketRow> {
        let found = if self.is_searching() {
            self.repo.search(&self.query.get())
        } else {
            self.repo.market_list(self.list.get())
        };
        let shown = self.figure.get();
        found
            .into_iter()
            .map(|id| {
                let asset = self.repo.asset(id);
                let today = Tone::of(asset.day);
                let (figure, tone) = match shown {
                    MarketFigure::Today => (signed_percent(asset.day), today),
                    MarketFigure::Price => (usd(asset.price), Tone::Plain),
                };
                MarketRow {
                    asset,
                    line: (self.repo.sparkline(id), today),
                    figure,
                    tone,
                }
            })
            .collect()
    }

    /// The market status line.
    pub fn status(&self) -> &'static str {
        self.repo.market_status()
    }

    /// The index cards, left to right.
    pub fn indices(&self) -> Vec<IndexQuote> {
        self.repo
            .indices()
            .into_iter()
            .map(|index| IndexQuote {
                name: index.name,
                line: self.repo.index_line(&index),
                change: signed_percent(index.day),
                tone: Tone::of(index.day),
            })
            .collect()
    }

    /// The figure column's header.
    pub fn figure_label(&self) -> &'static str {
        self.figure.get().label()
    }

    /// Moves the figure column to its next figure.
    pub fn show_next_figure(&self) {
        self.figure.update(|figure| *figure = figure.next());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::mock::MockRepository;

    fn names(vm: &MarketsViewModel) -> Vec<&'static str> {
        vm.rows().iter().map(|row| row.asset.name).collect()
    }

    #[test]
    fn a_search_takes_the_lists_place() {
        let vm = MarketsViewModel::new(&MockRepository);
        assert!(!vm.is_searching());
        assert_eq!(
            names(&vm),
            ["Quillon", "Larkwyn", "Morvane", "Nimbrel", "Wagonel"]
        );
        vm.list.set(MarketList::Crypto);
        assert_eq!(names(&vm), ["Ferncoin", "Tidemint"]);

        vm.set_query(" qlln ".to_string());
        assert!(vm.is_searching());
        assert_eq!(names(&vm), ["Quillon"]);
        vm.set_query("zzz".to_string());
        assert!(vm.is_searching() && vm.rows().is_empty());

        // A blank text is no search: the list is back.
        vm.set_query("  ".to_string());
        assert!(!vm.is_searching());
        assert_eq!(names(&vm), ["Ferncoin", "Tidemint"]);
    }

    #[test]
    fn the_figure_column_shows_the_change_or_the_price() {
        let vm = MarketsViewModel::new(&MockRepository);
        let first = |vm: &MarketsViewModel| {
            let row = vm.rows().remove(0);
            (row.figure, row.tone)
        };
        assert_eq!(vm.figure_label(), "Today");
        assert_eq!(first(&vm), ("+0.26%".to_string(), Tone::Gain));
        vm.show_next_figure();
        assert_eq!(vm.figure_label(), "Price");
        assert_eq!(first(&vm), ("$342.43".to_string(), Tone::Plain));
        vm.show_next_figure();
        assert_eq!(vm.figure_label(), "Today");

        let cards = vm.indices();
        assert_eq!(
            (cards[0].name, cards[0].change.as_str(), cards[0].tone),
            ("Large cap", "+0.82%", Tone::Gain)
        );
        assert_eq!(cards[0].line.len(), 27);
    }
}
