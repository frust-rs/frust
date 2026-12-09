//! Keyboard shortcuts for app code: [`shortcuts`] wraps a child and binds chords to app-state
//! handlers.
//!
//! The wrapper declares every binding on each paint through [`PaintCtx::register_shortcut`]; a
//! key the focus path leaves unhandled that presses one comes back as [`InputEvent::Shortcut`]
//! and runs its handler like a button press. Ids are allocated when the wrapper is built and follow
//! a binding's chord and scope across rebuilds; an unmounted wrapper stops declaring at the next
//! paint. The child is held inline, not in a pod, so the wrapper is transparent to layout, hit
//! testing, focus traversal and slivers.
//!
//! A menu binding ([`ShortcutsView::on_menu`]) declares a native menu item id through
//! [`PaintCtx::register_menu_handler`]; core delivers the same [`InputEvent::Shortcut`] when the
//! item fires, by activation or by its chord.
//!
//! A hold binding ([`ShortcutsView::on_hold`]) reports `true` once when its chord goes down and
//! `false` once when the key is released, held keys are cancelled, or the wrapper unmounts, or
//! when no hold binding with that chord and scope remains (dropped, turned into a press binding,
//! or changed chord or scope); auto-repeat is answered but does not re-fire. Holds are matched
//! by chord and scope, so inserting, removing or reordering other bindings leaves a held hold
//! held. A hold's identity is its chord and scope only, so when the held binding goes away while
//! another hold on the same chord and scope remains, that binding takes over and receives the
//! `false`.
//!
//! Bindings are declared before the child paints, so a nested wrapper's binding for the same
//! chord in the same tier is the newer declaration and wins (`frust_core::shortcuts`).

use std::rc::Rc;

use frust_core::event::PointerSource;
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, Chord, EventCtx, EventResult, InputEvent,
    InspectDetail, LayoutCtx, PaintCtx, PaintScene, SemanticsCtx, ShortcutDecl, ShortcutId,
    ShortcutScope, SliverWidget, View, Widget,
};
use kurbo::Size;

use crate::authoring::{
    ErasedArgCallback, ErasedCallback, TypedArgCallback, erase_callback, erase_callback_arg,
};

/// One binding as the view holds it: what to declare, and the typed handler.
struct Binding<State> {
    target: Target,
    handler: Handler<State>,
}

/// What a binding listens for: a key chord, or a native menu item id.
#[derive(Clone, PartialEq)]
enum Target {
    Chord {
        chord: Chord,
        label: String,
        scope: ShortcutScope,
        group: Option<String>,
    },
    Menu(String),
}

/// How a binding reacts: once per press (and repeat), or as a held-state toggle.
enum Handler<State> {
    Press(Rc<dyn Fn(&mut State)>),
    Hold(TypedArgCallback<State, bool>),
}

/// A child plus the chords it binds. See the [module docs](self).
pub struct ShortcutsView<State: 'static, V> {
    child: V,
    bindings: Vec<Binding<State>>,
    /// The group [`Self::group`] last set; stamped onto each chord binding added after it.
    group: Option<String>,
}

/// Wrap `child` so it can bind keyboard shortcuts with [`ShortcutsView::on`] (local) and
/// [`ShortcutsView::global`] (app-global).
///
/// ```
/// use frust_widgets::{shortcuts, text};
///
/// struct App(bool);
///
/// let _ = shortcuts(text("Editor"))
///     .global("Mod+K", "Open palette", |app: &mut App| app.0 = true)
///     .on("Escape", "Close palette", |app: &mut App| app.0 = false)
///     .on_hold("Space", "Hold to compare", |app: &mut App, held| app.0 = held)
///     .on_menu("file.open", |app: &mut App| app.0 = true);
/// ```
pub fn shortcuts<State: 'static, V: View<State>>(child: V) -> ShortcutsView<State, V> {
    ShortcutsView {
        child,
        bindings: Vec::new(),
        group: None,
    }
}

