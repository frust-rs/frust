//! Semantics id stability and accessibility action routing tests for RenderRoot.

use super::*;
use accesskit::{Action, NodeId, Role};

// Fixtures: an accessibility-visible button (`Role::Button`), a checkbox variant
// (`Role::CheckBox`), and a labelled leaf proving id stability across pod relocation.

/// A fire-on-up-inside button that also contributes a semantics node — the
/// end-to-end target for `perform_accessibility_action(Click)`.
struct A11yButtonWidget;

impl crate::widget::Widget for A11yButtonWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(40.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event {
            match p.phase {
                PointerPhase::Down => {
                    ctx.capture_pointer();
                    return EventResult::Handled;
                }
                PointerPhase::Up => {
                    let size = ctx.size();
                    let inside = p.position.x >= 0.0
                        && p.position.y >= 0.0
                        && p.position.x <= size.width
                        && p.position.y <= size.height;
                    if inside {
                        ctx.state_mut::<ClickState>().clicks += 1;
                        ctx.request_redraw();
                    }
                    return EventResult::Handled;
                }
                _ => {}
            }
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_node(Role::Button, |n| n.set_label("Go"));
    }
}

struct A11yButtonView;

impl View<ClickState> for A11yButtonView {
    type Element = A11yButtonWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> A11yButtonWidget {
        A11yButtonWidget
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _el: &mut A11yButtonWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn a11y_button_logic(_state: &mut ClickState) -> A11yButtonView {
    A11yButtonView
}

fn button_node_id(update: &SemanticsUpdate, role: Role) -> NodeId {
    update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == role)
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("a {role:?} node is present"))
}

#[test]
fn semantics_ids_are_stable_across_frames() {
    let mut root: RenderRoot<ClickState, A11yButtonView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut a11y_button_logic, &mut state);
    root.layout(Size::new(200.0, 200.0));

    let first = button_node_id(&root.semantics(), Role::Button);
    // Re-run rebuild+layout+semantics several times: the button keeps its id.
    for _ in 0..3 {
        root.rebuild(&mut a11y_button_logic, &mut state);
        root.layout(Size::new(200.0, 200.0));
        assert_eq!(
            button_node_id(&root.semantics(), Role::Button),
            first,
            "the same widget must keep its NodeId across frames"
        );
    }
    // The window root is the reserved constant id.
    assert_eq!(root.semantics().root, ROOT_NODE_ID);
}

#[test]
fn semantics_ids_survive_a_pod_relocation() {
    // A keyed reorder relocates the whole `ChildPod` (keeping its cached id); swap two
    // pods in place and assert each labelled node keeps its id.
    struct LabeledLeaf {
        label: &'static str,
    }
    impl crate::widget::Widget for LabeledLeaf {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(10.0, 10.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let label = self.label;
            ctx.push_node(Role::Label, |n| n.set_label(label));
        }
    }

    let mut pods = vec![
        crate::widget::ChildPod::new(Box::new(LabeledLeaf { label: "A" })),
        crate::widget::ChildPod::new(Box::new(LabeledLeaf { label: "B" })),
    ];

    // Collect label -> id for a pod order, driving the pods directly (`SemanticsCtx`
    // is crate-private) through the allocation path `RenderRoot::semantics` uses.
    let collect = |pods: &[crate::widget::ChildPod]| {
        let mut ctx = SemanticsCtx::new(Size::new(100.0, 100.0), 2);
        for pod in pods {
            pod.semantics_child(&mut ctx);
        }
        let update = ctx.finish(ROOT_NODE_ID);
        update
            .nodes
            .iter()
            .filter(|(id, _)| *id != ROOT_NODE_ID)
            .map(|(id, n)| (n.label().unwrap().to_string(), *id))
            .collect::<Vec<_>>()
    };

    let before = collect(&pods);
    // Relocate: swap the pods (the pods themselves, with their cached ids,
    // move — mirroring the keyed reconciler's `take`-and-reorder).
    pods.swap(0, 1);
    let after = collect(&pods);

    for (label, id) in &before {
        let relocated = after.iter().find(|(l, _)| l == label).unwrap().1;
        assert_eq!(
            *id, relocated,
            "widget {label:?} must keep its NodeId across the reorder"
        );
    }
    // And the reorder actually changed positions (A now second).
    assert_eq!(after[0].0, "B");
    assert_eq!(after[1].0, "A");
}

#[test]
fn semantics_full_update_assembles_window_and_child() {
    let mut root: RenderRoot<ClickState, A11yButtonView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut a11y_button_logic, &mut state);
    root.layout(Size::new(200.0, 200.0));

    let update = root.semantics();
    // Window root + the button.
    assert_eq!(update.nodes.len(), 2);
    assert_eq!(update.root, ROOT_NODE_ID);
    let root_node = update
        .nodes
        .iter()
        .find(|(id, _)| *id == update.root)
        .unwrap();
    assert_eq!(root_node.1.role(), Role::Window);
    let button = button_node_id(&update, Role::Button);
    assert_eq!(
        root_node.1.children(),
        &[button],
        "the button attaches under the window root"
    );
    // Nothing focused → the adapter-facing focus id defaults to the root.
    assert!(update.focus.is_none());
    assert_eq!(update.focus_id(), ROOT_NODE_ID);
}

#[test]
fn perform_click_action_activates_a_button() {
    let mut root: RenderRoot<ClickState, A11yButtonView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut a11y_button_logic, &mut state);
    root.layout(Size::new(200.0, 200.0));

    let button = button_node_id(&root.semantics(), Role::Button);
    let outcome = root.perform_accessibility_action(&mut state, button, Action::Click);
    assert!(outcome.handled, "the synthesized Down+Up was handled");
    assert!(outcome.needs_redraw);
    assert_eq!(state.clicks, 1, "Click synthesized a real up-inside tap");

    // An unknown node id is a benign no-op.
    let outcome = root.perform_accessibility_action(&mut state, NodeId(999_999), Action::Click);
    assert_eq!(outcome, EventOutcome::default());
    assert_eq!(state.clicks, 1);

    // An unmodelled action is ignored.
    let outcome = root.perform_accessibility_action(&mut state, button, Action::ScrollDown);
    assert_eq!(outcome, EventOutcome::default());
    assert_eq!(state.clicks, 1);
}

#[test]
fn perform_click_action_toggles_a_checkbox() {
    // A checkbox-shaped widget reached through the same synthetic-pointer path:
    // Click drives any fire-on-up-inside control.
    struct CheckboxWidget;
    impl crate::widget::Widget for CheckboxWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(24.0, 24.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let InputEvent::Pointer(p) = event {
                match p.phase {
                    PointerPhase::Down => {
                        ctx.capture_pointer();
                        return EventResult::Handled;
                    }
                    PointerPhase::Up => {
                        let size = ctx.size();
                        if p.position.x >= 0.0
                            && p.position.y >= 0.0
                            && p.position.x <= size.width
                            && p.position.y <= size.height
                        {
                            ctx.state_mut::<ClickState>().clicks += 1;
                        }
                        return EventResult::Handled;
                    }
                    _ => {}
                }
            }
            EventResult::Ignored
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            ctx.push_node(Role::CheckBox, |n| n.set_label("Agree"));
        }
    }
    struct CheckboxView;
    impl View<ClickState> for CheckboxView {
        type Element = CheckboxWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> CheckboxWidget {
            CheckboxWidget
        }
        fn rebuild(
            &self,
            _p: &Self,
            _e: &mut CheckboxWidget,
            _c: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    let mut root: RenderRoot<ClickState, CheckboxView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut |_| CheckboxView, &mut state);
    root.layout(Size::new(200.0, 200.0));

    let cb = button_node_id(&root.semantics(), Role::CheckBox);
    root.perform_accessibility_action(&mut state, cb, Action::Click);
    assert_eq!(state.clicks, 1, "Click toggled the checkbox once");
}

