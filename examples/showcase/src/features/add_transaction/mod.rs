//! Add a transaction, on a page: bought or sold, an amount, the asset and the
//! date.

mod chooser;
mod keypad;
mod view;
mod view_model;
mod wheels;

pub use view::AddTransactionView;
pub use view_model::{AddTransactionViewModel, Amount, AssetChoice, Key, Screen, Side};
