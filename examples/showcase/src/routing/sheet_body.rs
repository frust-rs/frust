//! Which screen a [`Sheet`] shows. `routing.rs` opens a sheet as an OS sheet
//! with a [`SheetBody`] in it, or as a [`SheetPage`] where the OS has no such
//! sheet.
//!
//! Both paint the black ground, so a body draws only its content; an OS sheet
//! would otherwise show its own colour behind it. A body always offers its own
//! way to close, because a page has no grabber to pull.

use frust::{Component, Either, View, component, container, safe_area};

use crate::features::add_transaction::AddTransactionView;
use crate::features::asset_detail::AssetDetailView;
use crate::routing::{Sheet, SheetScope};
use crate::theme;

/// The component that draws `sheet`, on the ground.
pub(crate) struct SheetBody {
    pub sheet: Sheet,
    pub scope: SheetScope,
}

impl Component for SheetBody {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let scope = self.scope.clone();
        container(match self.sheet {
            Sheet::Asset(asset) => Either::Left(component(AssetDetailView { asset, scope })),
            Sheet::Add(asset) => Either::Right(component(AddTransactionView { asset, scope })),
        })
        .fill(theme::GROUND)
        .expand()
    }
}

/// A sheet as a whole page: the ground reaches the screen's edges and the body
/// keeps to the safe area, as the OS sheet would have it.
pub(crate) struct SheetPage {
    pub sheet: Sheet,
    pub scope: SheetScope,
}

impl Component for SheetPage {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        container(safe_area(component(SheetBody {
            sheet: self.sheet,
            scope: self.scope.clone(),
        })))
        .fill(theme::GROUND)
        .expand()
    }
}
