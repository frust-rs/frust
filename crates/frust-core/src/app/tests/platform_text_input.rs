//! The host text system: a shell pushes it with `set_platform_text_input`; any widget reads it
//! as `EventCtx::platform_text_input()` during a dispatch. A key a widget leaves to the platform
//! (`EventCtx::leave_key_to_platform`) stops there, and so does its release.

use super::*;
use crate::event::PlatformTextInput;

type Seen = Rc<RefCell<Vec<PlatformTextInput>>>;

/// A leaf recording `ctx.platform_text_input()` per key event.
struct Probe {
    seen: Seen,
}

impl crate::widget::Widget for Probe {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 100.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if matches!(event, InputEvent::Key(_)) {
            self.seen.borrow_mut().push(ctx.platform_text_input());
        }
        EventResult::Ignored
    }
}

#[derive(Clone)]
struct ProbeView {
    seen: Seen,
}

impl View<()> for ProbeView {
    type Element = Probe;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Probe {
        Probe {
            seen: Rc::clone(&self.seen),
        }
    }
    fn rebuild(&self, _p: &Self, _e: &mut Probe, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn harness() -> (RenderRoot<(), ProbeView>, Seen) {
    let seen: Seen = Rc::default();
    let view = ProbeView {
        seen: Rc::clone(&seen),
    };
    let mut root: RenderRoot<(), ProbeView> = RenderRoot::new();
    root.rebuild(&mut move |_: &mut ()| view.clone(), &mut ());
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    (root, seen)
}

fn key() -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: Key::Character("k".into()),
        modifiers: Modifiers::NONE,
        repeat: false,
    })
}

#[test]
fn a_fresh_root_runs_no_platform_text_system() {
    let (mut root, seen) = harness();
    assert_eq!(PlatformTextInput::default(), PlatformTextInput::None);
    assert_eq!(root.platform_text_input(), PlatformTextInput::None);
    root.event(&mut (), &key());
    assert_eq!(*seen.borrow(), [PlatformTextInput::None]);
}

#[test]
fn a_widget_reads_the_value_set_on_the_root_during_a_key_event() {
    let (mut root, seen) = harness();
    root.set_platform_text_input(PlatformTextInput::Android);
    root.event(&mut (), &key());
    root.set_platform_text_input(PlatformTextInput::Ios);
    root.event(&mut (), &key());
    assert_eq!(root.platform_text_input(), PlatformTextInput::Ios);
    assert_eq!(
        *seen.borrow(),
        [PlatformTextInput::Android, PlatformTextInput::Ios]
    );
}

#[test]
fn a_context_outside_any_pass_reads_none() {
    let mut count = 0u32;
    let ctx = EventCtx::new(&mut count, Point::ZERO, Size::ZERO);
    assert_eq!(ctx.platform_text_input(), PlatformTextInput::None);
}

#[test]
fn set_platform_text_input_dirties_nothing() {
    let (mut root, seen) = harness();
    root.take_change_flags();
    root.set_platform_text_input(PlatformTextInput::Android);
    assert!(!root.has_pending_change_flags());
    assert!(seen.borrow().is_empty(), "no event is delivered");
}

// --- a key a widget leaves to the platform ---

use crate::shortcuts::{Chord, ShortcutDecl, ShortcutId, ShortcutScope};
use crate::widget::{ChildPod, Widget};

#[derive(Default)]
struct Log {
    /// Whether the field leaves the keys it sees to the platform.
    leave: bool,
    /// `"<who> <event>"` for every key, release and shortcut answer, in order.
    seen: Vec<String>,
    /// The leaves that painted focused on the latest frame.
    focused: Vec<&'static str>,
}

type Shared = Rc<RefCell<Log>>;

/// A focusable leaf taking focus on a press; the "field" one leaves keys when `Log::leave`.
struct Leaf {
    name: &'static str,
    log: Shared,
}

impl Widget for Leaf {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 40.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        if ctx.has_focus() {
            self.log.borrow_mut().focused.push(self.name);
        }
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Key(key) | InputEvent::KeyUp(key) => {
                let up = matches!(event, InputEvent::KeyUp(_));
                let mut log = self.log.borrow_mut();
                log.seen.push(format!(
                    "{} {}{:?}",
                    self.name,
                    if up { "up " } else { "" },
                    key.key
                ));
                if !up && self.name == "field" && log.leave {
                    ctx.leave_key_to_platform();
                }
                EventResult::Ignored
            }
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
    fn is_focusable(&self) -> bool {
        true
    }
}

