//! Native presentations: platform-owned modal UI (an alert, and on iOS/iPadOS
//! and Android a sheet) requested imperatively from Rust and resolved to
//! exactly one terminal outcome.
//!
//! # Why not a platform-view slot
//!
//! A control is a `platform_view` slot the differ owns: it disposes a slot
//! that goes missing from the ingest stream and knows nothing about modal
//! stacking. A modal belongs to the host instead — the resumed Android
//! `Activity`, the topmost iOS view controller, the macOS key window — so a
//! presentation is a **request** ([`show_alert`], [`show_sheet`]) answered by
//! a [`Presentation`] future, never a node in the tree.
//!
//! # The contract
//!
//! - **At most one sheet and one alert above it, process-wide.** There are
//!   two slots: one sheet, and one alert. An alert may be requested while a
//!   sheet is live and is presented **above** it (iOS: from the sheet's
//!   view controller; Android: an alert dialog over the bottom sheet dialog)
//!   — the confirmation a sheet's row opens ([`SheetSpec::on_row_tap`]).
//!   Everything else is refused [`PresentError::Busy`] immediately — no
//!   queueing, no replacing: a second alert, a second sheet, and a sheet
//!   while an alert is live.
//! - **The sheet takes its alert with it.** When a sheet ends — by the user,
//!   by the app, or by its host going away — while the alert presented over
//!   it is still live, that alert is taken down first and resolves
//!   [`AlertOutcome::Cancelled`], then the sheet resolves its own outcome.
//! - **Exactly one terminal outcome.** Each accepted request is stamped with
//!   a fresh, never-zero **generation**, and resolves through a one-shot
//!   channel whose sending half is consumed by its first use: an action, a
//!   cancellation, a programmatic [`dismiss`], or the host going away
//!   ([`AlertOutcome::HostLost`], [`SheetOutcome::HostLost`]). A platform
//!   callback arriving for any other generation finds no live entry and is
//!   dropped. A sheet's detent changes are **not** outcomes: they stream
//!   through [`SheetSpec::on_detent`] while the sheet stays live, and so do
//!   taps on the rows [`SheetSpec::on_row_tap`] names.
//! - **A slot frees itself.** It is released when the outcome is sent
//!   (before the caller is woken, so the caller's continuation may present
//!   again), when an arm drops its sender without sending (resolving
//!   [`PresentError::Platform`]), or when the caller drops the
//!   [`Presentation`]. Dropping the future frees only this module's
//!   bookkeeping: the platform UI stays up until the user answers it, and
//!   that answer is discarded, drawn alerts and sheets included. Two sheets
//!   Frust draws or fills are the exceptions: dropping the future of a sheet
//!   whose body is a frust view also dismisses the sheet and unmounts the body
//!   (`view_sheet`'s module doc), and dropping the future of a drawn sheet
//!   that nothing else could close removes it (`drawn`).
//! - **Awaitable anywhere.** [`Presentation`] is a plain [`Future`] with no
//!   executor dependency: resolution is driven by the platform's main thread,
//!   so it can be polled from `frust::spawn_local` or any other executor.
//!   Nothing ever blocks waiting for a modal result.
//!
//! # Platform arms
//!
//! `AlertHost` is the alert seam, selected by `cfg` per OS:
//!
//! - **iOS/iPadOS** — `apple_alert`: a `UIAlertController` (alert or action
//!   sheet, an iPad action sheet anchored as a popover) built over
//!   `apple_host`'s shared helpers.
//! - **macOS** — `appkit_alert`: an `NSAlert` presented as a window sheet
//!   (`beginSheetModalForWindow:completionHandler:`) on the key/main window,
//!   also built over `apple_host`'s shared helpers. macOS has no action-sheet
//!   idiom, so [`AlertStyle::ActionSheet`] presents the same sheet as
//!   [`AlertStyle::Alert`] and [`AlertSpec::anchor`] is ignored.
//! - **Android** — `android_alert`: an `android.app.AlertDialog`, over
//!   `android_host`'s shared JNI plumbing (the
//!   `dev.frust.nativewidgets.FrustNativePresenter` Kotlin object that
//!   tracks the resumed `Activity`, its one `nativeOnOutcome` callback and
//!   the live-presentation guard).
//! - **Every other target** (desktop Linux, Windows, web) — with the
//!   `frust-api` feature, `drawn`: a dialog drawn with Frust widgets under the
//!   app's `native_sheet_host`, answering [`PresentError::Unsupported`] while
//!   none is placed or it draws none; without the feature, `unsupported`:
//!   [`PresentError::Unsupported`].
//!
//! `SheetHost` is the sheet seam: **iOS/iPadOS** — `apple_sheet`, a
//! plugin-owned `UIViewController` subclass presented as a page sheet under
//! `UISheetPresentationController` (detents, grabber, adaptive dismissal);
//! **Android** — `android_sheet`, a Material `BottomSheetDialog` built by the
//! same `FrustNativePresenter` over `android_host`'s plumbing, its detents
//! mapped onto `BottomSheetBehavior`'s half-expanded/expanded states
//! ([`wire::sheet_state`]); **every other target** (macOS, desktop Linux,
//! Windows, web) — with the `frust-api` feature, `drawn`: a panel drawn with
//! Frust widgets under the app's `native_sheet_host`, answering
//! [`PresentError::Unsupported`] while none is placed or it draws none;
//! without the feature,
//! this module's own `UnsupportedSheet` ([`PresentError::Unsupported`]).
//!
//! `apple_host` holds what every Apple arm shares: host discovery, the
//! main-queue hop and the live-presentation guard.
//!
//! A sheet whose body is a frust view (`view_sheet`, behind the `frust-api`
//! feature) rides the same sheet slot and seam: its [`SheetSpec`] carries the
//! body's hosted-surface id ([`wire::sheet_json`]'s `hostedSurface` key) and
//! the app-placed host view mounts the body while the sheet is live. Android
//! reads that key (`android_sheet`'s *A frust body*): the `BottomSheetDialog`
//! parents the shell's hosted surface view below its grabber and title. iOS
//! reads it too (`apple_sheet`'s *A frust body*): the page sheet places the
//! shell's hosted surface view below its title, following [`hosted_body`]'s
//! attach and release order. macOS and every other target present a view
//! sheet through `UnsupportedSheet`: only a plain sheet is drawn there.
//!
//! # Toasts
//!
//! A toast ([`show_toast`]) is the third, independent kind: a transient
//! message that uses **neither** slot — never `Busy`, never in an alert's or
//! a sheet's way — and is replaced, not refused, by the next toast (the
//! replaced one resolves [`ToastOutcome::Dismissed`]). Its seam,
//! `toast::ToastHost`, has its own arms: `android_toast` (a Material
//! `Snackbar`), `apple_toast` (a plugin-owned view in the iOS key window) and
//! `unsupported` everywhere else, macOS included. See the `toast` module doc.
//!
//! # How an alert follows its sheet
//!
//! The alert slot records the sheet that was live when the alert was
//! accepted ([`sheet_under`]); the arms read it to present over that sheet
//! (and to take down a stale, abandoned sheet otherwise). A sheet arm
//! resolves through a [`SheetSender`], which — before the sheet's own value
//! is delivered, and also when it is dropped without one — asks the alert
//! arm to cancel the alert recorded over it ([`AlertHost::cancel`]). The
//! Android presenter also takes the alert down first itself, so there the
//! request finds it already resolved; on iOS UIKit removes an alert with
//! the controller it was presented from, and the request resolves it. The
//! drawn alert resolves `Cancelled` too, as does the macOS `NSAlert` over a
//! drawn sheet, whose window closes on a later main-queue turn.

mod oneshot;

#[cfg(target_os = "android")]
mod android_alert;
#[cfg(target_os = "android")]
mod android_host;
// Also built into the host's test binary: its target-neutral request and
// outcome rules are tested there; the JNI half stays Android-only.
#[cfg(any(target_os = "android", test))]
mod android_sheet;
#[cfg(target_os = "android")]
mod android_toast;
#[cfg(target_os = "macos")]
mod appkit_alert;
// Also built into the host's test binary, where its rules run without AppKit.
#[cfg(any(target_os = "macos", test))]
mod cancellable {
    //! An alert's sender kept where its arm's [`AlertHost::cancel`] can reach
    //! it from any thread, before or after the alert is on screen. The macOS
    //! arm's AppKit objects live on the main thread and its show is queued
    //! there, so neither can be what resolves a cancel on the caller's turn.
    //!
    //! [`AlertHost::cancel`]: super::AlertHost::cancel

    use std::sync::{Arc, Mutex, MutexGuard, Weak};

    use super::{AlertOutcome, PresentError, Sender};

    type Slot = Mutex<Option<Sender<AlertOutcome>>>;

    /// The senders `cancel` can reach, by generation. Weak: dropping every
    /// [`Outcome`] drops the sender unsent, which resolves its presentation.
    static CANCELLABLE: Mutex<Vec<(u64, Weak<Slot>)>> = Mutex::new(Vec::new());

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// One alert's sender, consumed by whoever resolves it first.
    pub(crate) struct Outcome(Arc<Slot>);

    impl Outcome {
        pub(crate) fn new(generation: u64, tx: Sender<AlertOutcome>) -> Self {
            let slot = Arc::new(Mutex::new(Some(tx)));
            let mut all = lock(&CANCELLABLE);
            all.retain(|(_, slot)| slot.strong_count() > 0);
            all.push((generation, Arc::downgrade(&slot)));
            Self(slot)
        }

        /// Whether nothing has resolved it yet.
        pub(crate) fn is_pending(&self) -> bool {
            lock(&self.0).is_some()
        }

        /// Resolve it with `outcome`; a no-op once resolved.
        #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
        pub(crate) fn send(&self, outcome: Result<AlertOutcome, PresentError>) {
            send(&self.0, outcome);
        }
    }

    /// Send on the caller's turn with no lock held.
    fn send(slot: &Slot, outcome: Result<AlertOutcome, PresentError>) -> bool {
        let tx = lock(slot).take();
        tx.map(|tx| tx.send(outcome)).is_some()
    }

    /// Resolve alert `generation` [`AlertOutcome::Cancelled`] now, freeing its
    /// slot. `false` when no unresolved sender is held for it.
    pub(crate) fn cancel(generation: u64) -> bool {
        let slot = lock(&CANCELLABLE)
            .iter()
            .find(|(owner, _)| *owner == generation)
            .and_then(|(_, slot)| slot.upgrade());
        slot.is_some_and(|slot| send(&slot, Ok(AlertOutcome::Cancelled)))
    }
}
#[cfg(target_os = "ios")]
mod apple_alert;
#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple_host;
#[cfg(target_os = "ios")]
mod apple_sheet;
#[cfg(target_os = "ios")]
mod apple_toast;
#[cfg(all(
    feature = "frust-api",
    not(any(target_os = "android", target_os = "ios"))
))]
mod drawn;
mod toast;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod unsupported;
#[cfg(feature = "frust-api")]
pub(crate) mod view_sheet;

#[cfg(target_os = "android")]
use android_alert::Host as PlatformHost;
#[cfg(target_os = "macos")]
use appkit_alert::Host as PlatformHost;
#[cfg(target_os = "ios")]
use apple_alert::Host as PlatformHost;
#[cfg(all(
    feature = "frust-api",
    not(any(target_os = "android", target_os = "ios", target_os = "macos"))
))]
use drawn::Host as PlatformHost;
#[cfg(all(
    not(feature = "frust-api"),
    not(any(target_os = "android", target_os = "ios", target_os = "macos"))
))]
use unsupported::Host as PlatformHost;

// Pinned at compile time, like the view-sheet alias: each coercion only
// type-checks when the alias names exactly that arm.
#[cfg(all(
    feature = "frust-api",
    not(any(target_os = "android", target_os = "ios", target_os = "macos"))
))]
const _: fn(PlatformHost) -> drawn::Host = |host| host;
#[cfg(all(
    not(feature = "frust-api"),
    not(any(target_os = "android", target_os = "ios", target_os = "macos"))
))]
const _: fn(PlatformHost) -> unsupported::Host = |host| host;

#[cfg(all(
    not(feature = "frust-api"),
    not(any(target_os = "android", target_os = "ios"))
))]
use UnsupportedSheet as SheetPlatformHost;
#[cfg(target_os = "android")]
use android_sheet::Host as SheetPlatformHost;
#[cfg(target_os = "ios")]
use apple_sheet::Host as SheetPlatformHost;
#[cfg(all(
    feature = "frust-api",
    not(any(target_os = "android", target_os = "ios"))
))]
use drawn::SheetArm as SheetPlatformHost;

#[cfg(all(
    feature = "frust-api",
    not(any(target_os = "android", target_os = "ios"))
))]
const _: fn(SheetPlatformHost) -> drawn::SheetArm = |host| host;
#[cfg(all(
    not(feature = "frust-api"),
    not(any(target_os = "android", target_os = "ios"))
))]
const _: fn(SheetPlatformHost) -> UnsupportedSheet = |host| host;

#[cfg(target_os = "android")]
use android_toast::Host as ToastPlatformHost;
#[cfg(target_os = "ios")]
use apple_toast::Host as ToastPlatformHost;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use unsupported::Toast as ToastPlatformHost;

pub use toast::{ToastDuration, ToastOutcome, ToastSpec, show_toast};

pub(crate) use oneshot::Sender;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::Instant;

/// The most actions one alert takes — the common ceiling of the three
/// platforms (Android's `AlertDialog` has exactly three button slots).
pub const MAX_ALERT_ACTIONS: usize = 3;

/// What an alert asks: a title, a message, up to [`MAX_ALERT_ACTIONS`]
/// actions, and how it is presented.
///
/// Validated when submitted ([`show_alert`]), before any platform API is
/// touched: at least one action and at most [`MAX_ALERT_ACTIONS`] actions,
/// every action id non-empty and unique (the id is what
/// [`AlertOutcome::Action`] reports back), at most one [`ActionRole::Cancel`]
/// action (UIKit raises on a second one), and an [`AnchorRect`] — when given
/// — finite with a non-negative size. An [`AlertStyle::ActionSheet`] on iPad
/// additionally requires `anchor`; that rule is the iOS arm's, checked when
/// it presents (only it can tell an iPad from an iPhone).
#[derive(Clone, Debug, PartialEq)]
pub struct AlertSpec {
    /// The alert's title.
    pub title: String,
    /// The alert's body text.
    pub message: String,
    /// The buttons, in presentation order.
    pub actions: Vec<AlertAction>,
    /// Whether the user may dismiss the alert without choosing an action
    /// (back key / outside tap where the platform has one) — answered as
    /// [`AlertOutcome::Cancelled`].
    pub cancelable: bool,
    /// Centered alert or action sheet.
    pub style: AlertStyle,
    /// Where an action sheet points from, in logical points of the presenting
    /// window's coordinate space (origin top-left).
    pub anchor: Option<AnchorRect>,
}

impl AlertSpec {
    /// A cancelable [`AlertStyle::Alert`] with no actions and no anchor —
    /// add buttons with [`Self::with_action`].
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            actions: Vec::new(),
            cancelable: true,
            style: AlertStyle::Alert,
            anchor: None,
        }
    }

    /// Append one action.
    #[must_use]
    pub fn with_action(
        mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        role: ActionRole,
    ) -> Self {
        self.actions.push(AlertAction {
            id: id.into(),
            label: label.into(),
            role,
        });
        self
    }

    /// The submit-time validation described on [`AlertSpec`].
    ///
    /// # Errors
    /// [`PresentError::InvalidSpec`] naming the first rule broken.
    pub fn validate(&self) -> Result<(), PresentError> {
        if self.actions.is_empty() {
            return Err(PresentError::InvalidSpec(
                "an alert needs at least one action".to_string(),
            ));
        }
        if self.actions.len() > MAX_ALERT_ACTIONS {
            return Err(PresentError::InvalidSpec(format!(
                "an alert takes at most {MAX_ALERT_ACTIONS} actions, got {}",
                self.actions.len()
            )));
        }
        for (index, action) in self.actions.iter().enumerate() {
            if action.id.is_empty() {
                return Err(PresentError::InvalidSpec(format!(
                    "action {index} has an empty id"
                )));
            }
            if self.actions[..index].iter().any(|a| a.id == action.id) {
                return Err(PresentError::InvalidSpec(format!(
                    "duplicate action id {:?}",
                    action.id
                )));
            }
        }
        let cancels = self
            .actions
            .iter()
            .filter(|a| a.role == ActionRole::Cancel)
            .count();
        if cancels > 1 {
            return Err(PresentError::InvalidSpec(format!(
                "at most one action may take the Cancel role, got {cancels}"
            )));
        }
        if let Some(anchor) = &self.anchor
            && !anchor.is_valid()
        {
            return Err(PresentError::InvalidSpec(
                "the anchor rect must be finite with a non-negative size".to_string(),
            ));
        }
        Ok(())
    }
}

/// One alert button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertAction {
    /// Reported back verbatim as [`AlertOutcome::Action`] when chosen.
    pub id: String,
    /// The button's visible label.
    pub label: String,
    /// How the platform styles and places it.
    pub role: ActionRole,
}

/// An action's semantic role, mapped onto each platform's own button styles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActionRole {
    /// An ordinary action.
    #[default]
    Default,
    /// The action that backs out; at most one per alert.
    Cancel,
    /// An action that destroys data (red where the platform has a style).
    Destructive,
}

/// How an alert is presented.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlertStyle {
    /// A centered modal alert.
    #[default]
    Alert,
    /// A sheet of actions rising from the bottom (iPhone), pointing at
    /// [`AlertSpec::anchor`] (iPad); platforms without the idiom present it
    /// as an ordinary alert.
    ActionSheet,
}

/// A rectangle in logical points of the presenting window's coordinate
/// space, origin top-left — where an action sheet's popover points from.
///
/// # Getting one
///
/// frust's logical pixels **are** view points on iOS (`frust-shell-ios`'s
/// touch/IME contract: logical points pass through with no scale division),
/// and the default shell's frust view fills its window, so any rect frust
/// reports in window space is already an anchor, unconverted:
///
/// - **A native control's slot** — the rect a `platform_view` slot publishes
///   each paint (`PlatformViewFrame::rect`, the absolute painted rect the
///   platform view is positioned from) is exactly where the control sits;
///   anchor a "more actions" sheet on the button that opened it.
/// - **A frust widget** — its window-space rect: an overlay surface's
///   `window_rect()`, or the origin a layout you control accumulates down to
///   the widget plus its size.
/// - **A point** — a zero-size rect at a tap location (the popover arrow
///   points at the point).
///
/// The iOS arm converts it into the presenting controller's view with
/// `convertRect:fromView:nil` (window base coordinates), so it also holds
/// when that controller's view is not full-window (a form sheet). A rect
/// outside the window is passed to UIKit as-is; UIKit clamps the popover
/// onto the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnchorRect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width, non-negative.
    pub width: f64,
    /// Height, non-negative.
    pub height: f64,
}

