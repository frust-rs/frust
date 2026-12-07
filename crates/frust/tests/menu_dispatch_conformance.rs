//! Cross-crate contracts of the menu-activation path: one signal producer, both native shells
//! feeding the shared core, and the handler path from a menu item (or its chord) to an app's
//! `shortcuts(..).on_menu(..)` handler.
//!
//! The first two tests are source scans (precedent: `theme_ladder_conformance.rs`), because the
//! macOS and Windows shells compile only on their own targets and the ubuntu-only CI can run
//! none of their code. The rest drive a `RenderRoot` through the facade's public view
//! vocabulary, the same event seam a shell uses, with `set_menu_commands` installing the table a
//! shell would build from its menu spec.
//!
//! The headless `Tester` keeps its root private, so these tests own a `RenderRoot` instead of
//! widening it.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/frust has a grandparent (the workspace root)")
        .to_path_buf()
}

/// Every `.rs` file below `dir`.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a readable directory entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Everything before the file's first `#[cfg(test)]` line, with comment lines and trailing `//`
/// comments dropped: the code that ships.
fn production_code(contents: &str) -> String {
    let mut kept = Vec::new();
    for line in contents.lines() {
        if line.trim() == "#[cfg(test)]" {
            break;
        }
        let code = match line.find("//") {
            Some(at) => &line[..at],
            None => line,
        };
        kept.push(code);
    }
    kept.join("\n")
}

/// Production call sites of `needle` (a `fn` definition of it does not count) under `crates/`,
/// as `path: line` entries.
fn production_calls(needle: &str) -> Vec<String> {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    let definition = format!("fn {needle}");
    let mut found = Vec::new();
    for file in files {
        let in_src = file
            .strip_prefix(&root)
            .ok()
            .is_some_and(|rel| rel.components().any(|c| c.as_os_str() == "src"));
        if !in_src {
            continue;
        }
        let contents = fs::read_to_string(&file).expect("a readable source file");
        for (i, line) in production_code(&contents).lines().enumerate() {
            // A line that opens with a quote is a string literal (a panic message), not a call.
            let literal = line.trim_start().starts_with('"');
            if line.contains(needle) && !line.contains(&definition) && !literal {
                let rel = file.strip_prefix(&root).unwrap_or(&file);
                found.push(format!("{}:{}", rel.display(), i + 1));
            }
        }
    }
    found
}

#[test]
fn only_the_desktop_core_pushes_menu_events() {
    let calls = production_calls("push_menu_event(");
    let desktop = "crates/frust-shell-desktop/src/app_handler.rs";
    assert!(
        calls.iter().any(|c| c.starts_with(desktop)),
        "{desktop} must feed activations into the menu signal; found {calls:?}"
    );
    let strays: Vec<_> = calls.iter().filter(|c| !c.starts_with(desktop)).collect();
    assert!(
        strays.is_empty(),
        "`push_menu_event(` is called in production code outside {desktop}: {strays:?}. A \
         per-OS shell hands activations to the desktop core, which is the single producer"
    );
}

#[test]
fn the_facade_reexports_push_menu_event_only_for_tests() {
    // A pure re-export (no call, so the producer scan above passes it), and only under the
    // `test-support` feature: an app's tests drive their `menu_events()` listener with it.
    let lib = workspace_root().join("crates/frust/src/lib.rs");
    let contents = fs::read_to_string(&lib).expect("the facade's lib.rs");
    let code = production_code(&contents);
    let lines: Vec<&str> = code.lines().collect();
    let mentions: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].contains("push_menu_event"))
        .collect();
    assert_eq!(
        mentions.len(),
        1,
        "the facade names `push_menu_event` once, in its test-support re-export"
    );
    let at = mentions[0];
    assert_eq!(lines[at].trim(), "pub use frust_reactive::push_menu_event;");
    let gate = lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim())
        .find(|line| !line.is_empty());
    assert_eq!(
        gate,
        Some("#[cfg(feature = \"test-support\")]"),
        "the re-export must sit directly under the test-support gate"
    );
}

#[test]
fn both_native_shells_hand_activations_to_the_core() {
    for shell in ["frust-shell-macos", "frust-shell-windows"] {
        let src = workspace_root().join("crates").join(shell).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        let mut code = String::new();
        for file in files {
            let contents = fs::read_to_string(&file).expect("a readable source file");
            code.push_str(&production_code(&contents));
            code.push('\n');
        }
        for needle in ["fn take_menu_activation(", "fn native_accelerator("] {
            assert!(
                code.contains(needle),
                "{shell} must implement `{needle}...)` so the desktop core can drain its menu"
            );
        }
        assert!(
            !code.contains("push_menu_event("),
            "{shell} must not push menu events itself; the desktop core does"
        );
    }
}

#[cfg(feature = "test-support")]
mod through_the_facade {
    use std::any::Any;
    use std::cell::RefCell;

    use frust::{OverlayKeys, overlay_portal, shortcuts, text, text_input};
    use frust_core::{
        Chord, FrameTime, InputEvent, Key, KeyEvent, MenuCommand, MenuTrigger, Modifiers,
        PointerButton, PointerEvent, PointerPhase, RenderRoot, View,
    };
    use frust_text::TextContext;
    use kurbo::{Point, Size};

    #[derive(Default)]
    struct App {
        opened: u32,
        dialog: u32,
        query: String,
        hints: RefCell<Vec<String>>,
    }

