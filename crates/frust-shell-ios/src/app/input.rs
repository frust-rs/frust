//! Input delivery: the touch path (raw or resampler-buffered), hardware keys,
//! the mobile IME state-sync pair, the clipboard/system-edit-menu channel, and
//! [`under_root_owner`] — the reactive-owner wrap every event pass in this
//! shell runs under.

use frust_core::FrameTime;
use frust_core::event::{
    EditCommand, EditingState, ImeState, InputEvent, Key, KeyEvent, Modifiers, NamedKey, PenTilt,
    PointerButton, PointerDetails, PointerEvent, PointerId, PointerPhase, PointerTool,
};
use frust_core::selection_toolbar::SelectionToolbarRequest;
use frust_reactive::ReactiveRuntime;
use frust_shell_common::hardware_key::{
    KeyAction, KeyVerdict, MobilePlatform, modifiers_from_uikit_flags, named_from_hid_usage,
    resolve_key,
};
use frust_shell_common::hosted_surface::{
    focused_hosted_surface, hosted_pointer_event, hosted_surface_id,
};
use frust_shell_common::resample::RawPointerSample;
use kurbo::Point;

use crate::ffi_support::{TouchPhase, hosted_point};

use super::IosAppHandle;

/// Run one **event pass** under the reactive runtime's root
/// [`Owner`](frust_reactive::Owner), so `use_context` resolves from inside a
/// touch/IME handler exactly as it does from `Component::build`.
///
/// Every path that reaches [`AppTree::event`](frust_shell_common::AppTree::event)
/// — touch dispatch (raw and frame-resampled), `ime_apply`, `ime_action`, and a queued
/// accessibility action — routes through this. Without it `Owner::current()` is
/// `None` for the whole pass (`Owner::with` restores the previous owner when the
/// rebuild wrap returns), so a handler's `use_context::<Theme>()` silently
/// resolves to `None`.
///
/// Three deliberate properties, mirrored in the Android shell and pinned by the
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
/// * **No [`TrackedScope`](frust_reactive::TrackedScope).** `TrackedScope::track`
///   clears the scope's recorded
///   sources and dirty flag on entry, so tracking an event pass would unsubscribe
///   the frame loop from every signal the last rebuild read *and* swallow a
///   pending wake. A handler that writes a signal still wakes the shell through
///   the rebuild scope's own subscription, unchanged.
/// * **Never panics.** Like the rebuild wrap, it degrades to running the pass
///   unwrapped if the runtime is somehow absent — this path is reached across the
///   C-ABI boundary, where an unwind is undefined behavior.
pub(super) fn under_root_owner<R>(pass: impl FnOnce() -> R) -> R {
    match ReactiveRuntime::get() {
        Some(rt) => rt.with_owner(pass),
        None => pass(),
    }
}

/// Map the shell's FFI-facing [`TouchPhase`] onto the core event's
/// [`PointerPhase`].
///
/// The one piece of [`IosAppHandle::dispatch_touch`] that needs neither a live
/// handle nor the reactive runtime, so it is unit-tested on its own below.
fn core_phase_from_touch_phase(phase: TouchPhase) -> PointerPhase {
    match phase {
        TouchPhase::Began => PointerPhase::Down,
        TouchPhase::Moved => PointerPhase::Move,
        TouchPhase::Ended => PointerPhase::Up,
        TouchPhase::Cancelled => PointerPhase::Cancel,
    }
}

/// Stamp the Swift-supplied per-sequence `slot` as a touch [`PointerId`] — the
/// id-slot map [`IosAppHandle::dispatch_touch`] applies to every contact.
///
/// `slot` is already derived on the Swift side (`FrustView`'s
/// `ObjectIdentifier(UITouch)`-keyed map): `0` for a gesture's first-down
/// touch, counting up for each additional simultaneous contact. This is the
/// thin, host-testable wiring between that raw `u32` and
/// [`PointerId::touch`] — the shared shell convention (mirrored by the
/// Android shell) is that the first contact of a sequence is always slot `0`.
fn pointer_id_for_slot(slot: u32) -> PointerId {
    PointerId::touch(slot)
}

