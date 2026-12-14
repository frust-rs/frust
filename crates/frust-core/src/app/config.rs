//! Configuration knobs and shell-pushed inputs on [`RenderRoot`]: layout skip and audit, retained
//! layers, focus ring, Tab traversal, theme, insets, presented frames and surface translucency.

use std::any::Any;

use super::RenderRoot;
use crate::event::{Modifiers, PlatformTextInput};
use crate::insets::WindowInsets;
use crate::view::{ChangeFlags, View};

/// When [`PaintCtx::is_focused_for_ring`](crate::widget::PaintCtx::is_focused_for_ring) reports
/// a ring on the focused widget ([`RenderRoot::set_focus_ring_policy`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusRingPolicy {
    /// No ring, whatever focused the widget.
    Never,
    /// While the focus came from keyboard traversal and no pointer `Down` has landed since.
    #[default]
    KeyboardOnly,
    /// A ring whenever the widget holds focus.
    Always,
}

/// Choose when the focused widget draws a ring, for every root on this thread, from setup or any
/// UI-thread handler (see [`RenderRoot::set_focus_ring_policy`]). Each root applies it at the top
/// of its next event, menu activation, rebuild or paint, and a repaint is requested. UI-thread
/// only: called from another thread it affects nothing.
pub fn set_app_focus_ring_policy(policy: FocusRingPolicy) {
    if bump_app_options(|o| o.1 = Some(policy)) {
        crate::repaint::request_repaint();
    }
}

/// Switch Tab traversal on or off for every root on this thread (see
/// [`RenderRoot::set_tab_traversal`]); applied and repainted as
/// [`set_app_focus_ring_policy`]. UI-thread only: called from another thread it affects nothing.
pub fn set_app_tab_traversal(enabled: bool) {
    if bump_app_options(|o| o.2 = Some(enabled)) {
        crate::repaint::request_repaint();
    }
}

/// Edit this thread's app focus options and advance their generation; `false` when the thread's
/// state is gone.
fn bump_app_options(edit: impl FnOnce(&mut (u64, Option<FocusRingPolicy>, Option<bool>))) -> bool {
    crate::thread_state::try_with(|t| {
        let mut options = t.app_focus_options.get();
        edit(&mut options);
        options.0 += 1;
        t.app_focus_options.set(options);
    })
    .is_some()
}