    fn command(id: &str, chord: &str) -> MenuCommand {
        MenuCommand {
            id: id.into(),
            label: id.to_string(),
            chord: Some(Chord::parse(chord).expect("a parseable chord")),
            enabled: true,
            native: false,
        }
    }

    fn native(command: MenuCommand) -> MenuCommand {
        MenuCommand {
            native: true,
            ..command
        }
    }

    fn ctrl(c: &str) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Character(c.to_string()),
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            repeat: false,
        })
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

    fn open_handler(root_view: impl View<App>) -> impl View<App> {
        shortcuts(root_view).on_menu("file.open", |app: &mut App| app.opened += 1)
    }

    #[test]
    fn a_menu_chord_runs_its_on_menu_handler_without_a_native_menu() {
        let mut root = RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", "Ctrl+O")]);
        let mut logic = |_: &mut App| open_handler(text("body"));
        let mut app = App::default();
        frame(&mut root, &mut logic, &mut app);

        assert!(root.event(&mut app, &ctrl("o")).handled);
        assert_eq!(app.opened, 1, "the chord press runs the handler once");
        assert_eq!(root.take_menu_activations().len(), 1);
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

    #[test]
    fn a_focused_text_input_keeps_an_accelerator_activation() {
        let mut root = RenderRoot::new();
        // Native: the host menu consumed both chords, so an accelerator replays the key.
        root.set_menu_commands(vec![
            native(command("edit.select_all", "Ctrl+A")),
            native(command("file.open", "Ctrl+O")),
        ]);
        let mut logic = |app: &mut App| {
            let field = text_input(app.query.clone(), |a: &mut App, q: String| a.query = q);
            shortcuts(field)
                .on_menu("edit.select_all", |a: &mut App| a.dialog += 1)
                .on_menu("file.open", |a: &mut App| a.opened += 1)
        };
        let mut app = App::default();
        frame(&mut root, &mut logic, &mut app);
        focus_field(&mut root, &mut app);

        let outcome =
            root.activate_menu_item(&mut app, "edit.select_all", MenuTrigger::Accelerator);
        assert!(outcome.handled, "the replayed key was answered");
        assert_eq!(
            app.dialog, 0,
            "the field kept Ctrl+A; the item did not fire"
        );
        assert!(root.is_focus_active(), "the field still holds focus");

        root.activate_menu_item(&mut app, "file.open", MenuTrigger::Accelerator);
        assert_eq!(
            app.opened, 1,
            "a key the field declines still fires its item"
        );
    }

    #[test]
    fn a_non_native_accelerator_activation_fires_past_a_focused_text_input() {
        let mut root = RenderRoot::new();
        root.set_menu_commands(vec![command("edit.select_all", "Ctrl+A")]);
        let mut logic = |app: &mut App| {
            let field = text_input(app.query.clone(), |a: &mut App, q: String| a.query = q);
            shortcuts(field).on_menu("edit.select_all", |a: &mut App| a.dialog += 1)
        };
        let mut app = App::default();
        frame(&mut root, &mut logic, &mut app);
        focus_field(&mut root, &mut app);

        let outcome =
            root.activate_menu_item(&mut app, "edit.select_all", MenuTrigger::Accelerator);
        assert!(outcome.handled);
        assert_eq!(app.dialog, 1, "no key the host never took is replayed");
    }

    #[test]
    fn a_pointer_activation_runs_the_handler_directly() {
        let mut root = RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", "Ctrl+O")]);
        let mut logic = |_: &mut App| open_handler(text("body"));
        let mut app = App::default();
        frame(&mut root, &mut logic, &mut app);

        let outcome = root.activate_menu_item(&mut app, "file.open", MenuTrigger::Pointer);
        assert!(outcome.handled);
        assert_eq!(app.opened, 1);
    }

    #[test]
    fn a_modal_masks_the_on_menu_handler() {
        let mut root = RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", "Ctrl+O")]);
        let mut logic = |_: &mut App| {
            let dialog =
                shortcuts(text("dialog")).on_menu("file.open", |a: &mut App| a.dialog += 1);
            open_handler(
                overlay_portal(text("anchor"))
                    .overlay(Some(dialog))
                    .keys(OverlayKeys::Modal),
            )
        };
        let mut app = App::default();
        frame(&mut root, &mut logic, &mut app);

        root.event(&mut app, &ctrl("o"));
        assert_eq!(app.opened, 0, "the tree under the modal is masked");
        assert_eq!(app.dialog, 1, "the modal's own handler ran");
    }

    #[test]
    fn shortcut_hints_lists_menu_chords() {
        let mut root = RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", "Ctrl+O")]);
        let mut logic = |app: &mut App| {
            *app.hints.borrow_mut() = frust::shortcut_hints()
                .iter()
                .map(|hint| hint.chord.display())
                .collect();
            open_handler(text("body"))
        };
        let mut app = App::default();
        // Hints lag one paint: the second rebuild reads what the first paint published.
        frame(&mut root, &mut logic, &mut app);
        frame(&mut root, &mut logic, &mut app);

        let expected = Chord::parse("Ctrl+O").unwrap().display();
        assert!(
            app.hints.borrow().contains(&expected),
            "hints {:?} must hold {expected:?}",
            app.hints.borrow()
        );
    }
}