/// Whether a contact is buffered for the frame drain rather than sent at once.
/// A pen never is, so none of its phases enters a resampler lane.
fn is_resampled(tool: PointerTool, resampler_enabled: bool) -> bool {
    resampler_enabled && tool != PointerTool::Pen
}

/// The event a contact that is not resampled is sent as: a pen carries its
/// details, a finger stays the plain identified contact.
fn direct_event(pointer_id: PointerId, event: PointerEvent, details: PointerDetails) -> InputEvent {
    if details.tool == PointerTool::Pen {
        InputEvent::PointerContactDetailed {
            pointer_id,
            event,
            details,
        }
    } else {
        InputEvent::PointerContact { pointer_id, event }
    }
}

impl IosAppHandle {
    /// `frust_dispatch_contact`'s tool codes, an ABI shared with
    /// `FrustContactCode` in FrustView.swift: DO NOT renumber. `2` is reserved
    /// for an eraser, which iOS never sends.
    pub(crate) const TOOL_FINGER: u32 = 0;
    /// The pen's code; see [`Self::TOOL_FINGER`].
    pub(crate) const TOOL_PEN: u32 = 1;

    /// Decode what `frust_dispatch_contact` reports beside a position. A
    /// negative or NaN `pressure` is none, as is a tilt with either angle NaN.
    /// Any code but [`Self::TOOL_PEN`] is a finger, which reports neither.
    pub(crate) fn contact_details(
        tool: u32,
        pressure: f32,
        tilt: f32,
        orientation: f32,
    ) -> PointerDetails {
        if tool != Self::TOOL_PEN {
            return PointerDetails::new(PointerTool::Finger);
        }
        let mut details = PointerDetails::new(PointerTool::Pen);
        if pressure >= 0.0 {
            details = details.with_pressure(pressure);
        }
        if tilt.is_finite() && orientation.is_finite() {
            details = details.with_tilt(PenTilt { tilt, orientation });
        }
        details
    }

