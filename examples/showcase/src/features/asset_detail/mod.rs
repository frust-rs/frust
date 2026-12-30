//! One asset, in a sheet: its price, its figures and, for a stock, its
//! earnings.

mod earnings;
mod view;
mod view_model;

pub use view::AssetDetailView;
pub use view_model::AssetDetailViewModel;
