//! The Frust-drawn alert: what [`show_alert`](super::show_alert) presents on
//! the targets with no native alert (desktop Linux, Windows, web), behind the
//! `frust-api` feature. The app places
//! [`native_sheet_host`](super::view_sheet::native_sheet_host) once; without
//! it the call stays [`PresentError::Unsupported`] and one warning is logged.
//!
//! # Request and wake
//!
//! One process-wide slot ([`DRAWN`], a `Mutex` never held across a callback or
//! a signal write) holds the pending request and a signal owned by the placed
//! host. The host reads that signal while the tree is rebuilt, so the shell's
//! tracked rebuild scope subscribes to it; every request and every resolution
//! writes it, which dirties that scope and wakes the frame loop on every shell,
//! the web one included. `frust::texture::request_frame` is called beside it
//! for the shells that honour an owed frame. Both are legal from an event
//! handler or a UI-thread task, where requests are made.
//!
//! # The layer
//!
//! The host keeps the dialog in a pod of its own beside the app's child and
//! registers it from its paint as a modal overlay entry, so it draws above the
//! whole tree and the root gives it what a modal gets: Tab stays on the
//! dialog's buttons, the page's shortcuts are masked, a declined Escape comes
//! to it, and focus returns to its previous holder when it closes.
//!
//! The entry covers nothing until the pointer has moved or pressed once: until
//! then the pointer travels the main tree to the host, which hands it to the
//! dialog alone. A hover over the page ends only on such a main-tree pass,
//! because a pointer consumed by a floated surface leaves the hover link where
//! it was. From then on the entry covers the window, above any surface the
//! page floated.
//!
//! The accessibility tree holds the dialog and not the app's child while the
//! dialog is up.
//!
//! # Behaviour
//!
//! It answers as the macOS arm does where the two can agree: Escape resolves
//! the `Cancel`-role action's id (and does nothing without one), `dismiss`
//! resolves [`AlertOutcome::Dismissed`], and
//! [`AlertSpec::cancelable`] and [`AlertSpec::anchor`] are not read.
//! [`AlertStyle::ActionSheet`](super::AlertStyle::ActionSheet) draws the same
//! centred dialog as [`AlertStyle::Alert`](super::AlertStyle::Alert).
//!
//! It differs from the macOS arm, which gives Return to the first button added
//! (to none when that is the `Cancel` one), in these:
//!
//! - A press on the barrier behaves as Escape.
//! - The default action is the first with [`ActionRole::Default`].
//! - Focus starts on the default action; without one, on the `Cancel`-role
//!   action; without that, on the first action that is not
//!   [`ActionRole::Destructive`]; else on the first.
//! - Enter and Space take the focused button, whichever it is. Enter takes the
//!   default action also while no button is focused; a held or repeated Enter
//!   takes nothing. With no button focused the key arrives as a shortcut, which
//!   does not say whether it is a repeat, so that path answers on the release of
//!   a press that was delivered once.
//!
//! # Native controls
//!
//! In the default composition mode native controls are drawn above Frust
//! content. That cannot affect this alert, which is drawn only where no native
//! alert exists (desktop Linux, Windows, web); anything drawn this way on a
//! target that composites native controls would sit beneath them.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use frust::authoring::{
    Chord, OverlayKey, ShortcutDecl, ShortcutId, ShortcutScope, ThemeTextColor, ThemeTextType,
    build_child, mark_pending_result_flush, rebuild_child, retire_stale_focus_links, route_event,
    route_event_single, teardown_child,
};
use frust::{
    ButtonStyle, ButtonView, FocusHandle, Get, GetUntracked, RwSignal, Theme, Update, button,
    scroll_view, text,
};
use frust_core::accesskit::{Action, Role};
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, Component, ComponentView, EventCtx,
    EventResult, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers, NamedKey, OutsideTap,
    OverlayBand, OverlayEntry, OverlayEventKind, OverlayInput, OverlayKeys, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, SemanticsCtx, View, Widget, any, component,
};
use kurbo::{Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use super::{
    ActionRole, AlertAction, AlertHost, AlertOutcome, AlertSpec, PresentError, Sender, first_claim,
    view_sheet,
};

/// The dialog panel's widest.
const MAX_WIDTH: f64 = 400.0;
/// The least gap between the panel and the window's safe edges.
const MARGIN: f64 = 24.0;
/// The panel's inner padding.
const PADDING: f64 = 24.0;
/// The gap between the title, the message and the actions.
const GAP: f64 = 16.0;
/// The gap between two actions.
const ACTION_GAP: f64 = 8.0;
/// The barrier's alpha when the theme's scrim colour is opaque.
const SCRIM_ALPHA: f32 = 0.4;
/// The focus ring's width, and its gap outside the button.
const RING: f64 = 2.0;

/// The request waiting for an answer.
struct Request {
    generation: u64,
    spec: AlertSpec,
    tx: Sender<AlertOutcome>,
}

/// The process-wide slot (module doc's *Request and wake*).
struct Slot {
    request: Option<Request>,
    /// The placed host's token and the signal its rebuild subscribes to.
    wake: Option<(u64, RwSignal<u64>)>,
}

static DRAWN: Mutex<Slot> = Mutex::new(Slot {
    request: None,
    wake: None,
});

fn lock() -> MutexGuard<'static, Slot> {
    DRAWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The slot changed: dirty the host's tracked scope and owe a frame. Never
/// called with [`DRAWN`] locked.
fn wake() {
    let signal = lock().wake.map(|(_, signal)| signal);
    if let Some(signal) = signal {
        signal.try_update(|n| *n = n.wrapping_add(1));
    }
    frust::texture::request_frame();
}

/// Take the request of `generation` out of the slot, if it is the live one.
fn take(generation: u64) -> Option<Request> {
    let mut slot = lock();
    if slot
        .request
        .as_ref()
        .is_some_and(|request| request.generation == generation)
    {
        slot.request.take()
    } else {
        None
    }
}

/// Resolve the request of `generation` with `outcome`; a no-op when it is no
/// longer live.
fn resolve(generation: u64, outcome: AlertOutcome) {
    if let Some(request) = take(generation) {
        request.tx.send(Ok(outcome));
        wake();
    }
}

/// What Escape and a press on the barrier do: take the `Cancel`-role action,
/// and nothing without one.
fn escape(generation: u64) {
    let cancel = lock()
        .request
        .as_ref()
        .filter(|request| request.generation == generation)
        .and_then(|request| {
            request
                .spec
                .actions
                .iter()
                .find(|action| action.role == ActionRole::Cancel)
                .map(|action| action.id.clone())
        });
    if let Some(id) = cancel {
        resolve(generation, AlertOutcome::Action(id));
    }
}

/// The dropped `Presentation`'s hook: take the dialog down.
fn abandon(generation: u64) {
    if let Some(request) = take(generation) {
        drop(request);
        wake();
    }
}

/// The host `token` is leaving the tree: a dialog it was showing is lost.
pub(super) fn host_gone(token: u64) {
    let request = {
        let mut slot = lock();
        if !slot.wake.is_some_and(|(owner, _)| owner == token) {
            return;
        }
        slot.wake = None;
        slot.request.take()
    };
    if let Some(request) = request {
        request.tx.send(Ok(AlertOutcome::HostLost));
    }
}

/// Called from the placed host's build and rebuild: subscribe the running
/// tracked scope to the wake signal and answer the request to show.
fn follow(token: u64) -> Option<(u64, AlertSpec)> {
    let current = lock()
        .wake
        .filter(|(owner, _)| *owner == token)
        .map(|(_, signal)| signal)
        .filter(|signal| signal.try_get_untracked().is_some());
    let signal = current.unwrap_or_else(|| {
        let signal = RwSignal::new(0_u64);
        lock().wake = Some((token, signal));
        signal
    });
    // The tracked read; the value itself says nothing.
    let _ = signal.try_get();
    lock()
        .request
        .as_ref()
        .map(|request| (request.generation, request.spec.clone()))
}

/// Claimed by the first request refused for want of a host, which warns.
static NO_HOST_WARNED: AtomicBool = AtomicBool::new(false);

/// The drawn alert arm.
pub(crate) struct Host;

impl AlertHost for Host {
    const ABANDON: Option<fn(u64)> = Some(abandon);

    fn show_alert(
        spec: AlertSpec,
        tx: Sender<AlertOutcome>,
        generation: u64,
    ) -> Result<(), PresentError> {
        if !view_sheet::host_placed() {
            if first_claim(&NO_HOST_WARNED) {
                log::warn!(
                    "frust-native-widgets: show_native_alert resolves to \
                     PresentError::Unsupported here until a native_sheet_host is placed; place \
                     it once above the app's navigator to have the alert drawn"
                );
            }
            return Err(PresentError::Unsupported);
        }
        let displaced = lock().request.replace(Request {
            generation,
            spec,
            tx,
        });
        // Dropped unlocked: a sender's drop re-enters the slot bookkeeping.
        drop(displaced);
        wake();
        Ok(())
    }

    fn dismiss(generation: u64) {
        resolve(generation, AlertOutcome::Dismissed);
    }
}

// ---------------------------------------------------------------------------
// The host's half
// ---------------------------------------------------------------------------

/// The dialog's state boundary: a component over `()`, so the dialog's views
/// and callbacks are the same whatever the app's state is.
struct Dialog {
    generation: u64,
    spec: AlertSpec,
}

impl Component for Dialog {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        DialogView {
            generation: self.generation,
            spec: self.spec.clone(),
        }
    }
}

