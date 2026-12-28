//! Input delivery: the JNI touch/IME entry points that run *between* frames,
//! and the reactive-owner wrap every event pass — from here or from the frame
//! loop's resampled drain — runs under.

use frust_core::FrameTime;
use frust_core::event::{
    EditingState, ImeState, InputEvent, Key, KeyEvent, Modifiers, NamedKey, PenTilt, PointerButton,
    PointerDetails, PointerEvent, PointerId, PointerPhase, PointerTool,
};
use frust_reactive::ReactiveRuntime;
use frust_shell_common::hardware_key::{
    KeyAction, KeyVerdict, MobilePlatform, modifiers_from_android_meta, named_from_android_keycode,
    resolve_key,
};
use frust_shell_common::hosted_surface::{
    focused_hosted_surface, hosted_pointer_event, hosted_surface_id,
};
use frust_shell_common::perf;
use frust_shell_common::resample::RawPointerSample;
use frust_shell_common::sanitize_scale;
use kurbo::Point;

use crate::ffi_support::{TouchPhase, hosted_point_logical};

use super::AndroidAppHandle;

/// `nativeOnContact`'s tool codes, Kotlin's `CONTACT_TOOL_*`: DO NOT renumber
/// without changing both sides. Finger is `0`, and so is any unknown code.
const CONTACT_TOOL_PEN: i32 = 1;
const CONTACT_TOOL_ERASER: i32 = 2;

/// What `nativeOnContact`'s arguments report. A finger reports nothing; for a
/// pen or eraser a negative pressure and a NaN angle mean "not reported".
fn contact_details(tool: i32, pressure: f32, tilt: f32, orientation: f32) -> PointerDetails {
    let tool = match tool {
        CONTACT_TOOL_PEN => PointerTool::Pen,
        CONTACT_TOOL_ERASER => PointerTool::Eraser,
        _ => return PointerDetails::new(PointerTool::Finger),
    };
    let mut details = PointerDetails::new(tool);
    if pressure >= 0.0 {
        details = details.with_pressure(pressure);
    }
    if !tilt.is_nan() && !orientation.is_nan() {
        details = details.with_tilt(PenTilt { tilt, orientation });
    }
    details
}

/// Run one **event pass** under the reactive runtime's root
/// [`Owner`](frust_reactive::Owner), so `use_context` resolves from inside a
/// press/key/IME handler exactly as it does from `Component::build`.
///
/// Every path that reaches [`AppTree::event`](frust_shell_common::AppTree::event)
/// — touch dispatch (raw and frame-resampled), `ime_apply`, `ime_action`, and a
/// queued accessibility action — routes through this. Without it
/// `Owner::current()` is `None` for the whole pass (`Owner::with` restores the
/// previous owner when the rebuild wrap returns), so a handler's
/// `use_context::<Theme>()` silently resolves to `None`.
///
/// Three deliberate properties, mirrored in the iOS shell and pinned by the
/// desktop shell's `event_pass_*` tests (the mobile `app` modules are
/// target-gated and never host-compiled, so that is where this shape is
/// testable):
///
/// * **The root owner, not a fresh child scope.** A child owner would have to be
///   created and disposed per input event — including per resampled `Move` —
///   and a handler's `provide_context` would evaporate on dispose. Sharing costs
///   one thread-local swap per pass and no allocation. A handler outside any
///   component writes its `provide_context` into this root owner; inside a
///   component, `ComponentWidget::event` enters that component's owner first.
/// * **No `TrackedScope`.** `TrackedScope::track` clears the scope's recorded
///   sources and dirty flag on entry, so tracking an event pass would unsubscribe
///   the frame loop from every signal the last rebuild read *and* swallow a
///   pending wake. A handler that writes a signal still wakes the shell through
///   the rebuild scope's own subscription, unchanged.
/// * **Never panics.** Like the rebuild wrap, it degrades to running the pass
///   unwrapped if the runtime is somehow absent — this path is reached from JNI,
///   where an unwind is undefined behavior.
pub(super) fn under_root_owner<R>(pass: impl FnOnce() -> R) -> R {
    match ReactiveRuntime::get() {
        Some(rt) => rt.with_owner(pass),
        None => pass(),
    }
}

