//! Menu commands through a real `RenderRoot`: the static item table, per-paint handlers, the
//! menu tier of the declined-key chain, native chords, `activate_menu_item` and the hints.

use super::*;
use crate::overlay::{OverlayBand, OverlayKeys, OverlayPod};
use crate::shortcuts::{Chord, MenuCommand, MenuTrigger, ShortcutDecl, ShortcutId, ShortcutScope};

/// One leaf's configuration; flipped between events by a test.
#[derive(Clone)]
struct Slot {
    name: &'static str,
    id: ShortcutId,
    shortcut: Option<&'static str>,
    menu: Option<&'static str>,
    answers: bool,
    eats_keys: bool,
    panics: bool,
}

impl Slot {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            id: ShortcutId::next(),
            shortcut: None,
            menu: None,
            answers: true,
            eats_keys: false,
            panics: false,
        }
    }

    fn shortcut(mut self, chord: &'static str) -> Self {
        self.shortcut = Some(chord);
        self
    }

    fn handles(mut self, item: &'static str) -> Self {
        self.menu = Some(item);
        self
    }

    fn eats_keys(mut self) -> Self {
        self.eats_keys = true;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Seen {
    Key(Key),
    Up(Key),
    Fired,
}

#[derive(Default)]
struct Fixture {
    slots: Vec<Slot>,
    log: Vec<(&'static str, Seen)>,
    modal: bool,
}

type Shared = Rc<RefCell<Fixture>>;

fn slot(shared: &Shared, name: &str) -> Slot {
    let fixture = shared.borrow();
    let found = fixture.slots.iter().find(|s| s.name == name);
    found.unwrap().clone()
}

fn edit(shared: &Shared, name: &str, f: impl FnOnce(&mut Slot)) {
    let mut fixture = shared.borrow_mut();
    f(fixture.slots.iter_mut().find(|s| s.name == name).unwrap());
}

/// Declares its shortcut and menu handler every paint, logs its own deliveries and keys, and
/// takes focus on `Down`.
struct Leaf {
    name: &'static str,
    shared: Shared,
}

impl crate::widget::Widget for Leaf {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(100.0, 40.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        let slot = slot(&self.shared, self.name);
        if let Some(chord) = slot.shortcut {
            ctx.register_shortcut(ShortcutDecl {
                id: slot.id,
                chord: Chord::parse(chord).unwrap(),
                label: slot.name.to_string(),
                scope: ShortcutScope::AppGlobal,
                group: None,
            });
        }
        if let Some(item) = slot.menu {
            ctx.register_menu_handler(slot.id, item);
        }
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let slot = slot(&self.shared, self.name);
        let (seen, handled) = match event {
            InputEvent::Key(key) => (Seen::Key(key.key.clone()), slot.eats_keys),
            InputEvent::KeyUp(key) => (Seen::Up(key.key.clone()), false),
            InputEvent::Shortcut(id) if *id == slot.id && slot.panics => panic!("{}", slot.name),
            InputEvent::Shortcut(id) if *id == slot.id => (Seen::Fired, slot.answers),
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                ctx.request_focus();
                return EventResult::Handled;
            }
            _ => return EventResult::Ignored,
        };
        self.shared.borrow_mut().log.push((self.name, seen));
        if handled {
            EventResult::Handled
        } else {
            EventResult::Ignored
        }
    }
}

/// Hosts one floated pod holding a `Leaf`; forwards its shortcut deliveries into the pod.
struct FloatOwner {
    key: OverlayKey,
    pod: OverlayPod,
    shared: Shared,
}

impl crate::widget::Widget for FloatOwner {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let window = BoxConstraints::loose(ctx.window_size());
        self.pod.borrow_mut().layout_child(ctx, &window);
        bc.constrain(Size::new(100.0, 10.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        let modal = self.shared.borrow().modal;
        ctx.register_overlay(OverlayEntry {
            key: self.key,
            band: OverlayBand::Floating,
            input: OverlayInput::Interactive,
            outside_tap: OutsideTap::Ignore,
            keys: if modal {
                OverlayKeys::Modal
            } else {
                OverlayKeys::Pass
            },
            window_rect: Rect::new(120.0, 0.0, 200.0, 40.0),
            pod: Rc::clone(&self.pod),
            insets: ctx.window_insets(),
        });
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Overlay(overlay) = event else {
            return EventResult::Ignored;
        };
        if overlay.key != self.key {
            return EventResult::Ignored;
        }
        let OverlayEventKind::Shortcut(id) = overlay.kind else {
            return EventResult::Ignored;
        };
        self.pod
            .borrow_mut()
            .event_child(ctx, &InputEvent::Shortcut(id))
    }
}

struct Column {
    children: Vec<crate::widget::ChildPod>,
}

impl crate::widget::Widget for Column {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let mut y = 0.0;
        for pod in &mut self.children {
            let size = pod.layout_child(ctx, &BoxConstraints::loose(Size::new(100.0, 40.0)));
            pod.set_origin(Point::new(0.0, y));
            y += size.height;
        }
        bc.constrain(Size::new(200.0, 200.0))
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
            for pod in &mut self.children {
                if pod.holds_live_focus() {
                    return pod.event_child(ctx, event);
                }
            }
            return EventResult::Ignored;
        }
        for pod in &mut self.children {
            if pod.contains(event.position()) {
                return pod.event_child(ctx, event);
            }
        }
        EventResult::Ignored
    }
}

