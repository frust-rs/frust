//! The Markets tab and its search field in the header.

mod view;
mod view_model;

pub use view::{MarketsHeader, MarketsView, NO_MATCH};
pub use view_model::{IndexQuote, MarketFigure, MarketRow, MarketsViewModel};
