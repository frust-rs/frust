//! The root component: the launch screen, then the tabs, inside the navigator
//! and the OS sheets' host.

use frust::{Component, View, component, navigator};
use frust_native_widgets::native_sheet_host;

use crate::features::launch::LaunchScreen;
use crate::routing::AppNav;

/// The app: the launch screen, then the tabs, with the OS sheets' host around
/// them.
#[derive(Default)]
pub struct ShowcaseApp;

/// What lives as long as the app.
pub struct AppState {
    pub(crate) nav: AppNav,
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
