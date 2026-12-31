//! `RenderRoot`'s event pass: the contact gate, the overlay route and the
//! dispatch into the root widget, with the capture, focus, hover and request
//! bookkeeping the root keeps across passes.

use std::any::Any;
use std::num::NonZeroU64;
use std::rc::{Rc, Weak};

use kurbo::{Point, Vec2};

use super::{FocusRun, OverlayRoute, RenderRoot, advance_focus_epoch_past};
use crate::anim::FrameTime;
use crate::event::{
    ContactFrame, ContactPass, EditCommand, EventCtx, EventOutcome, EventResult, FileDropEvent,
    FileDropPhase, ImeState, InputClockPass, InputEvent, Key, KeyEvent, Modifiers, ModifiersPass,
    NamedKey, OverlayEvent, OverlayEventKind, PlatformTextInputPass, PointerButton, PointerDetails,
    PointerId, PointerPhase, PointerSource, RequestPass,
};
use crate::focus_handle::{Deferral, Intent, PressPass};
use crate::focus_scope::FocusTarget;
use crate::input::{MOUSE_SLOP, TOUCH_SLOP};
use crate::overlay::{OutsideTap, OverlayHit, OverlayInput, OverlayKey, OverlayPod};
use crate::semantics::{note_action_handled, owned_slot};
use crate::shortcuts::{
    AmbientHints, Chord, DeliveryProbe, KeyForwardPass, MenuCommand, MenuTrigger, ShortcutId,
};
use crate::tree::WidgetPod;
use crate::view::{ChangeFlags, View};
use crate::widget::{ChildPod, FocusGrant};
use crate::window_control::{
    MenuItemChange, MenuItemUpdate, forward_native_menu_item_updates, take_menu_item_updates,
};

/// Per-dispatch state the steps of `RenderRoot::event` share, read after the overlay route.
struct DispatchFrame {
    pointer_id: PointerId,
    /// A non-claimant contact down a live capture (rule (c)).
    secondary: bool,
    live_focus_epoch: u64,
    candidate_focus_epoch: u64,
    /// The claimant the live session committed as the pass opened (`RenderRoot::focus_holder`).
    holder_before: Option<u64>,
    focus_active_before: bool,
    /// Only an uncaptured `Move` may claim hover.
    hover_pass: bool,
    /// A non-`secondary` `Down`/`Up`/`Cancel` ends hover.
    hover_ends: bool,
    hover_epoch: u64,
    hover_was_active: bool,
    /// The link identity before this pass; a change away from `Some` asks for the frame.
    hover_link_before: Option<u64>,
    root_identity: u64,
    /// Any claimant `Move`, captured included, so a drag keeps its cursor outside its bounds.
    cursor_pass: bool,
    /// The root widget itself holds the live contacts opt-in, rather than a pod below it.
    contacts_captor_is_root: bool,
    /// A pointer `Down`, bare or routed to a floated surface.
    press_down: bool,
    /// A traversal grant pass (`traverse_focus`); `root_grant` when the root widget is its target.
    grant: bool,
    root_grant: bool,
    /// The root pod's semantics base, matched against a routed action's target.
    root_semantics_id: Option<NonZeroU64>,
    /// A held key's release whose press was left to the platform: the root leaves it too.
    release_left_to_platform: bool,
}

/// What the root widget's dispatch reported, read off its `EventCtx`.
struct RootDispatch {
    handled: bool,
    needs_redraw: bool,
    captured: bool,
    hover_claimed: bool,
    focus_req: bool,
    /// The claim's first pod's `inspect_id`, or `ROOT_STOP` when the root widget claimed.
    focus_claimant: u64,
    /// The claim came from a pod already on the live focus chain.
    focus_req_from_live: bool,
    focus_rel: bool,
    /// A pointer `Down` that kept the live session (`EventCtx::keep_focus`).
    kept_focus: bool,
    ime: Option<ImeState>,
    ime_published: bool,
    /// The root widget opted into the other contacts during this dispatch.
    root_opted_in: bool,
    /// A `Key`/`KeyUp` a widget left to the platform (`EventCtx::leave_key_to_platform`).
    left_to_platform: bool,
    /// The scroll distance widgets consumed during this dispatch.
    scroll_consumed: Vec2,
}

/// The root widget's stop id: no `ChildPod::inspect_id` is `0`.
const ROOT_STOP: u64 = 0;

/// One pod the focus-traversal walk can stop on.
struct FocusStop {
    /// The pod's `inspect_id`, or `ROOT_STOP`: the grant's target.
    id: u64,
    /// The floated surface holding the pod, whose owner the grant is addressed through.
    surface: Option<OverlayKey>,
    /// Whether the pod and every ancestor hold live focus links.
    current: bool,
    /// Whether this stop is the session's holder: the deepest `current` stop of the walk.
    holder: bool,
    /// A focusable pod Tab may land on; `false` for a host bound by `PaintCtx::bind_focus_host`.
    tab: bool,
}

/// The traversal walk's state: the floated pods the last paint drew, the host-bound stop ids,
/// and the stops so far.
struct FocusWalk<'a> {
    floated: &'a [(OverlayPod, OverlayHit)],
    hosts: &'a [u64],
    stops: Vec<FocusStop>,
}

impl FocusWalk<'_> {
    /// Visit `pod` and its traversable subtree in pre-order; `chain` is the ancestors' live focus.
    fn visit(&mut self, pod: &ChildPod, chain: bool, mut surface: Option<OverlayKey>) {
        let floated = self
            .floated
            .iter()
            .find(|(float, _)| std::ptr::eq(float.as_ptr(), pod));
        if let Some((_, hit)) = floated {
            // A transparent surface takes no input, so nothing in it is a stop either.
            if hit.input == OverlayInput::Transparent {
                return;
            }
            surface = Some(hit.key);
        }
        let chain = chain && pod.holds_live_focus();
        let widget = pod.widget();
        let tab = widget.is_focusable();
        if tab || (!self.hosts.is_empty() && self.hosts.contains(&pod.inspect_id().0)) {
            self.stops.push(FocusStop {
                id: pod.inspect_id().0,
                surface,
                current: chain,
                holder: false,
                tab,
            });
        }
        widget.visit_focus_children(&mut |child| self.visit(child, chain, surface));
    }
}

/// `Some(backward)` for a bare Tab or Shift+Tab, the keys focus traversal answers.
/// A plain Escape closes a modal pod; one with a modifier is a chord for the table.
fn is_bare_escape(key: &KeyEvent) -> bool {
    key.key == Key::Named(NamedKey::Escape) && key.modifiers == Modifiers::default()
}

fn traversal_direction(key: &KeyEvent) -> Option<bool> {
    let mods = key.modifiers;
    let bare = !(mods.ctrl || mods.alt || mods.meta);
    (key.key == Key::Named(NamedKey::Tab) && bare).then_some(mods.shift)
}

/// `id`'s delivery: bare, or through the owner of the floated pod that stamped it.
fn shortcut_delivery(id: ShortcutId, overlay: Option<OverlayKey>) -> InputEvent {
    match overlay {
        None => InputEvent::Shortcut(id),
        Some(key) => InputEvent::Overlay(OverlayEvent {
            key,
            kind: OverlayEventKind::Shortcut(id),
        }),
    }
}

/// The key a replay of `chord` presses: a single letter uppercased when Shift is held.
fn replay_key(chord: &Chord) -> Key {
    match &chord.key {
        Key::Character(text)
            if chord.mods.shift
                && text.chars().count() == 1
                && text.chars().all(char::is_alphabetic) =>
        {
            Key::Character(text.to_uppercase())
        }
        key => key.clone(),
    }
}

/// The root with `menu_replay` naming the item being replayed; dropping it clears the marker on
/// every exit path, an unwinding handler included.
struct MenuReplay<'a, State: 'static, V: View<State>>(&'a mut RenderRoot<State, V>);

impl<'a, State: 'static, V: View<State>> MenuReplay<'a, State, V> {
    fn enter(root: &'a mut RenderRoot<State, V>, item: Rc<str>) -> Self {
        root.menu_replay = Some(item);
        Self(root)
    }
}

impl<State: 'static, V: View<State>> Drop for MenuReplay<'_, State, V> {
    fn drop(&mut self) {
        self.0.menu_replay = None;
    }
}

/// What a frust-owned Edit menu item does when it fires: the focused widget's edit command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuEdit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// The Edit item a menu id names. These are the reserved ids the desktop shell gives its
/// `MenuItemSpec::Edit` items (`MenuEditCommand::id` in `frust-shell-desktop`, which sits above
/// this crate and so cannot be named here); an app item never carries one. The same four
/// literals are `MenuEditCommand::id` in `crates/frust-shell-desktop/src/config.rs`; the test in
/// `crates/frust/tests/menu_edit_items.rs` that walks every `MenuEditCommand` ties the two.
fn menu_edit(id: &str) -> Option<MenuEdit> {
    match id {
        "frust.edit.cut" => Some(MenuEdit::Cut),
        "frust.edit.copy" => Some(MenuEdit::Copy),
        "frust.edit.paste" => Some(MenuEdit::Paste),
        "frust.edit.select_all" => Some(MenuEdit::SelectAll),
        _ => None,
    }
}

