//! The one seam between the app and where its figures come from.
//!
//! A view model asks a [`PortfolioRepository`] for models and nothing else in
//! the app knows a source. `mock.rs` holds the only implementation, the sample
//! data; an app with a backend would write a second one and provide it in
//! `app.rs`.
//!
//! The methods are synchronous because the sample data is in memory.

use super::models::{
    Asset, AssetId, Index, Insight, MarketList, PricePath, Quarter, Range, Rating, Slice,
    SmallerHoldings,
};

/// Where the portfolio, the market and an asset's figures come from.
pub trait PortfolioRepository: Sync {
    /// Every asset the app knows, largest holding first.
    fn assets(&self) -> Vec<Asset>;

    /// One asset and what the portfolio holds of it.
    fn asset(&self, id: AssetId) -> Asset;

    /// The asset's price over `range`.
    fn price_path(&self, id: AssetId, range: Range) -> PricePath;

    /// The asset's small line: today's direction.
    fn sparkline(&self, id: AssetId) -> Vec<f64>;

    /// The holdings the Portfolio tab shows as one row.
    fn smaller_holdings(&self) -> SmallerHoldings;

    /// The portfolio's value over `range`.
    fn portfolio_path(&self, range: Range) -> PricePath;

    /// The allocation, largest slice first, everything else last.
    fn allocation(&self) -> Vec<Slice>;

    /// The dividends paid in each month of the year, January first, in
    /// dollars.
    fn dividends(&self) -> Vec<f64>;

    /// The findings of the Insights tab, top to bottom.
    fn insights(&self) -> Vec<Insight>;

    /// The market status line.
    fn market_status(&self) -> &'static str;

    /// The market indices, in the order of their cards.
    fn indices(&self) -> Vec<Index>;

    /// An index's small line: today's direction.
    fn index_line(&self, index: &Index) -> Vec<f64>;

    /// The assets of a list of the Markets tab, top to bottom.
    fn market_list(&self, list: MarketList) -> Vec<AssetId>;

    /// The assets whose name or ticker contains `query`, whatever its case. A
    /// blank query finds nothing.
    fn search(&self, query: &str) -> Vec<AssetId>;

    /// The stock's earnings per share, oldest quarter first, the next report
    /// last.
    fn earnings(&self, id: AssetId) -> Vec<Quarter>;

    /// The index in [`PortfolioRepository::earnings`] of the last reported
    /// quarter.
    fn latest_quarter(&self, id: AssetId) -> usize;

    /// The stock's rating.
    fn rating(&self, id: AssetId) -> Rating;
}

/// The repository as a view model holds it: one for the whole run of the app,
/// and cheap to copy into a struct of signals.
pub type Repository = &'static dyn PortfolioRepository;
