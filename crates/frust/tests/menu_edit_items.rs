//! The frust-owned Edit menu items (`MenuItemSpec::Edit`: Cut, Copy, Paste, Select All) and the
//! test hook for an app's `menu_events()` listener.
//!
//! The edit-item tests drive a `RenderRoot` the way `menu_dispatch_conformance.rs` does: a table
//! installed with `set_menu_commands` (built here as the desktop shell's `menu_route` builds it
//! from a spec: app items first, then each edit item under its reserved id and `Mod` chord),
//! activations through `activate_menu_item`, and the root's clipboard slots and
//! `take_menu_activations` read back. The listener test runs a `Tester`, which owns the reactive
//! runtime the menu source needs.
#![cfg(feature = "test-support")]

use std::any::Any;

use frust::{MenuEditCommand, shortcuts, text_input};
use frust_core::{
    Chord, EditCommand, FrameTime, InputEvent, KeyEvent, MenuCommand, MenuTrigger, PointerButton,
    PointerEvent, PointerPhase, RenderRoot, View,
};
use frust_text::TextContext;
use kurbo::{Point, Size};

const TEXT: &str = "hello world";

#[derive(Default)]
struct App {
    query: String,
    shortcut_runs: u32,
}

impl App {
    fn holding(text: &str) -> Self {
        Self {
            query: text.to_string(),
            ..Self::default()
        }
    }
}

/// The table row the desktop shell builds for `command`'s edit item.
fn edit_item(command: MenuEditCommand, native: bool) -> MenuCommand {
    MenuCommand {
        id: command.id().into(),
        label: command.default_label().to_string(),
        chord: Some(command.chord()),
        enabled: true,
        native,
    }
}

/// All four edit items, as an Edit menu declaring them would install them.
fn edit_menu(native: bool) -> Vec<MenuCommand> {
    MenuEditCommand::ALL
        .into_iter()
        .map(|command| edit_item(command, native))
        .collect()
}

fn field(app: &mut App) -> impl View<App> + use<> {
    text_input(app.query.clone(), |a: &mut App, q: String| a.query = q)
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

/// Click the field's centre so it holds focus.
fn focus_field<V: View<App>>(root: &mut RenderRoot<App, V>, app: &mut App) {
    let at: Point = root
        .inspect()
        .into_iter()
        .find(|node| node.type_name.contains("TextInputWidget"))
        .expect("the page holds a text field")
        .bounds
        .center();
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        root.event(
            app,
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            }),
        );
    }
    assert!(root.is_focus_active(), "the click focused the field");
}

/// Press and release `chord` as a keyboard would.
fn press<V: View<App>>(root: &mut RenderRoot<App, V>, app: &mut App, chord: &Chord) {
    let key = KeyEvent {
        key: chord.key.clone(),
        modifiers: chord.mods,
        repeat: false,
    };
    root.event(app, &InputEvent::Key(key.clone()));
    root.event(app, &InputEvent::KeyUp(key));
}

fn click<V: View<App>>(root: &mut RenderRoot<App, V>, app: &mut App, command: MenuEditCommand) {
    let outcome = root.activate_menu_item(app, command.id(), MenuTrigger::Pointer);
    assert!(outcome.handled, "{command:?} is answered");
}

#[test]
fn select_all_then_copy_from_the_menu_copies_what_the_key_path_copies() {
    // Through the key path: Mod+A, Mod+C to the focused field, with the edit items installed.
    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(false));
    let mut logic = field;
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);
    focus_field(&mut root, &mut app);
    press(&mut root, &mut app, &MenuEditCommand::SelectAll.chord());
    press(&mut root, &mut app, &MenuEditCommand::Copy.chord());
    let by_key = root.take_clipboard_write();
    assert_eq!(by_key.as_deref(), Some(TEXT), "the field took both keys");
    assert!(root.take_menu_activations().is_empty());

    // Through the menu: click Select All, then Copy.
    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(false));
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);
    focus_field(&mut root, &mut app);
    click(&mut root, &mut app, MenuEditCommand::SelectAll);
    assert_eq!(
        root.take_clipboard_write(),
        None,
        "select all writes nothing"
    );
    click(&mut root, &mut app, MenuEditCommand::Copy);
    assert_eq!(root.take_clipboard_write(), by_key);
    assert_eq!(app.query, TEXT, "a copy leaves the field alone");
    assert!(
        root.take_menu_activations().is_empty(),
        "an edit item reports no menu event"
    );
    assert!(root.is_focus_active(), "the field keeps focus");
}