#[test]
fn perform_focus_action_claims_focus_and_clears_capture() {
    // Two focus-claiming buttons: a11y `Focus` on B must claim focus AND release the
    // capture the synthesized `Down` opened, or B swallows later events and A never gets a tap.

    #[derive(Default)]
    struct FocusState {
        a_press: u32,
        b_press: u32,
        b_move: u32,
    }

    #[derive(Clone, Copy)]
    enum Btn {
        A,
        B,
    }

    /// A button that opts into both recorded paths (capture + focus) on
    /// `Down` and fires its press only on `Up`-inside — never on `Cancel`.
    struct FocusButton {
        id: Btn,
    }
    impl crate::widget::Widget for FocusButton {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(40.0, 20.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let InputEvent::Pointer(p) = event else {
                return EventResult::Ignored;
            };
            match p.phase {
                PointerPhase::Down => {
                    ctx.capture_pointer();
                    ctx.request_focus();
                    EventResult::Handled
                }
                PointerPhase::Move => {
                    if let Btn::B = self.id {
                        ctx.state_mut::<FocusState>().b_move += 1;
                    }
                    EventResult::Handled
                }
                PointerPhase::Up => {
                    let size = ctx.size();
                    let inside = p.position.x >= 0.0
                        && p.position.y >= 0.0
                        && p.position.x <= size.width
                        && p.position.y <= size.height;
                    if inside {
                        match self.id {
                            Btn::A => ctx.state_mut::<FocusState>().a_press += 1,
                            Btn::B => ctx.state_mut::<FocusState>().b_press += 1,
                        }
                    }
                    EventResult::Handled
                }
                // A `Cancel` clears without firing on_press and never touches
                // state — the contract the Focus action's trailing Cancel rides.
                PointerPhase::Cancel => EventResult::Handled,
            }
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let label = match self.id {
                Btn::A => "A",
                Btn::B => "B",
            };
            ctx.push_node(Role::Button, |n| n.set_label(label));
        }
    }

    /// A minimal two-child container mirroring `frust-widgets`'
    /// `route_event`: a captured gesture goes straight to the active child
    /// (auto-released on `Up`/`Cancel`), otherwise the event is hit-tested to
    /// the child under it.
    struct TwoButtons {
        a: crate::widget::ChildPod,
        b: crate::widget::ChildPod,
    }
    impl crate::widget::Widget for TwoButtons {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            self.a.layout_child(ctx, bc);
            self.a.set_origin(Point::new(0.0, 0.0));
            self.b.layout_child(ctx, bc);
            self.b.set_origin(Point::new(0.0, 30.0));
            bc.max()
        }
        fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
            self.a.paint_child(ctx, scene);
            self.b.paint_child(ctx, scene);
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let releases = matches!(
                event,
                InputEvent::Pointer(p)
                    if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel)
            );
            // Capture fast-path: a recorded active child receives every event
            // until it releases on Up/Cancel, bypassing the hit test entirely.
            if self.a.is_active() {
                let r = self.a.event_child(ctx, event);
                if releases {
                    self.a.set_active(false);
                }
                return r;
            }
            if self.b.is_active() {
                let r = self.b.event_child(ctx, event);
                if releases {
                    self.b.set_active(false);
                }
                return r;
            }
            // Fresh event: route to the child under the point.
            let pos = event.position();
            if self.a.contains(pos) {
                return self.a.event_child(ctx, event);
            }
            if self.b.contains(pos) {
                return self.b.event_child(ctx, event);
            }
            EventResult::Ignored
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.a.semantics_child(ctx);
            self.b.semantics_child(ctx);
        }
    }

    struct TwoButtonsView;
    impl View<FocusState> for TwoButtonsView {
        type Element = TwoButtons;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> TwoButtons {
            TwoButtons {
                a: crate::widget::ChildPod::new(Box::new(FocusButton { id: Btn::A })),
                b: crate::widget::ChildPod::new(Box::new(FocusButton { id: Btn::B })),
            }
        }
        fn rebuild(&self, _p: &Self, _e: &mut TwoButtons, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    let mut root: RenderRoot<FocusState, TwoButtonsView> = RenderRoot::new();
    let mut state = FocusState::default();
    root.rebuild(&mut |_| TwoButtonsView, &mut state);
    root.layout(Size::new(200.0, 200.0));

    // B's semantics node (label "B") is the a11y Focus target.
    let b_id = root
        .semantics()
        .nodes
        .iter()
        .find(|(_, n)| n.label().is_some_and(|l| l == "B"))
        .map(|(id, _)| *id)
        .expect("button B contributes a semantics node");

    // A11y `Focus` on B: claims the focus session, fires no on_press, and —
    // crucially — leaves nothing captured (the Down+Cancel shape).
    root.perform_accessibility_action(&mut state, b_id, Action::Focus);
    assert!(root.is_focus_active(), "Focus opened the focus session");
    assert!(
        !root.is_pointer_captured(),
        "the trailing Cancel released the capture the Focus Down opened"
    );
    assert_eq!(
        state.b_press, 0,
        "Focus (Down+Cancel) must not fire B's on_press"
    );

    // B is not stuck-captured: a `Move` outside both buttons is ignored. Were
    // B still captured, the capture fast-path would route this to B regardless
    // of position (b_move would tick).
    let outside = InputEvent::Pointer(PointerEvent {
        phase: PointerPhase::Move,
        position: Point::new(100.0, 100.0),
        button: PointerButton::Primary,
    });
    root.event(&mut state, &outside);
    assert_eq!(state.b_move, 0, "no leaked capture: B saw no stray Move");

    // A real Down+Up on A activates A exactly once and never reaches B.
    let at_a = |phase| {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(20.0, 10.0),
            button: PointerButton::Primary,
        })
    };
    root.event(&mut state, &at_a(PointerPhase::Down));
    root.event(&mut state, &at_a(PointerPhase::Up));
    assert_eq!(state.a_press, 1, "A fired once from its own tap");
    assert_eq!(
        state.b_press, 0,
        "B never fired — its capture never leaked onto A's tap"
    );
}

#[test]
fn semantics_if_changed_gates_on_generation() {
    let mut root: RenderRoot<ClickState, A11yButtonView> = RenderRoot::new();
    let mut state = ClickState::default();
    // First build bumps the generation from 0.
    root.rebuild(&mut a11y_button_logic, &mut state);
    root.layout(Size::new(200.0, 200.0));

    let generation = root.semantics_generation();
    assert!(generation > 0);
    // A shell that already pushed `generation` sees no change.
    assert!(root.semantics_if_changed(generation).is_none());
    // A stale generation triggers a fresh pull.
    assert!(root.semantics_if_changed(generation - 1).is_some());

    // A theme swap marks the tree semantics-dirty.
    root.set_theme(Box::new(0u32));
    assert!(root.semantics_generation() > generation);
    assert!(root.semantics_if_changed(generation).is_some());
}

// Focus query: `RenderRoot::focus_info` and the `SemanticsCtx::has_focus` read.

/// A focusable leaf publishing a `Button` node that reports focus the way the baseline
/// controls do; Escape releases focus and a primary press claims it.
struct FocusLeaf {
    label: &'static str,
}

impl crate::widget::Widget for FocusLeaf {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(40.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Key(key) if key.key == Key::Named(NamedKey::Escape) => {
                ctx.release_focus();
                EventResult::Handled
            }
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let id = ctx.push_node(Role::Button, |n| n.set_label(self.label));
        if ctx.has_focus() {
            ctx.set_focused(id);
        }
    }
    fn is_focusable(&self) -> bool {
        true
    }
}

/// Two `FocusLeaf`s stacked vertically (20 px each) under a routing container.
struct FocusStack {
    children: Vec<crate::widget::ChildPod>,
}

impl crate::widget::Widget for FocusStack {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let mut y = 0.0;
        for pod in &mut self.children {
            let size = pod.layout_child(ctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
            pod.set_origin(Point::new(0.0, y));
            y += size.height;
        }
        bc.constrain(Size::new(200.0, y))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        for pod in &mut self.children {
            pod.paint_child(ctx, scene);
        }
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            for pod in &mut self.children {
                pod.event_child(ctx, event);
            }
            return EventResult::Ignored;
        }
        if event.is_focus_routed() {
            return match self.children.iter_mut().find(|pod| pod.holds_live_focus()) {
                Some(pod) => pod.event_child(ctx, event),
                None => EventResult::Ignored,
            };
        }
        let position = event.position();
        match self.children.iter_mut().find(|pod| pod.contains(position)) {
            Some(pod) => pod.event_child(ctx, event),
            None => EventResult::Ignored,
        }
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        for pod in &self.children {
            pod.semantics_child(ctx);
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&crate::widget::ChildPod)) {
        self.children.iter().for_each(visitor);
    }
}

struct FocusStackView;

impl View<()> for FocusStackView {
    type Element = FocusStack;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> FocusStack {
        FocusStack {
            children: ["First", "Second"]
                .into_iter()
                .map(|label| crate::widget::ChildPod::new(Box::new(FocusLeaf { label })))
                .collect(),
        }
    }
    fn rebuild(&self, _p: &Self, _e: &mut FocusStack, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn focus_root() -> RenderRoot<(), FocusStackView> {
    let mut root: RenderRoot<(), FocusStackView> = RenderRoot::new();
    root.rebuild(&mut |_: &mut ()| FocusStackView, &mut ());
    root.layout(Size::new(200.0, 200.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    root
}

fn labelled_node(update: &SemanticsUpdate, label: &str) -> NodeId {
    update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("a Button labelled {label:?} is present"))
}

fn focus_key(key: NamedKey) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: Key::Named(key),
        modifiers: Modifiers::default(),
        repeat: false,
    })
}

fn paint_frame(root: &mut RenderRoot<(), FocusStackView>) {
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
}

fn press_at(root: &mut RenderRoot<(), FocusStackView>, x: f64, y: f64) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        root.event(
            &mut (),
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(x, y),
                button: PointerButton::Primary,
            }),
        );
    }
}

#[test]
fn focus_info_is_none_without_a_session() {
    let root = focus_root();
    assert!(!root.is_focus_active());
    assert_eq!(root.focus_info(), None);
}

#[test]
fn focus_info_names_the_tabbed_node_as_keyboard_origin() {
    let mut root = focus_root();
    root.event(&mut (), &focus_key(NamedKey::Tab));
    paint_frame(&mut root);
    let update = root.semantics();
    let info = root.focus_info().expect("Tab opened a focus session");
    assert_eq!(info.node, Some(labelled_node(&update, "First")));
    assert_eq!(update.focus, info.node);
    assert!(info.keyboard);

    root.event(&mut (), &focus_key(NamedKey::Tab));
    paint_frame(&mut root);
    let info = root.focus_info().expect("still focused");
    assert_eq!(info.node, Some(labelled_node(&root.semantics(), "Second")));
}

#[test]
fn focus_info_reports_pointer_origin_after_a_press() {
    let mut root = focus_root();
    press_at(&mut root, 10.0, 30.0);
    paint_frame(&mut root);
    let info = root.focus_info().expect("a press claimed focus");
    assert_eq!(info.node, Some(labelled_node(&root.semantics(), "Second")));
    assert!(!info.keyboard);
}

