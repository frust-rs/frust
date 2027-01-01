//! The rebuild pass on [`RenderRoot`] — build closure, view diff, deferred-callback flush and
//! unmount drains — plus the shell-facing drains and tree inspection that read its results.

use std::any::Any;
use std::fmt;
use std::mem::replace;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::sync::Mutex;

use kurbo::{Rect, Size};

use super::{FocusRun, MAX_PENDING_RESULT_FLUSH_PASSES, RenderRoot};
use crate::event::InputEvent;
use crate::finals::FinalCallbacks;
use crate::focus_handle::FocusNoticePass;
use crate::hosted_surface::{HostedSurfaceFrame, HostedSurfaceId};
use crate::layout::BoxConstraints;
use crate::shortcuts::AmbientHints;
use crate::tree::{InspectNode, WidgetPod, WidgetTree};
use crate::view::{BuildCtx, ChangeFlags, View, WidgetId};
use crate::widget::{LayoutCtx, PaintCtx, PaintScene, PlatformViewFrame, Widget};

/// Longest panic message kept, in bytes, before the trailing `...`.
const MAX_FAILURE_MESSAGE: usize = 1024;

/// Which half of the root diff panicked.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebuildStage {
    /// The root view's first build.
    Build,
    /// A later diff against the previous view.
    Rebuild,
}

impl fmt::Display for RebuildStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RebuildStage::Build => "build",
            RebuildStage::Rebuild => "rebuild",
        })
    }
}

/// The panic that poisoned a [`RenderRoot`]; see [`RenderRoot::rebuild`].
#[derive(Clone, Debug)]
pub struct RebuildFailure {
    /// The panic message, cut at 1024 bytes with a trailing `...`.
    pub message: String,
    /// Where the panic was raised.
    pub during: RebuildStage,
}