/// The mounted dialog.
struct Mounted {
    generation: u64,
    view: ComponentView<Dialog>,
    /// Shared with the overlay registration the root paints.
    pod: Rc<RefCell<ChildPod>>,
    key: OverlayKey,
    /// Whether the overlay entry covers the window (module doc's *The layer*).
    covering: bool,
    /// Whether a gesture the page held as the dialog opened is still running:
    /// its moves hover nothing, so they cannot end the page's hover.
    draining: bool,
}

/// What a `native_sheet_host` widget keeps for the drawn alert.
#[derive(Default)]
pub(super) struct Layer {
    mounted: Option<Mounted>,
    /// The host's window-space origin as of the last paint.
    origin: Point,
    window: Size,
}

impl Layer {
    /// Follow the slot, as the host's build or rebuild: rebuild the mounted
    /// dialog while its request is live, take it down once it is not, mount a
    /// newly live one. `placed` is whether this host is the placed one.
    pub(super) fn sync<Outer: 'static>(
        &mut self,
        token: u64,
        placed: bool,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let live = if placed { follow(token) } else { None };
        if let Some(mounted) = &mut self.mounted
            && live
                .as_ref()
                .is_some_and(|(generation, _)| *generation == mounted.generation)
        {
            let mut pod = mounted.pod.borrow_mut();
            return rebuild_child::<Outer, _>(&mounted.view, &mounted.view, &mut pod, ctx);
        }
        let mut flags = ChangeFlags::NONE;
        if self.mounted.is_some() {
            self.unmount::<Outer>(ctx);
            flags = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if let Some((generation, spec)) = live {
            let view = component(Dialog { generation, spec });
            let pod = build_child::<Outer, _>(&view, ctx);
            self.mounted = Some(Mounted {
                generation,
                view,
                pod: Rc::new(RefCell::new(pod)),
                key: OverlayKey::next(),
                covering: false,
                draining: false,
            });
            // A housekeeping pass on this frame ends a press the child holds.
            mark_pending_result_flush();
            flags = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    pub(super) fn unmount<Outer: 'static>(&mut self, ctx: &mut BuildCtx<'_>) {
        if let Some(mounted) = self.mounted.take() {
            let mut pod = mounted.pod.borrow_mut();
            teardown_child::<Outer, _>(&mounted.view, &mut pod, ctx);
        }
    }

    pub(super) fn layout(&mut self, ctx: &mut LayoutCtx) {
        self.window = ctx.window_size();
        if let Some(mounted) = &self.mounted {
            let mut pod = mounted.pod.borrow_mut();
            pod.layout_child(ctx, &BoxConstraints::tight(self.window));
            pod.set_origin(Point::ZERO);
        }
    }

    /// Register the dialog above the tree. Called after the child's paint, so
    /// the entry comes after any surface the child floated.
    pub(super) fn paint(&mut self, ctx: &mut PaintCtx) {
        self.origin = ctx.origin();
        let Some(mounted) = &self.mounted else {
            return;
        };
        let window_rect = if mounted.covering {
            Rect::from_origin_size(Point::ZERO, self.window)
        } else {
            Rect::ZERO
        };
        ctx.register_overlay(OverlayEntry {
            key: mounted.key,
            band: OverlayBand::Floating,
            input: OverlayInput::Interactive,
            outside_tap: OutsideTap::Ignore,
            keys: OverlayKeys::Modal,
            window_rect,
            pod: Rc::clone(&mounted.pod),
            insets: ctx.window_insets(),
        });
    }

    /// The host's event half while a dialog is up. `None` leaves the event to
    /// the host's ordinary routing.
    pub(super) fn event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        event: &InputEvent,
        child: &mut ChildPod,
    ) -> Option<EventResult> {
        let origin = self.origin.to_vec2();
        let mounted = self.mounted.as_mut()?;
        retire_stale_focus_links([&mut *child]);
        mounted.pod.borrow_mut().retire_stale_focus_link();
        // A press the page held as the dialog opened ends now.
        let held = child.is_active();
        if held {
            mounted.draining = true;
            child.event_child(ctx, &pointer(PointerPhase::Cancel, Point::ZERO));
            child.set_active(false);
            ctx.request_redraw();
        }
        match event {
            InputEvent::Pointer(p) => {
                let idle = !mounted.draining && !mounted.pod.borrow().is_active();
                // A move that is no part of a gesture has just ended the
                // page's hover by not reaching it; a press ends it at the root.
                let covers = match p.phase {
                    PointerPhase::Down => true,
                    PointerPhase::Move => idle,
                    PointerPhase::Up | PointerPhase::Cancel => false,
                };
                if covers && !mounted.covering {
                    mounted.covering = true;
                    ctx.request_redraw();
                }
                if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel) {
                    mounted.draining = false;
                }
                if p.phase == PointerPhase::Down {
                    // A press here must not end the dialog's focus session.
                    ctx.keep_focus();
                }
                forward(mounted, ctx, &pointer_at(p, p.position + origin));
                Some(EventResult::Handled)
            }
            InputEvent::PointerContact { .. } | InputEvent::PointerContactDetailed { .. } => {
                Some(EventResult::Handled)
            }
            InputEvent::Scroll { position, delta } => {
                let local = InputEvent::Scroll {
                    position: *position + origin,
                    delta: *delta,
                };
                forward(mounted, ctx, &local);
                Some(EventResult::Handled)
            }
            InputEvent::Scale(_) => Some(EventResult::Handled),
            InputEvent::Key(key) => Some(key_event(mounted, ctx, event, key)),
            InputEvent::KeyUp(_) | InputEvent::Ime(_) | InputEvent::EditCommand(_) => {
                if mounted.pod.borrow().holds_live_focus() {
                    Some(forward(mounted, ctx, event))
                } else {
                    Some(EventResult::Ignored)
                }
            }
            InputEvent::Overlay(overlay) => {
                let own = overlay.key == mounted.key;
                let local = match &overlay.kind {
                    // Pointer input aimed at any floated surface is the
                    // dialog's: nothing under it takes input.
                    OverlayEventKind::Pointer(p) => Some(InputEvent::Pointer(*p)),
                    OverlayEventKind::Scroll { position, delta } => Some(InputEvent::Scroll {
                        position: *position,
                        delta: *delta,
                    }),
                    OverlayEventKind::Scale { .. } => return Some(EventResult::Ignored),
                    // Another owner's other events are its own.
                    _ if !own => return None,
                    OverlayEventKind::Shortcut(id) => Some(InputEvent::Shortcut(*id)),
                    OverlayEventKind::ShortcutReleased(id) => {
                        Some(InputEvent::ShortcutReleased(*id))
                    }
                    OverlayEventKind::Semantics(action) => {
                        Some(InputEvent::Semantics(action.clone()))
                    }
                    OverlayEventKind::Key(key) => {
                        let event = InputEvent::Key(key.clone());
                        if key_event(mounted, ctx, &event, key) == EventResult::Handled {
                            ctx.consume_overlay_key();
                        }
                        None
                    }
                    OverlayEventKind::OutsideDown => None,
                };
                if let Some(local) = local {
                    forward(mounted, ctx, &local);
                }
                Some(EventResult::Ignored)
            }
            // A drag over the window reaches nothing beneath; its end does, so
            // a highlight the page raised earlier is cleared.
            InputEvent::FileDrop(drop) => match drop.phase {
                frust_core::event::FileDropPhase::Hover
                | frust_core::event::FileDropPhase::Drop => Some(EventResult::Ignored),
                _ => None,
            },
            InputEvent::Housekeeping => {
                forward(mounted, ctx, event);
                None
            }
            InputEvent::Shortcut(_)
            | InputEvent::ShortcutReleased(_)
            | InputEvent::Semantics(_) => None,
        }
    }

    /// Publish the dialog when one is up, answering `true`: the caller then
    /// publishes nothing of what lies beneath.
    pub(super) fn semantics(&self, ctx: &mut SemanticsCtx) -> bool {
        let Some(mounted) = &self.mounted else {
            return false;
        };
        if let Ok(pod) = mounted.pod.try_borrow() {
            pod.semantics_child_at(ctx, Point::ZERO);
        }
        true
    }

    pub(super) fn visit(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        if let Some(mounted) = &self.mounted
            && let Ok(pod) = mounted.pod.try_borrow()
        {
            visitor(&pod);
        }
    }
}