impl AndroidAppHandle {
    /// Deliver one touch contact to the tree, converting the incoming
    /// physical view-local coordinates into the logical space the tree lays out
    /// in — the same `sanitize_scale` value `frame()` uses, so hit-testing and
    /// layout never disagree.
    ///
    /// The Kotlin side forwards every active contact (one `nativeOnContact` call
    /// per pointer — see `FrustSurfaceView.onTouchEvent`), each carrying its own
    /// Android `MotionEvent.pointerId` in `android_pointer_id`. That id is
    /// stable for a contact's lifetime but platform-chosen and not small, so
    /// `self.touch_slots` ([`crate::ffi_support::TouchSlotMap`]) maps it onto
    /// the gesture-local slot [`PointerId::touch`] takes: assigned on `Down`,
    /// freed on `Up`/`Cancel`, with the gesture's first contact always landing
    /// on slot `0` (the primary-sequence latch `frust_core`'s multi-contact
    /// contract keys capture off). Every contact is a
    /// [`PointerButton::Primary`] event. A finger is delivered as an
    /// [`InputEvent::PointerContact`], resampled; a pen or eraser (`details`) at
    /// once as an [`InputEvent::PointerContactDetailed`]. Each time one is sent,
    /// the finger samples still buffered are delivered first, unresampled, so
    /// contacts reach the tree in the order they arrived. The redraw the tree
    /// requests is implicit here — the Choreographer loop already posts a frame
    /// every vsync, so the mutated state is picked up on the next `frame()`
    /// without an explicit schedule (contrast the desktop shell's
    /// `request_redraw`).
    fn dispatch_touch(
        &mut self,
        phase: TouchPhase,
        android_pointer_id: i32,
        x: f32,
        y: f32,
        details: PointerDetails,
    ) {
        let scale = sanitize_scale(self.scale);
        let position = Point::new(x as f64 / scale, y as f64 / scale);
        let core_phase = match phase {
            TouchPhase::Down => PointerPhase::Down,
            TouchPhase::Move => PointerPhase::Move,
            TouchPhase::Up => PointerPhase::Up,
            TouchPhase::Cancel => PointerPhase::Cancel,
        };
        // Frame-gate latch: an event between frames must force the
        // next frame to run so the tree reflects the dispatch. Set even on a
        // no-op dispatch — correctness beats savings, and the gate defaults to
        // "must run" when in doubt.
        self.events_since_last_frame = true;

        // Gesture markers for the scroll-sync onset measurement: the
        // tail's own display-frame counter stamped at the start and
        // end of a gesture, so the frames between the first touch and the hold
        // reaching its depth can be read straight out of a trace instead of
        // eyeballed against logcat wall-clock stamps. Down/Up only (a Move line
        // per frame would drown the trace it serves), and behind the same
        // `perf::enabled()` switch as every other instrumented line here.
        if matches!(core_phase, PointerPhase::Down | PointerPhase::Up) && perf::enabled() {
            log::info!(
                "frust-perf platform-view gesture phase={} frame={}",
                if core_phase == PointerPhase::Down {
                    "down"
                } else {
                    "up"
                },
                self.sync_tail.display_frame(),
            );
        }

        // Resolve this Android pointer id onto its gesture-local slot: a `Down`
        // assigns one (the gesture's first contact always lands on slot 0 —
        // see `TouchSlotMap`'s doc); every other phase looks up the slot that
        // contact's own `Down` already assigned, falling back to a fresh
        // assignment if none was recorded (a corrupt/out-of-order event
        // sequence — the safe default is to still deliver the contact rather
        // than drop it silently). `Up`/`Cancel` free the slot afterward so a
        // later `Down` may reuse it.
        let slot = match phase {
            TouchPhase::Down => self.touch_slots.assign(android_pointer_id),
            _ => self
                .touch_slots
                .slot_for(android_pointer_id)
                .unwrap_or_else(|| self.touch_slots.assign(android_pointer_id)),
        };
        if matches!(phase, TouchPhase::Up | TouchPhase::Cancel) {
            self.touch_slots.release(android_pointer_id);
        }

        // Pointer resampling: buffer the raw sample (stamped
        // on the shared resample clock) so [`Self::frame`] can emit a
        // frame-boundary-interpolated position; Down/Up/Cancel still pass through
        // losslessly. When the kill switch disabled the resampler, deliver
        // directly instead — pre-resampling behavior verbatim.
        //
        // Travels as an identified contact so the root's multi-contact contract
        // (and, for a finger, the resampler's per-contact lane) apply to it. A
        // stylus never enters a lane: every phase is sent at once, behind the
        // finger samples already buffered.
        let pointer_id = PointerId::touch(slot);
        let stylus = details.tool != PointerTool::Finger;
        if self.resampler.is_enabled() && !stylus {
            let time_nanos = self.resample_clock.elapsed().as_nanos() as u64;
            self.resampler.push(RawPointerSample {
                pointer_id,
                phase: core_phase,
                position,
                button: PointerButton::Primary,
                time_nanos,
            });
        } else {
            // Nothing below waits for `frame()`, which skips while idle, so
            // report the latest Choreographer tick as the event time. Ticks are
            // recorded on skipped frames too, and none is later than the next
            // paint's time.
            if let Some(tick) = self.last_frame_time_nanos {
                self.app.advance_input_time(FrameTime::from_nanos(tick));
            }
            // Finger samples that arrived first go first.
            self.pointer_scratch.clear();
            self.resampler.flush(&mut self.pointer_scratch);
            self.dispatch_pointer_scratch();
            let event = PointerEvent {
                phase: core_phase,
                position,
                button: PointerButton::Primary,
            };
            let event = if stylus {
                InputEvent::PointerContactDetailed {
                    pointer_id,
                    event,
                    details,
                }
            } else {
                InputEvent::PointerContact { pointer_id, event }
            };
            let app = &mut self.app;
            let _ = under_root_owner(|| app.event(&event));
        }
    }