    /// Deliver one touch contact to the tree.
    ///
    /// **Coordinate asymmetry vs Android:** UIKit's `touch.location(in:)` is
    /// already in **logical points**, so — unlike the Android shell, which
    /// receives physical pixels and divides by the display density — this path
    /// passes `x`/`y` straight through with no scale division.
    ///
    /// `slot` is the Swift side's per-sequence contact index — `FrustView`
    /// maintains an `ObjectIdentifier(UITouch)`-keyed map, assigning `0` to a
    /// gesture's first-down touch and counting up for each additional live
    /// contact, resetting once no touches remain (the same first-contact-is-0
    /// convention the Android shell uses). It is forwarded verbatim as
    /// [`PointerId::touch`]`(slot)` on an [`InputEvent::PointerContact`], so the
    /// root's multi-contact contract (and the resampler's per-contact lane)
    /// apply to every contact, not just the first. The single-touch story is
    /// unchanged for `slot == 0`.
    ///
    /// A pen (`details.tool`) takes the same slot but is never resampled: each
    /// of its phases is sent at once as
    /// [`InputEvent::PointerContactDetailed`]. Finger samples still buffered for
    /// the next frame are delivered first, unresampled, so contacts reach the
    /// tree in the order they arrived. The redraw is implicit — the
    /// `CADisplayLink` loop posts a frame every vsync, so the mutated state is
    /// picked up on the next `frame()` without an explicit schedule (contrast
    /// the desktop shell's `request_redraw`).
    pub(crate) fn dispatch_touch(
        &mut self,
        phase: TouchPhase,
        slot: u32,
        x: f32,
        y: f32,
        details: PointerDetails,
    ) {
        let position = Point::new(x as f64, y as f64);
        let core_phase = core_phase_from_touch_phase(phase);
        // Latch for the frame gate: a touch between frames must force the next
        // frame to run so the mutated state is reflected.
        self.events_since_last_frame = true;

        // Pointer resampling: buffer the raw sample (stamped
        // on the shared resample clock) for [`Self::frame`] to emit a
        // frame-boundary-interpolated position; Down/Up/Cancel still pass
        // through losslessly. When the kill switch disabled the resampler,
        // deliver directly instead — pre-resampling behavior verbatim. A pen
        // always takes the direct branch, behind the finger samples already
        // buffered.
        let pointer_id = pointer_id_for_slot(slot);
        if is_resampled(details.tool, self.resampler.is_enabled()) {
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
            // report the latest display-link tick as the event time. Ticks are
            // recorded on skipped frames too, and none is later than the next
            // paint's time.
            if let Some(tick) = self.last_frame_time_nanos {
                self.app.advance_input_time(FrameTime::from_nanos(tick));
            }
            // Finger samples that arrived first go first.
            self.pointer_scratch.clear();
            self.resampler.flush(&mut self.pointer_scratch);
            self.dispatch_pointer_scratch();
            let contact = PointerEvent {
                phase: core_phase,
                position,
                button: PointerButton::Primary,
            };
            let event = direct_event(pointer_id, contact, details);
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

    /// Deliver one touch on hosted surface `surface_id`'s view
    /// (`frust_dispatch_hosted_touch`): `(x, y)` are logical points local to
    /// that view (`touch.location(in:)`), passed through untranslated, since
    /// the hosted subtree's origin is its view's. The id resolves against the
    /// last paint's records; one with no live record is dropped. Delivered at
    /// once through `hosted_pointer_event` under [`under_root_owner`],
    /// latching the frame gate like every other input entry.
    ///
    /// Synchronous on purpose: the answer is the pass's `scroll_consumed`
    /// (logical px, positive toward the content's end; zero for a dropped
    /// event), which the hosted view's drag recognizer reads on the move that
    /// crosses its slop to decide whether frust or the native sheet owns the
    /// drag. So the contact is not resampled (the resampler's lanes carry
    /// window-space contacts, and a buffered move would answer nothing), and a
    /// hosted move lands at its own event time rather than the frame boundary.
    /// The view forwards one contact per gesture (`hosted_pointer_event` names
    /// no pointer), so there is no hosted multi-touch. Cancel behaves as on the
    /// main surface, and the view sends its own before it lets a gesture go.
    pub(crate) fn dispatch_hosted_touch(
        &mut self,
        surface_id: u64,
        phase: TouchPhase,
        x: f32,
        y: f32,
    ) -> (f64, f64) {
        // Frame-gate latch, set even for a dropped event (see `dispatch_touch`).
        self.events_since_last_frame = true;
        let Some(id) = hosted_surface_id(self.app.hosted_surface_frames(), surface_id) else {
            log::debug!("frust-hosted: touch on hosted surface {surface_id} has no live record");
            return (0.0, 0.0);
        };
        let Some((lx, ly)) = hosted_point(x, y) else {
            return (0.0, 0.0);
        };
        let event =
            hosted_pointer_event(id, core_phase_from_touch_phase(phase), Point::new(lx, ly));
        let app = &mut self.app;
        let consumed = under_root_owner(|| app.event(&event)).scroll_consumed;
        (consumed.x, consumed.y)
    }

    /// The hosted surface whose subtree holds the focus session, as the number
    /// its `hostedSurface` op carried (`HostedSurfaceId::value`), or `None`
    /// while the session is on the main surface or there is none. Read live
    /// after a dispatch (`focused_hosted_surface`), so the IME poll that
    /// follows the tap focusing a sheet's field already names its surface. It
    /// rides the IME JSON as `"hostedSurface"`: `FrustView` stays the one
    /// text-input responder, and converts the field's surface-local caret and
    /// edit-menu anchor out of that surface's view.
    pub(crate) fn ime_hosted_surface(&self) -> Option<u64> {
        focused_hosted_surface(self.app.hosted_surface_frames(), self.app.focus_epoch())
            .map(|id| id.value())
    }

    /// The mouse or trackpad pointer moved to logical `(x, y)`
    /// (`frust_mouse_hover`), with or without a button held: a mouse-identity
    /// `Move` through the shared [`MousePointer`](frust_shell_common::MousePointer),
    /// delivered directly (never through the touch resampler), so it both
    /// hovers and drags. Points pass through with no scale division, as in
    /// [`Self::dispatch_touch`].
    pub(crate) fn mouse_hover(&mut self, x: f32, y: f32) {
        let event = self.mouse.hover(x as f64, y as f64);
        self.dispatch_mouse(Some(event));
    }

    /// A mouse button went down, up or was cancelled at logical `(x, y)`
    /// (`frust_mouse_button`). Primary always reaches the tree, a cancel
    /// included; a secondary or middle press passes its delivery latch in
    /// [`MousePointer::button`](frust_shell_common::MousePointer::button).
    pub(crate) fn mouse_button(
        &mut self,
        phase: PointerPhase,
        button: PointerButton,
        x: f32,
        y: f32,
    ) {
        let captured = self.app.is_pointer_captured();
        let event = self
            .mouse
            .button(phase, button, x as f64, y as f64, captured);
        self.dispatch_mouse(event);
    }

    /// A wheel or trackpad scroll at logical `(x, y)` (`frust_mouse_scroll`).
    /// `dx`/`dy` are logical points in frust's sense: a positive `dy` grows the
    /// scroll offset.
    pub(crate) fn mouse_scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        let event = self.mouse.scroll(x as f64, y as f64, dx as f64, dy as f64);
        self.dispatch_mouse(event);
    }

    /// The pointer left the view (`frust_mouse_left`): end any standing hover
    /// through `AppTree::pointer_left`, forcing a frame only when one ended.
    /// No event pass runs, so no owner wrap is needed.
    pub(crate) fn mouse_left(&mut self) {
        self.mouse.left();
        if self.app.pointer_left() {
            self.events_since_last_frame = true;
        }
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

    /// Feed one hardware-key callback from the Swift `FrustViewController`
    /// (`frust_key`) to the tree through the shared
    /// [`HardwareKeys`](frust_shell_common::hardware_key::HardwareKeys) router,
    /// which owns the mapping and delivers every press that resolves to a key to
    /// the tree first, whatever is focused; a Ctrl, Command or Option chord reads
    /// the base character. A press the tree declines or leaves to the platform
    /// goes on to UIKit's text routes, which type or edit and sync back as IME
    /// state; `frust_key` answers both with the delivered code.
    ///
    /// `usage` is `UIKey.keyCode` (a USB HID usage), `flags` the raw
    /// `UIKeyModifierFlags`, `typed`/`base` `characters` and
    /// `charactersIgnoringModifiers`. `repeat` is always `false`: UIKit sends no
    /// repeated `pressesBegan`. `key_command` marks the press of a chord a
    /// `UIKeyCommand` action delivered: it never reaches UIKit's text input, so
    /// the router records no text echo for it
    /// ([`HardwareKeys::dispatch_command_press`](frust_shell_common::hardware_key::HardwareKeys::dispatch_command_press)).
    /// Runs under [`under_root_owner`] and latches the frame gate like the other
    /// input entry points.
    pub(crate) fn hardware_key(
        &mut self,
        action: KeyAction,
        key_command: bool,
        usage: u32,
        flags: u32,
        typed: &str,
        base: &str,
    ) -> KeyVerdict {
        let mods = modifiers_from_uikit_flags(flags);
        let key = match action {
            KeyAction::Down => resolve_key(named_from_hid_usage(usage), typed, base, mods),
            _ => None,
        };
        self.events_since_last_frame = true;
        let keys = &mut self.hardware_keys;
        let app = self.app.as_mut();
        under_root_owner(|| {
            if key_command && action == KeyAction::Down {
                keys.dispatch_command_press(app, usage, key, mods, MobilePlatform::Ios)
            } else {
                keys.dispatch(app, action, usage, key, mods, false, MobilePlatform::Ios)
            }
        })
    }

    /// Deliver a soft-keyboard Backspace that had nothing to delete
    /// (`frust_soft_backspace`) to the focused widget as a Backspace press and
    /// release through
    /// [`HardwareKeys::soft_backspace`](frust_shell_common::hardware_key::HardwareKeys::soft_backspace).
    /// Runs under [`under_root_owner`] and latches the frame gate like the other
    /// input entry points.
    pub(crate) fn soft_backspace(&mut self) -> KeyVerdict {
        self.events_since_last_frame = true;
        let keys = &mut self.hardware_keys;
        let app = self.app.as_mut();
        under_root_owner(|| keys.soft_backspace(app))
    }

    /// Release every held hardware key and reset the modifiers to none: a
    /// [`KeyAction::Cancel`] through the same router and owner wrap as
    /// [`Self::hardware_key`]. The lifecycle edges call it (`willResignActive`,
    /// `didEnterBackground`) so a key held as the app leaves the foreground
    /// never stays down in the tree. Idempotent: with nothing held a second
    /// call delivers no event.
    pub(crate) fn hardware_keys_cancel(&mut self) {
        self.events_since_last_frame = true;
        let keys = &mut self.hardware_keys;
        let app = self.app.as_mut();
        let _ = under_root_owner(|| {
            keys.dispatch(
                app,
                KeyAction::Cancel,
                0,
                None,
                Modifiers::NONE,
                false,
                MobilePlatform::Ios,
            )
        });
    }

    /// Push a whole editing state from the platform IME mirror into the focused
    /// widget (the mobile state-sync path). Delegates to
    /// `AppTree::ime_apply`; the `EditingState`'s selection/composing indices are
    /// UTF-16 code units (converted to byte offsets by the widget/`frust-text`).
    /// The `needs_redraw` in the returned outcome is implicit here — the
    /// `CADisplayLink` loop already ticks the next frame every vsync — so it is
    /// dropped (mirror of [`Self::dispatch_touch`]).
    pub(crate) fn ime_apply(&mut self, state: EditingState) {
        let app = &mut self.app;
        let _ = under_root_owner(|| app.ime_apply(state));
        // Latch for the frame gate: an IME edit between frames must force the
        // next frame to run (mirror of [`Self::dispatch_touch`]).
        self.events_since_last_frame = true;
    }

    /// Forward a soft-keyboard editor action (the Return/Done key, sent by the
    /// Swift bridge through `frust_ime_action`) as an [`NamedKey::Enter`] key
    /// press down the focus path,
    /// followed at once by its [`InputEvent::KeyUp`]: the platform reports no key-up
    /// for a soft-keyboard action, so the release is synthesized to keep the
    /// tree's held-key set from retaining `Enter`.
    ///
    /// `action` is retained for future differentiation; every action maps to
    /// `Enter`. Reuses the same focus-routed key path a hardware Enter would, so
    /// a widget's submit/newline handling stays in one place.
    ///
    /// A Return UIKit inserted for a hardware Enter chord the tree already saw
    /// as a key (a Shift+Enter or bare Enter any focused field declined) is
    /// that press's echo and delivers nothing
    /// ([`HardwareKeys::take_text_echo`](frust_shell_common::hardware_key::HardwareKeys::take_text_echo)).
    pub(crate) fn ime_action(&mut self, _action: i32) {
        let keys = &mut self.hardware_keys;
        if keys.take_text_echo(&*self.app, NamedKey::Enter) {
            return;
        }
        let key = KeyEvent {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        };
        let press = InputEvent::Key(key.clone());
        let release = InputEvent::KeyUp(key);
        // Frame-gate latch: a keyboard action forces the next frame to run
        // (see `dispatch_touch`).
        self.events_since_last_frame = true;
        let app = &mut self.app;
        let _ = under_root_owner(|| {
            app.event(&press);
            app.event(&release)
        });
    }

    /// The IME surface the focused widget published (editing state + caret), for
    /// the FFI layer to serialize back to the Swift `UITextInput` bridge.
    /// Delegates to `AppTree::ime_state`; `None` when nothing is focused.
    pub(crate) fn ime_state(&self) -> Option<ImeState> {
        self.app.ime_state()
    }

    /// The focus holder's generation (`AppTree::focus_holder_epoch`, never `0`),
    /// published beside [`Self::ime_state`] so the Swift side can tell a move of
    /// focus to another editable from a change in, or a re-claim by, the same one.
    pub(crate) fn focus_holder_epoch(&self) -> u64 {
        self.app.focus_holder_epoch()
    }

    /// Deliver one clipboard/selection verb the host's edit menu (or a
    /// hardware-keyboard chord UIKit resolved through its responder chain)
    /// asked for, as an `InputEvent::EditCommand` — focus-routed, so it reaches
    /// the focused editable or nobody.
    ///
    /// The sibling of [`Self::dispatch_touch`]/[`Self::ime_apply`] and built
    /// the same way: under [`under_root_owner`] so a handler's `use_context`
    /// resolves, and latching the frame gate so the edit is painted on the next
    /// tick rather than waiting for an unrelated wake. The redraw is implicit —
    /// the `CADisplayLink` loop posts a frame every vsync.
    ///
    /// Never resampled: unlike a pointer move this is a discrete, lossless
    /// command, and a `Paste` carries text no interpolation could ever mean
    /// anything about.
    pub(crate) fn edit_command(&mut self, cmd: EditCommand) {
        let event = InputEvent::EditCommand(cmd);
        let app = &mut self.app;
        let _ = under_root_owner(|| app.event(&event));
        self.events_since_last_frame = true;
    }

    /// Take (and clear) the text a widget asked to put on the host pasteboard —
    /// a focused field's answer to a `Copy`/`Cut`. Delegates to
    /// `AppTree::take_clipboard_write`.
    ///
    /// **Destructive**, like the seam it delegates to: a clipboard write is an
    /// edge, so a caller that drains and drops the result loses it. The Swift
    /// side drains this once per `CADisplayLink` tick and writes any `Some`
    /// straight into `UIPasteboard.general`.
    pub(crate) fn take_clipboard_write(&mut self) -> Option<String> {
        self.app.take_clipboard_write()
    }

    /// Take (and clear) whether a widget asked the shell to read the host
    /// pasteboard back to it. Delegates to `AppTree::take_paste_request`.
    ///
    /// **Destructive**, for [`Self::take_clipboard_write`]'s reason. See
    /// [`crate::ffi_glue::take_paste_request`] for why this direction is
    /// unreachable in practice on iOS, and why it is still wired.
    pub(crate) fn take_paste_request(&mut self) -> bool {
        self.app.take_paste_request()
    }

    /// The selection-toolbar request the focused field published during the
    /// most recent paint — the anchor and enabled-verb set the Swift side
    /// presents the **system** edit menu from. Delegates to
    /// `AppTree::selection_toolbar`; `None` when no field has a selection worth
    /// a menu.
    ///
    /// A **level**, not an edge (contrast the two drains above): it is
    /// republished by every paint the selection survives, so reading it twice
    /// reads the same request. Pair it with
    /// [`Self::selection_toolbar_generation`] to tell "the same standing
    /// selection" from "a new one".
    pub(crate) fn selection_toolbar(&self) -> Option<SelectionToolbarRequest> {
        self.app.selection_toolbar()
    }

    /// The counter that moves on every **actual** change of
    /// [`Self::selection_toolbar`], its clearing included. Delegates to
    /// `AppTree::selection_toolbar_generation`.
    pub(crate) fn selection_toolbar_generation(&self) -> u64 {
        self.app.selection_toolbar_generation()
    }
}

/// The devtools UI-thread view of this handle (see
/// `frust_shell_common::devtools`). Injection lands on exactly the path
/// `dispatch_touch`/`ime_apply` above use — the `AppTree::event` seam inside
/// [`under_root_owner`], plus the `events_since_last_frame` frame-gate latch —
/// so a synthetic tap is hit-tested and routed like a real one and cannot be
/// skipped by the gate on the frame that follows it. Coordinates are logical
/// points, matching this shell's own touch path (no scale division).
#[cfg(feature = "devtools")]
impl frust_shell_common::devtools::DevtoolsUi for IosAppHandle {
    fn inspect(&self) -> Vec<frust_core::InspectNode> {
        self.app.inspect()
    }

    fn dispatch(&mut self, event: InputEvent) {
        self.events_since_last_frame = true;
        let app = &mut self.app;
        let _ = under_root_owner(|| app.event(&event));
    }

    /// Force the next `CADisplayLink` tick to Run and hand off a frame, so a parked `apply_patch`
    /// answer is released by `frame_submitted` even when the attempt installed nothing. Uses the
    /// frame gate's `events_since_last_frame` input, not the patch latch: the latch drives the
    /// `applied` probe line, which a refused apply must not log.
    fn request_frame(&mut self) {
        self.events_since_last_frame = true;
    }
}

// This whole module is `#[cfg(target_os = "ios")]` (see `crate`'s `lib.rs`),
// so these tests compile and run only under an iOS target — never in a host
// `cargo test --workspace` — the same reason the module doc above points at
// the desktop shell for this shape's host-testable coverage. They are still
// written here, against the real types, as the id-slot map's regression guard
// for the owed iOS-target/simulator gate.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_phase_from_touch_phase_maps_every_variant() {
        assert_eq!(
            core_phase_from_touch_phase(TouchPhase::Began),
            PointerPhase::Down
        );
        assert_eq!(
            core_phase_from_touch_phase(TouchPhase::Moved),
            PointerPhase::Move
        );
        assert_eq!(
            core_phase_from_touch_phase(TouchPhase::Ended),
            PointerPhase::Up
        );
        assert_eq!(
            core_phase_from_touch_phase(TouchPhase::Cancelled),
            PointerPhase::Cancel
        );
    }

