//! Host-test access to the app chrome: mount a `native_scaffold` in a test and
//! read what it published, or that it was refused.
//!
//! Compiled with the `test-support` feature, which is for tests only: enable it
//! from a `[dev-dependencies]` entry, never on a normal dependency. It also
//! turns on the facade's own `test-support`, so `frust::testing::Tester` can
//! mount the tree.
//!
//! The chrome is one slot per process. [`install_test_chrome`] hands it to one
//! test at a time, empty and with a stand-in host that accepts every install
//! and calls no platform, and gives the previous host back when the guard
//! drops. Every test in a binary that mounts a scaffold must hold the guard,
//! and must declare it before the trees it mounts so that it drops last. It is
//! not reentrant: a second call on the same thread deadlocks.
//!
//! ```
//! use frust::testing::Tester;
//! use frust::{View, text};
//! use frust_native_widgets::native_scaffold;
//! use frust_native_widgets::testing::{ScaffoldPublish, install_test_chrome};
//! use kurbo::Size;
//!
//! // The app's root view.
//! fn root(_: &mut ()) -> impl View<()> + use<> {
//!     native_scaffold(text("body")).title("Home")
//! }
//!
//! let chrome = install_test_chrome();
//! let size = Size::new(400.0, 800.0);
//!
//! let _app = Tester::new((), root, size);
//! assert!(matches!(
//!     chrome.last_publish(),
//!     Some(ScaffoldPublish::Installed { .. })
//! ));
//! let shown = chrome.snapshot().expect("published");
//! assert_eq!(shown.title.as_deref(), Some("Home"));
//!
//! let _second = Tester::new((), root, size);
//! assert!(matches!(
//!     chrome.last_publish(),
//!     Some(ScaffoldPublish::Refused { .. })
//! ));
//! assert_eq!(chrome.published_generation(), Some(shown.generation));
//! ```

use std::sync::MutexGuard;

use crate::chrome::{self, PublishOutcome};

/// What the last publish of any scaffold in the process did.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScaffoldPublish {
    /// The scaffold holds the chrome: it was installed, updated or unchanged.
    Installed {
        /// The install that holds the chrome; never zero, and larger for every
        /// later install.
        generation: u64,
    },
    /// The scaffold published nothing.
    Refused {
        /// Why, as text for a failure message; the wording is not stable.
        reason: String,
    },
}

/// What the chrome shows, as plain strings.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChromeSnapshot {
    /// The install that holds the chrome.
    pub generation: u64,
    /// The top bar's title; `None` without a top bar, empty for an untitled
    /// one.
    pub title: Option<String>,
    /// The bottom tabs' titles, in order.
    pub tab_titles: Vec<String>,
    /// The id of the selected tab; `None` when no tab carries the selected id.
    pub selected_tab: Option<String>,
    /// The action titles: the top bar's actions, then the bottom toolbar's
    /// items, then its primary. A pull-down's menu items are not listed.
    pub action_labels: Vec<String>,
}

/// The test's hold on the process-wide chrome slot; see the [module docs](self).
#[must_use = "the chrome is handed back as soon as the guard drops"]
pub struct TestChrome {
    // Released after `Drop::drop` has restored the host.
    _serial: MutexGuard<'static, ()>,
}

/// Take the chrome for this test, waiting for any other holder, and install the
/// stand-in host until the returned guard drops.
pub fn install_test_chrome() -> TestChrome {
    TestChrome {
        _serial: chrome::slot_test_guard(),
    }
}

/// Whether a [`TestChrome`] guard's stand-in host is installed in place of the
/// platform's.
pub fn is_test_chrome_installed() -> bool {
    chrome::slot_host_is_stand_in()
}

impl TestChrome {
    /// The generation that holds the chrome, or `None` while nothing is
    /// published.
    pub fn published_generation(&self) -> Option<u64> {
        chrome::live_generation().map(|generation| generation.get())
    }

    /// What is published now, or `None` while nothing is.
    pub fn snapshot(&self) -> Option<ChromeSnapshot> {
        let generation = self.published_generation()?;
        let spec = chrome::live_spec()?;
        let selected_tab = spec
            .selected
            .as_ref()
            .filter(|id| spec.tabs.iter().any(|tab| tab.id() == *id))
            .map(|id| id.as_str().to_string());
        Some(ChromeSnapshot {
            generation,
            title: spec.top.as_ref().map(|top| top.title.clone()),
            tab_titles: spec
                .tabs
                .iter()
                .map(|tab| tab.title().to_string())
                .collect(),
            selected_tab,
            action_labels: chrome::chrome_actions(&spec)
                .map(|action| action.title.clone())
                .collect(),
        })
    }

    /// The outcome of the most recent publish since this guard was taken, or
    /// `None` before any. With several scaffolds mounted it is the last one to
    /// build, so read it right after the step under test.
    pub fn last_publish(&self) -> Option<ScaffoldPublish> {
        Some(match chrome::last_publish_outcome()? {
            PublishOutcome::Installed(generation)
            | PublishOutcome::Applied(generation)
            | PublishOutcome::Unchanged(generation)
            | PublishOutcome::Fallback(generation, _) => ScaffoldPublish::Installed {
                generation: generation.get(),
            },
            PublishOutcome::Refused(error) => ScaffoldPublish::Refused {
                reason: error.to_string(),
            },
            PublishOutcome::Stale => ScaffoldPublish::Refused {
                reason: "the publisher's chrome generation was withdrawn".to_string(),
            },
        })
    }
}

impl Drop for TestChrome {
    fn drop(&mut self) {
        chrome::restore_slot_host();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::ChromeSpec;

    #[test]
    fn a_guard_reads_each_outcome_and_empties_the_slot_after_itself() {
        let chrome = install_test_chrome();
        assert_eq!(chrome.last_publish(), None);
        assert_eq!(chrome.snapshot(), None);

        let outcome = chrome::publish(None, ChromeSpec::default());
        let generation = outcome.generation().expect("installed").get();
        assert_eq!(
            chrome.last_publish(),
            Some(ScaffoldPublish::Installed { generation })
        );
        let shown = chrome.snapshot().expect("published");
        assert_eq!(shown.generation, generation);
        assert_eq!(shown.title, None);

        chrome::publish(None, ChromeSpec::default());
        assert!(matches!(
            chrome.last_publish(),
            Some(ScaffoldPublish::Refused { .. })
        ));
        assert_eq!(chrome.published_generation(), Some(generation));

        drop(chrome);
        let chrome = install_test_chrome();
        assert_eq!(chrome.published_generation(), None);
    }
}