impl AnchorRect {
    /// Every coordinate finite and the size non-negative.
    fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            && self.width >= 0.0
            && self.height >= 0.0
    }
}

/// How an alert ended — exactly one per accepted [`show_alert`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AlertOutcome {
    /// The user chose the action with this [`AlertAction::id`].
    Action(String),
    /// The user dismissed a cancelable alert without choosing an action.
    Cancelled,
    /// [`dismiss`] took the alert down.
    Dismissed,
    /// The presenting host (Activity, scene, window) went away before the
    /// alert was answered.
    HostLost,
}

/// The most actions one sheet takes — the same ceiling as an alert's
/// ([`MAX_ALERT_ACTIONS`]): a sheet's action rows are a short choice, not a
/// menu.
pub const MAX_SHEET_ACTIONS: usize = 3;

/// A sheet's content — the constrained schema a native sheet renders with
/// platform views only (decision D4): a title, a message, an optional image
/// and up to [`MAX_SHEET_ACTIONS`] action rows, laid out top to bottom in
/// that order. Arbitrary frust content is deliberately not accepted: frust
/// has a single render root, and a `platform_view` slot never mounts inside
/// a presented controller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetContent {
    /// A bold headline; `None` (or empty) omits the row.
    pub title: Option<String>,
    /// Body text, wrapped over as many lines as it needs; `None` (or empty)
    /// omits the row.
    pub message: Option<String>,
    /// Encoded image bytes (PNG/JPEG/HEIC — whatever the platform decodes),
    /// shown aspect-fit under the text. Bytes the platform cannot decode omit
    /// the row (logged), never fail the sheet.
    pub image: Option<Arc<[u8]>>,
    /// The action rows, in presentation order.
    pub actions: Vec<SheetAction>,
}

impl SheetContent {
    /// Empty content — add rows with the `with_*` builders. Presenting it
    /// empty is refused ([`SheetSpec::validate`]).
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the title row.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the message row.
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Set the image row from encoded bytes.
    #[must_use]
    pub fn with_image(mut self, bytes: impl Into<Arc<[u8]>>) -> Self {
        self.image = Some(bytes.into());
        self
    }

    /// Append one action row.
    #[must_use]
    pub fn with_action(
        mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        role: ActionRole,
    ) -> Self {
        self.actions.push(SheetAction {
            id: id.into(),
            label: label.into(),
            role,
        });
        self
    }

    /// No row at all would render: no non-empty title or message, no image
    /// and no action.
    fn is_empty(&self) -> bool {
        self.title.as_deref().is_none_or(str::is_empty)
            && self.message.as_deref().is_none_or(str::is_empty)
            && self.image.is_none()
            && self.actions.is_empty()
    }
}

/// One sheet action row — a system button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetAction {
    /// Reported back verbatim as [`SheetOutcome::Action`] when tapped.
    pub id: String,
    /// The button's visible label.
    pub label: String,
    /// How the platform styles it: `Default` is a filled button in the
    /// sheet's tint, `Destructive` one filled in the system (Android: theme
    /// error) red, `Cancel` a quieter tinted (Android: outlined) one. A sheet
    /// keeps every row where the spec puts it (unlike an alert, which moves
    /// its `Cancel` action).
    pub role: ActionRole,
}

/// A height a sheet rests at.
///
/// On Android a detent is a `BottomSheetBehavior` state ([`wire::sheet_state`]);
/// the behavior holds one half-expanded height at a time, so of several
/// [`Self::Medium`]/[`Self::Custom`]/[`Self::Content`] detents the user drags between the
/// selected (else smallest) one and the full height, and reaches the others
/// through [`SheetHandle::select_detent`].
///
/// **iPad in regular width ignores detents**: UIKit presents a page sheet
/// there as a centered form sheet at a fixed size, and only an edge-attached
/// presentation (compact width, or compact height with
/// `prefersEdgeAttachedInCompactHeight`) honours them — see
/// `docs/LIMITATIONS.md`'s `native-sheet-ipad-regular-width-detents`. Never
/// assume detent parity across idioms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detent {
    /// About half the screen height (UIKit's `mediumDetent`).
    Medium,
    /// The full-height sheet (UIKit's `largeDetent`).
    Large,
    /// A fraction `0 < f <= 1` of the largest height the sheet can take.
    /// Needs iOS 16 (`customDetentWithIdentifier:resolver:`), checked at
    /// runtime: below it the arm substitutes the nearest of [`Self::Medium`]
    /// (`f <= 0.75`) or [`Self::Large`] and logs once, and
    /// [`SheetSpec::on_detent`] then reports that substitute.
    Custom(f64),
    /// As tall as the sheet's content: the title, message, image and action
    /// rows inside the safe area, clamped to the largest height the sheet can
    /// take (rows past that are squeezed, the action rows last).
    ///
    /// Needs iOS 16 (`customDetentWithIdentifier:resolver:`), checked at
    /// runtime: below it the arm substitutes [`Self::Medium`] and logs once,
    /// and [`SheetSpec::on_detent`] then reports that substitute. A sheet
    /// with a frust body has no content height of its own, so it takes the
    /// same substitute. Android treats it as [`Self::Medium`].
    Content,
}

impl Detent {
    /// A [`Self::Custom`] fraction must be finite with `0 < f <= 1`.
    fn is_valid(self) -> bool {
        match self {
            Self::Medium | Self::Large | Self::Content => true,
            Self::Custom(fraction) => fraction.is_finite() && fraction > 0.0 && fraction <= 1.0,
        }
    }

    /// The system detent a [`Self::Custom`] or [`Self::Content`] stands in
    /// as where custom detents do not exist (iOS 15): for a fraction the
    /// nearest of [`Self::Medium`] (`f <= 0.75`, the midpoint between
    /// about-half and all) and [`Self::Large`], for content
    /// [`Self::Medium`]. Every other detent is itself.
    #[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
    pub(crate) fn system_fallback(self) -> Self {
        match self {
            Self::Custom(fraction) if fraction <= 0.75 => Self::Medium,
            Self::Custom(_) => Self::Large,
            Self::Content => Self::Medium,
            other => other,
        }
    }
}

/// `detent` as the iOS arm will present it: itself, except that where custom
/// detents do not exist (`custom_available` is false) a [`Detent::Custom`] or
/// [`Detent::Content`] becomes its [`Detent::system_fallback`], and that a
/// sheet with a frust body (`has_body`, which has no content height to
/// measure) presents [`Detent::Content`] as [`Detent::Medium`]. Each kind of
/// substitution warns once per process.
#[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
pub(crate) fn effective_detent(detent: Detent, custom_available: bool, has_body: bool) -> Detent {
    static OS_WARNED: AtomicBool = AtomicBool::new(false);
    static BODY_WARNED: AtomicBool = AtomicBool::new(false);
    match detent {
        Detent::Custom(_) | Detent::Content if !custom_available => {
            if !OS_WARNED.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "frust-native-widgets: custom and content-sized sheet detents need iOS 16; \
                     substituting medium/large on this OS"
                );
            }
            detent.system_fallback()
        }
        Detent::Content if has_body => {
            if !BODY_WARNED.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "frust-native-widgets: a sheet with a frust body cannot size to its content; \
                     substituting the medium detent"
                );
            }
            Detent::Medium
        }
        other => other,
    }
}

/// The callback [`SheetSpec::on_detent`] registers, behind an `Arc` so the
/// spec stays `Clone`. Compared by identity, printed opaquely.
#[derive(Clone)]
struct DetentListener(Arc<dyn Fn(Detent) + Send + Sync>);

impl fmt::Debug for DetentListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DetentListener(..)")
    }
}

impl PartialEq for DetentListener {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What a tap on a row [`SheetSpec::on_row_tap`] names calls.
pub(crate) type RowListener = Arc<dyn Fn() + Send + Sync>;

/// One row [`SheetSpec::on_row_tap`] turned into an event: its action id and
/// listener. Compared by id and listener identity, printed opaquely.
#[derive(Clone)]
struct RowTap {
    id: String,
    listener: RowListener,
}

impl fmt::Debug for RowTap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowTap")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl PartialEq for RowTap {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.listener, &other.listener)
    }
}

/// What a sheet asks: its [`SheetContent`], the detents it rests at and how
/// its sheet chrome behaves.
///
/// Validated when submitted ([`show_sheet`]), before any platform API is
/// touched — see [`Self::validate`].
#[derive(Clone, Debug, PartialEq)]
pub struct SheetSpec {
    /// What the sheet shows.
    pub content: SheetContent,
    /// The heights the sheet may rest at, smallest first by convention;
    /// non-empty, no duplicates. Default `[Medium, Large]`.
    pub detents: Vec<Detent>,
    /// The detent the sheet opens at; `None` lets the platform choose (the
    /// smallest). Must be one of [`Self::detents`].
    pub selected: Option<Detent>,
    /// Show the grabber bar at the top edge (default `true`).
    pub grabber: bool,
    /// Whether scrolling to a scroll view's edge grows the sheet to its next
    /// detent instead of scrolling (UIKit's
    /// `prefersScrollingExpandsWhenScrolledToEdge`; default `true`).
    pub scrolling_expands: bool,
    /// The largest detent at which the content behind the sheet stays
    /// undimmed and interactive; `None` dims at every detent. Must be one of
    /// [`Self::detents`].
    pub largest_undimmed: Option<Detent>,
    /// The sheet's corner radius in points; `None` keeps the system radius.
    pub corner_radius: Option<f64>,
    /// Whether the user may swipe the sheet away — answered as
    /// [`SheetOutcome::Dismissed`]`(`[`DismissReason::User`]`)`. `false`
    /// leaves only an action or a programmatic dismissal (default `true`).
    pub dismissible: bool,
    /// A packed ARGB tint the `Default`-role action rows (and any other
    /// tint-following chrome) wear; `None` keeps the system tint. With the
    /// `frust-api` feature, `SheetSpec::with_theme` fills it (and
    /// [`Self::dark`]) from the active theme.
    pub tint: Option<u32>,
    /// Pin the sheet's light/dark appearance; `None` follows the system.
    pub dark: Option<bool>,
    /// A packed ARGB colour for the sheet's own ground: what shows around a
    /// body that does not reach the sheet's edges, the grabber's band and the
    /// bottom safe area included. `None` keeps the system's sheet colour.
    pub background: Option<u32>,
    on_detent: Option<DetentListener>,
    row_taps: Vec<RowTap>,
    /// The hosted-surface id of the frust view the sheet shows as its body;
    /// `None` for a plain sheet. Set only by the view-sheet entry points
    /// (`view_sheet`), which also hold the body itself.
    hosted_surface: Option<u64>,
}

impl SheetSpec {
    /// A dismissible `[Medium, Large]` sheet with a grabber, showing
    /// `content`.
    pub fn new(content: SheetContent) -> Self {
        Self {
            content,
            detents: vec![Detent::Medium, Detent::Large],
            selected: None,
            grabber: true,
            scrolling_expands: true,
            largest_undimmed: None,
            corner_radius: None,
            dismissible: true,
            tint: None,
            dark: None,
            background: None,
            on_detent: None,
            row_taps: Vec::new(),
            hosted_surface: None,
        }
    }

    /// Paint the sheet's own ground in `argb` (packed ARGB) instead of the
    /// system's sheet colour: for a body with a ground of its own, so no band
    /// of another colour shows above or below it.
    #[must_use]
    pub fn with_background(mut self, argb: u32) -> Self {
        self.background = Some(argb);
        self
    }

    /// Replace the detents.
    #[must_use]
    pub fn with_detents(mut self, detents: impl IntoIterator<Item = Detent>) -> Self {
        self.detents = detents.into_iter().collect();
        self
    }

    /// Open at `detent` (one of [`Self::detents`]).
    #[must_use]
    pub fn with_selected(mut self, detent: Detent) -> Self {
        self.selected = Some(detent);
        self
    }

    /// Set [`Self::dismissible`].
    #[must_use]
    pub fn with_dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// Stream the user's detent changes into `listener` — intermediate
    /// events while the sheet stays live, never terminal outcomes. Called on
    /// the platform's main thread (frust's UI thread), once per change the
    /// **user** makes (a drag, a grabber tap); a programmatic
    /// [`SheetHandle::select_detent`] is not echoed back, following UIKit.
    #[must_use]
    pub fn on_detent(mut self, listener: impl Fn(Detent) + Send + Sync + 'static) -> Self {
        self.on_detent = Some(DetentListener(Arc::new(listener)));
        self
    }

    /// The listener [`Self::on_detent`] registered, if any.
    #[cfg_attr(
        not(any(test, target_os = "android", target_os = "ios")),
        allow(dead_code)
    )]
    pub(crate) fn detent_listener(&self) -> Option<Arc<dyn Fn(Detent) + Send + Sync>> {
        self.on_detent
            .as_ref()
            .map(|listener| Arc::clone(&listener.0))
    }

    /// Make the action row `id` an **event** instead of an outcome: a tap on
    /// it calls `listener` on the platform's main thread (frust's UI thread)
    /// and the sheet stays up. The sheet still resolves exactly once — through
    /// another row, a swipe-down, a dismissal or its host going away.
    ///
    /// This is how a row asks for confirmation: `listener` may call
    /// [`show_alert`], and the alert is presented above the sheet (module
    /// doc's *The contract*). Naming the same `id` again replaces its
    /// listener; an `id` that names no action row is refused when the sheet
    /// is submitted ([`Self::validate`]).
    #[must_use]
    pub fn on_row_tap(
        mut self,
        id: impl Into<String>,
        listener: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let id = id.into();
        self.row_taps.retain(|tap| tap.id != id);
        self.row_taps.push(RowTap {
            id,
            listener: Arc::new(listener),
        });
        self
    }

    /// The first native row a view body cannot share the sheet with: a
    /// non-empty message, an image or an action row, named for the
    /// [`Self::validate`] refusal. `None` when only a title (or nothing) is
    /// set.
    fn body_conflict(&self) -> Option<&'static str> {
        let content = &self.content;
        if content.message.as_deref().is_some_and(|m| !m.is_empty()) {
            Some("a message")
        } else if content.image.is_some() {
            Some("an image")
        } else if !content.actions.is_empty() {
            Some("action rows")
        } else {
            None
        }
    }

    /// The [`Self::on_row_tap`] listener of the action row at `index` (spec
    /// order), if that row is an event.
    #[cfg_attr(
        not(any(test, target_os = "android", target_os = "ios")),
        allow(dead_code)
    )]
    pub(crate) fn row_listener(&self, index: usize) -> Option<RowListener> {
        let action = self.content.actions.get(index)?;
        self.row_taps
            .iter()
            .find(|tap| tap.id == action.id)
            .map(|tap| Arc::clone(&tap.listener))
    }

    /// The submit-time validation: the content is not empty (a non-empty
    /// title or message, an image or an action) and any image is non-empty
    /// bytes; at most [`MAX_SHEET_ACTIONS`] actions, every action id
    /// non-empty and unique; at least one detent, no duplicates, every
    /// [`Detent::Custom`] fraction finite with `0 < f <= 1`; `selected` and
    /// `largest_undimmed`, when given, among `detents`; a `corner_radius`,
    /// when given, finite and non-negative; every [`Self::on_row_tap`] id
    /// one of the action rows.
    ///
    /// A sheet whose body is a frust view (`show_native_sheet_view`) needs no
    /// content of its own, since the body is its content, and takes the title
    /// at most: a non-empty message, an image or an action row beside the
    /// body is refused. Its detents, grabber and the rest follow the rules
    /// above.
    ///
    /// # Errors
    /// [`PresentError::InvalidSpec`] naming the first rule broken.
    pub fn validate(&self) -> Result<(), PresentError> {
        let invalid = |message: String| Err(PresentError::InvalidSpec(message));
        if self.hosted_surface.is_some() {
            if let Some(row) = self.body_conflict() {
                return invalid(format!(
                    "a sheet with a view body takes a title only, not {row}"
                ));
            }
        } else if self.content.is_empty() {
            return invalid(
                "a sheet needs content: a title, a message, an image or an action".to_string(),
            );
        }
        if self.content.image.as_deref().is_some_and(<[u8]>::is_empty) {
            return invalid("the sheet's image bytes are empty".to_string());
        }
        let actions = &self.content.actions;
        if actions.len() > MAX_SHEET_ACTIONS {
            return invalid(format!(
                "a sheet takes at most {MAX_SHEET_ACTIONS} actions, got {}",
                actions.len()
            ));
        }
        for (index, action) in actions.iter().enumerate() {
            if action.id.is_empty() {
                return invalid(format!("action {index} has an empty id"));
            }
            if actions[..index].iter().any(|a| a.id == action.id) {
                return invalid(format!("duplicate action id {:?}", action.id));
            }
        }
        if self.detents.is_empty() {
            return invalid("a sheet needs at least one detent".to_string());
        }
        for (index, detent) in self.detents.iter().enumerate() {
            if !detent.is_valid() {
                return invalid(format!(
                    "detent {index} ({detent:?}): a custom fraction must be finite with \
                     0 < f <= 1"
                ));
            }
            if self.detents[..index].contains(detent) {
                return invalid(format!("duplicate detent {detent:?}"));
            }
        }
        for (name, detent) in [
            ("selected", self.selected),
            ("largest_undimmed", self.largest_undimmed),
        ] {
            if let Some(detent) = detent
                && !self.detents.contains(&detent)
            {
                return invalid(format!("{name} ({detent:?}) is not one of the detents"));
            }
        }
        if let Some(radius) = self.corner_radius
            && !(radius.is_finite() && radius >= 0.0)
        {
            return invalid("the corner radius must be finite and non-negative".to_string());
        }
        if let Some(tap) = self
            .row_taps
            .iter()
            .find(|tap| !actions.iter().any(|action| action.id == tap.id))
        {
            return invalid(format!(
                "on_row_tap({:?}) names no action row of this sheet",
                tap.id
            ));
        }
        Ok(())
    }
}

/// Why a sheet went away without an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DismissReason {
    /// The user swiped it down (only a [`SheetSpec::dismissible`] sheet).
    User,
    /// [`SheetHandle::dismiss`] (or [`dismiss`]) took it down.
    Programmatic,
}

/// How a sheet ended — exactly one per accepted [`show_sheet`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SheetOutcome {
    /// The user tapped the action row with this [`SheetAction::id`]; the
    /// sheet has already finished dismissing itself.
    Action(String),
    /// The sheet went away without an action.
    Dismissed(DismissReason),
    /// The presenting host went away before the sheet was answered.
    HostLost,
}

/// Names one accepted sheet: take it down or move it between detents. Stale
/// once that sheet has resolved — both calls then do nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SheetHandle {
    generation: u64,
}

impl SheetHandle {
    /// The generic [`PresentationHandle`] for the same sheet ([`dismiss`]
    /// takes it too).
    pub fn presentation(&self) -> PresentationHandle {
        PresentationHandle {
            generation: self.generation,
        }
    }

