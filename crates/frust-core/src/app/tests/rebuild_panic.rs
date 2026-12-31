//! A root whose view panicked: poisoned, torn down once and replaced by the notice. `caught`
//! stands in for a shell's guard; the expected panics still print through the default hook.

use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};
use std::sync::{Mutex, MutexGuard};

use super::super::rebuild::NOTICE;
use super::*;
use crate::anim::FrameTime;
use crate::app::{RebuildFailure, RebuildStage, set_rebuild_failure_notice};
use crate::widget::{DiscardScene, Widget};

const WINDOW: Size = Size::new(200.0, 100.0);

/// Serializes this file, since the notice builder is process-wide, and restores the builder.
struct NoticeSlot(#[allow(dead_code)] MutexGuard<'static, ()>);

impl NoticeSlot {
    /// Hold the slot with no builder installed.
    fn empty() -> Self {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Self(guard)
    }
}

impl Drop for NoticeSlot {
    fn drop(&mut self) {
        *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// What to break, set between frames.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    Build,
    Rebuild,
}

#[derive(Default)]
struct Log {
    builds: Cell<u32>,
    teardowns: Cell<u32>,
    drops: Cell<u32>,
    events: Cell<u32>,
}

struct State {
    fault: Fault,
    teardown_panics: bool,
    slot: Option<u64>,
    message: String,
    log: Rc<Log>,
}

impl State {
    fn new(fault: Fault) -> Self {
        Self {
            fault,
            teardown_panics: false,
            slot: None,
            message: "the page broke".to_string(),
            log: Rc::default(),
        }
    }
}

/// Claims focus, an IME surface and the pointer on a `Down`, hover on a `Move`; counts its drops.
struct Page {
    log: Rc<Log>,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.log.drops.set(self.log.drops.get() + 1);
    }
}

impl Widget for Page {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.log.events.set(self.log.events.get() + 1);
        let InputEvent::Pointer(pointer) = event else {
            return EventResult::Ignored;
        };
        match pointer.phase {
            PointerPhase::Down => {
                ctx.capture_pointer();
                ctx.request_focus();
                ctx.publish_ime_state(ImeState {
                    active: true,
                    ..ImeState::default()
                });
            }
            PointerPhase::Move => {
                ctx.claim_hover();
            }
            _ => {}
        }
        EventResult::Handled
    }
}

struct PageView {
    fault: Fault,
    teardown_panics: bool,
    slot: Option<u64>,
    message: String,
    log: Rc<Log>,
}

impl View<State> for PageView {
    type Element = Page;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Page {
        if self.fault == Fault::Build {
            panic!("{}", self.message);
        }
        Page {
            log: Rc::clone(&self.log),
        }
    }

    fn rebuild(&self, _prev: &Self, _page: &mut Page, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        if self.fault == Fault::Rebuild {
            panic!("{}", self.message);
        }
        ChangeFlags::NONE
    }

    fn teardown(&self, _page: &mut Page, _ctx: &mut BuildCtx<'_>) {
        self.log.teardowns.set(self.log.teardowns.get() + 1);
        if let Some(slot) = self.slot {
            crate::widget::report_retired_slot(slot);
        }
        if self.teardown_panics {
            panic_any(7_u32);
        }
    }
}

fn page(state: &mut State) -> PageView {
    state.log.builds.set(state.log.builds.get() + 1);
    PageView {
        fault: state.fault,
        teardown_panics: state.teardown_panics,
        slot: state.slot,
        message: state.message.clone(),
        log: Rc::clone(&state.log),
    }
}

type Root = RenderRoot<State, PageView>;

/// Rebuild, returning the caught panic's text as the error.
fn caught(root: &mut Root, state: &mut State) -> Result<ChangeFlags, String> {
    catch_unwind(AssertUnwindSafe(|| root.rebuild(&mut page, state)))
        .map_err(|payload| *payload.downcast::<String>().expect("a formatted panic"))
}

fn frame(root: &mut Root) {
    root.layout(WINDOW);
    root.paint(&mut DiscardScene, FrameTime::ZERO);
}

/// A root that drew one healthy frame.
fn healthy(state: &mut State) -> Root {
    let mut root = Root::new();
    caught(&mut root, state).expect("the first build is healthy");
    frame(&mut root);
    root
}

/// Make the next rebuild panic and catch it.
fn break_rebuild(root: &mut Root, state: &mut State) {
    state.fault = Fault::Rebuild;
    caught(root, state).expect_err("the rebuild panics");
}

fn repaint_flags() -> ChangeFlags {
    ChangeFlags::LAYOUT | ChangeFlags::PAINT
}

