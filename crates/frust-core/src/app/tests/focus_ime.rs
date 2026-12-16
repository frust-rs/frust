//! Focus, IME surface and focus-session identity tests for RenderRoot.

use super::*;
use crate::event::EditingState;

// --- Focus / IME surface fixtures: a root editable that focuses + publishes
//     an IME surface on a `Down` in its left half, and blurs (no focus) on a
//     `Down` in its right half. ---

struct ImeWidget;

impl crate::widget::Widget for ImeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 100.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut crate::event::EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event {
            if p.phase == PointerPhase::Down && p.position.x < 50.0 {
                ctx.request_focus();
                ctx.publish_ime_state(ImeState {
                    active: true,
                    editing: EditingState {
                        text: "abc".to_string(),
                        selection_base: 3,
                        selection_extent: 3,
                        composing_base: -1,
                        composing_extent: -1,
                    },
                    caret: Some(kurbo::Rect::new(0.0, 0.0, 1.0, 12.0)),
                    hints: Default::default(),
                    suppress_soft_keyboard: false,
                    keyboard_type: crate::event::KeyboardType::Text,
                });
                return EventResult::Handled;
            }
            if p.phase == PointerPhase::Down {
                // Right-half tap: a blur (no focus request).
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }
}

struct ImeView;