fn pointer(phase: PointerPhase, position: Point) -> InputEvent {
    InputEvent::Pointer(PointerEvent {
        phase,
        position,
        button: PointerButton::Primary,
    })
}

fn pointer_at(event: &PointerEvent, position: Point) -> InputEvent {
    InputEvent::Pointer(PointerEvent { position, ..*event })
}

/// Dispatch `event`, in window space, into the dialog's pod (whose origin is
/// the window's).
fn forward(mounted: &Mounted, ctx: &mut EventCtx<'_>, event: &InputEvent) -> EventResult {
    let mut pod = mounted.pod.borrow_mut();
    let was_active = pod.is_active();
    let result = pod.event_child(ctx, event);
    if was_active
        && matches!(
            event,
            InputEvent::Pointer(p)
                if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel)
        )
    {
        pod.set_active(false);
    }
    result
}

/// Whether `key` is a bare Enter or Space, repeated or not.
fn is_activation_key(key: &KeyEvent) -> bool {
    let pressed = match &key.key {
        Key::Named(named) => *named == NamedKey::Enter,
        Key::Character(text) => text == " ",
    };
    pressed && key.modifiers == Modifiers::default()
}

/// A key while the dialog is up. Escape is answered here, so it works with no
/// button focused; everything else goes to the dialog while it holds focus,
/// which swallows a held Enter or Space, so the press that opened the dialog
/// cannot answer it. Without focus such a repeat is swallowed here.
fn key_event(
    mounted: &Mounted,
    ctx: &mut EventCtx<'_>,
    event: &InputEvent,
    key: &KeyEvent,
) -> EventResult {
    if key.modifiers == Modifiers::default() && key.key == Key::Named(NamedKey::Escape) {
        if !key.repeat {
            escape(mounted.generation);
            ctx.request_redraw();
        }
        // Consumed either way: Escape must not go back a page beneath.
        return EventResult::Handled;
    }
    if mounted.pod.borrow().holds_live_focus() {
        forward(mounted, ctx, event)
    } else if key.repeat && is_activation_key(key) {
        // Nothing of the dialog's has focus: a held key goes no further.
        EventResult::Handled
    } else {
        EventResult::Ignored
    }
}

// ---------------------------------------------------------------------------
// The dialog views
// ---------------------------------------------------------------------------

/// The index of the default action: the first with [`ActionRole::Default`].
fn default_action(actions: &[AlertAction]) -> Option<usize> {
    actions
        .iter()
        .position(|action| action.role == ActionRole::Default)
}

/// The index of the action focus starts on: the default one, else the `Cancel`
/// one, else the first that destroys nothing, else the first.
fn initial_focus(actions: &[AlertAction]) -> usize {
    default_action(actions)
        .or_else(|| {
            actions
                .iter()
                .position(|action| action.role == ActionRole::Cancel)
        })
        .or_else(|| {
            actions
                .iter()
                .position(|action| action.role != ActionRole::Destructive)
        })
        .unwrap_or(0)
}

/// The baseline button style of one action.
fn style_of(role: ActionRole, default: bool) -> ButtonStyle {
    match role {
        ActionRole::Destructive => ButtonStyle::Danger,
        ActionRole::Cancel => ButtonStyle::Ghost,
        ActionRole::Default if default => ButtonStyle::Primary,
        ActionRole::Default => ButtonStyle::Secondary,
    }
}

/// The barrier and the panel over the whole window.
#[derive(Clone)]
struct DialogView {
    generation: u64,
    spec: AlertSpec,
}