#[derive(Clone, Copy)]
enum Child {
    Leaf(&'static str),
    Float(&'static str),
}

struct ColumnView {
    layout: Vec<Child>,
    shared: Shared,
}

impl View<()> for ColumnView {
    type Element = Column;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Column {
        let leaf = |name| -> Box<dyn crate::widget::Widget> {
            Box::new(Leaf {
                name,
                shared: Rc::clone(&self.shared),
            })
        };
        let children = self.layout.iter().map(|child| match *child {
            Child::Leaf(name) => crate::widget::ChildPod::new(leaf(name)),
            Child::Float(name) => crate::widget::ChildPod::new(Box::new(FloatOwner {
                key: OverlayKey::next(),
                pod: Rc::new(RefCell::new(crate::widget::ChildPod::new(leaf(name)))),
                shared: Rc::clone(&self.shared),
            })),
        });
        Column {
            children: children.collect(),
        }
    }
    fn rebuild(&self, _: &Self, _: &mut Column, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

struct Menu {
    root: RenderRoot<(), ColumnView>,
    shared: Shared,
}

impl Menu {
    fn new(slots: Vec<Slot>, layout: Vec<Child>, commands: Vec<MenuCommand>) -> Self {
        let shared: Shared = Rc::new(RefCell::new(Fixture {
            slots,
            ..Fixture::default()
        }));
        let mut menu = Self {
            root: RenderRoot::new(),
            shared: Rc::clone(&shared),
        };
        menu.root.set_menu_commands(commands);
        menu.root.rebuild(
            &mut |_: &mut ()| ColumnView {
                layout: layout.clone(),
                shared: Rc::clone(&shared),
            },
            &mut (),
        );
        menu.frame();
        menu
    }

    fn frame(&mut self) {
        self.root.layout(Size::new(200.0, 200.0));
        self.root
            .paint(&mut RecordingScene::default(), FrameTime::ZERO);
    }

    /// Focus the main-tree child at row `row` with a tap, then repaint.
    fn focus_row(&mut self, row: usize) {
        let y = row as f64 * 40.0 + 10.0;
        self.root
            .event(&mut (), &pointer(PointerPhase::Down, 10.0, y));
        self.root
            .event(&mut (), &pointer(PointerPhase::Up, 10.0, y));
        self.frame();
        self.clear();
    }

    fn key(chord: &str, repeat: bool) -> KeyEvent {
        let chord = Chord::parse(chord).unwrap();
        KeyEvent {
            key: chord.key,
            modifiers: chord.mods,
            repeat,
        }
    }

    fn press(&mut self, chord: &str) -> EventOutcome {
        let event = InputEvent::Key(Self::key(chord, false));
        self.root.event(&mut (), &event)
    }

    fn activate(&mut self, id: &str, trigger: MenuTrigger) -> EventOutcome {
        self.root.activate_menu_item(&mut (), id, trigger)
    }

    fn log(&self) -> Vec<(&'static str, Seen)> {
        self.shared.borrow().log.clone()
    }

    fn fired(&self) -> Vec<&'static str> {
        let log = self.log().into_iter();
        log.filter(|(_, seen)| *seen == Seen::Fired)
            .map(|(name, _)| name)
            .collect()
    }

    fn activations(&mut self) -> Vec<String> {
        let ids = self.root.take_menu_activations().into_iter();
        ids.map(|id| id.to_string()).collect()
    }

    fn clear(&mut self) {
        self.shared.borrow_mut().log.clear();
        self.root.take_menu_activations();
    }
}

fn command(id: &str, chord: Option<&str>, native: bool) -> MenuCommand {
    MenuCommand {
        id: id.into(),
        label: id.to_string(),
        chord: chord.map(|spec| Chord::parse(spec).unwrap()),
        enabled: true,
        native,
    }
}

fn character(c: &str) -> Key {
    Key::Character(c.to_string())
}

#[test]
fn a_non_native_menu_chord_fires_its_handler_after_app_global_shortcuts() {
    let mut menu = Menu::new(
        vec![
            Slot::new("global").shortcut("Ctrl+S"),
            Slot::new("handler").handles("save"),
        ],
        vec![Child::Leaf("global"), Child::Leaf("handler")],
        vec![command("save", Some("Ctrl+S"), false)],
    );
    assert!(menu.press("Ctrl+S").handled);
    assert_eq!(menu.fired(), ["global"], "the app-global shortcut answered");
    assert!(menu.activations().is_empty());

    edit(&menu.shared, "global", |s| s.answers = false);
    menu.clear();
    let outcome = menu.press("Ctrl+S");
    assert!(outcome.handled && outcome.needs_redraw);
    assert_eq!(
        menu.fired(),
        ["global", "handler"],
        "declined, then the menu"
    );
    assert_eq!(menu.activations(), ["save"]);
}

#[test]
fn a_focused_text_consumer_keeps_a_key_the_menu_also_binds() {
    let mut menu = Menu::new(
        vec![
            Slot::new("field").eats_keys(),
            Slot::new("handler").handles("copy"),
        ],
        vec![Child::Leaf("field"), Child::Leaf("handler")],
        vec![command("copy", Some("Ctrl+C"), false)],
    );
    menu.focus_row(0);
    assert!(menu.press("Ctrl+C").handled);
    assert_eq!(menu.log(), [("field", Seen::Key(character("c")))]);
    assert!(menu.activations().is_empty(), "the menu never fired");
}

#[test]
fn a_native_menu_chord_key_is_dropped_unhandled_and_not_held() {
    let mut menu = Menu::new(
        vec![
            Slot::new("field").eats_keys(),
            Slot::new("handler").handles("copy"),
        ],
        vec![Child::Leaf("field"), Child::Leaf("handler")],
        vec![command("copy", Some("Ctrl+C"), true)],
    );
    menu.focus_row(0);
    assert_eq!(menu.press("Ctrl+C"), EventOutcome::default());
    assert!(menu.log().is_empty(), "nothing saw the key");
    assert!(menu.root.held_keys().is_empty());
    assert!(menu.activations().is_empty());
    let up = InputEvent::KeyUp(Menu::key("Ctrl+C", false));
    assert_eq!(menu.root.event(&mut (), &up), EventOutcome::default());
    assert!(menu.log().is_empty());

    assert!(menu.press("Ctrl+V").handled, "another chord still routes");
}

#[test]
fn an_accelerator_activation_replays_the_chord_through_the_focus_path_first() {
    let mut menu = Menu::new(
        vec![
            Slot::new("field").eats_keys(),
            Slot::new("handler").handles("copy"),
            Slot::new("redoer").handles("redo"),
        ],
        vec![
            Child::Leaf("field"),
            Child::Leaf("handler"),
            Child::Leaf("redoer"),
        ],
        vec![
            command("copy", Some("Ctrl+C"), true),
            command("redo", Some("Ctrl+Shift+Z"), true),
        ],
    );
    menu.focus_row(0);
    assert!(menu.activate("copy", MenuTrigger::Accelerator).handled);
    assert_eq!(menu.fired(), Vec::<&str>::new(), "the field kept the key");
    assert_eq!(menu.log()[0], ("field", Seen::Key(character("c"))));
    assert!(menu.activations().is_empty());

    edit(&menu.shared, "field", |s| s.eats_keys = false);
    menu.clear();
    assert!(menu.activate("copy", MenuTrigger::Accelerator).handled);
    assert_eq!(
        menu.log()[..2],
        [
            ("field", Seen::Key(character("c"))),
            ("handler", Seen::Fired)
        ],
        "declined by the field, then fired"
    );
    assert_eq!(menu.activations(), ["copy"]);

    menu.clear();
    menu.activate("redo", MenuTrigger::Accelerator);
    assert_eq!(menu.log()[0], ("field", Seen::Key(character("Z"))));
    assert_eq!(menu.fired(), ["redoer"]);
}

#[test]
fn an_accelerator_activation_of_a_non_native_item_fires_directly() {
    let mut menu = Menu::new(
        vec![
            Slot::new("field").eats_keys(),
            Slot::new("handler").handles("copy"),
        ],
        vec![Child::Leaf("field"), Child::Leaf("handler")],
        vec![command("copy", Some("Ctrl+C"), false)],
    );
    menu.focus_row(0);
    let outcome = menu.activate("copy", MenuTrigger::Accelerator);
    assert!(outcome.handled && outcome.needs_redraw);
    assert_eq!(
        menu.log(),
        [("handler", Seen::Fired)],
        "the host never took the key, so none is replayed to the field"
    );
    assert_eq!(menu.activations(), ["copy"]);
    assert!(menu.root.held_keys().is_empty());
}

#[test]
fn a_replay_whose_handler_panics_still_clears_the_replay_marker() {
    let mut menu = Menu::new(
        vec![Slot::new("field"), Slot::new("handler").handles("copy")],
        vec![Child::Leaf("field"), Child::Leaf("handler")],
        vec![command("copy", Some("Ctrl+C"), true)],
    );
    edit(&menu.shared, "handler", |s| s.panics = true);
    let replay = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        menu.activate("copy", MenuTrigger::Accelerator)
    }));
    assert!(replay.is_err(), "the handler panicked mid-replay");
    menu.clear();
    assert_eq!(menu.press("Ctrl+C"), EventOutcome::default());
    assert!(
        menu.log().is_empty(),
        "the native chord's key is dropped again"
    );
}