/// The root: declares an app-global `k` shortcut and answers it, routes like `frust-widgets`'
/// helpers, and logs every key its focused child returns `Ignored` for.
struct Ancestor {
    shortcut: ShortcutId,
    children: Vec<ChildPod>,
    log: Shared,
}

impl Widget for Ancestor {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        for (i, pod) in self.children.iter_mut().enumerate() {
            pod.layout_child(ctx, &BoxConstraints::loose(Size::new(100.0, 40.0)));
            pod.set_origin(Point::new(0.0, 40.0 * i as f64));
        }
        bc.constrain(Size::new(100.0, 100.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        ctx.register_shortcut(ShortcutDecl {
            id: self.shortcut,
            chord: Chord::parse("k").unwrap(),
            label: "k".into(),
            scope: ShortcutScope::AppGlobal,
            group: None,
        });
        for pod in &mut self.children {
            pod.paint_child(ctx, scene);
        }
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Shortcut(id) = event
            && *id == self.shortcut
        {
            self.log.borrow_mut().seen.push("shortcut k".into());
            return EventResult::Handled;
        }
        if event.is_broadcast() {
            for pod in &mut self.children {
                pod.event_child(ctx, event);
            }
            return EventResult::Ignored;
        }
        if event.is_focus_routed() {
            let Some(pod) = self.children.iter_mut().find(|p| p.holds_live_focus()) else {
                return EventResult::Ignored;
            };
            let result = pod.event_child(ctx, event);
            if let (EventResult::Ignored, InputEvent::Key(key) | InputEvent::KeyUp(key)) =
                (result, event)
            {
                let up = if matches!(event, InputEvent::KeyUp(_)) {
                    "up "
                } else {
                    ""
                };
                self.log
                    .borrow_mut()
                    .seen
                    .push(format!("ancestor {up}{:?}", key.key));
            }
            return result;
        }
        let position = event.position();
        match self.children.iter_mut().find(|p| p.contains(position)) {
            Some(pod) => pod.event_child(ctx, event),
            None => EventResult::Ignored,
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for pod in &self.children {
            visitor(pod);
        }
    }
}

#[derive(Clone)]
struct AncestorView {
    log: Shared,
}

impl View<()> for AncestorView {
    type Element = Ancestor;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Ancestor {
        let leaf = |name| {
            ChildPod::new(Box::new(Leaf {
                name,
                log: Rc::clone(&self.log),
            }))
        };
        Ancestor {
            shortcut: ShortcutId::next(),
            children: vec![leaf("field"), leaf("next")],
            log: Rc::clone(&self.log),
        }
    }
    fn rebuild(&self, _p: &Self, _e: &mut Ancestor, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

struct Tree {
    root: RenderRoot<(), AncestorView>,
    log: Shared,
}

impl Tree {
    /// The field focused, with keys left to the platform when `leave`.
    fn new(leave: bool) -> Self {
        let log: Shared = Rc::default();
        log.borrow_mut().leave = leave;
        let view = AncestorView {
            log: Rc::clone(&log),
        };
        let mut tree = Self {
            root: RenderRoot::new(),
            log,
        };
        tree.root
            .rebuild(&mut move |_: &mut ()| view.clone(), &mut ());
        tree.frame();
        tree.root
            .event(&mut (), &pointer(PointerPhase::Down, 10.0, 10.0));
        tree.frame();
        assert_eq!(tree.log.borrow().focused, ["field"]);
        tree.log.borrow_mut().seen.clear();
        tree
    }

    fn frame(&mut self) {
        self.log.borrow_mut().focused.clear();
        self.root.layout(Size::new(100.0, 100.0));
        self.root
            .paint(&mut RecordingScene::default(), FrameTime::ZERO);
    }

    fn send(&mut self, event: &InputEvent) -> EventOutcome {
        let outcome = self.root.event(&mut (), event);
        self.frame();
        outcome
    }

    fn seen(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log.borrow_mut().seen)
    }
}

fn press(key: Key) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key,
        modifiers: Modifiers::NONE,
        repeat: false,
    })
}

