//! Window-free menu routing for the shared desktop core: the root's menu table built from the
//! app's [`MenuSpec`], and the queue that hands the fired item ids to
//! `frust_reactive::push_menu_event` one per frame (the signal holds a single slot, so a batch
//! pushed in one pass would coalesce to its last entry).

use std::collections::VecDeque;
use std::rc::Rc;

use frust_core::{Chord, MenuCommand};

use crate::config::MenuSpec;

/// The root's menu table for `spec`: every app item in display order. `native` answers whether
/// the host menu installed a chord as its own accelerator; an item without a chord is never
/// native. No spec means an empty table.
pub(crate) fn menu_commands(
    spec: Option<&MenuSpec>,
    native: impl Fn(&Chord) -> bool,
) -> Vec<MenuCommand> {
    let Some(spec) = spec else {
        return Vec::new();
    };
    spec.app_items()
        .into_iter()
        .map(|item| MenuCommand {
            id: Rc::from(item.id),
            label: item.label.to_string(),
            chord: item.shortcut.cloned(),
            enabled: item.enabled,
            native: item.shortcut.is_some_and(&native),
        })
        .collect()
}

/// The fired menu item ids still owed to the `menu_events()` signal, oldest first.
#[derive(Debug, Default)]
pub(crate) struct MenuSignalQueue {
    pending: VecDeque<Rc<str>>,
}

impl MenuSignalQueue {
    /// Queue `ids` behind whatever is already waiting, in order.
    pub(crate) fn push_all(&mut self, ids: Vec<Rc<str>>) {
        self.pending.extend(ids);
    }

    /// The oldest waiting id, removed from the queue.
    pub(crate) fn pop_one(&mut self) -> Option<String> {
        self.pending.pop_front().map(|id| id.to_string())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MenuItemSpec, MenuRole};

    fn spec() -> MenuSpec {
        MenuSpec::new()
            .with_item(MenuItemSpec::submenu(
                "File",
                MenuSpec::new()
                    .with_item(MenuItemSpec::item("open", "Open").with_shortcut("Ctrl+O"))
                    .with_item(MenuItemSpec::Separator)
                    .with_item(MenuItemSpec::role(MenuRole::Quit)),
            ))
            .with_item(MenuItemSpec::submenu(
                "Edit",
                MenuSpec::new()
                    .with_item(MenuItemSpec::item("copy", "Copy").with_shortcut("Ctrl+C"))
                    .with_item(MenuItemSpec::item("about", "About").disabled()),
            ))
    }

    #[test]
    fn commands_are_all_non_native_without_an_extension() {
        let commands = menu_commands(Some(&spec()), |_| false);
        let ids: Vec<&str> = commands.iter().map(|c| &*c.id).collect();
        assert_eq!(ids, ["open", "copy", "about"]);
        assert!(commands.iter().all(|c| !c.native));
        assert_eq!(commands[0].label, "Open");
        assert_eq!(commands[0].chord, Some(Chord::parse("Ctrl+O").unwrap()));
        assert_eq!(commands[2].chord, None);
        let enabled: Vec<bool> = commands.iter().map(|c| c.enabled).collect();
        assert_eq!(enabled, [true, true, false]);
        assert!(menu_commands(None, |_| true).is_empty());
    }

    #[test]
    fn a_native_answer_marks_only_that_chord() {
        let copy = Chord::parse("Ctrl+C").unwrap();
        let commands = menu_commands(Some(&spec()), |chord| *chord == copy);
        let native: Vec<(&str, bool)> = commands.iter().map(|c| (&*c.id, c.native)).collect();
        assert_eq!(native, [("open", false), ("copy", true), ("about", false)]);
    }

    #[test]
    fn the_signal_queue_hands_out_one_id_per_call_in_order() {
        let mut queue = MenuSignalQueue::default();
        assert!(queue.is_empty());
        queue.push_all(vec![Rc::from("open"), Rc::from("copy")]);
        queue.push_all(vec![Rc::from("open")]);
        assert!(!queue.is_empty());
        assert_eq!(queue.pop_one().as_deref(), Some("open"));
        assert_eq!(queue.pop_one().as_deref(), Some("copy"));
        assert_eq!(queue.pop_one().as_deref(), Some("open"));
        assert_eq!(queue.pop_one(), None);
        assert!(queue.is_empty());
    }
}