impl View<ClickState> for ImeView {
    type Element = ImeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ImeWidget {
        ImeWidget
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut ImeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn ime_logic(_state: &mut ClickState) -> ImeView {
    ImeView
}

#[test]
fn focus_and_ime_state_surface_and_clear_on_blur() {
    let mut root: RenderRoot<ClickState, ImeView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut ime_logic, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // No focus / no IME surface initially.
    assert!(!root.is_focus_active());
    assert!(root.ime_state().is_none());

    // A left-half Down focuses the widget and publishes an IME surface.
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    assert!(root.is_focus_active());
    let ime = root
        .ime_state()
        .expect("focused widget published an IME surface");
    assert!(ime.active);
    assert_eq!(ime.editing.text, "abc");

    // The published surface survives a rebuild (shell can query it between
    // frames).
    root.rebuild(&mut ime_logic, &mut state);
    assert!(root.ime_state().is_some());

    // A right-half Down is a blur: focus and the IME surface both clear.
    root.event(&mut state, &pointer(PointerPhase::Down, 80.0, 10.0));
    assert!(root.is_focus_active(), "the blur waits for the Up");
    root.event(&mut state, &pointer(PointerPhase::Up, 80.0, 10.0));
    assert!(!root.is_focus_active());
    assert!(root.ime_state().is_none());
}

// --- Session release: the focus session must die with its owner ---
//
// A session can end without input reaching the root: a widget publishes an INACTIVE
// IME surface, or a reconciler unmounts the focused pod (raising `mark_focus_orphaned`).
// Both must perform the same full release a blur does.

/// The navigator's cleared surface, spelled out here so the fixture below
/// publishes exactly the shape `nav::navigator::cleared_ime_state` does
/// (`frust-core` cannot name it — `frust-widgets` sits above this crate).
fn cleared_surface() -> ImeState {
    ImeState {
        active: false,
        editing: EditingState {
            text: String::new(),
            selection_base: -1,
            selection_extent: -1,
            composing_base: -1,
            composing_extent: -1,
        },
        caret: None,
        hints: Default::default(),
        suppress_soft_keyboard: false,
        keyboard_type: crate::event::KeyboardType::Text,
    }
}

/// A focused editable that publishes its active surface from paint (like a
/// real field), and — once `clear` is raised — publishes the *inactive*
/// surface from paint instead: the container-after-a-pop shape.
struct PopImeWidget {
    clear: Rc<Cell<bool>>,
}

impl crate::widget::Widget for PopImeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 100.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        if self.clear.get() {
            ctx.publish_ime_state(cleared_surface());
        } else if ctx.has_focus() {
            ctx.publish_ime_state(PaintImeWidget::surface("abc"));
        }
    }
    fn event(&mut self, ctx: &mut crate::event::EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                ctx.publish_ime_state(PaintImeWidget::surface("abc"));
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
}

struct PopImeView {
    clear: Rc<Cell<bool>>,
}

impl View<ClickState> for PopImeView {
    type Element = PopImeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> PopImeWidget {
        PopImeWidget {
            clear: self.clear.clone(),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut PopImeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn inactive_paint_publish_releases_the_whole_session() {
    // (a) The pop shape. Before this, the paint take stored `Some(inactive)`
    // and never touched `focus_active`, so the session outlived the page.
    let clear = Rc::new(Cell::new(false));
    let mut build = {
        let clear = clear.clone();
        move |_state: &mut ClickState| PopImeView {
            clear: clear.clone(),
        }
    };
    let mut root: RenderRoot<ClickState, PopImeView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut build, &mut state);
    root.layout(Size::new(100.0, 100.0));

    let mut scene = RecordingScene::default();
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(root.is_focus_active());
    assert!(root.ime_state().is_some_and(|s| s.active));
    let focused = root.focus_ime_generation();

    // The "pop": the next paint publishes the cleared surface.
    clear.set(true);
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(
        !root.is_focus_active(),
        "an inactive publish ends the session, not just the surface"
    );
    assert_eq!(
        root.ime_state(),
        None,
        "the surface is dropped, never parked at Some(inactive)"
    );
    assert_eq!(
        root.focus_ime_generation(),
        focused.wrapping_add(1),
        "one release is exactly one edge"
    );

    // The widget keeps publishing the cleared surface every frame; the paint take's
    // `focus_active` guard makes each a no-op, so the session neither resurrects nor spins.
    let released = root.focus_ime_generation();
    for _ in 0..30 {
        root.paint(&mut scene, FrameTime::ZERO);
    }
    assert!(!root.is_focus_active());
    assert!(root.ime_state().is_none());
    assert_eq!(
        root.focus_ime_generation(),
        released,
        "an inactive publish against an already-released root is inert"
    );
}

/// A view whose rebuild raises the generic-unmount orphan mark on demand —
/// standing in for `frust-widgets`' reconcilers, which clear a focused
/// `ChildPod` mid-diff and raise exactly this flag (this crate has no
/// multi-child container of its own to diff).
struct UnmountView {
    orphan: Rc<Cell<bool>>,
}

impl View<ClickState> for UnmountView {
    type Element = ImeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ImeWidget {
        ImeWidget
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut ImeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        if self.orphan.get() {
            crate::event::mark_focus_orphaned();
            return ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        ChangeFlags::NONE
    }
}

#[test]
fn generic_unmount_orphan_releases_the_whole_session() {
    // (b) The child-list-diff shape: no publish, no event; the focused widget
    // just stops existing, so only the reconciler's mark can release it.
    let _ = crate::event::take_focus_orphaned();
    let orphan = Rc::new(Cell::new(false));
    let mut build = {
        let orphan = orphan.clone();
        move |_state: &mut ClickState| UnmountView {
            orphan: orphan.clone(),
        }
    };
    let mut root: RenderRoot<ClickState, UnmountView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut build, &mut state);
    root.layout(Size::new(100.0, 100.0));

    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    assert!(root.is_focus_active());
    assert!(root.ime_state().is_some());
    let focused = root.focus_ime_generation();

    // The unmount rebuild.
    orphan.set(true);
    root.rebuild(&mut build, &mut state);
    assert!(
        !root.is_focus_active(),
        "the root's focus mirror does not outlive the widget it mirrors"
    );
    assert!(root.ime_state().is_none());
    assert_eq!(
        root.focus_ime_generation(),
        focused.wrapping_add(1),
        "one orphaned focus path is exactly one edge"
    );

    // The mark was drained, so an ordinary rebuild afterwards is inert...
    let released = root.focus_ime_generation();
    orphan.set(false);
    root.rebuild(&mut build, &mut state);
    assert_eq!(root.focus_ime_generation(), released);

    // ...and re-marking against an already-released root fires no edge
    // either (a stale `focused` flag torn down later must not spin it).
    orphan.set(true);
    root.rebuild(&mut build, &mut state);
    assert_eq!(root.focus_ime_generation(), released);
    assert!(!root.is_focus_active());
}

// --- The focus/IME EDGE generation ---
//
// `focus_ime_generation` must move on EVERY real transition and on NO same-value write,
// or a focused screen forces a frame every vsync.

/// A widget that focuses on `Down`, releases focus on any `Key`, and — the
/// point of the fixture — re-publishes an IME surface from its **paint**
/// pass on every frame, reading the text from a shared cell so a test can
/// make a republish genuinely change (or genuinely not).
struct PaintImeWidget {
    published: Rc<RefCell<String>>,
}

impl PaintImeWidget {
    fn surface(text: &str) -> ImeState {
        ImeState {
            active: true,
            editing: EditingState {
                text: text.to_string(),
                selection_base: 0,
                selection_extent: 0,
                composing_base: -1,
                composing_extent: -1,
            },
            caret: Some(kurbo::Rect::new(0.0, 0.0, 1.0, 12.0)),
            hints: Default::default(),
            suppress_soft_keyboard: false,
            keyboard_type: crate::event::KeyboardType::Text,
        }
    }
}

impl crate::widget::Widget for PaintImeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 100.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        ctx.publish_ime_state(Self::surface(&self.published.borrow()));
    }
    fn event(&mut self, ctx: &mut crate::event::EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                EventResult::Handled
            }
            InputEvent::Key(_) => {
                ctx.release_focus();
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
}

struct PaintImeView {
    published: Rc<RefCell<String>>,
}

impl View<ClickState> for PaintImeView {
    type Element = PaintImeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> PaintImeWidget {
        PaintImeWidget {
            published: self.published.clone(),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut PaintImeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn key_event() -> InputEvent {
    InputEvent::Key(crate::event::KeyEvent {
        key: crate::event::Key::Named(crate::event::NamedKey::Enter),
        modifiers: crate::event::Modifiers::default(),
        repeat: false,
    })
}

#[test]
fn focus_ime_generation_moves_on_every_pointer_transition_only() {
    let mut root: RenderRoot<ClickState, ImeView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut ime_logic, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // Idle: a rebuild/layout touches neither focus nor the IME surface.
    let idle = root.focus_ime_generation();
    root.rebuild(&mut ime_logic, &mut state);
    assert_eq!(
        root.focus_ime_generation(),
        idle,
        "a rebuild is not an edge"
    );

    // Focus gained + IME surface published (one transition for a shell,
    // however many field writes it took).
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    let focused = root.focus_ime_generation();
    assert_ne!(
        focused, idle,
        "focus + IME publish must move the generation"
    );

    // The same tap on the already-focused widget publishing an identical surface:
    // no state moved, so no edge.
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    assert_eq!(
        root.focus_ime_generation(),
        focused,
        "a same-value focus/IME write must not spin the edge"
    );

    // Blur: focus cleared and the surface dropped — a real transition.
    root.event(&mut state, &pointer(PointerPhase::Down, 80.0, 10.0));
    root.event(&mut state, &pointer(PointerPhase::Up, 80.0, 10.0));
    let blurred = root.focus_ime_generation();
    assert_ne!(blurred, focused, "a blur must move the generation");

    // Blur while already blurred (a tap on inert chrome — the commonest
    // event there is) writes `false`/`None` back over `false`/`None`.
    root.event(&mut state, &pointer(PointerPhase::Down, 80.0, 20.0));
    assert_eq!(
        root.focus_ime_generation(),
        blurred,
        "blurring an already-blurred root must not move the generation"
    );
}

#[test]
fn focus_ime_generation_ignores_an_unchanged_paint_republish() {
    // Paint re-publishes the IME surface every frame; if that write moved the
    // generation, the edge would fire per frame for the whole focus session.
    let published = Rc::new(RefCell::new("abc".to_string()));
    let mut build = {
        let published = published.clone();
        move |_state: &mut ClickState| PaintImeView {
            published: published.clone(),
        }
    };
    let mut root: RenderRoot<ClickState, PaintImeView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut build, &mut state);
    root.layout(Size::new(100.0, 100.0));

    // Focus the field, then let it paint: the first paint publishes.
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);
    let steady = root.focus_ime_generation();
    assert_eq!(
        root.ime_state(),
        Some(PaintImeWidget::surface("abc")),
        "the paint pass published the focused widget's surface"
    );

    // 120 further frames of the same focused, unchanged field: the caret
    // blinks, nothing else moves. Not one edge.
    for _ in 0..120 {
        root.paint(&mut scene, FrameTime::ZERO);
    }
    assert_eq!(
        root.focus_ime_generation(),
        steady,
        "an unchanged paint republish must never move the generation"
    );

    // A real change (the app applied a controlled edit) publishes a
    // different surface: exactly one edge, then quiet again.
    *published.borrow_mut() = "abcd".to_string();
    root.paint(&mut scene, FrameTime::ZERO);
    let edited = root.focus_ime_generation();
    assert_ne!(edited, steady, "a changed republish IS an edge");
    for _ in 0..10 {
        root.paint(&mut scene, FrameTime::ZERO);
    }
    assert_eq!(
        root.focus_ime_generation(),
        edited,
        "the session goes quiet again at the new value"
    );
}

#[test]
fn focus_ime_generation_moves_on_a_focus_release_only_once() {
    // The Key/Ime/Scroll arm of the root focus path: a dispatch that
    // RELEASES focus clears both the flag and the published surface.
    let published = Rc::new(RefCell::new("abc".to_string()));
    let mut build = {
        let published = published.clone();
        move |_state: &mut ClickState| PaintImeView {
            published: published.clone(),
        }
    };
    let mut root: RenderRoot<ClickState, PaintImeView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut build, &mut state);
    root.layout(Size::new(100.0, 100.0));
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);
    let focused = root.focus_ime_generation();
    assert!(root.is_focus_active());