impl DialogView {
    /// The title and the message, each when not empty, then one view per
    /// action.
    fn children(&self) -> Vec<AnyView<()>> {
        let mut children = Vec::new();
        if !self.spec.title.is_empty() {
            children.push(any::<(), _>(
                text(self.spec.title.clone())
                    .themed_role(ThemeTextColor::OnSurface)
                    .themed_type(ThemeTextType::TitleLarge),
            ));
        }
        if !self.spec.message.is_empty() {
            children.push(any::<(), _>(
                scroll_view(
                    text(self.spec.message.clone())
                        .themed_role(ThemeTextColor::OnSurfaceVariant)
                        .themed_type(ThemeTextType::BodyMedium),
                )
                .shrink_wrap(true),
            ));
        }
        let default = default_action(&self.spec.actions);
        let focused = initial_focus(&self.spec.actions);
        let generation = self.generation;
        for (index, action) in self.spec.actions.iter().enumerate() {
            let id = action.id.clone();
            children.push(any::<(), _>(ActionView {
                label: action.label.clone(),
                style: style_of(action.role, default == Some(index)),
                initial_focus: index == focused,
                choose: Arc::new(move || resolve(generation, AlertOutcome::Action(id.clone()))),
            }));
        }
        children
    }
}

struct DialogWidget {
    generation: u64,
    title: String,
    message: String,
    children: Vec<ChildPod>,
    /// How many of `children`, from the end, are actions.
    actions: usize,
    panel: Rect,
    /// Enter with no button focused: the default action, if the spec has one.
    enter: Option<(ShortcutId, String, String)>,
    /// The press of that shortcut now running.
    press: EnterPress,
}

/// How often the running Enter press has reached the shortcut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum EnterPress {
    #[default]
    None,
    /// Once: its release takes the default action.
    Once,
    /// Again, so it is held: its release takes nothing.
    Held,
}

impl View<()> for DialogView {
    type Element = DialogWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> DialogWidget {
        DialogWidget {
            generation: self.generation,
            title: self.spec.title.clone(),
            message: self.spec.message.clone(),
            children: self
                .children()
                .iter()
                .map(|view| build_child::<(), _>(view, ctx))
                .collect(),
            actions: self.spec.actions.len(),
            panel: Rect::ZERO,
            enter: default_action(&self.spec.actions).map(|index| {
                let action = &self.spec.actions[index];
                (ShortcutId::next(), action.id.clone(), action.label.clone())
            }),
            press: EnterPress::None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut DialogWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        // One generation has one spec, so the children pair up one to one.
        let (prev, next) = (prev.children(), self.children());
        let mut flags = ChangeFlags::NONE;
        for ((prev, next), pod) in prev.iter().zip(&next).zip(&mut element.children) {
            flags |= rebuild_child::<(), _>(prev, next, pod, ctx);
        }
        flags
    }

    fn teardown(&self, element: &mut DialogWidget, ctx: &mut BuildCtx<'_>) {
        for (view, pod) in self.children().iter().zip(&mut element.children) {
            teardown_child::<(), _>(view, pod, ctx);
        }
    }
}

impl Widget for DialogWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let window = bc.max();
        let insets = ctx.window_insets();
        let (pad, keyboard) = (insets.view_padding, insets.view_insets);
        let left = pad.left.max(keyboard.left) + MARGIN;
        let top = pad.top.max(keyboard.top) + MARGIN;
        let right = pad.right.max(keyboard.right) + MARGIN;
        let bottom = pad.bottom.max(keyboard.bottom) + MARGIN;
        let safe = Size::new(
            (window.width - left - right).max(0.0),
            (window.height - top - bottom).max(0.0),
        );
        let width = safe.width.min(MAX_WIDTH);
        let inner = (width - 2.0 * PADDING).max(0.0);

        let first_action = self.children.len() - self.actions;
        let (texts, actions) = self.children.split_at_mut(first_action);

        // The actions sit in one trailing row, or stack at full width when a
        // row does not hold them.
        let loose = BoxConstraints::loose(Size::new(inner, f64::INFINITY));
        let sizes: Vec<Size> = actions
            .iter_mut()
            .map(|pod| pod.layout_child(ctx, &loose))
            .collect();
        let row_width = sizes.iter().map(|size| size.width).sum::<f64>()
            + ACTION_GAP * sizes.len().saturating_sub(1) as f64;
        let stacked = row_width > inner;
        let (sizes, actions_height) = if stacked {
            let full = BoxConstraints::new(Size::new(inner, 0.0), Size::new(inner, f64::INFINITY));
            let sizes: Vec<Size> = actions
                .iter_mut()
                .map(|pod| pod.layout_child(ctx, &full))
                .collect();
            let height = sizes.iter().map(|size| size.height).sum::<f64>()
                + ACTION_GAP * sizes.len().saturating_sub(1) as f64;
            (sizes, height)
        } else {
            let height = sizes.iter().map(|size| size.height).fold(0.0, f64::max);
            (sizes, height)
        };

        // The texts take what the actions leave; a long message scrolls.
        let mut room = (safe.height - 2.0 * PADDING - actions_height).max(0.0);
        let mut heights = Vec::with_capacity(texts.len());
        for pod in texts.iter_mut() {
            room = (room - GAP).max(0.0);
            let size = pod.layout_child(ctx, &BoxConstraints::loose(Size::new(inner, room)));
            room = (room - size.height).max(0.0);
            heights.push(size.height);
        }

        let texts_height: f64 = heights.iter().map(|height| height + GAP).sum();
        let height = texts_height + actions_height + 2.0 * PADDING;
        let origin = Point::new(
            left + (safe.width - width) / 2.0,
            top + ((safe.height - height) / 2.0).max(0.0),
        );
        self.panel = Rect::from_origin_size(origin, Size::new(width, height));

