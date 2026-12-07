//! Runtime menu-item state: `set_menu_item_enabled` and `set_menu_item_label` through the
//! queue the desktop shell drains, applied to a `RenderRoot`'s menu table.
//!
//! Like `menu_dispatch_conformance.rs`, the tests own a `RenderRoot` with the table a shell
//! builds from its spec installed by `set_menu_commands`. The drain is what
//! `frust_shell_desktop`'s `apply_menu_item_updates` does: take the queue, apply each change with
//! `RenderRoot::apply_menu_item_update`.
#![cfg(feature = "test-support")]

use std::any::Any;
use std::cell::RefCell;
use std::sync::{Mutex, MutexGuard};

use frust::{MenuEditCommand, set_menu_item_enabled, set_menu_item_label, shortcuts, text};
use frust_core::{
    Chord, FrameTime, MenuCommand, MenuTrigger, RenderRoot, View, take_menu_item_updates,
};
use frust_text::TextContext;
use kurbo::Size;

#[derive(Default)]
struct App {
    opened: u32,
    hints: RefCell<Vec<(String, String)>>,
}

/// The update queue is process-global, so the tests take turns.
static QUEUE_LOCK: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    let guard = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    take_menu_item_updates();
    guard
}

fn command(id: &str, label: &str, chord: &str) -> MenuCommand {
    MenuCommand {
        id: id.into(),
        label: label.to_string(),
        chord: Some(Chord::parse(chord).expect("a parseable chord")),
        enabled: true,
        native: false,
    }
}

fn page(app: &mut App) -> impl View<App> + use<> {
    *app.hints.borrow_mut() = frust::shortcut_hints()
        .iter()
        .map(|hint| (hint.chord.display(), hint.label.clone()))
        .collect();
    shortcuts(text("body")).on_menu("file.open", |app: &mut App| app.opened += 1)
}

fn frame<V: View<App>>(
    root: &mut RenderRoot<App, V>,
    logic: &mut impl FnMut(&mut App) -> V,
    app: &mut App,
) {
    root.rebuild(logic, app);
    root.layout_with_text(
        Size::new(400.0, 300.0),
        &mut TextContext::new() as &mut dyn Any,
    );
    root.paint(&mut frust_core::DiscardScene, FrameTime::ZERO);
}

/// What the desktop core does with the queue: apply every change to the root's table. Answers
/// how many named an id the table holds.
fn drain<V: View<App>>(root: &mut RenderRoot<App, V>) -> usize {
    take_menu_item_updates()
        .iter()
        .filter(|update| root.apply_menu_item_update(update))
        .count()
}

/// Two frames: hints lag one paint, so the second rebuild reads what the first published.
fn settle<V: View<App>>(
    root: &mut RenderRoot<App, V>,
    logic: &mut impl FnMut(&mut App) -> V,
    app: &mut App,
) {
    frame(root, logic, app);
    frame(root, logic, app);
}

fn hint_labels(app: &App) -> Vec<String> {
    app.hints.borrow().iter().map(|(_, l)| l.clone()).collect()
}

fn open_menu() -> Vec<MenuCommand> {
    vec![command("file.open", "Open", "Ctrl+O")]
}

#[test]
fn disabling_an_id_stops_activation_and_drops_its_hint_and_enabling_restores_both() {
    let _lock = serial();
    let mut root = RenderRoot::new();
    root.set_menu_commands(open_menu());
    let mut logic = page;
    let mut app = App::default();
    settle(&mut root, &mut logic, &mut app);
    assert_eq!(hint_labels(&app), ["Open"]);

    set_menu_item_enabled("file.open", false);
    assert_eq!(drain(&mut root), 1);
    settle(&mut root, &mut logic, &mut app);
    assert!(hint_labels(&app).is_empty(), "a disabled item has no hint");
    let outcome = root.activate_menu_item(&mut app, "file.open", MenuTrigger::Pointer);
    assert!(!outcome.handled, "a click on a disabled item does nothing");
    assert_eq!(app.opened, 0);
    assert!(root.take_menu_activations().is_empty());

    set_menu_item_enabled("file.open", true);
    assert_eq!(drain(&mut root), 1);
    settle(&mut root, &mut logic, &mut app);
    assert_eq!(hint_labels(&app), ["Open"]);
    root.activate_menu_item(&mut app, "file.open", MenuTrigger::Pointer);
    assert_eq!(app.opened, 1);
}

#[test]
fn a_disabled_item_does_not_fire_from_its_chord() {
    use frust_core::{InputEvent, Key, KeyEvent, Modifiers};
    let _lock = serial();
    let mut root = RenderRoot::new();
    root.set_menu_commands(open_menu());
    let mut logic = page;
    let mut app = App::default();
    settle(&mut root, &mut logic, &mut app);
    set_menu_item_enabled("file.open", false);
    drain(&mut root);
    let key = KeyEvent {
        key: Key::Character("o".to_string()),
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        repeat: false,
    };
    let outcome = root.event(&mut app, &InputEvent::Key(key));
    assert!(!outcome.handled, "the key falls through");
    assert_eq!(app.opened, 0);
}

#[test]
fn a_label_change_shows_in_the_hints() {
    let _lock = serial();
    let mut root = RenderRoot::new();
    root.set_menu_commands(open_menu());
    let mut logic = page;
    let mut app = App::default();
    settle(&mut root, &mut logic, &mut app);
    set_menu_item_label("file.open", "Ouvrir");
    assert_eq!(drain(&mut root), 1);
    settle(&mut root, &mut logic, &mut app);
    assert_eq!(hint_labels(&app), ["Ouvrir"]);
    assert_eq!(root.menu_commands()[0].label, "Ouvrir");
    assert!(root.menu_commands()[0].enabled, "the label left it enabled");
}

#[test]
fn an_unknown_id_is_a_no_op() {
    let _lock = serial();
    let mut root = RenderRoot::new();
    root.set_menu_commands(open_menu());
    let mut logic = page;
    let mut app = App::default();
    frame(&mut root, &mut logic, &mut app);
    let before = root.menu_commands().to_vec();
    set_menu_item_enabled("no.such.item", false);
    set_menu_item_label("no.such.item", "Nothing");
    assert_eq!(drain(&mut root), 0);
    assert_eq!(root.menu_commands(), before.as_slice());
}

#[test]
fn a_reserved_edit_id_can_be_disabled_and_relabelled_and_then_does_not_fire() {
    let _lock = serial();
    let copy = MenuEditCommand::Copy;
    let mut root = RenderRoot::new();
    root.set_menu_commands(vec![MenuCommand {
        id: copy.id().into(),
        label: copy.default_label().to_string(),
        chord: Some(copy.chord()),
        enabled: true,
        native: false,
    }]);
    let mut logic = page;
    let mut app = App::default();
    settle(&mut root, &mut logic, &mut app);

    set_menu_item_enabled(copy.id(), false);
    set_menu_item_label(copy.id(), "Copier");
    assert_eq!(drain(&mut root), 2);
    let row = &root.menu_commands()[0];
    assert!(!row.enabled);
    assert_eq!(row.label, "Copier");
    let outcome = root.activate_menu_item(&mut app, copy.id(), MenuTrigger::Pointer);
    assert!(!outcome.handled, "a disabled edit item does not fire");

    set_menu_item_enabled(copy.id(), true);
    drain(&mut root);
    let outcome = root.activate_menu_item(&mut app, copy.id(), MenuTrigger::Pointer);
    assert!(outcome.handled, "re-enabled, it is answered again");
}