    // A key that releases focus: one edge.
    root.event(&mut state, &key_event());
    let released = root.focus_ime_generation();
    assert!(!root.is_focus_active());
    assert!(root.ime_state().is_none());
    assert_ne!(
        released, focused,
        "a focus release must move the generation"
    );

    // A second release against an already-released root: no edge (paint only
    // accepts a publish while focus is active).
    root.event(&mut state, &key_event());
    root.paint(&mut scene, FrameTime::ZERO);
    assert_eq!(
        root.focus_ime_generation(),
        released,
        "releasing an already-released focus must not move the generation"
    );
}

// --- The focus session's IDENTITY, beside the edge generation ---
//
// `focus_epoch` answers "is this still the session that asked?", which a counter over
// the published surface's value cannot: two fields publish equal surfaces, and a field
// may take focus and publish nothing. Each test asserts what both counters did.

/// The text both fields publish from a press, so neither can be told from
/// the other by the published value alone.
const SHARED_FIELD_TEXT: &str = "shared";

/// One field of the two-field fixture.
///
/// A press takes the focus session and, only if `publishes`, publishes the shared
/// surface (a text input pressed inside already-selected text claims focus and
/// publishes nothing). An `Ime` edit republishes the field's own `name`, which
/// proves which field a focus-routed event reached.
struct SessionField {
    name: &'static str,
    publishes: bool,
}

impl SessionField {
    /// The surface a field publishes; it carries nothing that tells fields apart, so
    /// two fields with the same text and caret publish equal values.
    fn surface(text: &str) -> ImeState {
        ImeState {
            active: true,
            editing: EditingState {
                text: text.to_string(),
                selection_base: 0,
                selection_extent: 0,
                composing_base: -1,
                composing_extent: -1,
            },
            caret: Some(kurbo::Rect::new(0.0, 0.0, 1.0, 12.0)),
            hints: Default::default(),
            suppress_soft_keyboard: false,
            keyboard_type: crate::event::KeyboardType::Text,
        }
    }
}

impl crate::widget::Widget for SessionField {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                if self.publishes {
                    ctx.publish_ime_state(Self::surface(SHARED_FIELD_TEXT));
                }
                EventResult::Handled
            }
            InputEvent::Ime(_) => {
                ctx.publish_ime_state(Self::surface(self.name));
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
    fn is_focusable(&self) -> bool {
        true
    }
}

/// The fixture's root: two stacked fields, with a pointer event hit-tested
/// to the one under it and a focus-routed event forwarded down the recorded
/// focus path without a hit test — the routing every real container does.
struct TwoFields {
    top: crate::widget::ChildPod,
    bottom: crate::widget::ChildPod,
}

impl crate::widget::Widget for TwoFields {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.top.layout_child(ctx, bc);
        self.top.set_origin(Point::new(0.0, 0.0));
        self.bottom.layout_child(ctx, bc);
        self.bottom.set_origin(Point::new(0.0, 50.0));
        bc.max()
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.top.paint_child(ctx, scene);
        self.bottom.paint_child(ctx, scene);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            self.top.event_child(ctx, event);
            self.bottom.event_child(ctx, event);
            return EventResult::Ignored;
        }
        if matches!(event, InputEvent::Pointer(_)) {
            let pos = event.position();
            if self.top.contains(pos) {
                return self.top.event_child(ctx, event);
            }
            if self.bottom.contains(pos) {
                return self.bottom.event_child(ctx, event);
            }
            return EventResult::Ignored;
        }
        if self.top.holds_live_focus() {
            return self.top.event_child(ctx, event);
        }
        if self.bottom.holds_live_focus() {
            return self.bottom.event_child(ctx, event);
        }
        EventResult::Ignored
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.top.semantics_child(ctx);
        self.bottom.semantics_child(ctx);
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&crate::widget::ChildPod)) {
        visitor(&self.top);
        visitor(&self.bottom);
    }
}

