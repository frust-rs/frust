//! The `testing` module from outside the crate: an app's root view mounted with
//! the facade's test driver. One test function, because the check that the
//! previous host is back reads process-wide state no guard covers.

use frust::testing::Tester;
use frust::{View, text};
use frust_native_widgets::testing::{
    ScaffoldPublish, install_test_chrome, is_test_chrome_installed,
};
use frust_native_widgets::{ActionItem, TabIcon, TabItem, ToolbarSpec, native_scaffold};
use kurbo::Size;

const SIZE: Size = Size::new(400.0, 800.0);

/// The app's root view.
fn root(_: &mut ()) -> impl View<()> + use<> {
    let icon = TabIcon::AppleSymbol("house".into());
    native_scaffold(text("body"))
        .title("Home")
        .tabs(
            vec![
                TabItem::new("home", "Home tab", icon.clone()),
                TabItem::new("inbox", "Inbox tab", icon),
            ],
            "inbox",
        )
        .actions(vec![ActionItem::new("add", "Add")])
        .toolbar(ToolbarSpec::new().primary(ActionItem::new("comment", "Comment")))
}

#[test]
fn an_apps_scaffold_installs_a_second_is_refused_and_a_dropped_tree_frees_the_chrome() {
    assert!(!is_test_chrome_installed());
    let chrome = install_test_chrome();
    assert!(is_test_chrome_installed());
    assert_eq!(chrome.last_publish(), None);
    assert_eq!(chrome.published_generation(), None);

    let first = Tester::new((), root, SIZE);
    let shown = chrome.snapshot().expect("published");
    assert_eq!(
        chrome.last_publish(),
        Some(ScaffoldPublish::Installed {
            generation: shown.generation
        })
    );
    assert_eq!(shown.title.as_deref(), Some("Home"));
    assert_eq!(shown.tab_titles, ["Home tab", "Inbox tab"]);
    assert_eq!(shown.selected_tab.as_deref(), Some("inbox"));
    assert_eq!(shown.action_labels, ["Add", "Comment"]);

    let second = Tester::new((), root, SIZE);
    assert!(matches!(
        chrome.last_publish(),
        Some(ScaffoldPublish::Refused { .. })
    ));
    assert_eq!(chrome.published_generation(), Some(shown.generation));

    drop(first);
    assert_eq!(chrome.published_generation(), None);
    let third = Tester::new((), root, SIZE);
    let generation = chrome.published_generation().expect("installed again");
    assert!(generation > shown.generation);
    assert_eq!(
        chrome.last_publish(),
        Some(ScaffoldPublish::Installed { generation })
    );

    drop(third);
    drop(second);
    drop(chrome);
    assert!(!is_test_chrome_installed());
}