    #[test]
    fn pointer_id_for_slot_stamps_a_touch_id() {
        // Slot 0 is the shared shell convention (mirrored by the Android
        // shell): a gesture's first-down touch is always slot 0 — the same
        // identity the single-touch story stamped before multi-contact
        // forwarding existed.
        assert_eq!(pointer_id_for_slot(0), PointerId::touch(0));
        assert_eq!(pointer_id_for_slot(1), PointerId::touch(1));
        assert_eq!(pointer_id_for_slot(7), PointerId::touch(7));
    }

    #[test]
    fn a_pen_reports_its_pressure_and_tilt() {
        let details = IosAppHandle::contact_details(1, 0.5, 0.25, -1.0);
        assert_eq!(details.tool, PointerTool::Pen);
        assert_eq!(details.pressure, Some(0.5));
        assert_eq!(
            details.tilt,
            Some(PenTilt {
                tilt: 0.25,
                orientation: -1.0
            })
        );
    }

    #[test]
    fn unreported_and_out_of_range_pen_values() {
        let pen = |p, t, o| IosAppHandle::contact_details(1, p, t, o);
        assert_eq!(pen(-1.0, 0.25, 0.0).pressure, None);
        assert_eq!(pen(f32::NAN, 0.25, 0.0).pressure, None);
        assert_eq!(pen(0.0, 0.25, 0.0).pressure, Some(0.0));
        assert_eq!(pen(1.5, 0.25, 0.0).pressure, Some(1.0));
        assert_eq!(pen(0.5, f32::NAN, f32::NAN).tilt, None);
        assert_eq!(pen(0.5, f32::NAN, 0.0).tilt, None);
        assert_eq!(pen(0.5, 0.25, f32::NAN).tilt, None);
    }