#[test]
fn cut_from_the_menu_removes_the_selection_and_writes_the_clipboard() {
    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(false));
    let mut logic = field;
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);
    focus_field(&mut root, &mut app);

    click(&mut root, &mut app, MenuEditCommand::SelectAll);
    click(&mut root, &mut app, MenuEditCommand::Cut);
    assert_eq!(root.take_clipboard_write().as_deref(), Some(TEXT));
    assert_eq!(app.query, "", "the cut removed the selected text");
    assert!(root.take_menu_activations().is_empty());
}

#[test]
fn paste_from_the_menu_raises_the_request_the_shell_answers_from_the_clipboard() {
    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(false));
    let mut logic = field;
    let mut app = App::holding("");
    frame(&mut root, &mut logic, &mut app);
    focus_field(&mut root, &mut app);

    click(&mut root, &mut app, MenuEditCommand::Paste);
    assert!(
        root.take_paste_request(),
        "the shell is asked to read the clipboard, as for the field's own paste key"
    );
    // The shell's answer: the clipboard text as the focus-routed paste command.
    root.event(
        &mut app,
        &InputEvent::EditCommand(EditCommand::Paste("pasted".to_string())),
    );
    assert_eq!(app.query, "pasted");
    assert!(root.take_menu_activations().is_empty());
}

#[test]
fn with_no_focused_field_an_edit_item_does_nothing_and_reports_nothing() {
    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(false));
    let mut logic = field;
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);
    assert!(!root.is_focus_active());

    for command in MenuEditCommand::ALL {
        click(&mut root, &mut app, command);
        press(&mut root, &mut app, &command.chord());
    }
    assert_eq!(root.take_clipboard_write(), None);
    assert!(!root.take_paste_request());
    assert_eq!(app.query, TEXT);
    assert!(
        root.take_menu_activations().is_empty(),
        "no menu event for an edit item, clicked or keyed"
    );
}

#[test]
fn an_app_shortcut_on_an_edit_chord_wins_the_key_when_no_field_takes_it() {
    let copy = MenuEditCommand::Copy.chord();
    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(false));
    let mut logic = move |app: &mut App| {
        shortcuts(field(app)).bind(
            copy.clone(),
            "Copy link",
            frust::ShortcutScope::AppGlobal,
            |a: &mut App| a.shortcut_runs += 1,
        )
    };
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);

    press(&mut root, &mut app, &MenuEditCommand::Copy.chord());
    assert_eq!(
        app.shortcut_runs, 1,
        "no field has focus: the app's shortcut runs"
    );
    assert_eq!(
        root.take_clipboard_write(),
        None,
        "the edit item did not fire"
    );

    // A focused field holding a selection still takes the key before the shortcut.
    focus_field(&mut root, &mut app);
    press(&mut root, &mut app, &MenuEditCommand::SelectAll.chord());
    press(&mut root, &mut app, &MenuEditCommand::Copy.chord());
    assert_eq!(root.take_clipboard_write().as_deref(), Some(TEXT));
    assert_eq!(app.shortcut_runs, 1);

    // A click on the item reaches the focused field whatever the shortcuts bind.
    root.take_menu_activations();
    click(&mut root, &mut app, MenuEditCommand::Cut);
    assert_eq!(app.query, "");
    assert_eq!(app.shortcut_runs, 1);
}

