//! The Frust-drawn alert and plain sheet: what
//! [`show_alert`](super::show_alert) and [`show_sheet`](super::show_sheet)
//! present on the targets with no native one, behind the `frust-api` feature.
//! The alert is drawn on desktop Linux, Windows and web; the sheet there and on
//! macOS, which has a native alert and no native sheet. The app places
//! [`native_sheet_host`](super::view_sheet::native_sheet_host) once; without it,
//! or with
//! [`drawn_presentations(false)`](super::view_sheet::NativeSheetHost::drawn_presentations)
//! on it, the calls stay [`PresentError::Unsupported`] and one warning of each
//! kind is logged. A sheet whose body is a frust view is not drawn here.
//!
//! # Request and wake
//!
//! One process-wide slot ([`DRAWN`], a `Mutex` never held across a callback, a
//! signal write or a sender's send or drop) holds the pending sheet, the
//! pending alert and a signal owned by the placed host. The host reads that
//! signal while the tree is rebuilt, so the shell's tracked rebuild scope
//! subscribes to it; every request and every resolution writes it, which
//! dirties that scope and wakes the frame loop on every shell, the web one
//! included. `frust::texture::request_frame` is called beside it for the shells
//! that honour an owed frame. Both are legal from an event handler or a
//! UI-thread task, where requests are made.
//!
//! # The layer
//!
//! The host keeps each dialog in a pod of its own beside the app's child and
//! registers it from its paint as a modal overlay entry, so it draws above the
//! whole tree and the root gives it what a modal gets: Tab stays on the
//! dialog's controls, the page's shortcuts are masked, a declined Escape comes
//! to it, and focus returns to its previous holder when it closes. The sheet's
//! entry is registered before the alert's, so an alert over a sheet is drawn
//! above it; while it is up every input goes to the alert and the sheet is
//! inert.
//!
//! An entry covers the window from its first paint, so no pointer press, move
//! or scroll reaches anything else: not the page, not a surface the page
//! floated, not a sibling of the host. Input aimed at a surface another owner
//! floated above the dialog stays that owner's and never changes the dialog.
//! A pointer routed to a floated surface leaves the page's hover where it was,
//! so the host ends that hover itself as a dialog opens, and cancels a press
//! the page held.
//!
//! A dialog that opens as another leaves takes over its entry's key, so the
//! root sees one modal surface throughout and focus returns, once the last
//! closes, to where it was before the first opened.
//!
//! The accessibility tree holds the topmost dialog and neither the app's child
//! nor a sheet under an alert.
//!
//! # The alert
//!
//! It answers as the macOS arm does where the two can agree: Escape resolves
//! the `Cancel`-role action's id (and does nothing without one), `dismiss`
//! resolves [`AlertOutcome::Dismissed`], the end of the sheet it is over
//! resolves [`AlertOutcome::Cancelled`], and [`AlertSpec::cancelable`] and
//! [`AlertSpec::anchor`] are not read.
//!
//! Dropping the presentation leaves the alert up, as on the native arms: it
//! stays until the user answers it (the answer is discarded), a later alert
//! takes its place, a sheet is requested, or the sheet it is over ends.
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
//! # The sheet
//!
//! A panel on the bottom edge of the window the host covers, full width up to
//! [`SHEET_MAX_WIDTH`] and centred beyond it, as tall as its content up to
//! [`SHEET_MAX_HEIGHT`] of the window, then scrolling. It holds the title, the
//! message, the image and one button per action row, in that order. A row
//! [`SheetSpec::on_row_tap`] names calls its listener and leaves the sheet up;
//! every other row resolves [`SheetOutcome::Action`].
//!
//! With [`SheetSpec::dismissible`], Escape and a press on the barrier resolve
//! [`SheetOutcome::Dismissed`] with [`DismissReason::User`]; without it they do
//! nothing. `dismiss` resolves [`DismissReason::Programmatic`], and the host
//! leaving the tree [`SheetOutcome::HostLost`]. Dropping the presentation
//! leaves the sheet up, as on the native arms: it stays until the user closes
//! it or a later sheet takes its place. The exception is a sheet nothing could
//! then close (not dismissible, and no row that resolves it), which is removed.
//! A dismissible sheet with no rows publishes a "Dismiss" accessibility action.
//!
//! Focus starts on an action row by the alert's rule, among the rows that
//! resolve the sheet; with none of those, on the first event row that is not
//! destructive (else the first); with no rows, on the panel. Enter and Space
//! take the focused button only.
//!
//! [`SheetSpec::corner_radius`] rounds the panel's top corners and
//! [`SheetSpec::background`] fills it. Not read: [`SheetSpec::detents`],
//! [`SheetSpec::selected`], [`SheetSpec::grabber`],
//! [`SheetSpec::scrolling_expands`], [`SheetSpec::largest_undimmed`],
//! [`SheetSpec::tint`] and [`SheetSpec::dark`] (the panel and its buttons follow
//! the app's Frust theme). [`SheetHandle::select_detent`](super::SheetHandle::select_detent)
//! does nothing and logs once, and [`SheetSpec::on_detent`] is never called. A
//! drag does not swipe the sheet away.
//!
//! # Native controls
//!
//! In the default composition mode native controls are drawn above Frust
//! content. The drawn alert appears only where no native alert exists, but the
//! drawn sheet also appears on macOS, where it therefore sits under any native
//! control on screen. A macOS alert is the system's, above the drawn sheet.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use frust::authoring::{
    Chord, CornerRadii, OverlayKey, ShortcutDecl, ShortcutId, ShortcutScope, ThemeTextColor,
    ThemeTextType, build_child, mark_pending_result_flush, rebuild_child, retire_stale_focus_links,
    route_event, route_event_single, teardown_child,
};
use frust::{
    Align, Alignment, ButtonStyle, ButtonView, CrossAxisAlignment, EdgeInsets, FocusHandle, Get,
    GetUntracked, Image, ImageSource, Padding, RwSignal, Theme, Update, button, column,
    scroll_view, text,
};
use frust_core::accesskit::{Action, CustomAction, Role};
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, Component, ComponentView, EventCtx,
    EventResult, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers, NamedKey, OutsideTap,
    OverlayBand, OverlayEntry, OverlayEventKind, OverlayInput, OverlayKeys, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, SemanticsCtx, View, Widget, any, component,
};
use kurbo::{Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use super::{
    ActionRole, AlertAction, AlertHost, AlertOutcome, AlertSpec, Detent, DismissReason, Kind,
    PresentError, RowListener, Sender, SheetAction, SheetHost, SheetOutcome, SheetSender,
    SheetSpec, UnsupportedSheet, first_claim, view_sheet,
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
/// The sheet panel's widest.
const SHEET_MAX_WIDTH: f64 = 640.0;
/// The sheet panel's tallest, as a share of the window's height.
const SHEET_MAX_HEIGHT: f64 = 0.85;

/// The id of the dismiss action a sheet with no rows publishes.
const DISMISS_ACTION: i32 = 1;

/// The request waiting for an answer.
struct Request {
    generation: u64,
    spec: AlertSpec,
    tx: Sender<AlertOutcome>,
    /// The sheet the alert was accepted over.
    over: Option<u64>,
}

/// The sheet waiting for an answer.
struct SheetRequest {
    generation: u64,
    spec: SheetSpec,
    /// The image row, decoded; `None` when there is none or it does not decode.
    image: Option<ImageSource>,
    tx: SheetSender,
}

/// The process-wide slot (module doc's *Request and wake*).
struct Slot {
    request: Option<Request>,
    sheet: Option<SheetRequest>,
    /// The placed host's token and the signal its rebuild subscribes to.
    wake: Option<(u64, RwSignal<u64>)>,
}

static DRAWN: Mutex<Slot> = Mutex::new(Slot {
    request: None,
    sheet: None,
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

/// Take down an alert still up over the sheet `sheet`, which has ended. The
/// sheet's sender already cancelled a live one, so this is one whose future was
/// dropped: it goes with its sheet, as on a phone.
fn drop_alert_over(sheet: u64) {
    let orphan = {
        let mut slot = lock();
        if slot
            .request
            .as_ref()
            .is_some_and(|request| request.over == Some(sheet))
        {
            slot.request.take()
        } else {
            None
        }
    };
    // Dropped unlocked, like every sender.
    drop(orphan);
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

/// Take the sheet of `generation` out of the slot, if it is the live one.
fn take_sheet(generation: u64) -> Option<SheetRequest> {
    let mut slot = lock();
    if slot
        .sheet
        .as_ref()
        .is_some_and(|sheet| sheet.generation == generation)
    {
        slot.sheet.take()
    } else {
        None
    }
}

/// Resolve the sheet of `generation` with `outcome`; a no-op when it is no
/// longer live. The alert over it is cancelled first, by [`SheetSender`].
fn resolve_sheet(generation: u64, outcome: SheetOutcome) {
    if let Some(sheet) = take_sheet(generation) {
        sheet.tx.send(Ok(outcome));
        drop_alert_over(generation);
        wake();
    }
}

/// What Escape and a press on the barrier do to a sheet: close a dismissible
/// one as the user's dismissal.
fn swipe_away(generation: u64) {
    let dismissible = lock()
        .sheet
        .as_ref()
        .is_some_and(|sheet| sheet.generation == generation && sheet.spec.dismissible);
    if dismissible {
        resolve_sheet(generation, SheetOutcome::Dismissed(DismissReason::User));
    }
}

/// A tap on an event row: call its listener while the sheet is still live.
fn row_tap(generation: u64, listener: &RowListener) {
    let live = lock()
        .sheet
        .as_ref()
        .is_some_and(|sheet| sheet.generation == generation);
    // Called unlocked: the listener may request an alert.
    if live {
        listener();
    }
}

/// The dropped `Presentation`'s hook of a sheet nothing else could close:
/// take it down, and the alert over it with it.
fn remove_stuck_sheet(generation: u64) {
    if let Some(sheet) = take_sheet(generation) {
        // Its sender cancels the alert over it as it drops.
        drop(sheet);
        drop_alert_over(generation);
        wake();
    }
}

/// The host `token` is leaving the tree: what it was showing is lost. The
/// sheet goes first, so an alert over it resolves `Cancelled` before it; an
/// alert on its own resolves `HostLost`.
pub(super) fn host_gone(token: u64) {
    let sheet = {
        let mut slot = lock();
        if !slot.wake.is_some_and(|(owner, _)| owner == token) {
            return;
        }
        slot.wake = None;
        slot.sheet.take()
    };
    if let Some(sheet) = sheet {
        sheet.tx.send(Ok(SheetOutcome::HostLost));
    }
    let request = lock().request.take();
    if let Some(request) = request {
        request.tx.send(Ok(AlertOutcome::HostLost));
    }
}

/// Called from the placed host's build and rebuild: subscribe the running
/// tracked scope to the wake signal and answer the sheet and the alert to show.
fn follow(token: u64) -> [Option<(u64, Content)>; 2] {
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
    let slot = lock();
    [
        slot.sheet.as_ref().map(|sheet| {
            let content = Content::Sheet(sheet.spec.clone(), sheet.image.clone());
            (sheet.generation, content)
        }),
        slot.request.as_ref().map(|request| {
            let content = Content::Alert(request.spec.clone());
            (request.generation, content)
        }),
    ]
}

/// Claimed by the first request refused for want of a host, which warns.
#[cfg_attr(target_os = "macos", allow(dead_code))]
static NO_HOST_WARNED: AtomicBool = AtomicBool::new(false);

/// The drawn alert arm.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) struct Host;

impl AlertHost for Host {
    fn show_alert(
        spec: AlertSpec,
        tx: Sender<AlertOutcome>,
        generation: u64,
    ) -> Result<(), PresentError> {
        if !view_sheet::draws_presentations() {
            if first_claim(&NO_HOST_WARNED) {
                log::warn!(
                    "frust-native-widgets: show_native_alert resolves to \
                     PresentError::Unsupported here until a native_sheet_host is placed with \
                     its drawn presentations on; place it once above the app's navigator to \
                     have the alert drawn"
                );
            }
            return Err(PresentError::Unsupported);
        }
        let over = super::sheet_under(generation);
        let displaced = lock().request.replace(Request {
            generation,
            spec,
            tx,
            over,
        });
        // Dropped unlocked: a sender's drop re-enters the slot bookkeeping.
        drop(displaced);
        wake();
        Ok(())
    }

    fn dismiss(generation: u64) {
        resolve(generation, AlertOutcome::Dismissed);
    }

    fn cancel(generation: u64) {
        resolve(generation, AlertOutcome::Cancelled);
    }
}

/// Claimed by the first sheet refused for want of a host, which warns.
static NO_SHEET_HOST_WARNED: AtomicBool = AtomicBool::new(false);

/// Claimed by the first `select_detent` on a drawn sheet, which logs.
static DETENT_WARNED: AtomicBool = AtomicBool::new(false);

/// The drawn sheet arm.
pub(crate) struct SheetArm;

impl SheetHost for SheetArm {
    fn show_sheet(spec: SheetSpec, tx: SheetSender, generation: u64) -> Result<(), PresentError> {
        if spec.hosted_surface.is_some() {
            return UnsupportedSheet::show_sheet(spec, tx, generation);
        }
        if !view_sheet::draws_presentations() {
            if first_claim(&NO_SHEET_HOST_WARNED) {
                log::warn!(
                    "frust-native-widgets: show_native_sheet resolves to \
                     PresentError::Unsupported here until a native_sheet_host is placed with \
                     its drawn presentations on; place it once above the app's navigator to \
                     have the sheet drawn"
                );
            }
            return Err(PresentError::Unsupported);
        }
        let image =
            spec.content
                .image
                .as_deref()
                .and_then(|bytes| match ImageSource::decode(bytes) {
                    Ok(image) => Some(image),
                    Err(err) => {
                        log::warn!("frust-native-widgets: the sheet's image is omitted: {err}");
                        None
                    }
                });
        // A live alert refuses a sheet, so one still up was dropped: it goes,
        // as on the native sheet arms.
        let orphan = lock().request.take();
        drop(orphan);
        let displaced = lock().sheet.replace(SheetRequest {
            generation,
            spec,
            image,
            tx,
        });
        // Dropped unlocked: a sender's drop re-enters the slot bookkeeping.
        drop(displaced);
        wake();
        Ok(())
    }

    fn abandon_hook(spec: &SheetSpec) -> Option<fn(u64)> {
        let closable = spec.dismissible
            || (0..spec.content.actions.len()).any(|index| spec.row_listener(index).is_none());
        (!closable).then_some(remove_stuck_sheet as fn(u64))
    }

    fn dismiss(generation: u64) {
        resolve_sheet(
            generation,
            SheetOutcome::Dismissed(DismissReason::Programmatic),
        );
    }

    fn select_detent(_generation: u64, detent: Detent) {
        if first_claim(&DETENT_WARNED) {
            log::warn!(
                "frust-native-widgets: select_detent({detent:?}) ignored: the drawn sheet has \
                 no detents"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// The host's half
// ---------------------------------------------------------------------------

/// What one dialog shows.
#[derive(Clone)]
enum Content {
    Alert(AlertSpec),
    Sheet(SheetSpec, Option<ImageSource>),
}

/// The dialog's state boundary: a component over `()`, so the dialog's views
/// and callbacks are the same whatever the app's state is.
struct Dialog {
    generation: u64,
    content: Content,
    /// Set while another dialog is above this one.
    covered: Rc<Cell<bool>>,
}

impl Component for Dialog {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let generation = self.generation;
        match &self.content {
            Content::Alert(spec) => any::<(), _>(DialogView {
                generation,
                spec: spec.clone(),
            }),
            Content::Sheet(spec, image) => any::<(), _>(SheetView {
                generation,
                spec: spec.clone(),
                image: image.clone(),
                covered: Rc::clone(&self.covered),
            }),
        }
    }
}

/// A mounted dialog.
struct Mounted {
    kind: Kind,
    generation: u64,
    view: ComponentView<Dialog>,
    /// Shared with the overlay registration the root paints.
    pod: Rc<RefCell<ChildPod>>,
    /// The overlay entry's key, which the next dialog inherits (module doc's
    /// *The layer*).
    key: OverlayKey,
    /// [`Dialog::covered`]: a covered dialog asks for focus only once it is on
    /// top, where the modal root grants it.
    covered: Rc<Cell<bool>>,
}

impl Mounted {
    /// What Escape does to this dialog.
    fn escape(&self) {
        match self.kind {
            Kind::Alert => escape(self.generation),
            Kind::Sheet => swipe_away(self.generation),
        }
    }
}

/// What a `native_sheet_host` widget keeps for the drawn dialogs: a sheet, and
/// an alert above it.
#[derive(Default)]
pub(super) struct Layer {
    sheet: Option<Mounted>,
    alert: Option<Mounted>,
    /// The host's window-space origin as of the last paint.
    origin: Point,
    window: Size,
}

impl Layer {
    /// Follow the slot, as the host's build or rebuild: rebuild each mounted
    /// dialog while its request is live, take it down once it is not, mount a
    /// newly live one. `placed` is whether this host is the placed one. Also
    /// answers whether a dialog was mounted.
    pub(super) fn sync<Outer: 'static>(
        &mut self,
        token: u64,
        placed: bool,
        ctx: &mut BuildCtx<'_>,
    ) -> (ChangeFlags, bool) {
        let [sheet, alert] = if placed { follow(token) } else { [None, None] };
        // The keys of the dialogs leaving now, bottom first, for those arriving.
        let mut freed = VecDeque::new();
        let mut flags = Self::leave::<Outer>(&mut self.sheet, &sheet, &mut freed, ctx)
            | Self::leave::<Outer>(&mut self.alert, &alert, &mut freed, ctx);
        let mut opened = false;
        for (slot, kind, live) in [
            (&mut self.sheet, Kind::Sheet, sheet),
            (&mut self.alert, Kind::Alert, alert),
        ] {
            let Some((generation, content)) = live else {
                continue;
            };
            if let Some(mounted) = slot {
                // Still the live one: anything else has just left.
                let mut pod = mounted.pod.borrow_mut();
                flags |= rebuild_child::<Outer, _>(&mounted.view, &mounted.view, &mut pod, ctx);
                continue;
            }
            let covered = Rc::new(Cell::new(false));
            let view = component(Dialog {
                generation,
                content,
                covered: Rc::clone(&covered),
            });
            let pod = build_child::<Outer, _>(&view, ctx);
            *slot = Some(Mounted {
                kind,
                generation,
                view,
                pod: Rc::new(RefCell::new(pod)),
                key: freed.pop_front().unwrap_or_else(OverlayKey::next),
                covered,
            });
            // A housekeeping pass on this frame ends a press held elsewhere.
            mark_pending_result_flush();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            opened = true;
        }
        if let Some(sheet) = &self.sheet {
            sheet.covered.set(self.alert.is_some());
        }
        (flags, opened)
    }

    /// Take the dialog in `slot` down unless it is still the `live` one,
    /// freeing its key.
    fn leave<Outer: 'static>(
        slot: &mut Option<Mounted>,
        live: &Option<(u64, Content)>,
        freed: &mut VecDeque<OverlayKey>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let Some(mounted) = slot else {
            return ChangeFlags::NONE;
        };
        if live
            .as_ref()
            .is_some_and(|(generation, _)| *generation == mounted.generation)
        {
            return ChangeFlags::NONE;
        }
        freed.push_back(mounted.key);
        Self::unmount_one::<Outer>(slot, ctx);
        ChangeFlags::LAYOUT | ChangeFlags::PAINT
    }

    fn unmount_one<Outer: 'static>(slot: &mut Option<Mounted>, ctx: &mut BuildCtx<'_>) {
        if let Some(mounted) = slot.take() {
            let mut pod = mounted.pod.borrow_mut();
            teardown_child::<Outer, _>(&mounted.view, &mut pod, ctx);
        }
    }

    pub(super) fn unmount<Outer: 'static>(&mut self, ctx: &mut BuildCtx<'_>) {
        Self::unmount_one::<Outer>(&mut self.alert, ctx);
        Self::unmount_one::<Outer>(&mut self.sheet, ctx);
    }

    /// The mounted dialogs, bottom one first.
    fn mounted(&self) -> impl Iterator<Item = &Mounted> {
        self.sheet.iter().chain(&self.alert)
    }

    pub(super) fn layout(&mut self, ctx: &mut LayoutCtx) {
        self.window = ctx.window_size();
        for mounted in self.mounted() {
            let mut pod = mounted.pod.borrow_mut();
            pod.layout_child(ctx, &BoxConstraints::tight(self.window));
            pod.set_origin(Point::ZERO);
        }
    }

    /// Register the dialogs above the tree, the alert last. Called after the
    /// child's paint, so the entries come after any surface the child floated.
    pub(super) fn paint(&mut self, ctx: &mut PaintCtx) {
        self.origin = ctx.origin();
        let window_rect = Rect::from_origin_size(Point::ZERO, self.window);
        for mounted in self.mounted() {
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
    }

    /// The host's event half while a dialog is up: input goes to the topmost
    /// one. `None` leaves the event to the host's ordinary routing.
    pub(super) fn event(
        &mut self,
        ctx: &mut EventCtx<'_>,
        event: &InputEvent,
        child: &mut ChildPod,
    ) -> Option<EventResult> {
        let origin = self.origin.to_vec2();
        let (mounted, beneath) = match (self.alert.as_mut(), self.sheet.as_mut()) {
            (Some(alert), sheet) => (alert, sheet),
            (None, Some(sheet)) => (sheet, None),
            (None, None) => return None,
        };
        retire_stale_focus_links([&mut *child]);
        mounted.pod.borrow_mut().retire_stale_focus_link();
        // A press held under the dialog as it opened ends now.
        let mut held = child.is_active();
        if held {
            child.event_child(ctx, &pointer(PointerPhase::Cancel, Point::ZERO));
            child.set_active(false);
        }
        if let Some(beneath) = &beneath {
            beneath.pod.borrow_mut().retire_stale_focus_link();
            if beneath.pod.borrow().is_active() {
                forward(beneath, ctx, &pointer(PointerPhase::Cancel, Point::ZERO));
                held = true;
            }
        }
        if held {
            ctx.request_redraw();
        }
        match event {
            // The entry covers the window, so a bare pointer is a gesture
            // captured elsewhere as the dialog opened, or one of its own.
            InputEvent::Pointer(p) => {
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
                let covered = beneath.is_some_and(|sheet| sheet.key == overlay.key);
                let local = match &overlay.kind {
                    // Pointer input aimed at either dialog's entry is the
                    // top one's.
                    OverlayEventKind::Pointer(p) if own || covered => Some(InputEvent::Pointer(*p)),
                    OverlayEventKind::Scroll { position, delta } if own || covered => {
                        Some(InputEvent::Scroll {
                            position: *position,
                            delta: *delta,
                        })
                    }
                    // Another owner's is that owner's: it never changes the
                    // dialog, and the page under the dialog takes none.
                    OverlayEventKind::Pointer(_) | OverlayEventKind::Scroll { .. } => {
                        return Some(EventResult::Ignored);
                    }
                    OverlayEventKind::Scale { .. } => return Some(EventResult::Ignored),
                    // A key aimed at either dialog is the top one's.
                    OverlayEventKind::Key(key) if own || covered => {
                        let event = InputEvent::Key(key.clone());
                        if key_event(mounted, ctx, &event, key) == EventResult::Handled {
                            ctx.consume_overlay_key();
                        }
                        None
                    }
                    // Anything else of a covered sheet's goes no further.
                    _ if covered => return Some(EventResult::Ignored),
                    // Another owner's other events are its own.
                    _ if !own => return None,
                    OverlayEventKind::Shortcut(id) => Some(InputEvent::Shortcut(*id)),
                    OverlayEventKind::ShortcutReleased(id) => {
                        Some(InputEvent::ShortcutReleased(*id))
                    }
                    OverlayEventKind::Semantics(action) => {
                        Some(InputEvent::Semantics(action.clone()))
                    }
                    OverlayEventKind::Key(_) | OverlayEventKind::OutsideDown => None,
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
                if let Some(beneath) = &beneath {
                    forward(beneath, ctx, event);
                }
                forward(mounted, ctx, event);
                None
            }
            InputEvent::Shortcut(_)
            | InputEvent::ShortcutReleased(_)
            | InputEvent::Semantics(_) => None,
        }
    }

    /// Publish the topmost dialog when one is up, answering `true`: the caller
    /// then publishes nothing of what lies beneath.
    pub(super) fn semantics(&self, ctx: &mut SemanticsCtx) -> bool {
        let Some(mounted) = self.alert.as_ref().or(self.sheet.as_ref()) else {
            return false;
        };
        if let Ok(pod) = mounted.pod.try_borrow() {
            pod.semantics_child_at(ctx, Point::ZERO);
        }
        true
    }

    pub(super) fn visit(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for mounted in self.mounted() {
            if let Ok(pod) = mounted.pod.try_borrow() {
                visitor(&pod);
            }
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
            mounted.escape();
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
    /// The title and the message in one scrolling body, each when not empty
    /// and the body when either is, then one view per action.
    fn children(&self) -> Vec<AnyView<()>> {
        let mut children = Vec::new();
        let (title, message) = (&self.spec.title, &self.spec.message);
        if !title.is_empty() || !message.is_empty() {
            let mut body = column::<()>()
                .gap(GAP)
                .cross_axis(CrossAxisAlignment::Start);
            if !title.is_empty() {
                body = body.child(
                    text(title.clone())
                        .themed_role(ThemeTextColor::OnSurface)
                        .themed_type(ThemeTextType::TitleLarge),
                );
            }
            if !message.is_empty() {
                body = body.child(
                    text(message.clone())
                        .themed_role(ThemeTextColor::OnSurfaceVariant)
                        .themed_type(ThemeTextType::BodyMedium),
                );
            }
            children.push(any::<(), _>(scroll_view(body).shrink_wrap(true)));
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
                covered: Rc::default(),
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

        // The body takes what the actions leave, and scrolls.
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
        let scrim = scrim_of(theme);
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

/// The index of the action row focus starts on (module doc's *The sheet*):
/// among the rows that resolve the sheet by the alert's rule, else the first
/// event row that destroys nothing, else the first. `None` without rows.
fn sheet_focus(spec: &SheetSpec) -> Option<usize> {
    let actions = &spec.content.actions;
    let outcomes: Vec<(usize, &SheetAction)> = actions
        .iter()
        .enumerate()
        .filter(|(index, _)| spec.row_listener(*index).is_none())
        .collect();
    let first = |wanted: fn(ActionRole) -> bool| {
        outcomes
            .iter()
            .find(|(_, action)| wanted(action.role))
            .map(|(index, _)| *index)
    };
    first(|role| role == ActionRole::Default)
        .or_else(|| first(|role| role == ActionRole::Cancel))
        .or_else(|| first(|role| role != ActionRole::Destructive))
        .or_else(|| outcomes.first().map(|(index, _)| *index))
        .or_else(|| {
            actions
                .iter()
                .position(|action| action.role != ActionRole::Destructive)
        })
        .or_else(|| (!actions.is_empty()).then_some(0))
}

/// The barrier and the sheet's panel over the whole window.
#[derive(Clone)]
struct SheetView {
    generation: u64,
    spec: SheetSpec,
    image: Option<ImageSource>,
    covered: Rc<Cell<bool>>,
}

impl SheetView {
    /// The scrolling content: the title, the message, the image and one button
    /// per action row, each when present.
    fn body(&self) -> AnyView<()> {
        let content = &self.spec.content;
        let mut rows = column::<()>()
            .gap(GAP)
            .cross_axis(CrossAxisAlignment::Stretch);
        if let Some(title) = content.title.as_ref().filter(|title| !title.is_empty()) {
            rows = rows.child(
                text(title.clone())
                    .themed_role(ThemeTextColor::OnSurface)
                    .themed_type(ThemeTextType::TitleLarge),
            );
        }
        if let Some(message) = content.message.as_ref().filter(|text| !text.is_empty()) {
            rows = rows.child(
                text(message.clone())
                    .themed_role(ThemeTextColor::OnSurfaceVariant)
                    .themed_type(ThemeTextType::BodyMedium),
            );
        }
        if let Some(image) = &self.image {
            // Loosened to the content width: its natural size, scaled down
            // to fit with its shape kept, never up.
            rows = rows.child(Align(Alignment::CENTER, Image(image.clone())));
        }
        let default = content
            .actions
            .iter()
            .position(|action| action.role == ActionRole::Default);
        let focused = sheet_focus(&self.spec);
        let generation = self.generation;
        for (index, action) in content.actions.iter().enumerate() {
            let choose: Arc<dyn Fn() + Send + Sync> = match self.spec.row_listener(index) {
                Some(listener) => Arc::new(move || row_tap(generation, &listener)),
                None => {
                    let id = action.id.clone();
                    Arc::new(move || {
                        resolve_sheet(generation, SheetOutcome::Action(id.clone()));
                    })
                }
            };
            rows = rows.child(ActionView {
                label: action.label.clone(),
                style: style_of(action.role, default == Some(index)),
                initial_focus: focused == Some(index),
                covered: Rc::clone(&self.covered),
                choose,
            });
        }
        any::<(), _>(scroll_view(Padding(EdgeInsets::all(PADDING), rows)).shrink_wrap(true))
    }
}

struct SheetWidget {
    generation: u64,
    title: String,
    corner_radius: Option<f64>,
    background: Option<u32>,
    body: ChildPod,
    panel: Rect,
    /// Whether the dialog node offers the dismiss action: a dismissible sheet
    /// with no rows has no button to leave by.
    dismiss_action: bool,
    /// The panel's own focus, for a sheet with no button to start on.
    focus: Option<FocusHandle>,
    requested: bool,
    covered: Rc<Cell<bool>>,
}

impl View<()> for SheetView {
    type Element = SheetWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> SheetWidget {
        SheetWidget {
            generation: self.generation,
            title: self.spec.content.title.clone().unwrap_or_default(),
            corner_radius: self.spec.corner_radius,
            background: self.spec.background,
            body: build_child::<(), _>(&self.body(), ctx),
            panel: Rect::ZERO,
            dismiss_action: self.spec.dismissible && self.spec.content.actions.is_empty(),
            focus: sheet_focus(&self.spec).is_none().then(FocusHandle::new),
            requested: false,
            covered: Rc::clone(&self.covered),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut SheetWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        rebuild_child::<(), _>(&prev.body(), &self.body(), &mut element.body, ctx)
    }

    fn teardown(&self, element: &mut SheetWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child::<(), _>(&self.body(), &mut element.body, ctx);
    }
}

impl Widget for SheetWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let window = bc.max();
        let insets = ctx.window_insets();
        let (pad, keyboard) = (insets.view_padding, insets.view_insets);
        let left = pad.left.max(keyboard.left);
        let right = pad.right.max(keyboard.right);
        let top = pad.top.max(keyboard.top);
        let bottom = (window.height - keyboard.bottom).max(0.0);
        // The panel reaches the window's edge; its content stays clear of it.
        let clearance = (pad.bottom - keyboard.bottom).max(0.0);
        let safe = (window.width - left - right).max(0.0);
        let width = safe.min(SHEET_MAX_WIDTH);
        let tallest = (window.height * SHEET_MAX_HEIGHT)
            .min(bottom - top)
            .max(0.0);
        let size = self.body.layout_child(
            ctx,
            &BoxConstraints::new(
                Size::new(width, 0.0),
                Size::new(width, (tallest - clearance).max(0.0)),
            ),
        );
        let height = size.height + clearance;
        let origin = Point::new(left + (safe - width) / 2.0, bottom - height);
        self.body.set_origin(origin);
        self.panel = Rect::from_origin_size(origin, Size::new(width, height));
        window
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = theme_or_neutral(Theme::from_paint_ctx(ctx));
        let scheme = theme.scheme();
        let fill = self
            .background
            .map_or(scheme.surface_container_high, |argb| {
                let [a, r, g, b] = argb.to_be_bytes();
                Color::from_rgba8(r, g, b, a)
            });
        let radius = frust::ShapeScale::resolve(
            self.corner_radius.unwrap_or(theme.shape.large),
            self.panel.width(),
            self.panel.height(),
        );
        scene.fill_rect(ctx.origin(), ctx.size(), scrim_of(theme));
        scene.fill_rounded_rect_radii(
            ctx.origin() + self.panel.origin().to_vec2(),
            self.panel.size(),
            CornerRadii {
                top_left: radius,
                top_right: radius,
                bottom_right: 0.0,
                bottom_left: 0.0,
            },
            fill,
        );
        if let Some(handle) = &self.focus {
            ctx.bind_focus_handle(handle);
            if !self.requested && !self.covered.get() {
                self.requested = true;
                handle.request();
            }
        }
        self.body.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // A held Enter or Space answers nothing.
        if let InputEvent::Key(key) = event
            && key.repeat
            && is_activation_key(key)
        {
            return EventResult::Handled;
        }
        if let InputEvent::Pointer(p) = event
            && p.phase == PointerPhase::Down
            && p.button == PointerButton::Primary
            && !self.panel.contains(p.position)
        {
            swipe_away(self.generation);
            ctx.request_redraw();
            return EventResult::Handled;
        }
        if self.dismiss_action
            && let InputEvent::Semantics(routed) = event
            && ctx.semantics_slot() == Some(0)
            && routed.custom_action_id() == Some(DISMISS_ACTION)
        {
            swipe_away(self.generation);
            ctx.request_redraw();
            return EventResult::Handled;
        }
        let result = route_event_single(&mut self.body, ctx, event);
        match event {
            InputEvent::Pointer(_) | InputEvent::Scroll { .. } => EventResult::Handled,
            _ => result,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // The pod sits at the window's origin, so the panel is window space.
        let panel = self.panel;
        ctx.push_container(
            Role::Dialog,
            |node| {
                node.set_modal();
                node.set_label(self.title.as_str());
                if self.dismiss_action {
                    node.add_action(Action::CustomAction);
                    node.set_custom_actions(vec![CustomAction {
                        id: DISMISS_ACTION,
                        description: "Dismiss".into(),
                    }]);
                }
                node.set_bounds(frust_core::accesskit::Rect {
                    x0: panel.x0,
                    y0: panel.y0,
                    x1: panel.x1,
                    y1: panel.y1,
                });
            },
            |ctx| self.body.semantics_child(ctx),
        );
    }

    fn is_focusable(&self) -> bool {
        self.focus.is_some()
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.body);
    }
}

/// The barrier's colour: the theme's scrim, made translucent when opaque.
fn scrim_of(theme: &Theme) -> Color {
    let [r, g, b, a] = theme.scheme().scrim.components;
    Color::new([r, g, b, if a < 1.0 { a } else { SCRIM_ALPHA }])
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
    /// Set while another dialog is above this one's.
    covered: Rc<Cell<bool>>,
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
    covered: Rc<Cell<bool>>,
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
            covered: Rc::clone(&self.covered),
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
            if !self.requested && !self.covered.get() {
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

/// Test seams: empty the slot, and read the requests and the wake count.
#[cfg(test)]
pub(crate) mod test_support {
    #[cfg(feature = "test-support")]
    use frust::GetUntracked;

    use super::lock;

    /// Forget any request and host signal.
    pub(crate) fn reset() {
        let (sheet, request) = {
            let mut slot = lock();
            slot.wake = None;
            (slot.sheet.take(), slot.request.take())
        };
        // Unlocked, the sheet first: its sender cancels the alert over it.
        drop(sheet);
        drop(request);
    }

    /// The sheet generation waiting to be answered.
    pub(crate) fn pending_sheet() -> Option<u64> {
        lock().sheet.as_ref().map(|sheet| sheet.generation)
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

// The tests drive the drawn arms directly, so they run on macOS as well, where
// `show_alert` is AppKit's.
#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use super::test_support::{pending, pending_sheet, reset};
    use super::*;
    use crate::present::{
        Presentation, PresentationHandle, SheetContent, show_alert_on, show_sheet, show_sheet_on,
        test_support::serialize,
    };

    /// `show_alert` through the drawn arm on every host.
    pub(super) fn show_alert(spec: AlertSpec) -> Presentation<AlertOutcome> {
        show_alert_on::<Host>(spec)
    }

    /// `dismiss` through the drawn arms on every host.
    pub(super) fn dismiss(handle: &PresentationHandle) {
        crate::present::dismiss_any_on::<Host, SheetArm>(handle);
    }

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

    fn poll<T>(presentation: &mut Presentation<T>) -> Poll<Result<T, PresentError>> {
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

            dismiss(&handle);
            assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::Dismissed)));
            assert_eq!(pending(), None);
        });
    }

    #[test]
    fn a_second_alert_is_busy_and_a_dropped_one_gives_way_to_the_next() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let first = show_alert(spec());
            let mut second = show_alert(spec());
            assert_eq!(poll(&mut second), Poll::Ready(Err(PresentError::Busy)));
            drop(second);
            assert!(pending().is_some(), "a refused request touches nothing");

            // Dropping frees the slot and leaves the alert up, as natively.
            let first_generation = pending();
            drop(first);
            assert!(crate::present::live_since().is_none(), "the slot is free");
            assert_eq!(pending(), first_generation);

            let next = show_alert(spec());
            assert_eq!(
                pending(),
                next.handle().map(|handle| handle.generation),
                "the next alert takes its place"
            );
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

    fn sheet() -> SheetSpec {
        SheetSpec::new(SheetContent::new().with_title("Share draft").with_action(
            "copy",
            "Copy link",
            ActionRole::Default,
        ))
    }

    #[test]
    fn with_no_host_placed_a_sheet_stays_unsupported() {
        isolated(|| {
            for _ in 0..2 {
                let mut refused = show_sheet(sheet());
                assert_eq!(refused.sheet_handle(), None);
                assert_eq!(
                    poll(&mut refused),
                    Poll::Ready(Err(PresentError::Unsupported))
                );
                assert_eq!(pending_sheet(), None);
            }
            assert!(
                !first_claim(&NO_SHEET_HOST_WARNED),
                "the call claimed the warning"
            );
        });
    }

    #[test]
    fn a_second_sheet_is_busy_and_a_dropped_one_gives_way_to_the_next() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let first = show_sheet(sheet());
            let first_generation = first.handle().expect("accepted").generation;
            let mut second = show_sheet(sheet());
            assert_eq!(poll(&mut second), Poll::Ready(Err(PresentError::Busy)));
            assert_eq!(pending_sheet(), Some(first_generation));

            // Dropping frees the slot and leaves the sheet up, as on a phone.
            drop(first);
            assert!(crate::present::live_since().is_none());
            assert_eq!(pending_sheet(), Some(first_generation));

            let next = show_sheet(sheet());
            assert_eq!(
                pending_sheet(),
                next.handle().map(|handle| handle.generation),
                "the next sheet takes its place"
            );
        });
    }

    #[test]
    fn a_view_sheet_is_not_drawn() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let mut spec = SheetSpec::new(SheetContent::new().with_title("t"));
            spec.hosted_surface = Some(1);
            let mut refused = show_sheet_on::<SheetArm>(spec);
            assert_eq!(
                poll(&mut refused),
                Poll::Ready(Err(PresentError::Unsupported))
            );
            assert_eq!(pending_sheet(), None);
        });
    }

    #[test]
    fn select_detent_on_a_drawn_sheet_does_nothing_and_logs_once() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let mut presentation = show_sheet(sheet());
            let handle = presentation.sheet_handle().expect("accepted");
            handle.select_detent(Detent::Large);
            assert!(!first_claim(&DETENT_WARNED), "the call claimed the log");
            handle.select_detent(Detent::Medium);
            assert_eq!(poll(&mut presentation), Poll::Pending);
        });
    }

    #[test]
    fn a_cancelled_alert_resolves_cancelled() {
        isolated(|| {
            view_sheet::test_support::place_host();
            let mut alert = show_alert(spec());
            <Host as AlertHost>::cancel(alert.handle().expect("accepted").generation);
            assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::Cancelled)));
        });
    }

    #[test]
    fn sheet_focus_prefers_a_row_that_resolves_and_destroys_nothing() {
        use ActionRole::{Cancel, Default, Destructive};
        let sheet = |roles: &[ActionRole], events: &[usize]| {
            let content = roles
                .iter()
                .enumerate()
                .fold(SheetContent::new().with_title("t"), |content, (i, role)| {
                    content.with_action(i.to_string(), "row", *role)
                });
            events.iter().fold(SheetSpec::new(content), |spec, i| {
                spec.on_row_tap(i.to_string(), || {})
            })
        };
        assert_eq!(sheet_focus(&sheet(&[Cancel, Default], &[])), Some(1));
        assert_eq!(sheet_focus(&sheet(&[Destructive, Cancel], &[])), Some(1));
        assert_eq!(sheet_focus(&sheet(&[Destructive], &[])), Some(0));
        assert_eq!(sheet_focus(&sheet(&[Default, Cancel], &[0])), Some(1));
        assert_eq!(
            sheet_focus(&sheet(&[Destructive, Default], &[0, 1])),
            Some(1)
        );
        assert_eq!(sheet_focus(&sheet(&[Destructive], &[0])), Some(0));
        assert_eq!(sheet_focus(&sheet(&[], &[])), None);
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
    use frust::{FocusHandle, column, either, shortcuts, stack, text_input};

    use super::test_support::{pending, wakes};
    use super::tests::{dismiss, isolated, show_alert};
    use super::*;
    use crate::present::Presentation;
    use crate::present::view_sheet::native_sheet_host;

    const SIZE: Size = Size::new(600.0, 600.0);
    const FRAME: Duration = Duration::from_millis(16);

    #[derive(Default)]
    struct App {
        presses: u32,
        shortcut: u32,
        value: String,
        focus: FocusHandle,
        no_host: bool,
        drawn_off: bool,
    }

    /// Floats an interactive surface at `rect`, counting what reaches it: a
    /// popover of the page's, or a toast of a sibling's.
    struct Floater {
        rect: Rect,
        outside_tap: OutsideTap,
        hits: Rc<Cell<u32>>,
    }

    struct FloaterWidget {
        rect: Rect,
        outside_tap: OutsideTap,
        hits: Rc<Cell<u32>>,
        key: OverlayKey,
        pod: Rc<std::cell::RefCell<ChildPod>>,
    }

    /// Fills what it is given and draws nothing.
    struct Blank;

    impl Widget for Blank {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    impl View<App> for Floater {
        type Element = FloaterWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> FloaterWidget {
            FloaterWidget {
                rect: self.rect,
                outside_tap: self.outside_tap,
                hits: Rc::clone(&self.hits),
                key: OverlayKey::next(),
                pod: Rc::new(std::cell::RefCell::new(ChildPod::new(Box::new(Blank)))),
            }
        }
        fn rebuild(&self, _: &Self, _: &mut FloaterWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    impl Widget for FloaterWidget {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            self.pod
                .borrow_mut()
                .layout_child(ctx, &BoxConstraints::tight(self.rect.size()));
            bc.constrain(Size::ZERO)
        }
        fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            ctx.register_overlay(OverlayEntry {
                key: self.key,
                band: OverlayBand::Floating,
                input: OverlayInput::Interactive,
                outside_tap: self.outside_tap,
                keys: OverlayKeys::Pass,
                window_rect: self.rect,
                pod: Rc::clone(&self.pod),
                insets: ctx.window_insets(),
            });
        }
        fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            if let InputEvent::Overlay(overlay) = event
                && overlay.key == self.key
            {
                self.hits.set(self.hits.get() + 1);
            }
            EventResult::Ignored
        }
    }

    /// Pump a few frames: a focused field blinks, so the tree never settles.
    fn frames<V: View<App>>(tester: &mut Tester<App, V>) {
        for _ in 0..3 {
            tester.pump(FRAME);
        }
    }

    /// A tester whose page field holds focus.
    fn field_focused() -> Tester<App, impl View<App>> {
        let mut tester = tester();
        tester.state().focus.request();
        frames(&mut tester);
        assert_eq!(focused(&tester).as_deref(), Some("Name"));
        tester
    }

    // Item 1: input containment from the first frame.

    #[test]
    fn the_first_press_beside_the_host_is_the_dialogs() {
        isolated(|| {
            let mut tester = Tester::new(
                App::default(),
                |state: &mut App| {
                    column::<App>()
                        .flex(1, native_sheet_host(page(state)))
                        .child(Padding(
                            EdgeInsets::all(50.0),
                            button("Bar", |s: &mut App| s.presses += 100),
                        ))
                },
                SIZE,
            );
            tester.pump_and_settle();
            let bar = tester.bounds(&find::label(Role::Button, "Bar")).center();

            let mut alert = present(&mut tester, two());
            tester.tap(bar);
            assert_eq!(poll(&mut alert), answered("keep"), "a barrier press");
            assert_eq!(tester.state().presses, 0);
        });
    }

    #[test]
    fn a_sheet_row_painted_over_a_sibling_takes_the_first_press() {
        isolated(|| {
            let mut tester = Tester::new(
                App::default(),
                |state: &mut App| {
                    column::<App>()
                        .flex(1, native_sheet_host(page(state)))
                        .child(Padding(
                            EdgeInsets::all(80.0),
                            button("Bar", |s: &mut App| s.presses += 100),
                        ))
                },
                SIZE,
            );
            tester.pump_and_settle();
            let spec = SheetSpec::new(crate::present::SheetContent::new().with_action(
                "go",
                "Go",
                ActionRole::Default,
            ));
            let mut sheet = crate::present::show_sheet(spec);
            tester.pump_and_settle();
            tester.tap(find::label(Role::Button, "Go"));
            assert_eq!(
                Pin::new(&mut sheet).poll(&mut Context::from_waker(Waker::noop())),
                Poll::Ready(Ok(SheetOutcome::Action("go".into())))
            );
            assert_eq!(tester.state().presses, 0);
        });
    }

    #[test]
    fn a_page_popover_does_not_swallow_the_first_tap_on_the_alert() {
        isolated(|| {
            let hits = Rc::new(Cell::new(0));
            let counted = Rc::clone(&hits);
            let mut tester = Tester::new(
                App::default(),
                move |state: &mut App| {
                    native_sheet_host(column::<App>().child(page(state)).child(Floater {
                        rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                        outside_tap: OutsideTap::Notify { consume: true },
                        hits: Rc::clone(&counted),
                    }))
                },
                SIZE,
            );
            tester.pump_and_settle();
            let mut alert = present(&mut tester, two());
            tester.tap(find::label(Role::Button, "Delete"));
            assert_eq!(poll(&mut alert), answered("delete"));
            assert_eq!(hits.get(), 0);
        });
    }

    #[test]
    fn the_hover_on_the_page_ends_as_the_dialog_opens() {
        isolated(|| {
            let hovered = Rc::new(Cell::new(false));
            let probe = Rc::clone(&hovered);
            let mut tester = Tester::new(
                App::default(),
                move |_: &mut App| native_sheet_host(Probe(Rc::clone(&probe))),
                SIZE,
            );
            tester.hover(Point::new(20.0, 20.0));
            tester.pump(FRAME);
            assert!(hovered.get(), "hovered before the dialog");
            let _alert = present(&mut tester, two());
            assert!(!hovered.get(), "without another move");
        });
    }

    // Item 2: another owner's floated surface.

    #[test]
    fn a_press_on_a_siblings_floated_surface_leaves_the_dialog_pending() {
        isolated(|| {
            let hits = Rc::new(Cell::new(0));
            let counted = Rc::clone(&hits);
            let mut tester = Tester::new(
                App::default(),
                move |state: &mut App| {
                    stack::<App>()
                        .child(native_sheet_host(page(state)))
                        .child(Floater {
                            rect: Rect::new(0.0, 0.0, 50.0, 50.0),
                            outside_tap: OutsideTap::Ignore,
                            hits: Rc::clone(&counted),
                        })
                },
                SIZE,
            );
            tester.pump_and_settle();
            let mut alert = present(&mut tester, two());
            tester.tap(Point::new(10.0, 10.0));
            tester.scroll_at(
                Point::new(10.0, 10.0),
                frust::authoring::ScrollDelta::Pixels(0.0, 10.0),
            );
            assert!(hits.get() > 0, "the surface's owner got it");
            assert_eq!(poll(&mut alert), Poll::Pending);
        });
    }

    // Item 6: the opt-out.

    /// Both drawn arms refuse, as with no host, and claim their warnings.
    fn assert_both_refused() {
        let mut alert = show_alert(two());
        assert_eq!(alert.handle(), None);
        assert_eq!(
            poll(&mut alert),
            Poll::Ready(Err(PresentError::Unsupported))
        );
        let spec = SheetSpec::new(crate::present::SheetContent::new().with_title("t"));
        let mut sheet = crate::present::show_sheet(spec);
        assert_eq!(sheet.sheet_handle(), None);
        assert_eq!(
            Pin::new(&mut sheet).poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(Err(PresentError::Unsupported))
        );
        assert_eq!(pending(), None);
        assert!(!first_claim(&NO_HOST_WARNED), "the alert's warning");
        assert!(!first_claim(&NO_SHEET_HOST_WARNED), "the sheet's warning");
    }

    #[test]
    fn a_host_built_with_drawn_presentations_off_refuses_both() {
        isolated(|| {
            let mut tester = Tester::new(
                App::default(),
                |state: &mut App| native_sheet_host(page(state)).drawn_presentations(false),
                SIZE,
            );
            tester.pump_and_settle();
            assert_both_refused();
        });
    }

    #[test]
    fn a_rebuilt_value_applies_to_the_next_request() {
        isolated(|| {
            let mut tester = tester();
            tester.state_mut().drawn_off = true;
            tester.pump_and_settle();
            assert_both_refused();

            tester.state_mut().drawn_off = false;
            tester.pump_and_settle();
            let mut alert = present(&mut tester, two());

            tester.state_mut().drawn_off = true;
            tester.pump_and_settle();
            assert!(shown(&tester), "a dialog already up stays");
            tester.tap(find::label(Role::Button, "Delete"));
            assert_eq!(poll(&mut alert), answered("delete"));
            assert_both_refused();
        });
    }

    // Item 3: focus returns across a same-frame hand-over.

    #[test]
    fn focus_returns_after_an_alert_follows_an_alert_in_the_same_turn() {
        isolated(|| {
            let mut tester = field_focused();
            let first = show_alert(two());
            frames(&mut tester);
            dismiss(&first.handle().expect("accepted"));
            let second = show_alert(two());
            frames(&mut tester);
            assert_eq!(focused(&tester).as_deref(), Some("Keep"));
            dismiss(&second.handle().expect("accepted"));
            frames(&mut tester);
            assert!(!shown(&tester));
            assert_eq!(focused(&tester).as_deref(), Some("Name"));
        });
    }

    #[test]
    fn focus_returns_after_an_alert_follows_a_sheet_in_the_same_turn() {
        isolated(|| {
            let mut tester = field_focused();
            let spec = SheetSpec::new(crate::present::SheetContent::new().with_action(
                "go",
                "Go",
                ActionRole::Default,
            ));
            let sheet = crate::present::show_sheet(spec);
            frames(&mut tester);
            assert_eq!(focused(&tester).as_deref(), Some("Go"));
            dismiss(&sheet.handle().expect("accepted"));
            let alert = show_alert(two());
            frames(&mut tester);
            assert_eq!(focused(&tester).as_deref(), Some("Keep"));
            dismiss(&alert.handle().expect("accepted"));
            frames(&mut tester);
            assert!(!shown(&tester));
            assert_eq!(focused(&tester).as_deref(), Some("Name"));
        });
    }

    #[test]
    fn focus_returns_after_a_sheet_replaces_a_dropped_one() {
        isolated(|| {
            let mut tester = field_focused();
            let spec = || {
                SheetSpec::new(crate::present::SheetContent::new().with_action(
                    "go",
                    "Go",
                    ActionRole::Default,
                ))
            };
            drop(crate::present::show_sheet(spec()));
            frames(&mut tester);
            let next = crate::present::show_sheet(spec());
            frames(&mut tester);
            dismiss(&next.handle().expect("accepted"));
            frames(&mut tester);
            assert_eq!(focused(&tester).as_deref(), Some("Name"));
        });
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
            || native_sheet_host(page(state)).drawn_presentations(!state.drawn_off),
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
            // Twice: a press that resolves nothing changes nothing.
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
    fn an_enter_held_since_before_the_dialog_and_still_repeating_does_not_answer() {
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
    fn a_held_enter_released_after_one_repeat_with_nothing_focused_answers() {
        isolated(|| {
            let mut tester = nested_tester();
            tester.key_down("Enter");
            let mut alert = show_alert(only_ok());
            tester.pump(FRAME);
            tester.key_repeat("Enter");
            tester.key_up("Enter");
            // The remaining gap: with nothing focused the one repeat arrives as
            // `InputEvent::Shortcut`, which does not say that it is a repeat,
            // so the dialog cannot tell it from a fresh press. Closing it takes
            // a repeat flag on the shortcut delivery in frust-core.
            assert_eq!(poll(&mut alert), answered("ok"));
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
    fn a_dropped_alert_stays_until_the_user_answers_it() {
        isolated(|| {
            let mut tester = tester();
            drop(present(&mut tester, two()));
            tester.pump_and_settle();
            assert!(shown(&tester), "up like a native alert");
            tester.tap(find::label(Role::Button, "Delete"));
            tester.pump_and_settle();
            assert!(!shown(&tester));
            assert_eq!(pending(), None);

            drop(present(&mut tester, two()));
            let next = AlertSpec::new("Next", "m").with_action("ok", "OK", ActionRole::Default);
            let mut next = present(&mut tester, next);
            assert!(tester.find(&find::label(Role::Button, "Delete")).is_empty());
            tester.tap(find::label(Role::Button, "OK"));
            assert_eq!(poll(&mut next), answered("ok"));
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

    /// The drawn sheet, alone and under an alert.
    mod sheet {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU32, Ordering};

        use frust::authoring::ScrollDelta;

        use super::super::test_support::pending_sheet;
        use super::*;
        use crate::present::{SheetContent, SheetHandle, show_sheet};
        use frust_core::accesskit::ActionData;

        /// A 40 by 60 grey PNG.
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x3c, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x9b, 0xdb, 0x6f, 0xb7, 0x00, 0x00, 0x00, 0x33, 0x49, 0x44, 0x41, 0x54, 0x78,
            0xda, 0xed, 0xcd, 0x01, 0x09, 0x00, 0x00, 0x0c, 0x03, 0xa0, 0x45, 0x5f, 0xf4, 0xc5,
            0x38, 0x07, 0x2d, 0x60, 0x7a, 0x24, 0x62, 0xb1, 0x58, 0x2c, 0x16, 0x8b, 0xc5, 0x62,
            0xb1, 0x58, 0x2c, 0x16, 0x8b, 0xc5, 0x62, 0xb1, 0x58, 0x2c, 0x16, 0x8b, 0xc5, 0x62,
            0xb1, 0xf8, 0x53, 0x3c, 0xac, 0x0a, 0x10, 0xd3, 0xa9, 0x81, 0x7c, 0xd2, 0x00, 0x00,
            0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];

        type Taps = Arc<AtomicU32>;

        /// A title, a message, an event row and two rows that resolve.
        fn three_rows(taps: &Taps) -> SheetSpec {
            let taps = Arc::clone(taps);
            SheetSpec::new(
                SheetContent::new()
                    .with_title("Share draft")
                    .with_message("Pick where it goes.")
                    .with_action("rename", "Rename", ActionRole::Default)
                    .with_action("copy", "Copy link", ActionRole::Default)
                    .with_action("delete", "Delete", ActionRole::Destructive),
            )
            .on_row_tap("rename", move || {
                taps.fetch_add(1, Ordering::SeqCst);
            })
        }

        fn plain() -> SheetSpec {
            three_rows(&Taps::default())
        }

        fn poll_sheet(
            presentation: &mut Presentation<SheetOutcome>,
        ) -> Poll<Result<SheetOutcome, PresentError>> {
            Pin::new(presentation).poll(&mut Context::from_waker(Waker::noop()))
        }

        fn action(id: &str) -> Poll<Result<SheetOutcome, PresentError>> {
            Poll::Ready(Ok(SheetOutcome::Action(id.into())))
        }

        fn dismissed(reason: DismissReason) -> Poll<Result<SheetOutcome, PresentError>> {
            Poll::Ready(Ok(SheetOutcome::Dismissed(reason)))
        }

        fn sheet_up<V: View<App>>(tester: &Tester<App, V>) -> bool {
            !tester.find(&find::role(Role::Dialog)).is_empty()
        }

        fn open<V: View<App>>(
            tester: &mut Tester<App, V>,
            spec: SheetSpec,
        ) -> Presentation<SheetOutcome> {
            let sheet = show_sheet(spec);
            assert!(
                sheet.sheet_handle().is_some(),
                "accepted under a placed host"
            );
            tester.pump_and_settle();
            sheet
        }

        fn handle(sheet: &Presentation<SheetOutcome>) -> SheetHandle {
            sheet.sheet_handle().expect("accepted")
        }

        fn button_named(label: &str) -> frust::testing::Finder {
            find::label(Role::Button, label)
        }

        /// A point on the barrier above every sheet these tests open.
        const BARRIER: Point = Point::new(5.0, 5.0);

        #[test]
        fn a_sheet_opens_an_event_row_stays_and_a_row_resolves() {
            isolated(|| {
                let mut tester = tester();
                let woken = wakes().expect("the host subscribed at its build");
                let taps = Taps::default();
                let mut sheet = show_sheet(three_rows(&taps));
                assert_eq!(wakes(), Some(woken + 1), "the request wakes the host");
                tester.pump_and_settle();

                let update = tester.semantics();
                let (_, dialog) = update
                    .nodes
                    .iter()
                    .find(|(_, node)| node.role() == Role::Dialog)
                    .expect("the dialog node");
                assert!(dialog.is_modal());
                assert_eq!(dialog.label(), Some("Share draft"));
                assert!(tester.find(&button_named("Page")).is_empty());
                let first = tester.bounds(&button_named("Rename"));
                let last = tester.bounds(&button_named("Delete"));
                assert!(first.y1 <= last.y0, "spec order: {first:?} {last:?}");
                assert!(
                    SIZE.height - last.y1 <= PADDING + 1.0,
                    "on the bottom edge: {last:?}"
                );
                assert!((first.width() - (SIZE.width - 2.0 * PADDING)).abs() < 1.0);

                tester.tap(button_named("Rename"));
                tester.pump_and_settle();
                assert_eq!(taps.load(Ordering::SeqCst), 1);
                assert_eq!(poll_sheet(&mut sheet), Poll::Pending);
                assert!(sheet_up(&tester), "an event row leaves the sheet up");

                tester.tap(button_named("Copy link"));
                assert_eq!(poll_sheet(&mut sheet), action("copy"));
                assert_eq!(wakes(), Some(woken + 2), "the resolution wakes it too");
                tester.pump_and_settle();
                assert!(!sheet_up(&tester));
                tester.get_semantics(&button_named("Page"));
            });
        }

        #[test]
        fn escape_and_the_barrier_close_a_dismissible_sheet_as_the_user() {
            isolated(|| {
                let mut tester = tester();
                let mut sheet = open(&mut tester, plain());
                tester.key("Escape");
                assert_eq!(poll_sheet(&mut sheet), dismissed(DismissReason::User));
                tester.pump_and_settle();

                let mut sheet = open(&mut tester, plain());
                tester.tap(BARRIER);
                assert_eq!(poll_sheet(&mut sheet), dismissed(DismissReason::User));
                tester.pump_and_settle();
                assert!(!sheet_up(&tester));
                assert_eq!(tester.state().presses, 0);
            });
        }

        #[test]
        fn a_sheet_that_is_not_dismissible_ignores_escape_and_the_barrier() {
            isolated(|| {
                let mut tester = tester();
                let page = tester.bounds(&button_named("Page")).center();
                let mut sheet = open(&mut tester, plain().with_dismissible(false));
                assert!(tester.key("Escape").handled, "consumed all the same");
                // Twice: a press that resolves nothing changes nothing.
                for _ in 0..2 {
                    tester.tap(page);
                    tester.pump_and_settle();
                }
                tester.key("Escape");
                tester.pump_and_settle();
                assert_eq!(poll_sheet(&mut sheet), Poll::Pending);
                assert!(sheet_up(&tester));
                assert_eq!(tester.state().presses, 0);
            });
        }

        #[test]
        fn dismiss_is_programmatic_and_a_dropped_sheet_stays_until_the_user_closes_it() {
            isolated(|| {
                let mut tester = tester();
                let mut sheet = open(&mut tester, plain());
                handle(&sheet).dismiss();
                assert_eq!(
                    poll_sheet(&mut sheet),
                    dismissed(DismissReason::Programmatic)
                );
                tester.pump_and_settle();
                assert!(!sheet_up(&tester));

                let sheet = open(&mut tester, plain());
                drop(sheet);
                tester.pump_and_settle();
                assert!(sheet_up(&tester));
                tester.key("Escape");
                tester.pump_and_settle();
                assert!(!sheet_up(&tester));
                assert_eq!(pending_sheet(), None);

                drop(open(&mut tester, plain()));
                let next = SheetSpec::new(SheetContent::new().with_title("Next"));
                let _next = open(&mut tester, next);
                assert!(tester.find(&button_named("Rename")).is_empty());
                assert!(sheet_up(&tester));
            });
        }

        #[test]
        fn a_host_removed_or_a_tree_dropped_resolves_the_sheet_host_lost() {
            isolated(|| {
                let mut tree = tester();
                let mut sheet = open(&mut tree, plain());
                tree.state_mut().no_host = true;
                tree.pump_and_settle();
                assert_eq!(
                    poll_sheet(&mut sheet),
                    Poll::Ready(Ok(SheetOutcome::HostLost))
                );
                assert!(!sheet_up(&tree));
                assert_eq!(pending_sheet(), None);
                drop(tree);

                let mut tree = tester();
                let mut sheet = open(&mut tree, plain());
                drop(tree);
                assert_eq!(
                    poll_sheet(&mut sheet),
                    Poll::Ready(Ok(SheetOutcome::HostLost))
                );
            });
        }

        #[test]
        fn a_sheet_taller_than_the_window_clamps_and_scrolls() {
            isolated(|| {
                let size = Size::new(300.0, 300.0);
                let mut tester = Tester::new(App::default(), app, size);
                tester.pump_and_settle();
                let spec = SheetSpec::new(
                    SheetContent::new()
                        .with_title("Terms")
                        .with_message("a long line of text. ".repeat(40))
                        .with_action("a", "First", ActionRole::Default)
                        .with_action("b", "Second", ActionRole::Default)
                        .with_action("c", "Third", ActionRole::Cancel),
                );
                let mut sheet = open(&mut tester, spec);
                let last = tester.bounds(&button_named("Third"));
                assert!(last.y0 >= size.height, "below the fold: {last:?}");
                let top = size.height * (1.0 - SHEET_MAX_HEIGHT);
                tester.tap(Point::new(5.0, top - 2.0));
                assert_eq!(
                    poll_sheet(&mut sheet),
                    dismissed(DismissReason::User),
                    "above the clamped panel is barrier"
                );
                tester.pump_and_settle();

                let spec = SheetSpec::new(
                    SheetContent::new()
                        .with_message("a long line of text. ".repeat(40))
                        .with_action("c", "Third", ActionRole::Cancel),
                );
                let mut sheet = open(&mut tester, spec);
                let middle = Point::new(size.width / 2.0, size.height / 2.0);
                tester.scroll_at(middle, ScrollDelta::Pixels(0.0, 5000.0));
                tester.pump_and_settle();
                let last = tester.bounds(&button_named("Third"));
                assert!(last.y1 <= size.height, "scrolled into view: {last:?}");
                tester.tap(button_named("Third"));
                assert_eq!(poll_sheet(&mut sheet), action("c"));
            });
        }

        #[test]
        fn an_image_takes_a_row_and_one_that_does_not_decode_is_omitted() {
            isolated(|| {
                let mut tester = tester();
                let content = || {
                    SheetContent::new()
                        .with_title("t")
                        .with_action("ok", "OK", ActionRole::Default)
                };
                let panel_top = |tester: &Tester<_, _>| tester.bounds(&find::role(Role::Dialog)).y0;
                let sheet = open(&mut tester, SheetSpec::new(content()));
                let without = panel_top(&tester);
                handle(&sheet).dismiss();
                tester.pump_and_settle();

                let sheet = open(
                    &mut tester,
                    SheetSpec::new(content().with_image(PNG.to_vec())),
                );
                let with = panel_top(&tester);
                assert!(
                    (without - with - (60.0 + GAP)).abs() < 1.0,
                    "{without} {with}"
                );
                handle(&sheet).dismiss();
                tester.pump_and_settle();

                let _sheet = open(
                    &mut tester,
                    SheetSpec::new(content().with_image(vec![1, 2, 3])),
                );
                assert!((panel_top(&tester) - without).abs() < 1.0);
            });
        }

        #[test]
        fn focus_starts_on_a_resolving_row_and_tab_stays_in_the_sheet() {
            isolated(|| {
                let mut tester = tester();
                let mut sheet = open(&mut tester, plain());
                assert_eq!(focused(&tester).as_deref(), Some("Copy link"));
                for label in ["Delete", "Rename", "Copy link"] {
                    tester.key("Tab");
                    tester.pump_and_settle();
                    assert_eq!(focused(&tester).as_deref(), Some(label));
                }
                tester.key("Enter");
                assert_eq!(poll_sheet(&mut sheet), action("copy"));
            });
        }

        #[test]
        fn a_held_enter_does_not_answer_the_sheet() {
            isolated(|| {
                let mut tester = tester();
                tester.key_down("Enter");
                let mut sheet = open(&mut tester, plain());
                tester.key_repeat("Enter");
                assert_eq!(poll_sheet(&mut sheet), Poll::Pending);
                tester.key_up("Enter");
                tester.key("Enter");
                assert_eq!(poll_sheet(&mut sheet), action("copy"));
            });
        }

        #[test]
        fn page_focus_rests_under_a_sheet_with_no_rows_and_returns() {
            isolated(|| {
                let mut tester = tester();
                let frames = |tester: &mut Tester<_, _>| {
                    for _ in 0..3 {
                        tester.pump(FRAME);
                    }
                };
                tester.state().focus.request();
                frames(&mut tester);
                assert_eq!(focused(&tester).as_deref(), Some("Name"));

                let spec = SheetSpec::new(SheetContent::new().with_message("Saved."));
                let _sheet = show_sheet(spec);
                frames(&mut tester);
                assert!(sheet_up(&tester));
                assert_ne!(focused(&tester).as_deref(), Some("Name"));
                tester.key("F2");
                assert_eq!(tester.state().shortcut, 0, "masked by the sheet");
                tester.key("x");
                assert_eq!(tester.state().value, "");
                tester.key("Escape");
                frames(&mut tester);
                assert!(!sheet_up(&tester));
                assert_eq!(focused(&tester).as_deref(), Some("Name"));
            });
        }

        /// The sheet, then an alert over it once the sheet is on screen.
        fn stacked<V: View<App>>(
            tester: &mut Tester<App, V>,
            taps: &Taps,
        ) -> (Presentation<SheetOutcome>, Presentation<AlertOutcome>) {
            let sheet = open(tester, three_rows(taps));
            let alert = present(tester, two());
            (sheet, alert)
        }

        #[test]
        fn an_alert_over_a_sheet_is_above_it_and_the_sheet_is_inert() {
            isolated(|| {
                let mut tester = tester();
                let taps = Taps::default();
                // Before the sheet covers the window, and after it does.
                for hover_first in [false, true] {
                    let mut sheet = open(&mut tester, three_rows(&taps));
                    let row = tester.bounds(&button_named("Rename")).center();
                    let last = tester.bounds(&button_named("Delete")).center();
                    if hover_first {
                        tester.hover(BARRIER);
                        tester.pump_and_settle();
                    }
                    let mut alert = present(&mut tester, two());
                    assert!(shown(&tester));
                    assert!(!sheet_up(&tester), "only the alert is published");
                    assert_eq!(focused(&tester).as_deref(), Some("Keep"));

                    for label in ["Delete", "Keep"] {
                        tester.key("Tab");
                        tester.pump_and_settle();
                        assert_eq!(focused(&tester).as_deref(), Some(label), "contained");
                    }
                    // The bottom row lies under the barrier: its press is Escape.
                    tester.tap(last);
                    assert_eq!(poll(&mut alert), answered("keep"));
                    assert_eq!(poll_sheet(&mut sheet), Poll::Pending);
                    tester.pump_and_settle();
                    assert!(!shown(&tester));
                    assert!(sheet_up(&tester));
                    assert_eq!(focused(&tester).as_deref(), Some("Copy link"));

                    let before = taps.load(Ordering::SeqCst);
                    tester.tap(row);
                    assert_eq!(taps.load(Ordering::SeqCst), before + 1, "interactive again");
                    tester.tap(button_named("Delete"));
                    assert_eq!(poll_sheet(&mut sheet), action("delete"));
                    tester.pump_and_settle();
                }
            });
        }

        #[test]
        fn escape_and_the_alerts_buttons_answer_the_alert_alone() {
            isolated(|| {
                let mut tester = tester();
                let (mut sheet, mut alert) = stacked(&mut tester, &Taps::default());
                tester.key("Escape");
                assert_eq!(poll(&mut alert), answered("keep"));
                assert_eq!(poll_sheet(&mut sheet), Poll::Pending);
                tester.pump_and_settle();

                let mut alert = present(&mut tester, two());
                tester.tap(button_named("Delete"));
                assert_eq!(poll(&mut alert), answered("delete"));
                assert_eq!(poll_sheet(&mut sheet), Poll::Pending);
                tester.pump_and_settle();
                assert!(sheet_up(&tester));
            });
        }

        #[test]
        fn a_row_asks_for_confirmation_with_an_alert_above_its_sheet() {
            isolated(|| {
                let mut tester = tester();
                let asked = Arc::new(std::sync::Mutex::new(None));
                let slot = Arc::clone(&asked);
                let spec = plain().on_row_tap("delete", move || {
                    *slot.lock().expect("unpoisoned") = Some(show_alert(two()));
                });
                let mut sheet = open(&mut tester, spec);
                tester.tap(button_named("Delete"));
                tester.pump_and_settle();
                assert!(shown(&tester));
                let mut alert = asked.lock().expect("unpoisoned").take().expect("asked");
                tester.tap(button_named("Delete"));
                assert_eq!(poll(&mut alert), answered("delete"));
                assert_eq!(poll_sheet(&mut sheet), Poll::Pending);
            });
        }

        #[test]
        fn an_alert_requested_with_its_sheet_takes_focus_and_hands_it_on() {
            isolated(|| {
                let mut tester = tester();
                let _sheet = show_sheet(plain());
                let mut alert = present(&mut tester, two());
                assert_eq!(focused(&tester).as_deref(), Some("Keep"));
                tester.key("Escape");
                assert_eq!(poll(&mut alert), answered("keep"));
                tester.pump_and_settle();
                assert!(sheet_up(&tester));
                assert_eq!(focused(&tester).as_deref(), Some("Copy link"));
            });
        }

        #[test]
        fn a_sheet_ending_under_an_alert_cancels_it() {
            isolated(|| {
                let mut tree = tester();
                let (mut sheet, mut alert) = stacked(&mut tree, &Taps::default());
                handle(&sheet).dismiss();
                assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::Cancelled)));
                assert_eq!(
                    poll_sheet(&mut sheet),
                    dismissed(DismissReason::Programmatic)
                );
                tree.pump_and_settle();
                assert!(!shown(&tree) && !sheet_up(&tree));
                tree.get_semantics(&button_named("Page"));

                let (mut sheet, mut alert) = stacked(&mut tree, &Taps::default());
                tree.state_mut().no_host = true;
                tree.pump_and_settle();
                assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::Cancelled)));
                assert_eq!(
                    poll_sheet(&mut sheet),
                    Poll::Ready(Ok(SheetOutcome::HostLost))
                );
                assert_eq!(pending(), None);
                drop(tree);

                let mut tree = tester();
                let (mut sheet, mut alert) = stacked(&mut tree, &Taps::default());
                drop(tree);
                assert_eq!(poll(&mut alert), Poll::Ready(Ok(AlertOutcome::Cancelled)));
                assert_eq!(
                    poll_sheet(&mut sheet),
                    Poll::Ready(Ok(SheetOutcome::HostLost))
                );
            });
        }

        #[test]
        fn page_focus_returns_when_a_sheet_and_its_alert_close_together() {
            isolated(|| {
                let mut tester = tester();
                let frames = |tester: &mut Tester<_, _>| {
                    for _ in 0..3 {
                        tester.pump(FRAME);
                    }
                };
                tester.state().focus.request();
                frames(&mut tester);

                let sheet = show_sheet(plain());
                frames(&mut tester);
                let _alert = show_alert(two());
                frames(&mut tester);
                handle(&sheet).dismiss();
                frames(&mut tester);
                assert!(!shown(&tester) && !sheet_up(&tester));
                assert_eq!(focused(&tester).as_deref(), Some("Name"));
            });
        }

        #[test]
        fn a_press_the_sheet_held_is_cancelled_as_the_alert_opens() {
            isolated(|| {
                let mut tester = tester();
                let taps = Taps::default();
                let _sheet = open(&mut tester, three_rows(&taps));
                let row = tester.bounds(&button_named("Rename")).center();
                let held = tester.press(row);
                let _alert = present(&mut tester, two());
                tester.up(held);
                tester.pump_and_settle();
                assert_eq!(taps.load(Ordering::SeqCst), 0);
            });
        }

        // Item 4: what dropping the future leaves on screen.

        #[test]
        fn a_dropped_sheet_nothing_can_resolve_is_removed() {
            isolated(|| {
                let mut tester = tester();
                let events_only = || {
                    SheetSpec::new(SheetContent::new().with_title("t").with_action(
                        "ping",
                        "Ping",
                        ActionRole::Default,
                    ))
                    .on_row_tap("ping", || {})
                };
                let no_rows = SheetSpec::new(SheetContent::new().with_title("t"));
                for spec in [events_only(), no_rows] {
                    let sheet = open(&mut tester, spec.with_dismissible(false));
                    drop(sheet);
                    tester.pump_and_settle();
                    assert!(!sheet_up(&tester));
                    assert_eq!(pending_sheet(), None);
                    tester.get_semantics(&button_named("Page"));
                }

                // The user can close a dismissible one, and a row that
                // resolves closes the other: both stay.
                for spec in [events_only(), plain().with_dismissible(false)] {
                    let sheet = open(&mut tester, spec);
                    let generation = pending_sheet();
                    drop(sheet);
                    tester.pump_and_settle();
                    assert!(sheet_up(&tester));
                    assert_eq!(pending_sheet(), generation);
                }
            });
        }

        #[test]
        fn a_sheet_takes_down_a_dropped_alert() {
            isolated(|| {
                let mut tester = tester();
                drop(present(&mut tester, two()));
                let _sheet = open(&mut tester, plain());
                assert!(!shown(&tester), "as the native sheet arms do");
                assert!(sheet_up(&tester));
                assert_eq!(pending(), None);
            });
        }

        #[test]
        fn a_dropped_alert_goes_with_the_sheet_it_is_over() {
            isolated(|| {
                let mut tester = tester();
                let sheet = open(&mut tester, plain());
                drop(present(&mut tester, two()));
                tester.pump_and_settle();
                assert!(shown(&tester));
                handle(&sheet).dismiss();
                tester.pump_and_settle();
                assert!(!shown(&tester) && !sheet_up(&tester));
                assert_eq!(pending(), None);
            });
        }

        // Item 5: the image.

        /// A PNG of `width` by `height` black pixels, stored uncompressed.
        fn png(width: u32, height: u32) -> Vec<u8> {
            fn crc(bytes: &[u8]) -> u32 {
                !bytes.iter().fold(!0_u32, |crc, byte| {
                    (0..8).fold(crc ^ u32::from(*byte), |c, _| {
                        (c >> 1) ^ (0xedb8_8320 & 0_u32.wrapping_sub(c & 1))
                    })
                })
            }
            fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
                out.extend((data.len() as u32).to_be_bytes());
                let mut body = kind.to_vec();
                body.extend(data);
                out.extend(&body);
                out.extend(crc(&body).to_be_bytes());
            }
            // One filter byte, then 8-bit grey, per line.
            let raw = vec![0_u8; ((width + 1) * height) as usize];
            let mut zlib = vec![0x78, 0x01];
            let mut blocks = raw.chunks(0xffff).peekable();
            while let Some(block) = blocks.next() {
                zlib.push(u8::from(blocks.peek().is_none()));
                let length = block.len() as u16;
                zlib.extend(length.to_le_bytes());
                zlib.extend((!length).to_le_bytes());
                zlib.extend(block);
            }
            let (a, b) = raw.iter().fold((1_u32, 0_u32), |(a, b), byte| {
                let a = (a + u32::from(*byte)) % 65521;
                (a, (b + a) % 65521)
            });
            zlib.extend(((b << 16) | a).to_be_bytes());
            let mut header = Vec::new();
            header.extend(width.to_be_bytes());
            header.extend(height.to_be_bytes());
            header.extend([8, 0, 0, 0, 0]);
            let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
            chunk(&mut out, b"IHDR", &header);
            chunk(&mut out, b"IDAT", &zlib);
            chunk(&mut out, b"IEND", &[]);
            out
        }

        #[test]
        fn an_image_wider_than_the_panel_is_scaled_down_keeping_its_shape() {
            isolated(|| {
                let mut tester = tester();
                let content = || SheetContent::new().with_title("t");
                let panel_top = |tester: &Tester<_, _>| tester.bounds(&find::role(Role::Dialog)).y0;
                let sheet = open(&mut tester, SheetSpec::new(content()));
                let without = panel_top(&tester);
                handle(&sheet).dismiss();
                tester.pump_and_settle();

                let bytes = png(2400, 600);
                assert!(ImageSource::decode(&bytes).is_ok());
                let _sheet = open(&mut tester, SheetSpec::new(content().with_image(bytes)));
                let height = (SIZE.width - 2.0 * PADDING) / 4.0;
                let grown = without - panel_top(&tester);
                assert!((grown - (height + GAP)).abs() < 1.0, "{grown} {height}");
            });
        }

        // The accessibility dismiss of a sheet with no rows.

        #[test]
        fn a_dismissible_sheet_with_no_rows_can_be_dismissed_by_accessibility() {
            isolated(|| {
                let mut tester = tester();
                let bare = || SheetSpec::new(SheetContent::new().with_message("Saved."));
                let offers = |tester: &Tester<_, _>| {
                    tester
                        .semantics()
                        .nodes
                        .iter()
                        .find(|(_, node)| node.role() == Role::Dialog)
                        .expect("the dialog node")
                        .1
                        .supports_action(Action::CustomAction)
                };
                for spec in [bare().with_dismissible(false), plain()] {
                    let sheet = open(&mut tester, spec);
                    assert!(!offers(&tester));
                    handle(&sheet).dismiss();
                    tester.pump_and_settle();
                }

                let mut sheet = open(&mut tester, bare());
                assert!(offers(&tester));
                tester.perform_action_with(
                    find::role(Role::Dialog),
                    Action::CustomAction,
                    ActionData::CustomAction(DISMISS_ACTION),
                );
                assert_eq!(poll_sheet(&mut sheet), dismissed(DismissReason::User));
            });
        }

        // A long alert title.

        #[test]
        fn a_long_title_in_a_small_window_scrolls_above_the_actions() {
            isolated(|| {
                let mut tester = Tester::new(App::default(), app, Size::new(240.0, 260.0));
                tester.pump_and_settle();
                let title = "a very long title ".repeat(20);
                let spec =
                    AlertSpec::new(title.clone(), "m").with_action("ok", "OK", ActionRole::Default);
                let mut alert = present(&mut tester, spec);
                let button = tester.bounds(&button_named("OK"));
                let body = tester.bounds(&find::role(Role::ScrollView));
                assert!(body.y1 <= button.y0, "{body:?} {button:?}");
                // The title's own text node; the dialog node is named by it too.
                let title_top = |tester: &Tester<_, _>| {
                    let update = tester.semantics();
                    let (_, node) = update
                        .nodes
                        .iter()
                        .find(|(_, node)| {
                            node.role() == Role::Label && node.value() == Some(title.as_str())
                        })
                        .expect("the title's node");
                    node.bounds().expect("bounds").y0
                };
                let before = title_top(&tester);
                tester.scroll_at(body.center(), ScrollDelta::Pixels(0.0, 5000.0));
                tester.pump_and_settle();
                let after = title_top(&tester);
                assert!(after < before, "the title scrolls: {before} {after}");
                tester.tap(button_named("OK"));
                assert_eq!(poll(&mut alert), answered("ok"));
            });
        }
    }
}
