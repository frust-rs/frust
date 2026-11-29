//! A text field's `on_key` hook: a palette field declines bare Left/Right so a `shortcuts` wrapper
//! around it takes them, while the field keeps its focus, caret and typing.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::time::Duration;

use frust::authoring::{InputEvent, Key, KeyEvent, Modifiers, NamedKey};
use frust::testing::Tester;
use frust::{CaretInfo, KeyEventResult, View, shortcuts, text_input};
use kurbo::{Point, Size};

const FRAME: Duration = Duration::from_millis(16);

#[derive(Default)]
struct Palette {
    query: String,
    level: i32,
    caret: Option<usize>,
    hooked: u32,
}

fn palette(p: &mut Palette) -> impl View<Palette> + use<> {
    let field = text_input(p.query.clone(), |p: &mut Palette, q: String| p.query = q)
        .on_caret_change(|p: &mut Palette, info: CaretInfo| p.caret = Some(info.offset))
        .on_key(|p: &mut Palette, key: &KeyEvent| {
            p.hooked += 1;
            let horizontal = matches!(
                key.key,
                Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowRight)
            );
            if horizontal && key.modifiers == Modifiers::default() {
                KeyEventResult::SkipRemainingHandlers
            } else {
                KeyEventResult::Ignored
            }
        });
    shortcuts(field)
        .on("ArrowLeft", "Decrease", |p: &mut Palette| p.level -= 1)
        .on("ArrowRight", "Increase", |p: &mut Palette| p.level += 1)
}

fn tester() -> Tester<Palette, impl View<Palette>> {
    Tester::new(Palette::default(), palette, Size::new(400.0, 300.0))
}

/// A few frames: a focused field blinks its caret, so the tree never goes idle.
fn settle<V: View<Palette>>(tester: &mut Tester<Palette, V>) {
    for _ in 0..4 {
        tester.pump(FRAME);
    }
}

fn field_center<V: View<Palette>>(tester: &Tester<Palette, V>) -> Point {
    tester
        .inspect()
        .into_iter()
        .find(|node| node.type_name.contains("TextInputWidget"))
        .expect("the page holds a text field")
        .bounds
        .center()
}

fn type_text<V: View<Palette>>(tester: &mut Tester<Palette, V>, text: &str) {
    for c in text.chars() {
        let outcome = tester.send(&InputEvent::Key(KeyEvent {
            key: Key::Character(c.to_string()),
            modifiers: Modifiers::default(),
            repeat: false,
        }));
        assert!(outcome.handled, "the field took {c:?}");
        tester.pump(FRAME);
    }
}

/// A tester whose field is focused and holds `text`, caret at its end.
fn focused_with(text: &str) -> Tester<Palette, impl View<Palette>> {
    let mut tester = tester();
    let at = field_center(&tester);
    tester.tap(at);
    settle(&mut tester);
    type_text(&mut tester, text);
    settle(&mut tester);
    tester
}

#[test]
fn left_and_right_reach_a_shortcuts_wrapper_while_the_field_keeps_focus_and_caret() {
    let mut tester = focused_with("abc");
    let field = tester.focus_info().expect("the tap focused the field").node;
    assert_eq!(tester.state().caret, Some(3));

    tester.key("ArrowLeft");
    settle(&mut tester);
    tester.key("ArrowLeft");
    settle(&mut tester);
    tester.key("ArrowRight");
    settle(&mut tester);

    assert_eq!(
        tester.state().level,
        -1,
        "the wrapper ran Left, Left, Right"
    );
    assert_eq!(
        tester.focus_info().map(|info| info.node),
        Some(field),
        "the field kept its focus"
    );
    assert_eq!(tester.state().caret, Some(3), "and its caret");
    assert_eq!(tester.state().query, "abc");

    tester.key("Shift+ArrowLeft");
    settle(&mut tester);
    assert_eq!(tester.state().level, -1, "a chorded arrow is the field's");
    assert_eq!(tester.state().caret, Some(2), "it extends the selection");
}

#[test]
fn a_hook_that_skips_still_asks_for_a_redraw() {
    // No wrapper: the skipped key reaches nothing else, so only the hook can ask for the redraw.
    let mut tester = Tester::new(
        Palette::default(),
        |p: &mut Palette| {
            text_input(p.query.clone(), |p: &mut Palette, q: String| p.query = q).on_key(
                |p: &mut Palette, _: &KeyEvent| {
                    p.hooked += 1;
                    KeyEventResult::SkipRemainingHandlers
                },
            )
        },
        Size::new(400.0, 300.0),
    );
    let at = field_center(&tester);
    tester.tap(at);
    settle(&mut tester);

    let outcome = tester.send(&InputEvent::Key(KeyEvent {
        key: Key::Named(NamedKey::ArrowLeft),
        modifiers: Modifiers::default(),
        repeat: false,
    }));
    assert_eq!(tester.state().hooked, 1, "the hook was consulted");
    assert!(!outcome.handled, "nothing took the skipped key");
    assert!(outcome.needs_redraw, "the hook's change is drawn");
}

#[test]
fn typing_still_works_with_the_hook_installed() {
    let mut tester = focused_with("hello");

    assert_eq!(tester.state().query, "hello");
    assert_eq!(tester.state().caret, Some(5));
    assert_eq!(tester.state().hooked, 5, "the hook saw each key first");

    tester.key("Backspace");
    settle(&mut tester);
    assert_eq!(tester.state().query, "hell");
    assert_eq!(tester.state().level, 0, "no shortcut fired");
}