    /// Deliver the finger samples drained into `pointer_scratch`, in order, as
    /// identified contacts. One owner install for the whole batch (see
    /// [`under_root_owner`]), so the cost stays flat however many samples landed.
    pub(super) fn dispatch_pointer_scratch(&mut self) {
        // Disjoint field borrows: the batch is iterated in place.
        let app = &mut self.app;
        let scratch = &self.pointer_scratch;
        under_root_owner(|| {
            for sample in scratch {
                let _ = app.event(&InputEvent::PointerContact {
                    pointer_id: sample.pointer_id,
                    event: sample.event,
                });
            }
        });
    }

    /// [`Self::dispatch_touch`] for `nativeOnContact`'s arguments: `tool` is
    /// `0` finger, `1` pen or `2` eraser; see [`contact_details`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_contact(
        &mut self,
        phase: TouchPhase,
        android_pointer_id: i32,
        x: f32,
        y: f32,
        tool: i32,
        pressure: f32,
        tilt: f32,
        orientation: f32,
    ) {
        let details = contact_details(tool, pressure, tilt, orientation);
        self.dispatch_touch(phase, android_pointer_id, x, y, details);
    }

    /// Deliver one touch on hosted surface `surface_id`'s view
    /// (`nativeHostedTouch`): `(x, y)` are physical px local to that view,
    /// divided by the same `sanitize_scale` value [`Self::dispatch_touch`]
    /// uses and never translated, since the hosted subtree's origin is its
    /// surface's. The id resolves against the last paint's records; one with
    /// no live record is dropped. Delivered at once through
    /// `hosted_pointer_event` under [`under_root_owner`], latching the frame
    /// gate like every other input entry.
    ///
    /// Differences from the main surface, all from `hosted_pointer_event`
    /// naming no pointer: the hosted view forwards one contact per gesture
    /// (its first down pointer, `android_pointer_id`, kept only for the log)
    /// and drops the others, so there is no hosted multi-touch; the contact is
    /// not resampled (the resampler's lanes carry window-space contacts), so
    /// a hosted move lands at its own event time rather than the frame
    /// boundary; and the event carries the primary button. Cancel behaves as
    /// on the main surface, and the view sends its own cancel before its
    /// surface goes away.
    ///
    /// Returns the pass's `scroll_consumed` in physical px, `(x, y)`, positive
    /// toward the content's end; zero for a dropped event. The view hands
    /// what frust did not take to the platform's nested-scrolling parent.
    pub(crate) fn dispatch_hosted_touch(
        &mut self,
        surface_id: u64,
        phase: TouchPhase,
        android_pointer_id: i32,
        x: f32,
        y: f32,
    ) -> (f32, f32) {
        // Frame-gate latch, set even for a dropped event (see `dispatch_touch`).
        self.events_since_last_frame = true;
        let Some(id) = hosted_surface_id(self.app.hosted_surface_frames(), surface_id) else {
            log::debug!(
                "frust-hosted: touch on hosted surface {surface_id} (pointer \
                 {android_pointer_id}) has no live record; dropped"
            );
            return (0.0, 0.0);
        };
        let scale = sanitize_scale(self.scale);
        let (lx, ly) = hosted_point_logical(x, y, scale);
        let core_phase = match phase {
            TouchPhase::Down => PointerPhase::Down,
            TouchPhase::Move => PointerPhase::Move,
            TouchPhase::Up => PointerPhase::Up,
            TouchPhase::Cancel => PointerPhase::Cancel,
        };
        let event = hosted_pointer_event(id, core_phase, Point::new(lx, ly));
        let app = &mut self.app;
        let consumed = under_root_owner(|| app.event(&event)).scroll_consumed;
        ((consumed.x * scale) as f32, (consumed.y * scale) as f32)
    }

    /// The mouse moved to physical view-local `(x, y)` (`nativeOnMouseHover`),
    /// with or without a button held: a mouse-identity `Move` through the shared
    /// [`MousePointer`](frust_shell_common::MousePointer), delivered directly
    /// (never through the touch resampler), so it both hovers and drags.
    pub(crate) fn mouse_hover(&mut self, x: f32, y: f32) {
        let (x, y) = self.mouse_logical(x, y);
        let event = self.mouse.hover(x, y);
        self.dispatch_mouse(Some(event));
    }

    /// A mouse button went down, up or was cancelled at physical `(x, y)`
    /// (`nativeOnMouseButton`). Primary always reaches the tree, a cancel
    /// included; a secondary or middle press passes its delivery latch in
    /// [`MousePointer::button`](frust_shell_common::MousePointer::button).
    pub(crate) fn mouse_button(
        &mut self,
        phase: PointerPhase,
        button: PointerButton,
        x: f32,
        y: f32,
    ) {
        let (x, y) = self.mouse_logical(x, y);
        let captured = self.app.is_pointer_captured();
        let event = self.mouse.button(phase, button, x, y, captured);
        self.dispatch_mouse(event);
    }

    /// A wheel or trackpad scroll at physical `(x, y)` (`nativeOnMouseScroll`).
    /// `dx`/`dy` are physical px in frust's sense (a positive `dy` grows the
    /// scroll offset); both are divided by the density like the position.
    pub(crate) fn mouse_scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        let (x, y) = self.mouse_logical(x, y);
        let (dx, dy) = self.mouse_logical(dx, dy);
        let event = self.mouse.scroll(x, y, dx, dy);
        self.dispatch_mouse(event);
    }

    /// A Ctrl + wheel turn at physical `(x, y)` (`nativeOnMouseZoom`): an
    /// [`InputEvent::Scale`] about the pointer. `steps` counts wheel notches,
    /// so only the position is divided by the density.
    pub(crate) fn mouse_zoom(&mut self, x: f32, y: f32, steps: f32) {
        let (x, y) = self.mouse_logical(x, y);
        let event = self.mouse.zoom(x, y, f64::from(steps));
        self.dispatch_mouse(event);
    }

    /// The mouse left the view (`nativeOnMouseLeft`): end any standing hover
    /// through `AppTree::pointer_left`, forcing a frame only when one ended.
    /// No event pass runs, so no owner wrap is needed.
    pub(crate) fn mouse_left(&mut self) {
        self.mouse.left();
        if self.app.pointer_left() {
            self.events_since_last_frame = true;
        }
    }

    /// End every mouse button the tree saw go down, as the surface goes away
    /// ([`Self::destroy_surface`]): Kotlin forgets its button ledger there, so
    /// a platform `ACTION_CANCEL` arriving later releases nothing, and a held
    /// press would otherwise keep the tree's capture and pressed state. Each
    /// [`MousePointer::cancel_held`](frust_shell_common::MousePointer::cancel_held)
    /// event goes through [`Self::dispatch_mouse`], the path
    /// [`Self::mouse_button`] uses; nothing is dispatched when nothing is held.
    pub(crate) fn cancel_held_mouse_buttons(&mut self) {
        for event in self.mouse.cancel_held() {
            self.dispatch_mouse(Some(event));
        }
    }

    /// Physical px to the logical space the tree lays out in, by the same
    /// `sanitize_scale` value [`Self::dispatch_touch`] uses.
    fn mouse_logical(&self, x: f32, y: f32) -> (f64, f64) {
        let scale = sanitize_scale(self.scale);
        (x as f64 / scale, y as f64 / scale)
    }

    /// Deliver one mouse event under [`under_root_owner`], latching the frame
    /// gate like every other input entry point (set even for a dropped event, as
    /// [`Self::dispatch_touch`] does).
    fn dispatch_mouse(&mut self, event: Option<InputEvent>) {
        self.events_since_last_frame = true;
        if let Some(event) = event {
            let app = &mut self.app;
            let _ = under_root_owner(|| app.event(&event));
        }
    }

    /// Apply a whole editing state pushed by the platform IME (`nativeImeApply`),
    /// routing it to the focused widget as an
    /// [`InputEvent::Ime`]`(`[`ImeEvent::ApplyEditingState`]`)` via
    /// `AppTree::ime_apply`. `state`'s indices are UTF-16 code units (the seam
    /// unit); the focused widget converts them. No explicit redraw is scheduled —
    /// the Choreographer loop already posts the next frame (see [`Self::dispatch_touch`]).
    ///
    /// [`ImeEvent::ApplyEditingState`]: frust_core::event::ImeEvent::ApplyEditingState
    pub(crate) fn ime_apply(&mut self, state: EditingState) {
        // Frame-gate latch: an IME edit between frames forces the next
        // frame to run (see `dispatch_touch`).
        self.events_since_last_frame = true;
        let app = &mut self.app;
        let _ = under_root_owner(|| app.ime_apply(state));
    }

    /// The IME surface the focused widget published, for the FFI layer to
    /// serialise into the `nativeImeState` JSON. Delegates to
    /// `AppTree::ime_state`; `None` when nothing is focused.
    pub(crate) fn ime_state(&self) -> Option<ImeState> {
        self.app.ime_state()
    }

    /// The hosted surface whose subtree holds the focus session, as the
    /// number its `hostedSurface` op carried (`HostedSurfaceId::value`), or
    /// `None` while the session is on the main surface or there is none.
    /// Read live after a dispatch (`focused_hosted_surface`), so the IME poll
    /// that follows the tap focusing a sheet's field already names its
    /// surface; it rides the IME JSON as `"hostedSurface"`, and the Kotlin
    /// view makes that surface's own view the platform editor, because the
    /// view sits in another window (the sheet's dialog), which holds the
    /// platform's input focus.
    pub(crate) fn ime_hosted_surface(&self) -> Option<u64> {
        focused_hosted_surface(self.app.hosted_surface_frames(), self.app.focus_epoch())
            .map(|id| id.value())
    }

    /// The focus/IME session generation — `nativeFocusGeneration`'s whole
    /// payload, a counter over *changes to the published focus/IME surface*.
    ///
    /// Kept for Kotlin generated before [`Self::focus_epoch`] existed. It is
    /// **not** the counter to bind an asynchronous answer to: it moves for an
    /// edit or a caret move that never left the field, and it stands still for
    /// a focus move between two fields that publish alike. The embedding's
    /// clipboard resolver reads the session identity instead — see
    /// [`Self::focus_epoch`], and `AppTree::focus_epoch` for the full contrast.
    pub(crate) fn focus_generation(&self) -> u64 {
        self.app.focus_ime_generation()
    }

    /// The live focus session's identity, for the Kotlin side to bind a
    /// clipboard resolution it started to the session that started it.
    ///
    /// `nativeFocusEpoch`'s whole payload. The JVM half snapshots this when it
    /// hands a URI-backed clip to its background resolver and compares it again
    /// when the text comes back: a paste is dispatched only if the session is
    /// still the one that asked, because `EditCommand::Paste` is focus-routed
    /// and would otherwise land wherever focus happens to be when a slow
    /// `ContentProvider` finally answers.
    ///
    /// `AppTree::focus_epoch` advances once per honoured claim (an
    /// `EventCtx::request_focus` or a traversal grant) and once per session release, so a Tab step
    /// that lands from a live session moves it by two (by one from none) and one that lands nowhere leaves it unchanged. It answers that
    /// question directly rather than by
    /// proxy: a move to another field moves it whether or not the field taking
    /// focus publishes anything, and an edit or a reposition *inside* one
    /// session leaves it alone — which is what lets a paste the user is still
    /// waiting for survive a keystroke.
    ///
    /// It never returns `0` for a live root (the counter is built at `1` and
    /// steps past `0` on wrap), which is what leaves `0` free as the FFI
    /// layer's dead-handle answer.
    pub(crate) fn focus_epoch(&self) -> u64 {
        self.app.focus_epoch()
    }

    /// The focus holder's generation, `nativeFocusHolderEpoch`'s whole payload:
    /// `AppTree::focus_holder_epoch` moves when a different widget takes the
    /// session or the session ends, but not when the focused field claims focus
    /// again (a caret, double or long press inside it), which
    /// [`Self::focus_epoch`] does count. Kotlin restarts input on this one.
    /// Never `0` for a live root.
    pub(crate) fn focus_holder_epoch(&self) -> u64 {
        self.app.focus_holder_epoch()
    }

    /// Forward a soft-keyboard editor action (`nativeImeAction`, e.g.
    /// `IME_ACTION_DONE`) as an [`NamedKey::Enter`] key press down the focus path,
    /// followed at once by its [`InputEvent::KeyUp`]: the platform reports no key-up
    /// for a soft-keyboard action, so the release is synthesized to keep the
    /// tree's held-key set from retaining `Enter`.
    ///
    /// `action` is retained for future differentiation; v1 configures only
    /// `IME_ACTION_DONE`, so every action maps to `Enter`. Reuses the same
    /// focus-routed key path a hardware Enter would, so a widget's
    /// submit/newline handling stays in one place.
    pub(crate) fn ime_action(&mut self, _action: i32) {
        let key = KeyEvent {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        };
        let press = InputEvent::Key(key.clone());
        let release = InputEvent::KeyUp(key);
        // Frame-gate latch: a soft-keyboard action forces the next
        // frame to run (see `dispatch_touch`).
        self.events_since_last_frame = true;
        let app = &mut self.app;
        let _ = under_root_owner(|| {
            app.event(&press);
            app.event(&release)
        });
    }

    /// Feed one hardware or injected key callback (`nativeOnKey`) to the tree
    /// through the shared [`HardwareKeys`](frust_shell_common::hardware_key::HardwareKeys)
    /// router, which owns every mapping table and delivers every press that
    /// resolves to a key, whatever is focused. `unicode_char`/`base_char` are
    /// code points, `0` for none; a Ctrl, Meta or Alt chord reads the base
    /// character. The verdict tells the view whether the platform may still act
    /// on the event: a press the tree declined ([`KeyVerdict::Delivered`]) or the
    /// focused field left to the platform ([`KeyVerdict::LeftToPlatform`]) goes on
    /// to the platform's text handling, and the view tells the two apart.
    pub(crate) fn hardware_key(
        &mut self,
        action: KeyAction,
        key_code: i32,
        unicode_char: i32,
        base_char: i32,
        meta_state: i32,
        repeat_count: i32,
    ) -> KeyVerdict {
        let mods = modifiers_from_android_meta(meta_state);
        let key = resolve_key(
            named_from_android_keycode(key_code),
            &code_point_text(unicode_char),
            &code_point_text(base_char),
            mods,
        );
        // Frame-gate latch: a key between frames forces the next frame to run
        // (see `dispatch_touch`).
        self.events_since_last_frame = true;
        let keys = &mut self.hardware_keys;
        let app = &mut self.app;
        under_root_owner(|| {
            keys.dispatch(
                &mut **app,
                action,
                key_code as u32,
                key,
                mods,
                repeat_count > 0,
                MobilePlatform::Android,
            )
        })
    }

    /// Deliver a soft-keyboard Backspace that had nothing to delete
    /// (`nativeOnSoftBackspace`) to the focused widget as a Backspace press and
    /// release through [`HardwareKeys::soft_backspace`]. Runs under
    /// [`under_root_owner`] and latches the frame gate like the other input entry
    /// points. The verdict is [`KeyVerdict::NotDelivered`] with nothing focused.
    pub(crate) fn soft_backspace(&mut self) -> KeyVerdict {
        self.events_since_last_frame = true;
        let keys = &mut self.hardware_keys;
        let app = &mut self.app;
        under_root_owner(|| keys.soft_backspace(&mut **app))
    }

    /// Release every held hardware key and reset the modifiers to none: a
    /// [`KeyAction::Cancel`] through the same router and owner wrap as
    /// [`Self::hardware_key`]. The lifecycle edges call it (`onPause`,
    /// `onStop`) so a key held as the app leaves the foreground never stays
    /// down in the tree. Idempotent: with nothing held a second call delivers
    /// no event.
    pub(crate) fn hardware_keys_cancel(&mut self) {
        self.events_since_last_frame = true;
        let keys = &mut self.hardware_keys;
        let app = &mut self.app;
        let _ = under_root_owner(|| {
            keys.dispatch(
                &mut **app,
                KeyAction::Cancel,
                0,
                None,
                Modifiers::NONE,
                false,
                MobilePlatform::Android,
            )
        });
    }
}