/// Builds the notice; see [`set_rebuild_failure_notice`].
type NoticeBuilder = fn(&RebuildFailure, &mut BuildCtx<'_>) -> Box<dyn Widget>;

pub(super) static NOTICE: Mutex<Option<NoticeBuilder>> = Mutex::new(None);

/// Install the process-wide builder of the widget a poisoned root shows, replacing any earlier one.
/// The widget must be static: it outlives the app's view, so no callback of it may need app state.
/// With none installed, a poisoned root is blank.
pub fn set_rebuild_failure_notice(
    build: fn(&RebuildFailure, &mut BuildCtx<'_>) -> Box<dyn Widget>,
) {
    *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(build);
}

/// The notice when no builder is installed, or the installed one panicked.
struct BlankNotice;

impl Widget for BlankNotice {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.max()
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

/// What a root keeps once its build closure or a view panicked; never cleared.
pub(super) struct Poison<V> {
    failure: RebuildFailure,
    /// The view the old tree was last diffed against, kept for its `teardown`.
    prev_view: Option<V>,
    cleaned: bool,
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    let text = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<non-string panic payload>");
    if text.len() <= MAX_FAILURE_MESSAGE {
        return text.to_string();
    }
    let mut end = MAX_FAILURE_MESSAGE;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

/// `message` on one log line: a line break in a payload must not start a forged entry.
pub(super) fn log_text(message: &str) -> String {
    message.replace('\n', "\\n").replace('\r', "\\r")
}

/// Run one step of a poisoned root's clean-up; a panic in it is logged and yields `None`.
fn contained<T>(step: &str, f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f))
        .inspect_err(|payload| {
            let message = log_text(&panic_message(&**payload));
            log::error!("frust: {step} panicked after a failed rebuild: {message}");
        })
        .ok()
}

impl<State: 'static, V: View<State>> RenderRoot<State, V> {
    /// The [`PlatformViewFrame`]s the most recent paint published, in paint order (never stale).
    pub fn platform_view_frames(&self) -> &[PlatformViewFrame] {
        &self.platform_view_frames
    }

    /// The routing half of every surface the last paint floated, for tests of what registered.
    #[cfg(test)]
    pub(crate) fn overlay_hits_for_test(&self) -> Vec<crate::overlay::OverlayHit> {
        self.overlay_hits.clone()
    }

    /// The main tree's contact opt-in latch, for tests of what a hosted event leaves alone.
    #[cfg(test)]
    pub(crate) fn capture_contacts_for_test(&self) -> bool {
        self.capture_contacts
    }

    /// The hosted-surface records the most recent paint published, in paint order: one per live
    /// [`HostedSurface`](crate::hosted_surface::HostedSurface), drawable or not.
    pub fn hosted_surface_frames(&self) -> &[HostedSurfaceFrame] {
        &self.hosted_surface_frames
    }

    /// Report hosted surface `id`'s current size and whether its surface is live and ready to
    /// present. Returns `false` when the last paint published no live record for `id`.
    ///
    /// A size change lays the whole tree out again next frame. Any change marks a frame and
    /// republishes semantics.
    ///
    /// A change also drops the stored record's scene at once, so a record read before the next
    /// paint is never drawable at the old size or readiness.
    pub fn report_hosted_surface(
        &mut self,
        id: HostedSurfaceId,
        size: Option<Size>,
        ready: bool,
    ) -> bool {
        let frame = self.hosted_surface_frames.iter_mut().find(|f| f.id == id);
        let Some((size_changed, ready_changed)) = frame.and_then(|f| f.apply_report(size, ready))
        else {
            return false;
        };
        self.remember_hosted_key(id.overlay_key());
        if size_changed {
            self.bump_layout_epoch();
            self.pending |= ChangeFlags::LAYOUT;
        }
        if size_changed || ready_changed {
            self.pending |= ChangeFlags::PAINT;
            self.semantics_gen = self.semantics_gen.wrapping_add(1);
        }
        true
    }

    /// The z-shield rects the most recent paint reported, in paint order (never stale).
    pub fn input_shields(&self) -> &[Rect] {
        &self.input_shields
    }

    /// Drain the slot ids whose `platform_view` widgets were torn down since the last call, so a
    /// shell retires their native views at once. Each id is reported exactly once; a merely culled
    /// slot never appears (culling runs no `teardown`).
    pub fn take_retired_platform_views(&mut self) -> Vec<u64> {
        crate::widget::take_retired_slots()
    }

    /// Take (and clear) the dirtiness accumulated since the last call.
    pub fn take_change_flags(&mut self) -> ChangeFlags {
        let flags = self.pending;
        self.pending = ChangeFlags::NONE;
        flags
    }

    /// Non-draining peek: whether any `LAYOUT`/`PAINT` bit is pending. A frame gate reads it before
    /// deciding, so a skipped frame leaves the flags for the next running frame to drain.
    pub fn has_pending_change_flags(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The root widget id, once built.
    pub fn root_id(&self) -> Option<WidgetId> {
        self.root_id
    }

    /// Shared access to the retained tree (for the shell / tests).
    pub fn tree(&self) -> &WidgetTree {
        &self.tree
    }

    /// A read-only pre-order snapshot of the retained tree, container-owned pods included, for
    /// tooling: per node its id, parent, children, type name, debug label and absolute border box.
    /// Bounds are the last layout pass's (all zero before the first).
    pub fn inspect(&self) -> Vec<InspectNode> {
        self.tree.inspect()
    }

    /// Per-node layout-dirty state in [`RenderRoot::inspect`]'s order and ids, for tooling/tests.
    pub fn inspect_layout_dirty(&self) -> Vec<(WidgetId, bool)> {
        self.tree.inspect_layout_dirty()
    }

    /// Per-node paint-dirty state, read-only — see [`WidgetTree::inspect_paint_dirty`].
    pub fn inspect_paint_dirty(&self) -> Vec<(WidgetId, bool)> {
        self.tree.inspect_paint_dirty()
    }

    /// Run the build closure, then build (first call) or rebuild the root widget, returning what
    /// changed. The closure re-runs in full every rebuild, so it must be cheap. While it runs,
    /// [`shortcut_hints`](crate::shortcuts::shortcut_hints) reads this root's last paint.
    ///
    /// A raised `mark_pending_result_flush`, or an owed focus notice, is answered by one
    /// [`InputEvent::Housekeeping`] broadcast and a re-diff per pass, at most
    /// `MAX_PENDING_RESULT_FLUSH_PASSES`; past it the mark stays and one more frame is requested.
    /// Finals ([`BuildCtx::defer_final`]) run over `state` after each diff and raise the mark.
    ///
    /// A panic in `build` or in a view poisons the root and reaches the caller. The next call tears
    /// the old tree down for the [`set_rebuild_failure_notice`] widget; `build` never runs again.
    /// Only unwinding builds get here (release profiles abort); recovery takes a new process.
    pub fn rebuild(
        &mut self,
        build: &mut impl FnMut(&mut State) -> V,
        state: &mut State,
    ) -> ChangeFlags {
        if self.poison.is_some() {
            return self.rebuild_poisoned();
        }
        self.apply_app_focus_options();
        let _hints = AmbientHints::enter(&self.last_hints);
        // First: a pod the diff severs reads this root's session from its destructor.
        self.publish_focus_session();
        let (mut flags, finals) = self.build_and_diff(build, state);
        flags |= self.run_finals(state, finals);

        let mut passes = 0usize;
        loop {
            // A focus change owed to a bound widget rides the same deferred broadcast.
            let owed = crate::event::take_pending_result_flush() | !self.focus_notice.is_empty();
            if !owed {
                break;
            }
            if passes >= MAX_PENDING_RESULT_FLUSH_PASSES {
                // The work is still owed: re-mark it and request a frame instead of spinning.
                crate::event::mark_pending_result_flush();
                flags |= ChangeFlags::PAINT;
                self.deferred_frame = true;
                break;
            }
            // A redraw-only callback re-diffs to `NONE`, so its outcome must raise the wake itself.
            let outcome = {
                let _notice = FocusNoticePass::enter(std::mem::take(&mut self.focus_notice));
                self.event(state, &InputEvent::Housekeeping)
            };
            if outcome.needs_redraw {
                flags |= ChangeFlags::PAINT;
                self.deferred_frame = true;
            }
            let (diff, finals) = self.build_and_diff(build, state);
            flags |= diff | self.run_finals(state, finals);
            passes += 1;
        }

        // Generic-unmount focus release, after the loop so one release covers every pass. Because
        // `rebuild_view` seeds the chain, a mark means a live session lost its owner, never a stale
        // flag in an already-blurred branch.
        if crate::event::take_focus_orphaned() {
            self.release_focus_session();
        }

        // Generic-unmount hover release. The dying pod's destructor raises the mark (qualified by
        // `root_identity`, as another root may share the thread), so this flags `PAINT` itself: a
        // container outside this workspace may drop a pod without reporting it.
        if crate::event::take_hover_orphaned(self.root_identity) && self.hover_active {
            self.end_hover_link();
            flags |= ChangeFlags::PAINT;
        }

        // After the diff, the broadcasts and the orphan release: a popped page routes input again.
        // An explicit handle request wins over an owed return (`crate::focus_handle`).
        if self.run_focus_handles(state, FocusRun::Rebuild) || self.run_focus_return(state) {
            flags |= ChangeFlags::PAINT;
        }
        // A request kept until a paint has followed needs that frame, then the next rebuild.
        if self.focus_request_waiting() {
            flags |= ChangeFlags::PAINT;
            self.deferred_frame = true;
        }
        // A change this rebuild made owes its widget a broadcast on the next frame.
        if self.refresh_focus_handles() {
            flags |= ChangeFlags::PAINT;
            self.deferred_frame = true;
        }

        self.pending |= flags;
        // Any change may have changed the semantics tree.
        if !flags.is_empty() {
            self.semantics_gen = self.semantics_gen.wrapping_add(1);
        }
        flags
    }

    /// Run the build closure and diff its view, the one place either may panic: a panic poisons the
    /// root ([`RenderRoot::poison_with`]) and then goes on to the caller. Only an unwinding build
    /// gets that far, and the root never leaves that state.
    fn build_and_diff(
        &mut self,
        build: &mut impl FnMut(&mut State) -> V,
        state: &mut State,
    ) -> (ChangeFlags, FinalCallbacks) {
        let during = match self.root_id {
            Some(_) => RebuildStage::Rebuild,
            None => RebuildStage::Build,
        };
        let prev = self.prev_view.take();
        // Unwind safety: a poisoned root never runs `build` again, so what the panic left half-done
        // in `state` or in the closure is never built from, and the half-diffed tree is torn down.
        let diffed = catch_unwind(AssertUnwindSafe(|| {
            let view = build(state);
            let (flags, finals) = self.rebuild_view(&view, prev.as_ref());
            (view, flags, finals)
        }));
        match diffed {
            Ok((view, flags, finals)) => {
                self.prev_view = Some(view);
                (flags, finals)
            }
            Err(payload) => self.poison_with(during, prev, payload),
        }
    }

    /// The rebuild body. Seeds the diff's focus chain ([`BuildCtx::has_focus`]) with "is there a
    /// session to lose" (`focus_active` or a standing IME surface), so a reconciler marks an orphan
    /// only when the whole chain down to it is live.
    fn rebuild_view(&mut self, view: &V, prev: Option<&V>) -> (ChangeFlags, FinalCallbacks) {
        let session_live = self.focus_active || self.ime_state.is_some();
        let mut ctx =
            BuildCtx::new(&mut self.next_id).with_shortcut_hints(Rc::clone(&self.last_hints));
        // Moot on a first build, but the root always seeds the chain.
        ctx.set_has_focus(session_live);
        match (self.root_id, prev) {
            // Reconcile against the previous view of the same type.
            (Some(root_id), Some(prev)) => {
                let pod = self
                    .tree
                    .pod_mut(root_id)
                    .expect("root pod present when root_id is set");
                let element = pod
                    .widget_mut()
                    .downcast_mut::<V::Element>()
                    .expect("root widget type matches its originating view");
                let flags = view.rebuild(prev, element, &mut ctx);
                pod.merge_flags(flags);
                (flags, ctx.take_finals())
            }
            // First build: materialise the widget and insert it as the root.
            _ => {
                let id = ctx.alloc_id();
                let element = view.build(&mut ctx);
                // `new_typed` also records `V::Element`'s type name for introspection.
                let pod = WidgetPod::new_typed(id, element);
                self.root_id = Some(self.tree.insert_root(pod));
                (ChangeFlags::LAYOUT | ChangeFlags::PAINT, ctx.take_finals())
            }
        }
    }

    /// The panic that poisoned this root, or `None` while it is healthy.
    pub fn rebuild_failure(&self) -> Option<&RebuildFailure> {
        self.poison.as_ref().map(|poison| &poison.failure)
    }

    /// Whether the root is poisoned and still holds the half-rebuilt tree, which takes no input.
    pub(super) fn awaits_teardown(&self) -> bool {
        self.poison.as_ref().is_some_and(|poison| !poison.cleaned)
    }

    /// Record the failure, ask for the frame that cleans up, and resume the unwind.
    fn poison_with(
        &mut self,
        during: RebuildStage,
        prev_view: Option<V>,
        payload: Box<dyn Any + Send>,
    ) -> ! {
        let message = panic_message(&*payload);
        log::error!(
            "frust: the root build or a view panicked during {during}: {}; the tree will be \
             torn down and replaced by a notice",
            log_text(&message)
        );
        self.poison = Some(Poison {
            failure: RebuildFailure { message, during },
            prev_view,
            cleaned: false,
        });
        self.deferred_frame = true;
        // The unwind skips the paint that reports `deferred_frame`; a frame gate reads this one.
        self.pending |= ChangeFlags::PAINT;
        resume_unwind(payload)
    }

    /// [`RenderRoot::rebuild`] on a poisoned root: the clean-up on the first call, then nothing.
    fn rebuild_poisoned(&mut self) -> ChangeFlags {
        let flags = if self.awaits_teardown() {
            self.replace_with_notice()
        } else {
            ChangeFlags::NONE
        };
        // No broadcast will ever answer the mark, and left standing it keeps a frame gate running.
        // The mark is per thread, not per root, so this assumes one root per thread.
        let _ = crate::event::take_pending_result_flush();
        flags
    }

    /// Tear the old tree down, end every session it owned and install the notice as the root.
    fn replace_with_notice(&mut self) -> ChangeFlags {
        let Some(poison) = self.poison.as_mut() else {
            return ChangeFlags::NONE;
        };
        // First, so nothing below can make a later call start over.
        poison.cleaned = true;
        let failure = poison.failure.clone();
        let prev_view = poison.prev_view.take();
        let _hints = AmbientHints::enter(&self.last_hints);

        // Dying pods read this root's session from their destructors.
        self.publish_focus_session();
        self.drop_old_tree(prev_view);
        // Drain the marks the teardown raised; no widget is left, so both links end regardless.
        let _ = crate::event::take_focus_orphaned();
        self.release_focus_session();
        let _ = crate::event::take_hover_orphaned(self.root_identity);
        if self.hover_active {
            self.end_hover_link();
        }
        self.forget_input_targets();

        let mut ctx =
            BuildCtx::new(&mut self.next_id).with_shortcut_hints(Rc::clone(&self.last_hints));
        ctx.set_has_focus(false);
        let id = ctx.alloc_id();
        let builder = *NOTICE.lock().unwrap_or_else(|e| e.into_inner());
        let notice = builder
            .and_then(|build| contained("the notice builder", || build(&failure, &mut ctx)))
            .unwrap_or_else(|| Box::new(BlankNotice));
        contained("dropping the notice's finals", || drop(ctx));
        self.root_id = Some(self.tree.insert_root(WidgetPod::new(id, notice)));

        let flags = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        self.pending |= flags;
        self.semantics_gen = self.semantics_gen.wrapping_add(1);
        flags
    }

    /// Run the kept view's `teardown` on the old root, then drop the pod whatever that did. Finals
    /// the teardown queued are dropped unrun: the app's state is no longer driven.
    ///
    /// An [`AnyView`] type swap whose build panics leaves a placeholder in the slot, so the old
    /// widget is not torn down again. An `Either` arm swap, or other parts of this tree the failed
    /// diff already tore down, can still see a second `teardown`; a panic from it is contained like
    /// any other.
    ///
    /// [`AnyView`]: crate::view::AnyView
    fn drop_old_tree(&mut self, prev_view: Option<V>) {
        let Some(root_id) = self.root_id.take() else {
            return;
        };
        let session_live = self.focus_active || self.ime_state.is_some();
        let mut ctx =
            BuildCtx::new(&mut self.next_id).with_shortcut_hints(Rc::clone(&self.last_hints));
        ctx.set_has_focus(session_live);
        let element = self
            .tree
            .pod_mut(root_id)
            .and_then(|pod| pod.widget_mut().downcast_mut::<V::Element>());
        if let (Some(prev), Some(element)) = (&prev_view, element) {
            contained("the old tree's teardown", || {
                prev.teardown(element, &mut ctx)
            });
        }
        // One boundary each, as any of these destructors may panic. The root's arena descendants drop
        // inside `remove_root`, and a panic there leaks the pod it was returning: hand it a blank.
        let finals = ctx.take_finals();
        contained("dropping the teardown's finals", || drop(finals));
        let blank = WidgetPod::new(root_id, Box::new(BlankNotice));
        let old = self.tree.pod_mut(root_id).map(|pod| replace(pod, blank));
        contained("dropping the old tree", || self.tree.remove_root(root_id));
        contained("dropping the old root", || drop(old));
        contained("dropping the old view", || drop(prev_view));
    }

    /// Run the root diff's finals over `state`; running any marks the result flush so the loop
    /// re-diffs the state they changed.
    fn run_finals(&mut self, state: &mut State, finals: FinalCallbacks) -> ChangeFlags {
        if finals.is_empty() {
            return ChangeFlags::NONE;
        }
        let outcome = finals.run(state);
        if outcome.needs_redraw {
            self.deferred_frame = true;
        }
        if outcome.ran == 0 {
            return ChangeFlags::NONE;
        }
        crate::event::mark_pending_result_flush();
        ChangeFlags::PAINT
    }
}
