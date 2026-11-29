//! `RenderRoot`'s accessibility surface: the pull-based semantics tree, its
//! dirty gate, and platform actions routed through the normal event path.

use kurbo::Point;

use super::RenderRoot;
use crate::event::{EventOutcome, InputEvent, PointerButton, PointerEvent, PointerPhase};
use crate::semantics::{
    ROOT_NODE_ID, SemanticsAction, SemanticsCtx, SemanticsProbe, SemanticsUpdate,
};
use crate::view::View;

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
                    // Mirrors `ChildPod::semantics_child`.
                    ctx.descend_into_pod(
                        root_widget_base,
                        pod.origin().to_vec2(),
                        pod.size(),
                        false,
                        |ctx| {
                            pod.widget().semantics(ctx);
                        },
                    );
                }
            },
        );
        // Persist the high-water mark so later pods never reuse a base.
        self.semantics_alloc.set(ctx.next_base());
        ctx.finish(root_node)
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
    /// a theme swap, an inset change, and a paint honouring a repaint request
    /// ([`crate::repaint`]). A shell records the value it last
    /// pushed and compares ([`RenderRoot::semantics_if_changed`]).
    pub fn semantics_generation(&self) -> u64 {
        self.semantics_gen
    }

    /// A fresh whole-tree [`SemanticsUpdate`] if the generation moved past
    /// `last_seen`, else `None` (the shell skips the walk and the push). Call it
    /// post-layout; on `Some`, store [`RenderRoot::semantics_generation`].
    pub fn semantics_if_changed(&self, last_seen: u64) -> Option<SemanticsUpdate> {
        (self.semantics_gen != last_seen).then(|| self.semantics())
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

    /// Perform a platform accessibility action through [`RenderRoot::event`], returning the
    /// combined [`EventOutcome`]. `Click` and `Focus` synthesize pointer input at the node's
    /// bounds center (`data` is ignored):
    ///
    /// * [`accesskit::Action::Click`] → `Down` then `Up`, as a real tap.
    /// * [`accesskit::Action::Focus`] → `Down` then `Cancel`: the `Down` claims focus for a
    ///   widget that opts in on `Down`; the `Cancel` releases capture, firing no on-press.
    ///
    /// Any other action is broadcast as [`InputEvent::Semantics`] to the widget whose pod
    /// published `node_id` ([`EventCtx::semantics_slot`](crate::event::EventCtx::semantics_slot));
    /// it is refused when the node is not in the tree, does not advertise the action, is
    /// disabled, or a modal surface is open. Requires a prior [`RenderRoot::layout`].
    pub fn perform_accessibility_action_with_data(
        &mut self,
        state: &mut State,
        node_id: accesskit::NodeId,
        action: accesskit::Action,
        data: Option<accesskit::ActionData>,
    ) -> EventOutcome {
        // A fresh pass keeps the bounds in step with the live tree, no cache.
        let update = self.semantics();
        let Some((_, node)) = update.nodes.iter().find(|(id, _)| *id == node_id) else {
            return EventOutcome::default();
        };
        if !matches!(action, accesskit::Action::Click | accesskit::Action::Focus) {
            // Parity with touch, which a modal surface consumes before the main tree.
            if !node.supports_action(action)
                || node.is_disabled()
                || self.overlay_hits.iter().any(|hit| hit.is_modal())
            {
                return EventOutcome::default();
            }
            let probe = SemanticsProbe::enter();
            let routed = InputEvent::Semantics(SemanticsAction {
                target: node_id,
                action,
                data,
            });
            let outcome = self.event(state, &routed);
            let handled = probe.handled();
            return EventOutcome {
                handled,
                needs_redraw: outcome.needs_redraw || handled,
            };
        }
        let Some(bounds) = node.bounds() else {
            return EventOutcome::default();
        };
        let center = Point::new((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        let synth = |phase| {
            InputEvent::Pointer(PointerEvent {
                phase,
                position: center,
                button: PointerButton::Primary,
            })
        };
        if action == accesskit::Action::Click {
            let down = self.event(state, &synth(PointerPhase::Down));
            let up = self.event(state, &synth(PointerPhase::Up));
            return EventOutcome {
                handled: down.handled || up.handled,
                needs_redraw: down.needs_redraw || up.needs_redraw,
            };
        }
        // `Cancel` clears `active` and `capture_claimant` but never
        // `focused`/`focus_active`; without it the widget keeps capture.
        let down = self.event(state, &synth(PointerPhase::Down));
        let cancel = self.event(state, &synth(PointerPhase::Cancel));
        EventOutcome {
            handled: down.handled || cancel.handled,
            needs_redraw: down.needs_redraw || cancel.needs_redraw,
        }
    }
}