#[test]
fn an_accelerator_replay_leaves_no_key_held() {
    let mut menu = Menu::new(
        vec![Slot::new("field"), Slot::new("handler").handles("copy")],
        vec![Child::Leaf("field"), Child::Leaf("handler")],
        vec![command("copy", Some("Ctrl+C"), true)],
    );
    menu.focus_row(0);
    menu.activate("copy", MenuTrigger::Accelerator);
    assert!(menu.root.held_keys().is_empty());
    let field: Vec<_> = menu.log().into_iter().filter(|e| e.0 == "field").collect();
    assert_eq!(
        field,
        [
            ("field", Seen::Key(character("c"))),
            ("field", Seen::Up(character("c")))
        ]
    );
    menu.clear();
    assert_eq!(
        menu.press("Ctrl+C"),
        EventOutcome::default(),
        "the replay marker is gone: the raw native key is dropped again"
    );
}

#[test]
fn a_pointer_activation_runs_the_handler_without_replaying_the_key() {
    let mut menu = Menu::new(
        vec![
            Slot::new("field").eats_keys(),
            Slot::new("handler").handles("copy"),
        ],
        vec![Child::Leaf("field"), Child::Leaf("handler")],
        vec![command("copy", Some("Ctrl+C"), true)],
    );
    menu.focus_row(0);
    let outcome = menu.activate("copy", MenuTrigger::Pointer);
    assert!(outcome.handled && outcome.needs_redraw);
    assert_eq!(
        menu.log(),
        [("handler", Seen::Fired)],
        "no key was replayed"
    );
    assert_eq!(menu.activations(), ["copy"]);
    assert!(menu.root.held_keys().is_empty());
}