struct TwoFieldsView {
    bottom_publishes: bool,
}

impl View<ClickState> for TwoFieldsView {
    type Element = TwoFields;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> TwoFields {
        TwoFields {
            top: crate::widget::ChildPod::new(Box::new(SessionField {
                name: "top",
                publishes: true,
            })),
            bottom: crate::widget::ChildPod::new(Box::new(SessionField {
                name: "bottom",
                publishes: self.bottom_publishes,
            })),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut TwoFields,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

/// An edit pushed down the focus path by the platform IME: it claims no
/// focus, so only the field already holding the session sees it — which is
/// what makes the surface it republishes name that field.
fn edit_event() -> InputEvent {
    InputEvent::Ime(crate::event::ImeEvent::ApplyEditingState(
        SessionField::surface(SHARED_FIELD_TEXT).editing,
    ))
}

/// Mount the two-field fixture and press the top field, returning the root
/// with a live session on it.
fn two_fields_focused(
    bottom_publishes: bool,
) -> (RenderRoot<ClickState, TwoFieldsView>, ClickState) {
    let mut root: RenderRoot<ClickState, TwoFieldsView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut |_| TwoFieldsView { bottom_publishes }, &mut state);
    root.layout(Size::new(200.0, 200.0));
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    assert!(root.is_focus_active(), "the top field opened a session");
    (root, state)
}

#[test]
fn focus_epoch_moves_when_focus_crosses_two_fields_publishing_alike() {
    let (mut root, mut state) = two_fields_focused(true);
    let first_session = root.focus_epoch();
    let steady_edge = root.focus_ime_generation();
    assert_eq!(
        root.ime_state(),
        Some(SessionField::surface(SHARED_FIELD_TEXT))
    );

    // Press the bottom field: focus moves, but nothing observable about the
    // published surface does (it compares equal to the first field's).
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 60.0));
    assert!(root.is_focus_active());
    assert_eq!(
        root.focus_ime_generation(),
        steady_edge,
        "the edge generation is blind to this move, which is why a caller \
         asking 'is this the same session?' must not be built on it"
    );
    assert_ne!(
        root.focus_epoch(),
        first_session,
        "the session identity must move when focus crosses to another field"
    );