#[test]
fn a_rebuild_panic_poisons_the_root_and_the_next_rebuild_installs_the_notice() {
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::None);
    let log = Rc::clone(&state.log);
    let mut root = healthy(&mut state);
    assert!(root.rebuild_failure().is_none());
    let old_root = root.root_id().unwrap();
    root.take_change_flags();

    state.fault = Fault::Rebuild;
    let text = caught(&mut root, &mut state).expect_err("the caller sees the panic");
    assert_eq!(text, "the page broke");
    let failure = root.rebuild_failure().expect("recorded");
    assert_eq!(failure.message, "the page broke");
    assert_eq!(failure.during, RebuildStage::Rebuild);
    assert_eq!(root.tree().roots(), vec![old_root]);
    assert!(root.has_pending_change_flags(), "a frame is asked for");
    assert_eq!((log.teardowns.get(), log.drops.get()), (0, 0));

    let semantics = root.semantics_generation();
    let builds = log.builds.get();
    assert_eq!(caught(&mut root, &mut state), Ok(repaint_flags()));
    let notice = root.root_id().unwrap();
    assert_ne!(notice, old_root);
    assert_eq!(root.tree().roots(), vec![notice]);
    assert!(root.take_change_flags().contains(repaint_flags()));
    assert_ne!(root.semantics_generation(), semantics);
    assert_eq!((log.teardowns.get(), log.drops.get()), (1, 1));

    // A standing flush mark is drained, or it would keep a shell's frame gate running.
    crate::event::mark_pending_result_flush();
    assert_eq!(caught(&mut root, &mut state), Ok(ChangeFlags::NONE));
    assert!(!crate::event::has_pending_result_flush());
    assert_eq!(log.builds.get(), builds, "the build closure never ran");
    assert_eq!(root.tree().roots(), vec![notice]);
    assert_eq!((log.teardowns.get(), log.drops.get()), (1, 1));
}

#[test]
fn the_poisoned_root_lays_out_and_paints_before_and_after_the_clean_up() {
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::None);
    let mut root = healthy(&mut state);
    break_rebuild(&mut root, &mut state);
    root.layout(WINDOW);
    let outcome = root.paint(&mut DiscardScene, FrameTime::ZERO);
    assert!(outcome.needs_frame, "the poisoned root asks for a frame");

    caught(&mut root, &mut state).unwrap();
    assert_eq!(root.layout(WINDOW), WINDOW, "the blank notice fills");
    root.paint(&mut DiscardScene, FrameTime::ZERO);
    root.semantics();
}

#[test]
fn a_teardown_that_panics_still_drops_the_tree() {
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::None);
    state.teardown_panics = true;
    let log = Rc::clone(&state.log);
    let mut root = healthy(&mut state);
    break_rebuild(&mut root, &mut state);

    assert_eq!(caught(&mut root, &mut state), Ok(repaint_flags()));
    assert_eq!((log.teardowns.get(), log.drops.get()), (1, 1));
    assert_eq!(root.tree().roots(), vec![root.root_id().unwrap()]);
    assert_eq!(root.rebuild_failure().unwrap().message, "the page broke");
    assert_eq!(caught(&mut root, &mut state), Ok(ChangeFlags::NONE));
}

#[test]
fn a_first_build_panic_poisons_the_root_with_nothing_to_tear_down() {
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::Build);
    let log = Rc::clone(&state.log);
    let mut root = Root::new();
    caught(&mut root, &mut state).expect_err("the build panics");
    let failure = root.rebuild_failure().unwrap();
    assert_eq!(failure.during, RebuildStage::Build);
    assert!(root.tree().roots().is_empty());

    assert_eq!(caught(&mut root, &mut state), Ok(repaint_flags()));
    assert_eq!(root.tree().roots(), vec![root.root_id().unwrap()]);
    assert_eq!((log.builds.get(), log.teardowns.get()), (1, 0));
    frame(&mut root);
}

/// The widget the test builder returns.
struct Notice(String);

impl Widget for Notice {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        scene.draw_text(ctx.origin(), &self.0);
    }
}

fn notice(failure: &RebuildFailure, ctx: &mut BuildCtx<'_>) -> Box<dyn Widget> {
    ctx.alloc_id();
    Box::new(Notice(format!("{}: {}", failure.during, failure.message)))
}

fn broken_notice(_failure: &RebuildFailure, _ctx: &mut BuildCtx<'_>) -> Box<dyn Widget> {
    panic!("the notice broke")
}

/// The text the notice painted after `state` broke a rebuild.
fn painted_after_panic(state: &mut State) -> Vec<String> {
    let mut root = healthy(state);
    break_rebuild(&mut root, state);
    assert_eq!(caught(&mut root, state), Ok(repaint_flags()));
    assert_eq!(root.tree().roots(), vec![root.root_id().unwrap()]);
    root.layout(WINDOW);
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);
    scene.texts.into_iter().map(|(_, text)| text).collect()
}

#[test]
fn the_installed_builder_makes_the_notice_and_may_itself_panic() {
    let _slot = NoticeSlot::empty();
    set_rebuild_failure_notice(broken_notice);
    assert!(painted_after_panic(&mut State::new(Fault::None)).is_empty());

    set_rebuild_failure_notice(notice);
    let painted = painted_after_panic(&mut State::new(Fault::None));
    assert_eq!(painted, ["rebuild: the page broke"]);

    // Two-byte characters behind one odd byte: the cut lands inside one and backs off.
    let mut state = State::new(Fault::None);
    state.message = format!("x{}", "é".repeat(600));
    let expected = format!("rebuild: x{}...", "é".repeat(511));
    assert_eq!(painted_after_panic(&mut state), [expected]);
}

