//! `RenderRoot`'s accessibility surface: the pull-based semantics tree, its
//! dirty gate, and platform actions routed through the normal event path.

use std::rc::Weak;

use kurbo::Point;

use super::RenderRoot;
use crate::event::{
    EventOutcome, InputEvent, OverlayEvent, OverlayEventKind, PointerButton, PointerEvent,
    PointerPhase,
};
use crate::hosted_surface::{hosted_surface_of, is_hosted_container};
use crate::overlay::OverlayKey;
use crate::semantics::{
    ROOT_NODE_ID, SemanticsAction, SemanticsCtx, SemanticsProbe, SemanticsUpdate,
};
use crate::view::View;

/// Where a routed action's target sits relative to the topmost modal surface.
pub(super) enum ModalReach {
    /// No modal surface is registered: the plain broadcast reaches the main tree and every
    /// shown non-modal surface.
    NoModal,
    /// Inside the topmost modal surface's pod: the action goes through the owner holding this
    /// key, over the state and reactive owner its other overlay events get.
    Inside(OverlayKey),
    /// Under the topmost modal: the main tree, or a surface below it.
    Outside,
}

/// The live focus, from [`RenderRoot::focus_info`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FocusInfo {
    /// The node a widget published as focused, if any.
    pub node: Option<accesskit::NodeId>,
    /// Whether the focus is Tab-origin rather than pointer-origin.
    pub keyboard: bool,
}

