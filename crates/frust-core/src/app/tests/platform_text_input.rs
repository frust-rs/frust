//! The host text system: a shell pushes it with `set_platform_text_input`; any widget reads it
//! as `EventCtx::platform_text_input()` during a dispatch.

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