impl<State: 'static, V: View<State>> RenderRoot<State, V> {
    /// Apply any app focus option set since this root last looked; generation 0 (never set)
    /// leaves the root's own settings alone.
    pub(super) fn apply_app_focus_options(&mut self) {
        let Some((generation, policy, traversal)) =
            crate::thread_state::try_with(|t| t.app_focus_options.get())
        else {
            return;
        };
        if generation == self.applied_app_options {
            return;
        }
        self.applied_app_options = generation;
        if let Some(policy) = policy {
            self.set_focus_ring_policy(policy);
        }
        if let Some(enabled) = traversal {
            self.set_tab_traversal(enabled);
        }
    }

    /// Store the modifiers the shell sees held; returns whether they changed. Dirties nothing,
    /// requests no frame and dispatches no event.
    pub fn set_modifiers(&mut self, modifiers: Modifiers) -> bool {
        std::mem::replace(&mut self.modifiers, modifiers) != modifiers
    }

    /// The modifiers [`RenderRoot::set_modifiers`] last stored.
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Store which platform text system the host runs; dirties nothing and dispatches no event.
    pub fn set_platform_text_input(&mut self, value: PlatformTextInput) {
        self.platform_text_input = value;
    }

    /// The value [`RenderRoot::set_platform_text_input`] last stored.
    pub fn platform_text_input(&self) -> PlatformTextInput {
        self.platform_text_input
    }

    /// Whether the last `Key` or `KeyUp` dispatch was left to the platform
    /// ([`EventCtx::leave_key_to_platform`](crate::EventCtx::leave_key_to_platform)); reset by
    /// every key dispatch.
    pub fn key_left_to_platform(&self) -> bool {
        self.key_left_to_platform
    }

    /// Forget every held modifier (window focus loss); returns whether any was held.
    pub fn clear_modifiers(&mut self) -> bool {
        self.set_modifiers(Modifiers::NONE)
    }

    /// Choose when the focused widget draws a ring (default [`FocusRingPolicy::KeyboardOnly`]).
    pub fn set_focus_ring_policy(&mut self, policy: FocusRingPolicy) {
        let visible = self.focus_ring_visible();
        self.focus_ring_policy = policy;
        self.repaint_if_ring_moved(visible);
    }

    /// The policy [`RenderRoot::set_focus_ring_policy`] last set.
    pub fn focus_ring_policy(&self) -> FocusRingPolicy {
        self.focus_ring_policy
    }

    /// Whether the policy shows a ring now, before ANDing a pod's own focus path.
    pub(super) fn focus_ring_visible(&self) -> bool {
        match self.focus_ring_policy {
            FocusRingPolicy::Never => false,
            FocusRingPolicy::KeyboardOnly => self.keyboard_focus,
            FocusRingPolicy::Always => true,
        }
    }

    /// Record whether the live focus came from the keyboard: a landing traversal grant sets it; a
    /// claim honoured outside a grant, a session release and a pointer `Down` clear it.
    pub(super) fn set_keyboard_focus(&mut self, keyboard: bool) {
        let visible = self.focus_ring_visible();
        self.keyboard_focus = keyboard;
        self.repaint_if_ring_moved(visible);
    }

    /// Switch Tab traversal on (the default) or off. Off, a bare Tab/Shift+Tab the tree, the
    /// forward and the shortcut table declined stays unhandled, for the host's own tab order.
    /// On, each such Tab rebuilds the walk's stops (accepted: Tab is rare).
    pub fn set_tab_traversal(&mut self, enabled: bool) {
        self.tab_traversal = enabled;
    }

    /// Whether a declined bare Tab runs traversal ([`RenderRoot::set_tab_traversal`]).
    pub fn tab_traversal(&self) -> bool {
        self.tab_traversal
    }

    /// A moved ring changes pod reads without dirtying them, so no retained subtree stays clean.
    fn repaint_if_ring_moved(&mut self, was_visible: bool) {
        if self.focus_ring_visible() != was_visible {
            self.paint_epoch = self.paint_epoch.wrapping_add(1);
            self.pending |= ChangeFlags::PAINT;
        }
    }

    /// Switch the layout skip on (the default) or off; `false` lays out every pod every pass.
    pub fn set_layout_skip(&mut self, skip: bool) {
        self.layout_skip = skip;
    }

    /// Whether layout passes may skip clean pods ([`RenderRoot::set_layout_skip`]).
    pub fn layout_skip(&self) -> bool {
        self.layout_skip
    }

    /// Turn the layout audit (a debug aid that doubles layout cost) on or off; off by default.
    /// With the skip on, layout re-runs forced and warns `layout-audit:` per pod moved >1e-3 px.
    pub fn set_layout_audit(&mut self, audit: bool) {
        self.layout_audit.enabled = audit;
    }

    /// Whether the layout audit is on ([`RenderRoot::set_layout_audit`]).
    pub fn layout_audit(&self) -> bool {
        self.layout_audit.enabled
    }

    /// Pods the layout audit has found with mismatched geometry since creation, every occurrence
    /// counted (unlike the rate-limited log).
    pub fn layout_audit_mismatches(&self) -> u64 {
        self.layout_audit.mismatches
    }

    /// The global layout epoch the next layout pass runs under, for tooling and tests.
    pub fn layout_epoch(&self) -> u64 {
        self.layout_epoch
    }

    /// Invalidate every cached layout and paint: the next pass lays out the whole tree.
    pub(super) fn bump_layout_epoch(&mut self) {
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        self.paint_epoch = self.paint_epoch.wrapping_add(1);
    }

    /// Enable or disable retained layers (default on); off, every boundary repaints its child.
    pub fn set_retained_layers(&mut self, enabled: bool) {
        self.retained_layers = enabled;
    }

    /// Hand the root the renderer's resident-key ledger from the previous frame (one frame stale
    /// by design); cloned only when it differs.
    pub fn set_retained_ledger(&mut self, ledger: &crate::retained::RetainedLedger) {
        if self.retained_ledger != *ledger {
            self.retained_ledger.clone_from(ledger);
        }
    }

    /// Whether retained layers are enabled ([`RenderRoot::set_retained_layers`]).
    pub fn retained_layers(&self) -> bool {
        self.retained_layers
    }

    /// Whether any floated pod the last paint drew is layout-dirty (a borrowed one counts).
    pub(super) fn overlay_pod_dirty(&self) -> bool {
        self.overlay_pods.iter().any(|weak| {
            weak.upgrade()
                .is_some_and(|pod| pod.try_borrow().map_or(true, |pod| pod.is_layout_dirty()))
        })
    }

    /// Store (replace) the app's type-erased theme, recovered by widgets via `theme_as`. Marks
    /// `LAYOUT | PAINT` and invalidates every cached layout: widgets bake themed state at layout.
    pub fn set_theme(&mut self, theme: Box<dyn Any>) {
        self.theme = Some(theme);
        self.pending |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        self.bump_layout_epoch();
        self.semantics_gen = self.semantics_gen.wrapping_add(1);
    }

    /// Store the window's insets, recovered by widgets via `window_insets`. An actual change
    /// dirties exactly like [`RenderRoot::set_theme`]; pushing the current value is a no-op.
    pub fn set_insets(&mut self, insets: WindowInsets) {
        if self.insets == insets {
            return;
        }
        // Pod skip keys name the never-consumed part by this generation (`widget::InsetsKey`).
        if !self.insets.same_unscoped(&insets) {
            self.insets_generation = crate::widget::next_insets_generation(self.insets_generation);
        }
        self.insets = insets;
        self.pending |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        self.bump_layout_epoch();
        self.semantics_gen = self.semantics_gen.wrapping_add(1);
    }

    /// The window's insets currently threaded into the layout/paint passes.
    pub fn insets(&self) -> WindowInsets {
        self.insets
    }

    /// Store the shell's presented-frame count (pushed once per UI frame, before `paint`). Dirties
    /// nothing: a ticking count marked dirty would keep the mobile frame gate from ever idling.
    pub fn set_presented_frames(&mut self, presented: u64) {
        self.presented_frames = Some(presented);
    }

    /// The presented-frame count currently threaded into the paint pass, or
    /// `None` if no shell has pushed one.
    pub fn presented_frames(&self) -> Option<u64> {
        self.presented_frames
    }

    /// Store the surface's *resolved* translucency (what the backend granted, not what the app
    /// asked: a refused request must stay opaque, or every platform-view slot punches a black
    /// hole). An actual change marks `PAINT` and invalidates retained paint; no relayout.
    pub fn set_surface_translucent(&mut self, translucent: bool) {
        if self.surface_translucent == translucent {
            return;
        }
        self.surface_translucent = translucent;
        self.paint_epoch = self.paint_epoch.wrapping_add(1);
        self.pending |= ChangeFlags::PAINT;
    }

    /// Whether the shell's GPU surface is currently marked translucent.
    pub fn is_surface_translucent(&self) -> bool {
        self.surface_translucent
    }
}
