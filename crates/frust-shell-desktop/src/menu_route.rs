//! Window-free menu routing for the shared desktop core: the root's menu table built from the
//! app's [`MenuSpec`], and the queue that hands the fired item ids to
//! `frust_reactive::push_menu_event` one per frame (the signal holds a single slot, so a batch
//! pushed in one pass would coalesce to its last entry).

use std::collections::VecDeque;
use std::rc::Rc;

use frust_core::{Chord, EventOutcome, MenuCommand, RenderRoot, View};

use crate::config::MenuSpec;

/// The root's menu table for `spec`: every app item in display order, then every edit item
/// (`MenuItemSpec::Edit`) in display order under its reserved id (`MenuEditCommand::id`) and
/// fixed chord. `native` answers whether the host menu installed a chord as its own accelerator;
/// an item without a chord is never native. No spec means an empty table.
///
/// The edit items come last so an app item sharing an edit chord is first in the table, which is
/// the one the root's duplicate-chord rule fires on the key path. The root turns a fired edit item
/// into the focused widget's edit command and records no activation for it.
pub(crate) fn menu_commands(
    spec: Option<&MenuSpec>,
    native: impl Fn(&Chord) -> bool,
) -> Vec<MenuCommand> {
    let Some(spec) = spec else {
        return Vec::new();
    };
    let app = spec.app_items().into_iter().map(|item| MenuCommand {
        id: Rc::from(item.id),
        label: item.label.to_string(),
        chord: item.shortcut.cloned(),
        enabled: item.enabled,
        native: item.shortcut.is_some_and(&native),
    });
    let edit = spec.edit_items().into_iter().map(|item| {
        let chord = item.command.chord();
        MenuCommand {
            id: Rc::from(item.command.id()),
            label: item.label.to_string(),
            native: native(&chord),
            chord: Some(chord),
            enabled: true,
        }
    });
    app.chain(edit).collect()
}

/// Apply the app's queued menu-item changes (`frust::set_menu_item_enabled`,
/// `frust::set_menu_item_label`) to `root`'s table, then hand every change the table held on to
/// the per-OS shell's native items ([`RenderRoot::apply_queued_menu_item_updates`]). Answers
/// whether any table row changed: an empty queue, or one naming only unknown ids, answers
/// `false` and owes no redraw.
///
/// The table takes a change first so the activation gate and the shortcut hints agree with the
/// native item at once. An id the table does not hold (a role item, a typo) is ignored with one
/// debug line and never forwarded. With no native menu (Linux) the forwarded changes sit in a
/// bounded queue nothing drains.
///
/// The shell calls this at each point a change can have been queued ahead of a reader: before an
/// input event is dispatched ([`event_after_menu_updates`]), right after a frame's rebuild
/// (effects and menu-event listeners run inside it), at the top of a frame, and after an event
/// pass (a handler queued it).
pub(crate) fn apply_menu_item_updates<State: 'static, V: View<State>>(
    root: &mut RenderRoot<State, V>,
) -> bool {
    // Tests only: wait out another thread's guarded push-then-dispatch rather than drain it.
    #[cfg(test)]
    let _serial = (!HOLDS_MENU_QUEUE.with(|held| held.get())).then(|| {
        MENU_QUEUE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    });
    root.apply_queued_menu_item_updates()
}

/// Dispatch one input event so it reads the menu table only after every change queued before it
/// was applied: a chord sent right after an effect disabled its item finds the item disabled.
/// `deliver` runs the event pass. Answers `deliver`'s outcome, asking for a redraw when the
/// changes applied first moved the table.
pub(crate) fn event_after_menu_updates<State: 'static, V: View<State>>(
    root: &mut RenderRoot<State, V>,
    deliver: impl FnOnce(&mut RenderRoot<State, V>) -> EventOutcome,
) -> EventOutcome {
    let applied = apply_menu_item_updates(root);
    let mut outcome = deliver(root);
    outcome.needs_redraw |= applied;
    outcome
}