        let mut y = origin.y + PADDING;
        for (pod, height) in texts.iter_mut().zip(heights) {
            pod.set_origin(Point::new(origin.x + PADDING, y));
            y += height + GAP;
        }
        let mut x = origin.x + PADDING + inner - row_width;
        for (pod, size) in actions.iter_mut().zip(sizes) {
            if stacked {
                pod.set_origin(Point::new(origin.x + PADDING, y));
                y += size.height + ACTION_GAP;
            } else {
                pod.set_origin(Point::new(x, y));
                x += size.width + ACTION_GAP;
            }
        }
        window
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = theme_or_neutral(Theme::from_paint_ctx(ctx));
        let scheme = theme.scheme();
        let [r, g, b, a] = scheme.scrim.components;
        let scrim = Color::new([r, g, b, if a < 1.0 { a } else { SCRIM_ALPHA }]);
        let fill = scheme.surface_container_high;
        let radius =
            frust::ShapeScale::resolve(theme.shape.large, self.panel.width(), self.panel.height());
        scene.fill_rect(ctx.origin(), ctx.size(), scrim);
        scene.fill_rounded_rect(
            ctx.origin() + self.panel.origin().to_vec2(),
            self.panel.size(),
            radius,
            fill,
        );
        for pod in &mut self.children {
            pod.paint_child(ctx, scene);
        }
        if let Some((id, _, label)) = &self.enter {
            ctx.register_shortcut(ShortcutDecl {
                id: *id,
                chord: Chord::new(Key::Named(NamedKey::Enter), Modifiers::default()),
                label: label.clone(),
                scope: ShortcutScope::Local,
                group: None,
            });
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // A held Enter or Space answers nothing, and an Enter that repeats
        // after focus has arrived is still the press the shortcut counted.
        if let InputEvent::Key(key) = event
            && key.repeat
            && is_activation_key(key)
        {
            if key.key == Key::Named(NamedKey::Enter) && self.press == EnterPress::Once {
                self.press = EnterPress::Held;
            }
            return EventResult::Handled;
        }
        if let Some((id, action, _)) = &self.enter {
            match event {
                InputEvent::Shortcut(pressed) if pressed == id => {
                    self.press = match self.press {
                        EnterPress::None => EnterPress::Once,
                        _ => EnterPress::Held,
                    };
                    return EventResult::Handled;
                }
                InputEvent::ShortcutReleased(released) if released == id => {
                    if std::mem::take(&mut self.press) == EnterPress::Once {
                        resolve(self.generation, AlertOutcome::Action(action.clone()));
                        ctx.request_redraw();
                    }
                    return EventResult::Handled;
                }
                _ => {}
            }
        }
        if let InputEvent::Pointer(p) = event
            && p.phase == PointerPhase::Down
            && p.button == PointerButton::Primary
            && !self.panel.contains(p.position)
        {
            escape(self.generation);
            ctx.request_redraw();
            return EventResult::Handled;
        }
        let result = route_event(&mut self.children, ctx, event);
        match event {
            InputEvent::Pointer(_) | InputEvent::Scroll { .. } => EventResult::Handled,
            _ => result,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // The pod sits at the window's origin, so the panel is window space.
        let panel = self.panel;
        ctx.push_container(
            Role::AlertDialog,
            |node| {
                node.set_modal();
                node.set_label(self.title.as_str());
                node.set_description(self.message.as_str());
                node.set_bounds(frust_core::accesskit::Rect {
                    x0: panel.x0,
                    y0: panel.y0,
                    x1: panel.x1,
                    y1: panel.y1,
                });
            },
            |ctx| {
                for pod in &self.children {
                    pod.semantics_child(ctx);
                }
            },
        );
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for pod in &self.children {
            visitor(pod);
        }
    }
}

/// The theme the layer paints from: the threaded one, else the neutral floor.
fn theme_or_neutral(theme: Option<&Theme>) -> &Theme {
    static NEUTRAL: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    theme.unwrap_or_else(|| NEUTRAL.get_or_init(Theme::neutral))
}

/// One action: a baseline button for its looks and its pointer press, inside a
/// focus stop of its own. The button has no way to take focus from code, so
/// the stop is this wrapper: it binds the initial focus, answers Enter and
/// Space, and publishes the button's node.
struct ActionView {
    label: String,
    style: ButtonStyle,
    /// Whether focus moves here as the dialog opens.
    initial_focus: bool,
    choose: Arc<dyn Fn() + Send + Sync>,
}

impl ActionView {
    fn button(&self) -> ButtonView<()> {
        let choose = Arc::clone(&self.choose);
        button(self.label.clone(), move |_: &mut ()| choose()).style(self.style)
    }
}

struct ActionWidget {
    button: ChildPod,
    label: String,
    focus: Option<FocusHandle>,
    requested: bool,
    choose: Arc<dyn Fn() + Send + Sync>,
}

impl View<()> for ActionView {
    type Element = ActionWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ActionWidget {
        ActionWidget {
            button: build_child::<(), _>(&self.button(), ctx),
            label: self.label.clone(),
            focus: self.initial_focus.then(FocusHandle::new),
            requested: false,
            choose: Arc::clone(&self.choose),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ActionWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.label.clone_from(&self.label);
        element.choose = Arc::clone(&self.choose);
        rebuild_child::<(), _>(&prev.button(), &self.button(), &mut element.button, ctx)
    }

    fn teardown(&self, element: &mut ActionWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child::<(), _>(&self.button(), &mut element.button, ctx);
    }
}

impl Widget for ActionWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.button.layout_child(ctx, bc);
        self.button.set_origin(Point::ZERO);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        if let Some(handle) = &self.focus {
            // Bound from the overlay's paint, where the modal focus walk can
            // reach the stop; asked for once.
            ctx.bind_focus_handle(handle);
            if !self.requested {
                self.requested = true;
                handle.request();
            }
        }
        self.button.paint_child(ctx, scene);
        if ctx.is_focused_for_ring() {
            let theme = theme_or_neutral(Theme::from_paint_ctx(ctx));
            let primary = theme.scheme().primary;
            let bounds = ctx.size().to_rect().inflate(RING, RING);
            let ring = RoundedRect::from_rect(
                bounds,
                frust::ShapeScale::resolve(
                    theme.shape.small + RING,
                    bounds.width(),
                    bounds.height(),
                ),
            );
            scene.stroke_path(
                ctx.origin(),
                &ring.to_path(0.1),
                RING,
                &Brush::Solid(primary),
            );
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Key(key) => {
                if ctx.has_focus() && key.is_activation() {
                    (self.choose)();
                    ctx.request_redraw();
                    EventResult::Handled
                } else {
                    EventResult::Ignored
                }
            }
            InputEvent::Semantics(routed) => {
                if ctx.semantics_slot() == Some(0) && routed.action == Action::Click {
                    (self.choose)();
                    ctx.request_redraw();
                    EventResult::Handled
                } else {
                    EventResult::Ignored
                }
            }
            _ => route_event_single(&mut self.button, ctx, event),
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let id = ctx.push_node(Role::Button, |node| {
            node.set_label(self.label.as_str());
            node.add_action(Action::Click);
        });
        if ctx.has_focus() {
            ctx.set_focused(id);
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.button);
    }

    // The button is not a second stop.
    fn visit_focus_children(&self, _visitor: &mut dyn FnMut(&ChildPod)) {}
}

/// Test seams: empty the slot, and read the request and the wake count.
#[cfg(test)]
pub(crate) mod test_support {
    #[cfg(feature = "test-support")]
    use frust::GetUntracked;

    use super::lock;

    /// Forget any request and host signal.
    pub(crate) fn reset() {
        let (request, _) = {
            let mut slot = lock();
            (slot.request.take(), slot.wake.take())
        };
        drop(request);
    }

    /// The generation waiting to be answered.
    pub(crate) fn pending() -> Option<u64> {
        lock().request.as_ref().map(|request| request.generation)
    }

    /// How many times the placed host has been woken.
    #[cfg(feature = "test-support")]
    pub(crate) fn wakes() -> Option<u64> {
        let signal = lock().wake.map(|(_, signal)| signal);
        signal.and_then(|signal| signal.try_get_untracked())
    }
}

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use super::test_support::{pending, reset};
    use super::*;
    use crate::present::{Presentation, show_alert, test_support::serialize};

    /// Run `f` with the slots and the host registry to itself.
    pub(super) fn isolated<R>(f: impl FnOnce() -> R) -> R {
        let _guard = serialize();
        view_sheet::test_support::reset();
        reset();
        let result = f();
        view_sheet::test_support::reset();
        reset();
        result
    }

    fn poll(
        presentation: &mut Presentation<AlertOutcome>,
    ) -> Poll<Result<AlertOutcome, PresentError>> {
        Pin::new(presentation).poll(&mut Context::from_waker(Waker::noop()))
    }

