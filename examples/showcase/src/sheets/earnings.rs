//! A stock's earnings, quarter by quarter. Not a sheet of its own: only one OS
//! sheet can be up, so `AssetSheet` shows this in its own place. A
//! placeholder: card b8-02d fills this file.

use frust::{Align, Alignment, Component, View, container, text};

use crate::data::AssetId;
use crate::theme;

/// The earnings of one stock, on a panel of [`theme::SHEET`].
pub struct Earnings {
    /// The stock.
    pub asset: AssetId,
}

impl Component for Earnings {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        container(Align(
            Alignment::CENTER,
            text(format!("{} earnings", self.asset.asset().name))
                .style(theme::SECTION.style(theme::TEXT)),
        ))
        .fill(theme::SHEET)
    }
}
