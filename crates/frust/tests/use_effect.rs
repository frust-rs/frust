//! `use_effect`: a component registers, in `init`, an effect that runs with its own state after a
//! build whenever its deps value changes. Driven through the facade with `Tester`, whose `pump`
//! rebuilds and runs the housekeeping flush the effects drain in.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use frust::testing::{Tester, TesterOptions};
use frust::{
    AnyView, Component, Get, GetUntracked, RwSignal, Set, View, any, column, component, either,
    overlay_portal, text, use_effect,
};
use kurbo::Size;

const SIZE: Size = Size::new(300.0, 300.0);
const FRAME: Duration = Duration::from_millis(16);

/// What the components report: an ordered event log, an in-build flag, and a weak handle on a
/// token only the effect closure holds.
#[derive(Clone, Default)]
struct Probes {
    log: Rc<RefCell<Vec<String>>>,
    in_build: Rc<Cell<bool>>,
    token: Rc<RefCell<Weak<()>>>,
}

impl Probes {
    fn push(&self, entry: impl Into<String>) {
        self.log.borrow_mut().push(entry.into());
    }

    fn effects(&self) -> Vec<String> {
        self.log
            .borrow()
            .iter()
            .filter(|entry| entry.starts_with("effect"))
            .cloned()
            .collect()
    }

    fn last(&self, n: usize) -> Vec<String> {
        let log = self.log.borrow();
        log[log.len().saturating_sub(n)..].to_vec()
    }
}

/// Root state: whether the probe is mounted.
struct Host {
    shown: bool,
}

/// One effect on `map(sig)`, recording each value into its state and the log.
struct Probe {
    sig: RwSignal<i32>,
    map: fn(i32) -> i32,
    probes: Probes,
}

#[derive(Default)]
struct ProbeState {
    seen: Vec<i32>,
    label: String,
}

impl Component for Probe {
    type State = ProbeState;

    fn init(&self) -> ProbeState {
        let (sig, map, probes) = (self.sig, self.map, self.probes.clone());
        let token = Rc::new(());
        *self.probes.token.borrow_mut() = Rc::downgrade(&token);
        use_effect(
            move || map(sig.get()),
            move |state: &mut ProbeState, value: &i32| {
                let _alive = &token;
                assert!(!probes.in_build.get(), "an effect ran inside build");
                probes.push(format!("effect {value}"));
                state.seen.push(*value);
                state.label = format!("seen {value}");
            },
        );
        ProbeState::default()
    }

    fn build(&self, state: &mut ProbeState) -> impl View<ProbeState> {
        self.probes.in_build.set(true);
        self.probes.push("build");
        let view = text(state.label.clone());
        self.probes.in_build.set(false);
        view
    }
}

/// Mount `Probe` under a host that can remove it, over a signal starting at `initial`.
fn mount(
    initial: i32,
    map: fn(i32) -> i32,
) -> (Tester<Host, AnyView<Host>>, RwSignal<i32>, Probes) {
    let probes = Probes::default();
    let mut sig = None;
    let tester = Tester::new_with(SIZE, &TesterOptions::default(), || {
        let signal = RwSignal::new(initial);
        sig = Some(signal);
        let probes = probes.clone();
        let build = move |host: &mut Host| -> AnyView<Host> {
            let probes = probes.clone();
            any(either(
                host.shown,
                move || {
                    component(Probe {
                        sig: signal,
                        map,
                        probes,
                    })
                },
                || text("gone"),
            ))
        };
        (Host { shown: true }, build)
    });
    (tester, sig.expect("setup ran"), probes)
}

fn identity(value: i32) -> i32 {
    value
}

#[test]
fn a_runs_once_after_the_first_build_with_the_initial_value() {
    let (_tester, _sig, probes) = mount(5, identity);
    assert_eq!(probes.effects(), ["effect 5"]);
    let log = probes.log.borrow();
    assert_eq!(log.first().map(String::as_str), Some("build"), "{log:?}");
}