impl<State: 'static, V> ShortcutsView<State, V> {
    /// Name the group of every chord binding added AFTER this call on this builder, until the
    /// next `group` call; bindings added before any `group` have none. Hint lists carry it as
    /// [`ShortcutHint::group`](frust_core::ShortcutHint::group). Menu items are not grouped.
    pub fn group(mut self, name: impl Into<String>) -> Self {
        self.group = Some(name.into());
        self
    }

    /// Bind `chord` ([`Chord::parse`] syntax, e.g. `"Mod+K"`) in the
    /// [`ShortcutScope::Local`] tier, listed under `label` in shortcut hints.
    ///
    /// # Panics
    ///
    /// When `chord` does not parse; build a [`Chord`] and call [`Self::bind`] for a spec
    /// read at runtime.
    pub fn on(
        self,
        chord: &str,
        label: impl Into<String>,
        handler: impl Fn(&mut State) + 'static,
    ) -> Self {
        self.bind(parse(chord), label, ShortcutScope::Local, handler)
    }

    /// Like [`Self::on`], in the [`ShortcutScope::AppGlobal`] tier: tried after every local
    /// binding.
    ///
    /// # Panics
    ///
    /// When `chord` does not parse.
    pub fn global(
        self,
        chord: &str,
        label: impl Into<String>,
        handler: impl Fn(&mut State) + 'static,
    ) -> Self {
        self.bind(parse(chord), label, ShortcutScope::AppGlobal, handler)
    }

    /// Bind an already-built `chord` in `scope`.
    pub fn bind(
        self,
        chord: Chord,
        label: impl Into<String>,
        scope: ShortcutScope,
        handler: impl Fn(&mut State) + 'static,
    ) -> Self {
        self.push(chord, label, scope, Handler::Press(Rc::new(handler)))
    }

    /// Bind the native menu item `item` (e.g. `"file.open"`): `handler` runs when the item is
    /// activated, or when its chord is pressed. A nested wrapper binding the same id wins.
    pub fn on_menu(
        mut self,
        item: impl Into<String>,
        handler: impl Fn(&mut State) + 'static,
    ) -> Self {
        self.bindings.push(Binding {
            target: Target::Menu(item.into()),
            handler: Handler::Press(Rc::new(handler)),
        });
        self
    }

    /// Bind `chord` in the [`ShortcutScope::Local`] tier as a hold: `handler` gets `true` once
    /// when the chord goes down and `false` exactly once when it ends.
    ///
    /// - `false` also arrives when the window loses focus (the root cancels held keys).
    /// - Auto-repeat does not re-fire the handler; the repeat is still answered, so it falls to
    ///   no lower tier.
    /// - The chord needs a non-modifier key.
    /// - Release fires on the key's release even if a modifier was let go first.
    /// - `false` also arrives when the wrapper unmounts while held, or when no hold binding with
    ///   that chord and scope remains (dropped, turned into a press binding, or changed chord or
    ///   scope). It runs after the diff through [`BuildCtx::defer_final`], once.
    /// - Holds are matched by chord and scope, not position: inserting, removing or reordering
    ///   other bindings keeps a held hold held. A hold's identity is its chord and scope only, so
    ///   when the held binding goes away while another hold on the same chord and scope remains,
    ///   that binding takes over and receives the `false`.
    ///
    /// # Panics
    ///
    /// When `chord` does not parse; use [`Self::bind_hold`] for a spec read at runtime.
    pub fn on_hold(
        self,
        chord: &str,
        label: impl Into<String>,
        handler: impl Fn(&mut State, bool) + 'static,
    ) -> Self {
        self.bind_hold(parse(chord), label, ShortcutScope::Local, handler)
    }

    /// Like [`Self::on_hold`], in the [`ShortcutScope::AppGlobal`] tier.
    ///
    /// # Panics
    ///
    /// When `chord` does not parse.
    pub fn global_hold(
        self,
        chord: &str,
        label: impl Into<String>,
        handler: impl Fn(&mut State, bool) + 'static,
    ) -> Self {
        self.bind_hold(parse(chord), label, ShortcutScope::AppGlobal, handler)
    }

    /// Bind an already-built `chord` in `scope` as a hold; see [`Self::on_hold`].
    pub fn bind_hold(
        self,
        chord: Chord,
        label: impl Into<String>,
        scope: ShortcutScope,
        handler: impl Fn(&mut State, bool) + 'static,
    ) -> Self {
        self.push(chord, label, scope, Handler::Hold(Rc::new(handler)))
    }

    fn push(
        mut self,
        chord: Chord,
        label: impl Into<String>,
        scope: ShortcutScope,
        handler: Handler<State>,
    ) -> Self {
        self.bindings.push(Binding {
            target: Target::Chord {
                chord,
                label: label.into(),
                scope,
                group: self.group.clone(),
            },
            handler,
        });
        self
    }
}

/// Whether two targets listen for the same chord in the same scope; the label is display only.
fn same_key(old: &Target, new: &Target) -> bool {
    matches!(
        (old, new),
        (
            Target::Chord { chord: a, scope: sa, .. },
            Target::Chord { chord: b, scope: sb, .. },
        ) if a == b && sa == sb
    )
}

/// Whether a rebuilt slot may keep the id of the entry that sat there: a menu item keeps it by
/// position, a chord binding only while its chord and scope are unchanged.
fn keeps_id(old: &Target, new: &Target) -> bool {
    matches!((old, new), (Target::Menu(_), Target::Menu(_))) || same_key(old, new)
}

/// Pair each held hold in `old` with the hold binding that takes it over. Returns, per new slot,
/// the carried old index, plus the held holds left without a binding (they owe their `false`).
fn match_holds<State>(old: &[Entry], new: &[Binding<State>]) -> (Vec<Option<usize>>, Vec<usize>) {
    let is_hold = |b: &Binding<State>| matches!(b.handler, Handler::Hold(_));
    let mut carried: Vec<Option<usize>> = vec![None; new.len()];
    let held = |j: &usize| old[*j].handler.is_held();
    // Pass 1: a held hold whose own position still binds its chord and scope stays there.
    for j in (0..old.len()).filter(held) {
        if let Some(b) = new.get(j)
            && is_hold(b)
            && same_key(&old[j].target, &b.target)
        {
            carried[j] = Some(j);
        }
    }
    // Pass 2: the rest take the first unclaimed hold binding with their chord and scope.
    let mut owed = Vec::new();
    for j in (0..old.len()).filter(held) {
        if carried.get(j) == Some(&Some(j)) {
            continue;
        }
        let slot = new.iter().enumerate().position(|(i, b)| {
            carried[i].is_none() && is_hold(b) && same_key(&old[j].target, &b.target)
        });
        match slot {
            Some(i) => carried[i] = Some(j),
            None => owed.push(j),
        }
    }
    (carried, owed)
}

fn parse(spec: &str) -> Chord {
    Chord::parse(spec).unwrap_or_else(|err| panic!("invalid shortcut chord `{spec}`: {err}"))
}

/// One binding as the widget keeps it: its declaration (stable id) and erased handler.
struct Entry {
    id: ShortcutId,
    target: Target,
    handler: EntryHandler,
}

/// The erased handler; a hold also tracks whether its chord is down.
enum EntryHandler {
    Press(ErasedCallback),
    Hold {
        callback: ErasedArgCallback<bool>,
        held: bool,
    },
}

impl EntryHandler {
    fn is_held(&self) -> bool {
        matches!(self, Self::Hold { held: true, .. })
    }
}

/// Queue the owed `false` for `entry` when it is a held hold; anything else owes nothing.
fn defer_release<State: 'static>(entry: Entry, ctx: &mut BuildCtx<'_>) {
    if let EntryHandler::Hold {
        mut callback,
        held: true,
    } = entry.handler
    {
        ctx.defer_final::<State>(move |e| {
            callback(e, false);
            e.request_redraw();
        });
    }
}

/// The retained widget for a [`ShortcutsView`]: the child's widget plus its bindings.
pub struct ShortcutsWidget<W> {
    child: W,
    entries: Vec<Entry>,
}