/// Log, once per chord, the enabled menu items that share it.
fn warn_duplicate_chords(commands: &[MenuCommand]) {
    let enabled = |c: &&MenuCommand| c.enabled && c.chord.is_some();
    for (i, command) in commands.iter().enumerate().filter(|(_, c)| enabled(c)) {
        let same = |c: &&MenuCommand| enabled(c) && c.chord == command.chord;
        if commands[..i].iter().any(|c| same(&c)) {
            continue;
        }
        let ids: Vec<&str> = commands.iter().filter(same).map(|c| &*c.id).collect();
        if ids.len() > 1 {
            log::warn!(
                "frust-core: menu items {ids:?} share a chord; its key fires the first, {}",
                ids[0]
            );
        }
    }
}

/// A pointer `Down`, bare or routed to a floated surface: what ends a keyboard-origin focus.
fn is_pointer_down(event: &InputEvent) -> bool {
    let pointer = match event {
        InputEvent::Pointer(pointer) => pointer,
        InputEvent::Overlay(OverlayEvent {
            kind: OverlayEventKind::Pointer(pointer),
            ..
        }) => pointer,
        _ => return false,
    };
    pointer.phase == PointerPhase::Down
}

/// Contact gate, first half: unwrap a contact (plain or detailed) into a bare `Pointer` (returned,
/// for the caller to hold), name it and say what it reports. A bare `Pointer` is the mouse; other
/// events keep the enclosing pass's contact and details.
fn unwrap_contact(event: &InputEvent) -> (Option<InputEvent>, PointerId, PointerDetails) {
    match event {
        InputEvent::PointerContact {
            pointer_id,
            event: pointer,
        } => (
            Some(InputEvent::Pointer(*pointer)),
            *pointer_id,
            PointerDetails::for_pointer(*pointer_id),
        ),
        InputEvent::PointerContactDetailed {
            pointer_id,
            event: pointer,
            details,
        } => (Some(InputEvent::Pointer(*pointer)), *pointer_id, *details),
        InputEvent::Pointer(_) => (
            None,
            PointerId::MOUSE,
            PointerDetails::for_pointer(PointerId::MOUSE),
        ),
        _ => (
            None,
            crate::event::current_pointer_id(),
            crate::event::current_pointer_details(),
        ),
    }
}