    #[test]
    fn a_finger_reports_nothing_whatever_it_is_sent() {
        for tool in [0, 2, 7] {
            assert_eq!(
                IosAppHandle::contact_details(tool, 0.5, 0.25, 1.0),
                PointerDetails::new(PointerTool::Finger)
            );
        }
    }

    #[test]
    fn a_pen_bypasses_the_resampler_and_a_finger_does_not() {
        assert!(!is_resampled(PointerTool::Pen, true));
        assert!(!is_resampled(PointerTool::Pen, false));
        assert!(is_resampled(PointerTool::Finger, true));
        assert!(!is_resampled(PointerTool::Finger, false));
    }

    #[test]
    fn a_direct_contact_carries_details_for_a_pen_only() {
        let id = PointerId::touch(1);
        let event = PointerEvent {
            phase: PointerPhase::Down,
            position: Point::new(1.0, 2.0),
            button: PointerButton::Primary,
        };
        let pen = PointerDetails::new(PointerTool::Pen);
        assert_eq!(
            direct_event(id, event, pen),
            InputEvent::PointerContactDetailed {
                pointer_id: id,
                event,
                details: pen
            }
        );
        assert_eq!(
            direct_event(id, event, PointerDetails::new(PointerTool::Finger)),
            InputEvent::PointerContact {
                pointer_id: id,
                event
            }
        );
    }

    #[test]
    fn pointer_id_for_slot_keeps_distinct_slots_distinct() {
        assert_ne!(pointer_id_for_slot(0), pointer_id_for_slot(1));
    }
}