    /// Animate the sheet to `detent` — ignored (logged) when `detent` is not
    /// one of its [`SheetSpec::detents`] or is an invalid
    /// [`Detent::Custom`], and by a drawn sheet, which has no detents. Not
    /// echoed to [`SheetSpec::on_detent`].
    pub fn select_detent(&self, detent: Detent) {
        select_detent_on::<SheetPlatformHost>(self, detent);
    }

    /// Take the sheet down; it resolves
    /// [`SheetOutcome::Dismissed`]`(`[`DismissReason::Programmatic`]`)`
    /// exactly once.
    pub fn dismiss(&self) {
        dismiss_sheet_on::<SheetPlatformHost>(self);
    }
}

impl Presentation<SheetOutcome> {
    /// The [`SheetHandle`] for this sheet — `None` when the request was
    /// refused before anything was presented (like [`Self::handle`]).
    pub fn sheet_handle(&self) -> Option<SheetHandle> {
        self.handle.map(|handle| SheetHandle {
            generation: handle.generation,
        })
    }
}

/// Why a presentation could not be shown or did not complete.
///
/// `thiserror`-derived per `docs/CODE_STANDARDS.md`: callers match on the
/// variant.
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PresentError {
    /// The slot this request needs is taken: an alert while an alert is live,
    /// a sheet while a sheet or an alert is live (an alert *over* a live sheet
    /// is accepted — module doc's *The contract*). Recover by resolving the
    /// live presentation: take it down through its [`PresentationHandle`]
    /// with [`dismiss`], or drop its [`Presentation`] future — either frees
    /// its slot. A refusal logs the live presentation's generation and how long
    /// it has been held (where the target has a monotonic clock); see
    /// `docs/LIMITATIONS.md`'s `native-widgets-alert-busy-slot-unobserved-host-teardown`
    /// for the case where a live presentation outlives an unobserved host teardown.
    #[error("native presentation: another presentation is live")]
    Busy,
    /// No host to present over: no resumed Android `Activity`, no iOS
    /// window scene with a root view controller, no macOS key/main window.
    #[error("native presentation: no host to present over")]
    NoHost,
    /// This platform has no native presentation of this kind.
    #[error("native presentation: unsupported on this platform")]
    Unsupported,
    /// The request broke a submit-time rule (see [`AlertSpec`] /
    /// [`SheetSpec::validate`]).
    #[error("native presentation: invalid spec: {0}")]
    InvalidSpec(String),
    /// A platform failure not covered above (a JNI/Objective-C error, an arm
    /// that ended without an outcome).
    #[error("native presentation: platform error: {0}")]
    Platform(String),
    /// A sheet whose body is a frust view was requested while no
    /// `native_sheet_host` view is placed in the app, so the body has nowhere
    /// to mount: nothing was presented. Place the host once, near the app's
    /// root and above its navigator.
    #[error("native presentation: no native_sheet_host is placed to mount the sheet's view")]
    NoViewHost,
}

/// Names one accepted presentation, for [`dismiss`]. Stale once that
/// presentation has resolved: dismissing it then does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresentationHandle {
    generation: u64,
}

/// The future a presentation request answers with — see the module doc's
/// *The contract*.
///
/// Resolves once; every further poll answers [`Poll::Pending`] rather than
/// panicking (a completion can be driven from a platform thread the polling
/// executor knows nothing about, and a spurious re-poll must not take a
/// process down). Dropping it releases its process-wide slot.
#[must_use = "a presentation's outcome is only observed by polling it; dropping it abandons the outcome"]
pub struct Presentation<T> {
    state: PresentationState<T>,
    handle: Option<PresentationHandle>,
    /// What dropping an accepted presentation does beyond releasing its slot,
    /// called with its generation; `None` for everything but a sheet whose
    /// body is a frust view, which dismisses the sheet and unmounts the body
    /// (`view_sheet`), and a drawn sheet nothing else could close, which
    /// removes it (`drawn`).
    abandon: Option<fn(u64)>,
}

/// Either an already-decided result (validation failure, `Busy`, a host's
/// synchronous refusal) or the live channel an arm resolves later — one
/// concrete type so both paths are the same future.
enum PresentationState<T> {
    Ready(Option<Result<T, PresentError>>),
    Pending(oneshot::Receiver<T>),
}

impl<T> Presentation<T> {
    fn ready(result: Result<T, PresentError>) -> Self {
        Self {
            state: PresentationState::Ready(Some(result)),
            handle: None,
            abandon: None,
        }
    }

    fn pending(receiver: oneshot::Receiver<T>, generation: u64) -> Self {
        Self {
            state: PresentationState::Pending(receiver),
            handle: Some(PresentationHandle { generation }),
            abandon: None,
        }
    }

    /// The handle [`dismiss`] takes — `None` when the request was refused
    /// before anything was presented (invalid spec, `Busy`, a synchronous
    /// host refusal).
    pub fn handle(&self) -> Option<PresentationHandle> {
        self.handle
    }

    /// Take the error a request refused before anything was presented
    /// (no [`Self::handle`]) resolves with, without polling — what an adapter
    /// that must answer synchronously (the `api` layer's signal adapter)
    /// reports. `None` for an accepted request, or once taken; a taken
    /// refusal is not delivered again by polling.
    #[cfg_attr(not(feature = "frust-api"), allow(dead_code))]
    pub(crate) fn take_refusal(&mut self) -> Option<PresentError> {
        match &mut self.state {
            PresentationState::Ready(slot) if matches!(slot, Some(Err(_))) => {
                slot.take().and_then(Result::err)
            }
            _ => None,
        }
    }
}

impl<T> fmt::Debug for Presentation<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = match &self.state {
            PresentationState::Ready(Some(_)) => "ready",
            PresentationState::Ready(None) => "taken",
            PresentationState::Pending(_) => "pending",
        };
        f.debug_struct("Presentation")
            .field("state", &state)
            .field("handle", &self.handle)
            .finish()
    }
}

impl<T> Drop for Presentation<T> {
    /// Runs the drop hook of an accepted presentation (see `abandon`), before
    /// the receiver's own drop releases the slot: a hook that dismisses its
    /// sheet still finds it live. Its generation guard makes the hook a
    /// no-op once the presentation has resolved.
    fn drop(&mut self) {
        if let (Some(abandon), Some(handle)) = (self.abandon, self.handle) {
            abandon(handle.generation);
        }
    }
}

// `Presentation` never pin-projects: the ready value is moved out by
// `Option::take` and the receiver is itself `Unpin` (an `Arc`).
impl<T> Unpin for Presentation<T> {}

impl<T> Future for Presentation<T> {
    type Output = Result<T, PresentError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &mut self.get_mut().state {
            PresentationState::Ready(value) => match value.take() {
                Some(value) => Poll::Ready(value),
                None => Poll::Pending,
            },
            // A receiver whose value was already taken registers the waker
            // and answers `Pending`, exactly like one still waiting.
            PresentationState::Pending(receiver) => Pin::new(receiver).poll(cx),
        }
    }
}

/// The platform seam an alert arm implements (selected by `cfg`, see the
/// module doc's *Platform arms*).
pub(crate) trait AlertHost {
    /// Present `spec` for presentation `generation`, resolving `tx` exactly
    /// once — later, from the platform's own callback — or return an error
    /// synchronously without having sent anything. Never blocks for the
    /// user's answer. `spec` has already passed [`AlertSpec::validate`].
    fn show_alert(
        spec: AlertSpec,
        tx: Sender<AlertOutcome>,
        generation: u64,
    ) -> Result<(), PresentError>;

    /// Take presentation `generation` down programmatically, resolving it
    /// [`AlertOutcome::Dismissed`]. Must ignore a generation it is not
    /// presenting: the live check [`dismiss`] makes first can race a
    /// platform callback resolving that very presentation.
    fn dismiss(generation: u64);

    /// The sheet alert `generation` was presented over is ending: take the
    /// alert down and resolve it [`AlertOutcome::Cancelled`] — synchronously
    /// when called on the main thread, so it resolves before the sheet does
    /// (module doc's *How an alert follows its sheet*). Must ignore a
    /// generation it is not presenting, like [`Self::dismiss`].
    ///
    /// The default takes it down as [`Self::dismiss`] does. It is never called
    /// on the unsupported arm, where no sheet is ever live.
    fn cancel(generation: u64) {
        Self::dismiss(generation);
    }
}

/// A live presentation: its generation and when its slot was claimed — the
/// claim time backs a Busy refusal's diagnostic ([`submit`]).
struct ActiveSlot {
    generation: u64,
    claimed_at: Option<Instant>,
}

/// The live alert: its [`ActiveSlot`], the sheet that was live when it was
/// accepted (the one it is presented over), and how its arm cancels it when
/// that sheet ends ([`AlertHost::cancel`] of the arm it was submitted to).
struct AlertSlot {
    slot: ActiveSlot,
    over_sheet: Option<u64>,
    cancel: fn(u64),
}

/// The two process-wide Busy slots: at most one live sheet and at most one
/// live alert (module doc's *The contract*).
struct Slots {
    sheet: Option<ActiveSlot>,
    alert: Option<AlertSlot>,
}

impl Slots {
    /// Which slot `generation` holds, if either.
    fn kind_of(&self, generation: u64) -> Option<Kind> {
        if self
            .alert
            .as_ref()
            .is_some_and(|alert| alert.slot.generation == generation)
        {
            Some(Kind::Alert)
        } else if self
            .sheet
            .as_ref()
            .is_some_and(|sheet| sheet.generation == generation)
        {
            Some(Kind::Sheet)
        } else {
            None
        }
    }
}

/// The two presentation kinds, one slot each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Alert,
    Sheet,
}

/// What a request claims in [`submit`].
#[derive(Clone, Copy)]
enum Claim {
    /// The alert slot — accepted over a live sheet — cancelled through
    /// `cancel` when that sheet ends.
    Alert { cancel: fn(u64) },
    /// The sheet slot — refused while either slot is taken.
    Sheet,
}

/// The live presentations, if any — the process-wide Busy slots.
static ACTIVE: Mutex<Slots> = Mutex::new(Slots {
    sheet: None,
    alert: None,
});

/// The counter behind [`next_generation`]. Starts at `1` so a generation is
/// never `0` — a zero-initialized `jlong`/`u64` arriving from a host that
/// lost track of its own presentation must not look like a valid one.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// A fresh, process-wide generation. Never `0`, including across the
/// (theoretical) wrap of [`NEXT_GENERATION`].
fn next_generation() -> u64 {
    loop {
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        if generation != 0 {
            return generation;
        }
    }
}

/// Capture the current monotonic clock, or `None` on targets where no such
/// clock exists (wasm32-unknown-unknown). On native platforms, `Some(Instant::now())`;
/// on wasm32, `None` without touching [`Instant`] to avoid a platform-panic
/// where the clock is unavailable. The shim exists to let `show_alert` on web
/// resolve `Err(PresentError::Unsupported)` instead of panicking, per the
/// fail-soft contract in `frust-native-widgets` lib.rs.
#[inline]
fn claim_clock() -> Option<Instant> {
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(Instant::now())
    }
}

/// Format the Busy refusal message logged when a second presentation is
/// requested while one is live. Formats the live presentation's generation
/// and the age of its slot if available (some platforms have no monotonic clock).
/// Used by [`submit`] and asserted by tests; the single source of the logged text.
fn busy_refusal_message(generation: u64, age: Option<std::time::Duration>) -> String {
    match age {
        Some(duration) => format!(
            "frust-native-widgets: presentation request refused: presentation {} has been live for {:.1}s \
             — dismiss it through its handle or drop its future to free the slot",
            generation,
            duration.as_secs_f64()
        ),
        None => format!(
            "frust-native-widgets: presentation request refused: presentation {} has been live for \
             (age unavailable on this target) — dismiss it through its handle or drop its future to free the slot",
            generation
        ),
    }
}

/// Lock [`ACTIVE`], recovering from poisoning instead of panicking — a panic
/// on either side (a polling caller, a platform callback) must not turn the
/// other side's next call into a panic too. The guarded data is two plain
/// `Option`s, coherent after any panic.
fn lock_active() -> MutexGuard<'static, Slots> {
    ACTIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Release whichever Busy slot still holds `generation` — the hook both
/// channel halves call (`oneshot`'s module doc). A no-op when a newer
/// presentation holds the slot or none does.
pub(crate) fn release_if_live(generation: u64) {
    {
        let mut slots = lock_active();
        match slots.kind_of(generation) {
            Some(Kind::Alert) => slots.alert = None,
            Some(Kind::Sheet) => slots.sheet = None,
            None => {}
        }
    }
    // A view sheet's body leaves with its presentation, whichever half ended
    // it; generation-checked, so a no-op for every other presentation.
    #[cfg(feature = "frust-api")]
    view_sheet::release(generation);
}

/// The sheet the live alert `alert_generation` was accepted over — what an
/// alert arm presents above (module doc's *How an alert follows its sheet*).
/// `None` when that alert was accepted with no sheet live, or no longer
/// holds the alert slot. Still answers after the sheet itself ended: an arm
/// that finds no such sheet on screen resolves the alert `Cancelled` rather
/// than presenting it.
#[cfg_attr(
    not(any(test, target_os = "android", target_os = "ios")),
    allow(dead_code)
)]
pub(crate) fn sheet_under(alert_generation: u64) -> Option<u64> {
    lock_active()
        .alert
        .as_ref()
        .filter(|alert| alert.slot.generation == alert_generation)
        .and_then(|alert| alert.over_sheet)
}

/// The sheet `sheet_generation` is ending: ask the arm of the alert recorded
/// over it to cancel that alert ([`AlertHost::cancel`]) — called with the
/// lock released, since the arm resolves through the alert's sender, which
/// re-enters [`release_if_live`]. A no-op when no live alert was accepted
/// over this sheet.
fn cancel_alert_over(sheet_generation: u64) {
    let target = lock_active()
        .alert
        .as_ref()
        .filter(|alert| alert.over_sheet == Some(sheet_generation))
        .map(|alert| (alert.slot.generation, alert.cancel));
    if let Some((generation, cancel)) = target {
        cancel(generation);
    }
}

/// The newest live presentation's generation and how long its slot has been
/// held — the same claim a Busy refusal logs ([`submit`]), read directly by
/// tests: the alert when one is live (it is always newer than a sheet it is
/// over), else the sheet. `None` when both slots are free. The age is `None`
/// on targets without a monotonic clock (wasm32-unknown-unknown). Test-only:
/// production code reads the claim under the lock it already holds
/// ([`submit`]), never through this second lock acquisition.
#[cfg(test)]
pub(crate) fn live_since() -> Option<(u64, Option<std::time::Duration>)> {
    let slots = lock_active();
    slots
        .alert
        .as_ref()
        .map(|alert| &alert.slot)
        .or(slots.sheet.as_ref())
        .map(|slot| {
            (
                slot.generation,
                slot.claimed_at.map(|instant| instant.elapsed()),
            )
        })
}

/// Claim the slot `claim` names for a fresh generation, then hand the sending
/// half to `start`. The lock is released before `start` runs: a host that
/// resolves synchronously releases the slot through the sender, which must
/// not deadlock on a lock this function still holds.
fn submit<T>(
    claim: Claim,
    start: impl FnOnce(Sender<T>, u64) -> Result<(), PresentError>,
) -> Presentation<T> {
    let generation = {
        let mut slots = lock_active();
        let blocking = match claim {
            Claim::Alert { .. } => slots.alert.as_ref().map(|alert| &alert.slot),
            Claim::Sheet => slots
                .alert
                .as_ref()
                .map(|alert| &alert.slot)
                .or(slots.sheet.as_ref()),
        };
        if let Some(live) = blocking {
            let age = live.claimed_at.map(|instant| instant.elapsed());
            let message = busy_refusal_message(live.generation, age);
            log::warn!("{}", message);
            return Presentation::ready(Err(PresentError::Busy));
        }
        let generation = next_generation();
        let slot = ActiveSlot {
            generation,
            claimed_at: claim_clock(),
        };
        match claim {
            Claim::Alert { cancel } => {
                let over_sheet = slots.sheet.as_ref().map(|sheet| sheet.generation);
                slots.alert = Some(AlertSlot {
                    slot,
                    over_sheet,
                    cancel,
                });
            }
            Claim::Sheet => slots.sheet = Some(slot),
        }
        generation
    };

    let (tx, rx) = oneshot::channel(generation);
    match start(tx, generation) {
        Ok(()) => Presentation::pending(rx, generation),
        Err(err) => {
            // The host refused before presenting anything. Dropping `rx`
            // releases the slot (a no-op if the host's dropped sender
            // already did); the refusal itself is the answer.
            drop(rx);
            Presentation::ready(Err(err))
        }
    }
}

fn show_alert_on<H: AlertHost>(spec: AlertSpec) -> Presentation<AlertOutcome> {
    if let Err(err) = spec.validate() {
        return Presentation::ready(Err(err));
    }
    submit(Claim::Alert { cancel: H::cancel }, |tx, generation| {
        H::show_alert(spec, tx, generation)
    })
}

/// [`dismiss`] for an alert: reaches `H` only while `handle` holds the alert
/// slot.
fn dismiss_on<H: AlertHost>(handle: &PresentationHandle) {
    // Checked, then released, before calling into the host: the host may
    // resolve synchronously, which re-enters `release_if_live`.
    if live_kind(handle.generation) == Some(Kind::Alert) {
        H::dismiss(handle.generation);
    }
}

/// [`dismiss`]'s routing: the alert arm for a live alert, the sheet arm for a
/// live sheet, nothing for a stale handle.
fn dismiss_any_on<A: AlertHost, S: SheetHost>(handle: &PresentationHandle) {
    dismiss_on::<A>(handle);
    dismiss_sheet_on::<S>(&SheetHandle {
        generation: handle.generation,
    });
}

/// Present a native alert — see the module doc's *The contract*.
///
/// On desktop Linux, Windows and web, with the `frust-api` feature, there is no
/// native alert: the dialog is drawn with Frust under the app's
/// `native_sheet_host` and resolves the same [`AlertOutcome`]s. While no host is
/// placed, or the placed one has `drawn_presentations(false)` (or without the
/// feature), the call resolves [`PresentError::Unsupported`].
///
/// The returned [`Presentation`] resolves [`AlertOutcome`] once the user (or
/// [`dismiss`], or the host going away) ends the alert, or
/// [`PresentError`]: `InvalidSpec` / `Busy` / a synchronous host refusal
/// (`NoHost`, `Unsupported`, `Platform`) on its first poll, or a later
/// `NoHost`/`Platform` from an arm that discovered it only on the platform's
/// main thread. `Busy` means another alert is live; while a sheet is live
/// the alert is accepted and presented above it, and resolves `Cancelled` if
/// that sheet ends first.
pub fn show_alert(spec: AlertSpec) -> Presentation<AlertOutcome> {
    show_alert_on::<PlatformHost>(spec)
}