/// A payload that is no string is named as such.
struct OddView;

impl View<()> for OddView {
    type Element = Notice;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Notice {
        panic_any(3_u8)
    }
    fn rebuild(&self, _prev: &Self, _el: &mut Notice, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn a_payload_that_is_no_string_gets_a_placeholder_and_reaches_the_caller() {
    let mut root: RenderRoot<(), OddView> = RenderRoot::new();
    let result = catch_unwind(AssertUnwindSafe(|| root.rebuild(&mut |_| OddView, &mut ())));
    assert_eq!(result.unwrap_err().downcast_ref::<u8>(), Some(&3));
    let failure = root.rebuild_failure().unwrap();
    assert_eq!(failure.message, "<non-string panic payload>");
}

/// Set in the child process of the test below.
const RETIRE_CHILD: &str = "FRUST_REBUILD_PANIC_RETIRE_CHILD";

/// The retire list is process-wide and sibling tests assert its exact contents, so this one
/// reports its slot from a process of its own.
#[test]
fn the_old_trees_platform_view_slot_is_retired() {
    if std::env::var_os(RETIRE_CHILD).is_none() {
        let name = std::thread::current().name().unwrap().to_string();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name.as_str(), "--exact", "--test-threads=1"])
            .env(RETIRE_CHILD, "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
        return;
    }
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::None);
    let slot_id = crate::widget::next_slot_id();
    state.slot = Some(slot_id);
    let mut root = healthy(&mut state);
    break_rebuild(&mut root, &mut state);
    assert!(root.take_retired_platform_views().is_empty());
    caught(&mut root, &mut state).unwrap();
    assert_eq!(crate::widget::take_retired_slots(), vec![slot_id]);
}

#[test]
fn the_clean_up_ends_the_focus_ime_and_hover_the_old_tree_held() {
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::None);
    let mut root = healthy(&mut state);
    for phase in [PointerPhase::Down, PointerPhase::Up, PointerPhase::Move] {
        root.event(&mut state, &pointer(phase, 5.0, 5.0));
    }
    break_rebuild(&mut root, &mut state);
    assert!(root.is_focus_active() && root.ime_state().is_some());
    assert!(root.is_hover_active());
    let (generation, epoch) = (root.focus_ime_generation(), root.focus_epoch());

    caught(&mut root, &mut state).unwrap();
    assert!(!root.is_focus_active());
    assert!(root.ime_state().is_none());
    assert!(!root.is_hover_active());
    assert_ne!(root.focus_ime_generation(), generation);
    assert_ne!(root.focus_epoch(), epoch);
}

#[test]
fn a_capture_whose_release_was_dropped_ends_with_the_old_tree() {
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::None);
    let mut root = healthy(&mut state);
    root.event(&mut state, &pointer(PointerPhase::Down, 5.0, 5.0));
    break_rebuild(&mut root, &mut state);
    root.event(&mut state, &pointer(PointerPhase::Up, 5.0, 5.0));
    assert!(root.is_pointer_captured(), "the release reached nothing");
    caught(&mut root, &mut state).unwrap();
    assert!(!root.is_pointer_captured());
}

#[test]
fn input_between_the_panic_and_the_clean_up_reaches_no_widget() {
    let _slot = NoticeSlot::empty();
    let mut state = State::new(Fault::None);
    let log = Rc::clone(&state.log);
    let mut root = healthy(&mut state);
    let down = pointer(PointerPhase::Down, 5.0, 5.0);
    let before = log.events.get();
    break_rebuild(&mut root, &mut state);
    assert_eq!(root.event(&mut state, &down), EventOutcome::default());
    assert_eq!(log.events.get(), before);
    assert!(!root.is_focus_active() && !root.is_pointer_captured());

    // The notice takes events like any root.
    caught(&mut root, &mut state).unwrap();
    root.event(&mut state, &down);
    assert_eq!(log.events.get(), before);
}

#[test]
fn a_hundred_healthy_rebuilds_keep_one_root_and_never_tear_down() {
    let mut state = State::new(Fault::None);
    let log = Rc::clone(&state.log);
    let mut root = healthy(&mut state);
    let id = root.root_id();
    for _ in 0..100 {
        assert_eq!(caught(&mut root, &mut state), Ok(ChangeFlags::NONE));
        frame(&mut root);
    }
    assert_eq!(root.root_id(), id);
    assert_eq!(root.tree().roots().len(), 1);
    assert!(root.rebuild_failure().is_none());
    assert_eq!(log.builds.get(), 101);
    assert_eq!((log.teardowns.get(), log.drops.get()), (0, 0));
}