    // Not merely "some counter moved": the focus PATH is the bottom
    // field's now, which a focus-routed event proves by reaching it.
    root.event(&mut state, &edit_event());
    assert_eq!(
        root.ime_state(),
        Some(SessionField::surface("bottom")),
        "the second field is the one holding the session"
    );
}

#[test]
fn focus_epoch_moves_when_the_field_taking_focus_publishes_nothing() {
    let (mut root, mut state) = two_fields_focused(false);
    let first_session = root.focus_epoch();
    let steady_edge = root.focus_ime_generation();

    // The bottom field takes the session and publishes nothing: the surface of the
    // field the user left is dropped, and the edge generation moves with it.
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 60.0));
    assert!(root.is_focus_active());
    assert_eq!(root.ime_state(), None, "the left field's surface is gone");
    assert_ne!(root.focus_ime_generation(), steady_edge);
    assert_ne!(
        root.focus_epoch(),
        first_session,
        "an honoured claim moves the session identity whether or not the \
         claimant publishes anything"
    );

    // The move is a real one: the focus path now ends at the field that
    // published nothing.
    root.event(&mut state, &edit_event());
    assert_eq!(
        root.ime_state(),
        Some(SessionField::surface("bottom")),
        "the second field is the one holding the session"
    );
}

#[test]
fn focus_epoch_ignores_an_edit_inside_one_session() {
    // The converse, and why the counters stay apart: an identity holder can let a
    // harmless edit ride, while a value comparer must give up on every keystroke.
    let (mut root, mut state) = two_fields_focused(true);
    let session = root.focus_epoch();
    let before_edit = root.focus_ime_generation();

    root.event(&mut state, &edit_event());
    assert_eq!(
        root.ime_state(),
        Some(SessionField::surface("top")),
        "the focused field applied the edit and republished"
    );
    assert_ne!(
        root.focus_ime_generation(),
        before_edit,
        "a changed surface IS an edge"
    );
    assert_eq!(
        root.focus_epoch(),
        session,
        "an edit does not end or restart the session it lands in"
    );

    // A release ends the identity too, so a stale one can never come back
    // round to matching by standing still.
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 90.0));
    root.event(&mut state, &pointer(PointerPhase::Up, 10.0, 90.0));
    assert!(!root.is_focus_active());
    assert_ne!(
        root.focus_epoch(),
        session,
        "a release retires the session's identity"
    );
}

// --- The focus HOLDER's generation: `focus_epoch` moves on every honoured claim, a
// caret tap in the focused field included; `focus_holder_epoch` moves only when the
// widget holding the session changes or the session ends. ---

#[test]
fn focus_holder_epoch_moves_when_focus_crosses_two_fields_publishing_alike() {
    let (mut root, mut state) = two_fields_focused(true);
    let holder = root.focus_holder_epoch();
    assert_ne!(holder, 0);
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 60.0));
    assert_eq!(
        root.ime_state(),
        Some(SessionField::surface(SHARED_FIELD_TEXT))
    );
    assert_ne!(root.focus_holder_epoch(), holder, "another field holds it");
}

#[test]
fn focus_holder_epoch_ignores_a_press_inside_the_focused_field() {
    let (mut root, mut state) = two_fields_focused(true);
    let (session, holder) = (root.focus_epoch(), root.focus_holder_epoch());
    for _ in 0..2 {
        root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
        root.event(&mut state, &pointer(PointerPhase::Up, 10.0, 10.0));
    }
    assert!(root.is_focus_active());
    assert_ne!(
        root.focus_epoch(),
        session,
        "each re-claim is a new session"
    );
    assert_eq!(root.focus_holder_epoch(), holder, "the same field holds it");
    root.event(&mut state, &edit_event());
    assert_eq!(root.ime_state(), Some(SessionField::surface("top")));
}

#[test]
fn focus_holder_epoch_ignores_an_edit_and_moves_when_the_session_ends() {
    let (mut root, mut state) = two_fields_focused(true);
    let holder = root.focus_holder_epoch();
    root.event(&mut state, &edit_event());
    assert_eq!(root.focus_holder_epoch(), holder, "an edit moves nothing");
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 90.0));
    root.event(&mut state, &pointer(PointerPhase::Up, 10.0, 90.0));
    assert!(!root.is_focus_active());
    let ended = root.focus_holder_epoch();
    assert_ne!(ended, holder, "the session ended");
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 90.0));
    root.event(&mut state, &pointer(PointerPhase::Up, 10.0, 90.0));
    assert_eq!(
        root.focus_holder_epoch(),
        ended,
        "a blurred tap moves nothing"
    );
}

#[test]
fn focus_holder_epoch_moves_when_tab_moves_focus_to_another_field() {
    let (mut root, mut state) = two_fields_focused(true);
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);
    let (session, holder) = (root.focus_epoch(), root.focus_holder_epoch());
    let tab = InputEvent::Key(KeyEvent {
        key: Key::Named(NamedKey::Tab),
        modifiers: Modifiers::default(),
        repeat: false,
    });
    assert!(root.event(&mut state, &tab).handled, "Tab landed");
    assert_ne!(root.focus_epoch(), session);
    assert_ne!(
        root.focus_holder_epoch(),
        holder,
        "the bottom field took it"
    );
    root.event(&mut state, &edit_event());
    assert_eq!(root.ime_state(), Some(SessionField::surface("bottom")));
}