#[test]
fn an_app_menu_item_on_an_edit_chord_is_first_in_the_table_and_wins_the_key() {
    let mut root = RenderRoot::new();
    // The shell's order: app items, then edit items.
    let app_item = MenuCommand {
        id: "app.copy_link".into(),
        label: "Copy Link".to_string(),
        chord: Some(MenuEditCommand::Copy.chord()),
        enabled: true,
        native: false,
    };
    let mut table = vec![app_item];
    table.extend(edit_menu(false));
    root.set_menu_commands(table);
    let mut logic = field;
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);

    press(&mut root, &mut app, &MenuEditCommand::Copy.chord());
    let fired: Vec<String> = root
        .take_menu_activations()
        .iter()
        .map(|id| id.to_string())
        .collect();
    assert_eq!(fired, ["app.copy_link"]);
}

#[test]
fn a_native_edit_accelerator_is_replayed_to_the_focused_field() {
    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(true));
    let mut logic = field;
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);

    // Nothing focused: the replayed key falls to the item, which finds nothing to act on.
    let outcome = root.activate_menu_item(
        &mut app,
        MenuEditCommand::Copy.id(),
        MenuTrigger::Accelerator,
    );
    assert!(outcome.handled);
    assert_eq!(root.take_clipboard_write(), None);

    focus_field(&mut root, &mut app);
    for command in [MenuEditCommand::SelectAll, MenuEditCommand::Copy] {
        root.activate_menu_item(&mut app, command.id(), MenuTrigger::Accelerator);
    }
    assert_eq!(root.take_clipboard_write().as_deref(), Some(TEXT));
    assert!(root.take_menu_activations().is_empty());
}

mod listener {
    use frust::testing::{Tester, find};
    use frust::{Get, View, menu_events, push_menu_event, text};
    use kurbo::Size;

    fn chosen() -> String {
        match menu_events().latest.get() {
            Some(event) => format!("chose {} #{}", event.id, event.sequence),
            None => "nothing chosen".to_string(),
        }
    }

    fn shows<V: View<()>>(tester: &Tester<(), V>, s: &str) -> bool {
        !tester.find(&find::text(s)).is_empty()
    }

    #[test]
    fn a_test_drives_a_menu_events_listener_with_push_menu_event() {
        let mut tester = Tester::new((), |_: &mut ()| text(chosen()), Size::new(400.0, 300.0));
        assert!(shows(&tester, "nothing chosen"));

        push_menu_event("file.open");
        tester.pump_and_settle();
        assert!(shows(&tester, "chose file.open #1"), "{:?}", tester.texts());

        push_menu_event("file.open");
        tester.pump_and_settle();
        assert!(
            shows(&tester, "chose file.open #2"),
            "the same item twice reads as two activations: {:?}",
            tester.texts()
        );
    }
}

/// The four `frust.edit.*` literals live twice: in `MenuEditCommand::id` (the desktop shell) and
/// in `menu_edit()` in `frust-core`'s dispatch, which cannot name the shell crate. This ties them:
/// for every variant, the core must treat the shell's id as an edit item, which records no
/// activation, where an unrecognised id would record one. The exhaustive match keeps `ALL`
/// complete when a variant is added.
#[test]
fn every_edit_command_id_is_one_the_core_recognises_as_an_edit_item() {
    for command in MenuEditCommand::ALL {
        match command {
            MenuEditCommand::Cut
            | MenuEditCommand::Copy
            | MenuEditCommand::Paste
            | MenuEditCommand::SelectAll => {}
        }
        assert_eq!(MenuEditCommand::from_id(command.id()), Some(command));
        assert!(command.id().starts_with(MenuEditCommand::ID_PREFIX));
    }
    assert_eq!(MenuEditCommand::ALL.len(), 4, "ALL lists every variant");

    let mut root = RenderRoot::new();
    root.set_menu_commands(edit_menu(false));
    let mut logic = field;
    let mut app = App::holding(TEXT);
    frame(&mut root, &mut logic, &mut app);
    for command in MenuEditCommand::ALL {
        let outcome = root.activate_menu_item(&mut app, command.id(), MenuTrigger::Pointer);
        assert!(outcome.handled, "{command:?} is answered");
        assert!(
            root.take_menu_activations().is_empty(),
            "{command:?}: the core did not recognise {:?} as an edit item",
            command.id()
        );
    }
}