/// The menu-item queues are process-global, and every event pass drains them, so a unit test
/// that pushes a change and expects its own event pass to be the one that applies it holds this
/// guard across both; any other test's drain waits for it instead of stealing the push.
#[cfg(test)]
pub(crate) struct MenuQueueTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
static MENU_QUEUE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
thread_local! {
    static HOLDS_MENU_QUEUE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
impl MenuQueueTestGuard {
    pub(crate) fn take() -> Self {
        let guard = MENU_QUEUE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        HOLDS_MENU_QUEUE.with(|held| held.set(true));
        frust_core::take_menu_item_updates();
        frust_core::take_native_menu_item_updates();
        Self(guard)
    }
}

#[cfg(test)]
impl Drop for MenuQueueTestGuard {
    fn drop(&mut self) {
        HOLDS_MENU_QUEUE.with(|held| held.set(false));
    }
}

/// How many fired ids [`MenuSignalQueue`] holds; a held non-native chord queues one per
/// auto-repeat while the queue drains one per frame.
const MENU_SIGNAL_CAPACITY: usize = 64;

/// The fired menu item ids still owed to the `menu_events()` signal, oldest first, at most
/// [`MENU_SIGNAL_CAPACITY`].
#[derive(Debug, Default)]
pub(crate) struct MenuSignalQueue {
    pending: VecDeque<Rc<str>>,
}

impl MenuSignalQueue {
    /// Queue `ids` behind whatever is already waiting, in order, then drop the oldest past the
    /// capacity, logging once per call that dropped any.
    pub(crate) fn push_all(&mut self, ids: Vec<Rc<str>>) {
        self.pending.extend(ids);
        let excess = self.pending.len().saturating_sub(MENU_SIGNAL_CAPACITY);
        if excess > 0 {
            self.pending.drain(..excess);
            log::warn!(
                "frust-shell-desktop: menu signal queue full; dropped the {excess} oldest item id(s)"
            );
        }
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
    use crate::config::{MenuEditCommand, MenuItemSpec, MenuRole, is_reserved_menu_id};
    use frust_core::MenuItemUpdate;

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

    fn edit_spec() -> MenuSpec {
        MenuSpec::new()
            .with_item(MenuItemSpec::submenu(
                "Edit",
                MenuSpec::new()
                    .with_item(MenuItemSpec::edit(MenuEditCommand::Cut))
                    .with_item(MenuItemSpec::edit(MenuEditCommand::Copy).with_label("Copier"))
                    .with_item(MenuItemSpec::edit(MenuEditCommand::Paste))
                    .with_item(MenuItemSpec::edit(MenuEditCommand::SelectAll)),
            ))
            .with_item(MenuItemSpec::submenu(
                "File",
                MenuSpec::new()
                    .with_item(MenuItemSpec::item("app.copy", "Copy Link").with_shortcut("Mod+C")),
            ))
    }

    #[test]
    fn edit_items_follow_the_app_items_under_reserved_ids_and_mod_chords() {
        let commands = menu_commands(Some(&edit_spec()), |_| false);
        let ids: Vec<&str> = commands.iter().map(|c| &*c.id).collect();
        assert_eq!(
            ids,
            [
                "app.copy",
                "frust.edit.cut",
                "frust.edit.copy",
                "frust.edit.paste",
                "frust.edit.select_all",
            ],
            "app items first, so an app item on an edit chord is the one the key fires"
        );
        for (command, edit) in commands[1..].iter().zip(MenuEditCommand::ALL) {
            assert_eq!(command.chord, Some(edit.chord()));
            assert!(command.enabled);
            assert!(!command.native);
        }
        let labels: Vec<&str> = commands[1..].iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Cut", "Copier", "Paste", "Select All"]);
    }

    #[test]
    fn edit_ids_cannot_collide_with_app_ids() {
        // Every edit id is reserved, and an app item claiming one is dropped from the table.
        let spec = MenuSpec::new()
            .with_item(MenuItemSpec::item(MenuEditCommand::Copy.id(), "Imposter"))
            .with_item(MenuItemSpec::edit(MenuEditCommand::Copy));
        let commands = menu_commands(Some(&spec), |_| false);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].label, "Copy");
        assert!(
            MenuEditCommand::ALL
                .iter()
                .all(|c| is_reserved_menu_id(c.id()))
        );
    }

    #[test]
    fn a_native_answer_marks_an_edit_chord() {
        let copy = MenuEditCommand::Copy.chord();
        let commands = menu_commands(Some(&edit_spec()), |chord| *chord == copy);
        let native: Vec<(&str, bool)> = commands.iter().map(|c| (&*c.id, c.native)).collect();
        assert_eq!(
            native,
            [
                ("app.copy", true),
                ("frust.edit.cut", false),
                ("frust.edit.copy", true),
                ("frust.edit.paste", false),
                ("frust.edit.select_all", false),
            ]
        );
    }

    #[test]
    fn applying_updates_changes_the_table_and_forwards_only_known_ids() {
        use frust_core::{MenuItemChange, push_menu_item_update, take_native_menu_item_updates};
        let _guard = MenuQueueTestGuard::take();
        let mut root: RenderRoot<(), frust_core::AnyView<()>> = RenderRoot::new();
        root.set_menu_commands(menu_commands(Some(&spec()), |_| false));
        let update = |id: &str, change| MenuItemUpdate {
            id: id.to_string(),
            change,
        };
        assert!(!apply_menu_item_updates(&mut root), "nothing queued");

        push_menu_item_update(update("open", MenuItemChange::Enabled(false)));
        push_menu_item_update(update("copy", MenuItemChange::Label("Copier".into())));
        push_menu_item_update(update("Quit", MenuItemChange::Enabled(false)));
        assert!(apply_menu_item_updates(&mut root));

        let table = root.menu_commands();
        assert!(!table[0].enabled);
        assert_eq!(table[1].label, "Copier");
        let forwarded = take_native_menu_item_updates();
        let ids: Vec<&str> = forwarded.iter().map(|u| u.id.as_str()).collect();
        assert_eq!(
            ids,
            ["open", "copy"],
            "the unknown id never reaches the native menu"
        );
    }

    #[test]
    fn a_batch_of_only_unknown_ids_changes_nothing_and_owes_no_redraw() {
        use frust_core::{MenuItemChange, push_menu_item_update, take_native_menu_item_updates};
        let _guard = MenuQueueTestGuard::take();
        let mut root: RenderRoot<(), frust_core::AnyView<()>> = RenderRoot::new();
        root.set_menu_commands(menu_commands(Some(&spec()), |_| false));
        let before = root.menu_commands().to_vec();
        push_menu_item_update(MenuItemUpdate {
            id: "Quit".to_string(),
            change: MenuItemChange::Enabled(false),
        });
        push_menu_item_update(MenuItemUpdate {
            id: "no.such.item".to_string(),
            change: MenuItemChange::Label("x".into()),
        });
        assert!(!apply_menu_item_updates(&mut root), "no row took a change");
        assert_eq!(root.menu_commands(), before.as_slice());
        assert!(take_native_menu_item_updates().is_empty());
    }

    #[test]
    fn a_change_restating_the_rows_value_owes_no_frame_and_reaches_no_native_item() {
        use frust_core::{MenuItemChange, push_menu_item_update, take_native_menu_item_updates};
        let _guard = MenuQueueTestGuard::take();
        let mut root: RenderRoot<(), frust_core::AnyView<()>> = RenderRoot::new();
        root.set_menu_commands(menu_commands(Some(&spec()), |_| false));
        let disable_open = || {
            push_menu_item_update(MenuItemUpdate {
                id: "open".to_string(),
                change: MenuItemChange::Enabled(false),
            });
        };

        disable_open();
        assert!(
            apply_menu_item_updates(&mut root),
            "the first push moves it"
        );
        assert_eq!(take_native_menu_item_updates().len(), 1);

        // What a build that pushes its state on every rebuild does: the same value again.
        disable_open();
        assert!(
            !apply_menu_item_updates(&mut root),
            "a restated value is no change, so the frame owes no follow-up"
        );
        assert!(
            take_native_menu_item_updates().is_empty(),
            "and nothing is forwarded to the native item"
        );
    }

    #[test]
    fn an_event_reads_the_table_after_the_changes_queued_before_it() {
        use frust_core::{MenuItemChange, push_menu_item_update, take_native_menu_item_updates};
        let _guard = MenuQueueTestGuard::take();
        let mut root: RenderRoot<(), frust_core::AnyView<()>> = RenderRoot::new();
        root.set_menu_commands(menu_commands(Some(&spec()), |_| false));
        push_menu_item_update(MenuItemUpdate {
            id: "open".to_string(),
            change: MenuItemChange::Enabled(false),
        });
        let mut seen_enabled = None;
        let outcome = event_after_menu_updates(&mut root, |root| {
            seen_enabled = Some(root.menu_commands()[0].enabled);
            EventOutcome::default()
        });
        assert_eq!(
            seen_enabled,
            Some(false),
            "the event pass saw the table already changed"
        );
        assert!(outcome.needs_redraw, "a changed table owes a frame");
        take_native_menu_item_updates();

        let outcome = event_after_menu_updates(&mut root, |_| EventOutcome::default());
        assert!(!outcome.needs_redraw, "nothing queued, nothing owed");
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

    #[test]
    fn the_signal_queue_drops_the_oldest_past_its_cap() {
        let mut queue = MenuSignalQueue::default();
        let ids = |range: std::ops::Range<usize>| -> Vec<Rc<str>> {
            range.map(|i| Rc::from(i.to_string())).collect()
        };
        queue.push_all(ids(0..MENU_SIGNAL_CAPACITY));
        queue.push_all(ids(MENU_SIGNAL_CAPACITY..MENU_SIGNAL_CAPACITY + 3));
        let drained: Vec<String> = std::iter::from_fn(|| queue.pop_one()).collect();
        assert_eq!(drained.len(), MENU_SIGNAL_CAPACITY);
        assert_eq!(drained[0], "3", "the three oldest went");
        let newest = (MENU_SIGNAL_CAPACITY + 2).to_string();
        assert_eq!(drained.last(), Some(&newest), "the newest stayed");

        queue.push_all(ids(0..MENU_SIGNAL_CAPACITY * 2));
        assert_eq!(queue.pop_one(), Some(MENU_SIGNAL_CAPACITY.to_string()));
    }
}