#[test]
fn focus_info_clears_after_escape() {
    let mut root = focus_root();
    root.event(&mut (), &focus_key(NamedKey::Tab));
    paint_frame(&mut root);
    assert!(root.focus_info().is_some());
    root.event(&mut (), &focus_key(NamedKey::Escape));
    paint_frame(&mut root);
    assert_eq!(root.focus_info(), None);
    assert_eq!(root.semantics().focus, None);
}

// Routed actions: any action other than Click and Focus reaches the widget that
// published the target node as `InputEvent::Semantics`, with its slot.

/// What the routed-action fixtures observed: every delivery with the slot it carried,
/// plus the state a handled action moved.
#[derive(Default)]
struct Routed {
    seen: Vec<(&'static str, Option<u16>)>,
    container_slots: Vec<Option<u16>>,
    increments: u32,
    value: Option<f64>,
}

type SharedRouted = Rc<RefCell<Routed>>;

/// A two-node widget: a `Group` (slot 0) over a `Slider` (slot 1) advertising
/// Increment and SetValue; it answers only an action its own pod owns.
struct Stepper {
    name: &'static str,
    disabled: bool,
    shared: SharedRouted,
}

impl crate::widget::Widget for Stepper {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(40.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Semantics(routed) = event else {
            return EventResult::Ignored;
        };
        let mut shared = self.shared.borrow_mut();
        shared.seen.push((self.name, ctx.semantics_slot()));
        if ctx.semantics_slot() != Some(1) {
            return EventResult::Ignored;
        }
        match routed.action {
            Action::Increment => shared.increments += 1,
            Action::SetValue => match routed.numeric_value() {
                Some(value) => shared.value = Some(value),
                None => return EventResult::Ignored,
            },
            _ => return EventResult::Ignored,
        }
        EventResult::Handled
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let (name, disabled) = (self.name, self.disabled);
        ctx.push_node(Role::Group, |n| n.set_label(name));
        ctx.push_node(Role::Slider, |n| {
            n.set_label(format!("{name} value"));
            n.add_action(Action::Increment);
            n.add_action(Action::SetValue);
            if disabled {
                n.set_disabled();
            }
        });
    }
}

/// A column forwarding every broadcast to each child pod; publishes no node.
struct RoutedColumn {
    children: Vec<crate::widget::ChildPod>,
    shared: SharedRouted,
}

impl crate::widget::Widget for RoutedColumn {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let mut y = 0.0;
        for pod in &mut self.children {
            let size = pod.layout_child(ctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
            pod.set_origin(Point::new(0.0, y));
            y += size.height;
        }
        bc.constrain(Size::new(200.0, y))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        for pod in &mut self.children {
            pod.paint_child(ctx, scene);
        }
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if matches!(event, InputEvent::Semantics(_)) {
            let slot = ctx.semantics_slot();
            self.shared.borrow_mut().container_slots.push(slot);
        }
        if event.is_broadcast() {
            for pod in &mut self.children {
                pod.event_child(ctx, event);
            }
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        for pod in &self.children {
            pod.semantics_child(ctx);
        }
    }
}

/// Builds whatever widget its closure makes; the root view of every routed fixture.
struct RoutedHost(Box<dyn crate::widget::Widget>);

impl crate::widget::Widget for RoutedHost {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.0.layout(ctx, bc)
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.0.paint(ctx, scene);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.0.event(ctx, event)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.0.semantics(ctx);
    }
}

type MakeWidget = Rc<dyn Fn(&mut BuildCtx<'_>) -> Box<dyn crate::widget::Widget>>;

struct RoutedView(MakeWidget);

impl<S: 'static> View<S> for RoutedView {
    type Element = RoutedHost;
    fn build(&self, ctx: &mut BuildCtx<'_>) -> RoutedHost {
        RoutedHost((self.0)(ctx))
    }
    fn rebuild(&self, _p: &Self, _e: &mut RoutedHost, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn stepper(name: &'static str, disabled: bool, shared: &SharedRouted) -> crate::widget::ChildPod {
    crate::widget::ChildPod::new(Box::new(Stepper {
        name,
        disabled,
        shared: Rc::clone(shared),
    }))
}

fn column(children: Vec<crate::widget::ChildPod>, shared: &SharedRouted) -> RoutedColumn {
    RoutedColumn {
        children,
        shared: Rc::clone(shared),
    }
}

/// Two steppers (`a` enabled, `b` disabled) under two container levels.
fn nested_steppers(shared: &SharedRouted) -> RoutedView {
    let shared = Rc::clone(shared);
    RoutedView(Rc::new(move |_ctx| {
        let inner = column(
            vec![stepper("a", false, &shared), stepper("b", true, &shared)],
            &shared,
        );
        let inner = crate::widget::ChildPod::new(Box::new(inner));
        Box::new(column(vec![inner], &shared))
    }))
}

fn routed_root(view: RoutedView) -> RenderRoot<(), RoutedView> {
    let mut root: RenderRoot<(), RoutedView> = RenderRoot::new();
    let mut view = Some(view);
    root.rebuild(&mut |_: &mut ()| view.take().expect("one build"), &mut ());
    root.layout(Size::new(200.0, 200.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    root
}

fn node_labelled(update: &SemanticsUpdate, label: &str) -> NodeId {
    update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("a node labelled {label:?} is present"))
}

#[test]
fn increment_action_reaches_the_owning_widget_with_its_slot() {
    let shared = SharedRouted::default();
    let mut root = routed_root(nested_steppers(&shared));
    let target = node_labelled(&root.semantics(), "a value");

    let outcome = root.perform_accessibility_action(&mut (), target, Action::Increment);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    let routed = shared.borrow();
    assert_eq!(routed.increments, 1);
    assert_eq!(
        routed.seen,
        vec![("a", Some(1)), ("b", None)],
        "the owner sees its second node's slot; its sibling instance sees none"
    );
    assert_eq!(
        routed.container_slots.len(),
        2,
        "both container levels forwarded it"
    );
    assert!(
        routed.container_slots.iter().all(Option::is_none),
        "a widget that pushes no node never owns a slot"
    );
}

#[test]
fn set_value_carries_its_number() {
    let shared = SharedRouted::default();
    let mut root = routed_root(nested_steppers(&shared));
    let target = node_labelled(&root.semantics(), "a value");
    let set = |root: &mut RenderRoot<(), RoutedView>, data| {
        root.perform_accessibility_action_with_data(&mut (), target, Action::SetValue, data)
    };

    let outcome = set(&mut root, Some(accesskit::ActionData::NumericValue(42.5)));
    assert!(outcome.handled && outcome.needs_redraw);
    assert_eq!(shared.borrow().value, Some(42.5));

    for data in [
        None,
        Some(accesskit::ActionData::NumericValue(f64::NAN)),
        Some(accesskit::ActionData::NumericValue(f64::INFINITY)),
    ] {
        let outcome = set(&mut root, data);
        assert!(!outcome.handled, "no usable number: the owner declines");
        assert_eq!(
            shared.borrow().value,
            Some(42.5),
            "and the state is untouched"
        );
    }
}

#[test]
fn routed_action_is_refused_when_unadvertised_disabled_or_unknown() {
    let shared = SharedRouted::default();
    let mut root = routed_root(nested_steppers(&shared));
    let update = root.semantics();
    let enabled = node_labelled(&update, "a value");
    let group = node_labelled(&update, "a");
    let disabled = node_labelled(&update, "b value");
    let refused = [
        (enabled, Action::Decrement),
        (group, Action::Increment),
        (disabled, Action::Increment),
        (NodeId(999_999), Action::Increment),
    ];
    for (node, action) in refused {
        let outcome = root.perform_accessibility_action(&mut (), node, action);
        assert_eq!(outcome, EventOutcome::default(), "{node:?} {action:?}");
    }
    let outcome = root.perform_accessibility_action_with_data(
        &mut (),
        disabled,
        Action::SetValue,
        Some(accesskit::ActionData::NumericValue(1.0)),
    );
    assert_eq!(outcome, EventOutcome::default());
    let routed = shared.borrow();
    assert!(
        routed.seen.is_empty(),
        "a refused action is never dispatched"
    );
    assert_eq!((routed.increments, routed.value), (0, None));
}

/// A stepper beside a widget floating an inert surface, modal when `modal` is set.
fn stepper_beside_a_surface(shared: &SharedRouted, modal: bool) -> RoutedView {
    use crate::overlay::{OverlayBand, OverlayKeys};

    struct Inert;
    impl crate::widget::Widget for Inert {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(50.0, 50.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            ctx.push_node(Role::Group, |n| n.set_label("surface"));
        }
    }

    struct SurfaceOwner {
        key: OverlayKey,
        pod: crate::overlay::OverlayPod,
        modal: bool,
    }
    impl crate::widget::Widget for SurfaceOwner {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            let window = BoxConstraints::loose(ctx.window_size());
            self.pod.borrow_mut().layout_child(ctx, &window);
            bc.constrain(Size::new(10.0, 10.0))
        }
        fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            ctx.register_overlay(OverlayEntry {
                key: self.key,
                band: OverlayBand::Floating,
                input: OverlayInput::Interactive,
                outside_tap: OutsideTap::Ignore,
                keys: if self.modal {
                    OverlayKeys::Modal
                } else {
                    OverlayKeys::Pass
                },
                window_rect: Rect::new(120.0, 120.0, 170.0, 170.0),
                pod: Rc::clone(&self.pod),
                insets: ctx.window_insets(),
            });
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.pod
                .borrow()
                .semantics_child_at(ctx, Point::new(120.0, 120.0));
        }
    }

    let shared = Rc::clone(shared);
    RoutedView(Rc::new(move |_ctx| {
        let owner = SurfaceOwner {
            key: OverlayKey::next(),
            pod: Rc::new(RefCell::new(crate::widget::ChildPod::new(Box::new(Inert)))),
            modal,
        };
        let owner = crate::widget::ChildPod::new(Box::new(owner));
        Box::new(column(vec![stepper("a", false, &shared), owner], &shared))
    }))
}

#[test]
fn routed_action_is_refused_under_a_modal_overlay() {
    for modal in [false, true] {
        let shared = SharedRouted::default();
        let mut root = routed_root(stepper_beside_a_surface(&shared, modal));
        let target = node_labelled(&root.semantics(), "a value");
        let surface = node_labelled(&root.semantics(), "surface");
        let reach = root.modal_reach(surface);
        assert!(
            matches!(reach, crate::app::semantics::ModalReach::Inside(_)) == modal,
            "modal: {modal}"
        );
        let outcome = root.perform_accessibility_action(&mut (), target, Action::Increment);
        let routed = shared.borrow();
        if modal {
            assert_eq!(
                outcome,
                EventOutcome::default(),
                "a modal surface consumes it"
            );
            assert!(routed.seen.is_empty());
            assert_eq!(routed.increments, 0);
        } else {
            assert!(
                outcome.handled,
                "a non-modal surface leaves the tree reachable"
            );
            assert_eq!(routed.increments, 1);
        }
    }
}

#[test]
fn routed_action_reaches_the_root_widget() {
    let shared = SharedRouted::default();
    let view = {
        let shared = Rc::clone(&shared);
        RoutedView(Rc::new(move |_ctx| {
            Box::new(Stepper {
                name: "root",
                disabled: false,
                shared: Rc::clone(&shared),
            })
        }))
    };
    let mut root = routed_root(view);
    let target = node_labelled(&root.semantics(), "root value");
    let outcome = root.perform_accessibility_action(&mut (), target, Action::Increment);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    let routed = shared.borrow();
    assert_eq!(routed.seen, vec![("root", Some(1))]);
    assert_eq!(routed.increments, 1);
}

#[test]
fn routed_action_crosses_a_component_boundary() {
    struct Boundary(MakeWidget);
    impl crate::component::Component for Boundary {
        type State = u32;
        fn init(&self) -> u32 {
            0
        }
        fn build(&self, _state: &mut u32) -> impl View<u32> {
            RoutedView(Rc::clone(&self.0))
        }
    }

    let shared = SharedRouted::default();
    let view = {
        let shared = Rc::clone(&shared);
        RoutedView(Rc::new(move |ctx| {
            let inner = Rc::clone(&shared);
            let body: MakeWidget = Rc::new(move |_ctx| {
                Box::new(column(
                    vec![
                        stepper("inner", false, &inner),
                        stepper("peer", false, &inner),
                    ],
                    &inner,
                ))
            });
            let boundary = crate::component::component(Boundary(body));
            let widget = View::<()>::build(&boundary, ctx);
            let pod = crate::widget::ChildPod::new(Box::new(widget));
            Box::new(column(vec![stepper("outer", false, &shared), pod], &shared))
        }))
    };
    let mut root = routed_root(view);
    let target = node_labelled(&root.semantics(), "inner value");
    let outcome = root.perform_accessibility_action(&mut (), target, Action::Increment);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    let routed = shared.borrow();
    assert_eq!(routed.increments, 1);
    assert_eq!(
        routed.seen,
        vec![("outer", None), ("inner", Some(1)), ("peer", None)],
        "the inner context carries the owner's slot and the handled answer back out"
    );
}

// Routed Click: offered to the publishing widget first, a tap only when nothing answers.

type ClickLog = Rc<RefCell<Vec<String>>>;

/// A one-node button that records what reached it. `answers` makes it return Handled for a
/// routed Click it owns; `greedy` makes it return Handled for any routed Click, owner or not.
struct Clicker {
    name: &'static str,
    advertises: bool,
    disabled: bool,
    answers: bool,
    greedy: bool,
    pressed: bool,
    log: ClickLog,
}

impl Clicker {
    fn new(name: &'static str, log: &ClickLog) -> Self {
        Self {
            name,
            advertises: true,
            disabled: false,
            answers: false,
            greedy: false,
            pressed: false,
            log: Rc::clone(log),
        }
    }
}

impl crate::widget::Widget for Clicker {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(40.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Semantics(routed) if routed.action == Action::Click => {
                let slot = ctx.semantics_slot();
                self.log
                    .borrow_mut()
                    .push(format!("{} semantics {slot:?}", self.name));
                if self.greedy || (self.answers && slot == Some(0)) {
                    return EventResult::Handled;
                }
            }
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                self.pressed = true;
                self.log
                    .borrow_mut()
                    .push(format!("{} {:?}", self.name, p.phase));
                return EventResult::Handled;
            }
            InputEvent::Pointer(p) if p.phase == PointerPhase::Up && self.pressed => {
                self.pressed = false;
                self.log
                    .borrow_mut()
                    .push(format!("{} {:?}", self.name, p.phase));
                return EventResult::Handled;
            }
            _ => {}
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let (name, advertises, disabled) = (self.name, self.advertises, self.disabled);
        ctx.push_node(Role::Button, |n| {
            n.set_label(name);
            if advertises {
                n.add_action(Action::Click);
            }
            if disabled {
                n.set_disabled();
            }
        });
    }
}

/// Stacks its children and forwards broadcasts and hit-tested pointers to them.
struct ClickColumn(Vec<crate::widget::ChildPod>);

impl crate::widget::Widget for ClickColumn {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let mut y = 0.0;
        for pod in &mut self.0 {
            let size = pod.layout_child(ctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
            pod.set_origin(Point::new(0.0, y));
            y += size.height;
        }
        bc.constrain(Size::new(200.0, y))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        for pod in &mut self.0 {
            pod.paint_child(ctx, scene);
        }
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            for pod in &mut self.0 {
                pod.event_child(ctx, event);
            }
            return EventResult::Ignored;
        }
        for pod in &mut self.0 {
            if pod.contains(event.position()) {
                return pod.event_child(ctx, event);
            }
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        for pod in &self.0 {
            pod.semantics_child(ctx);
        }
    }
}

fn click_pod(clicker: Clicker) -> crate::widget::ChildPod {
    crate::widget::ChildPod::new(Box::new(clicker))
}

fn click_root(make: impl Fn() -> Vec<Clicker> + 'static) -> RenderRoot<(), RoutedView> {
    routed_root(RoutedView(Rc::new(move |_ctx| {
        Box::new(ClickColumn(make().into_iter().map(click_pod).collect()))
    })))
}

fn log_of(log: &ClickLog) -> Vec<String> {
    log.borrow().clone()
}

#[test]
fn click_is_answered_by_the_publishing_widget_without_a_tap() {
    let log = ClickLog::default();
    let mut root = click_root({
        let log = Rc::clone(&log);
        move || {
            let mut a = Clicker::new("a", &log);
            a.answers = true;
            vec![a]
        }
    });
    let target = node_labelled(&root.semantics(), "a");
    let outcome = root.perform_accessibility_action(&mut (), target, Action::Click);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(log_of(&log), vec!["a semantics Some(0)"]);
}

#[test]
fn an_unanswered_click_falls_back_to_the_synthesized_tap() {
    let log = ClickLog::default();
    let mut root = click_root({
        let log = Rc::clone(&log);
        move || vec![Clicker::new("a", &log)]
    });
    let target = node_labelled(&root.semantics(), "a");
    let outcome = root.perform_accessibility_action(&mut (), target, Action::Click);
    assert!(outcome.handled);
    assert_eq!(
        log_of(&log),
        vec!["a semantics Some(0)", "a Down", "a Up"],
        "offered first, then tapped"
    );
}

#[test]
fn a_node_that_does_not_advertise_click_gets_only_the_tap() {
    let log = ClickLog::default();
    let mut root = click_root({
        let log = Rc::clone(&log);
        move || {
            let mut a = Clicker::new("a", &log);
            a.advertises = false;
            a.answers = true;
            vec![a]
        }
    });
    let target = node_labelled(&root.semantics(), "a");
    root.perform_accessibility_action(&mut (), target, Action::Click);
    assert_eq!(log_of(&log), vec!["a Down", "a Up"]);
}

#[test]
fn a_disabled_node_is_not_offered_the_routed_click() {
    let log = ClickLog::default();
    let mut root = click_root({
        let log = Rc::clone(&log);
        move || {
            let mut a = Clicker::new("a", &log);
            a.disabled = true;
            a.answers = true;
            vec![a]
        }
    });
    let target = node_labelled(&root.semantics(), "a");
    root.perform_accessibility_action(&mut (), target, Action::Click);
    assert_eq!(log_of(&log), vec!["a Down", "a Up"]);
}

#[test]
fn a_non_owner_returning_handled_does_not_answer_a_click() {
    let log = ClickLog::default();
    let mut root = click_root({
        let log = Rc::clone(&log);
        move || {
            let mut greedy = Clicker::new("greedy", &log);
            greedy.greedy = true;
            vec![greedy, Clicker::new("owner", &log)]
        }
    });
    let target = node_labelled(&root.semantics(), "owner");
    root.perform_accessibility_action(&mut (), target, Action::Click);
    assert_eq!(
        log_of(&log),
        vec![
            "greedy semantics None",
            "owner semantics Some(0)",
            "owner Down",
            "owner Up"
        ],
        "the owner stayed unanswered, so the tap followed"
    );
}

/// A clicker beside a widget floating a modal surface whose pod holds a clicker named `inner`.
fn clicker_beside_a_modal(log: &ClickLog, inner_answers: bool) -> RoutedView {
    use crate::overlay::{OverlayBand, OverlayKeys};

    struct ModalOwner {
        key: OverlayKey,
        pod: crate::overlay::OverlayPod,
    }
    impl crate::widget::Widget for ModalOwner {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            let window = BoxConstraints::loose(ctx.window_size());
            let mut pod = self.pod.borrow_mut();
            pod.layout_child(ctx, &window);
            pod.set_origin(Point::new(120.0, 120.0));
            bc.constrain(Size::new(10.0, 10.0))
        }
        fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            ctx.register_overlay(OverlayEntry {
                key: self.key,
                band: OverlayBand::Floating,
                input: OverlayInput::Interactive,
                outside_tap: OutsideTap::Notify { consume: true },
                keys: OverlayKeys::Modal,
                window_rect: Rect::new(120.0, 120.0, 170.0, 170.0),
                pod: Rc::clone(&self.pod),
                insets: ctx.window_insets(),
            });
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let InputEvent::Overlay(overlay) = event
                && overlay.key == self.key
            {
                let mut pod = self.pod.borrow_mut();
                match &overlay.kind {
                    OverlayEventKind::Semantics(routed) => {
                        pod.event_child(ctx, &InputEvent::Semantics(routed.clone()));
                    }
                    OverlayEventKind::Pointer(p) => {
                        let position = p.position - kurbo::Vec2::new(120.0, 120.0);
                        pod.event_child(ctx, &InputEvent::Pointer(PointerEvent { position, ..*p }));
                    }
                    _ => {}
                }
            }
            EventResult::Ignored
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.pod.borrow().semantics_child(ctx);
        }
    }
    let log = Rc::clone(log);
    RoutedView(Rc::new(move |_ctx| {
        let mut inner = Clicker::new("inner", &log);
        inner.answers = inner_answers;
        let owner = ModalOwner {
            key: OverlayKey::next(),
            pod: Rc::new(RefCell::new(click_pod(inner))),
        };
        let outer = Clicker::new("outer", &log);
        Box::new(ClickColumn(vec![
            click_pod(outer),
            crate::widget::ChildPod::new(Box::new(owner)),
        ]))
    }))
}

