use std::any::Any;

use frust::authoring::text::TextContext;
use frust::authoring::{
    DiscardScene, InputEvent, Key, KeyEvent, Modifiers, NamedKey, PointerButton, PointerEvent,
    PointerPhase,
};
use frust::{NavigatorController, button, text_input};
use frust_core::{FrameTime, RenderRoot};
use frust_glyph::{
    GlyphDialogView, glyph_dialog, glyph_sheet, show_glyph_dialog, show_glyph_sheet,
};
use frust_widgets::navigator;
use kurbo::{Point, Size};

#[derive(Default)]
struct S {
    text: String,
    submitted: Option<String>,
}

fn dialog(s: &mut S) -> GlyphDialogView<S> {
    glyph_dialog().title("Rename").content(
        text_input(s.text.clone(), |s: &mut S, v: String| s.text = v)
            .on_submit(|s: &mut S, v: String| s.submitted = Some(v)),
    )
}

fn ptr(phase: PointerPhase, p: Point) -> InputEvent {
    InputEvent::Pointer(PointerEvent {
        phase,
        position: p,
        button: PointerButton::Primary,
    })
}

fn key(key: Key) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key,
        modifiers: Modifiers::default(),
        repeat: false,
    })
}

#[test]
fn a_field_tapped_before_the_appear_grant_keeps_the_session() {
    let area = Size::new(375.0, 667.0);
    let mut root: RenderRoot<S, GlyphDialogView<S>> = RenderRoot::new();
    let mut state = S::default();
    let mut tcx = TextContext::new();
    root.rebuild(&mut dialog, &mut state);
    root.layout_with_text(area, &mut tcx as &mut dyn Any);
    root.paint(&mut DiscardScene, FrameTime::from_nanos(0));
    assert!(
        !root.is_focus_active(),
        "the appear request is still pending"
    );
    let field = root
        .inspect()
        .into_iter()
        .find(|n| n.type_name.contains("TextInput"))
        .expect("the content field")
        .bounds
        .center();
    root.event(&mut state, &ptr(PointerPhase::Down, field));
    root.event(&mut state, &ptr(PointerPhase::Up, field));
    assert!(
        root.ime_state().is_some(),
        "the tapped field owns the session after one tap"
    );
    for c in ["a", "b"] {
        root.event(&mut state, &key(Key::Character(c.into())));
    }
    root.event(&mut state, &key(Key::Named(NamedKey::Enter)));
    assert_eq!(state.text, "ab");
    assert_eq!(state.submitted.as_deref(), Some("ab"));
}

/// A navigator app driven as a shell would: 100 ms per frame.
struct App {
    controller: NavigatorController<S>,
    root: RenderRoot<S, frust::NavigatorView<S>>,
    state: S,
    tcx: TextContext,
    clock_ms: u64,
}

impl App {
    fn new() -> Self {
        let mut app = App {
            controller: NavigatorController::new(),
            root: RenderRoot::new(),
            state: S::default(),
            tcx: TextContext::new(),
            clock_ms: 0,
        };
        app.settle();
        app
    }

    /// One frame; returns whether the root asked for another.
    fn frame(&mut self) -> bool {
        let ctrl = self.controller.clone();
        let mut build = move |_: &mut S| navigator(&ctrl, || frust::text("page"));
        self.root.rebuild(&mut build, &mut self.state);
        self.root
            .layout_with_text(Size::new(375.0, 667.0), &mut self.tcx as &mut dyn Any);
        self.clock_ms += 100;
        let out = self.root.paint(
            &mut DiscardScene,
            FrameTime::from_nanos(self.clock_ms * 1_000_000),
        );
        out.needs_frame || out.needs_layout
    }

    /// Frames until the root rests, and at least ten.
    fn settle(&mut self) {
        for i in 0..200 {
            if !self.frame() && i >= 9 {
                return;
            }
        }
        panic!("the root never came to rest");
    }

    fn open_sheet(&mut self) {
        let ctrl = self.controller.clone();
        show_glyph_sheet(
            &self.controller,
            move || {
                let ctrl = ctrl.clone();
                glyph_sheet(button("Rename", move |_: &mut S| {
                    ctrl.pop();
                    show_glyph_dialog(
                        &ctrl,
                        || {
                            glyph_dialog().title("Rename").content(
                                text_input("old", |s: &mut S, v: String| s.text = v)
                                    .on_submit(|s: &mut S, v: String| s.submitted = Some(v)),
                            )
                        },
                        |_: &mut S, _| {},
                    );
                }))
            },
            |_: &mut S, _| {},
        );
        self.settle();
    }

    fn centre_of(&self, type_name: &str) -> Option<Point> {
        self.root
            .inspect()
            .into_iter()
            .find(|n| n.type_name.contains(type_name))
            .map(|n| n.bounds.center())
    }

    fn tap(&mut self, p: Point) {
        self.root
            .event(&mut self.state, &ptr(PointerPhase::Down, p));
        self.root.event(&mut self.state, &ptr(PointerPhase::Up, p));
    }

    fn tap_row(&mut self) {
        let row = self.centre_of("Button").expect("the sheet row");
        self.tap(row);
    }

    /// One tap on the field, then two characters and Enter, no frame between.
    fn tap_and_type(&mut self) {
        let field = self.centre_of("TextInput").expect("the dialog field");
        assert!(self.centre_of("Button").is_none(), "the sheet row is gone");
        self.tap(field);
        assert!(
            self.root.ime_state().is_some(),
            "the tapped field owns the session after one tap (focus active: {})",
            self.root.is_focus_active()
        );
        for c in ["x", "y"] {
            self.root
                .event(&mut self.state, &key(Key::Character(c.into())));
        }
        self.root
            .event(&mut self.state, &key(Key::Named(NamedKey::Enter)));
        // The field is centred-tap seeded with "old": the tap lands past
        // the end of the short text, so the caret sits at the end and the
        // typed pair is appended. Enter submits the whole value.
        assert_eq!(self.state.text, "oldxy");
        assert_eq!(self.state.submitted.as_deref(), Some("oldxy"));
    }
}

#[test]
fn a_field_in_a_dialog_pushed_from_a_sheet_row_takes_keys_after_one_tap() {
    let mut app = App::new();
    app.open_sheet();
    app.tap_row();
    app.settle();
    app.tap_and_type();
}

#[test]
fn a_field_in_a_dialog_pushed_from_a_sheet_row_takes_keys_when_tapped_in_the_frame_the_dialog_first_paints()
 {
    let mut app = App::new();
    app.open_sheet();
    app.tap_row();
    for _ in 0..200 {
        app.frame();
        if app.centre_of("TextInput").is_some() {
            break;
        }
    }
    assert!(app.centre_of("TextInput").is_some(), "the dialog appeared");
    app.tap_and_type();
}
