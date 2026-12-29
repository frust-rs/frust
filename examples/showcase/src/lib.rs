//! Portfolio: a sample app in which the operating system draws the navigation
//! and the sheets, and Frust draws everything between them. See `README.md`
//! for what it shows and `ARCHITECTURE.md` for how the modules fit together.

pub mod charts;
pub mod data;
pub mod icons;
pub mod launch;
pub mod nav;
pub mod sheets;
pub mod shell;
pub mod tabs;
pub mod theme;
pub mod widgets;

use frust::{Component, View, component, navigator};
use frust_native_widgets::native_sheet_host;

use crate::launch::LaunchScreen;
use crate::nav::AppNav;

/// The app: the launch screen, then the tabs, with the OS sheets' host around
/// them.
#[derive(Default)]
pub struct ShowcaseApp;

/// What lives as long as the app.
pub struct AppState {
    nav: AppNav,
}

impl Component for ShowcaseApp {
    type State = AppState;

    fn init(&self) -> AppState {
        AppState { nav: AppNav::new() }
    }

    fn build(&self, state: &mut AppState) -> impl View<AppState> {
        let nav = state.nav.clone();
        native_sheet_host(navigator(&state.nav.pages, move || {
            component(LaunchScreen { nav: nav.clone() })
        }))
    }
}

frust::app!(
    ShowcaseApp,
    setup = {
        theme::install();
    },
    desktop = {
        frust::DesktopConfig::new()
            .with_app_name("Portfolio")
            .with_app_id("dev.frust.showcase")
            .with_initial_size((390.0, 844.0))
    }
);