    fn spec() -> AlertSpec {
        AlertSpec::new("Delete draft?", "This cannot be undone.")
            .with_action("keep", "Keep", ActionRole::Cancel)
            .with_action("delete", "Delete", ActionRole::Destructive)
    }

    #[test]
    fn with_no_host_placed_the_call_stays_unsupported() {
        isolated(|| {
            for _ in 0..2 {
                let mut alert = show_alert(spec());
                assert_eq!(alert.handle(), None);
                assert_eq!(
                    poll(&mut alert),
                    Poll::Ready(Err(PresentError::Unsupported))
                );
                assert_eq!(pending(), None);
            }
            assert!(
                !first_claim(&NO_HOST_WARNED),
                "the call claimed the warning"
            );
        });
    }

    #[test]
    fn with_a_host_placed_the_call_is_pending_until_dismissed() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let mut alert = show_alert(spec());
            let handle = alert.handle().expect("accepted");
            assert_eq!(pending(), Some(handle.generation));
            assert_eq!(poll(&mut alert), Poll::Pending);

            crate::present::dismiss(&handle);
            assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::Dismissed)));
            assert_eq!(pending(), None);
        });
    }

    #[test]
    fn a_second_alert_is_busy_and_dropping_the_first_clears_the_request() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let first = show_alert(spec());
            let mut second = show_alert(spec());
            assert_eq!(poll(&mut second), Poll::Ready(Err(PresentError::Busy)));
            drop(second);
            assert!(pending().is_some(), "a refused request touches nothing");

            drop(first);
            assert_eq!(pending(), None);
            assert!(crate::present::live_since().is_none(), "the slot is free");
        });
    }

    #[test]
    fn escape_takes_the_cancel_action_and_nothing_without_one() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let mut alert = show_alert(spec());
            escape(alert.handle().expect("accepted").generation);
            assert_eq!(
                poll(&mut alert),
                Poll::Ready(Ok(AlertOutcome::Action("keep".into())))
            );

            let only = AlertSpec::new("t", "m").with_action("ok", "OK", ActionRole::Default);
            let mut alert = show_alert(only);
            escape(alert.handle().expect("accepted").generation);
            assert_eq!(poll(&mut alert), Poll::Pending);
        });
    }

    #[test]
    fn roles_map_onto_button_styles_and_the_first_default_role_is_the_default() {
        assert_eq!(style_of(ActionRole::Default, true), ButtonStyle::Primary);
        assert_eq!(style_of(ActionRole::Default, false), ButtonStyle::Secondary);
        assert_eq!(style_of(ActionRole::Cancel, false), ButtonStyle::Ghost);
        assert_eq!(
            style_of(ActionRole::Destructive, false),
            ButtonStyle::Danger
        );
        assert_eq!(default_action(&spec().actions), None);
        let spec = spec().with_action("ok", "OK", ActionRole::Default);
        assert_eq!(default_action(&spec.actions), Some(2));
        assert_eq!(initial_focus(&spec.actions), 2);
    }
}

/// The dialog mounted under a real `native_sheet_host`, driven headlessly.
#[cfg(all(test, feature = "test-support"))]
mod app_tests {
    use std::cell::Cell;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use frust::testing::{Tester, find};
    use frust::{FocusHandle, column, either, shortcuts, text_input};

    use super::test_support::{pending, wakes};
    use super::tests::isolated;
    use super::*;
    use crate::present::view_sheet::native_sheet_host;
    use crate::present::{Presentation, dismiss, show_alert};

    const SIZE: Size = Size::new(600.0, 600.0);
    const FRAME: Duration = Duration::from_millis(16);

    #[derive(Default)]
    struct App {
        presses: u32,
        shortcut: u32,
        value: String,
        focus: FocusHandle,
        no_host: bool,
    }

    /// A page with a button at its top, a field under it and a shortcut.
    fn page(state: &mut App) -> impl View<App> + use<> {
        shortcuts(
            column()
                .child(button("Page", |s: &mut App| s.presses += 1))
                .child(
                    text_input(state.value.clone(), |s: &mut App, v: String| s.value = v)
                        .label("Name")
                        .focus_handle(state.focus.clone()),
                ),
        )
        .on("F2", "Count", |s: &mut App| s.shortcut += 1)
    }

    fn app(state: &mut App) -> impl View<App> + use<> {
        either(
            state.no_host,
            || text("gone"),
            || native_sheet_host(page(state)),
        )
    }

    fn tester() -> Tester<App, impl View<App>> {
        let mut tester = Tester::new(App::default(), app, SIZE);
        tester.pump_and_settle();
        tester
    }

    fn poll(
        presentation: &mut Presentation<AlertOutcome>,
    ) -> Poll<Result<AlertOutcome, PresentError>> {
        Pin::new(presentation).poll(&mut Context::from_waker(Waker::noop()))
    }

    fn answered(id: &str) -> Poll<Result<AlertOutcome, PresentError>> {
        Poll::Ready(Ok(AlertOutcome::Action(id.into())))
    }

    fn two() -> AlertSpec {
        AlertSpec::new("Delete draft?", "This cannot be undone.")
            .with_action("keep", "Keep", ActionRole::Cancel)
            .with_action("delete", "Delete", ActionRole::Destructive)
    }

    fn shown<V: View<App>>(tester: &Tester<App, V>) -> bool {
        !tester.find(&find::role(Role::AlertDialog)).is_empty()
    }

    /// The label of the focused node.
    fn focused<V: View<App>>(tester: &Tester<App, V>) -> Option<String> {
        let node = tester.focus_info()?.node?;
        let update = tester.semantics();
        update
            .nodes
            .iter()
            .find(|(id, _)| *id == node)
            .and_then(|(_, node)| node.label().map(str::to_owned))
    }

    fn present<V: View<App>>(
        tester: &mut Tester<App, V>,
        spec: AlertSpec,
    ) -> Presentation<AlertOutcome> {
        let alert = show_alert(spec);
        assert!(alert.handle().is_some(), "accepted under a placed host");
        tester.pump_and_settle();
        alert
    }

    #[test]
    fn a_dialog_appears_answers_the_pressed_button_and_goes() {
        isolated(|| {
            let mut tester = tester();
            assert!(!shown(&tester));
            let woken = wakes().expect("the host subscribed at its build");

            let mut alert = show_alert(two());
            assert_eq!(wakes(), Some(woken + 1), "the request wakes the host");
            assert_eq!(poll(&mut alert), Poll::Pending);
            tester.pump_and_settle();
            assert!(shown(&tester));
            for (role, label) in [(Role::Button, "Keep"), (Role::Button, "Delete")] {
                tester.get_semantics(&find::label(role, label));
            }
            let update = tester.semantics();
            let (_, dialog) = update
                .nodes
                .iter()
                .find(|(_, node)| node.role() == Role::AlertDialog)
                .expect("the dialog node");
            assert!(dialog.is_modal());
            assert_eq!(dialog.label(), Some("Delete draft?"));
            assert_eq!(dialog.description(), Some("This cannot be undone."));
            assert!(
                tester.find(&find::label(Role::Button, "Page")).is_empty(),
                "the page is out of the accessibility tree"
            );

            tester.tap(find::label(Role::Button, "Delete"));
            assert_eq!(poll(&mut alert), answered("delete"));
            assert_eq!(wakes(), Some(woken + 2), "the resolution wakes it too");
            tester.pump_and_settle();
            assert!(!shown(&tester));
            tester.get_semantics(&find::label(Role::Button, "Page"));

            let mut second = present(&mut tester, two());
            assert!(shown(&tester));
            tester.tap(find::label(Role::Button, "Keep"));
            assert_eq!(poll(&mut second), answered("keep"));
        });
    }

