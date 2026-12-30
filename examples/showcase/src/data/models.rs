//! The plain types of the data layer: what an asset, a range, a price path, a
//! slice, a finding, an index and a quarter are, and the arithmetic that follows
//! from a value's own fields.
//!
//! Nothing here knows where a value comes from or how it is written:
//! `repository.rs` says where from, and `format.rs` how.

use frust::Color;

// --- Assets ---------------------------------------------------------------------

/// One of the seven assets the app knows, in portfolio order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssetId {
    /// The largest holding, a coin.
    Ferncoin,
    /// A stock.
    Larkwyn,
    /// A stock.
    Nimbrel,
    /// A stock.
    Quillon,
    /// A coin, and the one holding that is down in total.
    Tidemint,
    /// A stock.
    Wagonel,
    /// A stock.
    Morvane,
}

impl AssetId {
    /// Every asset, largest holding first.
    pub const ALL: [AssetId; 7] = [
        AssetId::Ferncoin,
        AssetId::Larkwyn,
        AssetId::Nimbrel,
        AssetId::Quillon,
        AssetId::Tidemint,
        AssetId::Wagonel,
        AssetId::Morvane,
    ];
}

/// Whether an asset is counted in shares or in coins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    /// Has shares and an earnings report.
    Stock,
    /// Has units named by its ticker and no earnings.
    Coin,
}

/// One asset and what the sample portfolio holds of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asset {
    /// Which asset this is.
    pub id: AssetId,
    /// Stock or coin.
    pub kind: AssetKind,
    /// The invented name.
    pub name: &'static str,
    /// The invented ticker.
    pub ticker: &'static str,
    /// The letter on its disc.
    pub mark: &'static str,
    /// The disc's fill.
    pub disc: Color,
    /// The letter's colour on the disc.
    pub on_disc: Color,
    /// Price of one share or coin.
    pub price: f64,
    /// What the holding is worth.
    pub value: f64,
    /// What was paid for it.
    pub cost: f64,
    /// Today's change in percent.
    pub day: f64,
    /// How much is held, in words.
    pub owned: &'static str,
    /// The company's or the coin's market value, in words.
    pub market_value: &'static str,
    /// What the sample data draws its price paths from (`mock.rs`). Recorded
    /// prices would need none.
    pub(super) seed: u64,
}

impl Asset {
    /// Value less cost.
    pub fn gain(&self) -> f64 {
        self.value - self.cost
    }

    /// [`Asset::gain`] in percent of the cost.
    pub fn gain_percent(&self) -> f64 {
        self.gain() / self.cost * 100.0
    }

    /// The price change in percent over `range`.
    pub fn change(&self, range: Range) -> f64 {
        let all = self.gain_percent();
        match range {
            Range::Day => self.day,
            Range::Week => self.day * 1.7 + 0.6,
            Range::Month => all * 0.09 - 1.1,
            Range::Year => all * 0.45,
            Range::All => all,
        }
    }
}

/// The holdings the Portfolio tab shows as one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallerHoldings {
    /// How many there are.
    pub count: u32,
    /// What they are worth together.
    pub value: f64,
    /// What was paid for them.
    pub cost: f64,
    /// Their change today in percent.
    pub day: f64,
}

/// What the figure column of the Portfolio list shows; a tap on its header
/// moves to the [`next`](HoldingFigure::next).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoldingFigure {
    /// Today's change in percent.
    #[default]
    Today,
    /// The holding's value.
    Value,
    /// Value less cost.
    TotalGain,
}

impl HoldingFigure {
    /// The column header's text.
    pub const fn label(self) -> &'static str {
        match self {
            HoldingFigure::Today => "Today",
            HoldingFigure::Value => "Value",
            HoldingFigure::TotalGain => "Total gain",
        }
    }

    /// The figure after this one, back to the first after the last.
    pub const fn next(self) -> Self {
        match self {
            HoldingFigure::Today => HoldingFigure::Value,
            HoldingFigure::Value => HoldingFigure::TotalGain,
            HoldingFigure::TotalGain => HoldingFigure::Today,
        }
    }
}

// --- Price paths ----------------------------------------------------------------

/// The time a chart covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Range {
    /// One trading day.
    #[default]
    Day,
    /// Seven days.
    Week,
    /// Thirty days.
    Month,
    /// 365 days.
    Year,
    /// Five years.
    All,
}

impl Range {
    /// Every range, in button order.
    pub const ALL: [Range; 5] = [
        Range::Day,
        Range::Week,
        Range::Month,
        Range::Year,
        Range::All,
    ];