impl<State: 'static, V: View<State>> RenderRoot<State, V> {
    /// Move the input clock forward to `now`, never back. A shell calls it before
    /// [`event`](Self::event) with a time on the same clock it passes to `paint`.
    pub fn advance_input_time(&mut self, now: FrameTime) {
        self.input_clock = self.input_clock.max(now);
    }

    /// The raw input clock an event dispatch reads: the last paint's, moved forward by
    /// [`advance_input_time`](Self::advance_input_time).
    pub fn input_time(&self) -> FrameTime {
        self.input_clock
    }

    /// Deliver an input event to the widget tree. The outcome's `handled` is the dispatch's
    /// result; `needs_redraw` is set when a widget consumed the event or asked for a redraw, and
    /// for a hover that ended with nothing taking it (the one repaint no widget can request). The
    /// pass never rebuilds or repaints: the shell runs [`RenderRoot::rebuild`] afterwards, which
    /// itself calls this sequentially with [`InputEvent::Housekeeping`].
    ///
    /// Beside the outcome it resolves the cursor ([`RenderRoot::cursor`], on a pointer `Move`),
    /// the clipboard write and paste request (every pass), the IME state and the focus epoch. A
    /// [`FileDropPhase::Drop`]/`Cancel` is followed in the same call by a [`FileDropPhase::Ended`]
    /// broadcast; an unhandled `Key` not left to the platform goes on (`dispatch_declined_key`). A
    /// `Key` is held (`held_keys`) until its `KeyUp`, delivered with the release of the shortcut
    /// that answered it; a `KeyUp` for a key not held, or a native menu chord's `Key`, is dropped.
    pub fn event(&mut self, state: &mut State, event: &InputEvent) -> EventOutcome {
        // Ahead of every early return: the readback never describes an earlier key.
        if matches!(event, InputEvent::Key(_) | InputEvent::KeyUp(_)) {
            self.key_left_to_platform = false;
        }
        // A half-rebuilt tree gets no input (`RenderRoot::rebuild`).
        if self.awaits_teardown() {
            return EventOutcome::default();
        }
        self.apply_app_focus_options();
        let _hints = AmbientHints::enter(&self.last_hints);
        let _modifiers = ModifiersPass::enter(pass_modifiers(event, self.modifiers));
        let _text_input = PlatformTextInputPass::enter(self.platform_text_input);
        let outcome = match event {
            InputEvent::Key(key) if self.menu_replay.is_none() && self.native_menu_key(key) => {
                return EventOutcome::default();
            }
            InputEvent::Key(key) => self.press_key(state, event, key),
            InputEvent::KeyUp(key) => match self.release_key(state, key) {
                Some(outcome) => outcome,
                None => return EventOutcome::default(),
            },
            InputEvent::Housekeeping => return self.dispatch_pass(state, event, None).0,
            _ => self.dispatch_pass(state, event, None).0,
        };
        self.finish_event(state, outcome)
    }

    /// The end of a non-`Housekeeping` event pass: owed focus returns and handle refreshes.
    pub(super) fn finish_event(
        &mut self,
        state: &mut State,
        mut outcome: EventOutcome,
    ) -> EventOutcome {
        // A return owed when an event beats the rebuild runs after it, so that event never
        // reaches the restored control; nested deliveries call `dispatch_pass`, never this.
        // An explicit handle request wins over an owed return (`crate::focus_handle`).
        if self.run_focus_handles(state, FocusRun::EventEnd) || self.run_focus_return(state) {
            outcome.needs_redraw = true;
        }
        // A request kept for the rebuild needs that frame.
        if self.focus_request_waiting() {
            outcome.needs_redraw = true;
        }
        if self.refresh_focus_handles() {
            outcome.needs_redraw = true;
        }
        outcome
    }

    /// `event`'s body, as a traversal grant pass when `grant` is `Some(root_is_target)`; also
    /// returns whether a focus claim was honoured.
    pub(super) fn dispatch_pass(
        &mut self,
        state: &mut State,
        event: &InputEvent,
        grant: Option<bool>,
    ) -> (EventOutcome, bool) {
        let release_left = std::mem::take(&mut self.release_left_to_platform);
        // The readback describes the last key pass that ran: false when this one returns early.
        if matches!(event, InputEvent::Key(_) | InputEvent::KeyUp(_)) {
            self.key_left_to_platform = false;
        }
        let Some(root_id) = self.root_id.filter(|_| !self.awaits_teardown()) else {
            return (EventOutcome::default(), false);
        };
        self.trap_modal_focus();
        let (unwrapped, pointer_id, details) = unwrap_contact(event);
        let event = unwrapped.as_ref().unwrap_or(event);
        // Counted before the gate and the overlay route can swallow it, and only for the bare
        // `Down`: the overlay route's re-entry carries an `Overlay` event, so no `Down` counts
        // twice (`EventCtx::pointer_press_seq`).
        if matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Down) {
            ContactPass::count_press();
        }
        if is_pointer_down(event) {
            self.set_keyboard_focus(false);
        }
        // Advanced before the gate and the overlay route, so a `Move`, `Down` or `Cancel` either
        // of them swallows still moves the pending blur on. An `Up` either swallows consumes it
        // WITHOUT blurring (both return below, before the release): the press did not end on the
        // main tree, so nothing there saw it end as a tap (`advance_pending_blur`).
        let blur_on_up = self.advance_pending_blur(event, pointer_id);
        let Some(secondary) = self.gate_contact(event, pointer_id) else {
            return (EventOutcome::default(), false);
        };
        // Published for the whole dispatch, file-drop follow-up included (`EventCtx::pointer_id`
        // and `pointer_details`, the contact opt-in, `ChildPod::set_active`); restored on drop at
        // the end of this call.
        let contact_pass = ContactPass::enter(pointer_id, secondary).carrying(details);
        let _clock = InputClockPass::enter(self.input_clock);

        // A pointer over a floated surface reaches nothing below, not even the blur rule.
        let carried = match self.route_overlay(state, event) {
            OverlayRoute::Consumed(outcome) => return (outcome, false),
            OverlayRoute::Continue(outcome) => outcome,
        };
        let mut frame = self.open_frame(event, pointer_id, secondary, grant);
        frame.release_left_to_platform = release_left && matches!(event, InputEvent::KeyUp(_));
        let Some(pod) = self.tree.pod_mut(root_id) else {
            // Keep the outcome an outside-tap notification already produced.
            self.publish_focus_session();
            return (carried, false);
        };
        // Opened empty, so a request from a dispatch no root drove cannot leak in; closed by
        // `resolve_requests`, before the file-drop follow-up opens its own.
        let request_slot = RequestPass::enter();
        let forward_slot = KeyForwardPass::enter();
        // Counts the pass's releases; closed by `resolve_focus_session`, which settles the holder.
        self.holder_release = Some(0);
        let mut root = Self::dispatch_root(pod, &mut self.pending, &frame, state, event);
        // Release-then-commit: only a landing grant ends the old session (`traverse_focus`).
        if frame.grant && root.focus_req {
            self.release_focus_session();
        }
        if root.kept_focus {
            // Pods may have stamped the candidate epoch for a claim that was then ignored.
            self.burned_epoch = self.burned_epoch.max(frame.candidate_focus_epoch);
        }
        root.ime_published = root.ime.is_some();
        self.publish_ime(event, root.focus_req, root.ime.take());
        let focus_claim_honoured = self.commit_event(event, &frame, &root, &contact_pass);
        if blur_on_up && !focus_claim_honoured {
            self.release_focus_session();
            self.focus_returns.forget();
        }
        self.resolve_focus_session(&frame, focus_claim_honoured, &root);
        if focus_claim_honoured {
            self.commit_focus_target(event);
        }
        self.record_key_forward(forward_slot.take());
        drop(forward_slot);
        self.resolve_hover(&frame, root.hover_claimed);
        self.resolve_requests(request_slot, frame.cursor_pass);
        if let InputEvent::Key(key) | InputEvent::KeyUp(key) = event {
            self.key_left_to_platform = root.left_to_platform;
            if matches!(event, InputEvent::Key(_)) {
                self.mark_held_left_to_platform(&key.key, root.left_to_platform);
            }
        }
        // A key left to the platform skips the whole declined-key chain.
        let carried = if root.handled || root.left_to_platform {
            carried
        } else {
            self.dispatch_declined_key(state, event, carried)
        };
        let mut outcome = self.build_outcome(&frame, &root, carried);
        self.file_drop_follow_up(state, event, &mut outcome);
        (outcome, focus_claim_honoured)
    }

    /// Contact gate, second half: `Some(secondary)` for a routed pointer (see `contact_route`),
    /// `Some(false)` for any other event, `None` to drop the event. Writes nothing.
    fn gate_contact(&self, event: &InputEvent, pointer_id: PointerId) -> Option<bool> {
        if matches!(event, InputEvent::Pointer(_)) {
            // `None` is rule (b), or rule (c) for a captor that did not opt in.
            self.contact_route(pointer_id)
        } else {
            Some(false)
        }
    }

    /// Open the focus-epoch bracket (claims are stamped with a candidate epoch so older links
    /// strand by arithmetic; `resolve_focus_session` commits it or not) and read the pass flags.
    /// A grant's candidate skips the epoch its release would take. Writes no root field;
    /// publishes the live focus session.
    fn open_frame(
        &self,
        event: &InputEvent,
        pointer_id: PointerId,
        secondary: bool,
        grant: Option<bool>,
    ) -> DispatchFrame {
        let live_focus_epoch = self.focus_epoch;
        let burned = self.burned_epoch;
        let mut candidate_focus_epoch = advance_focus_epoch_past(live_focus_epoch, burned);
        if grant.is_some() && (self.focus_active || self.ime_state.is_some()) {
            candidate_focus_epoch = advance_focus_epoch_past(candidate_focus_epoch, burned);
        }
        crate::widget::set_live_focus_session(
            self.root_identity,
            live_focus_epoch,
            candidate_focus_epoch,
        );
        // `docs/LIMITATIONS.md`'s `hover-window-leave-standing` covers the ending rule.
        let is_move = matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Move);
        let hover_ends = !secondary
            && matches!(
                event,
                InputEvent::Pointer(p)
                    if matches!(
                        p.phase,
                        PointerPhase::Down | PointerPhase::Up | PointerPhase::Cancel
                    )
            );
        DispatchFrame {
            pointer_id,
            secondary,
            live_focus_epoch,
            candidate_focus_epoch,
            holder_before: self.focus_holder.filter(|_| self.focus_active),
            focus_active_before: self.focus_active,
            hover_pass: is_move && self.capture_claimant.is_none(),
            hover_ends,
            hover_epoch: self.hover_epoch,
            hover_was_active: self.hover_active,
            hover_link_before: self.hover_link,
            root_identity: self.root_identity,
            cursor_pass: !secondary && is_move,
            contacts_captor_is_root: self.capture_claimant.is_some()
                && self.capture_contacts
                && self.contacts_captor_is_root,
            press_down: is_pointer_down(event),
            grant: grant.is_some(),
            root_grant: grant == Some(true),
            root_semantics_id: self.root_semantics_id.get(),
            release_left_to_platform: false,
        }
    }

    /// Dispatch `event` into the root widget (forward-only down the active path for a
    /// non-claimant contact) and read its context back. Writes `pending` (`LAYOUT`) when the
    /// dispatch dirtied anything; clears the thread-local hover claimant first.
    fn dispatch_root(
        pod: &mut WidgetPod,
        pending: &mut ChangeFlags,
        frame: &DispatchFrame,
        state: &mut State,
        event: &InputEvent,
    ) -> RootDispatch {
        // The claimant pod this dispatch records, if any (see `hover_link`).
        crate::widget::clear_hover_claimant();
        crate::widget::clear_focus_claimant();
        let press = PressPass::open(frame.press_down && frame.focus_active_before);
        let state_any: &mut dyn Any = state;
        let mut ctx = EventCtx::new(state_any, pod.origin(), pod.size());
        // Seed the root widget's focus and hover state; deeper pods thread their own.
        ctx.set_has_focus(frame.focus_active_before);
        ctx.set_hovered(frame.hover_was_active);
        ctx.set_hover_epoch(frame.hover_epoch);
        ctx.set_hover_eligible(frame.hover_pass);
        // Tells a dropping pod's destructor this root's link apart (see `root_identity`).
        ctx.set_hover_root(frame.root_identity);
        if frame.root_grant {
            ctx.request_focus();
        }
        if frame.release_left_to_platform {
            ctx.leave_key_to_platform();
        }
        if matches!(event, InputEvent::Housekeeping) && crate::focus_handle::notice_names(ROOT_STOP)
        {
            ctx.set_focus_changed(true);
        }
        let owned_slot = match event {
            InputEvent::Semantics(action) => owned_slot(frame.root_semantics_id, action),
            _ => None,
        };
        ctx.set_semantics_slot(owned_slot);
        // Attributes a `capture_contacts` made by the root widget itself to the root.
        let contact_frame = ContactFrame::enter(frame.contacts_captor_is_root);
        let result = if frame.secondary && !frame.contacts_captor_is_root {
            // A walk that reached no pod falls back (see `ChildPod::event_child`).
            let widget = pod.widget_mut();
            let carrier = crate::event::secondary_walk_carrier();
            let (_, delivered) = crate::event::run_secondary_walk(event.clone(), || {
                widget.event(&mut ctx, &carrier)
            });
            match delivered {
                Some(result) => result,
                None => crate::event::without_secondary_walk(|| widget.event(&mut ctx, event)),
            }
        } else {
            pod.widget_mut().event(&mut ctx, event)
        };
        let root_opted_in = contact_frame.close().0;
        let kept_focus = press.kept();
        drop(press);
        let left_to_platform = matches!(event, InputEvent::Key(_) | InputEvent::KeyUp(_))
            && ctx.is_key_left_to_platform();
        // No pod recorded the claim: the root widget made it, re-claiming whenever a session stands.
        let (focus_claimant, focus_req_from_live) =
            crate::widget::take_focus_claimant().unwrap_or((ROOT_STOP, frame.focus_active_before));
        let handled = matches!(result, EventResult::Handled) && !left_to_platform;
        if handled && owned_slot.is_some() {
            note_action_handled();
        }
        // Fold every dirtying channel into `LAYOUT` (mirror of `paint_main_tree`'s
        // fold); the root sits in no pod, so its own consumption counts too.
        if ctx.needs_layout() || ctx.is_layout_path_dirty() || handled || ctx.needs_redraw() {
            *pending |= ChangeFlags::LAYOUT;
        }
        RootDispatch {
            handled,
            needs_redraw: ctx.needs_redraw() || handled,
            captured: ctx.is_pointer_captured(),
            hover_claimed: ctx.is_hover_claimed(),
            focus_req: ctx.is_focus_requested() && !kept_focus,
            focus_claimant,
            focus_req_from_live,
            focus_rel: ctx.is_focus_released(),
            kept_focus,
            // A kept press leaves the holder's surface exactly as it was.
            ime: ctx.take_ime_state().filter(|_| !kept_focus),
            ime_published: false,
            root_opted_in,
            left_to_platform,
            scroll_consumed: ctx.scroll_consumed(),
        }
    }

    /// IME publish: a hit-tested or focus-routed publish needs a live or opening session; an
    /// `Overlay` one must come from the session's owner surface (mirrors `paint_overlays`).
    /// Writes the IME state or releases the session; runs before the focus commit.
    fn publish_ime(&mut self, event: &InputEvent, focus_req: bool, ime: Option<ImeState>) {
        let publish_attributable = match event {
            InputEvent::Overlay(overlay) => focus_req || self.focus_surface == Some(overlay.key),
            _ => self.focus_active || focus_req,
        };
        match ime {
            Some(_) if !publish_attributable => {}
            Some(ime) if !ime.active => {
                self.release_focus_session();
            }
            Some(ime) => self.store_ime_state(Some(ime)),
            None => {}
        }
    }

    /// Per-variant commit, then the takeover check. Returns whether a focus claim was honoured
    /// (an arm may ignore one); writes `capture_claimant`, `capture_contacts`,
    /// `contacts_captor_is_root`, `focus_surface` and, through its writers, the focus session.
    fn commit_event(
        &mut self,
        event: &InputEvent,
        frame: &DispatchFrame,
        root: &RootDispatch,
        contact_pass: &ContactPass,
    ) -> bool {
        let mut focus_claim_honoured = false;
        let hosted = match event {
            InputEvent::Overlay(overlay) => self.is_hosted_overlay(overlay.key),
            _ => false,
        };
        match event {
            // A non-claimant contact (rule (c)): no capture, no blur.
            InputEvent::Pointer(_) if frame.secondary => {
                focus_claim_honoured = self.commit_focus_request(root);
            }
            // Unreachable: the contact gate unwrapped every contact.
            InputEvent::PointerContact { .. } | InputEvent::PointerContactDetailed { .. } => {}
            InputEvent::Pointer(pointer) => {
                focus_claim_honoured = self.commit_pointer(
                    pointer.phase,
                    pointer.position,
                    frame.pointer_id,
                    root,
                    contact_pass,
                );
            }
            // Hit-tested and focus-routed input, the file-drop `Ended` broadcast, a shortcut
            // (a key press: its declarer may move focus, e.g. to a search field) and a routed
            // accessibility action (its owner may claim focus likewise).
            InputEvent::Scroll { .. }
            | InputEvent::Scale(_)
            | InputEvent::FileDrop(_)
            | InputEvent::Key(_)
            | InputEvent::KeyUp(_)
            | InputEvent::Ime(_)
            | InputEvent::EditCommand(_)
            | InputEvent::Shortcut(_)
            | InputEvent::ShortcutReleased(_)
            | InputEvent::Semantics(_) => {
                focus_claim_honoured = self.commit_focus_request(root);
            }
            // A broadcast opens no gesture, claims no focus and blurs nothing; only
            // the IME publish above can move state on it.
            InputEvent::Housekeeping => {}
            InputEvent::Overlay(overlay) => {
                focus_claim_honoured =
                    self.commit_overlay(overlay, frame.pointer_id, root, contact_pass, hosted);
            }
        }
        // Takeover: a container released the opted-in captor, so the opt-in goes
        // too; the claimant latch stays until the claimant's own `Up`/`Cancel`. A hosted
        // subtree's releases are its own: they never touch the main tree's latch.
        if !frame.secondary
            && !hosted
            && self.capture_claimant.is_some()
            && contact_pass.capture_released()
        {
            self.capture_contacts = contact_pass.contacts_requested();
        }
        focus_claim_honoured
    }

    /// Honour an explicit focus request, then an explicit release; nothing captures or blurs.
    /// Returns whether a claim was honoured. `focus_surface` stays: the root cannot attribute a
    /// focus-routed claim, so the next paint re-resolves it from the pods' links.
    fn commit_focus_request(&mut self, root: &RootDispatch) -> bool {
        if root.focus_req {
            self.set_focus_active(true);
        }
        if root.focus_rel {
            self.release_focus_session();
            self.focus_returns.forget();
        }
        root.focus_req
    }

    /// Record the deepest traversal stop on the session a claim just committed, with the keyboard
    /// flag as it stands (a landing Tab step sets it after): the target a scope opening returns to.
    /// A claimant that is no stop records none (`FocusReturns::commit`). The floated surface `event` was routed through goes with it, so a scope closing before the
    /// next paint still knows the session is its own.
    fn commit_focus_target(&mut self, event: &InputEvent) {
        let surface = match event {
            InputEvent::Overlay(overlay) => Some(overlay.key),
            _ => None,
        };
        self.focus_returns.claim_through(self.focus_epoch, surface);
        let stop = self.focus_stops().into_iter().rfind(|stop| stop.current);
        let keyboard = self.keyboard_focus;
        let target = stop.map(|stop| FocusTarget {
            stop: stop.id,
            keyboard,
        });
        self.focus_returns.commit(target);
        if target.is_none() {
            // A kept target comes back with this claim's origin, not the one it was reached with.
            self.focus_returns.set_keyboard(keyboard);
        }
    }

    /// Grant the return a closed focus-return scope owes, consuming it (`crate::focus_scope`):
    /// a session still held inside the scope as it closed is ended first (a structural release),
    /// and so is the invoker's own, unchanged since the scope opened, when it sits on no traversal
    /// stop and the target is in the walk; any other live session is never taken over. Only a
    /// stop the walk the root would use now reaches is granted, with the keyboard flag it was
    /// committed with. Returns whether focus moved.
    pub(super) fn run_focus_return(&mut self, state: &mut State) -> bool {
        let Some(owed) = self.focus_returns.take_pending() else {
            return false;
        };
        let Some(target) = owed.target else {
            return false;
        };
        let ended = self.focus_active;
        if ended && owed.held != Some(self.focus_epoch) {
            let stops = self.focus_stops();
            let invoker_off_stop = owed.opened == Some(self.focus_epoch)
                && !stops.iter().any(|stop| stop.current)
                && stops.iter().any(|stop| stop.id == target.stop);
            if !invoker_off_stop {
                return false;
            }
        }
        if ended {
            self.release_focus_session();
        }
        let stops = self.focus_stops();
        let Some(stop) = stops.iter().find(|stop| stop.id == target.stop) else {
            return ended;
        };
        if !self.grant_focus(state, stop) {
            return ended;
        }
        self.set_keyboard_focus(target.keyboard);
        self.focus_returns.set_keyboard(target.keyboard);
        true
    }

    /// Commit a claimant (or uncaptured) pointer: a `Down` latches a capture and claims focus or
    /// arms a pending blur (`advance_pending_blur` decides it); an `Up`/`Cancel` (only the
    /// claimant's reaches here) clears the latch. A claim whose pass published no `ImeState`
    /// drops the previous holder's surface, unless the claimant already held a live link (a
    /// chrome re-claim). Returns whether a claim was honoured; writes the capture latch,
    /// `focus_surface` and focus session.
    fn commit_pointer(
        &mut self,
        phase: PointerPhase,
        position: Point,
        pointer_id: PointerId,
        root: &RootDispatch,
        contact_pass: &ContactPass,
    ) -> bool {
        match phase {
            PointerPhase::Down => {
                if root.captured {
                    // Rule (a): the capturing contact is the claimant.
                    self.latch_capture(pointer_id, contact_pass, root.root_opted_in);
                }
                if root.focus_req {
                    self.pending_blur = None;
                    self.set_focus_active(true);
                    // A hit-tested claim belongs to the main tree (see `focus_surface`).
                    self.focus_surface = None;
                    if !root.ime_published && !root.focus_req_from_live {
                        self.store_ime_state(None);
                    }
                    true
                } else {
                    // No widget on the pressed path took focus. Whether this is a blur is
                    // decided at the end of the gesture (`advance_pending_blur`): a press
                    // outside the focused widget blurs only if it ends as a tap, so a scroll
                    // drag that starts outside a focused text field keeps the keyboard up.
                    // The pointer's own travel decides (past its slop it is a drag), a second
                    // contact or a `Cancel` drops the blur, and a wheel scroll never blurred.
                    // Until then the focused pod keeps its link (the routers clear none on an
                    // unclaimed press), so the field keeps its caret, IME and keys; the tap's
                    // release strands that link by epoch.
                    // A press that kept the live session arms none.
                    if !root.kept_focus {
                        self.pending_blur = Some((pointer_id, position));
                    }
                    false
                }
            }
            PointerPhase::Up | PointerPhase::Cancel => {
                self.clear_capture();
                false
            }
            PointerPhase::Move => false,
        }
    }

    /// Advance the pending blur for a bare pointer event, before the contact gate and the overlay
    /// route. A `Move` of the pending pointer past its slop (`TOUCH_SLOP`, or `MOUSE_SLOP` for
    /// the mouse), a `Down` of another contact or a `Cancel` drops it; an `Up` of the pending
    /// pointer consumes it and returns `true`: a tap, which the caller blurs after the main-tree
    /// dispatch unless a claim was honoured.
    ///
    /// An `Up` the overlay route consumes (a surface floated under the held press, which must
    /// not dismiss the field) or the contact gate drops (another contact holds a capture, which
    /// only a floated surface capturing a hovering mouse's `Move` latches without a `Down`)
    /// still consumes it, and nothing blurs: the tap did not end on the main tree.
    fn advance_pending_blur(&mut self, event: &InputEvent, pointer_id: PointerId) -> bool {
        let InputEvent::Pointer(pointer) = event else {
            return false;
        };
        let Some((pending_id, down_at)) = self.pending_blur else {
            return false;
        };
        if pending_id != pointer_id {
            if pointer.phase == PointerPhase::Down {
                self.pending_blur = None;
            }
            return false;
        }
        match pointer.phase {
            PointerPhase::Move => {
                let slop = match pointer_id.source {
                    PointerSource::Mouse => MOUSE_SLOP,
                    PointerSource::Touch => TOUCH_SLOP,
                };
                if (pointer.position - down_at).hypot() > slop {
                    self.pending_blur = None;
                }
                false
            }
            PointerPhase::Up => {
                self.pending_blur = None;
                true
            }
            PointerPhase::Cancel => {
                self.pending_blur = None;
                false
            }
            PointerPhase::Down => false,
        }
    }

    /// Commit a floated surface's input: a real gesture, but never the blur branch (a toolbar tap
    /// must not drop the selection it acts on), and `focus_surface` is not written. Returns
    /// whether a claim was honoured; writes the capture latch and the focus session.
    fn commit_overlay(
        &mut self,
        overlay: &OverlayEvent,
        pointer_id: PointerId,
        root: &RootDispatch,
        contact_pass: &ContactPass,
        hosted: bool,
    ) -> bool {
        // No container blur sweep runs for a floated press, so a session
        // another surface owns is retired whole (`paint_overlays` does the rest).
        if root.focus_req {
            if self.focus_surface.is_some_and(|owner| owner != overlay.key) {
                self.release_focus_session();
            }
            self.set_focus_active(true);
        }
        if root.focus_rel {
            self.release_focus_session();
            self.focus_returns.forget();
        }
        // Mirrored on any phase, so its follow-ups route down the capture path, even outside.
        if root.captured {
            self.latch_capture(pointer_id, contact_pass, root.root_opted_in);
        }
        // Released on an overlay `Up`/`Cancel` too, or the standing latch
        // would short-circuit the overlay route for every surface. Rule: a hosted surface's
        // event never releases it. Its input quotes a hosted id, not a floated key, and carries
        // the current pointer id, so it could not tell a main-tree capture from its own; a
        // capture taken inside a hosted subtree is never latched here (`HostedSurface::forward`).
        if let OverlayEventKind::Pointer(pointer) = &overlay.kind
            && matches!(pointer.phase, PointerPhase::Up | PointerPhase::Cancel)
            && !hosted
            && self
                .capture_claimant
                .is_none_or(|claimant| claimant == pointer_id)
        {
            self.clear_capture();
        }
        // A gone marker's gesture has ended: nothing more is expected under its id.
        if hosted
            && let OverlayEventKind::Pointer(pointer) = &overlay.kind
            && matches!(pointer.phase, PointerPhase::Up | PointerPhase::Cancel)
            && !self
                .hosted_surface_frames
                .iter()
                .any(|frame| frame.id.overlay_key() == overlay.key)
        {
            self.hosted_keys.retain(|known| *known != overlay.key);
        }
        root.focus_req
    }

    /// Whether `key` is a hosted surface's: one the last paint published, or one this root saw
    /// input for until the first gesture end that arrives after its marker is gone, so a late
    /// `Up` or `Cancel` is still recognised. Remembers every live id it is asked about.
    fn is_hosted_overlay(&mut self, key: OverlayKey) -> bool {
        let live = self
            .hosted_surface_frames
            .iter()
            .any(|frame| frame.id.overlay_key() == key);
        if live {
            self.remember_hosted_key(key);
            return true;
        }
        self.hosted_keys.contains(&key)
    }

    /// Record `key` as hosted; a long list sheds the ids whose markers are gone.
    pub(super) fn remember_hosted_key(&mut self, key: OverlayKey) {
        if self.hosted_keys.contains(&key) {
            return;
        }
        if self.hosted_keys.len() >= 32 {
            let frames = &self.hosted_surface_frames;
            self.hosted_keys
                .retain(|known| frames.iter().any(|f| f.id.overlay_key() == *known));
        }
        self.hosted_keys.push(key);
    }

    /// Latch `pointer_id` as the capture claimant. The opt-in is read from the pass, so a captor
    /// below a component boundary counts. Writes the three capture fields.
    fn latch_capture(&mut self, pointer_id: PointerId, pass: &ContactPass, root_opted_in: bool) {
        self.capture_claimant = Some(pointer_id);
        self.capture_contacts = pass.contacts_requested();
        self.contacts_captor_is_root = root_opted_in;
    }

    /// Clear the capture latch and its contacts opt-in. Writes the three capture fields.
    fn clear_capture(&mut self) {
        self.capture_claimant = None;
        self.capture_contacts = false;
        self.contacts_captor_is_root = false;
    }

    /// Session resolution: an ended session strands everything (past the candidate); an honoured
    /// claim commits the candidate (outside a grant, clearing the keyboard flag); else the live
    /// epoch stays. A claim from the live chain keeps the holder generation through the pass's
    /// own releases, any other claim moves it at least once, and without a claim each release
    /// moves it. Assistive technology is told when the claimant differs from the one the session
    /// committed (an ancestor or the root widget re-claiming over the holder is one), or when the
    /// pass released without a claim. Closes `holder_release`; writes `focus_epoch`,
    /// `focus_holder` and `focus_holder_epoch`, publishes the session.
    fn resolve_focus_session(
        &mut self,
        frame: &DispatchFrame,
        focus_claim_honoured: bool,
        root: &RootDispatch,
    ) {
        if focus_claim_honoured && !frame.grant {
            self.set_keyboard_focus(false);
        }
        let released = self.holder_release.take().unwrap_or(0);
        let session_ended = frame.focus_active_before && !self.focus_active;
        let claimed = focus_claim_honoured && !session_ended;
        let moves = match (claimed, root.focus_req_from_live) {
            (true, true) => 0,
            (true, false) => released.max(1),
            (false, _) => released,
        };
        // The holder releasing and claiming again in one pass names the same widget.
        let told = if claimed {
            frame.holder_before != Some(root.focus_claimant)
        } else {
            released > 0
        };
        self.advance_focus_holder(moves, told);
        if claimed {
            self.focus_holder = Some(root.focus_claimant);
        }
        self.focus_epoch = if session_ended {
            advance_focus_epoch_past(frame.candidate_focus_epoch, self.burned_epoch)
        } else if focus_claim_honoured {
            frame.candidate_focus_epoch
        } else {
            frame.live_focus_epoch
        };
        self.publish_focus_session();
    }

    /// Hover resolution: advancing the epoch strands every stamp this pass did not renew; a
    /// claim counts only on a hover pass. Drains the hover claimant; writes `hover_epoch`,
    /// `hover_active`, `hover_link` and the live hover link.
    fn resolve_hover(&mut self, frame: &DispatchFrame, hover_claimed: bool) {
        let hover_claimant = crate::widget::take_hover_claimant();
        if frame.hover_pass || frame.hover_ends {
            self.hover_epoch = self.hover_epoch.wrapping_add(1);
            self.hover_active = frame.hover_pass && hover_claimed;
            // Link identity for the paint-epoch fold; `0` is a root-widget claim.
            self.hover_link = self.hover_active.then(|| hover_claimant.unwrap_or(0));
            // Republish the link a dropping pod checks (see `ChildPod`'s `Drop`);
            // epoch `0` while nothing holds one.
            crate::event::set_live_hover_link(
                self.root_identity,
                if self.hover_active {
                    self.hover_epoch
                } else {
                    0
                },
            );
        }
    }

    /// Request resolution: close `request_slot` and commit what it collected. The cursor commits
    /// only on a cursor pass (last request wins, none means `Default`); writes `cursor`,
    /// `pending_clipboard_write` and `pending_paste_request`.
    fn resolve_requests(&mut self, request_slot: RequestPass, cursor_pass: bool) {
        let requested = request_slot.take();
        if cursor_pass {
            self.cursor = requested.cursor.unwrap_or_default();
        }
        // The clipboard commits every pass; a paste request is raised, never
        // lowered, so a shell that skips a drain answers late rather than never.
        if let Some(text) = requested.clipboard_write {
            self.pending_clipboard_write = Some(text);
        }
        self.pending_paste_request |= requested.paste_request;
    }

    /// Offer a `Key` the focus path declined, each delivery a full pass of its own, until one is
    /// answered: as `OverlayEventKind::Key` to the focus session's forward target, then (an
    /// Escape) to the topmost modal pod, then to the last paint's shortcut declarations in tier
    /// order (`ShortcutTable::candidates`), masked to the modal pod's own, then to the menu item
    /// it presses (`menu_item_for`), then (a bare Tab or Shift+Tab, unless
    /// [`RenderRoot::set_tab_traversal`] is off) to `traverse_focus`. Only an interactive pod
    /// takes keys. Folds every delivery's outcome into `carried`.
    fn dispatch_declined_key(
        &mut self,
        state: &mut State,
        event: &InputEvent,
        mut carried: EventOutcome,
    ) -> EventOutcome {
        let InputEvent::Key(key) = event else {
            return carried;
        };
        let interactive = |hit: &&OverlayHit| hit.input == OverlayInput::Interactive;
        let (modal, top_overlay) = self.key_reach();
        let forward = self.live_key_forward().filter(|pod| {
            self.overlay_hits
                .iter()
                .filter(interactive)
                .any(|hit| hit.key == *pod)
        });
        let escape = modal.filter(|pod| is_bare_escape(key) && forward != Some(*pod));
        for pod in forward.into_iter().chain(escape) {
            let kind = OverlayEventKind::Key(key.clone());
            let delivery = InputEvent::Overlay(OverlayEvent { key: pod, kind });
            if self.deliver_declined(state, &delivery, &mut carried) {
                return carried;
            }
        }
        // A repeat of a key not held has no entry to record a shortcut against, so is offered none.
        let offered = !key.repeat || self.key_is_held(&key.key);
        let candidates =
            offered.then(|| self.shortcuts.candidates(key, top_overlay, modal.is_some()));
        for (id, overlay) in candidates.into_iter().flatten() {
            // A floated pod is reached only through its owner's slot, never by a bare broadcast.
            let delivery = shortcut_delivery(id, overlay);
            if self.deliver_declined(state, &delivery, &mut carried) {
                // Recorded for the key's release, which is delivered by this id, not a re-match.
                self.record_held_shortcut(state, &key.key, (id, overlay), &mut carried);
                return carried;
            }
        }
        if let Some(item) = offered.then(|| self.menu_item_for(key)).flatten() {
            self.fire_menu_item(state, item, top_overlay, modal.is_some(), &mut carried);
            return carried;
        }
        if let Some(backward) = traversal_direction(key).filter(|_| self.tab_traversal) {
            self.traverse_focus(state, backward, &mut carried);
        }
        carried
    }

    /// The topmost modal pod, and the pod whose declarations a key reaches first: that modal pod,
    /// else the topmost interactive one.
    fn key_reach(&self) -> (Option<OverlayKey>, Option<OverlayKey>) {
        let modal = self.overlay_hits.iter().rev().find(|hit| hit.is_modal());
        let modal = modal.map(|hit| hit.key);
        let top = modal.or_else(|| {
            let interactive = |hit: &&OverlayHit| hit.input == OverlayInput::Interactive;
            self.overlay_hits
                .iter()
                .rev()
                .find(interactive)
                .map(|hit| hit.key)
        });
        (modal, top)
    }

    /// Whether `key` presses an enabled native menu item's chord: the host menu consumes that
    /// key and reports an activation, so `event` drops it before it is held.
    fn native_menu_key(&self, key: &KeyEvent) -> bool {
        let native = self.menu_commands.iter().find(|command| {
            command.enabled
                && command.native
                && command.chord.as_ref().is_some_and(|c| c.matches(key))
        });
        if let Some(command) = native {
            log::debug!(
                "frust-core: key belongs to native menu item {}; dropped",
                command.id
            );
        }
        native.is_some()
    }

    /// The first enabled menu item, in table order, whose chord `key` presses and which is not
    /// native or is the item being replayed.
    fn menu_item_for(&self, key: &KeyEvent) -> Option<Rc<str>> {
        let replay = self.menu_replay.as_deref();
        let first = self.menu_commands.iter().find(|command| {
            command.enabled
                && (!command.native || Some(&*command.id) == replay)
                && command.chord.as_ref().is_some_and(|c| c.matches(key))
        })?;
        Some(Rc::clone(&first.id))
    }

    /// Fire menu `item`: record the activation, then offer it to the handlers declared for it
    /// (`ShortcutTable::menu_handlers`) until one answers. An Edit item (`menu_edit`) instead
    /// acts on the focused widget (`fire_menu_edit`) and records nothing. Answered whether or not
    /// anything takes it.
    fn fire_menu_item(
        &mut self,
        state: &mut State,
        item: Rc<str>,
        top_overlay: Option<OverlayKey>,
        masked: bool,
        carried: &mut EventOutcome,
    ) {
        if let Some(edit) = menu_edit(&item) {
            self.fire_menu_edit(state, edit, carried);
            return;
        }
        let handlers = self.shortcuts.menu_handlers(&item, top_overlay, masked);
        self.menu_activations.push(item);
        for (id, overlay) in handlers {
            if self.deliver_declined(state, &shortcut_delivery(id, overlay), carried) {
                break;
            }
        }
        carried.handled = true;
        carried.needs_redraw = true;
    }

    /// Fire an Edit menu item: with a widget holding focus, Cut, Copy and Select All go to it as a
    /// focus-routed [`InputEvent::EditCommand`] pass of their own, and Paste raises the paste
    /// request ([`RenderRoot::take_paste_request`]) the shell answers with the clipboard's text
    /// as an `EditCommand::Paste`, as for a field's own paste key. The request is raised for any
    /// focused widget: one that takes pasted text without a text-input session (a one-time-code
    /// field) must get it, and one that takes none drops the event. With nothing focused it does
    /// nothing. No activation is recorded and no `on_menu` handler runs.
    fn fire_menu_edit(&mut self, state: &mut State, edit: MenuEdit, carried: &mut EventOutcome) {
        carried.handled = true;
        carried.needs_redraw = true;
        if !self.focus_active {
            return;
        }
        let command = match edit {
            MenuEdit::Cut => EditCommand::Cut,
            MenuEdit::Copy => EditCommand::Copy,
            MenuEdit::SelectAll => EditCommand::SelectAll,
            MenuEdit::Paste => {
                self.pending_paste_request = true;
                return;
            }
        };
        self.deliver_declined(state, &InputEvent::EditCommand(command), carried);
    }

    /// Replace the app menu table; its chords join the hints from the next paint. A chord shared
    /// by several enabled items is logged once here; its key fires the first in table order.
    pub fn set_menu_commands(&mut self, commands: Vec<MenuCommand>) {
        self.menu_commands = commands;
        self.pending |= ChangeFlags::PAINT;
        warn_duplicate_chords(&self.menu_commands);
    }

    /// Apply one runtime change to every table row with `update.id`: its enabled state or its
    /// label. Answers whether the table holds that id; an unknown id changes nothing. A disabled
    /// row neither activates nor joins the hints, exactly as one the spec declared disabled, and
    /// the hints pick a change up from the next paint.
    pub fn apply_menu_item_update(&mut self, update: &MenuItemUpdate) -> bool {
        self.apply_menu_item_change(update).is_some()
    }

    /// [`RenderRoot::apply_menu_item_update`], answering `None` for an id the table does not
    /// hold and otherwise whether any row's value actually moved. A value the rows already hold
    /// marks no paint: only a real change may owe a frame.
    fn apply_menu_item_change(&mut self, update: &MenuItemUpdate) -> Option<bool> {
        let mut found = false;
        let mut changed = false;
        for command in self
            .menu_commands
            .iter_mut()
            .filter(|command| *command.id == *update.id)
        {
            found = true;
            match &update.change {
                MenuItemChange::Enabled(enabled) => {
                    changed |= command.enabled != *enabled;
                    command.enabled = *enabled;
                }
                MenuItemChange::Label(label) => {
                    if command.label != *label {
                        changed = true;
                        command.label.clone_from(label);
                    }
                }
            }
        }
        if changed {
            self.pending |= ChangeFlags::PAINT;
        }
        found.then_some(changed)
    }

    /// Drain the app's queued menu-item changes ([`take_menu_item_updates`]) into the table with
    /// [`RenderRoot::apply_menu_item_update`], then hand the changes that moved a row on to the
    /// per-OS shell's native items ([`forward_native_menu_item_updates`]). An id the table does
    /// not hold is ignored with one debug line and never forwarded. Answers whether any row's
    /// value actually changed; an empty queue, one naming only unknown ids, or one that re-states
    /// the values the rows already hold answers `false` and forwards nothing, so a build that
    /// pushes the same state on every rebuild owes no frame.
    ///
    /// A shell calls this before each input event it dispatches, so a change queued earlier is
    /// in force when the event reads the table, and right after a rebuild, which is where effects
    /// and menu-event listeners run.
    pub fn apply_queued_menu_item_updates(&mut self) -> bool {
        let moved: Vec<MenuItemUpdate> = take_menu_item_updates()
            .into_iter()
            .filter(|update| match self.apply_menu_item_change(update) {
                Some(changed) => changed,
                None => {
                    log::debug!(
                        "frust-core: menu item {:?} is not in the menu table; change ignored",
                        update.id
                    );
                    false
                }
            })
            .collect();
        let any = !moved.is_empty();
        forward_native_menu_item_updates(moved);
        any
    }

    /// The app menu table [`RenderRoot::set_menu_commands`] installed.
    pub fn menu_commands(&self) -> &[MenuCommand] {
        &self.menu_commands
    }

    /// Drain the ids of the menu items that fired, oldest first.
    pub fn take_menu_activations(&mut self) -> Vec<Rc<str>> {
        std::mem::take(&mut self.menu_activations)
    }

    /// Activate menu item `id`; an unknown or disabled id does nothing. An `Accelerator` of a
    /// native item replays the chord's press and release through [`RenderRoot::event`] (the host
    /// menu consumed that key), so the focus path and the shortcut tiers see the key first and the
    /// item fires only if they decline it; otherwise the item fires directly. A fired Edit item
    /// (reserved `frust.edit.*` id) acts on the focused widget and records no activation.
    pub fn activate_menu_item(
        &mut self,
        state: &mut State,
        id: &str,
        trigger: MenuTrigger,
    ) -> EventOutcome {
        self.apply_app_focus_options();
        let _hints = AmbientHints::enter(&self.last_hints);
        let command = self
            .menu_commands
            .iter()
            .find(|c| &*c.id == id && c.enabled);
        let Some(command) = command else {
            return EventOutcome::default();
        };
        let item = Rc::clone(&command.id);
        let chord = command.chord.clone().filter(|_| command.native);
        if let (MenuTrigger::Accelerator, Some(chord)) = (trigger, chord) {
            let key = KeyEvent {
                key: replay_key(&chord),
                modifiers: chord.mods,
                repeat: false,
            };
            let replay = MenuReplay::enter(self, item);
            let root = &mut *replay.0;
            let mut outcome = root.event(state, &InputEvent::Key(key.clone()));
            let up = root.event(state, &InputEvent::KeyUp(key));
            outcome.needs_redraw |= up.needs_redraw;
            return outcome;
        }
        let _modifiers = ModifiersPass::enter(self.modifiers);
        let _text_input = PlatformTextInputPass::enter(self.platform_text_input);
        let (modal, top_overlay) = self.key_reach();
        let mut outcome = EventOutcome::default();
        self.fire_menu_item(state, item, top_overlay, modal.is_some(), &mut outcome);
        self.finish_event(state, outcome)
    }

    /// Move focus to the next (`backward`: previous) stop in walk order, wrapping; with nothing
    /// focused, to the first (last). Answers the key (and sets the keyboard flag) only when a
    /// grant lands or the focused stop is the only one; a walk where none lands changes nothing.
    ///
    /// # The grant
    ///
    /// One pass delivers `InputEvent::Shortcut` carrying this root's private `focus_grant` id (bare
    /// for a main-tree stop, as `OverlayEventKind::Shortcut` through a floated stop's owner) under
    /// an open [`FocusGrant`], reaching what a shortcut reaches. The target pod (or root widget)
    /// records the claim like `EventCtx::request_focus`; only then is the old session released
    /// (`focus_epoch` advanced, IME surface and key forward dropped) and the claim committed, so a
    /// landing step advances the epoch twice. A missed stop is skipped, short of the focused one.
    fn traverse_focus(&mut self, state: &mut State, backward: bool, carried: &mut EventOutcome) {
        // A host is grantable but never a step, so with only a host current Tab starts afresh.
        let mut stops = self.focus_stops();
        stops.retain(|stop| stop.tab);
        let len = stops.len();
        let current = stops.iter().rposition(|stop| stop.current);
        let next = match current {
            _ if len == 0 => return,
            None if backward => len - 1,
            None => 0,
            Some(i) if backward => (i + len - 1) % len,
            Some(i) => (i + 1) % len,
        };
        let step = |n: usize| if backward { len - n } else { n };
        let landed = current == Some(next)
            || (0..len)
                .map(|n| (next + step(n)) % len)
                .take_while(|&i| Some(i) != current)
                .any(|i| self.grant_focus(state, &stops[i]));
        if landed {
            carried.handled = true;
            carried.needs_redraw = true;
            self.set_keyboard_focus(true);
            self.focus_returns.set_keyboard(true);
        }
    }

    /// Honour the intents the bound focus handles recorded (`crate::focus_handle`): a request
    /// grants its stop focus through one grant pass, replacing a live session held elsewhere; a
    /// release ends the session only if its stop holds it. A request on a host stop is a no-op
    /// while a live session already runs through that host. A grant clears the keyboard flag and
    /// discards a focus return owed in the same pass. A stop the walk does not reach keeps its
    /// intent at an event pass end and when it was deferred there, until a paint has followed;
    /// otherwise the intent is dropped. Returns whether focus moved or ended.
    pub(super) fn run_focus_handles(&mut self, state: &mut State, run: FocusRun) -> bool {
        if !self.focus_request_waiting() {
            return false;
        }
        let mut moved = false;
        for index in 0..self.focus_handles.len() {
            let handle = self.focus_handles[index].handle.clone();
            let stop_id = self.focus_handles[index].stop;
            if !handle.has_pending() {
                continue;
            }
            let stops = self.focus_stops();
            let Some(stop) = stops.iter().find(|stop| stop.id == stop_id) else {
                let keep = match (run, handle.deferral()) {
                    (_, Deferral::Painted) => false,
                    (FocusRun::EventEnd, _) | (FocusRun::Rebuild, Deferral::Awaiting) => true,
                    (FocusRun::Rebuild, Deferral::Fresh) => false,
                };
                if keep {
                    handle.defer();
                } else {
                    handle.take_intent();
                }
                continue;
            };
            let intent = handle.take_intent();
            let holds = self.focus_active && stop.holder;
            let within = self.focus_active && self.focus_handles[index].host && stop.current;
            match intent {
                Intent::Request if !holds && !within && self.grant_focus(state, stop) => {
                    self.set_keyboard_focus(false);
                    self.focus_returns.set_keyboard(false);
                    moved = true;
                }
                Intent::Release if holds => {
                    self.release_focus_session();
                    self.focus_returns.forget();
                    moved = true;
                }
                _ => {}
            }
        }
        if moved {
            let _ = self.focus_returns.take_pending();
        }
        moved
    }

    /// Whether a bound handle still holds an intent: one the next rebuild must judge.
    pub(super) fn focus_request_waiting(&self) -> bool {
        self.focus_handles
            .iter()
            .any(|bound| bound.handle.has_pending())
    }

    /// Refresh every bound handle's `is_focused` when the session or the surfaces moved since the
    /// last refresh, and owe the stops whose value changed a deferred notification (see
    /// `crate::focus_handle`). Returns whether a notification became owed.
    pub(super) fn refresh_focus_handles(&mut self) -> bool {
        if self.focus_handles.is_empty() {
            self.handles_synced = None;
            return false;
        }
        let key = (self.focus_epoch, self.focus_active, self.overlay_hits.len());
        if self.handles_synced == Some(key) {
            return false;
        }
        self.handles_synced = Some(key);
        let stops = self.focus_stops();
        let mut changed = false;
        for bound in &self.focus_handles {
            let held = self.focus_active && stops.iter().any(|s| s.id == bound.stop && s.holder);
            bound.handle.set_focused(held);
            if bound.handle.note_seen(held) {
                changed = true;
                if !self.focus_notice.contains(&bound.stop) {
                    self.focus_notice.push(bound.stop);
                }
            }
        }
        if changed {
            crate::event::mark_pending_result_flush();
        }
        changed
    }

    /// One grant pass to `stop` (see `traverse_focus`); whether its claim was honoured.
    fn grant_focus(&mut self, state: &mut State, stop: &FocusStop) -> bool {
        let carrier = self.focus_grant;
        let delivery = match stop.surface {
            None => InputEvent::Shortcut(carrier),
            Some(key) => InputEvent::Overlay(OverlayEvent {
                key,
                kind: OverlayEventKind::Shortcut(carrier),
            }),
        };
        let _grant = FocusGrant::enter(carrier, stop.id);
        let _probe = DeliveryProbe::enter();
        let root_is_target = stop.id == ROOT_STOP;
        let holder_epoch = self.focus_holder_epoch;
        let honoured = self.dispatch_pass(state, &delivery, Some(root_is_target)).1;
        // An ancestor of the holder claims from the live chain, yet takes the session from it. The
        // pass already told the change: the claimant is not the holder.
        if honoured && !stop.holder && self.focus_holder_epoch == holder_epoch {
            self.advance_focus_holder(1, false);
        }
        honoured
    }

    /// The traversal walk: focusable and host-bound pods in pre-order over
    /// `Widget::visit_focus_children`, from the main root (itself a stop when focusable or a
    /// host), or from the topmost modal pod alone while one is registered.
    fn focus_stops(&self) -> Vec<FocusStop> {
        self.publish_focus_session();
        let floated: Vec<(OverlayPod, OverlayHit)> = self
            .overlay_pods
            .iter()
            .zip(&self.overlay_hits)
            .filter_map(|(weak, hit)| Some((weak.upgrade()?, *hit)))
            .collect();
        let hosts: Vec<u64> = self
            .focus_handles
            .iter()
            .filter(|bound| bound.host)
            .map(|bound| bound.stop)
            .collect();
        let mut walk = FocusWalk {
            floated: &floated,
            hosts: &hosts,
            stops: Vec::new(),
        };
        let chain = self.focus_active;
        if let Some(modal) = self.overlay_hits.iter().rposition(|hit| hit.is_modal()) {
            // `overlay_pods` runs parallel to `overlay_hits`: both come from one paint's entries.
            if let Some(pod) = self.overlay_pods.get(modal).and_then(Weak::upgrade)
                && let Ok(pod) = pod.try_borrow()
            {
                walk.visit(&pod, chain, None);
            }
        } else if let Some(root) = self.root_id.and_then(|id| self.tree.pod(id)) {
            let tab = root.widget().is_focusable();
            if tab || hosts.contains(&ROOT_STOP) {
                walk.stops.push(FocusStop {
                    id: ROOT_STOP,
                    surface: None,
                    current: chain,
                    holder: false,
                    tab,
                });
            }
            root.widget()
                .visit_focus_children(&mut |pod| walk.visit(pod, chain, None));
        }
        if let Some(last) = walk.stops.iter_mut().rfind(|stop| stop.current) {
            last.holder = true;
        }
        walk.stops
    }

    /// One `dispatch_declined_key` delivery: run it, fold its outcome into `carried`, and
    /// report whether a widget answered it.
    fn deliver_declined(
        &mut self,
        state: &mut State,
        delivery: &InputEvent,
        carried: &mut EventOutcome,
    ) -> bool {
        let probe = DeliveryProbe::enter();
        let outcome = self.dispatch_pass(state, delivery, None).0;
        let answered = probe.handled() || outcome.handled;
        carried.needs_redraw |= outcome.needs_redraw || answered;
        carried.handled |= answered;
        carried.scroll_consumed += outcome.scroll_consumed;
        answered
    }

    /// The pass's outcome, folding in the overlay route's `carried` outside-tap outcome. A hover
    /// that ended, or moved to another claimant, is a repaint the losing widget cannot request.
    fn build_outcome(
        &self,
        frame: &DispatchFrame,
        root: &RootDispatch,
        carried: EventOutcome,
    ) -> EventOutcome {
        let needs_redraw = root.needs_redraw
            || (frame.hover_link_before.is_some() && self.hover_link != frame.hover_link_before);
        EventOutcome {
            handled: root.handled || carried.handled,
            needs_redraw: needs_redraw || carried.needs_redraw,
            scroll_consumed: root.scroll_consumed + carried.scroll_consumed,
        }
    }

    /// File-drop follow-up: a `Drop`/`Cancel` re-enters with the `Ended` broadcast (see
    /// `FileDropEvent`) and folds its outcome into `outcome`; `Ended` triggers none.
    fn file_drop_follow_up(
        &mut self,
        state: &mut State,
        event: &InputEvent,
        outcome: &mut EventOutcome,
    ) {
        if let InputEvent::FileDrop(drop) = event
            && matches!(drop.phase, FileDropPhase::Drop | FileDropPhase::Cancel)
        {
            let ended = InputEvent::FileDrop(FileDropEvent {
                phase: FileDropPhase::Ended,
                position: Point::ZERO,
                paths: Vec::new(),
            });
            let follow_up = self.dispatch_pass(state, &ended, None).0;
            outcome.handled |= follow_up.handled;
            outcome.needs_redraw |= follow_up.needs_redraw;
            outcome.scroll_consumed += follow_up.scroll_consumed;
        }
    }

    /// Route one pointer contact (the root half of [`InputEvent::PointerContact`]'s
    /// multi-contact contract): `Some(false)` as the gesture's own pointer (rule
    /// (a)), `Some(true)` as a non-claimant down a live capture whose captor opted
    /// in (rule (c)), `None` to drop it (rule (b), or rule (c) with no opt-in).
    fn contact_route(&self, pointer_id: PointerId) -> Option<bool> {
        match self.capture_claimant {
            None if pointer_id.slot == 0 => Some(false),
            None => None,
            Some(claimant) if claimant == pointer_id => Some(false),
            Some(_) if self.capture_contacts => Some(true),
            Some(_) => None,
        }
    }

    /// Hit-test the surfaces the last paint floated before the main tree sees an
    /// uncaptured pointer, scroll or scale (see [`crate::overlay`]): walk
    /// [`RenderRoot::overlay_hits`] topmost-first, skip [`OverlayInput::Transparent`],
    /// and re-dispatch the first hit as a window-space [`InputEvent::Overlay`],
    /// consuming the original. A missed primary `Down` notifies every
    /// [`OutsideTap::Notify`] surface with [`OverlayEventKind::OutsideDown`] and is
    /// consumed iff one asked. A live capture skips the route; `FileDrop`, key, IME,
    /// edit and broadcast events pass straight through.
    fn route_overlay(&mut self, state: &mut State, event: &InputEvent) -> OverlayRoute {
        if self.capture_claimant.is_some() || self.overlay_hits.is_empty() {
            return OverlayRoute::Continue(EventOutcome::default());
        }
        let (position, kind) = match event {
            // The gate already unwrapped contacts; the contact patterns are for totality.
            InputEvent::Pointer(pointer)
            | InputEvent::PointerContact { event: pointer, .. }
            | InputEvent::PointerContactDetailed { event: pointer, .. } => {
                (pointer.position, OverlayEventKind::Pointer(*pointer))
            }
            InputEvent::Scroll { position, delta } => (
                *position,
                OverlayEventKind::Scroll {
                    position: *position,
                    delta: *delta,
                },
            ),
            InputEvent::Scale(scale) => (
                scale.focal,
                OverlayEventKind::Scale {
                    focal: scale.focal,
                    phase: scale.phase,
                    scale_delta: scale.scale_delta,
                    velocity: scale.velocity,
                    rotation_delta: scale.rotation_delta,
                },
            ),
            InputEvent::FileDrop(_)
            | InputEvent::Key(_)
            | InputEvent::KeyUp(_)
            | InputEvent::Ime(_)
            | InputEvent::EditCommand(_)
            | InputEvent::Housekeeping
            | InputEvent::Overlay(_)
            | InputEvent::Shortcut(_)
            | InputEvent::ShortcutReleased(_)
            | InputEvent::Semantics(_) => {
                return OverlayRoute::Continue(EventOutcome::default());
            }
        };

        // Reverse paint order is topmost-first. Cloned for the `&mut self`
        // dispatches below; never on the no-overlays path.
        let hits = self.overlay_hits.clone();
        for hit in hits.iter().rev() {
            // A transparent surface takes no input; the pointer passes through.
            if hit.input == OverlayInput::Transparent {
                continue;
            }
            if hit.contains(position) {
                let routed = InputEvent::Overlay(OverlayEvent {
                    key: hit.key,
                    kind: kind.clone(),
                });
                // Shallow re-entry: the routed broadcast passes straight through
                // the route and gets the full pass (an owed return waits for `event`).
                return OverlayRoute::Consumed(self.dispatch_pass(state, &routed, None).0);
            }
        }

        // Only a primary press light-dismisses; a secondary press is a context
        // gesture (`docs/CODE_STANDARDS.md`'s Interaction Semantics).
        let dismissing = matches!(
            event,
            InputEvent::Pointer(pointer)
            | InputEvent::PointerContact { event: pointer, .. }
            | InputEvent::PointerContactDetailed { event: pointer, .. }
                if pointer.phase == PointerPhase::Down
                    && pointer.button == PointerButton::Primary
        );
        if !dismissing {
            return OverlayRoute::Continue(EventOutcome::default());
        }

        let mut carried = EventOutcome::default();
        let mut consumed = false;
        for hit in hits.iter().rev() {
            // No outside-taps for a transparent surface either.
            if hit.input == OverlayInput::Transparent {
                continue;
            }
            let OutsideTap::Notify { consume } = hit.outside_tap else {
                continue;
            };
            let routed = InputEvent::Overlay(OverlayEvent {
                key: hit.key,
                kind: OverlayEventKind::OutsideDown,
            });
            let outcome = self.dispatch_pass(state, &routed, None).0;
            carried.handled |= outcome.handled;
            carried.needs_redraw |= outcome.needs_redraw;
            carried.scroll_consumed += outcome.scroll_consumed;
            // Tell every notified surface before consuming.
            consumed |= consume;
        }
        if consumed {
            OverlayRoute::Consumed(carried)
        } else {
            OverlayRoute::Continue(carried)
        }
    }
}