#[test]
fn a_modal_pod_masks_main_tree_menu_handlers_but_records_the_activation() {
    let mut menu = Menu::new(
        vec![
            Slot::new("main").handles("save"),
            Slot::new("dialog").handles("save"),
        ],
        vec![Child::Leaf("main"), Child::Float("dialog")],
        vec![command("save", Some("Ctrl+S"), false)],
    );
    edit(&menu.shared, "dialog", |s| s.answers = false);
    assert!(menu.activate("save", MenuTrigger::Pointer).handled);
    assert_eq!(
        menu.fired(),
        ["dialog", "main"],
        "the pod first, then the tree"
    );

    menu.shared.borrow_mut().modal = true;
    menu.frame();
    menu.clear();
    assert!(menu.press("Ctrl+S").handled);
    assert_eq!(menu.fired(), ["dialog"], "only the modal pod's handler");
    assert_eq!(menu.activations(), ["save"]);

    edit(&menu.shared, "dialog", |s| s.menu = None);
    menu.frame();
    menu.clear();
    assert!(menu.activate("save", MenuTrigger::Pointer).handled);
    assert!(menu.fired().is_empty(), "the main tree stays masked");
    assert_eq!(menu.activations(), ["save"]);
}

#[test]
fn a_disabled_or_unknown_item_does_nothing() {
    let mut disabled = command("save", Some("Ctrl+S"), false);
    disabled.enabled = false;
    let mut menu = Menu::new(
        vec![Slot::new("handler").handles("save")],
        vec![Child::Leaf("handler")],
        vec![disabled],
    );
    for trigger in [MenuTrigger::Pointer, MenuTrigger::Accelerator] {
        let outcome = menu.activate("save", trigger);
        assert_eq!(outcome, EventOutcome::default());
        assert_eq!(menu.activate("missing", trigger), EventOutcome::default());
    }
    assert!(!menu.press("Ctrl+S").handled, "a disabled chord is no tier");
    assert!(menu.log().is_empty());
    assert!(menu.activations().is_empty());
}