    /// The range button's text.
    pub const fn label(self) -> &'static str {
        match self {
            Range::Day => "1D",
            Range::Week => "1W",
            Range::Month => "1M",
            Range::Year => "1Y",
            Range::All => "All",
        }
    }

    /// The words after a change over the whole range: `today`, `past week`.
    pub const fn period(self) -> &'static str {
        match self {
            Range::Day => "today",
            Range::Week => "past week",
            Range::Month => "past month",
            Range::Year => "past year",
            Range::All => "all time",
        }
    }

    /// How many days the range covers.
    pub(super) const fn days(self) -> f64 {
        match self {
            Range::Day => 1.0,
            Range::Week => 7.0,
            Range::Month => 30.0,
            Range::Year => 365.0,
            Range::All => 1826.0,
        }
    }

    /// How rough the sample's path is, as a fraction of the price.
    pub(super) const fn roughness(self) -> f64 {
        match self {
            Range::Day => 0.006,
            Range::Week => 0.016,
            Range::Month => 0.03,
            Range::Year => 0.05,
            Range::All => 0.09,
        }
    }
}

/// A price or a value over one [`Range`], evenly spaced and ending exactly on
/// today's figure.
#[derive(Clone, Debug, PartialEq)]
pub struct PricePath {
    range: Range,
    values: Vec<f64>,
}

impl PricePath {
    /// Steps along a path; it has one value more.
    pub const STEPS: usize = 90;

    /// The path over `range` with these values: [`PricePath::STEPS`] and one.
    pub(super) fn from_values(range: Range, values: Vec<f64>) -> Self {
        debug_assert_eq!(values.len(), Self::STEPS + 1);
        Self { range, values }
    }

    /// The time the path covers.
    pub fn range(&self) -> Range {
        self.range
    }

    /// The values, first to last.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// The value the range began with: the chart's dashed base line.
    pub fn start(&self) -> f64 {
        self.values[0]
    }
}

// --- Insights -------------------------------------------------------------------

/// One arc of the allocation donut and its pill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    /// The pill's text.
    pub label: &'static str,
    /// The name under the share when it is selected.
    pub name: &'static str,
    /// What it is worth.
    pub value: f64,
    /// The arc's colour.
    pub color: Color,
}

/// Which disclosure row of the Insights tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsightId {
    /// Opens the twelve dividend bars, not a sentence.
    Dividends,
    /// Profit since the first purchase.
    TotalProfit,
    /// This year against the index.
    AgainstIndex,
    /// The largest fall from a high.
    BiggestDrop,
}

impl InsightId {
    /// Every row, top to bottom.
    pub const ALL: [InsightId; 4] = [
        InsightId::Dividends,
        InsightId::TotalProfit,
        InsightId::AgainstIndex,
        InsightId::BiggestDrop,
    ];
}

/// One disclosure row of the Insights tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insight {
    /// Which row.
    pub id: InsightId,
    /// The row's label.
    pub title: &'static str,
    /// The row's figure.
    pub figure: &'static str,
    /// The figure's tone.
    pub tone: Tone,
    /// The sentence under it when open; empty for [`InsightId::Dividends`].
    pub detail: &'static str,
}

// --- Markets --------------------------------------------------------------------

/// One of the three index cards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Index {
    /// A generic name, short enough for one line of a card.
    pub name: &'static str,
    /// Today's change in percent.
    pub day: f64,
    /// What the sample data draws its line from (`mock.rs`).
    pub(super) seed: u64,
}

/// A list of the Markets tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MarketList {
    /// The starred assets.
    Watchlist,
    /// The stocks.
    #[default]
    Stocks,
    /// The coins.
    Crypto,
}

impl MarketList {
    /// Every list, in button order.
    pub const ALL: [MarketList; 3] = [
        MarketList::Watchlist,
        MarketList::Stocks,
        MarketList::Crypto,
    ];

    /// The button's text.
    pub const fn label(self) -> &'static str {
        match self {
            MarketList::Watchlist => "Watchlist",
            MarketList::Stocks => "Stocks",
            MarketList::Crypto => "Crypto",
        }
    }
}

// --- Earnings and rating ----------------------------------------------------------

/// Earnings per share in one quarter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quarter {
    /// The column's text.
    pub label: &'static str,
    /// The quarter in full.
    pub name: &'static str,
    /// The report's date; `None` for the next report.
    pub reported: Option<&'static str>,
    /// What was expected.
    pub expected: f64,
    /// What was reported; `None` for the next report.
    pub actual: Option<f64>,
}

impl Quarter {
    /// The tone of [`Quarter::headline`].
    pub fn tone(&self) -> Tone {
        self.actual
            .map_or(Tone::Plain, |actual| Tone::of(actual - self.expected))
    }
}

/// What analysts make of a stock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rating {
    /// The verdict and its score: `Buy, 74 of 100`.
    pub summary: &'static str,
    /// The score's three parts, each out of 100.
    pub parts: [(&'static str, u32); 3],
}

// --- Tones ----------------------------------------------------------------------

/// How a figure is coloured (`theme::tone_color`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Neither: a plain amount.
    Plain,
    /// Up, or unchanged.
    Gain,
    /// Down.
    Loss,
}

impl Tone {
    /// [`Tone::Loss`] below zero, else [`Tone::Gain`].
    pub fn of(change: f64) -> Self {
        if change < 0.0 { Tone::Loss } else { Tone::Gain }
    }
}