fn release(key: Key) -> InputEvent {
    InputEvent::KeyUp(KeyEvent {
        key,
        modifiers: Modifiers::NONE,
        repeat: false,
    })
}

fn k() -> Key {
    Key::Character("k".into())
}

#[test]
fn a_key_left_to_the_platform_fires_no_shortcut_and_stays_unhandled() {
    let mut tree = Tree::new(true);
    let outcome = tree.send(&press(k()));
    assert!(!outcome.handled);
    assert!(tree.root.key_left_to_platform());
    assert_eq!(
        tree.seen(),
        ["field Character(\"k\")"],
        "no ancestor, no shortcut"
    );
}

#[test]
fn a_key_merely_declined_still_reaches_the_ancestor_and_the_shortcut() {
    let mut tree = Tree::new(false);
    let outcome = tree.send(&press(k()));
    assert!(outcome.handled, "the shortcut answered");
    assert!(!tree.root.key_left_to_platform());
    assert_eq!(
        tree.seen(),
        [
            "field Character(\"k\")",
            "ancestor Character(\"k\")",
            "shortcut k"
        ]
    );
}

#[test]
fn every_key_dispatch_resets_the_readback() {
    let mut tree = Tree::new(true);
    tree.send(&press(k()));
    assert!(tree.root.key_left_to_platform());
    tree.log.borrow_mut().leave = false;
    tree.send(&press(Key::Named(NamedKey::F2)));
    assert!(!tree.root.key_left_to_platform());
    tree.log.borrow_mut().leave = true;
    tree.send(&press(Key::Named(NamedKey::F3)));
    assert!(tree.root.key_left_to_platform());
    // A release of a key never held dispatches nothing, and still resets it.
    tree.send(&release(Key::Named(NamedKey::F4)));
    assert!(!tree.root.key_left_to_platform());
}

#[test]
fn a_re_press_reads_back_its_own_pass_not_the_release_before_it() {
    let mut tree = Tree::new(true);
    tree.send(&press(k()));
    tree.seen();
    tree.log.borrow_mut().leave = false;
    let outcome = tree.send(&press(k()));
    assert!(outcome.handled, "the shortcut answered the new press");
    assert!(!tree.root.key_left_to_platform());
    assert_eq!(
        tree.seen(),
        [
            "field up Character(\"k\")",
            "field Character(\"k\")",
            "ancestor Character(\"k\")",
            "shortcut k"
        ]
    );
}

#[test]
fn a_key_pass_that_returns_early_reads_back_false() {
    let mut tree = Tree::new(true);
    tree.send(&press(k()));
    assert!(tree.root.key_left_to_platform());
    // Unreachable through `event` (a built root stays built, and `event` resets first).
    tree.root.root_id = None;
    let key = KeyEvent {
        key: k(),
        modifiers: Modifiers::NONE,
        repeat: false,
    };
    tree.root
        .press_key(&mut (), &InputEvent::Key(key.clone()), &key);
    assert!(!tree.root.key_left_to_platform());
}

#[test]
fn a_tab_left_to_the_platform_does_not_traverse_focus() {
    let mut tree = Tree::new(true);
    let tab = Key::Named(NamedKey::Tab);
    assert!(!tree.send(&press(tab.clone())).handled);
    assert_eq!(tree.log.borrow().focused, ["field"]);
    tree.send(&release(tab.clone()));

    tree.log.borrow_mut().leave = false;
    assert!(tree.send(&press(tab)).handled, "traversal answered");
    assert_eq!(tree.log.borrow().focused, ["next"]);
}

#[test]
fn the_release_of_a_press_left_to_the_platform_is_left_too() {
    let mut tree = Tree::new(true);
    tree.send(&press(k()));
    tree.seen();
    let outcome = tree.send(&release(k()));
    assert!(!outcome.handled);
    assert!(tree.root.key_left_to_platform());
    assert_eq!(
        tree.seen(),
        ["field up Character(\"k\")"],
        "the ancestor never sees it"
    );

    tree.log.borrow_mut().leave = false;
    tree.send(&press(k()));
    tree.seen();
    tree.send(&release(k()));
    assert!(!tree.root.key_left_to_platform());
    assert_eq!(
        tree.seen(),
        ["field up Character(\"k\")", "ancestor up Character(\"k\")"]
    );
}