#[test]
fn an_unhandled_menu_chord_is_still_recorded_and_reported_handled() {
    let mut menu = Menu::new(
        vec![Slot::new("plain")],
        vec![Child::Leaf("plain")],
        vec![command("quit", Some("Ctrl+Q"), false)],
    );
    let outcome = menu.press("Ctrl+Q");
    assert!(outcome.handled && outcome.needs_redraw);
    assert_eq!(menu.activations(), ["quit"]);
    assert!(
        menu.activations().is_empty(),
        "taking drains the activations"
    );
}

#[test]
fn a_repeat_of_a_key_not_held_fires_no_menu_item() {
    let mut menu = Menu::new(
        vec![Slot::new("handler").handles("save")],
        vec![Child::Leaf("handler")],
        vec![command("save", Some("Ctrl+S"), false)],
    );
    let repeat = InputEvent::Key(Menu::key("Ctrl+S", true));
    assert!(!menu.root.event(&mut (), &repeat).handled);
    assert!(menu.activations().is_empty());
    menu.press("Ctrl+S");
    menu.clear();
    assert!(
        menu.root.event(&mut (), &repeat).handled,
        "a held key's repeat"
    );
    assert_eq!(menu.activations(), ["save"]);
}

#[test]
fn menu_chords_are_listed_in_shortcut_hints_after_declarations() {
    let mut disabled = command("gone", Some("Ctrl+G"), false);
    disabled.enabled = false;
    let mut menu = Menu::new(
        vec![Slot::new("find").shortcut("Ctrl+F")],
        vec![Child::Leaf("find")],
        Vec::new(),
    );
    let _ = menu.root.take_change_flags();
    menu.root.set_menu_commands(vec![
        command("save", Some("Ctrl+S"), false),
        disabled,
        command("about", None, false),
        command("copy", Some("Ctrl+C"), true),
    ]);
    assert!(menu.root.take_change_flags().contains(ChangeFlags::PAINT));
    assert_eq!(menu.root.menu_commands().len(), 4);
    let labels = |menu: &Menu| -> Vec<String> {
        let hints = menu.root.shortcut_hints(|_| true);
        hints.into_iter().map(|h| h.label).collect()
    };
    assert_eq!(labels(&menu), ["find"], "until the next paint");
    menu.frame();
    assert_eq!(labels(&menu), ["find", "save", "copy"]);
    let save = &menu.root.shortcut_hints(|h| h.label == "save")[0];
    assert_eq!(save.scope, ShortcutScope::AppGlobal);
    assert_eq!(save.chord, Chord::parse("Ctrl+S").unwrap());
}