#[test]
fn pointer_focus_move_to_a_non_publishing_pod_clears_the_surface_at_paint() {
    let (mut root, mut state) = two_fields_focused(false);
    let first_session = root.focus_epoch();
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(root.ime_state().is_some(), "the top field's surface stands");

    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 60.0));
    let moved = root.focus_epoch();
    assert_ne!(moved, first_session);
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(root.is_focus_active(), "the bottom pod holds the session");
    assert!(root.ime_state().is_none(), "no stale surface after paint");
    assert_eq!(root.focus_epoch(), moved, "the epoch moved exactly once");
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(root.ime_state().is_none());
}

#[test]
fn pointer_focus_move_between_publishing_pods_keeps_the_new_surface() {
    let (mut root, mut state) = two_fields_focused(true);
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 60.0));
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(root.is_focus_active());
    assert_eq!(
        root.ime_state(),
        Some(SessionField::surface(SHARED_FIELD_TEXT))
    );
}

#[test]
fn outside_tap_blur_still_clears_the_surface() {
    let (mut root, mut state) = two_fields_focused(true);
    let mut scene = RecordingScene::default();
    root.paint(&mut scene, FrameTime::ZERO);
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 90.0));
    root.event(&mut state, &pointer(PointerPhase::Up, 10.0, 90.0));
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(!root.is_focus_active());
    assert!(root.ime_state().is_none());
}

fn touch_event(slot: u32, phase: PointerPhase, x: f64, y: f64) -> InputEvent {
    InputEvent::PointerContact {
        pointer_id: crate::event::PointerId::touch(slot),
        event: crate::event::PointerEvent {
            phase,
            position: kurbo::Point::new(x, y),
            button: crate::event::PointerButton::Primary,
        },
    }
}

#[test]
fn outside_tap_blurs_at_up_not_at_down() {
    let (mut root, mut state) = two_fields_focused(true);
    root.event(&mut state, &touch_event(0, PointerPhase::Down, 10.0, 90.0));
    assert!(root.is_focus_active(), "Down alone does not blur");
    assert!(root.ime_state().is_some());
    root.event(&mut state, &touch_event(0, PointerPhase::Move, 14.0, 92.0));
    assert!(
        root.is_focus_active(),
        "a move inside the slop keeps it pending"
    );
    root.event(&mut state, &touch_event(0, PointerPhase::Up, 14.0, 92.0));
    assert!(!root.is_focus_active());
    assert!(root.ime_state().is_none());
}

#[test]
fn outside_drag_keeps_focus_and_the_ime_state() {
    let (mut root, mut state) = two_fields_focused(true);
    let mut scene = RecordingScene::default();
    root.event(&mut state, &touch_event(0, PointerPhase::Down, 10.0, 90.0));
    root.event(&mut state, &touch_event(0, PointerPhase::Move, 10.0, 130.0));
    root.event(&mut state, &touch_event(0, PointerPhase::Up, 10.0, 130.0));
    root.paint(&mut scene, FrameTime::ZERO);
    assert!(root.is_focus_active());
    assert!(
        root.ime_state().is_some(),
        "the IME state is still published"
    );
}

#[test]
fn outside_mouse_drag_does_not_blur() {
    let (mut root, mut state) = two_fields_focused(true);
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 90.0));
    root.event(&mut state, &pointer(PointerPhase::Move, 30.0, 90.0));
    root.event(&mut state, &pointer(PointerPhase::Up, 30.0, 90.0));
    assert!(root.is_focus_active());
}

#[test]
fn cancelled_outside_press_does_not_blur() {
    let (mut root, mut state) = two_fields_focused(true);
    root.event(&mut state, &touch_event(0, PointerPhase::Down, 10.0, 90.0));
    root.event(
        &mut state,
        &touch_event(0, PointerPhase::Cancel, 10.0, 90.0),
    );
    assert!(root.is_focus_active());
    // The pending blur is gone: a later stray Up does not blur either.
    root.event(&mut state, &touch_event(0, PointerPhase::Up, 10.0, 90.0));
    assert!(root.is_focus_active());
}

#[test]
fn press_on_another_focusable_widget_moves_focus_at_down() {
    let (mut root, mut state) = two_fields_focused(true);
    let epoch = root.focus_epoch();
    root.event(&mut state, &touch_event(0, PointerPhase::Down, 10.0, 60.0));
    assert!(root.is_focus_active());
    assert_ne!(root.focus_epoch(), epoch, "focus moved at Down");
    root.event(&mut state, &touch_event(0, PointerPhase::Up, 10.0, 60.0));
    assert!(root.is_focus_active(), "the Up does not blur the new focus");
}