#[test]
fn b_a_write_runs_it_once_and_two_writes_coalesce_to_the_latest() {
    let (mut tester, sig, probes) = mount(5, identity);
    let generation = frust_core::repaint_generation();
    sig.set(7);
    assert!(
        frust_core::has_pending_result_flush(),
        "a UI-thread write owes the frame gate a flush pass"
    );
    assert!(
        frust_core::repaint_generation() > generation,
        "and asks for a frame"
    );
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 5", "effect 7"]);

    sig.set(8);
    sig.set(9);
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 5", "effect 7", "effect 9"]);

    tester.pump(FRAME);
    assert_eq!(probes.effects().len(), 3, "a quiet pump runs nothing");
}

#[test]
fn c_a_write_that_leaves_the_deps_value_equal_runs_nothing() {
    let (mut tester, sig, probes) = mount(5, |value| value / 10);
    assert_eq!(probes.effects(), ["effect 0"]);
    sig.set(7);
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 0"]);
    sig.set(13);
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 0", "effect 1"]);
}

#[test]
fn d_it_never_runs_inside_build_and_a_rebuild_follows_it() {
    let (mut tester, sig, probes) = mount(1, identity);
    assert_eq!(probes.last(2), ["effect 1", "build"]);
    sig.set(2);
    tester.pump(FRAME);
    assert_eq!(probes.last(2), ["effect 2", "build"]);
}

#[test]
fn e_the_state_it_mutates_shows_after_the_same_pump() {
    let (mut tester, sig, _probes) = mount(3, identity);
    assert!(
        tester.texts().contains(&"seen 3".to_owned()),
        "{:?}",
        tester.texts()
    );
    sig.set(4);
    tester.pump(FRAME);
    assert!(
        tester.texts().contains(&"seen 4".to_owned()),
        "{:?}",
        tester.texts()
    );
}

/// An effect that writes the signal its deps read: `Clamp` settles in one extra run, `Walk`
/// keeps stepping until it reaches `WALK_END`.
struct SelfWriter {
    sig: RwSignal<i32>,
    runs: Rc<Cell<u32>>,
    step: fn(RwSignal<i32>, i32),
}

const WALK_END: i32 = 7;

impl Component for SelfWriter {
    type State = ();

    fn init(&self) {
        let (sig, runs, step) = (self.sig, Rc::clone(&self.runs), self.step);
        use_effect(
            move || sig.get(),
            move |_: &mut (), value: &i32| {
                runs.set(runs.get() + 1);
                step(sig, *value);
            },
        );
    }

    fn build(&self, _state: &mut ()) -> impl View<()> {
        text(String::new())
    }
}

/// What [`mount_self_writer`] hands back: the tester, the signal and the run counter.
type MountedSelfWriter = (Tester<(), AnyView<()>>, RwSignal<i32>, Rc<Cell<u32>>);

fn mount_self_writer(initial: i32, step: fn(RwSignal<i32>, i32)) -> MountedSelfWriter {
    let runs = Rc::new(Cell::new(0));
    let mut sig = None;
    let tester = Tester::new_with(SIZE, &TesterOptions::default(), || {
        let signal = RwSignal::new(initial);
        sig = Some(signal);
        let runs = Rc::clone(&runs);
        let build = move |_: &mut ()| -> AnyView<()> {
            any(component(SelfWriter {
                sig: signal,
                runs: Rc::clone(&runs),
                step,
            }))
        };
        ((), build)
    });
    (tester, sig.expect("setup ran"), runs)
}