#[test]
fn a_click_under_the_topmost_modal_is_not_routed() {
    let log = ClickLog::default();
    let mut root = routed_root(clicker_beside_a_modal(&log, false));
    let target = node_labelled(&root.semantics(), "outer");
    root.perform_accessibility_action(&mut (), target, Action::Click);
    assert!(
        log_of(&log).iter().all(|entry| !entry.starts_with("outer")),
        "the widget under the modal saw neither the action nor the tap: {:?}",
        log_of(&log)
    );
}

#[test]
fn a_click_inside_the_topmost_modal_rides_its_owner() {
    let log = ClickLog::default();
    let mut root = routed_root(clicker_beside_a_modal(&log, true));
    let target = node_labelled(&root.semantics(), "inner");
    let outcome = root.perform_accessibility_action(&mut (), target, Action::Click);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(log_of(&log), vec!["inner semantics Some(0)"]);
}

#[test]
fn a_click_inside_the_topmost_modal_falls_back_to_a_tap_when_unanswered() {
    let log = ClickLog::default();
    let mut root = routed_root(clicker_beside_a_modal(&log, false));
    let target = node_labelled(&root.semantics(), "inner");
    root.perform_accessibility_action(&mut (), target, Action::Click);
    assert_eq!(
        log_of(&log),
        vec!["inner semantics Some(0)", "inner Down", "inner Up"]
    );
}