#[test]
fn second_pointer_down_cancels_the_pending_blur() {
    let (mut root, mut state) = two_fields_focused(true);
    root.event(&mut state, &touch_event(0, PointerPhase::Down, 10.0, 90.0));
    root.event(&mut state, &touch_event(1, PointerPhase::Down, 50.0, 90.0));
    root.event(&mut state, &touch_event(0, PointerPhase::Up, 10.0, 90.0));
    root.event(&mut state, &touch_event(1, PointerPhase::Up, 50.0, 90.0));
    assert!(root.is_focus_active());
}

/// A field whose first `Down` publishes the surface and later ones claim focus and publish nothing.
struct ReclaimField {
    downs: u32,
}

impl crate::widget::Widget for ReclaimField {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                if self.downs == 0 {
                    ctx.publish_ime_state(SessionField::surface(SHARED_FIELD_TEXT));
                }
                self.downs += 1;
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
}

/// A root holding one [`ReclaimField`] pod.
struct ReclaimRoot {
    pod: crate::widget::ChildPod,
}

impl crate::widget::Widget for ReclaimRoot {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.pod.layout_child(ctx, bc);
        self.pod.set_origin(Point::new(0.0, 0.0));
        bc.max()
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.pod.paint_child(ctx, scene);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.pod.event_child(ctx, event)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.pod.semantics_child(ctx);
    }
}

struct ReclaimView;

