//! The three tabs: [`Tab`] names them, [`TabProps`] is what the shell hands
//! each body, and each file holds one body with the state it keeps.
//!
//! The shell rebuilds a body from nothing when its tab is chosen, so state
//! that should survive a visit to another tab belongs in the tab's `..State`,
//! which the shell owns.

pub mod insights;
pub mod markets;
pub mod portfolio;

use std::sync::Arc;

use frust::ScrollController;

use crate::icons;
use crate::nav::AppNav;
use crate::theme::{self, Tint};

/// A tab, in the order of the tab bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tab {
    /// Value, chart and holdings.
    #[default]
    Portfolio,
    /// Allocation, dividends and findings.
    Insights,
    /// Indices, lists and search.
    Markets,
}

impl Tab {
    /// Every tab, in order.
    pub const ALL: [Tab; 3] = [Tab::Portfolio, Tab::Insights, Tab::Markets];

    /// The id the tab bar reports.
    pub const fn id(self) -> &'static str {
        match self {
            Tab::Portfolio => "portfolio",
            Tab::Insights => "insights",
            Tab::Markets => "markets",
        }
    }

    /// The tab with this [`id`](Tab::id).
    pub fn from_id(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|tab| tab.id() == id)
    }

    /// The label under the icon.
    pub const fn title(self) -> &'static str {
        match self {
            Tab::Portfolio => "Portfolio",
            Tab::Insights => "Insights",
            Tab::Markets => "Markets",
        }
    }

    /// The SF Symbol iOS shows.
    pub const fn symbol(self) -> &'static str {
        match self {
            Tab::Portfolio => "wallet.pass",
            Tab::Insights => "chart.pie",
            Tab::Markets => "globe",
        }
    }

    /// The PNG every other platform shows.
    pub fn png(self) -> Arc<[u8]> {
        icons::tab_png(self as usize)
    }

    /// The wash behind the tab.
    pub const fn tint(self) -> Tint {
        match self {
            Tab::Portfolio => theme::TINT_PORTFOLIO,
            Tab::Insights => theme::TINT_INSIGHTS,
            Tab::Markets => theme::TINT_MARKETS,
        }
    }
}

/// What the shell hands a tab's body.
///
/// The body begins under the header, 104 px down on the design's screen, and
/// runs to the bottom edge, behind the tab bar where the OS floats it: a
/// scrolling body puts `safe_area(..).top(false)` inside its scroller.
#[derive(Clone)]
pub struct TabProps {
    /// Opens a sheet.
    pub nav: AppNav,
    /// Attach it to the body's vertical scroller: the shell puts the body back
    /// where it was when its tab is chosen again, and scrolls it to the top on a
    /// second tap.
    pub scroll: ScrollController,
}