impl<State: 'static, V: View<State>> RenderRoot<State, V> {
    /// Collect the accessibility tree as a [`SemanticsUpdate`] for a platform
    /// `accesskit_*` adapter. Pull-based (the shell calls it on demand, never per
    /// frame) and valid only after [`RenderRoot::layout`], since bounds come from
    /// post-layout geometry. Always rooted at a synthetic window-sized
    /// [`accesskit::Role::Window`] node; an unbuilt tree yields that node alone.
    pub fn semantics(&self) -> SemanticsUpdate {
        self.collect_semantics().0
    }

    /// The [`RenderRoot::semantics`] walk, plus the ids of the nodes published inside a
    /// [`SemanticsCtx::without_tap_fallback`] scope, which an action must not tap at.
    fn collect_semantics(&self) -> (SemanticsUpdate, Vec<accesskit::NodeId>) {
        let mut ctx = SemanticsCtx::new(self.window_size, self.semantics_alloc.get());
        let window = self.window_size;
        let root_pod = self.root_id.and_then(|id| self.tree.pod(id));
        // The root pod is no `ChildPod`, so its stable base id lives in
        // `root_semantics_id`: assigned on the first pass, reused thereafter.
        let root_widget_base = match self.root_semantics_id.get() {
            Some(id) => id,
            None => {
                let id = ctx.alloc_base();
                self.root_semantics_id.set(Some(id));
                id
            }
        };
        let root_node = ctx.push_container_with_id(
            ROOT_NODE_ID,
            accesskit::Role::Window,
            |node| {
                node.set_bounds(accesskit::Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: window.width,
                    y1: window.height,
                });
            },
            |ctx| {
                if let Some(pod) = root_pod {
                    // Mirrors `ChildPod::semantics_child`, with the root pod's live focus: it
                    // sits on the session's chain whenever a session is active.
                    ctx.descend_into_pod(
                        root_widget_base,
                        pod.origin().to_vec2(),
                        pod.size(),
                        self.focus_active,
                        |ctx| {
                            pod.widget().semantics(ctx);
                        },
                    );
                }
            },
        );
        // Persist the high-water mark so later pods never reuse a base.
        self.semantics_alloc.set(ctx.next_base());
        ctx.finish_with_no_tap_fallback(root_node)
    }

    /// The live focus, or `None` with no session. Valid after [`RenderRoot::layout`] like
    /// [`RenderRoot::semantics`]; to test, find the node in `semantics().nodes` by role and label.
    pub fn focus_info(&self) -> Option<FocusInfo> {
        if !self.is_focus_active() {
            return None;
        }
        Some(FocusInfo {
            node: self.semantics().focus,
            keyboard: self.keyboard_focus,
        })
    }

    /// The semantics dirty gate: bumped by a rebuild that returned change flags,
    /// a theme swap, an inset change, a paint honouring a repaint request
    /// or a semantics refresh request ([`crate::repaint`]), a paint that
    /// drops a floated surface the previous paint registered, and a change of the widget holding
    /// focus: another widget taking the session (an ancestor of the holder, or the root widget
    /// over a pod, included), a session starting or ending, or a focus return landing. An edit,
    /// the holder's own re-claim, or its release and re-claim in one pass leaves it alone. A
    /// shell records the value it last pushed and compares ([`RenderRoot::semantics_if_changed`]).
    pub fn semantics_generation(&self) -> u64 {
        self.semantics_gen
    }

    /// A fresh whole-tree [`SemanticsUpdate`] if the generation moved past
    /// `last_seen`, else `None` (the shell skips the walk and the push). Call it
    /// post-layout; on `Some`, store [`RenderRoot::semantics_generation`].
    pub fn semantics_if_changed(&self, last_seen: u64) -> Option<SemanticsUpdate> {
        (self.semantics_gen != last_seen).then(|| self.semantics())
    }

    /// Whether `target` was published from inside the topmost modal surface's pod, decided by
    /// collecting that pod's nodes alone: node ids are cached per pod, so they match the ones
    /// its owner published. Walks one pod, and only for a routed action while a modal is open.
    pub(super) fn modal_reach(&self, target: accesskit::NodeId) -> ModalReach {
        let Some(index) = self.overlay_hits.iter().rposition(|hit| hit.is_modal()) else {
            return ModalReach::NoModal;
        };
        // `overlay_pods` runs parallel to `overlay_hits`: both come from one paint's entries.
        let Some(pod) = self.overlay_pods.get(index).and_then(Weak::upgrade) else {
            return ModalReach::Outside;
        };
        let inside = {
            let Ok(floated) = pod.try_borrow() else {
                return ModalReach::Outside;
            };
            let mut ctx = SemanticsCtx::new(self.window_size, self.semantics_alloc.get());
            floated.semantics_child(&mut ctx);
            // A pod its owner never published takes fresh bases here; never reuse them.
            self.semantics_alloc.set(ctx.next_base());
            let nodes = ctx.finish(ROOT_NODE_ID).nodes;
            nodes.iter().any(|(id, _)| *id == target)
        };
        if inside {
            ModalReach::Inside(self.overlay_hits[index].key)
        } else {
            ModalReach::Outside
        }
    }

    /// [`RenderRoot::perform_accessibility_action_with_data`] with no action data.
    pub fn perform_accessibility_action(
        &mut self,
        state: &mut State,
        node_id: accesskit::NodeId,
        action: accesskit::Action,
    ) -> EventOutcome {
        self.perform_accessibility_action_with_data(state, node_id, action, None)
    }

    /// Route `routed` to the widget whose pod published its target: with no modal open,
    /// [`InputEvent::Semantics`] through the main tree, which every shown floated surface's slot
    /// also forwards into its pod (so a node in any shown float is answered where it was
    /// published); with a modal open, [`OverlayEventKind::Semantics`] through the topmost modal
    /// surface's owner for a node inside it. `None` when the target sits under the topmost modal.
    fn route_semantics_action(
        &mut self,
        state: &mut State,
        routed: SemanticsAction,
    ) -> Option<EventOutcome> {
        // Parity with touch, which the topmost modal surface consumes before what is under it.
        // The root walks no floated pod itself: a pod is reached through its owner's slot, which
        // forwards the plain broadcast while shown, or the keyed overlay event into a modal.
        let event = match self.modal_reach(routed.target) {
            ModalReach::Outside => return None,
            ModalReach::NoModal => InputEvent::Semantics(routed),
            ModalReach::Inside(key) => InputEvent::Overlay(OverlayEvent {
                key,
                kind: OverlayEventKind::Semantics(routed),
            }),
        };
        let probe = SemanticsProbe::enter();
        let outcome = self.event(state, &event);
        let handled = probe.handled();
        Some(EventOutcome {
            handled,
            needs_redraw: outcome.needs_redraw || handled,
            scroll_consumed: outcome.scroll_consumed,
        })
    }

    /// Perform a platform accessibility action through [`RenderRoot::event`]. `Click` is offered
    /// first, as a routed action, to the widget that published the node; unanswered, it is a tap
    /// (`Down` then `Up`) at the bounds center. `Focus` is `Down` (claiming focus for a widget
    /// that opts in on `Down`) then `Cancel` (releasing capture, firing no on-press) there. A node
    /// published in [`SemanticsCtx::without_tap_fallback`] gets no tap: that is not handled.
    ///
    /// A routed action is [`InputEvent::Semantics`] to the widget that published `node_id`
    /// ([`EventCtx::semantics_slot`](crate::event::EventCtx::semantics_slot)) in the main tree or,
    /// with no modal open, any shown float; or [`OverlayEventKind::Semantics`] through the topmost
    /// modal's owner for a node in it. Refused when the node is absent, does not advertise it or is
    /// disabled, or under a modal outside the topmost one (as touch is) or undelivered; `Click`
    /// then still taps. `handled` means the owner answered. Requires a prior layout.
    pub fn perform_accessibility_action_with_data(
        &mut self,
        state: &mut State,
        node_id: accesskit::NodeId,
        action: accesskit::Action,
        data: Option<accesskit::ActionData>,
    ) -> EventOutcome {
        // A fresh pass keeps the bounds in step with the live tree, no cache.
        let (update, no_tap_fallback) = self.collect_semantics();
        let Some((_, node)) = update.nodes.iter().find(|(id, _)| *id == node_id) else {
            return EventOutcome::default();
        };
        let routable = node.supports_action(action) && !node.is_disabled();
        let routed = SemanticsAction {
            target: node_id,
            action,
            data,
        };
        if !matches!(action, accesskit::Action::Click | accesskit::Action::Focus) {
            if !routable {
                return EventOutcome::default();
            }
            return self
                .route_semantics_action(state, routed)
                .unwrap_or_default();
        }
        let Some(bounds) = node.bounds() else {
            return EventOutcome::default();
        };
        let mut carried = EventOutcome::default();
        if action == accesskit::Action::Click
            && routable
            && let Some(answer) = self.route_semantics_action(state, routed)
        {
            if answer.handled {
                return answer;
            }
            carried = answer;
        }
        if no_tap_fallback.contains(&node_id) {
            return carried;
        }
        if is_hosted_container(node) {
            return carried;
        }
        // Bounds in a hosted subtree are surface-local: the pair travels as that surface's own
        // events, never as main-surface pointer input.
        let surface = hosted_surface_of(
            &update,
            self.hosted_surface_frames.iter().map(|frame| frame.id),
            node_id,
        );
        let center = Point::new((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        let synth = |phase| {
            let pointer = PointerEvent {
                phase,
                position: center,
                button: PointerButton::Primary,
            };
            match surface {
                Some(id) => id.event(OverlayEventKind::Pointer(pointer)),
                None => InputEvent::Pointer(pointer),
            }
        };
        if action == accesskit::Action::Click {
            let down = self.event(state, &synth(PointerPhase::Down));
            let up = self.event(state, &synth(PointerPhase::Up));
            return EventOutcome {
                handled: down.handled || up.handled,
                needs_redraw: carried.needs_redraw || down.needs_redraw || up.needs_redraw,
                scroll_consumed: carried.scroll_consumed
                    + down.scroll_consumed
                    + up.scroll_consumed,
            };
        }
        // `Cancel` clears `active` and `capture_claimant` but never
        // `focused`/`focus_active`; without it the widget keeps capture.
        let down = self.event(state, &synth(PointerPhase::Down));
        let cancel = self.event(state, &synth(PointerPhase::Cancel));
        EventOutcome {
            handled: down.handled || cancel.handled,
            needs_redraw: down.needs_redraw || cancel.needs_redraw,
            scroll_consumed: down.scroll_consumed + cancel.scroll_consumed,
        }
    }
}