#[test]
fn f_an_effect_writing_its_own_deps_settles_and_is_capped_per_frame() {
    let (mut tester, sig, runs) = mount_self_writer(0, |sig, value| {
        if value > 10 {
            sig.set(10);
        }
    });
    assert_eq!(runs.get(), 1);
    sig.set(15);
    tester.pump(FRAME);
    assert_eq!(sig.get_untracked(), 10);
    assert_eq!(runs.get(), 3, "15 then the clamped 10, both in one pump");
    tester.pump_and_settle();
    assert_eq!(runs.get(), 3, "settled: the value stopped changing");

    let (mut tester, sig, runs) = mount_self_writer(0, |sig, value| {
        if value < WALK_END {
            sig.set(value + 1);
        }
    });
    let mut before = runs.get();
    assert!(before <= 3, "the first frame is capped: {before} runs");
    for _ in 0..10 {
        tester.pump(FRAME);
        assert!(
            runs.get() - before <= 3,
            "one pump ran {} effects",
            runs.get() - before
        );
        before = runs.get();
    }
    assert_eq!(sig.get_untracked(), WALK_END);
    assert_eq!(
        runs.get(),
        WALK_END as u32 + 1,
        "one run per value 0..=WALK_END"
    );
}

#[test]
fn g_after_removal_a_write_runs_nothing_and_the_effect_is_dropped() {
    let (mut tester, sig, probes) = mount(1, identity);
    assert!(
        probes.token.borrow().upgrade().is_some(),
        "the effect is live"
    );
    tester.state_mut().shown = false;
    tester.pump(FRAME);
    assert!(tester.texts().contains(&"gone".to_owned()));
    assert!(
        probes.token.borrow().upgrade().is_none(),
        "the effect closure (and its subscription) dropped with the component"
    );
    let effects = probes.effects();
    sig.set(2);
    tester.pump(FRAME);
    assert_eq!(probes.effects(), effects);
}

/// Two effects in one component, plus a nested component with its own effect on the same signal.
struct Outer {
    a: RwSignal<i32>,
    b: RwSignal<i32>,
}

#[derive(Default)]
struct OuterState {
    a_seen: i32,
    b_seen: i32,
}

struct Inner {
    a: RwSignal<i32>,
}

#[derive(Default)]
struct InnerState {
    a_seen: i32,
}

impl Component for Outer {
    type State = OuterState;

    fn init(&self) -> OuterState {
        let (a, b) = (self.a, self.b);
        use_effect(
            move || a.get(),
            |state: &mut OuterState, value: &i32| state.a_seen = *value,
        );
        use_effect(
            move || b.get(),
            |state: &mut OuterState, value: &i32| state.b_seen = *value,
        );
        OuterState::default()
    }

    fn build(&self, state: &mut OuterState) -> impl View<OuterState> {
        column()
            .child(text(format!("outer a {}", state.a_seen)))
            .child(text(format!("outer b {}", state.b_seen)))
            .child(component(Inner { a: self.a }))
    }
}

impl Component for Inner {
    type State = InnerState;

    fn init(&self) -> InnerState {
        let a = self.a;
        use_effect(
            move || a.get() * 100,
            |state: &mut InnerState, value: &i32| state.a_seen = *value,
        );
        InnerState::default()
    }

    fn build(&self, state: &mut InnerState) -> impl View<InnerState> {
        text(format!("inner a {}", state.a_seen))
    }
}

#[test]
fn h_two_effects_and_nested_components_each_see_their_own_state() {
    let mut signals = None;
    let mut tester = Tester::new_with(SIZE, &TesterOptions::default(), || {
        let (a, b) = (RwSignal::new(1), RwSignal::new(2));
        signals = Some((a, b));
        ((), move |_: &mut ()| component(Outer { a, b }))
    });
    let (a, b) = signals.expect("setup ran");
    let has = |tester: &Tester<(), _>, label: &str| tester.texts().contains(&label.to_owned());
    assert!(has(&tester, "outer a 1"), "{:?}", tester.texts());
    assert!(has(&tester, "outer b 2"), "{:?}", tester.texts());
    assert!(has(&tester, "inner a 100"), "{:?}", tester.texts());

    a.set(3);
    tester.pump(FRAME);
    assert!(has(&tester, "outer a 3"), "{:?}", tester.texts());
    assert!(has(&tester, "outer b 2"), "{:?}", tester.texts());
    assert!(has(&tester, "inner a 300"), "{:?}", tester.texts());

    b.set(4);
    tester.pump(FRAME);
    assert!(has(&tester, "outer b 4"), "{:?}", tester.texts());
    assert!(has(&tester, "inner a 300"), "{:?}", tester.texts());
}