impl<State: 'static> Binding<State> {
    /// An entry for this binding; a hold starts with `held` as given.
    fn entry(&self, id: ShortcutId, held: bool) -> Entry {
        Entry {
            id,
            target: self.target.clone(),
            handler: match &self.handler {
                Handler::Press(callback) => EntryHandler::Press(erase_callback(callback)),
                Handler::Hold(callback) => EntryHandler::Hold {
                    callback: erase_callback_arg(callback),
                    held,
                },
            },
        }
    }
}

impl<State: 'static, V: View<State>> View<State> for ShortcutsView<State, V> {
    type Element = ShortcutsWidget<V::Element>;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> Self::Element {
        let entries = self.bindings.iter();
        ShortcutsWidget {
            child: self.child.build(ctx),
            entries: entries
                .map(|b| b.entry(ShortcutId::next(), false))
                .collect(),
        }
    }

    /// A held hold stays at its own position when that binding has its chord and scope, else
    /// moves to the first unclaimed hold binding with them, and a held hold with none owes its
    /// `false`. Ids follow chord and scope: a carried slot takes the carried id, another slot
    /// keeps its position's id only while the binding there is the same one, and a held hold's
    /// id is never reused.
    fn rebuild(
        &self,
        prev: &Self,
        element: &mut Self::Element,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = self.child.rebuild(&prev.child, &mut element.child, ctx);
        let old = std::mem::take(&mut element.entries);
        let (carried, owed) = match_holds(&old, &self.bindings);
        let mut entries = Vec::with_capacity(self.bindings.len());
        for (i, binding) in self.bindings.iter().enumerate() {
            entries.push(match carried[i] {
                Some(j) => binding.entry(old[j].id, true),
                None => {
                    let reusable = old
                        .get(i)
                        .filter(|e| !e.handler.is_held() && keeps_id(&e.target, &binding.target));
                    binding.entry(reusable.map_or_else(ShortcutId::next, |e| e.id), false)
                }
            });
        }
        let moved = entries.len() != old.len()
            || entries.iter().zip(&old).any(|(new, old)| new.id != old.id);
        let retargeted = entries
            .iter()
            .map(|e| &e.target)
            .ne(old.iter().map(|e| &e.target));
        for (j, entry) in old.into_iter().enumerate() {
            if owed.contains(&j) {
                defer_release::<State>(entry, ctx);
            }
        }
        element.entries = entries;
        if moved || retargeted {
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut Self::Element, ctx: &mut BuildCtx<'_>) {
        for entry in std::mem::take(&mut element.entries) {
            defer_release::<State>(entry, ctx);
        }
        self.child.teardown(&mut element.child, ctx);
    }

    fn message(&self, element: &mut Self::Element, state: &mut State) {
        self.child.message(&mut element.child, state);
    }
}

impl<W: Widget> Widget for ShortcutsWidget<W> {
    fn baseline(&self) -> Option<f64> {
        self.child.baseline()
    }

    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.child.layout(ctx, bc)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        for entry in &self.entries {
            match &entry.target {
                Target::Chord {
                    chord,
                    label,
                    scope,
                    group,
                } => ctx.register_shortcut(ShortcutDecl {
                    id: entry.id,
                    chord: chord.clone(),
                    label: label.clone(),
                    scope: *scope,
                    group: group.clone(),
                }),
                Target::Menu(item) => ctx.register_menu_handler(entry.id, item),
            }
        }
        self.child.paint(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Shortcut(id) => {
                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == *id) {
                    match &mut entry.handler {
                        EntryHandler::Press(callback) => callback(ctx),
                        EntryHandler::Hold { callback, held } => {
                            if !*held {
                                *held = true;
                                callback(ctx, true);
                            }
                        }
                    }
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
            }
            InputEvent::ShortcutReleased(id) => {
                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == *id)
                    && let EntryHandler::Hold { callback, held } = &mut entry.handler
                {
                    if *held {
                        *held = false;
                        callback(ctx, false);
                        ctx.request_redraw();
                    }
                    return EventResult::Ignored;
                }
            }
            _ => {}
        }
        self.child.event(ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    /// The child's name: the wrapper adds bindings, never a tree element of its own.
    fn type_name(&self) -> &'static str {
        self.child.type_name()
    }

    /// The child's layout report, so a wrapped text stays visible.
    fn inspect_detail(&self) -> Option<InspectDetail> {
        self.child.inspect_detail()
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.child.visit_children(visitor);
    }

    fn is_focusable(&self) -> bool {
        self.child.is_focusable()
    }

    fn hit_test_self(&self) -> bool {
        self.child.hit_test_self()
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.child.visit_focus_children(visitor);
    }

    fn as_sliver(&mut self) -> Option<&mut dyn SliverWidget> {
        self.child.as_sliver()
    }
}

/// Whether the widget holds focus and `event` is an activation key (see [`KeyEvent::is_activation`]).
pub(crate) fn activation(ctx: &EventCtx, event: &InputEvent) -> bool {
    ctx.has_focus() && matches!(event, InputEvent::Key(key) if key.is_activation())
}

