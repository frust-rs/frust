//! The Portfolio tab: the value, its chart and the holdings.

mod view;
mod view_model;

pub use view::PortfolioView;
pub use view_model::{HoldingRow, PortfolioViewModel, SmallerRow};