/// A leaf that publishes one labelled node.
struct Labelled(&'static str);

impl crate::widget::Widget for Labelled {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(30.0, 30.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let label = self.0;
        ctx.push_node(Role::Group, |n| n.set_label(label));
    }
}

fn bounds_of(update: &SemanticsUpdate, id: NodeId) -> accesskit::Rect {
    update
        .nodes
        .iter()
        .find(|(n, _)| *n == id)
        .and_then(|(_, node)| node.bounds())
        .expect("the node has bounds")
}

/// Publish `float` and `sibling` from an owner at (10, 10); `float` goes through
/// `semantics_child_at` (300, 400) when `at` is set, else `semantics_child`.
fn publish_float(
    float: &crate::widget::ChildPod,
    sibling: &crate::widget::ChildPod,
    at: bool,
    seed: u64,
) -> SemanticsUpdate {
    let mut ctx = SemanticsCtx::new(Size::new(500.0, 500.0), seed);
    let mut owner = None;
    ctx.descend(kurbo::Vec2::new(10.0, 10.0), Size::new(40.0, 20.0), |ctx| {
        owner = Some(ctx.push_container(
            Role::Group,
            |n| n.set_label("owner"),
            |ctx| {
                if at {
                    float.semantics_child_at(ctx, Point::new(300.0, 400.0));
                } else {
                    float.semantics_child(ctx);
                }
                sibling.semantics_child(ctx);
            },
        ));
    });
    ctx.finish(owner.expect("owner published"))
}

fn labelled_pod(label: &'static str, origin: Point) -> crate::widget::ChildPod {
    let mut pod = crate::widget::ChildPod::new(Box::new(Labelled(label)));
    pod.set_origin(origin);
    pod
}

#[test]
fn a_pod_published_at_a_window_origin_keeps_its_parent_chain_and_restores_the_origin() {
    let float = labelled_pod("float", Point::new(1.0, 2.0));
    let sibling = labelled_pod("sibling", Point::new(5.0, 5.0));
    let update = publish_float(&float, &sibling, true, 2);
    let float_id = node_labelled(&update, "float");
    let sibling_id = node_labelled(&update, "sibling");
    let owner_id = node_labelled(&update, "owner");
    assert_eq!(bounds_of(&update, float_id).x0, 300.0);
    assert_eq!(bounds_of(&update, float_id).y0, 400.0);
    assert_eq!(
        (
            bounds_of(&update, sibling_id).x0,
            bounds_of(&update, sibling_id).y0
        ),
        (15.0, 15.0),
        "the sibling is where the owner's origin puts it"
    );
    let owner = update
        .nodes
        .iter()
        .find(|(id, _)| *id == owner_id)
        .map(|(_, n)| n)
        .expect("owner");
    assert_eq!(owner.children(), [float_id, sibling_id]);
}

#[test]
fn semantics_child_at_allocates_the_same_ids_as_semantics_child() {
    let ids = |at: bool| {
        let float = labelled_pod("float", Point::new(1.0, 2.0));
        let sibling = labelled_pod("sibling", Point::new(5.0, 5.0));
        let update = publish_float(&float, &sibling, at, 2);
        (
            node_labelled(&update, "float"),
            node_labelled(&update, "sibling"),
        )
    };
    assert_eq!(ids(true), ids(false));

    // One pod published through either method, then again: same ids each time.
    let float = labelled_pod("float", Point::new(1.0, 2.0));
    let sibling = labelled_pod("sibling", Point::new(5.0, 5.0));
    let first = publish_float(&float, &sibling, true, 2);
    let second = publish_float(&float, &sibling, false, 50);
    let third = publish_float(&float, &sibling, true, 90);
    let float_id = node_labelled(&first, "float");
    assert_eq!(node_labelled(&second, "float"), float_id);
    assert_eq!(node_labelled(&third, "float"), float_id);
}

// `SemanticsCtx::floats_only`: only pods published with `semantics_child_at` are kept.

/// A float holding one focusable leaf labelled "in-float", focused when `focused`.
fn float_pod(focused: bool) -> crate::widget::ChildPod {
    let mut leaf = crate::widget::ChildPod::new(Box::new(FocusLeaf { label: "in-float" }));
    leaf.set_focused(focused);
    let mut float = crate::widget::ChildPod::new(Box::new(FocusStack {
        children: vec![leaf],
    }));
    float.set_focused(focused);
    float
}

/// An "anchor" node over an "owner" holding `sibling`, then `float` at (300, 400);
/// the owner is walked inside two nested floats-only scopes when `floats`.
fn walk_floats(
    float: &crate::widget::ChildPod,
    sibling: &crate::widget::ChildPod,
    floats: bool,
    seed: u64,
) -> SemanticsUpdate {
    let mut ctx = SemanticsCtx::new(Size::new(500.0, 500.0), seed);
    let owner = |ctx: &mut SemanticsCtx| {
        ctx.push_container(
            Role::Group,
            |n| n.set_label("owner"),
            |ctx| {
                sibling.semantics_child(ctx);
                float.semantics_child_at(ctx, Point::new(300.0, 400.0));
            },
        );
    };
    let anchor = ctx.push_container(
        Role::Group,
        |n| n.set_label("anchor"),
        |ctx| {
            if floats {
                ctx.floats_only(|ctx| ctx.floats_only(owner));
            } else {
                owner(ctx);
            }
        },
    );
    ctx.finish(anchor)
}

fn labels(update: &SemanticsUpdate) -> Vec<&str> {
    update.nodes.iter().filter_map(|(_, n)| n.label()).collect()
}

#[test]
fn a_floats_only_scope_keeps_the_floated_pod_and_every_id() {
    let float = float_pod(false);
    let sibling = labelled_pod("sibling", Point::new(5.0, 5.0));
    let normal = walk_floats(&float, &sibling, false, 2);
    let id = |update: &SemanticsUpdate, label| node_labelled(update, label);

    let floats = walk_floats(&float, &sibling, true, 90);
    assert_eq!(labels(&floats), ["in-float", "anchor"]);
    let leaf = id(&floats, "in-float");
    assert_eq!(leaf, id(&normal, "in-float"), "the float keeps its ids");
    assert_eq!(bounds_of(&floats, leaf).x0, 300.0);
    let anchor = floats.nodes.last().map(|(_, n)| n).expect("anchor");
    assert_eq!(anchor.children(), [leaf], "attached where the scope began");

    let again = walk_floats(&float, &sibling, false, 90);
    assert_eq!(
        again, normal,
        "a later normal walk gives every node its old id"
    );

    // Pods first visited inside the scope take the bases a normal walk gives them.
    let (fresh, fresh_sibling) = (float_pod(false), labelled_pod("sibling", Point::ZERO));
    let first = walk_floats(&fresh, &fresh_sibling, true, 2);
    assert_eq!(id(&first, "in-float"), id(&normal, "in-float"));
    let then = walk_floats(&fresh, &fresh_sibling, false, 90);
    for label in ["owner", "sibling", "in-float", "anchor"] {
        assert_eq!(id(&then, label), id(&normal, label), "{label}");
    }
}

#[test]
fn a_floats_only_scope_takes_focus_from_the_floated_pod_alone() {
    let mut sibling = crate::widget::ChildPod::new(Box::new(FocusLeaf { label: "sibling" }));
    sibling.set_focused(true);
    assert!(sibling.holds_live_focus());
    let update = walk_floats(&float_pod(false), &sibling, true, 2);
    assert_eq!(update.focus, None, "a dropped node claims no focus");

    let update = walk_floats(&float_pod(true), &sibling, true, 2);
    assert_eq!(update.focus, Some(node_labelled(&update, "in-float")));
}

// `SemanticsCtx::without_tap_fallback`: an action aimed at a node published inside the
// scope synthesizes no tap, so it never presses the main-tree widget under the node.

/// Publishes its pod at the window origin, over whatever the main tree has there, inside a
/// `without_tap_fallback` scope when `scoped`; forwards broadcasts to it and takes no pointer.
struct TipOwner {
    tip: crate::widget::ChildPod,
    scoped: bool,
}

impl crate::widget::Widget for TipOwner {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.tip
            .layout_child(ctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        bc.constrain(Size::new(200.0, 10.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            self.tip.event_child(ctx, event);
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let publish = |ctx: &mut SemanticsCtx| self.tip.semantics_child_at(ctx, Point::ZERO);
        if self.scoped {
            ctx.without_tap_fallback(publish);
        } else {
            publish(ctx);
        }
    }
}

/// A main-tree clicker "under" at (0, 0, 40, 20), then a `TipOwner` publishing a clicker
/// "tip" (built by `tip`) at the same rect, so a tap at the tip's centre presses "under".
fn under_a_tip(
    log: &ClickLog,
    scoped: bool,
    tip: impl Fn(&ClickLog) -> Clicker + 'static,
) -> RenderRoot<(), RoutedView> {
    let log = Rc::clone(log);
    routed_root(RoutedView(Rc::new(move |_ctx| {
        let owner = TipOwner {
            tip: click_pod(tip(&log)),
            scoped,
        };
        Box::new(ClickColumn(vec![
            click_pod(Clicker::new("under", &log)),
            crate::widget::ChildPod::new(Box::new(owner)),
        ]))
    })))
}

/// A tip node that offers no action, as a tooltip panel's does.
fn inert_tip(log: &ClickLog) -> Clicker {
    let mut tip = Clicker::new("tip", log);
    tip.advertises = false;
    tip
}

#[test]
fn click_and_focus_on_a_node_without_tap_fallback_press_nothing_beneath_it() {
    for action in [Action::Click, Action::Focus] {
        let log = ClickLog::default();
        let mut root = under_a_tip(&log, true, inert_tip);
        let tip = node_labelled(&root.semantics(), "tip");
        let outcome = root.perform_accessibility_action(&mut (), tip, action);
        assert_eq!(
            outcome,
            EventOutcome::default(),
            "{action:?} is not handled"
        );
        assert_eq!(
            log_of(&log),
            Vec::<String>::new(),
            "{action:?} synthesized no tap, so the widget beneath saw nothing"
        );
    }
}

#[test]
fn a_node_outside_the_scope_still_taps_the_widget_beneath_it() {
    let log = ClickLog::default();
    let mut root = under_a_tip(&log, false, inert_tip);
    let tip = node_labelled(&root.semantics(), "tip");
    let outcome = root.perform_accessibility_action(&mut (), tip, Action::Click);
    assert!(outcome.handled);
    assert_eq!(log_of(&log), vec!["under Down", "under Up"]);

    log.borrow_mut().clear();
    root.perform_accessibility_action(&mut (), tip, Action::Focus);
    assert_eq!(
        log_of(&log),
        vec!["under Down"],
        "Focus presses, then cancels"
    );
}

#[test]
fn the_tap_fallback_scope_changes_no_id_and_no_published_node() {
    let log = ClickLog::default();
    let scoped = under_a_tip(&log, true, inert_tip).semantics();
    let plain = under_a_tip(&log, false, inert_tip).semantics();
    assert_eq!(scoped, plain);
    let tip = node_labelled(&scoped, "tip");
    let under = node_labelled(&scoped, "under");
    assert_eq!(
        bounds_of(&scoped, tip),
        bounds_of(&scoped, under),
        "the tip sits over the widget it must not press"
    );
}

#[test]
fn a_routed_click_still_reaches_a_node_without_tap_fallback() {
    let log = ClickLog::default();
    let mut root = under_a_tip(&log, true, |log| {
        let mut tip = Clicker::new("tip", log);
        tip.answers = true;
        tip
    });
    let tip = node_labelled(&root.semantics(), "tip");
    let outcome = root.perform_accessibility_action(&mut (), tip, Action::Click);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(
        log_of(&log),
        vec!["under semantics None", "tip semantics Some(0)"]
    );

    // Offered and unanswered: still no tap.
    let log = ClickLog::default();
    let mut root = under_a_tip(&log, true, |log| Clicker::new("tip", log));
    let tip = node_labelled(&root.semantics(), "tip");
    let outcome = root.perform_accessibility_action(&mut (), tip, Action::Click);
    assert!(!outcome.handled, "{outcome:?}");
    assert_eq!(
        log_of(&log),
        vec!["under semantics None", "tip semantics Some(0)"],
        "offered, then no tap"
    );
}

/// Publishes three clickers over the window origin through nested scopes: "inner" inside
/// both, "middle" after the inner scope ends but inside the outer, "after" after both end.
struct NestedTips {
    pods: Vec<crate::widget::ChildPod>,
}

impl crate::widget::Widget for NestedTips {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        for pod in &mut self.pods {
            pod.layout_child(ctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        }
        bc.constrain(Size::new(200.0, 10.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            for pod in &mut self.pods {
                pod.event_child(ctx, event);
            }
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let pods = &self.pods;
        ctx.without_tap_fallback(|ctx| {
            ctx.without_tap_fallback(|ctx| pods[0].semantics_child_at(ctx, Point::ZERO));
            pods[1].semantics_child_at(ctx, Point::ZERO);
        });
        pods[2].semantics_child_at(ctx, Point::ZERO);
    }
}

#[test]
fn a_nested_tap_fallback_scope_ends_with_the_inner_scope_and_then_the_outer() {
    let log = ClickLog::default();
    let mut root = {
        let log = Rc::clone(&log);
        routed_root(RoutedView(Rc::new(move |_ctx| {
            let owner = NestedTips {
                pods: vec![
                    click_pod(inert_tip_named("inner", &log)),
                    click_pod(inert_tip_named("middle", &log)),
                    click_pod(inert_tip_named("after", &log)),
                ],
            };
            Box::new(ClickColumn(vec![
                click_pod(Clicker::new("under", &log)),
                crate::widget::ChildPod::new(Box::new(owner)),
            ]))
        })))
    };
    let update = root.semantics();
    for name in ["inner", "middle"] {
        let node = node_labelled(&update, name);
        let outcome = root.perform_accessibility_action(&mut (), node, Action::Click);
        assert_eq!(outcome, EventOutcome::default(), "{name} is not handled");
        assert_eq!(log_of(&log), Vec::<String>::new(), "{name} taps nothing");
    }

    let node = node_labelled(&update, "after");
    let outcome = root.perform_accessibility_action(&mut (), node, Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(
        log_of(&log),
        vec!["under Down", "under Up"],
        "a node published after both scopes taps the widget beneath again"
    );
}

fn inert_tip_named(name: &'static str, log: &ClickLog) -> Clicker {
    let mut tip = Clicker::new(name, log);
    tip.advertises = false;
    tip
}

/// Publishes a group container holding one clicker over the window origin, the container
/// inside a `without_tap_fallback` scope.
struct ScopedGroup {
    child: crate::widget::ChildPod,
}

impl crate::widget::Widget for ScopedGroup {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.child
            .layout_child(ctx, &BoxConstraints::loose(Size::new(200.0, 200.0)));
        bc.constrain(Size::new(200.0, 10.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            self.child.event_child(ctx, event);
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.without_tap_fallback(|ctx| {
            ctx.push_container(
                Role::Group,
                |n| {
                    n.set_label("box");
                    // Over "under", as the child is, so a tap at its centre would press it.
                    n.set_bounds(accesskit::Rect::new(0.0, 0.0, 40.0, 20.0));
                },
                |ctx| self.child.semantics_child_at(ctx, Point::ZERO),
            );
        });
    }
}

#[test]
fn a_tap_fallback_scope_covers_the_children_of_a_container_node() {
    let log = ClickLog::default();
    let mut root = {
        let log = Rc::clone(&log);
        routed_root(RoutedView(Rc::new(move |_ctx| {
            let owner = ScopedGroup {
                child: click_pod(inert_tip_named("child", &log)),
            };
            Box::new(ClickColumn(vec![
                click_pod(Clicker::new("under", &log)),
                crate::widget::ChildPod::new(Box::new(owner)),
            ]))
        })))
    };
    let update = root.semantics();
    let under = node_labelled(&update, "under");
    for name in ["box", "child"] {
        let node = node_labelled(&update, name);
        assert_eq!(
            bounds_of(&update, node),
            bounds_of(&update, under),
            "{name} sits over the widget it must not press"
        );
        for action in [Action::Click, Action::Focus] {
            let outcome = root.perform_accessibility_action(&mut (), node, action);
            assert_eq!(outcome, EventOutcome::default(), "{name} {action:?}");
            assert_eq!(
                log_of(&log),
                Vec::<String>::new(),
                "{name} {action:?} taps nothing"
            );
        }
    }
}

// Semantics refresh request: `crate::repaint::request_semantics_refresh`.

/// The refresh generation is process-wide: every test that requests one holds this.
static REFRESH_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A leaf that raises a refresh from inside its own paint, once per armed flag.
struct RefreshOnPaint {
    armed: Rc<Cell<bool>>,
}

impl crate::widget::Widget for RefreshOnPaint {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(10.0, 10.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        if self.armed.replace(false) {
            crate::repaint::request_semantics_refresh();
        }
    }
}

struct RefreshOnPaintView {
    armed: Rc<Cell<bool>>,
}

impl View<()> for RefreshOnPaintView {
    type Element = RefreshOnPaint;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> RefreshOnPaint {
        RefreshOnPaint {
            armed: Rc::clone(&self.armed),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _el: &mut RefreshOnPaint,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn refresh_root(armed: &Rc<Cell<bool>>) -> RenderRoot<(), RefreshOnPaintView> {
    let armed = Rc::clone(armed);
    let mut root: RenderRoot<(), RefreshOnPaintView> = RenderRoot::new();
    root.rebuild(
        &mut |_: &mut ()| RefreshOnPaintView {
            armed: Rc::clone(&armed),
        },
        &mut (),
    );
    root.layout(Size::new(200.0, 200.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    root
}

#[test]
fn a_refresh_request_moves_the_generation_and_leaves_the_paint_epoch() {
    let _serial = REFRESH_SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut root = refresh_root(&Rc::new(Cell::new(false)));
    let (generation, epoch) = (root.semantics_generation(), root.paint_epoch);
    // Read the refresh counters, which `REFRESH_SERIAL` guards; `repaint_pending` also reads the
    // repaint generation, which a parallel test's `request_repaint` can move.
    assert_eq!(
        crate::repaint::semantics_refresh_generation(),
        root.painted_semantics_refresh
    );

    crate::repaint::request_semantics_refresh();
    assert!(root.repaint_pending(), "a shell sees the debt");
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert_ne!(root.semantics_generation(), generation);
    assert!(root.semantics_if_changed(generation).is_some());
    assert_eq!(root.paint_epoch, epoch, "no retained page is re-recorded");
    assert_eq!(
        crate::repaint::semantics_refresh_generation(),
        root.painted_semantics_refresh,
        "the paint honoured it"
    );
}

#[test]
fn a_refresh_raised_inside_paint_lands_in_that_paint() {
    let _serial = REFRESH_SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let armed = Rc::new(Cell::new(false));
    let mut root = refresh_root(&armed);
    let (generation, epoch) = (root.semantics_generation(), root.paint_epoch);

    armed.set(true);
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert_ne!(
        root.semantics_generation(),
        generation,
        "the generation moved by the end of the paint that raised it"
    );
    assert_eq!(root.paint_epoch, epoch);
    assert_eq!(
        crate::repaint::semantics_refresh_generation(),
        root.painted_semantics_refresh,
        "the paint honoured the request"
    );
}

#[test]
fn no_refresh_request_leaves_the_generation_alone() {
    let _serial = REFRESH_SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut root = refresh_root(&Rc::new(Cell::new(false)));
    let generation = root.semantics_generation();
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert_eq!(root.semantics_generation(), generation);
}

// The generation moves with the focus holder, and only then.

/// Take the update for a change since `seen`, advancing `seen` to the generation read.
fn pulled(root: &RenderRoot<(), FocusStackView>, seen: &mut u64) -> Option<SemanticsUpdate> {
    let update = root.semantics_if_changed(*seen);
    *seen = root.semantics_generation();
    update
}

#[test]
fn a_pointer_claim_moves_the_generation_and_names_the_leaf() {
    let mut root = focus_root();
    let mut seen = root.semantics_generation();
    press_at(&mut root, 10.0, 30.0);
    paint_frame(&mut root);
    let update = pulled(&root, &mut seen).expect("a focus claim is told");
    assert_eq!(update.focus, Some(labelled_node(&update, "Second")));
    assert!(pulled(&root, &mut seen).is_none(), "nothing changed since");
}

#[test]
fn a_tab_step_moves_the_generation_to_the_new_node() {
    let mut root = focus_root();
    root.event(&mut (), &focus_key(NamedKey::Tab));
    paint_frame(&mut root);
    let mut seen = root.semantics_generation();
    root.event(&mut (), &focus_key(NamedKey::Tab));
    paint_frame(&mut root);
    let update = pulled(&root, &mut seen).expect("the step is told");
    assert_eq!(update.focus, Some(labelled_node(&update, "Second")));
}

#[test]
fn a_release_moves_the_generation_and_drops_the_focus() {
    let mut root = focus_root();
    root.event(&mut (), &focus_key(NamedKey::Tab));
    paint_frame(&mut root);
    let mut seen = root.semantics_generation();
    root.event(&mut (), &focus_key(NamedKey::Escape));
    paint_frame(&mut root);
    let update = pulled(&root, &mut seen).expect("the release is told");
    assert_eq!(update.focus, None);
    assert!(pulled(&root, &mut seen).is_none());
}

#[test]
fn a_press_that_changes_no_session_leaves_the_generation() {
    let mut root = focus_root();
    let mut seen = root.semantics_generation();
    // No paint follows in the negative tests: a paint reads process-wide repaint counters that
    // other tests move. Below both leaves: no claim, no session.
    press_at(&mut root, 10.0, 150.0);
    assert!(pulled(&root, &mut seen).is_none());
}

#[test]
fn a_reclaim_by_the_holder_leaves_the_generation() {
    let mut root = focus_root();
    press_at(&mut root, 10.0, 30.0);
    paint_frame(&mut root);
    let mut seen = root.semantics_generation();
    press_at(&mut root, 10.0, 30.0);
    assert!(pulled(&root, &mut seen).is_none(), "the same holder");
}

#[test]
fn a_key_to_the_holder_leaves_the_generation() {
    let mut root = focus_root();
    press_at(&mut root, 10.0, 30.0);
    paint_frame(&mut root);
    let mut seen = root.semantics_generation();
    for _ in 0..3 {
        root.event(&mut (), &focus_key(NamedKey::ArrowLeft));
    }
    assert!(pulled(&root, &mut seen).is_none());
}

/// A focusable root widget publishing a node, focused when it holds the session.
struct FocusRootWidget;

impl crate::widget::Widget for FocusRootWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(200.0, 200.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event
            && p.phase == PointerPhase::Down
        {
            ctx.request_focus();
            return EventResult::Handled;
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let id = ctx.push_node(Role::Button, |n| n.set_label("Root"));
        if ctx.has_focus() {
            ctx.set_focused(id);
        }
    }
    fn is_focusable(&self) -> bool {
        true
    }
}

struct FocusRootView;

impl View<()> for FocusRootView {
    type Element = FocusRootWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> FocusRootWidget {
        FocusRootWidget
    }
    fn rebuild(&self, _p: &Self, _e: &mut FocusRootWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn a_focusable_root_widget_reports_its_own_focus() {
    let mut root: RenderRoot<(), FocusRootView> = RenderRoot::new();
    root.rebuild(&mut |_: &mut ()| FocusRootView, &mut ());
    root.layout(Size::new(200.0, 200.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    let mut seen = root.semantics_generation();
    root.event(
        &mut (),
        &InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: Point::new(10.0, 10.0),
            button: PointerButton::Primary,
        }),
    );
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert!(root.is_focus_active());
    let update = root.semantics_if_changed(seen).expect("the claim is told");
    seen = root.semantics_generation();
    let node = update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Root"))
        .map(|(id, _)| *id)
        .expect("the root node");
    assert_eq!(update.focus, Some(node));
    assert!(root.semantics_if_changed(seen).is_none());
}

/// A `FocusStack` holding a single `FocusLeaf`.
struct OneLeafView;

impl View<()> for OneLeafView {
    type Element = FocusStack;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> FocusStack {
        FocusStack {
            children: vec![crate::widget::ChildPod::new(Box::new(FocusLeaf {
                label: "Only",
            }))],
        }
    }
    fn rebuild(&self, _p: &Self, _e: &mut FocusStack, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn a_tab_that_lands_on_the_only_stop_again_leaves_the_generation() {
    let mut root: RenderRoot<(), OneLeafView> = RenderRoot::new();
    root.rebuild(&mut |_: &mut ()| OneLeafView, &mut ());
    root.layout(Size::new(200.0, 200.0));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    root.event(&mut (), &focus_key(NamedKey::Tab));
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    assert!(root.is_focus_active());
    let seen = root.semantics_generation();
    let epoch = root.focus_holder_epoch();
    // The grant releases the session and the same widget claims it again: no net change.
    root.event(&mut (), &focus_key(NamedKey::Tab));
    assert!(root.is_focus_active());
    assert_eq!(root.focus_holder_epoch(), epoch);
    assert!(root.semantics_if_changed(seen).is_none());
}

// A claim by an ancestor of the holder: a strip whose panel holds a focused button. It re-claims
// from the live chain, so the holder generation stands, as on main; the semantics generation
// moves, as the strip, not the button, holds focus for assistive technology now.

/// A focusable strip over one child pod at its top: a press inside the child goes to it, any
/// other press claims focus for the strip; focus-routed input follows the live link.
pub(super) struct Strip {
    pub(super) child: crate::widget::ChildPod,
}

impl crate::widget::Widget for Strip {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let loose = BoxConstraints::loose(Size::new(200.0, 200.0));
        self.child.layout_child(ctx, &loose);
        self.child.set_origin(Point::ZERO);
        bc.constrain(Size::new(200.0, 100.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            self.child.event_child(ctx, event);
            return EventResult::Ignored;
        }
        if event.is_focus_routed() {
            if self.child.holds_live_focus() {
                return self.child.event_child(ctx, event);
            }
            return EventResult::Ignored;
        }
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        if self.child.contains(p.position) {
            return self.child.event_child(ctx, event);
        }
        if p.phase == PointerPhase::Down {
            ctx.request_focus();
            return EventResult::Handled;
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let id = ctx.push_node(Role::TabList, |n| n.set_label("Strip"));
        if ctx.has_focus() && !self.child.holds_live_focus() {
            ctx.set_focused(id);
        }
        self.child.semantics_child(ctx);
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&crate::widget::ChildPod)) {
        visitor(&self.child);
    }
    fn is_focusable(&self) -> bool {
        true
    }
}

fn strip_over(child: Box<dyn crate::widget::Widget>) -> Strip {
    Strip {
        child: crate::widget::ChildPod::new(child),
    }
}

fn button_strip() -> Strip {
    strip_over(Box::new(FocusLeaf { label: "Button" }))
}

/// Mount `make`'s widget as the root widget, laid out and painted once.
fn mounted(
    make: impl Fn() -> Box<dyn crate::widget::Widget> + 'static,
) -> RenderRoot<(), RoutedView> {
    routed_root(RoutedView(Rc::new(move |_ctx| make())))
}

/// A `FocusStack` (a routing container) holding `widget` in a pod.
fn in_stack(widget: impl crate::widget::Widget + 'static) -> Box<dyn crate::widget::Widget> {
    Box::new(FocusStack {
        children: vec![crate::widget::ChildPod::new(Box::new(widget))],
    })
}

fn press<V: View<()>>(root: &mut RenderRoot<(), V>, x: f64, y: f64) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        root.event(
            &mut (),
            &InputEvent::Pointer(PointerEvent {
                phase,
                position: Point::new(x, y),
                button: PointerButton::Primary,
            }),
        );
    }
}

/// Press the button, then the strip around it: the holder generation stands, and the strip's
/// claim is told with it as focus.
fn assert_strip_takes_focus_from_the_button(root: &mut RenderRoot<(), RoutedView>, at: Point) {
    press(root, at.x + 10.0, at.y + 10.0);
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    let update = root.semantics_if_changed(0).expect("a first claim is told");
    assert_eq!(update.focus, Some(node_labelled(&update, "Button")));
    let (seen, holder) = (root.semantics_generation(), root.focus_holder_epoch());

    press(root, at.x + 10.0, at.y + 50.0);
    assert!(root.is_focus_active());
    assert_eq!(
        root.focus_holder_epoch(),
        holder,
        "a claim from the live chain keeps the holder generation"
    );
    assert_ne!(
        root.semantics_generation(),
        seen,
        "the strip holds focus now"
    );
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    let update = root
        .semantics_if_changed(seen)
        .expect("an ancestor's claim is told");
    assert_eq!(update.focus, Some(node_labelled(&update, "Strip")));
}

#[test]
fn an_ancestor_claim_over_the_holder_keeps_the_holder_epoch_and_tells_the_ancestor() {
    let mut root = mounted(|| in_stack(button_strip()));
    assert_strip_takes_focus_from_the_button(&mut root, Point::ZERO);
}

#[test]
fn the_root_widget_claiming_over_a_pod_holder_keeps_the_holder_epoch_and_is_told() {
    let mut root = mounted(|| Box::new(button_strip()));
    assert_strip_takes_focus_from_the_button(&mut root, Point::ZERO);
}

#[test]
fn a_pod_claiming_under_the_root_widget_holder_moves_the_generation() {
    let mut root = mounted(|| Box::new(button_strip()));
    press(&mut root, 10.0, 50.0);
    let (seen, holder) = (root.semantics_generation(), root.focus_holder_epoch());
    press(&mut root, 10.0, 10.0);
    assert_ne!(root.focus_holder_epoch(), holder);
    assert!(root.semantics_if_changed(seen).is_some());
    let (seen, holder) = (root.semantics_generation(), root.focus_holder_epoch());
    press(&mut root, 10.0, 10.0);
    assert_eq!(root.focus_holder_epoch(), holder, "the button again");
    assert!(root.semantics_if_changed(seen).is_none());
}

/// An owner floating a [`Strip`] over a "Button" at `FLOAT_ORIGIN`, routing its pointers in.
struct StripFloat {
    key: OverlayKey,
    pod: crate::overlay::OverlayPod,
}

const FLOAT_ORIGIN: Point = Point::new(0.0, 100.0);

impl crate::widget::Widget for StripFloat {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let window = BoxConstraints::loose(ctx.window_size());
        self.pod.borrow_mut().layout_child(ctx, &window);
        bc.constrain(Size::new(10.0, 10.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        ctx.register_overlay(OverlayEntry {
            key: self.key,
            band: crate::overlay::OverlayBand::Floating,
            input: OverlayInput::Interactive,
            outside_tap: OutsideTap::Ignore,
            keys: crate::overlay::OverlayKeys::Pass,
            window_rect: Rect::from_origin_size(FLOAT_ORIGIN, Size::new(200.0, 100.0)),
            pod: Rc::clone(&self.pod),
            insets: ctx.window_insets(),
        });
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Overlay(overlay) = event else {
            return EventResult::Ignored;
        };
        let OverlayEventKind::Pointer(pointer) = &overlay.kind else {
            return EventResult::Ignored;
        };
        if overlay.key != self.key {
            return EventResult::Ignored;
        }
        let local = InputEvent::Pointer(PointerEvent {
            position: pointer.position - FLOAT_ORIGIN.to_vec2(),
            ..*pointer
        });
        self.pod.borrow_mut().event_child(ctx, &local)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.pod.borrow().semantics_child_at(ctx, FLOAT_ORIGIN);
    }
}

#[test]
fn an_ancestor_claim_inside_a_floated_surface_keeps_the_holder_epoch_and_is_told() {
    let mut root = mounted(|| {
        in_stack(StripFloat {
            key: OverlayKey::next(),
            pod: Rc::new(RefCell::new(crate::widget::ChildPod::new(Box::new(
                button_strip(),
            )))),
        })
    });
    assert_strip_takes_focus_from_the_button(&mut root, FLOAT_ORIGIN);
}

/// A `FocusStack` over the button strip as the root widget, which the traversal walk enters.
struct StripStackView;

impl View<()> for StripStackView {
    type Element = FocusStack;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> FocusStack {
        FocusStack {
            children: vec![crate::widget::ChildPod::new(Box::new(button_strip()))],
        }
    }
    fn rebuild(&self, _p: &Self, _e: &mut FocusStack, _c: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn a_grant_from_the_holder_to_its_ancestor_moves_the_holder_once() {
    let mut root: RenderRoot<(), StripStackView> = RenderRoot::new();
    root.rebuild(&mut |_: &mut ()| StripStackView, &mut ());
    root.layout(Size::new(200.0, 200.0));
    press(&mut root, 10.0, 10.0);
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    let (seen, holder) = (root.semantics_generation(), root.focus_holder_epoch());
    let shift_tab = InputEvent::Key(KeyEvent {
        key: Key::Named(NamedKey::Tab),
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    });
    assert!(root.event(&mut (), &shift_tab).handled, "the step landed");
    assert_eq!(root.focus_holder_epoch(), holder + 1, "one holder change");
    assert_eq!(root.semantics_generation(), seen + 1, "told once");
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    let update = root.semantics_if_changed(seen).expect("the grant is told");
    assert_eq!(update.focus, Some(node_labelled(&update, "Strip")));
}

/// A focusable leaf whose press releases focus and claims it again in the one handler. Its pod
/// reads its link after the release, so as on main the claim is not from the live chain and the
/// holder generation moves; the same widget holds focus, so nothing is told.
struct RoundTripLeaf;

impl crate::widget::Widget for RoundTripLeaf {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(40.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event
            && p.phase == PointerPhase::Down
        {
            ctx.release_focus();
            ctx.request_focus();
            return EventResult::Handled;
        }
        EventResult::Ignored
    }
    fn is_focusable(&self) -> bool {
        true
    }
}

#[test]
fn a_release_and_reclaim_by_the_holder_in_one_handler_moves_the_holder_epoch_and_tells_nothing() {
    let mut root = mounted(|| in_stack(RoundTripLeaf));
    press(&mut root, 10.0, 10.0);
    assert!(root.is_focus_active());
    let (seen, holder) = (root.semantics_generation(), root.focus_holder_epoch());
    press(&mut root, 10.0, 10.0);
    assert!(root.is_focus_active());
    assert_eq!(root.focus_holder_epoch(), holder + 1, "as on main, once");
    assert!(root.semantics_if_changed(seen).is_none(), "the same widget");
}