/// The modifiers a dispatch of `event` reads: a key's own chord, else the `held` set.
fn pass_modifiers(event: &InputEvent, held: Modifiers) -> Modifiers {
    match event {
        InputEvent::Key(k) | InputEvent::KeyUp(k) => k.modifiers,
        InputEvent::Overlay(OverlayEvent {
            kind: OverlayEventKind::Key(k),
            ..
        }) => k.modifiers,
        _ => held,
    }
}

#[cfg(test)]
mod menu_edit_tests {
    use super::{MenuEdit, RenderRoot, menu_edit};
    use crate::shortcuts::{Chord, MenuCommand, MenuTrigger};
    use crate::view::{AnyView, ChangeFlags};
    use crate::window_control::{MenuItemChange, MenuItemUpdate};

    fn command(id: &str) -> MenuCommand {
        MenuCommand {
            id: id.into(),
            label: id.to_string(),
            chord: Some(Chord::parse("Ctrl+V").unwrap()),
            enabled: true,
            native: false,
        }
    }

    fn update(id: &str, change: MenuItemChange) -> MenuItemUpdate {
        MenuItemUpdate {
            id: id.to_string(),
            change,
        }
    }

    #[test]
    fn a_menu_paste_asks_the_shell_for_any_focused_widget() {
        let mut root: RenderRoot<(), AnyView<()>> = RenderRoot::new();
        root.set_menu_commands(vec![command("frust.edit.paste")]);
        let paste = |root: &mut RenderRoot<(), AnyView<()>>| {
            let outcome =
                root.activate_menu_item(&mut (), "frust.edit.paste", MenuTrigger::Pointer);
            assert!(outcome.handled, "the item is answered either way");
            root.take_paste_request()
        };

        assert!(!paste(&mut root), "nothing focused");
        root.focus_active = true;
        assert!(
            paste(&mut root),
            "a focused widget with no text session (a one-time-code field) still gets the paste"
        );
        assert!(root.take_menu_activations().is_empty());
    }