    #[test]
    fn escape_resolves_the_cancel_action_and_without_one_does_nothing() {
        isolated(|| {
            let mut tester = tester();
            let mut alert = present(&mut tester, two());
            tester.key("Escape");
            assert_eq!(poll(&mut alert), answered("keep"));
            tester.pump_and_settle();

            let only = AlertSpec::new("t", "m").with_action("ok", "OK", ActionRole::Default);
            let mut alert = present(&mut tester, only);
            assert!(tester.key("Escape").handled, "consumed all the same");
            tester.pump_and_settle();
            assert_eq!(poll(&mut alert), Poll::Pending);
            assert!(shown(&tester));
        });
    }

    #[test]
    fn a_press_on_the_barrier_is_escape_and_nothing_reaches_the_page() {
        isolated(|| {
            let mut tester = tester();
            let page = tester.bounds(&find::label(Role::Button, "Page")).center();

            let only = AlertSpec::new("t", "m").with_action("ok", "OK", ActionRole::Default);
            let mut alert = present(&mut tester, only);
            // Twice: through the main tree, then through the covering entry.
            for _ in 0..2 {
                tester.tap(page);
                tester.pump_and_settle();
                assert_eq!(poll(&mut alert), Poll::Pending);
            }
            assert_eq!(tester.state().presses, 0);
            dismiss(&alert.handle().expect("accepted"));
            assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::Dismissed)));
            tester.pump_and_settle();

