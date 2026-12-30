//! The root component: it provides the repository, and shows the launch screen
//! and then the tabs inside the navigator and the OS sheets' host.

use frust::{Component, View, component, navigator, provide_context};
use frust_native_widgets::native_sheet_host;

use crate::data::mock::MockRepository;
use crate::data::repository::Repository;
use crate::features::launch::LaunchView;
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
        // The one line that says where the app's figures come from.
        // `data::repository()` reads it back where a view model is made.
        provide_context::<Repository>(&MockRepository);
        AppState { nav: AppNav::new() }
    }

    fn build(&self, state: &mut AppState) -> impl View<AppState> {
        let nav = state.nav.clone();
        native_sheet_host(navigator(&state.nav.pages, move || {
            component(LaunchView { nav: nav.clone() })
        }))
    }
}