    #[test]
    fn a_change_that_restates_the_rows_value_moves_nothing_and_marks_no_paint() {
        let mut root: RenderRoot<(), AnyView<()>> = RenderRoot::new();
        root.set_menu_commands(vec![command("save")]);
        let off = update("save", MenuItemChange::Enabled(false));

        assert_eq!(root.apply_menu_item_change(&off), Some(true));
        root.pending = ChangeFlags::NONE;
        assert_eq!(root.apply_menu_item_change(&off), Some(false), "same value");
        let label = root.menu_commands()[0].label.clone();
        assert_eq!(
            root.apply_menu_item_change(&update("save", MenuItemChange::Label(label))),
            Some(false),
            "same label"
        );
        assert!(
            !root.pending.contains(ChangeFlags::PAINT),
            "a restated value owes no paint"
        );
        assert!(root.apply_menu_item_update(&off), "the id is still known");
        assert_eq!(
            root.apply_menu_item_change(&update("none", MenuItemChange::Enabled(false))),
            None
        );
    }

    #[test]
    fn a_runtime_change_reaches_every_row_sharing_the_id() {
        let mut root: RenderRoot<(), AnyView<()>> = RenderRoot::new();
        let mut first = command("save");
        first.label = "First".to_string();
        root.set_menu_commands(vec![first, command("open"), command("save")]);

        assert!(root.apply_menu_item_update(&update("save", MenuItemChange::Enabled(false))));
        assert!(root.apply_menu_item_update(&update("save", MenuItemChange::Label("Keep".into()))));
        let table = root.menu_commands();
        let enabled: Vec<bool> = table.iter().map(|c| c.enabled).collect();
        assert_eq!(enabled, [false, true, false]);
        assert_eq!(table[0].label, "Keep");
        assert_eq!(table[1].label, "open", "another id is untouched");
        assert_eq!(table[2].label, "Keep");
        assert!(!root.apply_menu_item_update(&update("none", MenuItemChange::Enabled(false))));
    }

    #[test]
    fn only_the_reserved_edit_ids_name_an_edit_item() {
        assert_eq!(menu_edit("frust.edit.cut"), Some(MenuEdit::Cut));
        assert_eq!(menu_edit("frust.edit.copy"), Some(MenuEdit::Copy));
        assert_eq!(menu_edit("frust.edit.paste"), Some(MenuEdit::Paste));
        assert_eq!(
            menu_edit("frust.edit.select_all"),
            Some(MenuEdit::SelectAll)
        );
        for id in ["edit.copy", "copy", "frust.edit.", "frust.edit.undo", ""] {
            assert_eq!(menu_edit(id), None, "{id}");
        }
    }
}