/// Deps whose signal set depends on `switch`.
struct Switcher {
    switch: RwSignal<bool>,
    a: RwSignal<i32>,
    b: RwSignal<i32>,
    probes: Probes,
}

impl Component for Switcher {
    type State = ();

    fn init(&self) {
        let (switch, a, b, probes) = (self.switch, self.a, self.b, self.probes.clone());
        use_effect(
            move || if switch.get() { b.get() } else { a.get() },
            move |_: &mut (), value: &i32| probes.push(format!("effect {value}")),
        );
    }

    fn build(&self, _state: &mut ()) -> impl View<()> {
        text(String::new())
    }
}

#[test]
fn i_deps_that_change_their_signal_set_resubscribe() {
    let probes = Probes::default();
    let mut signals = None;
    let mut tester = Tester::new_with(SIZE, &TesterOptions::default(), || {
        let (switch, a, b) = (RwSignal::new(false), RwSignal::new(1), RwSignal::new(100));
        signals = Some((switch, a, b));
        let probes = probes.clone();
        let build = move |_: &mut ()| {
            component(Switcher {
                switch,
                a,
                b,
                probes: probes.clone(),
            })
        };
        ((), build)
    });
    let (switch, a, b) = signals.expect("setup ran");
    assert_eq!(probes.effects(), ["effect 1"]);

    switch.set(true);
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 1", "effect 100"]);

    b.set(200);
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 1", "effect 100", "effect 200"]);

    a.set(2);
    tester.pump(FRAME);
    assert_eq!(probes.effects().len(), 3, "a is no longer a dependency");
}

#[test]
fn a_write_from_another_thread_runs_on_the_next_frame() {
    let (mut tester, sig, probes) = mount(1, identity);
    std::thread::spawn(move || sig.set(42))
        .join()
        .expect("writer thread panicked");
    assert!(
        frust_core::has_pending_result_flush(),
        "the writer thread owes the UI thread's frame gate a flush pass"
    );
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 1", "effect 42"]);
}

/// Mount a probe of its own on another thread and pump it, the way a test running beside this
/// one does: its frames read that thread's flush and must leave this thread's alone.
fn pump_a_tester_on_another_thread() {
    std::thread::spawn(|| {
        let (mut tester, sig, probes) = mount(100, identity);
        tester.pump(FRAME);
        sig.set(101);
        tester.pump(FRAME);
        tester.pump(FRAME);
        assert_eq!(probes.effects(), ["effect 100", "effect 101"]);
    })
    .join()
    .expect("the other tester's thread panicked");
}

#[test]
fn another_threads_frames_never_take_this_threads_owed_pass() {
    let (mut tester, sig, probes) = mount(1, identity);

    // A write on this thread, then another thread's tester runs frames before ours.
    sig.set(7);
    pump_a_tester_on_another_thread();
    assert!(
        frust_core::has_pending_result_flush(),
        "our own write still owes our frame its pass"
    );
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 1", "effect 7"]);

    // The same with the write made from a third thread.
    std::thread::spawn(move || sig.set(42))
        .join()
        .expect("writer thread panicked");
    pump_a_tester_on_another_thread();
    assert!(
        frust_core::has_pending_result_flush(),
        "a mark that names this thread waits for this thread"
    );
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 1", "effect 7", "effect 42"]);
}

#[test]
fn a_call_outside_a_hosted_components_init_registers_nothing() {
    let ran = Rc::new(Cell::new(false));
    let probe = Rc::clone(&ran);
    let mut tester = Tester::new_with(SIZE, &TesterOptions::default(), move || {
        let sig = RwSignal::new(0);
        use_effect(
            move || sig.get(),
            move |_: &mut (), _: &i32| probe.set(true),
        );
        ((), |_: &mut ()| text("root"))
    });
    tester.pump(FRAME);
    assert!(!ran.get());
}