/// Take the presentation `handle` names down; it resolves
/// [`AlertOutcome::Dismissed`] — or, for a sheet,
/// [`SheetOutcome::Dismissed`]`(`[`DismissReason::Programmatic`]`)`, for a
/// toast [`ToastOutcome::Dismissed`] — exactly once. A stale handle — its presentation already resolved, or
/// superseded — is ignored.
pub fn dismiss(handle: &PresentationHandle) {
    dismiss_any_on::<PlatformHost, SheetPlatformHost>(handle);
    toast::dismiss_on::<ToastPlatformHost>(handle.generation);
}

/// The sending half a sheet arm resolves through: a [`Sender`] that first
/// cancels the alert presented over its sheet, if one is still live — when
/// the value is sent, and when it is dropped without one (module doc's *How
/// an alert follows its sheet*). The alert therefore always resolves before
/// the sheet, whatever ended the sheet.
pub(crate) struct SheetSender {
    tx: Option<Sender<SheetOutcome>>,
}

impl SheetSender {
    fn new(tx: Sender<SheetOutcome>) -> Self {
        Self { tx: Some(tx) }
    }

    /// Cancel the alert over this sheet, then resolve the sheet with `value`
    /// — [`Sender::send`]'s contract otherwise, including its answer.
    #[cfg_attr(
        not(any(test, target_os = "android", target_os = "ios")),
        allow(dead_code)
    )]
    pub(crate) fn send(mut self, value: Result<SheetOutcome, PresentError>) -> bool {
        match self.tx.take() {
            Some(tx) => {
                cancel_alert_over(tx.generation());
                tx.send(value)
            }
            None => false,
        }
    }
}

impl Drop for SheetSender {
    /// Dropped unsent: the sheet ends without an outcome (the sender's
    /// fallback), and still takes its alert with it first.
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            cancel_alert_over(tx.generation());
            drop(tx);
        }
    }
}

/// The platform seam a sheet arm implements (selected by `cfg`, see the
/// module doc's *Platform arms*). Shares the generation guard and the
/// `oneshot` channel with [`AlertHost`] and has its own Busy slot; only the
/// platform half differs.
pub(crate) trait SheetHost {
    /// Present `spec` for presentation `generation`, resolving `tx` exactly
    /// once — later, from the platform's own callback — or return an error
    /// synchronously without having sent anything. Never blocks for the
    /// user's answer. `spec` has already passed [`SheetSpec::validate`].
    fn show_sheet(spec: SheetSpec, tx: SheetSender, generation: u64) -> Result<(), PresentError>;

    /// Take presentation `generation` down programmatically, resolving it
    /// [`SheetOutcome::Dismissed`]`(`[`DismissReason::Programmatic`]`)`. Must
    /// ignore a generation it is not presenting (the same race
    /// [`AlertHost::dismiss`] names).
    fn dismiss(generation: u64);

    /// Move presentation `generation` to `detent` (already validated as a
    /// [`Detent`]; membership in the spec's detents is the arm's check).
    /// Must ignore a generation it is not presenting.
    fn select_detent(generation: u64, detent: Detent);

    /// What dropping an accepted sheet's [`Presentation`] does beyond
    /// releasing its slot, called with its generation, for a sheet showing
    /// `spec`: `None` wherever the sheet can stay up until the user closes it.
    fn abandon_hook(_spec: &SheetSpec) -> Option<fn(u64)> {
        None
    }
}

/// `true` for the first caller of `flag`, `false` for every later one.
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
fn first_claim(flag: &AtomicBool) -> bool {
    !flag.swap(true, Ordering::Relaxed)
}

/// Log that a `kind` of presentation was requested where no native arm exists,
/// once per `warned` flag: each refusing arm holds its own, so a flow waiting
/// on an answer leaves one trace per kind per process. `call` names the
/// app-facing function whose request is refused.
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
fn warn_unsupported(warned: &AtomicBool, kind: &str, call: &str) {
    if first_claim(warned) {
        log::warn!(
            "frust-native-widgets: native {kind} is not available on this platform; {call} \
             resolves to PresentError::Unsupported"
        );
    }
}

/// The refusing sheet arm: a view sheet on every target without a native sheet
/// (everything but iOS/iPadOS and Android today — macOS, desktop
/// Linux/Windows, web), and in a build without `frust-api` every sheet. Every
/// request resolves [`PresentError::Unsupported`] on its first poll (the first
/// one per process also logs a warning), and nothing is ever live to dismiss
/// or move.
#[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
pub(crate) struct UnsupportedSheet;

impl SheetHost for UnsupportedSheet {
    fn show_sheet(
        _spec: SheetSpec,
        _tx: SheetSender,
        _generation: u64,
    ) -> Result<(), PresentError> {
        static WARNED: AtomicBool = AtomicBool::new(false);
        warn_unsupported(&WARNED, "sheet", "show_native_sheet");
        Err(PresentError::Unsupported)
    }

    fn dismiss(_generation: u64) {}

    fn select_detent(_generation: u64, _detent: Detent) {}
}

fn show_sheet_on<H: SheetHost>(spec: SheetSpec) -> Presentation<SheetOutcome> {
    if let Err(err) = spec.validate() {
        return Presentation::ready(Err(err));
    }
    let abandon = H::abandon_hook(&spec);
    let mut presentation = submit(Claim::Sheet, |tx, generation| {
        H::show_sheet(spec, SheetSender::new(tx), generation)
    });
    if presentation.handle.is_some() {
        presentation.abandon = abandon;
    }
    presentation
}

/// Which Busy slot `generation` holds, if either — the stale-handle filter
/// [`dismiss_on`] and [`dismiss_any_on`] apply, shared by the sheet handle's
/// calls. Released before the caller reaches the host, which may resolve
/// synchronously.
fn live_kind(generation: u64) -> Option<Kind> {
    lock_active().kind_of(generation)
}

fn dismiss_sheet_on<H: SheetHost>(handle: &SheetHandle) {
    if live_kind(handle.generation) == Some(Kind::Sheet) {
        H::dismiss(handle.generation);
    }
}

fn select_detent_on<H: SheetHost>(handle: &SheetHandle, detent: Detent) {
    if !detent.is_valid() {
        log::warn!(
            "frust-native-widgets: select_detent({detent:?}) ignored: a custom fraction must be \
             finite with 0 < f <= 1"
        );
        return;
    }
    if live_kind(handle.generation) == Some(Kind::Sheet) {
        H::select_detent(handle.generation, detent);
    }
}

/// Present a native sheet — see the module doc's *The contract*.
///
/// The returned [`Presentation`] resolves [`SheetOutcome`] once the user
/// (an action row, a swipe-down), [`SheetHandle::dismiss`] or the host going
/// away ends the sheet, or [`PresentError`]: `InvalidSpec` / `Busy` (a sheet
/// or an alert is live) / `Unsupported` on its first poll, or a later
/// `NoHost`/`Platform` from the arm.
///
/// On macOS, desktop Linux, Windows and web, with the `frust-api` feature,
/// there is no native sheet: it is drawn with Frust under the app's
/// `native_sheet_host` and resolves the same [`SheetOutcome`]s. While no host
/// is placed, or the placed one has `drawn_presentations(false)` (or without
/// the feature), the call resolves [`PresentError::Unsupported`]. [`Presentation::sheet_handle`] names it for
/// [`SheetHandle::select_detent`] and [`SheetHandle::dismiss`].
///
/// On iPad in regular width the system shows a centered form sheet and
/// ignores the detents (see [`Detent`]).
pub fn show_sheet(spec: SheetSpec) -> Presentation<SheetOutcome> {
    show_sheet_on::<SheetPlatformHost>(spec)
}

/// The integer codes the Android presenter and its arms share: the outcome
/// codes `FrustNativePresenter.kt` reports through its one
/// `nativeOnOutcome(generation, code, actionIndex)` callback and the action
/// role codes it reads — each mirrored verbatim by the Kotlin `OUTCOME_*` /
/// `ROLE_*` constants and pinned against drift by this module's tests — plus
/// the pure halves of the Android sheet arm (outcome decoding, the detent
/// mapping, the `showSheet` payload). Consumed by `android_alert`,
/// `android_sheet` and `android_host`; the iOS sheet arm reads only the
/// hosted-surface wait budget and the no-surface errors; on every other
/// target this module's own tests are the only reader.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub(crate) mod wire {
    use std::fmt::Write as _;

    use super::{
        ActionRole, AlertOutcome, Detent, DismissReason, PresentError, SheetOutcome, SheetSpec,
    };
    use crate::runtime::escape;

    /// The user chose the action at `actionIndex` (spec order).
    pub(crate) const OUTCOME_ACTION: i32 = 0;
    /// The user cancelled (back key, outside tap; a sheet's swipe-down).
    pub(crate) const OUTCOME_CANCELLED: i32 = 1;
    /// Programmatic dismissal.
    pub(crate) const OUTCOME_DISMISSED: i32 = 2;
    /// The hosting Activity was destroyed first.
    pub(crate) const OUTCOME_HOST_LOST: i32 = 3;
    /// No resumed Activity when the show actually ran.
    pub(crate) const OUTCOME_NO_HOST: i32 = 4;
    /// The show threw.
    pub(crate) const OUTCOME_FAILED: i32 = 5;
    /// **Not terminal**: the user settled a live sheet at the detent at
    /// `actionIndex` (spec order). `android_host` streams it to the sheet's
    /// [`SheetSpec::on_detent`] and leaves the presentation live.
    pub(crate) const OUTCOME_DETENT: i32 = 6;
    /// **Not terminal**: the user tapped the [`SheetSpec::on_row_tap`] row
    /// at `actionIndex` (spec order). `android_host` streams it to that row's
    /// listener and leaves the presentation live.
    pub(crate) const OUTCOME_ROW: i32 = 7;
    /// A toast's duration ran out (`super::toast::wire::toast_outcome`).
    pub(crate) const OUTCOME_TIMED_OUT: i32 = 8;
    /// A sheet whose body is a frust view could not place the body's hosted
    /// surface, so the presenter closed it (or never showed it);
    /// `actionIndex` is one of the `SURFACE_*` reasons below. Terminal:
    /// decoded as [`no_surface_error`].
    pub(crate) const OUTCOME_NO_SURFACE: i32 = 9;

    /// [`OUTCOME_NO_SURFACE`]'s reason: the app's frust shell serves no
    /// hosted surfaces (on Android no `dev.frust.FrustViewHost` for the
    /// Activity, on iOS no `FrustViewHost` class answering
    /// `acquireHostedSurface:`, or an embedding that predates hosted
    /// surfaces). Nothing was shown.
    pub(crate) const SURFACE_NO_SHELL: i32 = 0;
    /// [`OUTCOME_NO_SURFACE`]'s reason: the shell had not created the body's
    /// hosted surface view [`HOSTED_SURFACE_WAIT_MS`] after the sheet was
    /// shown. The sheet was closed.
    pub(crate) const SURFACE_TIMED_OUT: i32 = 1;
    /// How long a sheet arm waits for the body's hosted surface view to
    /// exist, retrying about once per display frame — mirrored by the Kotlin
    /// `HOSTED_SURFACE_WAIT_MS`, and the iOS arm's bound too.
    pub(crate) const HOSTED_SURFACE_WAIT_MS: u32 = 2000;

    /// The error an [`OUTCOME_NO_SURFACE`] report with `reason` resolves a
    /// sheet with; also what the Android and iOS arms refuse a view sheet
    /// with when the shell serves no hosted surfaces ([`SURFACE_NO_SHELL`]).
    /// Names no platform: both arms resolve through it.
    pub(crate) fn no_surface_error(reason: i32) -> PresentError {
        PresentError::Platform(match reason {
            SURFACE_NO_SHELL => "the sheet's frust body has no surface: this app's frust shell \
                                 serves no hosted surfaces (its FrustViewHost is missing or \
                                 predates them)"
                .to_string(),
            SURFACE_TIMED_OUT => format!(
                "the sheet's frust body has no surface: the shell did not create its hosted \
                 surface view within {HOSTED_SURFACE_WAIT_MS} ms, so the sheet was closed"
            ),
            other => format!("the sheet's frust body has no surface (reason {other})"),
        })
    }

    /// An action's [`ActionRole::Default`] wire code.
    pub(crate) const ROLE_DEFAULT: i32 = 0;
    /// An action's [`ActionRole::Cancel`] wire code.
    pub(crate) const ROLE_CANCEL: i32 = 1;
    /// An action's [`ActionRole::Destructive`] wire code.
    pub(crate) const ROLE_DESTRUCTIVE: i32 = 2;

    /// `role`'s `ROLE_*` code.
    pub(crate) fn role_code(role: ActionRole) -> i32 {
        match role {
            ActionRole::Default => ROLE_DEFAULT,
            ActionRole::Cancel => ROLE_CANCEL,
            ActionRole::Destructive => ROLE_DESTRUCTIVE,
        }
    }

    /// The id of the action at `action_index` in `action_ids` (spec order).
    fn action_id(action_index: i32, action_ids: &[String]) -> Result<String, PresentError> {
        usize::try_from(action_index)
            .ok()
            .and_then(|index| action_ids.get(index))
            .cloned()
            .ok_or_else(|| {
                PresentError::Platform(format!(
                    "action index {action_index} out of range for {} actions",
                    action_ids.len()
                ))
            })
    }

    /// The error every code without a terminal meaning decodes to.
    fn unknown(code: i32) -> PresentError {
        PresentError::Platform(format!("unknown presenter outcome code {code}"))
    }

    /// Map one `nativeOnOutcome` report onto an alert's result, reading the
    /// chosen action's id out of `action_ids` (the spec's ids, in order).
    pub(crate) fn alert_outcome(
        code: i32,
        action_index: i32,
        action_ids: &[String],
    ) -> Result<AlertOutcome, PresentError> {
        match code {
            OUTCOME_ACTION => action_id(action_index, action_ids).map(AlertOutcome::Action),
            OUTCOME_CANCELLED => Ok(AlertOutcome::Cancelled),
            OUTCOME_DISMISSED => Ok(AlertOutcome::Dismissed),
            OUTCOME_HOST_LOST => Ok(AlertOutcome::HostLost),
            OUTCOME_NO_HOST => Err(PresentError::NoHost),
            OUTCOME_FAILED => Err(PresentError::Platform(
                "the presenter failed to show the alert".to_string(),
            )),
            other => Err(unknown(other)),
        }
    }

    /// Map one terminal `nativeOnOutcome` report onto a sheet's result: a
    /// cancel is the user's dismissal, a dismissal the programmatic one.
    /// [`OUTCOME_DETENT`] and [`OUTCOME_ROW`] are never terminal
    /// (`android_host` intercepts them), so they decode as unknown here.
    pub(crate) fn sheet_outcome(
        code: i32,
        action_index: i32,
        action_ids: &[String],
    ) -> Result<SheetOutcome, PresentError> {
        match code {
            OUTCOME_ACTION => action_id(action_index, action_ids).map(SheetOutcome::Action),
            OUTCOME_CANCELLED => Ok(SheetOutcome::Dismissed(DismissReason::User)),
            OUTCOME_DISMISSED => Ok(SheetOutcome::Dismissed(DismissReason::Programmatic)),
            OUTCOME_HOST_LOST => Ok(SheetOutcome::HostLost),
            OUTCOME_NO_HOST => Err(PresentError::NoHost),
            OUTCOME_FAILED => Err(PresentError::Platform(
                "the presenter failed to show the sheet".to_string(),
            )),
            OUTCOME_NO_SURFACE => Err(no_surface_error(action_index)),
            other => Err(unknown(other)),
        }
    }

    /// The detent an [`OUTCOME_DETENT`] report names — `None` out of range.
    pub(crate) fn detent_at(index: i32, detents: &[Detent]) -> Option<Detent> {
        usize::try_from(index)
            .ok()
            .and_then(|index| detents.get(index))
            .copied()
    }

    /// Where a [`Detent`] rests on Material's `BottomSheetBehavior`.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) enum SheetState {
        /// `STATE_HALF_EXPANDED` at this `halfExpandedRatio`.
        Half(f64),
        /// `STATE_EXPANDED`: the full-height sheet.
        Full,
    }

    /// [`Detent::Medium`]'s `halfExpandedRatio`.
    pub(crate) const MEDIUM_RATIO: f64 = 0.5;
    /// The bounds a half ratio is clamped into: Material refuses a ratio
    /// outside the open interval `(0, 1)`, and the Kotlin side narrows it to
    /// a `Float`, which rounds a fraction just below `1` up to it.
    pub(crate) const HALF_RATIO_MIN: f64 = 0.01;
    pub(crate) const HALF_RATIO_MAX: f64 = 0.99;

    /// The detent mapping: `Medium` and `Content` are half expanded at
    /// [`MEDIUM_RATIO`],
    /// `Large` fully expanded, and `Custom(f)` half expanded at `f` clamped
    /// into Material's `(0, 1)` rule — except `f >= 1`, the full height,
    /// which is `Large`'s state.
    pub(crate) fn sheet_state(detent: Detent) -> SheetState {
        match detent {
            // Material has no content-sized half state, so `Content` behaves
            // as `Medium` does.
            Detent::Medium | Detent::Content => SheetState::Half(MEDIUM_RATIO),
            Detent::Large => SheetState::Full,
            Detent::Custom(fraction) if fraction >= 1.0 => SheetState::Full,
            Detent::Custom(fraction) => {
                SheetState::Half(fraction.clamp(HALF_RATIO_MIN, HALF_RATIO_MAX))
            }
        }
    }

    /// The index of the detent a sheet opens at: [`SheetSpec::selected`],
    /// else the smallest — the lowest half ratio, or the first full-height
    /// detent when none is a half one. `0` for a spec without detents
    /// (refused by validation before this is reached).
    pub(crate) fn initial_detent(spec: &SheetSpec) -> usize {
        if let Some(index) = spec
            .selected
            .and_then(|selected| spec.detents.iter().position(|d| *d == selected))
        {
            return index;
        }
        let height = |detent: &Detent| match sheet_state(*detent) {
            SheetState::Half(ratio) => ratio,
            SheetState::Full => 1.0,
        };
        spec.detents
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| height(a).total_cmp(&height(b)))
            .map_or(0, |(index, _)| index)
    }

    /// `showSheet`'s `specJson`: one flat object (the chrome wire's shape),
    /// every key always present except `action{i}Event` (written `true` only
    /// for an [`SheetSpec::on_row_tap`] row), `cornerRadius`, `tint` and
    /// `dark`, which are omitted for `None`, and `hostedSurface`: the
    /// hosted-surface id (a number) of a sheet whose body is a frust view,
    /// absent for a plain sheet. The image travels beside it as bytes.
    pub(crate) fn sheet_json(spec: &SheetSpec) -> String {
        let content = &spec.content;
        let mut out = String::from("{");
        let mut put = |key: &str, value: &str| {
            if out.len() > 1 {
                out.push(',');
            }
            let _ = write!(out, "\"{key}\":{value}");
        };
        let text = |value: Option<&str>| format!("\"{}\"", escape(value.unwrap_or_default()));
        put("title", &text(content.title.as_deref()));
        put("message", &text(content.message.as_deref()));
        put("actionCount", &content.actions.len().to_string());
        for (i, action) in content.actions.iter().enumerate() {
            put(&format!("action{i}Label"), &text(Some(&action.label)));
            put(
                &format!("action{i}Role"),
                &role_code(action.role).to_string(),
            );
            if spec.row_listener(i).is_some() {
                put(&format!("action{i}Event"), "true");
            }
        }
        put("detentCount", &spec.detents.len().to_string());
        for (i, detent) in spec.detents.iter().enumerate() {
            let (full, ratio) = match sheet_state(*detent) {
                SheetState::Half(ratio) => (false, ratio),
                SheetState::Full => (true, 1.0),
            };
            put(&format!("detent{i}Full"), &full.to_string());
            put(&format!("detent{i}Ratio"), &ratio.to_string());
        }
        put("selected", &initial_detent(spec).to_string());
        put("grabber", &spec.grabber.to_string());
        put("dismissible", &spec.dismissible.to_string());
        if let Some(radius) = spec.corner_radius {
            put("cornerRadius", &radius.to_string());
        }
        if let Some(tint) = spec.tint {
            put("tint", &tint.to_string());
        }
        if let Some(dark) = spec.dark {
            put("dark", &dark.to_string());
        }
        if let Some(background) = spec.background {
            put("background", &background.to_string());
        }
        if let Some(surface) = spec.hosted_surface {
            put("hostedSurface", &surface.to_string());
        }
        out.push('}');
        out
    }
}