            let mut alert = present(&mut tester, two());
            tester.tap(page);
            assert_eq!(poll(&mut alert), answered("keep"));
            assert_eq!(tester.state().presses, 0);
            tester.pump_and_settle();
            tester.tap(page);
            assert_eq!(tester.state().presses, 1, "the page is back");
        });
    }

    #[test]
    fn focus_starts_on_the_default_tab_stays_inside_and_enter_takes_it() {
        isolated(|| {
            let mut tester = tester();
            let spec = AlertSpec::new("t", "m")
                .with_action("no", "No", ActionRole::Cancel)
                .with_action("ok", "OK", ActionRole::Default);
            let mut alert = present(&mut tester, spec.clone());
            assert_eq!(focused(&tester).as_deref(), Some("OK"));
            for (chord, label) in [("Tab", "No"), ("Tab", "OK"), ("Shift+Tab", "No")] {
                tester.key(chord);
                tester.pump_and_settle();
                assert_eq!(focused(&tester).as_deref(), Some(label), "{chord}");
            }
            tester.key("Tab");
            tester.pump_and_settle();
            tester.key("Enter");
            assert_eq!(poll(&mut alert), answered("ok"));
            tester.pump_and_settle();

            // With no button focused yet, Enter still takes the default.
            let mut alert = show_alert(spec);
            tester.pump(FRAME);
            tester.key("Enter");
            assert_eq!(poll(&mut alert), answered("ok"));
        });
    }

    #[test]
    fn with_no_default_action_focus_starts_on_cancel_then_on_the_least_harmful() {
        use ActionRole::{Cancel, Destructive};
        isolated(|| {
            let mut tester = tester();
            // The spec's actions, and the one focus starts on (and Enter takes).
            let cases: [(&[(&str, ActionRole)], &str); 4] = [
                (&[("Wipe", Destructive), ("Keep", Cancel)], "Keep"),
                (&[("Keep", Cancel), ("Wipe", Destructive)], "Keep"),
                (&[("Wipe", Destructive), ("Burn", Destructive)], "Wipe"),
                (&[("Wipe", Destructive)], "Wipe"),
            ];
            for (actions, expected) in cases {
                let spec = actions
                    .iter()
                    .fold(AlertSpec::new("t", "m"), |spec, (label, role)| {
                        spec.with_action(*label, *label, *role)
                    });
                let mut alert = present(&mut tester, spec);
                assert_eq!(focused(&tester).as_deref(), Some(expected), "{actions:?}");
                tester.key("Enter");
                assert_eq!(poll(&mut alert), answered(expected), "{actions:?}");
                tester.pump_and_settle();
            }
        });
    }

    /// Tab from the default action to `label`, then press `chord`.
    fn activate_after_tab(
        other: ActionRole,
        chord: &str,
    ) -> Poll<Result<AlertOutcome, PresentError>> {
        let mut tester = tester();
        let spec = AlertSpec::new("t", "m")
            .with_action("ok", "OK", ActionRole::Default)
            .with_action("other", "Other", other);
        let mut alert = present(&mut tester, spec);
        tester.key("Tab");
        tester.pump_and_settle();
        assert_eq!(focused(&tester).as_deref(), Some("Other"));
        tester.key(chord);
        poll(&mut alert)
    }

    #[test]
    fn enter_and_space_take_the_focused_cancel_action_over_the_default() {
        isolated(|| {
            for chord in ["Enter", "Space"] {
                assert_eq!(
                    activate_after_tab(ActionRole::Cancel, chord),
                    answered("other"),
                    "{chord}"
                );
            }
        });
    }

    #[test]
    fn enter_and_space_take_the_focused_destructive_action_over_the_default() {
        isolated(|| {
            for chord in ["Enter", "Space"] {
                assert_eq!(
                    activate_after_tab(ActionRole::Destructive, chord),
                    answered("other"),
                    "{chord}"
                );
            }
        });
    }

    /// The host under a `column`, which passes a key on only along a focus
    /// link: with nothing focused, Enter reaches the dialog as its shortcut.
    fn nested_tester() -> Tester<App, impl View<App>> {
        let mut tester = Tester::new(
            App::default(),
            |state: &mut App| column().child(native_sheet_host(page(state))),
            SIZE,
        );
        tester.pump_and_settle();
        tester
    }

    fn only_ok() -> AlertSpec {
        AlertSpec::new("t", "m").with_action("ok", "OK", ActionRole::Default)
    }

    #[test]
    fn a_fresh_enter_with_no_button_focused_takes_the_default() {
        isolated(|| {
            let mut tester = nested_tester();
            let mut alert = show_alert(only_ok());
            tester.pump(FRAME);
            assert_eq!(focused(&tester), None);
            tester.key("Enter");
            assert_eq!(poll(&mut alert), answered("ok"));
        });
    }

    #[test]
    fn a_repeated_enter_with_no_button_focused_does_not_answer() {
        isolated(|| {
            let mut tester = nested_tester();
            let mut alert = show_alert(only_ok());
            tester.pump(FRAME);
            tester.key_down("Enter");
            tester.key_repeat("Enter");
            tester.key_repeat("Enter");
            tester.key_up("Enter");
            assert_eq!(poll(&mut alert), Poll::Pending);
        });
    }

    #[test]
    fn an_enter_held_since_before_the_dialog_does_not_answer() {
        isolated(|| {
            let mut tester = nested_tester();
            tester.key_down("Enter");
            let mut alert = show_alert(only_ok());
            tester.pump(FRAME);
            tester.key_repeat("Enter");
            assert_eq!(poll(&mut alert), Poll::Pending, "the repeat");
            tester.pump_and_settle();
            assert_eq!(focused(&tester).as_deref(), Some("OK"));
            tester.key_repeat("Enter");
            tester.key_up("Enter");
            assert_eq!(poll(&mut alert), Poll::Pending, "the release");
        });
    }

    #[test]
    fn tab_and_shift_tab_wrap_between_the_first_and_the_last_action() {
        isolated(|| {
            let mut tester = tester();
            let spec = AlertSpec::new("t", "m")
                .with_action("a", "First", ActionRole::Default)
                .with_action("b", "Middle", ActionRole::Default)
                .with_action("c", "Last", ActionRole::Cancel);
            let _alert = present(&mut tester, spec);
            assert_eq!(focused(&tester).as_deref(), Some("First"));
            tester.key("Shift+Tab");
            tester.pump_and_settle();
            assert_eq!(focused(&tester).as_deref(), Some("Last"), "wraps back");
            tester.key("Tab");
            tester.pump_and_settle();
            assert_eq!(focused(&tester).as_deref(), Some("First"), "wraps on");
        });
    }

    #[test]
    fn a_held_enter_does_not_answer_the_dialog() {
        isolated(|| {
            let mut tester = tester();
            let spec = AlertSpec::new("t", "m").with_action("ok", "OK", ActionRole::Default);
            tester.key_down("Enter");
            let mut alert = present(&mut tester, spec);
            tester.key_repeat("Enter");
            assert_eq!(poll(&mut alert), Poll::Pending);
            tester.key_up("Enter");
            tester.key("Enter");
            assert_eq!(poll(&mut alert), answered("ok"));
        });
    }

    #[test]
    fn page_shortcuts_rest_and_focus_returns_to_the_field() {
        isolated(|| {
            let mut tester = tester();
            // A focused field blinks, so the tree never settles: pump frames.
            let frames = |tester: &mut Tester<_, _>| {
                for _ in 0..3 {
                    tester.pump(FRAME);
                }
            };
            tester.state().focus.request();
            frames(&mut tester);
            assert_eq!(focused(&tester).as_deref(), Some("Name"));
            tester.key("F2");
            assert_eq!(tester.state().shortcut, 1);

            let _alert = present(&mut tester, two());
            assert_ne!(focused(&tester).as_deref(), Some("Name"));
            tester.key("F2");
            assert_eq!(tester.state().shortcut, 1, "masked by the dialog");
            tester.key("Escape");
            frames(&mut tester);
            assert!(!shown(&tester));
            assert_eq!(focused(&tester).as_deref(), Some("Name"));
        });
    }

    #[test]
    fn a_press_the_page_held_is_cancelled_as_the_dialog_opens() {
        isolated(|| {
            let mut tester = tester();
            let page = tester.bounds(&find::label(Role::Button, "Page")).center();
            let held = tester.press(page);
            let _alert = present(&mut tester, two());
            tester.up(held);
            tester.pump_and_settle();
            assert_eq!(tester.state().presses, 0);
        });
    }

    /// Fills a 100x100 box, claims hover, and records what its paint reads.
    struct Probe(Rc<Cell<bool>>);

    struct ProbeWidget(Rc<Cell<bool>>);

    impl View<App> for Probe {
        type Element = ProbeWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
            ProbeWidget(Rc::clone(&self.0))
        }
        fn rebuild(&self, _: &Self, _: &mut ProbeWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    impl Widget for ProbeWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(100.0, 100.0))
        }
        fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            self.0.set(ctx.is_hovered());
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Move) {
                ctx.claim_hover();
                ctx.request_redraw();
            }
            EventResult::Ignored
        }
    }

    #[test]
    fn the_hover_on_the_page_ends_with_the_first_move_and_stays_ended() {
        isolated(|| {
            let hovered = Rc::new(Cell::new(false));
            let probe = Rc::clone(&hovered);
            let mut tester = Tester::new(
                App::default(),
                move |_: &mut App| native_sheet_host(Probe(Rc::clone(&probe))),
                SIZE,
            );
            let over = Point::new(20.0, 20.0);
            tester.hover(over);
            tester.pump(FRAME);
            assert!(hovered.get(), "hovered before the dialog");

            let _alert = present(&mut tester, two());
            for _ in 0..2 {
                tester.hover(over);
                tester.pump(FRAME);
                assert!(!hovered.get());
            }
        });
    }

    #[test]
    fn an_accessibility_click_answers_the_dialog_before_and_after_it_covers() {
        isolated(|| {
            let mut tester = tester();
            let mut alert = present(&mut tester, two());
            tester.perform_action(find::label(Role::Button, "Delete"), Action::Click);
            assert_eq!(poll(&mut alert), answered("delete"));
            tester.pump_and_settle();

            let mut alert = present(&mut tester, two());
            tester.hover(Point::new(1.0, 1.0));
            tester.pump_and_settle();
            tester.perform_action(find::label(Role::Button, "Keep"), Action::Click);
            assert_eq!(poll(&mut alert), answered("keep"));
        });
    }

    #[test]
    fn a_long_message_in_a_small_window_keeps_the_actions_on_screen() {
        isolated(|| {
            let mut tester = Tester::new(App::default(), app, Size::new(240.0, 260.0));
            tester.pump_and_settle();
            let spec = AlertSpec::new("Terms", "a long line of text. ".repeat(80))
                .with_action("no", "Do not accept these", ActionRole::Cancel)
                .with_action("ok", "Accept all of them", ActionRole::Default);
            let mut alert = present(&mut tester, spec);
            let first = tester.bounds(&find::label(Role::Button, "Do not accept these"));
            let second = tester.bounds(&find::label(Role::Button, "Accept all of them"));
            assert!(second.y0 >= first.y1, "stacked: {first:?} {second:?}");
            assert!(second.y1 <= 260.0, "on screen: {second:?}");
            tester.tap(find::label(Role::Button, "Accept all of them"));
            assert_eq!(poll(&mut alert), answered("ok"));
        });
    }

    #[test]
    fn dropping_the_pending_presentation_removes_the_dialog() {
        isolated(|| {
            let mut tester = tester();
            let alert = present(&mut tester, two());
            assert!(shown(&tester));
            drop(alert);
            tester.pump_and_settle();
            assert!(!shown(&tester));
            assert_eq!(pending(), None);
        });
    }

    #[test]
    fn a_host_removed_while_the_dialog_is_up_resolves_host_lost() {
        isolated(|| {
            let mut tester = tester();
            let mut alert = present(&mut tester, two());
            tester.state_mut().no_host = true;
            tester.pump_and_settle();
            assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::HostLost)));
            assert_eq!(pending(), None);
            assert!(!shown(&tester));
        });
    }

    #[test]
    fn a_dropped_tree_resolves_host_lost() {
        isolated(|| {
            let mut tester = tester();
            let mut alert = present(&mut tester, two());
            drop(tester);
            assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::HostLost)));
        });
    }
}