impl View<ClickState> for ReclaimView {
    type Element = ReclaimRoot;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ReclaimRoot {
        ReclaimRoot {
            pod: crate::widget::ChildPod::new(Box::new(ReclaimField { downs: 0 })),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut ReclaimRoot,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn a_reclaim_from_the_live_chain_keeps_the_surface() {
    let mut root: RenderRoot<ClickState, ReclaimView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut |_| ReclaimView, &mut state);
    root.layout(Size::new(200.0, 200.0));
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    let surface = root.ime_state();
    assert!(surface.is_some(), "the first press opened the surface");
    let edge = root.focus_ime_generation();

    // The pod already holds the live link: the publish-nothing re-claim keeps everything.
    root.event(&mut state, &pointer(PointerPhase::Down, 10.0, 10.0));
    assert!(root.is_focus_active());
    assert_eq!(
        root.ime_state(),
        surface,
        "a live re-claim keeps the surface"
    );
    assert_eq!(root.focus_ime_generation(), edge, "and fires no IME edge");
}

/// The pending blur's end on a path that never reaches the main tree: an outside press whose
/// `Up` lands on a surface that floated under it is consumed by the overlay route, which spends
/// the pending blur without applying it (`advance_pending_blur`), so the session stands.
#[test]
fn an_outside_tap_whose_up_an_overlay_consumes_does_not_blur() {
    let mut spec = SurfaceSpec::floating("popover", Rect::new(120.0, 10.0, 200.0, 60.0));
    spec.register = false;
    let mut h = OverlayHarness::new(vec![spec]);
    // The sibling claims focus on a press inside it.
    h.down(10.0, 110.0);
    h.dispatch(&pointer(PointerPhase::Up, 10.0, 110.0));
    h.frame();
    assert!(h.root.is_focus_active(), "the sibling holds the session");
    let session = h.root.focus_epoch();

    // A press on nothing arms the pending blur...
    h.down(150.0, 30.0);
    assert!(h.root.is_focus_active(), "a Down alone does not blur");
    // ...then a surface floats under the held finger, and the Up lands on it.
    h.state.specs[0].register = true;
    h.frame();
    assert_eq!(h.root.overlay_hits.len(), 1, "the surface is registered");
    h.dispatch(&pointer(PointerPhase::Up, 150.0, 30.0));
    assert!(
        h.root.is_focus_active(),
        "the overlay route consumed the Up, so the tap never ended on the main tree"
    );
    assert_eq!(h.root.focus_epoch(), session, "the session is the same one");
    assert!(h.root.ime_state().is_some(), "the surface stands");

    // The blur was spent, not deferred: a stray Up on the main tree does not revive it.
    h.dispatch(&pointer(PointerPhase::Up, 100.0, 180.0));
    assert!(h.root.is_focus_active());

    // A tap that does end on the main tree still blurs.
    h.down(100.0, 180.0);
    h.dispatch(&pointer(PointerPhase::Up, 100.0, 180.0));
    assert!(
        !h.root.is_focus_active(),
        "an outside tap on the main tree blurs"
    );
}

// A claim by an ancestor of the focused field (a strip around it, or the root widget over it) is
// a re-claim from the live chain, as a dialog's chrome makes under a field: the field keeps its
// surface and the holder generation stands, while assistive technology is told the strip holds
// focus now.

/// A root holding one pod around a [`super::semantics::Strip`] over the field `0` makes.
struct StripImeView(fn() -> Box<dyn crate::widget::Widget>);

impl View<ClickState> for StripImeView {
    type Element = ReclaimRoot;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ReclaimRoot {
        let strip = super::semantics::Strip {
            child: crate::widget::ChildPod::new((self.0)()),
        };
        ReclaimRoot {
            pod: crate::widget::ChildPod::new(Box::new(strip)),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut ReclaimRoot,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

/// A [`super::semantics::Strip`] as the root widget itself, over the field `0` makes.
struct StripRootImeView(fn() -> Box<dyn crate::widget::Widget>);

impl View<ClickState> for StripRootImeView {
    type Element = super::semantics::Strip;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> super::semantics::Strip {
        super::semantics::Strip {
            child: crate::widget::ChildPod::new((self.0)()),
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut super::semantics::Strip,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

fn strip_ime_root(
    field: fn() -> Box<dyn crate::widget::Widget>,
) -> (RenderRoot<ClickState, StripImeView>, ClickState) {
    let mut root: RenderRoot<ClickState, StripImeView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(&mut |_| StripImeView(field), &mut state);
    root.layout(Size::new(200.0, 200.0));
    (root, state)
}

fn tap<V: View<ClickState>>(root: &mut RenderRoot<ClickState, V>, state: &mut ClickState, y: f64) {
    root.event(state, &pointer(PointerPhase::Down, 10.0, y));
    root.event(state, &pointer(PointerPhase::Up, 10.0, y));
}

/// Focus the field at the strip's top, then press the strip below it: the surface and the holder
/// generation stand, and the semantics generation moves to name the strip.
fn assert_strip_reclaim_keeps_the_field_surface<V: View<ClickState>>(
    root: &mut RenderRoot<ClickState, V>,
    state: &mut ClickState,
) {
    tap(root, state, 10.0);
    let surface = root.ime_state();
    assert!(surface.is_some(), "the field opened its surface");
    let (seen, holder) = (root.semantics_generation(), root.focus_holder_epoch());

    // The field's own publish-nothing re-claim keeps everything and tells nothing.
    tap(root, state, 10.0);
    assert_eq!(root.ime_state(), surface, "the holder's re-claim keeps it");
    assert_eq!(root.focus_holder_epoch(), holder);
    assert!(root.semantics_if_changed(seen).is_none());

    // The strip around it claims from the live chain and publishes nothing.
    tap(root, state, 50.0);
    assert!(root.is_focus_active());
    assert_eq!(
        root.ime_state(),
        surface,
        "a live re-claim keeps the surface"
    );
    assert_eq!(
        root.focus_holder_epoch(),
        holder,
        "and the holder generation"
    );
    assert_ne!(
        root.semantics_generation(),
        seen,
        "but the focus node changed"
    );
    root.paint(&mut RecordingScene::default(), FrameTime::ZERO);
    let update = root.semantics_if_changed(seen).expect("the claim is told");
    let focus = update.focus.expect("a focused node");
    let label = update
        .nodes
        .iter()
        .find(|(id, _)| *id == focus)
        .and_then(|(_, node)| node.label().map(str::to_string));
    assert_eq!(label.as_deref(), Some("Strip"), "the strip holds focus now");
    assert_eq!(
        root.ime_state(),
        surface,
        "nor does the paint drop the surface"
    );
}

#[test]
fn an_ancestor_claim_over_a_focused_field_keeps_its_surface_and_holder_and_is_told() {
    let (mut root, mut state) = strip_ime_root(|| Box::new(ReclaimField { downs: 0 }));
    assert_strip_reclaim_keeps_the_field_surface(&mut root, &mut state);
}

#[test]
fn a_root_widget_claim_over_a_focused_field_keeps_its_surface_and_holder_and_is_told() {
    let mut root: RenderRoot<ClickState, StripRootImeView> = RenderRoot::new();
    let mut state = ClickState::default();
    root.rebuild(
        &mut |_| StripRootImeView(|| Box::new(ReclaimField { downs: 0 })),
        &mut state,
    );
    root.layout(Size::new(200.0, 200.0));
    assert_strip_reclaim_keeps_the_field_surface(&mut root, &mut state);
}

/// A field whose first `Down` claims focus and publishes the surface; a later one publishes an
/// inactive surface (a whole-session release) and claims focus again in the same handler.
struct InactiveReclaimField {
    downs: u32,
}

impl crate::widget::Widget for InactiveReclaimField {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 20.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        if p.phase != PointerPhase::Down {
            return EventResult::Ignored;
        }
        let mut surface = SessionField::surface(SHARED_FIELD_TEXT);
        surface.active = self.downs == 0;
        ctx.publish_ime_state(surface);
        ctx.request_focus();
        self.downs += 1;
        EventResult::Handled
    }
}

#[test]
fn a_release_and_reclaim_by_the_holder_in_one_pass_leaves_the_holder() {
    let (mut root, mut state) = strip_ime_root(|| Box::new(InactiveReclaimField { downs: 0 }));
    tap(&mut root, &mut state, 10.0);
    assert!(root.ime_state().is_some());
    let (seen, holder) = (root.semantics_generation(), root.focus_holder_epoch());
    let edge = root.focus_ime_generation();

    // The inactive publish releases the session; the same field's claim opens the next one.
    tap(&mut root, &mut state, 10.0);
    assert!(root.is_focus_active(), "the claim reopened the session");
    assert_ne!(root.focus_ime_generation(), edge, "the surface went");
    assert_eq!(root.focus_holder_epoch(), holder, "a net-zero round trip");
    assert!(root.semantics_if_changed(seen).is_none());
}