/// The attach and release order of a sheet body drawn on the shell's hosted
/// surface view, as the iOS sheet arm drives it (`apple_sheet`'s *A frust
/// body*): admitted only when the shell serves hosted surfaces, attached once
/// the view exists, closed once [`wire::HOSTED_SURFACE_WAIT_MS`] passes
/// without one, and handed back exactly once, before the outcome. Pure, so
/// its rules run under `cargo test` on any host; the UIKit half cannot.
#[cfg_attr(not(any(test, target_os = "ios")), allow(dead_code))]
pub(crate) mod hosted_body {
    use std::time::{Duration, Instant};

    use super::{PresentError, wire};

    /// How often the arm asks the shell for the body's view while waiting:
    /// about one display frame.
    pub(crate) const RETRY_INTERVAL: Duration = Duration::from_millis(16);

    /// How long the arm waits for the body's view before it closes the sheet.
    pub(crate) fn wait_budget() -> Duration {
        Duration::from_millis(u64::from(wire::HOSTED_SURFACE_WAIT_MS))
    }

    /// Whether a sheet may be presented: a plain sheet always (the shell is
    /// never asked), a sheet with a frust body only when
    /// `shell_hosts_surfaces` says the shell serves hosted surfaces.
    pub(crate) fn admit(
        has_body: bool,
        shell_hosts_surfaces: impl FnOnce() -> bool,
    ) -> Result<(), PresentError> {
        if has_body && !shell_hosts_surfaces() {
            return Err(wire::no_surface_error(wire::SURFACE_NO_SHELL));
        }
        Ok(())
    }

    /// Where a body's view stands.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum BodyState {
        /// Not attached yet; the arm keeps asking.
        Waiting,
        /// Placed in the sheet; owed one release.
        Attached,
        /// The sheet ended: nothing more is attached or released.
        Released,
    }

    /// What one [`BodyLink::tick`] asks the arm to do.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum BodyTick<V> {
        /// Place this view in the sheet.
        Attach(V),
        /// Ask again after [`RETRY_INTERVAL`].
        Retry,
        /// The wait budget is spent: close the sheet with
        /// [`wire::SURFACE_TIMED_OUT`]. The link stays waiting, so an arm
        /// that must defer the close (the sheet is mid-swipe) asks again.
        TimedOut,
        /// Nothing to do: attached, ended, or never presented.
        Stop,
    }

    /// One sheet's body link: its state and when its sheet was presented.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct BodyLink {
        state: BodyState,
        presented: Option<Instant>,
    }

    impl BodyLink {
        /// A link waiting for a sheet not presented yet.
        pub(crate) const fn new() -> Self {
            Self {
                state: BodyState::Waiting,
                presented: None,
            }
        }

        #[cfg(test)]
        fn state(&self) -> BodyState {
            self.state
        }

        /// The sheet was presented at `now`: the wait budget runs from here.
        /// Only the first call counts.
        pub(crate) fn presented(&mut self, now: Instant) {
            self.presented.get_or_insert(now);
        }

        /// One retry at `now`. `acquire` asks the shell for the view and is
        /// called only while waiting on a presented sheet, so an attached or
        /// ended body never takes the view out of wherever it is.
        pub(crate) fn tick<V>(
            &mut self,
            now: Instant,
            acquire: impl FnOnce() -> Option<V>,
        ) -> BodyTick<V> {
            let (BodyState::Waiting, Some(since)) = (self.state, self.presented) else {
                return BodyTick::Stop;
            };
            if let Some(view) = acquire() {
                self.state = BodyState::Attached;
                return BodyTick::Attach(view);
            }
            if now.saturating_duration_since(since) >= wait_budget() {
                BodyTick::TimedOut
            } else {
                BodyTick::Retry
            }
        }

        /// The sheet ended: `true` when the view is attached and must be
        /// handed back now, before the outcome. Every later call, and every
        /// later [`Self::tick`], does nothing.
        pub(crate) fn release(&mut self) -> bool {
            let attached = self.state == BodyState::Attached;
            self.state = BodyState::Released;
            attached
        }
    }

    #[cfg(test)]
    mod tests {
        use std::cell::Cell;

        use super::*;

        /// An `acquire` that counts its calls and answers `view`.
        fn counted(calls: &Cell<u32>, view: Option<u8>) -> impl FnOnce() -> Option<u8> + '_ {
            move || {
                calls.set(calls.get() + 1);
                view
            }
        }

        #[test]
        fn a_plain_sheet_never_asks_the_shell() {
            let asked = Cell::new(false);
            let probe = || {
                asked.set(true);
                false
            };
            assert_eq!(admit(false, probe), Ok(()));
            assert!(!asked.get(), "no behaviour change for a plain sheet");
        }

        #[test]
        fn a_body_needs_a_shell_serving_hosted_surfaces() {
            assert_eq!(admit(true, || true), Ok(()));
            assert_eq!(
                admit(true, || false),
                Err(wire::no_surface_error(wire::SURFACE_NO_SHELL))
            );
        }

        #[test]
        fn the_no_surface_errors_name_no_platform() {
            let Err(PresentError::Platform(no_shell)) = admit(true, || false) else {
                panic!("a platform error");
            };
            assert!(no_shell.contains("serves no hosted surfaces"), "{no_shell}");
            assert!(no_shell.contains("FrustViewHost"), "{no_shell}");
            let PresentError::Platform(timed_out) = wire::no_surface_error(wire::SURFACE_TIMED_OUT)
            else {
                panic!("a platform error");
            };
            assert!(timed_out.contains("2000 ms"), "{timed_out}");
            for message in [&no_shell, &timed_out] {
                assert!(!message.contains("Android"), "{message}");
                assert!(!message.contains("iOS"), "{message}");
            }
        }

        #[test]
        fn the_wait_budget_is_the_wire_bound_and_spans_many_retries() {
            assert_eq!(wait_budget(), Duration::from_millis(2000));
            assert!(wait_budget() >= RETRY_INTERVAL * 100);
        }

        #[test]
        fn nothing_is_acquired_before_the_sheet_is_presented() {
            let calls = Cell::new(0);
            let mut link = BodyLink::new();
            assert_eq!(
                link.tick(Instant::now(), counted(&calls, Some(1))),
                BodyTick::Stop
            );
            assert_eq!(calls.get(), 0);
            assert_eq!(link.state(), BodyState::Waiting);
        }

        #[test]
        fn a_presented_sheet_retries_until_the_view_exists_then_stops_asking() {
            let start = Instant::now();
            let calls = Cell::new(0);
            let mut link = BodyLink::new();
            link.presented(start);
            let early = start + RETRY_INTERVAL;
            assert_eq!(link.tick(early, counted(&calls, None)), BodyTick::Retry);
            assert_eq!(
                link.tick(early + RETRY_INTERVAL, counted(&calls, Some(7))),
                BodyTick::Attach(7)
            );
            assert_eq!(link.state(), BodyState::Attached);
            assert_eq!(
                link.tick(early + RETRY_INTERVAL * 2, counted(&calls, Some(8))),
                BodyTick::Stop,
                "an attached view is never acquired again"
            );
            assert_eq!(calls.get(), 2);
        }

        #[test]
        fn the_wait_runs_from_the_first_presentation_and_times_out_at_the_budget() {
            let start = Instant::now();
            let mut link = BodyLink::new();
            link.presented(start);
            link.presented(start + wait_budget());
            let just_before = start + wait_budget() - Duration::from_millis(1);
            assert_eq!(link.tick(just_before, || None::<u8>), BodyTick::Retry);
            assert_eq!(
                link.tick(start + wait_budget(), || None::<u8>),
                BodyTick::TimedOut
            );
            assert_eq!(
                link.state(),
                BodyState::Waiting,
                "a deferred close asks again"
            );
            assert_eq!(
                link.tick(start + wait_budget() * 2, || Some(3u8)),
                BodyTick::Attach(3),
                "a view found while the close is deferred is still placed"
            );
        }

        #[test]
        fn an_attached_view_is_released_exactly_once() {
            let mut link = BodyLink::new();
            link.presented(Instant::now());
            assert_eq!(link.tick(Instant::now(), || Some(())), BodyTick::Attach(()));
            assert!(link.release(), "handed back before the outcome");
            assert!(!link.release(), "only once");
            assert_eq!(link.state(), BodyState::Released);
        }

        #[test]
        fn a_sheet_ending_while_waiting_releases_nothing_and_stops_the_retries() {
            let calls = Cell::new(0);
            let mut link = BodyLink::new();
            link.presented(Instant::now());
            assert!(!link.release(), "nothing was attached");
            assert_eq!(
                link.tick(Instant::now(), counted(&calls, Some(1))),
                BodyTick::Stop
            );
            assert_eq!(calls.get(), 0, "a pending retry attaches nothing");
        }
    }
}

