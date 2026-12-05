//! Root final callbacks ([`BuildCtx::defer_final`]): when they run, over which state, and how the
//! deferred-callback flush re-diffs what they change.

use super::*;
use crate::event::has_pending_result_flush;
use crate::view::{AnyView, any};

type Hook = Rc<dyn Fn(&mut BuildCtx<'_>)>;
type Log = Rc<RefCell<Vec<String>>>;
type Root = RenderRoot<Fin, AnyView<Fin>>;

const CHAIN_END: u32 = 6;

#[derive(Default)]
struct Fin {
    arm: u32,
    label: String,
    count: u32,
}

/// A leaf that logs its lifecycle and runs optional hooks; `K` makes distinct view types.
struct Leaf<const K: u8> {
    label: String,
    log: Log,
    teardown: Option<Hook>,
    rebuild: Option<Hook>,
}

struct LeafWidget<const K: u8>;

impl<const K: u8> crate::widget::Widget for LeafWidget<K> {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(10.0, 10.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

impl<S: 'static, const K: u8> View<S> for Leaf<K> {
    type Element = LeafWidget<K>;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget<K> {
        note(&self.log, format!("build {K}:{}", self.label));
        LeafWidget
    }

    fn rebuild(
        &self,
        _prev: &Self,
        _el: &mut LeafWidget<K>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        note(&self.log, format!("rebuild {K}:{}", self.label));
        if let Some(hook) = &self.rebuild {
            hook(ctx);
        }
        ChangeFlags::NONE
    }

    fn teardown(&self, _el: &mut LeafWidget<K>, ctx: &mut BuildCtx<'_>) {
        note(&self.log, format!("teardown {K}"));
        if let Some(hook) = &self.teardown {
            hook(ctx);
        }
    }
}

fn leaf<const K: u8>(label: impl Into<String>, log: &Log) -> Leaf<K> {
    Leaf {
        label: label.into(),
        log: log.clone(),
        teardown: None,
        rebuild: None,
    }
}

impl<const K: u8> Leaf<K> {
    fn on_teardown(mut self, hook: impl Fn(&mut BuildCtx<'_>) + 'static) -> Self {
        self.teardown = Some(Rc::new(hook));
        self
    }

    /// Defer a root final at teardown that applies `f` and logs `name`.
    fn teardown_final(self, name: &'static str, f: fn(&mut Fin)) -> Self {
        let log = self.log.clone();
        self.on_teardown(move |ctx| {
            let log = log.clone();
            ctx.defer_final::<Fin>(move |e| {
                f(e.state_mut::<Fin>());
                note(&log, name);
            });
        })
    }
}

fn note(log: &Log, entry: impl Into<String>) {
    log.borrow_mut().push(entry.into());
}

fn entries(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn a_final_deferred_in_teardown_runs_once_against_root_state() {
    let log = Log::default();
    let l = log.clone();
    let mut build = move |s: &mut Fin| -> AnyView<Fin> {
        note(&l, "build");
        match s.arm {
            0 => any(leaf::<0>("a", &l).teardown_final("final", |s| s.count += 1)),
            _ => any(leaf::<1>("b", &l)),
        }
    };
    let mut root = Root::new();
    let mut state = Fin::default();
    root.rebuild(&mut build, &mut state);
    entries(&log);
    state.arm = 1;
    root.rebuild(&mut build, &mut state);
    assert_eq!(state.count, 1);
    assert_eq!(
        entries(&log),
        [
            "build",
            "teardown 0",
            "build 1:b",
            "final",
            "build",
            "rebuild 1:b"
        ],
        "the final runs in the same rebuild, after the diff that queued it"
    );

    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    root.semantics();
    root.rebuild(&mut build, &mut state);
    assert_eq!(state.count, 1, "no pass runs it again");
    assert!(!has_pending_result_flush());
}

#[test]
fn a_final_that_mutates_state_is_rediffed_in_the_same_rebuild() {
    let log = Log::default();
    let l = log.clone();
    let mut build = move |s: &mut Fin| -> AnyView<Fin> {
        match s.arm {
            0 => any(leaf::<0>(&s.label, &l).teardown_final("final", |s| s.label = "after".into())),
            _ => any(leaf::<1>(&s.label, &l)),
        }
    };
    let mut root = Root::new();
    let mut state = Fin {
        label: "before".into(),
        ..Fin::default()
    };
    root.rebuild(&mut build, &mut state);
    entries(&log);
    state.arm = 1;
    let flags = root.rebuild(&mut build, &mut state);
    assert!(flags.needs_layout());
    assert_eq!(
        entries(&log),
        ["teardown 0", "build 1:before", "final", "rebuild 1:after"]
    );
    assert!(!has_pending_result_flush());
}

#[test]
fn a_final_that_removes_another_view_runs_that_views_final_once() {
    let log = Log::default();
    let l = log.clone();
    let mut build = move |s: &mut Fin| -> AnyView<Fin> {
        match s.arm {
            0 => any(leaf::<0>("", &l).teardown_final("final 0", |s| s.arm = 2)),
            1 => any(leaf::<1>("", &l).teardown_final("final 1", |s| s.count += 1)),
            _ => any(leaf::<2>("", &l)),
        }
    };
    let mut root = Root::new();
    let mut state = Fin::default();
    root.rebuild(&mut build, &mut state);
    entries(&log);
    state.arm = 1;
    root.rebuild(&mut build, &mut state);
    assert_eq!(state.count, 1);
    assert_eq!(
        entries(&log),
        [
            "teardown 0",
            "build 1:",
            "final 0",
            "teardown 1",
            "build 2:",
            "final 1",
            "rebuild 2:"
        ]
    );
    root.rebuild(&mut build, &mut state);
    assert_eq!(state.count, 1);
}

#[test]
fn a_chain_longer_than_the_pass_cap_finishes_on_the_next_rebuild_and_keeps_the_flush_marked() {
    let log = Log::default();
    let l = log.clone();
    let step = |s: &mut Fin| {
        s.count += 1;
        if s.arm < CHAIN_END {
            s.arm += 1;
        }
    };
    let mut build = move |s: &mut Fin| -> AnyView<Fin> {
        let label = s.arm.to_string();
        match s.arm % 2 {
            0 => any(leaf::<0>(label, &l).teardown_final("final", step)),
            _ => any(leaf::<1>(label, &l).teardown_final("final", step)),
        }
    };
    let mut root = Root::new();
    let mut state = Fin::default();
    root.rebuild(&mut build, &mut state);
    entries(&log);
    state.arm = 1;
    let flags = root.rebuild(&mut build, &mut state);
    assert_eq!(
        (state.count, state.arm),
        (4, 5),
        "three passes past the first diff"
    );
    assert!(flags.needs_paint());
    assert!(has_pending_result_flush(), "the owed pass stays marked");
    assert!(root.deferred_frame, "and a frame is requested");
    let first = entries(&log);
    let last_built = first.iter().rev().find(|e| e.starts_with("build"));
    assert_eq!(last_built.map(String::as_str), Some("build 0:4"));

    root.rebuild(&mut build, &mut state);
    assert_eq!((state.count, state.arm), (6, CHAIN_END));
    assert!(!has_pending_result_flush());
    let second = entries(&log);
    assert_eq!(second.last().map(String::as_str), Some("rebuild 0:6"));
    let teardowns = first
        .iter()
        .chain(&second)
        .filter(|e| e.starts_with("teardown"))
        .count();
    assert_eq!(teardowns, 6, "each final ran exactly once");
}

#[test]
fn a_rebuild_with_no_finals_runs_build_once() {
    let log = Log::default();
    let l = log.clone();
    let mut build = move |s: &mut Fin| -> AnyView<Fin> {
        note(&l, "build");
        match s.arm {
            0 => any(leaf::<0>(&s.label, &l)),
            _ => any(leaf::<1>(&s.label, &l)),
        }
    };
    let mut root = Root::new();
    let mut state = Fin::default();
    for arm in [0, 1, 1] {
        state.arm = arm;
        state.label = format!("{arm}");
        root.rebuild(&mut build, &mut state);
    }
    let builds = entries(&log).iter().filter(|e| *e == "build").count();
    assert_eq!(builds, 3);
    assert!(!has_pending_result_flush());
}

#[test]
fn a_redraw_only_final_requests_a_frame() {
    let log = Log::default();
    let l = log.clone();
    let mut build = move |s: &mut Fin| -> AnyView<Fin> {
        match s.arm {
            0 => any(leaf::<0>("", &l).on_teardown(|ctx| {
                ctx.defer_final::<Fin>(|e| e.request_redraw());
            })),
            _ => any(leaf::<1>("", &l)),
        }
    };
    let mut root = Root::new();
    let mut state = Fin::default();
    root.rebuild(&mut build, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert!(!root.deferred_frame);
    state.arm = 1;
    let flags = root.rebuild(&mut build, &mut state);
    assert!(flags.needs_paint());
    assert!(root.deferred_frame, "needs_redraw is read, not lost");
    root.layout(Size::new(100.0, 100.0));
    let outcome = root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert!(outcome.needs_frame);
}

#[test]
fn cursor_and_clipboard_requests_from_a_final_have_no_effect() {
    let log = Log::default();
    let l = log.clone();
    let mut build = move |s: &mut Fin| -> AnyView<Fin> {
        match s.arm {
            0 => any(leaf::<0>("", &l).on_teardown(|ctx| {
                ctx.defer_final::<Fin>(|e| {
                    e.set_cursor(CursorIcon::Pointer);
                    e.write_clipboard("leak".into());
                    e.request_paste();
                    e.state_mut::<Fin>().count += 1;
                });
            })),
            _ => any(leaf::<1>("", &l)),
        }
    };
    let mut root = Root::new();
    let mut state = Fin::default();
    root.rebuild(&mut build, &mut state);
    state.arm = 1;
    root.rebuild(&mut build, &mut state);
    assert_eq!(state.count, 1, "state_mut has effect");
    crate::thread_state::with(|t| {
        assert_eq!(t.cursor_request.take(), None);
        assert_eq!(t.clipboard_write.take(), None);
        assert!(!t.paste_request.take());
    });
    root.layout(Size::new(100.0, 100.0));
    root.event(&mut state, &pointer(PointerPhase::Move, 5.0, 5.0));
    assert_eq!(root.cursor(), CursorIcon::Default);
    assert_eq!(root.take_clipboard_write(), None);
    assert!(!root.take_paste_request());
}

#[test]
fn an_any_view_type_swap_delivers_the_old_views_final() {
    let log = Log::default();
    let prev = any::<Fin, _>(leaf::<0>("a", &log).teardown_final("final", |s| s.count += 1));
    let next = any::<Fin, _>(leaf::<1>("b", &log));
    let mut next_id = 0u64;
    let mut ctx = BuildCtx::new(&mut next_id);
    let mut element = prev.build(&mut ctx);
    let flags = next.rebuild(&prev, &mut element, &mut ctx);
    assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
    let finals = ctx.take_finals();
    assert_eq!(finals.len(), 1);
    let mut state = Fin::default();
    assert_eq!(finals.run(&mut state).ran, 1);
    assert_eq!(state.count, 1);
    assert_eq!(
        entries(&log),
        ["build 0:a", "teardown 0", "build 1:b", "final"]
    );
}
