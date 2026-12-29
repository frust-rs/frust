//! How a screen moves to another one: [`AppNav`] enters the app and opens a
//! [`Sheet`]; a sheet's body closes or replaces itself through its
//! [`SheetScope`].
//!
//! A sheet is an OS sheet whose body is a Frust component. Where the OS has no
//! such sheet (the desktop preview), the same body opens as a page that slides
//! up, so every flow works on every target.

use std::time::Duration;

use frust::{
    Curve, GetUntracked, NavigatorController, PageTransition, RwSignal, Set, Timing,
    TransitionSpec, component, spawn_local,
};
use frust_native_widgets::{
    Detent, PresentError, SheetContent, SheetHandle, SheetSpec, show_native_sheet_view,
};

use crate::AppState;
use crate::data::AssetId;
use crate::sheets::{SheetBody, SheetPage};
use crate::shell::Shell;
use crate::theme;

/// How the launch screen gives way to the app.
const ENTER: TransitionSpec = TransitionSpec::new(
    PageTransition::ReducedCrossfade,
    Timing::Duration(Duration::from_millis(350), Curve::EaseInOut),
);

/// How a sheet opens where it has to be a page.
const SHEET_PAGE: TransitionSpec = TransitionSpec::new(
    PageTransition::SlideUp,
    Timing::Duration(Duration::from_millis(350), Curve::EaseInOut),
);

/// What can open over the tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// One asset: its price, its figures and, for a stock, its earnings.
    Asset(AssetId),
    /// Add a transaction, with this asset chosen if there is one.
    Add(Option<AssetId>),
}

/// The app's one way to move; clone it into any screen.
#[derive(Clone)]
pub struct AppNav {
    pub(crate) pages: NavigatorController<AppState>,
    slot: SheetSlot,
}

/// The one OS sheet that can be up. Signals, so a sheet body, which the OS
/// sheet holds process-wide, can carry them.
#[derive(Clone, Copy)]
struct SheetSlot {
    /// The sheet that is up.
    live: RwSignal<Option<SheetHandle>>,
    /// The sheet to open once the live one has gone.
    next: RwSignal<Option<Sheet>>,
}

impl AppNav {
    pub(crate) fn new() -> Self {
        Self {
            pages: NavigatorController::new(),
            slot: SheetSlot {
                live: RwSignal::new(None),
                next: RwSignal::new(None),
            },
        }
    }

    /// Leaves the launch screen for the tabs. There is no way back to it.
    pub fn enter_app(&self) {
        let nav = self.clone();
        self.pages
            .replace_with(move || component(Shell { nav: nav.clone() }), ENTER);
    }

    /// Opens `sheet`. Ignored while another sheet is up: inside a sheet use
    /// [`SheetScope::replace`].
    pub fn open(&self, sheet: Sheet) {
        let slot = self.slot;
        let spec = SheetSpec::new(SheetContent::new())
            .with_theme(&theme::theme())
            .with_detents([Detent::Large]);
        let presentation = show_native_sheet_view(spec, move || {
            component(SheetBody {
                sheet,
                scope: SheetScope(Host::Os(slot)),
            })
        });
        // A refused request has no handle, and the live sheet keeps its own.
        let accepted = presentation.sheet_handle();
        if accepted.is_some() {
            slot.live.set(accepted);
        }
        let nav = self.clone();
        spawn_local(async move {
            let outcome = presentation.await;
            if accepted.is_some() {
                slot.live.set(None);
            }
            match outcome {
                Ok(_) => {
                    if let Some(next) = slot.next.get_untracked() {
                        slot.next.set(None);
                        nav.open(next);
                    }
                }
                Err(PresentError::Busy) => {}
                Err(error) => {
                    if !matches!(error, PresentError::Unsupported) {
                        log::warn!("showcase: no OS sheet, opening a page: {error}");
                    }
                    slot.next.set(None);
                    nav.open_page(sheet);
                }
            }
        });
    }

    fn open_page(&self, sheet: Sheet) {
        let scope = SheetScope(Host::Page(self.pages.clone()));
        self.pages.push_with(
            move || {
                component(SheetPage {
                    sheet,
                    scope: scope.clone(),
                })
            },
            SHEET_PAGE,
        );
    }
}

/// What a sheet's body holds to close or replace the sheet it is in.
#[derive(Clone)]
pub struct SheetScope(Host);

#[derive(Clone)]
enum Host {
    Os(SheetSlot),
    Page(NavigatorController<AppState>),
}

impl SheetScope {
    /// Closes the sheet.
    pub fn close(&self) {
        match &self.0 {
            Host::Os(slot) => {
                if let Some(live) = slot.live.get_untracked() {
                    live.dismiss();
                }
            }
            Host::Page(pages) => pages.pop(),
        }
    }

    /// Closes the sheet and opens `sheet` in its place.
    pub fn replace(&self, sheet: Sheet) {
        match &self.0 {
            Host::Os(slot) => {
                if let Some(live) = slot.live.get_untracked() {
                    slot.next.set(Some(sheet));
                    live.dismiss();
                }
            }
            Host::Page(pages) => {
                let scope = self.clone();
                pages.replace_with(
                    move || {
                        component(SheetPage {
                            sheet,
                            scope: scope.clone(),
                        })
                    },
                    SHEET_PAGE,
                );
            }
        }
    }
}