/// Whether a primary press may claim focus: only a mouse contact does. A touch tap activates
/// the control but leaves focus alone, so a focused text field keeps its session and keyboard.
pub(crate) fn press_claims_focus(ctx: &EventCtx) -> bool {
    ctx.pointer_id().source == PointerSource::Mouse
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::cell::Cell;

    use frust_core::{
        DiscardScene, FrameTime, Key, KeyEvent, Modifiers, NamedKey, RenderRoot, ShortcutHint,
    };
    use frust_text::TextContext;

    use super::*;
    use crate::{FlexView, IndexedStack, button, column, either, text};

    #[derive(Default)]
    struct App {
        opened: u32,
        closed: u32,
        holds: Vec<bool>,
        other: Vec<bool>,
    }

    fn key(key: Key, modifiers: Modifiers) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key,
            modifiers,
            repeat: false,
        })
    }

    fn key_up(c: &str) -> InputEvent {
        let InputEvent::Key(event) = ctrl(c) else {
            unreachable!()
        };
        InputEvent::KeyUp(event)
    }

    fn repeat(c: &str) -> InputEvent {
        let InputEvent::Key(event) = ctrl(c) else {
            unreachable!()
        };
        InputEvent::Key(KeyEvent {
            repeat: true,
            ..event
        })
    }

    fn holding() -> ShortcutsView<App, crate::TextView> {
        shortcuts(text("body")).on_hold("Ctrl+K", "Compare", |app: &mut App, held| {
            app.holds.push(held);
        })
    }

    fn ctrl(c: &str) -> InputEvent {
        let modifiers = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        key(Key::Character(c.to_string()), modifiers)
    }

    fn frame<V: View<App>>(root: &mut RenderRoot<App, V>, logic: &mut impl FnMut(&mut App) -> V) {
        frame_in(root, logic, &mut App::default());
    }

    /// A frame over the caller's state, so a final callback's effect is visible to the test.
    fn frame_in<V: View<App>>(
        root: &mut RenderRoot<App, V>,
        logic: &mut impl FnMut(&mut App) -> V,
        state: &mut App,
    ) {
        root.rebuild(logic, state);
        root.layout_with_text(
            Size::new(300.0, 300.0),
            &mut TextContext::new() as &mut dyn Any,
        );
        root.paint(&mut DiscardScene, FrameTime::ZERO);
    }

    fn labels(root: &RenderRoot<App, impl View<App>>) -> Vec<String> {
        root.shortcut_hints(|_| true)
            .into_iter()
            .map(|hint| hint.label)
            .collect()
    }

    fn bound() -> ShortcutsView<App, crate::TextView> {
        shortcuts(text("body"))
            .on("Ctrl+K", "Open", |app: &mut App| app.opened += 1)
            .global("Ctrl+J", "Close", |app: &mut App| app.closed += 1)
    }

    #[test]
    fn a_shortcut_delivery_runs_only_its_own_handler() {
        let mut counter = 0u64;
        let view = bound();
        let mut widget = view.build(&mut BuildCtx::new(&mut counter));
        let (open, close) = (widget.entries[0].id, widget.entries[1].id);
        let mut app = App::default();
        let deliver = |widget: &mut ShortcutsWidget<_>, app: &mut App, id| {
            let state: &mut dyn Any = app;
            let mut ctx = EventCtx::new(state, kurbo::Point::ZERO, Size::new(10.0, 10.0));
            widget.event(&mut ctx, &InputEvent::Shortcut(id))
        };
        assert_eq!(deliver(&mut widget, &mut app, open), EventResult::Handled);
        assert_eq!(deliver(&mut widget, &mut app, close), EventResult::Handled);
        assert_eq!((app.opened, app.closed), (1, 1));
        let foreign = ShortcutId::next();
        assert_eq!(
            deliver(&mut widget, &mut app, foreign),
            EventResult::Ignored
        );
        assert_eq!((app.opened, app.closed), (1, 1), "another id is not ours");
    }

    #[test]
    fn a_pressed_chord_fires_its_handler_and_hints_list_the_bindings() {
        let mut root: RenderRoot<App, FlexView<App>> = RenderRoot::new();
        let mut logic = |_: &mut App| column().child(bound());
        frame(&mut root, &mut logic);
        let hints = root.shortcut_hints(|_| true);
        assert_eq!(
            hints[0],
            ShortcutHint {
                chord: Chord::parse("Ctrl+K").unwrap(),
                label: "Open".to_string(),
                scope: ShortcutScope::Local,
                group: None,
            }
        );
        assert_eq!(hints[1].scope, ShortcutScope::AppGlobal);
        assert_eq!(
            hints[1].chord.display(),
            Chord::parse("Ctrl+J").unwrap().display()
        );

        let mut app = App::default();
        assert!(root.event(&mut app, &ctrl("k")).handled);
        assert!(root.event(&mut app, &ctrl("j")).handled);
        assert!(
            !root.event(&mut app, &ctrl("x")).handled,
            "an unbound chord"
        );
        assert_eq!((app.opened, app.closed), (1, 1));
    }

    fn groups(root: &RenderRoot<App, impl View<App>>) -> Vec<Option<String>> {
        root.shortcut_hints(|_| true)
            .into_iter()
            .map(|hint| hint.group)
            .collect()
    }

    #[test]
    fn group_applies_to_later_bindings_and_a_second_group_switches() {
        let mut root: RenderRoot<App, FlexView<App>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            column().child(
                shortcuts(text("body"))
                    .on("Ctrl+A", "Before", |_: &mut App| {})
                    .group("Panes")
                    .on("Ctrl+B", "One", |_: &mut App| {})
                    .global("Ctrl+C", "Two", |_: &mut App| {})
                    .group("Tabs")
                    .on("Ctrl+D", "Three", |_: &mut App| {}),
            )
        };
        frame(&mut root, &mut logic);
        let some = |s: &str| Some(s.to_string());
        assert_eq!(
            groups(&root),
            [None, some("Panes"), some("Panes"), some("Tabs")]
        );
    }

    #[test]
    fn changing_only_a_group_changes_the_hint_set() {
        let mut root: RenderRoot<App, FlexView<App>> = RenderRoot::new();
        let name = Cell::new("Panes");
        let mut logic = |_: &mut App| {
            column().child(shortcuts(text("body")).group(name.get()).on(
                "Ctrl+A",
                "One",
                |_: &mut App| {},
            ))
        };
        frame(&mut root, &mut logic);
        let before = root.shortcut_hints(|_| true);
        name.set("Tabs");
        frame(&mut root, &mut logic);
        let after = root.shortcut_hints(|_| true);
        assert_eq!(before.len(), 1);
        assert_ne!(before, after, "the group alone differs");
        assert_eq!(after[0].group.as_deref(), Some("Tabs"));
    }

    #[test]
    fn an_unmounted_wrapper_declares_nothing() {
        let shown = Cell::new(true);
        let mut root = RenderRoot::new();
        let mut logic = |_: &mut App| either(shown.get(), bound, || text("gone"));
        frame(&mut root, &mut logic);
        assert_eq!(labels(&root), ["Open", "Close"]);

        shown.set(false);
        frame(&mut root, &mut logic);
        assert!(labels(&root).is_empty(), "nothing declared after unmount");
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        assert_eq!(app.opened, 0);
    }

    #[test]
    fn a_nested_binding_wins_its_tier_and_rebuilds_keep_ids() {
        let mut root: RenderRoot<App, ShortcutsView<App, ShortcutsView<App, crate::TextView>>> =
            RenderRoot::new();
        let inner_label = Cell::new("Inner");
        let mut logic = |_: &mut App| {
            let inner =
                shortcuts(text("x")).on("Ctrl+K", inner_label.get(), |a: &mut App| a.closed += 1);
            shortcuts(inner).on("Ctrl+K", "Outer", |a: &mut App| a.opened += 1)
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        assert_eq!(
            (app.opened, app.closed),
            (0, 1),
            "the inner declaration is newer"
        );

        let id = |root: &RenderRoot<App, _>| {
            let pod = root.tree().pod(root.root_id().unwrap()).unwrap();
            let widget = (pod.widget() as &dyn Any)
                .downcast_ref::<ShortcutsWidget<ShortcutsWidget<crate::TextWidget>>>();
            widget.unwrap().child.entries[0].id
        };
        let before = id(&root);
        inner_label.set("Renamed");
        frame(&mut root, &mut logic);
        assert_eq!(id(&root), before, "a rebuild keeps the binding's id");
        assert_eq!(labels(&root), ["Outer", "Renamed"]);
    }

    #[test]
    fn rebuild_reports_paint_only_when_a_declaration_changes() {
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev = bound();
        let mut widget = prev.build(&mut ctx);
        let same = bound();
        assert_eq!(
            same.rebuild(&prev, &mut widget, &mut ctx),
            ChangeFlags::NONE
        );
        let more = bound().on("Ctrl+L", "Third", |_: &mut App| {});
        assert!(more.rebuild(&same, &mut widget, &mut ctx).needs_paint());
        assert_eq!(widget.entries.len(), 3);
        let fewer = shortcuts(text("body")).on("Ctrl+K", "Open", |_: &mut App| {});
        assert!(fewer.rebuild(&more, &mut widget, &mut ctx).needs_paint());
        assert_eq!(widget.entries.len(), 1);
    }

    #[test]
    fn focus_queries_forward_to_the_child() {
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let wrapped = shortcuts(button::<App, _>("Go", |_| {})).on("Ctrl+K", "k", |_| {});
        assert!(wrapped.build(&mut ctx).is_focusable());
        assert!(!bound().build(&mut ctx).is_focusable());
        let stack = IndexedStack(Some(0), (text("a"), text("b")));
        let widget = shortcuts::<App, _>(stack).build(&mut ctx);
        let (mut all, mut focus) = (0, 0);
        widget.visit_children(&mut |_| all += 1);
        widget.visit_focus_children(&mut |_| focus += 1);
        assert_eq!(
            (all, focus),
            (2, 1),
            "the stack's narrowing survives the wrapper"
        );
    }

    #[test]
    fn tab_reaches_a_wrapped_control_and_its_keys_pass_through() {
        let mut root: RenderRoot<App, FlexView<App>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            let go = button::<App, _>("Go", |app: &mut App| app.opened += 1);
            column().child(shortcuts(go).on("Ctrl+K", "k", |app: &mut App| app.closed += 1))
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(
            &mut app,
            &key(Key::Named(NamedKey::Tab), Modifiers::default()),
        );
        assert!(
            root.is_focus_active(),
            "the wrapper's pod is the button's stop"
        );
        root.event(
            &mut app,
            &key(Key::Character(" ".into()), Modifiers::default()),
        );
        root.event(&mut app, &ctrl("k"));
        assert_eq!((app.opened, app.closed), (1, 1));
    }

    #[test]
    #[should_panic(expected = "invalid shortcut chord `F25`")]
    fn an_unparsable_chord_panics_naming_it() {
        let _ = shortcuts::<App, _>(text("x")).on("F25", "Rename", |_| {});
    }

    #[test]
    fn a_hold_binding_reports_true_on_press_and_false_on_key_up() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| holding();
        frame(&mut root, &mut logic);
        let mut app = App::default();
        assert!(root.event(&mut app, &ctrl("k")).handled);
        assert_eq!(app.holds, [true]);
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.holds, [true, false]);
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.holds, [true, false], "a second release is dropped");
    }

    #[test]
    fn a_hold_binding_ignores_auto_repeat_but_answers_it() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| holding();
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        let repeated = root.event(&mut app, &repeat("k"));
        assert!(repeated.handled, "the repeat is answered");
        root.event(&mut app, &repeat("k"));
        assert_eq!(app.holds, [true], "the handler ran once");
    }

    #[test]
    fn cancel_held_keys_reports_false_once() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| holding();
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        root.cancel_held_keys(&mut app);
        root.cancel_held_keys(&mut app);
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.holds, [true, false]);
    }

    #[test]
    fn a_hold_binding_survives_a_rebuild_while_held() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| holding();
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        frame(&mut root, &mut logic);
        root.event(&mut app, &repeat("k"));
        assert_eq!(app.holds, [true], "the held flag survived the rebuild");
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.holds, [true, false]);
    }

    #[test]
    fn a_held_hold_binding_keeps_its_flag_when_only_the_label_changes() {
        let label = Cell::new("Compare");
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            shortcuts(text("body")).on_hold("Ctrl+K", label.get(), |app: &mut App, held| {
                app.holds.push(held);
            })
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        label.set("Compare again");
        frame(&mut root, &mut logic);
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.holds, [true, false], "the release reaches the handler");
    }

    #[test]
    fn a_hold_binding_that_moves_into_a_held_slot_does_not_inherit_the_flag() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let both = std::cell::Cell::new(true);
        let mut logic = |_: &mut App| {
            let view = shortcuts(text("body"));
            let view = if both.get() {
                view.on_hold("Ctrl+K", "A", |app: &mut App, held| {
                    app.opened += u32::from(held);
                    app.closed += u32::from(!held);
                })
            } else {
                view
            };
            view.on_hold("Ctrl+J", "B", |app: &mut App, held| app.holds.push(held))
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        assert_eq!(app.opened, 1, "A is held");
        both.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(app.closed, 1, "A's removal reports false once");
        // A's release is delivered by A's recorded id, which B now holds by position; B was
        // never pressed, so it gets nothing.
        root.event(&mut app, &key_up("k"));
        assert!(app.holds.is_empty(), "A's release never reaches B");
        assert_eq!(app.closed, 1);
        root.event(&mut app, &ctrl("j"));
        assert_eq!(app.holds, [true], "B reports its own press");
    }

    #[test]
    fn a_held_binding_reports_false_when_its_wrapper_unmounts() {
        let shown = Cell::new(true);
        let mut root = RenderRoot::new();
        let mut logic = |_: &mut App| either(shown.get(), holding, || text("gone"));
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        shown.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(app.holds, [true, false]);
    }

    #[test]
    fn a_held_binding_dropped_from_the_list_reports_false_once() {
        let both = Cell::new(true);
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            let view = shortcuts(text("body"));
            let view = if both.get() {
                view.on_hold("Ctrl+K", "A", |app: &mut App, held| app.holds.push(held))
            } else {
                view
            };
            view.on("Ctrl+J", "B", |app: &mut App| app.opened += 1)
        };
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        both.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(app.holds, [true, false]);
    }

    #[test]
    fn a_held_binding_dropped_from_the_tail_of_the_list_reports_false_once() {
        let both = Cell::new(true);
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            let view = shortcuts(text("body")).on("Ctrl+J", "B", |app: &mut App| app.opened += 1);
            if both.get() {
                view.on_hold("Ctrl+K", "A", |app: &mut App, held| app.holds.push(held))
            } else {
                view
            }
        };
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        both.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(app.holds, [true, false]);
        assert_eq!(app.opened, 0);
    }

    #[test]
    fn a_held_binding_replaced_by_a_press_binding_reports_false_once() {
        let press = Cell::new(false);
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            let view = shortcuts(text("body"));
            if press.get() {
                view.on("Ctrl+K", "A", |app: &mut App| app.opened += 1)
            } else {
                view.on_hold("Ctrl+K", "A", |app: &mut App, held| app.holds.push(held))
            }
        };
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        press.set(true);
        frame_in(&mut root, &mut logic, &mut app);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(app.holds, [true, false]);
    }

    /// A wrapper whose bindings vary by `layout`: 0 holds Ctrl+K alone, 1 puts a Ctrl+L press
    /// binding ahead of it, 2 puts a Ctrl+L press and a Ctrl+J hold ahead of it, 3 holds Ctrl+K
    /// then Ctrl+J, 4 holds the same two in the opposite order.
    fn varied(layout: u8) -> ShortcutsView<App, crate::TextView> {
        let hold_k = |v: ShortcutsView<App, crate::TextView>| {
            v.on_hold("Ctrl+K", "K", |app: &mut App, held| app.holds.push(held))
        };
        let hold_j = |v: ShortcutsView<App, crate::TextView>| {
            v.on_hold("Ctrl+J", "J", |app: &mut App, held| {
                app.opened += u32::from(held);
                app.closed += u32::from(!held);
            })
        };
        let view = shortcuts(text("body"));
        match layout {
            0 => hold_k(view),
            1 => hold_k(view.on("Ctrl+L", "L", |_: &mut App| {})),
            2 => hold_k(hold_j(view.on("Ctrl+L", "L", |_: &mut App| {}))),
            3 => hold_j(hold_k(view)),
            4 => hold_k(hold_j(view)),
            _ => unreachable!("no layout {layout}"),
        }
    }

    type Root = RenderRoot<App, ShortcutsView<App, crate::TextView>>;

    /// Press Ctrl+K under layout `from`, rebuild to layout `to`, then release; returns the app
    /// and the root, still mounted at layout `to`.
    fn hold_across(from: u8, to: u8) -> (App, Root) {
        let layout = Cell::new(from);
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| varied(layout.get());
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        layout.set(to);
        frame_in(&mut root, &mut logic, &mut app);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(app.holds, [true], "the rebuild reports nothing");
        root.event(&mut app, &repeat("k"));
        assert_eq!(app.holds, [true], "a repeat does not report true again");
        root.event(&mut app, &key_up("k"));
        root.event(&mut app, &key_up("k"));
        (app, root)
    }

    #[test]
    fn inserting_a_binding_ahead_of_a_held_hold_keeps_it_held() {
        assert_eq!(hold_across(0, 1).0.holds, [true, false]);
        assert_eq!(hold_across(0, 2).0.holds, [true, false]);
    }

    #[test]
    fn removing_a_binding_ahead_of_a_held_hold_keeps_it_held() {
        assert_eq!(hold_across(1, 0).0.holds, [true, false]);
        assert_eq!(hold_across(2, 1).0.holds, [true, false]);
    }

    #[test]
    fn swapping_two_holds_while_one_is_held_keeps_the_hold() {
        let (mut app, mut root) = hold_across(3, 4);
        assert_eq!(app.holds, [true, false]);
        assert_eq!(
            (app.opened, app.closed),
            (0, 0),
            "the other hold is untouched"
        );
        root.event(&mut app, &ctrl("j"));
        root.event(&mut app, &key_up("j"));
        assert_eq!(
            (app.opened, app.closed),
            (1, 1),
            "the other hold reports once"
        );
        assert_eq!(app.holds, [true, false], "and the first one is left alone");
    }

    #[test]
    fn a_held_hold_that_becomes_a_press_binding_or_changes_chord_reports_false_once() {
        let mode = Cell::new(0u8);
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            let view = shortcuts(text("body"));
            match mode.get() {
                0 => view.on_hold("Ctrl+K", "K", |app: &mut App, held| app.holds.push(held)),
                1 => view.on("Ctrl+K", "K", |app: &mut App| app.opened += 1),
                _ => view.on_hold("Ctrl+M", "M", |app: &mut App, held| app.holds.push(held)),
            }
        };
        for target in [1u8, 2] {
            mode.set(0);
            let mut app = App::default();
            frame_in(&mut root, &mut logic, &mut app);
            root.event(&mut app, &ctrl("k"));
            mode.set(target);
            frame_in(&mut root, &mut logic, &mut app);
            frame_in(&mut root, &mut logic, &mut app);
            root.event(&mut app, &key_up("k"));
            assert_eq!(app.holds, [true, false], "mode {target}");
        }
    }

    /// Two holds on Ctrl+K: A logs to `holds`, B to `other`; B is declared last and so wins.
    fn twin_holds(both: bool) -> ShortcutsView<App, crate::TextView> {
        let view = shortcuts(text("body"))
            .on_hold("Ctrl+K", "A", |app: &mut App, held| app.holds.push(held));
        if both {
            view.on_hold("Ctrl+K", "B", |app: &mut App, held| app.other.push(held))
        } else {
            view
        }
    }

    #[test]
    fn two_holds_on_one_chord_release_to_the_handler_that_was_pressed() {
        let mut root: Root = RenderRoot::new();
        let mut logic = |_: &mut App| twin_holds(true);
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        assert_eq!((&app.holds[..], &app.other[..]), (&[][..], &[true][..]));
        frame_in(&mut root, &mut logic, &mut app);
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &key_up("k"));
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.other, [true, false], "B got the press and the release");
        assert!(app.holds.is_empty(), "A got nothing");
    }

    #[test]
    fn a_dropped_held_hold_hands_the_chord_to_the_surviving_hold() {
        let both = Cell::new(true);
        let mut root: Root = RenderRoot::new();
        let mut logic = |_: &mut App| twin_holds(both.get());
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        both.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        assert!(app.holds.is_empty(), "the survivor is told only on release");
        root.event(&mut app, &key_up("k"));
        root.event(&mut app, &key_up("k"));
        assert_eq!(
            app.other,
            [true],
            "the dropped hold never hears the release"
        );
        assert_eq!(
            app.holds,
            [false],
            "the survivor takes over and gets the false"
        );
    }

    #[test]
    fn a_held_hold_that_changes_chord_does_not_pass_its_id_to_the_new_chord() {
        let m = Cell::new(false);
        let mut root: Root = RenderRoot::new();
        let mut logic = |_: &mut App| {
            let view = shortcuts(text("body"));
            if m.get() {
                view.on_hold("Ctrl+M", "M", |app: &mut App, held| app.other.push(held))
            } else {
                view.on_hold("Ctrl+K", "K", |app: &mut App, held| app.holds.push(held))
            }
        };
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        m.set(true);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(
            app.holds,
            [true, false],
            "K reports false once at the rebuild"
        );
        root.event(&mut app, &ctrl("m"));
        assert_eq!(app.other, [true]);
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.other, [true], "K's release does not reach M");
        root.event(&mut app, &key_up("m"));
        assert_eq!(app.other, [true, false]);
        assert_eq!(app.holds, [true, false]);
    }

    #[test]
    fn a_dropped_held_hold_does_not_hand_its_slot_to_a_shifted_hold() {
        let k = Cell::new(true);
        let mut root: Root = RenderRoot::new();
        let mut logic = |_: &mut App| {
            let view = shortcuts(text("body"));
            let view = if k.get() {
                view.on_hold("Ctrl+K", "K", |app: &mut App, held| app.holds.push(held))
            } else {
                view
            };
            view.on_hold("Ctrl+J", "J", |app: &mut App, held| app.other.push(held))
        };
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        k.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        assert_eq!(app.holds, [true, false], "K reports false once");
        root.event(&mut app, &key_up("k"));
        assert!(app.other.is_empty(), "K's release does not reach J");
        root.event(&mut app, &ctrl("j"));
        root.event(&mut app, &key_up("j"));
        assert_eq!(app.other, [true, false]);
        assert_eq!(app.holds, [true, false]);
    }

    fn ids(widget: &ShortcutsWidget<crate::TextWidget>) -> Vec<ShortcutId> {
        widget.entries.iter().map(|e| e.id).collect()
    }

    #[test]
    fn an_unchanged_rebuild_keeps_ids_and_flags_and_does_not_repaint() {
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev = twin_holds(true);
        let mut widget = prev.build(&mut ctx);
        let EntryHandler::Hold { held, .. } = &mut widget.entries[1].handler else {
            unreachable!()
        };
        *held = true;
        let before = ids(&widget);
        let same = twin_holds(true);
        assert_eq!(
            same.rebuild(&prev, &mut widget, &mut ctx),
            ChangeFlags::NONE
        );
        assert_eq!(ids(&widget), before);
        let flags: Vec<bool> = widget.entries.iter().map(|e| e.handler.is_held()).collect();
        assert_eq!(flags, [false, true]);
    }

    #[test]
    fn a_rebuild_that_moves_a_held_id_repaints() {
        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev = varied(3);
        let mut widget = prev.build(&mut ctx);
        let EntryHandler::Hold { held, .. } = &mut widget.entries[0].handler else {
            unreachable!()
        };
        *held = true;
        let before = ids(&widget);
        let next = varied(4);
        assert!(next.rebuild(&prev, &mut widget, &mut ctx).needs_paint());
        let after = ids(&widget);
        assert_eq!(after[1], before[0], "the held hold keeps its id");
        assert_ne!(after[0], before[0], "and no other slot takes it");
    }

    #[test]
    fn a_key_up_after_the_unmount_reports_nothing_more() {
        let shown = Cell::new(true);
        let mut root = RenderRoot::new();
        let mut logic = |_: &mut App| either(shown.get(), holding, || text("gone"));
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &ctrl("k"));
        shown.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        root.event(&mut app, &key_up("k"));
        root.cancel_held_keys(&mut app);
        assert_eq!(app.holds, [true, false]);
    }

    #[test]
    fn an_unheld_binding_removed_reports_nothing() {
        let shown = Cell::new(true);
        let mut root = RenderRoot::new();
        let mut logic = |_: &mut App| either(shown.get(), holding, || text("gone"));
        let mut app = App::default();
        frame_in(&mut root, &mut logic, &mut app);
        shown.set(false);
        frame_in(&mut root, &mut logic, &mut app);
        assert!(app.holds.is_empty());
    }

    #[test]
    fn a_press_binding_ignores_a_release_and_still_refires_on_repeat() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        let mut logic = |_: &mut App| {
            shortcuts(text("body")).on("Ctrl+K", "Open", |app: &mut App| app.opened += 1)
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        root.event(&mut app, &repeat("k"));
        root.event(&mut app, &key_up("k"));
        assert_eq!(
            app.opened, 2,
            "press and repeat each fire; release does not"
        );
    }

    #[test]
    fn a_release_for_another_id_is_forwarded_and_ignored() {
        let mut counter = 0u64;
        let mut widget = holding().build(&mut BuildCtx::new(&mut counter));
        let mut app = App::default();
        let mut deliver = |widget: &mut ShortcutsWidget<_>, event: InputEvent| {
            let state: &mut dyn Any = &mut app;
            let mut ctx = EventCtx::new(state, kurbo::Point::ZERO, Size::new(10.0, 10.0));
            widget.event(&mut ctx, &event)
        };
        let own = widget.entries[0].id;
        let foreign = ShortcutId::next();
        let released = InputEvent::ShortcutReleased(foreign);
        assert_eq!(deliver(&mut widget, released), EventResult::Ignored);
        let released = InputEvent::ShortcutReleased(own);
        assert_eq!(deliver(&mut widget, released), EventResult::Ignored);
        assert!(app.holds.is_empty(), "no release without a press");
    }

    #[test]
    fn a_hold_inside_an_indexed_stack_is_released_after_its_tab_is_hidden() {
        let tab = Cell::new(0usize);
        let mut root = RenderRoot::new();
        let mut logic = |_: &mut App| IndexedStack(Some(tab.get()), (holding(), text("other")));
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.event(&mut app, &ctrl("k"));
        tab.set(1);
        frame(&mut root, &mut logic);
        root.event(&mut app, &key_up("k"));
        assert_eq!(app.holds, [true, false]);
    }

    #[test]
    #[should_panic(expected = "invalid shortcut chord `F25`")]
    fn on_hold_panics_on_a_bad_chord() {
        let _ = shortcuts::<App, _>(text("x")).on_hold("F25", "Rename", |_, _| {});
    }

    fn command(id: &str, chord: Option<&str>) -> frust_core::MenuCommand {
        frust_core::MenuCommand {
            id: id.into(),
            label: id.to_string(),
            chord: chord.map(parse),
            enabled: true,
            native: false,
        }
    }

    fn menu_id(root: &RenderRoot<App, ShortcutsView<App, crate::TextView>>) -> ShortcutId {
        let pod = root.tree().pod(root.root_id().unwrap()).unwrap();
        let widget =
            (pod.widget() as &dyn Any).downcast_ref::<ShortcutsWidget<crate::TextWidget>>();
        widget.unwrap().entries[0].id
    }

    #[test]
    fn on_menu_runs_its_handler_for_a_pointer_activation() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", None)]);
        let mut logic = |_: &mut App| {
            shortcuts(text("body")).on_menu("file.open", |app: &mut App| app.opened += 1)
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        let outcome =
            root.activate_menu_item(&mut app, "file.open", frust_core::MenuTrigger::Pointer);
        assert!(outcome.handled);
        assert_eq!(app.opened, 1);
        let outcome =
            root.activate_menu_item(&mut app, "file.nope", frust_core::MenuTrigger::Pointer);
        assert!(!outcome.handled);
        assert_eq!(app.opened, 1);
    }

    #[test]
    fn on_menu_runs_once_for_a_non_native_chord_press() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", Some("Ctrl+O"))]);
        let mut logic = |_: &mut App| {
            shortcuts(text("body")).on_menu("file.open", |app: &mut App| app.opened += 1)
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        assert!(root.event(&mut app, &ctrl("o")).handled);
        assert_eq!(app.opened, 1, "the chord press fires the item once");
    }

    #[test]
    fn a_nested_on_menu_wins_over_an_enclosing_one() {
        let mut root: RenderRoot<App, ShortcutsView<App, ShortcutsView<App, crate::TextView>>> =
            RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", None)]);
        let mut logic = |_: &mut App| {
            let inner = shortcuts(text("x")).on_menu("file.open", |a: &mut App| a.closed += 1);
            shortcuts(inner).on_menu("file.open", |a: &mut App| a.opened += 1)
        };
        frame(&mut root, &mut logic);
        let mut app = App::default();
        root.activate_menu_item(&mut app, "file.open", frust_core::MenuTrigger::Pointer);
        assert_eq!(
            (app.opened, app.closed),
            (0, 1),
            "the inner declaration is newer"
        );
    }

    #[test]
    fn on_menu_ids_survive_a_rebuild_and_a_changed_id_repaints() {
        let mut root: RenderRoot<App, ShortcutsView<App, crate::TextView>> = RenderRoot::new();
        root.set_menu_commands(vec![command("file.open", None), command("file.save", None)]);
        let item = Cell::new("file.open");
        let mut logic =
            |_: &mut App| shortcuts(text("body")).on_menu(item.get(), |a: &mut App| a.opened += 1);
        frame(&mut root, &mut logic);
        let before = menu_id(&root);
        frame(&mut root, &mut logic);
        assert_eq!(menu_id(&root), before, "a rebuild keeps the id");

        let mut counter = 0u64;
        let mut ctx = BuildCtx::new(&mut counter);
        let prev = shortcuts(text("body")).on_menu("a", |_: &mut App| {});
        let mut widget = prev.build(&mut ctx);
        let same = shortcuts(text("body")).on_menu("a", |_: &mut App| {});
        assert_eq!(
            same.rebuild(&prev, &mut widget, &mut ctx),
            ChangeFlags::NONE
        );
        let other = shortcuts(text("body")).on_menu("b", |_: &mut App| {});
        assert!(other.rebuild(&same, &mut widget, &mut ctx).needs_paint());

        item.set("file.save");
        frame(&mut root, &mut logic);
        assert_eq!(menu_id(&root), before);
        let mut app = App::default();
        root.activate_menu_item(&mut app, "file.open", frust_core::MenuTrigger::Pointer);
        assert_eq!(app.opened, 0, "the old id no longer has a handler");
        root.activate_menu_item(&mut app, "file.save", frust_core::MenuTrigger::Pointer);
        assert_eq!(app.opened, 1);
    }
}