#[test]
fn a_handler_that_stops_declaring_stops_answering_after_the_next_paint() {
    let mut menu = Menu::new(
        vec![Slot::new("handler").handles("save")],
        vec![Child::Leaf("handler")],
        vec![command("save", Some("Ctrl+S"), false)],
    );
    edit(&menu.shared, "handler", |s| s.menu = None);
    menu.activate("save", MenuTrigger::Pointer);
    assert_eq!(
        menu.fired(),
        ["handler"],
        "the last paint's snapshot stands"
    );
    menu.frame();
    menu.clear();
    assert!(menu.activate("save", MenuTrigger::Pointer).handled);
    assert!(menu.fired().is_empty(), "the next paint dropped it");
    assert_eq!(menu.activations(), ["save"]);
}

#[test]
fn set_menu_commands_keeps_table_order_for_a_duplicate_chord() {
    let mut menu = Menu::new(
        vec![
            Slot::new("first").handles("save"),
            Slot::new("second").handles("save_as"),
        ],
        vec![Child::Leaf("first"), Child::Leaf("second")],
        vec![
            command("save", Some("Ctrl+S"), false),
            command("save_as", Some("Ctrl+S"), false),
        ],
    );
    assert!(menu.press("Ctrl+S").handled);
    assert_eq!(
        menu.fired(),
        ["first"],
        "the first enabled item in the table"
    );
    assert_eq!(menu.activations(), ["save"]);
    let up = InputEvent::KeyUp(Menu::key("Ctrl+S", false));
    menu.root.event(&mut (), &up);

    menu.root.set_menu_commands(vec![
        command("save_as", Some("Ctrl+S"), false),
        command("save", Some("Ctrl+S"), false),
    ]);
    menu.frame();
    menu.clear();
    assert!(menu.press("Ctrl+S").handled);
    assert_eq!(menu.fired(), ["second"], "the reordered table's first");
    assert_eq!(menu.activations(), ["save_as"]);
}