/// The text of one `KeyEvent` code point: empty for `0` or an invalid value.
fn code_point_text(code_point: i32) -> String {
    u32::try_from(code_point)
        .ok()
        .filter(|&c| c != 0)
        .and_then(char::from_u32)
        .map(String::from)
        .unwrap_or_default()
}

/// The devtools UI-thread view of this handle (see
/// `frust_shell_common::devtools`). Injection lands on exactly the path
/// `dispatch_touch`/`ime_action` above use — the `AppTree::event` seam inside
/// [`under_root_owner`], plus the `events_since_last_frame` frame-gate latch —
/// so a synthetic tap is hit-tested and routed like a real one and cannot be
/// skipped by the gate on the frame that follows it.
#[cfg(feature = "devtools")]
impl frust_shell_common::devtools::DevtoolsUi for AndroidAppHandle {
    fn inspect(&self) -> Vec<frust_core::InspectNode> {
        self.app.inspect()
    }

    fn dispatch(&mut self, event: InputEvent) {
        self.events_since_last_frame = true;
        let app = &mut self.app;
        let _ = under_root_owner(|| app.event(&event));
    }

    /// Force the next Choreographer tick to Run and hand off a frame, so a parked `apply_patch`
    /// answer is released by `frame_submitted` even when the attempt installed nothing. Uses the
    /// frame gate's `events_since_last_frame` input, not the patch latch: the latch drives the
    /// `applied` probe line, which a refused apply must not log.
    fn request_frame(&mut self) {
        self.events_since_last_frame = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pen_reports_its_pressure_and_both_angles_unchanged() {
        let pen = contact_details(1, 0.25, 0.5, -1.5);
        assert_eq!(pen.tool, PointerTool::Pen);
        assert_eq!(pen.pressure, Some(0.25));
        assert_eq!(
            pen.tilt,
            Some(PenTilt {
                tilt: 0.5,
                orientation: -1.5
            })
        );
        assert_eq!(contact_details(2, 0.5, 0.0, 0.0).tool, PointerTool::Eraser);
    }

    #[test]
    fn unreported_values_are_absent_and_pressure_is_clamped() {
        assert_eq!(contact_details(1, -1.0, 0.0, 0.0).pressure, None);
        assert_eq!(contact_details(1, 1.5, 0.0, 0.0).pressure, Some(1.0));
        assert_eq!(contact_details(1, 0.5, f32::NAN, 0.0).tilt, None);
        assert_eq!(contact_details(1, 0.5, 0.0, f32::NAN).tilt, None);
    }

    #[test]
    fn a_finger_ignores_the_other_arguments() {
        assert_eq!(
            contact_details(0, 0.5, 0.5, 0.5),
            PointerDetails::new(PointerTool::Finger)
        );
    }
}
