//! Portfolio: a sample app in which the operating system draws the navigation
//! and the sheets, and Frust draws everything between them. See `README.md`
//! for what it shows and `ARCHITECTURE.md` for how the modules fit together.

pub mod app;
pub mod data;
pub mod features;
pub mod routing;
pub mod shell;
pub mod theme;
pub mod ui;

use crate::app::ShowcaseApp;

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