/// Test seams shared with other modules' host tests (the `api` layer's
/// adapter tests): a presentation whose sender the test holds, and the
/// process-wide Busy slot held for the duration of a closure. Every test in
/// this crate that touches [`ACTIVE`] serializes on
/// [`serialize`](test_support::serialize).
#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard};

    use super::{
        ActiveSlot, AlertSlot, Presentation, Sender, claim_clock, lock_active, next_generation,
        oneshot,
    };

    /// Serializes every test that touches [`super::ACTIVE`] — one
    /// process-global slot, and `#[test]`s run on parallel threads.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Hold [`TEST_LOCK`], recovering from a test that panicked holding it.
    pub(crate) fn serialize() -> MutexGuard<'static, ()> {
        TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// An accepted-looking presentation and the sender that resolves it,
    /// under a generation nothing is ever live under — so neither half
    /// touches the Busy slot.
    #[cfg_attr(not(feature = "frust-api"), allow(dead_code))]
    pub(crate) fn pending_pair<T>() -> (Sender<T>, Presentation<T>) {
        let (tx, rx) = oneshot::channel(u64::MAX);
        (tx, Presentation::pending(rx, u64::MAX))
    }

    /// A fresh claim, as [`super::submit`] makes one.
    fn claim() -> ActiveSlot {
        ActiveSlot {
            generation: next_generation(),
            claimed_at: claim_clock(),
        }
    }

    /// Free both Busy slots.
    fn free_both() {
        let mut slots = lock_active();
        slots.alert = None;
        slots.sheet = None;
    }

    /// Run `f` with the alert slot held by some other presentation — so
    /// every request, alert or sheet, is refused `Busy` — freeing it
    /// afterwards; serialized on [`TEST_LOCK`].
    #[cfg_attr(not(feature = "frust-api"), allow(dead_code))]
    pub(crate) fn with_slot_held<R>(f: impl FnOnce() -> R) -> R {
        let _guard = serialize();
        free_both();
        lock_active().alert = Some(AlertSlot {
            slot: claim(),
            over_sheet: None,
            cancel: |_| {},
        });
        let result = f();
        free_both();
        result
    }

    /// Run `f` with the sheet slot held by some other presentation — so a
    /// sheet is refused `Busy` and an alert is accepted over it — freeing
    /// both slots afterwards; serialized on [`TEST_LOCK`].
    #[cfg_attr(
        any(
            not(feature = "frust-api"),
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ),
        allow(dead_code)
    )]
    pub(crate) fn with_sheet_held<R>(f: impl FnOnce() -> R) -> R {
        let _guard = serialize();
        free_both();
        lock_active().sheet = Some(claim());
        let result = f();
        free_both();
        result
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::atomic::Ordering as AtomicOrdering;
    use std::task::Waker;

    use super::oneshot::tests::counting_waker;
    use super::*;

    /// A scripted stand-in host: what `show_alert` should do, the one live
    /// sender it holds, and a record of every call.
    #[derive(Default)]
    struct FakeState {
        refuse: Option<PresentError>,
        live: Option<(u64, Sender<AlertOutcome>)>,
        shown: Vec<AlertSpec>,
        dismissed: Vec<u64>,
        cancelled: Vec<u64>,
    }

    thread_local! {
        static FAKE: RefCell<FakeState> = RefCell::new(FakeState::default());
    }

    struct FakeHost;

    impl AlertHost for FakeHost {
        fn show_alert(
            spec: AlertSpec,
            tx: Sender<AlertOutcome>,
            generation: u64,
        ) -> Result<(), PresentError> {
            FAKE.with(|fake| {
                let mut fake = fake.borrow_mut();
                fake.shown.push(spec);
                if let Some(err) = fake.refuse.clone() {
                    return Err(err);
                }
                fake.live = Some((generation, tx));
                Ok(())
            })
        }

        fn dismiss(generation: u64) {
            let taken = FAKE.with(|fake| {
                let mut fake = fake.borrow_mut();
                fake.dismissed.push(generation);
                match &fake.live {
                    Some((live, _)) if *live == generation => fake.live.take(),
                    _ => None,
                }
            });
            // Resolved outside the borrow, like a real arm resolving outside
            // its own lock.
            if let Some((_, tx)) = taken {
                tx.send(Ok(AlertOutcome::Dismissed));
            }
        }

        fn cancel(generation: u64) {
            let taken = FAKE.with(|fake| {
                let mut fake = fake.borrow_mut();
                fake.cancelled.push(generation);
                match &fake.live {
                    Some((live, _)) if *live == generation => fake.live.take(),
                    _ => None,
                }
            });
            if let Some((_, tx)) = taken {
                tx.send(Ok(AlertOutcome::Cancelled));
            }
        }
    }

    /// The platform delivering `outcome` for whatever is live on the fake —
    /// `false` when nothing is (a duplicate or stale callback).
    fn platform_resolves(outcome: Result<AlertOutcome, PresentError>) -> bool {
        match FAKE.with(|fake| fake.borrow_mut().live.take()) {
            Some((_, tx)) => {
                tx.send(outcome);
                true
            }
            None => false,
        }
    }

    /// Run `f` holding `test_support`'s lock, with [`ACTIVE`] and the fake
    /// reset before and after.
    fn isolated<R>(f: impl FnOnce() -> R) -> R {
        let _guard = test_support::serialize();
        let reset = || {
            let mut slots = lock_active();
            slots.alert = None;
            slots.sheet = None;
            drop(slots);
            FAKE.with(|fake| *fake.borrow_mut() = FakeState::default());
        };
        reset();
        let result = f();
        reset();
        result
    }

    fn poll_with<T>(
        presentation: &mut Presentation<T>,
        waker: &Waker,
    ) -> Poll<Result<T, PresentError>> {
        let mut cx = Context::from_waker(waker);
        Pin::new(presentation).poll(&mut cx)
    }

    pub(super) fn poll_once<T>(
        presentation: &mut Presentation<T>,
    ) -> Poll<Result<T, PresentError>> {
        poll_with(presentation, &counting_waker().0)
    }

    fn two_button_spec() -> AlertSpec {
        AlertSpec::new("Delete draft?", "This cannot be undone.")
            .with_action("keep", "Keep", ActionRole::Cancel)
            .with_action("delete", "Delete", ActionRole::Destructive)
    }

    #[test]
    fn the_outcome_is_delivered_exactly_once() {
        isolated(|| {
            let mut presentation = show_alert_on::<FakeHost>(two_button_spec());
            assert!(presentation.handle().is_some());

            let (waker, woken) = counting_waker();
            assert_eq!(poll_with(&mut presentation, &waker), Poll::Pending);

            assert!(platform_resolves(Ok(AlertOutcome::Action("delete".into()))));
            assert_eq!(woken.load(AtomicOrdering::SeqCst), 1);
            // The sender was consumed by that first delivery: a duplicate
            // platform callback has nothing left to resolve.
            assert!(!platform_resolves(Ok(AlertOutcome::Cancelled)));

            assert_eq!(
                poll_with(&mut presentation, &waker),
                Poll::Ready(Ok(AlertOutcome::Action("delete".into())))
            );
            assert_eq!(poll_with(&mut presentation, &waker), Poll::Pending);
            assert_eq!(woken.load(AtomicOrdering::SeqCst), 1);
        });
    }

    #[test]
    fn a_second_show_while_one_is_live_is_busy() {
        isolated(|| {
            let mut first = show_alert_on::<FakeHost>(two_button_spec());
            let mut second = show_alert_on::<FakeHost>(two_button_spec());

            assert_eq!(second.handle(), None);
            assert_eq!(poll_once(&mut second), Poll::Ready(Err(PresentError::Busy)));
            assert_eq!(
                FAKE.with(|fake| fake.borrow().shown.len()),
                1,
                "a Busy request must never reach the host"
            );
            // The refused request did not disturb the live one.
            assert_eq!(poll_once(&mut first), Poll::Pending);
            assert!(platform_resolves(Ok(AlertOutcome::Cancelled)));
            assert_eq!(
                poll_once(&mut first),
                Poll::Ready(Ok(AlertOutcome::Cancelled))
            );
        });
    }

    #[test]
    fn a_busy_refusal_reports_the_live_generation() {
        isolated(|| {
            let first = show_alert_on::<FakeHost>(two_button_spec());
            let first_generation = first.handle().expect("accepted").generation;

            let mut second = show_alert_on::<FakeHost>(two_button_spec());
            assert_eq!(poll_once(&mut second), Poll::Ready(Err(PresentError::Busy)));

            let (generation, age) = live_since().expect("the first presentation is still live");
            assert_eq!(generation, first_generation);
            // Just claimed, well under any real hang (age is available on native targets).
            if let Some(duration) = age {
                assert!(duration < std::time::Duration::from_secs(5));
            }

            drop(first);
        });
    }

    #[test]
    fn a_busy_refusal_message_is_formatted_with_and_without_age() {
        // Test with age (Some case).
        let age_some = Some(std::time::Duration::from_secs_f64(1.5));
        let msg_with_age = busy_refusal_message(42, age_some);
        assert!(msg_with_age.contains("42"), "message includes generation");
        assert!(msg_with_age.contains("1.5"), "message includes age");
        assert!(
            msg_with_age.contains("has been live for"),
            "message includes time phrase"
        );
        assert!(
            !msg_with_age.contains("unavailable"),
            "message does not say unavailable"
        );

        // Test without age (None case).
        let msg_no_age = busy_refusal_message(43, None);
        assert!(msg_no_age.contains("43"), "message includes generation");
        assert!(
            msg_no_age.contains("age unavailable on this target"),
            "message explains no age"
        );
        assert!(
            msg_no_age.contains("has been live for"),
            "message includes time phrase"
        );
    }

    #[test]
    fn the_slot_is_free_again_once_the_outcome_is_sent() {
        isolated(|| {
            let first = show_alert_on::<FakeHost>(two_button_spec());
            assert!(platform_resolves(Ok(AlertOutcome::Cancelled)));
            // `first` is still held (not even polled): the send alone freed
            // the slot, so a continuation may present again at once.
            let mut next = show_alert_on::<FakeHost>(two_button_spec());
            assert!(next.handle().is_some());
            assert_eq!(poll_once(&mut next), Poll::Pending);
            drop(first);
        });
    }

    #[test]
    fn dismiss_resolves_dismissed_once() {
        isolated(|| {
            let mut presentation = show_alert_on::<FakeHost>(two_button_spec());
            let handle = presentation.handle().expect("accepted");

            dismiss_on::<FakeHost>(&handle);
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(AlertOutcome::Dismissed))
            );

            // Now stale: filtered before it reaches the host at all.
            dismiss_on::<FakeHost>(&handle);
            assert_eq!(
                FAKE.with(|fake| fake.borrow().dismissed.clone()),
                vec![handle.generation]
            );
            assert_eq!(poll_once(&mut presentation), Poll::Pending);
        });
    }

    #[test]
    fn a_late_dismiss_for_an_old_generation_is_ignored() {
        isolated(|| {
            let old = show_alert_on::<FakeHost>(two_button_spec());
            let old_handle = old.handle().expect("accepted");
            assert!(platform_resolves(Ok(AlertOutcome::Action("keep".into()))));
            drop(old);

            let mut current = show_alert_on::<FakeHost>(two_button_spec());
            let current_handle = current.handle().expect("accepted");
            assert_ne!(old_handle, current_handle);

            dismiss_on::<FakeHost>(&old_handle);
            assert!(FAKE.with(|fake| fake.borrow().dismissed.is_empty()));
            assert_eq!(poll_once(&mut current), Poll::Pending);

            // Even a host asked directly with the old generation (the race
            // the trait doc names) leaves the live presentation alone.
            FakeHost::dismiss(old_handle.generation);
            assert_eq!(poll_once(&mut current), Poll::Pending);

            dismiss_on::<FakeHost>(&current_handle);
            assert_eq!(
                poll_once(&mut current),
                Poll::Ready(Ok(AlertOutcome::Dismissed))
            );
        });
    }

    #[test]
    fn host_lost_resolves_and_frees_the_slot() {
        isolated(|| {
            let mut presentation = show_alert_on::<FakeHost>(two_button_spec());
            let handle = presentation.handle().expect("accepted");

            assert!(platform_resolves(Ok(AlertOutcome::HostLost)));
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(AlertOutcome::HostLost))
            );
            assert!(live_since().is_none());

            // A dismiss arriving after the host is gone is stale.
            dismiss_on::<FakeHost>(&handle);
            assert!(FAKE.with(|fake| fake.borrow().dismissed.is_empty()));
        });
    }

    #[test]
    fn dropping_the_presentation_releases_the_guard() {
        isolated(|| {
            let abandoned = show_alert_on::<FakeHost>(two_button_spec());
            drop(abandoned);
            assert!(live_since().is_none());

            // The abandoned alert is still up on the platform; its eventual
            // answer arrives after a newer presentation took the slot.
            let stale_sender = FAKE.with(|fake| fake.borrow_mut().live.take());
            let mut current = show_alert_on::<FakeHost>(two_button_spec());
            let (_, stale_tx) = stale_sender.expect("the fake held the first sender");
            assert!(!stale_tx.send(Ok(AlertOutcome::Cancelled)), "discarded");

            assert_eq!(poll_once(&mut current), Poll::Pending);
            assert_eq!(
                live_since().map(|(generation, _)| generation),
                current.handle().map(|h| h.generation)
            );
        });
    }

    #[test]
    fn a_host_refusal_resolves_the_error_and_frees_the_slot() {
        isolated(|| {
            FAKE.with(|fake| fake.borrow_mut().refuse = Some(PresentError::NoHost));
            let mut refused = show_alert_on::<FakeHost>(two_button_spec());
            assert_eq!(refused.handle(), None);
            assert_eq!(
                poll_once(&mut refused),
                Poll::Ready(Err(PresentError::NoHost))
            );
            assert!(live_since().is_none());
        });
    }

    #[test]
    fn an_arm_dropping_its_sender_resolves_platform_and_frees_the_slot() {
        isolated(|| {
            let mut presentation = show_alert_on::<FakeHost>(two_button_spec());
            drop(FAKE.with(|fake| fake.borrow_mut().live.take()));
            assert!(live_since().is_none());
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Err(PresentError::Platform(
                    oneshot::DROPPED_WITHOUT_OUTCOME.to_string()
                )))
            );
        });
    }

    #[test]
    fn an_invalid_spec_is_refused_before_claiming_the_slot() {
        isolated(|| {
            let zero_actions = AlertSpec::new("t", "m");
            let four = AlertSpec::new("t", "m")
                .with_action("a", "A", ActionRole::Default)
                .with_action("b", "B", ActionRole::Default)
                .with_action("c", "C", ActionRole::Default)
                .with_action("d", "D", ActionRole::Default);
            let duplicate = AlertSpec::new("t", "m")
                .with_action("a", "A", ActionRole::Default)
                .with_action("a", "Again", ActionRole::Default);
            let empty_id = AlertSpec::new("t", "m").with_action("", "A", ActionRole::Default);
            let two_cancels = AlertSpec::new("t", "m")
                .with_action("a", "A", ActionRole::Cancel)
                .with_action("b", "B", ActionRole::Cancel);
            // One action so this fixture pins the anchor rule specifically,
            // not the (now earlier-checked) zero-action rule above.
            let mut bad_anchor =
                AlertSpec::new("t", "m").with_action("a", "A", ActionRole::Default);
            bad_anchor.style = AlertStyle::ActionSheet;
            bad_anchor.anchor = Some(AnchorRect {
                x: f64::NAN,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            });
            let mut negative_anchor = bad_anchor.clone();
            negative_anchor.anchor = Some(AnchorRect {
                x: 0.0,
                y: 0.0,
                width: -1.0,
                height: 10.0,
            });

            for spec in [
                zero_actions,
                four,
                duplicate,
                empty_id,
                two_cancels,
                bad_anchor,
                negative_anchor,
            ] {
                let mut presentation = show_alert_on::<FakeHost>(spec.clone());
                assert!(
                    matches!(
                        poll_once(&mut presentation),
                        Poll::Ready(Err(PresentError::InvalidSpec(_)))
                    ),
                    "{spec:?} should be refused"
                );
                assert!(live_since().is_none());
            }
            assert!(FAKE.with(|fake| fake.borrow().shown.is_empty()));
        });
    }

    #[test]
    fn a_refusal_is_taken_once_and_an_accepted_request_has_none() {
        isolated(|| {
            let mut accepted = show_alert_on::<FakeHost>(two_button_spec());
            assert_eq!(accepted.take_refusal(), None);
            assert_eq!(poll_once(&mut accepted), Poll::Pending);

            let mut busy = show_alert_on::<FakeHost>(two_button_spec());
            assert_eq!(busy.take_refusal(), Some(PresentError::Busy));
            assert_eq!(busy.take_refusal(), None);
            assert_eq!(poll_once(&mut busy), Poll::Pending);
        });
    }

    #[test]
    fn a_valid_spec_passes() {
        let mut sheet = two_button_spec().with_action("share", "Share", ActionRole::Default);
        sheet.style = AlertStyle::ActionSheet;
        sheet.anchor = Some(AnchorRect {
            x: 10.0,
            y: 20.0,
            width: 0.0,
            height: 0.0,
        });
        assert_eq!(sheet.validate(), Ok(()));
        assert_eq!(
            AlertSpec::new("", "")
                .with_action("a", "A", ActionRole::Default)
                .validate(),
            Ok(())
        );
    }

    #[test]
    fn a_zero_action_spec_is_rejected() {
        assert_eq!(
            AlertSpec::new("t", "m").validate(),
            Err(PresentError::InvalidSpec(
                "an alert needs at least one action".to_string()
            ))
        );
    }

    #[test]
    fn generations_are_never_zero_and_always_fresh() {
        let a = next_generation();
        let b = next_generation();
        assert_ne!(a, 0);
        assert_ne!(b, 0);
        assert_ne!(a, b);
    }

    #[test]
    fn the_wire_table_maps_every_code() {
        let ids = ["keep".to_string(), "delete".to_string()];
        assert_eq!(
            wire::alert_outcome(wire::OUTCOME_ACTION, 1, &ids),
            Ok(AlertOutcome::Action("delete".into()))
        );
        assert!(matches!(
            wire::alert_outcome(wire::OUTCOME_ACTION, 2, &ids),
            Err(PresentError::Platform(_))
        ));
        assert!(matches!(
            wire::alert_outcome(wire::OUTCOME_ACTION, -1, &ids),
            Err(PresentError::Platform(_))
        ));
        assert_eq!(
            wire::alert_outcome(wire::OUTCOME_CANCELLED, -1, &ids),
            Ok(AlertOutcome::Cancelled)
        );
        assert_eq!(
            wire::alert_outcome(wire::OUTCOME_DISMISSED, -1, &ids),
            Ok(AlertOutcome::Dismissed)
        );
        assert_eq!(
            wire::alert_outcome(wire::OUTCOME_HOST_LOST, -1, &ids),
            Ok(AlertOutcome::HostLost)
        );
        assert_eq!(
            wire::alert_outcome(wire::OUTCOME_NO_HOST, -1, &ids),
            Err(PresentError::NoHost)
        );
        assert!(matches!(
            wire::alert_outcome(wire::OUTCOME_FAILED, -1, &ids),
            Err(PresentError::Platform(_))
        ));
        assert!(matches!(
            wire::alert_outcome(99, -1, &ids),
            Err(PresentError::Platform(_))
        ));
    }

    #[test]
    fn the_sheet_wire_table_maps_every_code() {
        let ids = ["copy".to_string(), "delete".to_string()];
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_ACTION, 0, &ids),
            Ok(SheetOutcome::Action("copy".into()))
        );
        assert!(matches!(
            wire::sheet_outcome(wire::OUTCOME_ACTION, 2, &ids),
            Err(PresentError::Platform(_))
        ));
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_CANCELLED, -1, &ids),
            Ok(SheetOutcome::Dismissed(DismissReason::User))
        );
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_DISMISSED, -1, &ids),
            Ok(SheetOutcome::Dismissed(DismissReason::Programmatic))
        );
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_HOST_LOST, -1, &ids),
            Ok(SheetOutcome::HostLost)
        );
        assert_eq!(
            wire::sheet_outcome(wire::OUTCOME_NO_HOST, -1, &ids),
            Err(PresentError::NoHost)
        );
        // Neither a failed show nor a detent report is a terminal outcome.
        for code in [wire::OUTCOME_FAILED, wire::OUTCOME_DETENT, 99] {
            assert!(matches!(
                wire::sheet_outcome(code, 0, &ids),
                Err(PresentError::Platform(_))
            ));
        }
    }

    #[test]
    fn a_detent_report_names_a_spec_detent() {
        let detents = [Detent::Medium, Detent::Custom(0.3), Detent::Large];
        assert_eq!(wire::detent_at(1, &detents), Some(Detent::Custom(0.3)));
        assert_eq!(wire::detent_at(2, &detents), Some(Detent::Large));
        assert_eq!(wire::detent_at(3, &detents), None);
        assert_eq!(wire::detent_at(-1, &detents), None);
    }

    #[test]
    fn detents_map_onto_bottom_sheet_states() {
        use wire::SheetState::{Full, Half};
        assert_eq!(wire::sheet_state(Detent::Medium), Half(0.5));
        assert_eq!(wire::sheet_state(Detent::Large), Full);
        assert_eq!(wire::sheet_state(Detent::Custom(0.3)), Half(0.3));
        assert_eq!(wire::sheet_state(Detent::Custom(1.0)), Full);
        // Clamped into Material's open (0, 1) half-ratio rule.
        assert_eq!(
            wire::sheet_state(Detent::Custom(f64::MIN_POSITIVE)),
            Half(wire::HALF_RATIO_MIN)
        );
        assert_eq!(
            wire::sheet_state(Detent::Custom(0.999_999_99)),
            Half(wire::HALF_RATIO_MAX)
        );
    }

    #[test]
    fn a_sheet_opens_at_its_selected_else_smallest_detent() {
        let spec = sheet_spec().with_detents([Detent::Large, Detent::Medium, Detent::Custom(0.2)]);
        assert_eq!(wire::initial_detent(&spec), 2);
        assert_eq!(wire::initial_detent(&spec.with_selected(Detent::Large)), 0);
        let full_only = sheet_spec().with_detents([Detent::Large, Detent::Custom(1.0)]);
        assert_eq!(wire::initial_detent(&full_only), 0);
    }

    #[test]
    fn the_show_sheet_payload_is_a_flat_object() {
        let mut spec = SheetSpec::new(
            SheetContent::new()
                .with_title("Say \"hi\"")
                .with_action("ok", "OK", ActionRole::Default)
                .with_action("no", "Cancel", ActionRole::Cancel),
        )
        .with_detents([Detent::Medium, Detent::Large])
        .with_selected(Detent::Large)
        .with_dismissible(false);
        assert_eq!(
            wire::sheet_json(&spec),
            "{\"title\":\"Say \\\"hi\\\"\",\"message\":\"\",\"actionCount\":2,\
             \"action0Label\":\"OK\",\"action0Role\":0,\"action1Label\":\"Cancel\",\
             \"action1Role\":1,\"detentCount\":2,\"detent0Full\":false,\"detent0Ratio\":0.5,\
             \"detent1Full\":true,\"detent1Ratio\":1,\"selected\":1,\"grabber\":true,\
             \"dismissible\":false}"
        );
        spec.corner_radius = Some(12.5);
        spec.tint = Some(0xFF00_80FF);
        spec.dark = Some(true);
        assert!(
            wire::sheet_json(&spec)
                .ends_with(",\"cornerRadius\":12.5,\"tint\":4278223103,\"dark\":true}")
        );
        assert!(!wire::sheet_json(&spec).contains("hostedSurface"));
        assert!(!wire::sheet_json(&spec).contains("background"));
        let grounded = spec.clone().with_background(0xFF00_0000);
        assert!(wire::sheet_json(&grounded).ends_with(",\"dark\":true,\"background\":4278190080}"));
    }

    #[test]
    fn only_a_view_sheet_carries_the_hosted_surface_key() {
        let plain = SheetSpec::new(SheetContent::new().with_title("Pick"));
        assert!(!wire::sheet_json(&plain).contains("hostedSurface"));
        let mut body = plain.clone();
        body.hosted_surface = Some(42);
        assert_eq!(
            wire::sheet_json(&body),
            "{\"title\":\"Pick\",\"message\":\"\",\"actionCount\":0,\"detentCount\":2,\
             \"detent0Full\":false,\"detent0Ratio\":0.5,\"detent1Full\":true,\
             \"detent1Ratio\":1,\"selected\":0,\"grabber\":true,\"dismissible\":true,\
             \"hostedSurface\":42}"
        );
    }

    /// `spec` with a view body, as the view-sheet entry points mark it.
    fn with_body(mut spec: SheetSpec) -> SheetSpec {
        spec.hosted_surface = Some(7);
        spec
    }

    #[test]
    fn a_view_sheet_takes_a_title_detents_and_the_grabber() {
        // No content of its own: the body is the content.
        assert_eq!(
            with_body(SheetSpec::new(SheetContent::new())).validate(),
            Ok(())
        );
        let mut spec = with_body(
            SheetSpec::new(SheetContent::new().with_title("Pick a colour"))
                .with_detents([Detent::Custom(0.3), Detent::Large])
                .with_selected(Detent::Large),
        );
        spec.grabber = false;
        assert_eq!(spec.validate(), Ok(()));
        // An empty message is no message.
        assert_eq!(
            with_body(SheetSpec::new(SheetContent::new().with_message(""))).validate(),
            Ok(())
        );
        // The detent rules still hold.
        assert_invalid_sheet(&with_body(
            SheetSpec::new(SheetContent::new()).with_detents([]),
        ));
    }

    #[test]
    fn a_view_sheet_refuses_a_message_an_image_or_action_rows() {
        for (content, row) in [
            (SheetContent::new().with_message("m"), "a message"),
            (
                SheetContent::new().with_image(vec![0x89, b'P', b'N', b'G']),
                "an image",
            ),
            (
                SheetContent::new().with_action("ok", "OK", ActionRole::Default),
                "action rows",
            ),
        ] {
            let spec = with_body(SheetSpec::new(content.with_title("t")));
            assert_eq!(
                spec.validate(),
                Err(PresentError::InvalidSpec(format!(
                    "a sheet with a view body takes a title only, not {row}"
                )))
            );
            // The same content is a valid plain sheet.
            let mut plain = spec.clone();
            plain.hosted_surface = None;
            assert_eq!(plain.validate(), Ok(()));
        }
        // A row tap names no row on a body sheet.
        assert_invalid_sheet(&with_body(
            SheetSpec::new(SheetContent::new()).on_row_tap("ok", || {}),
        ));
    }

    #[test]
    fn no_view_host_names_the_host_view() {
        assert!(
            PresentError::NoViewHost
                .to_string()
                .contains("native_sheet_host")
        );
    }

    // --- Sheets ----------------------------------------------------------

    /// The sheet counterpart of [`FakeState`]: one live sender, and a record
    /// of every show / dismiss / detent move that reached the host.
    #[derive(Default)]
    pub(super) struct FakeSheetState {
        live: Option<(u64, SheetSender)>,
        pub(super) shown: usize,
        pub(super) dismissed: Vec<u64>,
        moved: Vec<(u64, Detent)>,
    }

    thread_local! {
        pub(super) static FAKE_SHEET: RefCell<FakeSheetState> =
            RefCell::new(FakeSheetState::default());
    }

    pub(super) struct FakeSheetHost;

    impl SheetHost for FakeSheetHost {
        fn show_sheet(
            _spec: SheetSpec,
            tx: SheetSender,
            generation: u64,
        ) -> Result<(), PresentError> {
            FAKE_SHEET.with(|fake| {
                let mut fake = fake.borrow_mut();
                fake.shown += 1;
                fake.live = Some((generation, tx));
            });
            Ok(())
        }

        fn dismiss(generation: u64) {
            let taken = FAKE_SHEET.with(|fake| {
                let mut fake = fake.borrow_mut();
                fake.dismissed.push(generation);
                match &fake.live {
                    Some((live, _)) if *live == generation => fake.live.take(),
                    _ => None,
                }
            });
            if let Some((_, tx)) = taken {
                tx.send(Ok(SheetOutcome::Dismissed(DismissReason::Programmatic)));
            }
        }

        fn select_detent(generation: u64, detent: Detent) {
            FAKE_SHEET.with(|fake| fake.borrow_mut().moved.push((generation, detent)));
        }
    }

    /// The platform delivering `outcome` for whatever sheet is live — `false`
    /// when none is.
    pub(super) fn sheet_resolves(outcome: Result<SheetOutcome, PresentError>) -> bool {
        match FAKE_SHEET.with(|fake| fake.borrow_mut().live.take()) {
            Some((_, tx)) => {
                tx.send(outcome);
                true
            }
            None => false,
        }
    }

    /// [`isolated`] plus the sheet fake's reset.
    pub(super) fn isolated_sheet<R>(f: impl FnOnce() -> R) -> R {
        isolated(|| {
            let reset = || FAKE_SHEET.with(|fake| *fake.borrow_mut() = FakeSheetState::default());
            reset();
            let result = f();
            reset();
            result
        })
    }

    pub(super) fn sheet_spec() -> SheetSpec {
        SheetSpec::new(
            SheetContent::new()
                .with_title("Share draft")
                .with_message("Pick where it goes.")
                .with_action("copy", "Copy link", ActionRole::Default)
                .with_action("delete", "Delete", ActionRole::Destructive),
        )
    }

    fn assert_invalid_sheet(spec: &SheetSpec) {
        assert!(
            matches!(spec.validate(), Err(PresentError::InvalidSpec(_))),
            "{spec:?} should be refused"
        );
    }

    #[test]
    fn a_valid_sheet_spec_passes() {
        assert_eq!(sheet_spec().validate(), Ok(()));
        // Any single row is content; a full-height custom detent is in range.
        for content in [
            SheetContent::new().with_title("t"),
            SheetContent::new().with_message("m"),
            SheetContent::new().with_image(vec![0x89, b'P', b'N', b'G']),
            SheetContent::new().with_action("ok", "OK", ActionRole::Default),
        ] {
            let spec = SheetSpec::new(content)
                .with_detents([Detent::Custom(0.25), Detent::Medium, Detent::Custom(1.0)])
                .with_selected(Detent::Custom(0.25));
            assert_eq!(spec.validate(), Ok(()), "{spec:?}");
        }
    }

    #[test]
    fn empty_sheet_content_is_refused() {
        assert_invalid_sheet(&SheetSpec::new(SheetContent::new()));
        // Empty strings are no content either.
        assert_invalid_sheet(&SheetSpec::new(
            SheetContent::new().with_title("").with_message(""),
        ));
        // An image row needs bytes.
        assert_invalid_sheet(&SheetSpec::new(
            SheetContent::new()
                .with_title("t")
                .with_image(Vec::<u8>::new()),
        ));
    }

    #[test]
    fn more_than_three_sheet_actions_are_refused() {
        let content = (0..=MAX_SHEET_ACTIONS).fold(SheetContent::new(), |content, i| {
            content.with_action(format!("a{i}"), "A", ActionRole::Default)
        });
        assert_eq!(content.actions.len(), MAX_SHEET_ACTIONS + 1);
        assert_invalid_sheet(&SheetSpec::new(content));
    }

    #[test]
    fn sheet_action_ids_must_be_non_empty_and_unique() {
        assert_invalid_sheet(&SheetSpec::new(SheetContent::new().with_action(
            "",
            "A",
            ActionRole::Default,
        )));
        assert_invalid_sheet(&SheetSpec::new(
            SheetContent::new()
                .with_action("a", "A", ActionRole::Default)
                .with_action("a", "Again", ActionRole::Cancel),
        ));
    }

    #[test]
    fn a_custom_fraction_must_lie_in_zero_exclusive_to_one_inclusive() {
        for fraction in [0.0, -0.25, 1.000_001, 2.0, f64::NAN, f64::INFINITY] {
            assert_invalid_sheet(&sheet_spec().with_detents([Detent::Custom(fraction)]));
        }
        for fraction in [f64::MIN_POSITIVE, 0.5, 1.0] {
            assert_eq!(
                sheet_spec()
                    .with_detents([Detent::Custom(fraction)])
                    .validate(),
                Ok(())
            );
        }
    }

    #[test]
    fn a_custom_detent_falls_back_to_the_nearest_system_detent() {
        assert_eq!(Detent::Custom(0.1).system_fallback(), Detent::Medium);
        assert_eq!(Detent::Custom(0.75).system_fallback(), Detent::Medium);
        assert_eq!(Detent::Custom(0.76).system_fallback(), Detent::Large);
        assert_eq!(Detent::Custom(1.0).system_fallback(), Detent::Large);
        assert_eq!(Detent::Medium.system_fallback(), Detent::Medium);
        assert_eq!(Detent::Large.system_fallback(), Detent::Large);
    }

    #[test]
    fn a_content_detent_validates_and_travels_as_medium() {
        let spec = sheet_spec()
            .with_detents([Detent::Content])
            .with_selected(Detent::Content);
        assert_eq!(spec.validate(), Ok(()));
        assert_eq!(
            wire::sheet_state(Detent::Content),
            wire::sheet_state(Detent::Medium)
        );
        let json = wire::sheet_json(&spec);
        assert!(
            json.contains("\"detentCount\":1,\"detent0Full\":false,\"detent0Ratio\":0.5"),
            "{json}"
        );
        assert!(json.contains("\"selected\":0"), "{json}");
        // The index on the wire names the same detent on the way back.
        let spec = sheet_spec().with_detents([Detent::Large, Detent::Content]);
        assert_eq!(wire::initial_detent(&spec), 1);
        assert_eq!(wire::detent_at(1, &spec.detents), Some(Detent::Content));
    }

    #[test]
    fn a_content_detent_falls_back_to_medium_where_it_cannot_be_built() {
        assert_eq!(
            effective_detent(Detent::Content, false, false),
            Detent::Medium
        );
        assert_eq!(
            effective_detent(Detent::Content, true, false),
            Detent::Content
        );
        assert_eq!(
            effective_detent(Detent::Content, true, true),
            Detent::Medium
        );
        assert_eq!(
            effective_detent(Detent::Custom(0.9), false, false),
            Detent::Large
        );
        assert_eq!(
            effective_detent(Detent::Custom(0.9), true, true),
            Detent::Custom(0.9)
        );
        assert_eq!(effective_detent(Detent::Large, false, true), Detent::Large);
    }

    #[test]
    fn detent_rules_are_enforced() {
        assert_invalid_sheet(&sheet_spec().with_detents([]));
        assert_invalid_sheet(&sheet_spec().with_detents([Detent::Medium, Detent::Medium]));
        assert_invalid_sheet(
            &sheet_spec()
                .with_detents([Detent::Medium])
                .with_selected(Detent::Large),
        );
        let mut undimmed = sheet_spec().with_detents([Detent::Large]);
        undimmed.largest_undimmed = Some(Detent::Medium);
        assert_invalid_sheet(&undimmed);
        let mut radius = sheet_spec();
        radius.corner_radius = Some(-1.0);
        assert_invalid_sheet(&radius);
        radius.corner_radius = Some(f64::NAN);
        assert_invalid_sheet(&radius);
        radius.corner_radius = Some(0.0);
        assert_eq!(radius.validate(), Ok(()));
    }

    #[test]
    fn an_invalid_sheet_never_reaches_the_host_or_the_slot() {
        isolated_sheet(|| {
            let mut refused = show_sheet_on::<FakeSheetHost>(SheetSpec::new(SheetContent::new()));
            assert_eq!(refused.sheet_handle(), None);
            assert!(matches!(
                poll_once(&mut refused),
                Poll::Ready(Err(PresentError::InvalidSpec(_)))
            ));
            assert!(live_since().is_none());
            assert_eq!(FAKE_SHEET.with(|fake| fake.borrow().shown), 0);
        });
    }

    #[test]
    fn an_unsupported_warning_is_claimed_once_per_flag() {
        let (one, other) = (AtomicBool::new(false), AtomicBool::new(false));
        assert!(first_claim(&one));
        assert!(!first_claim(&one));
        assert!(!first_claim(&one));
        // A second kind's flag is independent of the first's.
        assert!(first_claim(&other));
    }

    #[test]
    fn the_unsupported_sheet_arm_refuses_and_frees_the_slot() {
        isolated_sheet(|| {
            let mut refused = show_sheet_on::<UnsupportedSheet>(sheet_spec());
            assert_eq!(refused.sheet_handle(), None);
            assert_eq!(
                poll_once(&mut refused),
                Poll::Ready(Err(PresentError::Unsupported))
            );
            assert!(live_since().is_none());
            // Only the warning is once-only; every later request is refused too.
            assert_eq!(
                poll_once(&mut show_sheet_on::<UnsupportedSheet>(sheet_spec())),
                Poll::Ready(Err(PresentError::Unsupported))
            );
            // Nothing is ever live on it, so its dismiss/move are no-ops.
            UnsupportedSheet::dismiss(u64::MAX);
            UnsupportedSheet::select_detent(u64::MAX, Detent::Large);
        });
    }

    /// The public entry point on a target without a native sheet, with no
    /// `native_sheet_host` placed (or no `frust-api`), is refused.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn show_sheet_is_unsupported_off_ios_and_android() {
        isolated_sheet(|| {
            let mut presentation = show_sheet(sheet_spec());
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Err(PresentError::Unsupported))
            );
            assert!(live_since().is_none());
        });
    }

    #[test]
    fn a_sheet_action_resolves_exactly_once() {
        isolated_sheet(|| {
            let mut presentation = show_sheet_on::<FakeSheetHost>(sheet_spec());
            let handle = presentation.sheet_handle().expect("accepted");
            assert_eq!(Some(handle.presentation()), presentation.handle());
            assert_eq!(poll_once(&mut presentation), Poll::Pending);

            assert!(sheet_resolves(Ok(SheetOutcome::Action("copy".into()))));
            // A late swipe-down callback has nothing left to resolve.
            assert!(!sheet_resolves(Ok(SheetOutcome::Dismissed(
                DismissReason::User
            ))));
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(SheetOutcome::Action("copy".into())))
            );
            assert_eq!(poll_once(&mut presentation), Poll::Pending);
            assert!(live_since().is_none());
        });
    }

    #[test]
    fn a_user_swipe_resolves_dismissed_user() {
        isolated_sheet(|| {
            let mut presentation = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert!(sheet_resolves(Ok(SheetOutcome::Dismissed(
                DismissReason::User
            ))));
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(SheetOutcome::Dismissed(DismissReason::User)))
            );
        });
    }

    #[test]
    fn the_sheet_handle_dismisses_once_and_goes_stale() {
        isolated_sheet(|| {
            let mut presentation = show_sheet_on::<FakeSheetHost>(sheet_spec());
            let handle = presentation.sheet_handle().expect("accepted");

            dismiss_sheet_on::<FakeSheetHost>(&handle);
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(SheetOutcome::Dismissed(DismissReason::Programmatic)))
            );
            // Stale: filtered before the host, for both calls.
            dismiss_sheet_on::<FakeSheetHost>(&handle);
            select_detent_on::<FakeSheetHost>(&handle, Detent::Large);
            FAKE_SHEET.with(|fake| {
                let fake = fake.borrow();
                assert_eq!(fake.dismissed, vec![handle.generation]);
                assert!(fake.moved.is_empty());
            });
        });
    }

    #[test]
    fn select_detent_reaches_the_host_only_while_live_and_valid() {
        isolated_sheet(|| {
            let mut presentation = show_sheet_on::<FakeSheetHost>(sheet_spec());
            let handle = presentation.sheet_handle().expect("accepted");

            select_detent_on::<FakeSheetHost>(&handle, Detent::Large);
            select_detent_on::<FakeSheetHost>(&handle, Detent::Custom(0.0));
            select_detent_on::<FakeSheetHost>(&handle, Detent::Custom(f64::NAN));
            assert_eq!(
                FAKE_SHEET.with(|fake| fake.borrow().moved.clone()),
                vec![(handle.generation, Detent::Large)]
            );
            // A detent move is not an outcome: the sheet is still live.
            assert_eq!(poll_once(&mut presentation), Poll::Pending);
            assert!(live_since().is_some());
        });
    }

    #[test]
    fn a_lost_host_resolves_the_sheet_and_frees_the_slot() {
        isolated_sheet(|| {
            let mut presentation = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert!(sheet_resolves(Ok(SheetOutcome::HostLost)));
            assert_eq!(
                poll_once(&mut presentation),
                Poll::Ready(Ok(SheetOutcome::HostLost))
            );
            assert!(live_since().is_none());
        });
    }

    #[test]
    fn a_sheet_is_refused_while_an_alert_is_live() {
        isolated_sheet(|| {
            let alert = show_alert_on::<FakeHost>(two_button_spec());
            let mut sheet = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert_eq!(sheet.sheet_handle(), None);
            assert_eq!(poll_once(&mut sheet), Poll::Ready(Err(PresentError::Busy)));
            assert_eq!(FAKE_SHEET.with(|fake| fake.borrow().shown), 0);
            drop(alert);

            // Freeing the alert frees the sheet's way at once.
            let mut next = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert!(next.sheet_handle().is_some());
            assert_eq!(poll_once(&mut next), Poll::Pending);
        });
    }

    /// The macOS arm's shape without AppKit: the sender parked where `cancel`
    /// takes it, and the window's half never run.
    struct QueuedHost;

    thread_local! {
        static QUEUED: RefCell<Option<cancellable::Outcome>> = const { RefCell::new(None) };
    }

    impl AlertHost for QueuedHost {
        fn show_alert(
            _spec: AlertSpec,
            tx: Sender<AlertOutcome>,
            generation: u64,
        ) -> Result<(), PresentError> {
            QUEUED.with(|slot| {
                *slot.borrow_mut() = Some(cancellable::Outcome::new(generation, tx));
            });
            Ok(())
        }

        fn dismiss(_generation: u64) {}

        fn cancel(generation: u64) {
            cancellable::cancel(generation);
        }
    }

    #[test]
    fn a_queued_alert_is_cancelled_before_its_sheet_resolves() {
        isolated_sheet(|| {
            // The sheet ended on this thread, and on another one.
            for elsewhere in [false, true] {
                let order = Arc::new(Mutex::new(Vec::new()));
                let mut sheet = show_sheet_on::<FakeSheetHost>(sheet_spec());
                let mut alert = show_alert_on::<QueuedHost>(two_button_spec());
                let (sheet_waker, alert_waker) =
                    (order_waker("sheet", &order), order_waker("alert", &order));
                assert_eq!(poll_with(&mut sheet, &sheet_waker), Poll::Pending);
                assert_eq!(poll_with(&mut alert, &alert_waker), Poll::Pending);

                if elsewhere {
                    let (_, tx) = FAKE_SHEET
                        .with(|fake| fake.borrow_mut().live.take())
                        .expect("live");
                    std::thread::spawn(move || tx.send(Ok(SheetOutcome::HostLost)))
                        .join()
                        .expect("sent");
                } else {
                    assert!(sheet_resolves(Ok(SheetOutcome::HostLost)));
                }

                assert_eq!(*order.lock().expect("unpoisoned"), ["alert", "sheet"]);
                assert_eq!(
                    poll_with(&mut alert, &alert_waker),
                    Poll::Ready(Ok(AlertOutcome::Cancelled))
                );
                assert!(live_since().is_none(), "both slots are free");
                let parked = QUEUED
                    .with(|slot| slot.borrow_mut().take())
                    .expect("parked");
                assert!(!parked.is_pending(), "the queued start presents nothing");
                let next = show_sheet_on::<FakeSheetHost>(sheet_spec());
                assert!(next.sheet_handle().is_some(), "not Busy");
                drop(next);
                drop(FAKE_SHEET.with(|fake| fake.borrow_mut().live.take()));
            }
        });
    }

    #[test]
    fn a_cancellable_outcome_dropped_unsent_still_resolves() {
        isolated(|| {
            let mut alert = show_alert_on::<QueuedHost>(two_button_spec());
            drop(QUEUED.with(|slot| slot.borrow_mut().take()));
            assert!(matches!(
                poll_once(&mut alert),
                Poll::Ready(Err(PresentError::Platform(_)))
            ));
            assert!(live_since().is_none());
        });
    }

    /// Records the order presentations are woken in: each waker pushes its
    /// tag into the shared log.
    struct OrderWaker {
        tag: &'static str,
        log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl std::task::Wake for OrderWaker {
        fn wake(self: Arc<Self>) {
            self.log.lock().expect("unpoisoned").push(self.tag);
        }
    }

    fn order_waker(tag: &'static str, log: &Arc<Mutex<Vec<&'static str>>>) -> Waker {
        Waker::from(Arc::new(OrderWaker {
            tag,
            log: Arc::clone(log),
        }))
    }

    /// A live sheet with an alert accepted over it, both polled once with
    /// [`order_waker`]s tagged `"alert"` and `"sheet"`.
    struct OverSheet {
        sheet: Presentation<SheetOutcome>,
        alert: Presentation<AlertOutcome>,
        sheet_waker: Waker,
        alert_waker: Waker,
        order: Arc<Mutex<Vec<&'static str>>>,
    }

    fn alert_over_sheet() -> OverSheet {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut sheet = show_sheet_on::<FakeSheetHost>(sheet_spec());
        let mut alert = show_alert_on::<FakeHost>(two_button_spec());
        let (sheet_waker, alert_waker) =
            (order_waker("sheet", &order), order_waker("alert", &order));
        assert_eq!(poll_with(&mut sheet, &sheet_waker), Poll::Pending);
        assert_eq!(poll_with(&mut alert, &alert_waker), Poll::Pending);
        OverSheet {
            sheet,
            alert,
            sheet_waker,
            alert_waker,
            order,
        }
    }

    #[test]
    fn an_alert_over_a_live_sheet_is_accepted() {
        isolated_sheet(|| {
            let mut over = alert_over_sheet();
            let sheet = over.sheet.sheet_handle().expect("accepted").generation;
            let alert = over
                .alert
                .handle()
                .expect("accepted over the sheet")
                .generation;
            assert_eq!(sheet_under(alert), Some(sheet));
            assert_eq!(FAKE.with(|fake| fake.borrow().shown.len()), 1);
            assert_eq!(live_since().map(|(generation, _)| generation), Some(alert));

            // The alert answers on its own; the sheet stays live under it.
            assert!(platform_resolves(Ok(AlertOutcome::Action("delete".into()))));
            assert_eq!(
                poll_with(&mut over.alert, &over.alert_waker),
                Poll::Ready(Ok(AlertOutcome::Action("delete".into())))
            );
            assert_eq!(poll_with(&mut over.sheet, &over.sheet_waker), Poll::Pending);
            assert_eq!(live_since().map(|(generation, _)| generation), Some(sheet));
            assert!(FAKE.with(|fake| fake.borrow().cancelled.is_empty()));

            // …and a second confirmation may follow over the same sheet.
            let next = show_alert_on::<FakeHost>(two_button_spec());
            let next = next
                .handle()
                .expect("accepted over the sheet again")
                .generation;
            assert_eq!(sheet_under(next), Some(sheet));
        });
    }

    #[test]
    fn an_alert_with_no_sheet_live_is_over_nothing() {
        isolated_sheet(|| {
            let alert = show_alert_on::<FakeHost>(two_button_spec());
            assert_eq!(
                sheet_under(alert.handle().expect("accepted").generation),
                None
            );
            // A generation that holds no alert slot answers nothing either.
            assert_eq!(sheet_under(u64::MAX), None);
        });
    }

    #[test]
    fn the_refused_combinations_are_busy() {
        isolated_sheet(|| {
            let sheet = show_sheet_on::<FakeSheetHost>(sheet_spec());
            let mut second_sheet = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert_eq!(second_sheet.sheet_handle(), None);
            assert_eq!(
                poll_once(&mut second_sheet),
                Poll::Ready(Err(PresentError::Busy)),
                "a second sheet"
            );

            let alert = show_alert_on::<FakeHost>(two_button_spec());
            assert!(alert.handle().is_some());
            let mut second_alert = show_alert_on::<FakeHost>(two_button_spec());
            assert_eq!(
                poll_once(&mut second_alert),
                Poll::Ready(Err(PresentError::Busy)),
                "a second alert, over the same sheet"
            );
            let mut sheet_over_alert = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert_eq!(
                poll_once(&mut sheet_over_alert),
                Poll::Ready(Err(PresentError::Busy)),
                "a sheet while an alert is live"
            );

            // No refused request ever reached a host.
            assert_eq!(FAKE.with(|fake| fake.borrow().shown.len()), 1);
            assert_eq!(FAKE_SHEET.with(|fake| fake.borrow().shown), 1);
            drop((sheet, alert));
        });
    }

    #[test]
    fn dismissing_the_sheet_cancels_its_alert_first() {
        isolated_sheet(|| {
            let mut over = alert_over_sheet();
            let sheet = over.sheet.sheet_handle().expect("accepted");
            let alert = over.alert.handle().expect("accepted");

            dismiss_sheet_on::<FakeSheetHost>(&sheet);

            assert_eq!(*over.order.lock().expect("unpoisoned"), ["alert", "sheet"]);
            assert_eq!(
                poll_with(&mut over.alert, &over.alert_waker),
                Poll::Ready(Ok(AlertOutcome::Cancelled))
            );
            assert_eq!(
                poll_with(&mut over.sheet, &over.sheet_waker),
                Poll::Ready(Ok(SheetOutcome::Dismissed(DismissReason::Programmatic)))
            );
            // Each exactly once: nothing is left to resolve, nothing re-wakes.
            assert_eq!(poll_with(&mut over.alert, &over.alert_waker), Poll::Pending);
            assert_eq!(poll_with(&mut over.sheet, &over.sheet_waker), Poll::Pending);
            assert!(!platform_resolves(Ok(AlertOutcome::Action("keep".into()))));
            assert!(!sheet_resolves(Ok(SheetOutcome::HostLost)));
            assert_eq!(*over.order.lock().expect("unpoisoned"), ["alert", "sheet"]);
            assert_eq!(
                FAKE.with(|fake| fake.borrow().cancelled.clone()),
                vec![alert.generation]
            );
            assert!(live_since().is_none(), "both slots are free");
        });
    }

    #[test]
    fn every_way_a_sheet_ends_cancels_its_alert_first() {
        let endings = [
            Ok(SheetOutcome::Dismissed(DismissReason::User)),
            Ok(SheetOutcome::HostLost),
            Ok(SheetOutcome::Action("copy".into())),
            Err(PresentError::NoHost),
        ];
        for ending in endings {
            isolated_sheet(|| {
                let mut over = alert_over_sheet();
                assert!(sheet_resolves(ending.clone()));
                assert_eq!(*over.order.lock().expect("unpoisoned"), ["alert", "sheet"]);
                assert_eq!(
                    poll_with(&mut over.alert, &over.alert_waker),
                    Poll::Ready(Ok(AlertOutcome::Cancelled)),
                    "{ending:?}"
                );
                assert_eq!(
                    poll_with(&mut over.sheet, &over.sheet_waker),
                    Poll::Ready(ending.clone())
                );
                assert!(live_since().is_none());
            });
        }

        // A sheet arm dropping its sender unsent takes the alert down too.
        isolated_sheet(|| {
            let mut over = alert_over_sheet();
            drop(FAKE_SHEET.with(|fake| fake.borrow_mut().live.take()));
            assert_eq!(*over.order.lock().expect("unpoisoned"), ["alert", "sheet"]);
            assert_eq!(
                poll_with(&mut over.alert, &over.alert_waker),
                Poll::Ready(Ok(AlertOutcome::Cancelled))
            );
            assert_eq!(
                poll_with(&mut over.sheet, &over.sheet_waker),
                Poll::Ready(Err(PresentError::Platform(
                    oneshot::DROPPED_WITHOUT_OUTCOME.to_string()
                )))
            );
        });
    }

    #[test]
    fn outcomes_never_cross_between_the_sheet_and_its_alert() {
        isolated_sheet(|| {
            let mut over = alert_over_sheet();
            let alert = over.alert.handle().expect("accepted");

            // Dismissing the alert touches only the alert.
            dismiss_on::<FakeHost>(&alert);
            assert_eq!(
                poll_with(&mut over.alert, &over.alert_waker),
                Poll::Ready(Ok(AlertOutcome::Dismissed))
            );
            assert_eq!(poll_with(&mut over.sheet, &over.sheet_waker), Poll::Pending);
            assert!(FAKE_SHEET.with(|fake| fake.borrow().dismissed.is_empty()));

            // A sheet handle never reaches the alert host, and an alert
            // handle never reaches the sheet host — even with the same
            // generation asked of the wrong arm.
            let sheet = over.sheet.sheet_handle().expect("accepted");
            dismiss_on::<FakeHost>(&sheet.presentation());
            assert!(FAKE.with(|fake| fake.borrow().dismissed == vec![alert.generation]));
            dismiss_sheet_on::<FakeSheetHost>(&SheetHandle {
                generation: alert.generation,
            });
            assert!(FAKE_SHEET.with(|fake| fake.borrow().dismissed.is_empty()));

            // The sheet resolves its own outcome, with no alert left to cancel.
            assert!(sheet_resolves(Ok(SheetOutcome::Action("copy".into()))));
            assert_eq!(
                poll_with(&mut over.sheet, &over.sheet_waker),
                Poll::Ready(Ok(SheetOutcome::Action("copy".into())))
            );
            assert!(FAKE.with(|fake| fake.borrow().cancelled.is_empty()));
        });
    }

    #[test]
    fn dismiss_routes_a_handle_to_its_own_arm() {
        isolated_sheet(|| {
            let mut over = alert_over_sheet();
            let sheet = over.sheet.sheet_handle().expect("accepted");
            let alert = over.alert.handle().expect("accepted");

            dismiss_any_on::<FakeHost, FakeSheetHost>(&alert);
            assert_eq!(
                poll_with(&mut over.alert, &over.alert_waker),
                Poll::Ready(Ok(AlertOutcome::Dismissed))
            );
            dismiss_any_on::<FakeHost, FakeSheetHost>(&sheet.presentation());
            assert_eq!(
                poll_with(&mut over.sheet, &over.sheet_waker),
                Poll::Ready(Ok(SheetOutcome::Dismissed(DismissReason::Programmatic)))
            );
            // Both stale now: filtered before either host.
            dismiss_any_on::<FakeHost, FakeSheetHost>(&alert);
            dismiss_any_on::<FakeHost, FakeSheetHost>(&sheet.presentation());
            assert_eq!(
                FAKE.with(|fake| fake.borrow().dismissed.clone()),
                vec![alert.generation]
            );
            assert_eq!(
                FAKE_SHEET.with(|fake| fake.borrow().dismissed.clone()),
                vec![sheet.generation]
            );
        });
    }

    #[test]
    fn abandoning_the_sheet_leaves_its_alert_live() {
        isolated_sheet(|| {
            let mut over = alert_over_sheet();
            let OverSheet { sheet, .. } = &mut over;
            let sheet_generation = sheet.sheet_handle().expect("accepted").generation;
            drop(std::mem::replace(
                sheet,
                Presentation::ready(Err(PresentError::Busy)),
            ));

            // The caller dropped only the sheet's future: the alert is still
            // waiting for its user, and still holds its slot.
            assert_eq!(poll_with(&mut over.alert, &over.alert_waker), Poll::Pending);
            assert!(FAKE.with(|fake| fake.borrow().cancelled.is_empty()));
            let mut refused = show_sheet_on::<FakeSheetHost>(sheet_spec());
            assert_eq!(
                poll_once(&mut refused),
                Poll::Ready(Err(PresentError::Busy))
            );

            // The abandoned sheet's platform UI still ends later, and still
            // takes the alert it carries with it.
            assert!(sheet_resolves(Ok(SheetOutcome::Dismissed(
                DismissReason::User
            ))));
            assert_eq!(
                poll_with(&mut over.alert, &over.alert_waker),
                Poll::Ready(Ok(AlertOutcome::Cancelled))
            );
            assert_eq!(
                FAKE.with(|fake| fake.borrow().cancelled.len()),
                1,
                "sheet {sheet_generation}'s alert cancelled once"
            );
        });
    }

    #[test]
    fn a_row_tap_must_name_an_action_row() {
        assert_eq!(sheet_spec().on_row_tap("delete", || {}).validate(), Ok(()));
        assert_invalid_sheet(&sheet_spec().on_row_tap("nope", || {}));
    }

    #[test]
    fn a_row_tap_listener_is_found_by_action_index_and_replaced_by_id() {
        let taps = Arc::new(Mutex::new(Vec::new()));
        let (first, second) = (Arc::clone(&taps), Arc::clone(&taps));
        let spec = sheet_spec()
            .on_row_tap("delete", move || first.lock().expect("unpoisoned").push(1))
            .on_row_tap("delete", move || second.lock().expect("unpoisoned").push(2));
        assert!(spec.row_listener(0).is_none(), "`copy` stays an outcome");
        assert!(spec.row_listener(2).is_none(), "out of range");
        spec.row_listener(1).expect("`delete` is an event")();
        assert_eq!(*taps.lock().expect("unpoisoned"), [2]);
        assert_eq!(spec.clone(), spec, "a clone shares the listener");
        assert_ne!(sheet_spec().on_row_tap("delete", || {}), spec);
    }

    #[test]
    fn only_an_event_row_carries_the_event_key() {
        let plain = wire::sheet_json(&sheet_spec());
        assert!(!plain.contains("Event"), "{plain}");
        let json = wire::sheet_json(&sheet_spec().on_row_tap("delete", || {}));
        assert!(
            json.contains(",\"action1Role\":2,\"action1Event\":true,"),
            "{json}"
        );
        assert!(!json.contains("action0Event"), "{json}");
    }

    #[test]
    fn a_row_report_is_never_a_sheet_outcome() {
        assert!(matches!(
            wire::sheet_outcome(
                wire::OUTCOME_ROW,
                1,
                &["copy".to_string(), "delete".to_string()]
            ),
            Err(PresentError::Platform(_))
        ));
    }

    #[test]
    fn the_detent_listener_is_carried_and_compared_by_identity() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let spec = sheet_spec().on_detent(move |detent| {
            sink.lock().expect("unpoisoned").push(detent);
        });
        let listener = spec.detent_listener().expect("registered");
        listener(Detent::Large);
        listener(Detent::Custom(0.4));
        assert_eq!(
            *seen.lock().expect("unpoisoned"),
            vec![Detent::Large, Detent::Custom(0.4)]
        );
        assert_eq!(spec.clone(), spec, "a clone shares the listener");
        assert_ne!(spec.clone().on_detent(|_| {}), spec);
        assert!(sheet_spec().detent_listener().is_none());
    }

    // --- Kotlin <-> Rust drift checks for the presenter ------------------
    //
    // `FrustNativePresenter.kt` and `android_host.rs` are one contract: the
    // Kotlin package + class are baked into the Rust export's mangled symbol
    // and into the binary class name Rust loads, and the outcome codes are
    // shared integers. Neither side can be compiled against the other on a
    // host, so these read both sources as text.

    const PRESENTER_KT: &str = include_str!(
        "../../platform/android/src/main/kotlin/dev/frust/nativewidgets/FrustNativePresenter.kt"
    );
    const ANDROID_HOST_RS: &str = include_str!("android_host.rs");

    fn kotlin_package() -> &'static str {
        PRESENTER_KT
            .lines()
            .find_map(|line| line.trim().strip_prefix("package "))
            .expect("FrustNativePresenter.kt declares a package")
            .trim()
    }

    fn kotlin_object_name() -> String {
        PRESENTER_KT
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("object ")
                    .filter(|rest| rest.starts_with(char::is_uppercase))
            })
            .expect("FrustNativePresenter.kt declares a named `object`")
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect()
    }

    #[test]
    fn presenter_outcome_codes_match_between_kotlin_and_rust() {
        let mut kotlin = BTreeMap::new();
        for line in PRESENTER_KT.lines() {
            let Some(rest) = line.trim().strip_prefix("const val OUTCOME_") else {
                continue;
            };
            let (name, value) = rest.split_once('=').expect("`NAME = value`");
            let value: i32 = value
                .trim()
                .parse()
                .unwrap_or_else(|e| panic!("OUTCOME_{name}: {e}"));
            kotlin.insert(name.trim().to_string(), value);
        }
        let rust = BTreeMap::from([
            ("ACTION".to_string(), wire::OUTCOME_ACTION),
            ("CANCELLED".to_string(), wire::OUTCOME_CANCELLED),
            ("DISMISSED".to_string(), wire::OUTCOME_DISMISSED),
            ("HOST_LOST".to_string(), wire::OUTCOME_HOST_LOST),
            ("NO_HOST".to_string(), wire::OUTCOME_NO_HOST),
            ("FAILED".to_string(), wire::OUTCOME_FAILED),
            ("DETENT".to_string(), wire::OUTCOME_DETENT),
            ("ROW".to_string(), wire::OUTCOME_ROW),
            ("TIMED_OUT".to_string(), wire::OUTCOME_TIMED_OUT),
            ("NO_SURFACE".to_string(), wire::OUTCOME_NO_SURFACE),
        ]);
        assert_eq!(
            kotlin, rust,
            "FrustNativePresenter.kt's OUTCOME_* constants and present::wire must be edited \
             together"
        );
    }

    #[test]
    fn presenter_role_codes_match_between_kotlin_and_rust() {
        let mut kotlin = BTreeMap::new();
        for line in PRESENTER_KT.lines() {
            let Some(rest) = line.trim().strip_prefix("private const val ROLE_") else {
                continue;
            };
            let (name, value) = rest.split_once('=').expect("`NAME = value`");
            let value: i32 = value
                .trim()
                .parse()
                .unwrap_or_else(|e| panic!("ROLE_{name}: {e}"));
            kotlin.insert(name.trim().to_string(), value);
        }
        let rust = BTreeMap::from([
            ("DEFAULT".to_string(), wire::ROLE_DEFAULT),
            ("CANCEL".to_string(), wire::ROLE_CANCEL),
            ("DESTRUCTIVE".to_string(), wire::ROLE_DESTRUCTIVE),
        ]);
        assert_eq!(
            kotlin, rust,
            "FrustNativePresenter.kt's ROLE_* constants and present::wire must be edited together"
        );
    }

    #[test]
    fn the_sheet_presenter_members_exist_in_kotlin() {
        for member in [
            "fun showSheet(generation: Long, specJson: String, image: ByteArray?)",
            "fun dismissSheet(generation: Long)",
            "fun selectSheetDetent(generation: Long, index: Int)",
            "fun hostsSurfaces(): Boolean",
        ] {
            assert!(
                PRESENTER_KT.contains(member),
                "FrustNativePresenter.kt must declare `{member}` (android_sheet.rs calls it)"
            );
        }
    }

    #[test]
    fn the_alert_over_sheet_members_exist_in_kotlin() {
        for member in [
            "fun cancelAlert(generation: Long)",
            "cancelable: Boolean,\n        overSheet: Long,\n    )",
        ] {
            assert!(
                PRESENTER_KT.contains(member),
                "FrustNativePresenter.kt must declare `{member}` (android_alert.rs calls it)"
            );
        }
    }

    #[test]
    fn the_toast_presenter_members_exist_in_kotlin() {
        for member in [
            "fun showToast(generation: Long, message: String, action: String?, duration: Int)",
            "fun dismissToast(generation: Long)",
        ] {
            assert!(
                PRESENTER_KT.contains(member),
                "FrustNativePresenter.kt must declare `{member}` (android_toast.rs calls it)"
            );
        }
    }

    #[test]
    fn presenter_class_and_export_match_the_kotlin_declaration() {
        let package = kotlin_package();
        let object = kotlin_object_name();

        let binary = format!("\"{package}.{object}\"");
        assert!(
            ANDROID_HOST_RS.contains(&format!("const PRESENTER_CLASS_BINARY: &str = {binary};")),
            "android_host.rs's PRESENTER_CLASS_BINARY must be {binary}"
        );

        assert!(
            PRESENTER_KT.contains(
                "external fun nativeOnOutcome(generation: Long, code: Int, actionIndex: Int)"
            ),
            "FrustNativePresenter.kt must declare the nativeOnOutcome(Long, Int, Int) callback"
        );
        let symbol = format!(
            "pub extern \"system\" fn Java_{}_{object}_nativeOnOutcome",
            package.replace('.', "_")
        );
        assert!(
            ANDROID_HOST_RS.contains(&symbol),
            "android_host.rs must export `{symbol}` — the JVM binds `external` methods by \
             mangled name alone"
        );
    }
}