#[test]
fn j_an_effect_in_overlay_content_runs_and_then_owes_nothing() {
    let probes = Probes::default();
    let mut sig = None;
    let mut tester = Tester::new_with(SIZE, &TesterOptions::default(), || {
        let signal = RwSignal::new(1);
        sig = Some(signal);
        let probes = probes.clone();
        let build = move |_: &mut ()| -> AnyView<()> {
            any(
                overlay_portal(text("anchor")).overlay(Some(component(Probe {
                    sig: signal,
                    map: identity,
                    probes: probes.clone(),
                }))),
            )
        };
        ((), build)
    });
    let sig = sig.expect("setup ran");
    assert_eq!(probes.effects(), ["effect 1"], "runs once after mount");

    sig.set(2);
    tester.pump(FRAME);
    assert_eq!(probes.effects(), ["effect 1", "effect 2"]);

    let quiet = tester.pump(FRAME);
    assert_eq!(probes.effects().len(), 2, "a quiet pump runs nothing");
    assert!(
        !frust_core::has_pending_result_flush(),
        "no flush is left owed for the floated component"
    );
    assert!(!quiet.needs_frame, "and no frame is owed");
}

/// An effect over a signal no build reads, counting its runs.
struct Unread {
    sig: RwSignal<i32>,
    runs: Rc<Cell<u32>>,
}

impl Component for Unread {
    type State = ();

    fn init(&self) {
        let (sig, runs) = (self.sig, Rc::clone(&self.runs));
        use_effect(
            move || sig.get(),
            move |_: &mut (), _: &i32| runs.set(runs.get() + 1),
        );
    }

    fn build(&self, _state: &mut ()) -> impl View<()> {
        text("static")
    }
}

#[test]
fn k_an_off_thread_write_to_an_effect_only_dep_owes_the_frame_gate_a_flush() {
    let runs = Rc::new(Cell::new(0));
    let mut sig = None;
    let mut tester = Tester::new_with(SIZE, &TesterOptions::default(), || {
        let signal = RwSignal::new(0);
        sig = Some(signal);
        let runs = Rc::clone(&runs);
        let build = move |_: &mut ()| {
            component(Unread {
                sig: signal,
                runs: Rc::clone(&runs),
            })
        };
        ((), build)
    });
    let sig = sig.expect("setup ran");
    assert_eq!(runs.get(), 1);
    assert!(!tester.pump(FRAME).needs_frame, "settled before the write");

    std::thread::spawn(move || sig.set(5))
        .join()
        .expect("writer thread panicked");
    assert!(
        frust_core::has_pending_result_flush(),
        "what the mobile frame gate reads is raised with nothing else changed"
    );
    tester.pump(FRAME);
    assert_eq!(runs.get(), 2, "one pump runs the effect once");
    tester.pump(FRAME);
    assert_eq!(runs.get(), 2, "and exactly once");
}

/// Registers an effect over another state type than its own.
struct Mismatched {
    ran: Rc<Cell<bool>>,
}

impl Component for Mismatched {
    type State = ProbeState;

    fn init(&self) -> ProbeState {
        let ran = Rc::clone(&self.ran);
        let sig = RwSignal::new(0);
        use_effect(
            move || sig.get(),
            move |_: &mut String, _: &i32| ran.set(true),
        );
        ProbeState::default()
    }

    fn build(&self, _state: &mut ProbeState) -> impl View<ProbeState> {
        text("mismatched")
    }
}

#[test]
fn an_effect_for_another_state_type_is_dropped_without_a_panic() {
    let ran = Rc::new(Cell::new(false));
    let probe = Rc::clone(&ran);
    let mut tester = Tester::new_with(SIZE, &TesterOptions::default(), move || {
        let build = move |_: &mut ()| {
            component(Mismatched {
                ran: Rc::clone(&probe),
            })
        };
        ((), build)
    });
    tester.pump(FRAME);
    assert!(tester.texts().contains(&"mismatched".to_owned()));
    assert!(!ran.get(), "the mismatched effect was dropped, never run");
}
